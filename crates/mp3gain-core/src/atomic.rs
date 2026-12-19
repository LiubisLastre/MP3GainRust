//! Escritura atómica de archivos con validación previa al reemplazo.

use std::fs::{self, File, FileTimes};
use std::io::Write;
use std::path::Path;

use tempfile::Builder;

use crate::error::{Error, Result};

/// Opciones de la escritura atómica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtomicWriteOptions {
    /// Si es `true`, se conservan los permisos del archivo original.
    pub preserve_permissions: bool,
    /// Si es `true`, se conservan las fechas de acceso y modificación.
    pub preserve_timestamps: bool,
}

impl Default for AtomicWriteOptions {
    fn default() -> Self {
        Self {
            preserve_permissions: true,
            preserve_timestamps: false,
        }
    }
}

/// Escribe un archivo de forma atómica: temporal en el mismo directorio,
/// sincronización, validación y reemplazo final.
///
/// La función `write` recibe el archivo temporal abierto y debe escribir el
/// contenido completo. Después de `write` y antes de reemplazar el original se
/// ejecuta `validate` sobre la ruta del temporal. Si `write` o `validate`
/// fallan, el original no se modifica y el temporal se elimina.
///
/// # Errors
/// Devuelve [`Error::Io`] ante fallos de E/S y cualquier error producido por
/// `write` o `validate`.
pub fn write_atomic<W, V, T>(
    path: &Path,
    write: W,
    validate: V,
    options: AtomicWriteOptions,
) -> Result<T>
where
    W: FnOnce(&mut File) -> Result<T>,
    V: FnOnce(&Path, &T) -> Result<()>,
{
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let original_metadata = fs::metadata(path)?;
    let original_permissions = original_metadata.permissions();
    let original_accessed = original_metadata.accessed().ok();
    let original_modified = original_metadata.modified().ok();

    let mut temp = Builder::new()
        .prefix(".mp3gain-")
        .suffix(".tmp")
        .tempfile_in(parent)?;
    let value = write(temp.as_file_mut())?;
    temp.as_file_mut().flush()?;
    temp.as_file().sync_all()?;
    if options.preserve_permissions {
        temp.as_file().set_permissions(original_permissions)?;
    }
    validate(temp.path(), &value)?;

    let file = temp.persist(path).map_err(|error| Error::Io(error.error))?;
    if options.preserve_timestamps {
        let mut times = FileTimes::new();
        if let Some(accessed) = original_accessed {
            times = times.set_accessed(accessed);
        }
        if let Some(modified) = original_modified {
            times = times.set_modified(modified);
        }
        if original_accessed.is_some() || original_modified.is_some() {
            file.set_times(times)?;
        }
    }

    #[cfg(unix)]
    {
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
    }

    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, SystemTime};

    use tempfile::tempdir;

    fn timestamps_close(left: SystemTime, right: SystemTime) -> bool {
        let difference = left
            .duration_since(right)
            .or_else(|_| right.duration_since(left))
            .unwrap_or_default();
        difference.as_secs() <= 2
    }

    fn read_all(path: &Path) -> Vec<u8> {
        let mut file = File::open(path).expect("abrir");
        let mut data = Vec::new();
        file.read_to_end(&mut data).expect("leer");
        data
    }

    #[test]
    fn replaces_content_after_validation() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("target.bin");
        fs::write(&path, b"original").expect("escribir original");

        write_atomic(
            &path,
            |file| {
                file.write_all(b"nuevo")?;
                Ok(())
            },
            |temp_path, _| {
                if fs::read(temp_path).expect("leer temporal") != b"nuevo" {
                    return Err(Error::Verification("contenido distinto".into()));
                }
                Ok(())
            },
            AtomicWriteOptions::default(),
        )
        .expect("escritura atómica");

        assert_eq!(read_all(&path), b"nuevo");
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .expect("leer dir")
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".mp3gain-"))
            .collect();
        assert!(leftovers.is_empty(), "quedaron temporales: {leftovers:?}");
    }

    #[test]
    fn write_failure_leaves_original_untouched() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("target.bin");
        fs::write(&path, b"original").expect("escribir original");

        let result = write_atomic(
            &path,
            |file| -> Result<()> {
                file.write_all(b"parcial")?;
                Err(Error::InvalidInput("fallo inyectado".into()))
            },
            |_, _| Ok(()),
            AtomicWriteOptions::default(),
        );

        assert!(result.is_err());
        assert_eq!(read_all(&path), b"original");
    }

    #[test]
    fn validation_failure_leaves_original_untouched() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("target.bin");
        fs::write(&path, b"original").expect("escribir original");

        let result = write_atomic(
            &path,
            |file| -> Result<()> {
                file.write_all(b"nuevo")?;
                Ok(())
            },
            |_, _| Err(Error::Verification("rechazado".into())),
            AtomicWriteOptions::default(),
        );

        assert!(result.is_err());
        assert_eq!(read_all(&path), b"original");
    }

    #[test]
    fn preserves_timestamps_when_requested() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("target.bin");
        fs::write(&path, b"original").expect("escribir original");
        let expected = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        File::options()
            .write(true)
            .open(&path)
            .expect("abrir")
            .set_modified(expected)
            .expect("set_modified");

        write_atomic(
            &path,
            |file| {
                file.write_all(b"nuevo")?;
                Ok(())
            },
            |_, _| Ok(()),
            AtomicWriteOptions {
                preserve_permissions: true,
                preserve_timestamps: true,
            },
        )
        .expect("escritura atómica");

        let modified = fs::metadata(&path)
            .expect("metadata")
            .modified()
            .expect("modified");
        assert!(
            timestamps_close(modified, expected),
            "timestamp no preservado: {modified:?} vs {expected:?}"
        );
    }
}
