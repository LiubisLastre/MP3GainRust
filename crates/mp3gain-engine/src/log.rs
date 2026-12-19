//! Libro de registros persistente de la GUI en JSONL versionado.
//!
//! Cada línea es un objeto [`LogEntry`] independiente. El archivo rota por
//! tamaño para acotar el espacio usado y nunca contiene datos de audio ni
//! valores de etiquetas.

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mp3gain_core::{Error, Result};
use serde::{Deserialize, Serialize};

/// Versión del esquema de cada entrada JSONL.
pub const LOG_SCHEMA_VERSION: u32 = 1;

/// Nombre del archivo de registro actual.
pub const LOG_FILE_NAME: &str = "gui.jsonl";

/// Tamaño máximo del archivo actual antes de rotar (1 MiB).
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Número máximo de archivos conservados, incluido el actual.
pub const MAX_LOG_FILES: usize = 3;

/// Límite de caracteres del campo `detail`.
pub const MAX_DETAIL_CHARS: usize = 4096;

/// Límite de caracteres de los campos cortos (`operation`, `code`).
pub const MAX_SHORT_CHARS: usize = 128;

/// Límite de caracteres del campo `path`.
pub const MAX_PATH_CHARS: usize = 1024;

/// Tipo de evento registrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogKind {
    /// Error de análisis, edición, importación o interfaz.
    Error,
    /// Cambio aplicado sobre archivos (ganancia, undo, etiquetas).
    Change,
    /// Resultado de un análisis.
    Analysis,
}

impl LogKind {
    /// Todos los tipos en orden de presentación.
    pub const ALL: [Self; 3] = [Self::Error, Self::Change, Self::Analysis];

    /// Identificador estable en minúsculas.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Change => "change",
            Self::Analysis => "analysis",
        }
    }

    /// Interpreta un identificador de tipo.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "error" => Some(Self::Error),
            "change" => Some(Self::Change),
            "analysis" => Some(Self::Analysis),
            _ => None,
        }
    }
}

/// Entrada individual del libro de registros.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Versión del esquema de la entrada.
    pub schema_version: u32,
    /// Marca de tiempo en segundos desde la época Unix (UTC).
    pub timestamp_unix: u64,
    /// Tipo de evento.
    pub kind: LogKind,
    /// Identificador estable de la operación.
    pub operation: String,
    /// Ruta del archivo afectado, si aplica.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Código corto de resultado (`ok`, `applied`, `error`, ...), si aplica.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Detalle legible acotado, sin datos de audio ni valores de etiquetas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl LogEntry {
    /// Crea una entrada con la marca de tiempo actual y campos saneados.
    #[must_use]
    pub fn new(
        kind: LogKind,
        operation: &str,
        path: Option<&Path>,
        code: Option<&str>,
        detail: Option<&str>,
    ) -> Self {
        Self::with_timestamp(kind, unix_timestamp(), operation, path, code, detail)
    }

    /// Crea una entrada con una marca de tiempo explícita (útil en tests).
    #[must_use]
    pub fn with_timestamp(
        kind: LogKind,
        timestamp_unix: u64,
        operation: &str,
        path: Option<&Path>,
        code: Option<&str>,
        detail: Option<&str>,
    ) -> Self {
        let path = path.map(|value| sanitize(&value.to_string_lossy(), MAX_PATH_CHARS));
        Self {
            schema_version: LOG_SCHEMA_VERSION,
            timestamp_unix,
            kind,
            operation: sanitize(operation, MAX_SHORT_CHARS),
            path: path.filter(|value| !value.is_empty()),
            code: code
                .map(|value| sanitize(value, MAX_SHORT_CHARS))
                .filter(|value| !value.is_empty()),
            detail: detail
                .map(|value| sanitize(value, MAX_DETAIL_CHARS))
                .filter(|value| !value.is_empty()),
        }
    }
}

/// Libro de registros ligado a un archivo JSONL con rotación acotada.
#[derive(Debug, Clone)]
pub struct LogBook {
    path: PathBuf,
    max_bytes: u64,
    max_files: usize,
}

impl LogBook {
    /// Crea un libro con los límites por defecto sobre la ruta indicada.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self::with_limits(path, MAX_LOG_BYTES, MAX_LOG_FILES)
    }

    /// Crea un libro en `<data_dir>/logs/gui.jsonl`.
    #[must_use]
    pub fn for_data_dir(data_dir: &Path) -> Self {
        Self::new(data_dir.join("logs").join(LOG_FILE_NAME))
    }

    /// Crea un libro con límites personalizados.
    ///
    /// `max_bytes` se satura a 1 como mínimo y `max_files` a 1; un valor de 1
    /// significa que solo se conserva el archivo actual, sin copias rotadas.
    #[must_use]
    pub fn with_limits(path: impl Into<PathBuf>, max_bytes: u64, max_files: usize) -> Self {
        Self {
            path: path.into(),
            max_bytes: max_bytes.max(1),
            max_files: max_files.max(1),
        }
    }

    /// Ruta del archivo actual.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Añade una entrada como una línea JSON.
    ///
    /// Crea los directorios padre si faltan y rota el archivo antes de escribir
    /// si fuese a superar `max_bytes`.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si la serialización falla y
    /// [`Error::Io`] ante errores de E/S.
    pub fn append(&self, entry: &LogEntry) -> Result<()> {
        let mut line = serde_json::to_string(entry)
            .map_err(|error| Error::InvalidInput(format!("serializando registro: {error}")))?;
        line.push('\n');
        let parent = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        self.rotate_if_needed(line.len() as u64)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        Ok(())
    }

    /// Lee las entradas más recientes en orden cronológico, hasta `max_entries`.
    ///
    /// Recorre las copias rotadas de la más antigua a la más nueva y se
    /// detiene en `max_entries`. Las líneas corruptas o de una versión
    /// desconocida se omiten sin fallar.
    ///
    /// # Errors
    /// Devuelve [`Error::Io`] si un archivo existente no se puede leer.
    pub fn read_recent(&self, max_entries: usize) -> Result<Vec<LogEntry>> {
        if max_entries == 0 {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for path in self.ordered_paths() {
            let file = match fs::File::open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            for line in BufReader::new(file).lines() {
                let line = line?;
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(entry) = serde_json::from_str::<LogEntry>(trimmed) {
                    if entry.schema_version == LOG_SCHEMA_VERSION {
                        entries.push(entry);
                    }
                }
            }
        }
        if entries.len() > max_entries {
            let excess = entries.len() - max_entries;
            entries.drain(..excess);
        }
        Ok(entries)
    }

    /// Borra el archivo actual y todas sus copias rotadas.
    ///
    /// # Errors
    /// Devuelve [`Error::Io`] si un archivo existente no se puede eliminar.
    pub fn clear(&self) -> Result<()> {
        for path in self.ordered_paths() {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// Rutas en orden cronológico: copias más antiguas primero, actual al final.
    fn ordered_paths(&self) -> Vec<PathBuf> {
        let backups = self.max_files.saturating_sub(1);
        let mut paths: Vec<PathBuf> = (1..=backups)
            .rev()
            .map(|index| self.backup_path(index))
            .collect();
        paths.push(self.path.clone());
        paths
    }

    fn backup_path(&self, index: usize) -> PathBuf {
        let name = self.path.file_name().map_or_else(
            || LOG_FILE_NAME.to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.path.with_file_name(format!("{name}.{index}"))
    }

    fn rotate_if_needed(&self, incoming_len: u64) -> Result<()> {
        let Ok(metadata) = fs::metadata(&self.path) else {
            return Ok(());
        };
        let current_len = metadata.len();
        if current_len >= self.max_bytes
            || current_len.saturating_add(incoming_len) > self.max_bytes
        {
            self.rotate()?;
        }
        Ok(())
    }

    fn rotate(&self) -> Result<()> {
        let backups = self.max_files.saturating_sub(1);
        if backups == 0 {
            fs::remove_file(&self.path)?;
            return Ok(());
        }
        let oldest = self.backup_path(backups);
        match fs::remove_file(&oldest) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        for index in (1..backups).rev() {
            let from = self.backup_path(index);
            let to = self.backup_path(index + 1);
            if from.exists() {
                fs::rename(&from, &to)?;
            }
        }
        fs::rename(&self.path, self.backup_path(1))?;
        Ok(())
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn sanitize(value: &str, max_chars: usize) -> String {
    let mut output = String::new();
    for (index, character) in value.trim().chars().enumerate() {
        if index >= max_chars {
            break;
        }
        if character == '\n' || character == '\r' || character == '\t' {
            output.push(' ');
        } else if !character.is_control() {
            output.push(character);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(sequence: u64) -> LogEntry {
        LogEntry::with_timestamp(
            LogKind::Analysis,
            sequence,
            "analyze_track",
            Some(Path::new(r"C:\music\song.mp3")),
            Some("ok"),
            Some("detalle"),
        )
    }

    #[test]
    fn entries_serialize_kind_lowercase_and_sanitize_fields() {
        let detail = format!("linea 1\nlinea 2\t{}", "x".repeat(MAX_DETAIL_CHARS + 50));
        let entry = LogEntry::with_timestamp(
            LogKind::Error,
            42,
            "session_load\n",
            None,
            Some("session_invalid"),
            Some(&detail),
        );
        let value = serde_json::to_value(&entry).expect("json");
        assert_eq!(
            value["schema_version"],
            serde_json::json!(LOG_SCHEMA_VERSION)
        );
        assert_eq!(value["kind"], serde_json::json!("error"));
        assert_eq!(value["operation"], serde_json::json!("session_load"));
        assert!(value.get("path").is_none());
        let stored = entry.detail.as_deref().expect("detail");
        assert!(stored.chars().count() <= MAX_DETAIL_CHARS);
        assert!(!stored.contains('\n'));
        assert!(!stored.contains('\t'));
        assert_eq!(LogKind::parse("Error"), Some(LogKind::Error));
        assert_eq!(LogKind::parse("analysis"), Some(LogKind::Analysis));
        assert_eq!(LogKind::parse("other"), None);
    }

    #[test]
    fn append_and_read_recent_roundtrip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let book = LogBook::new(dir.path().join("logs").join(LOG_FILE_NAME));
        assert_eq!(book.path(), dir.path().join("logs").join(LOG_FILE_NAME));
        for sequence in 0..5 {
            book.append(&entry(sequence))?;
        }
        let all = book.read_recent(100)?;
        assert_eq!(all.len(), 5);
        assert_eq!(all[0].timestamp_unix, 0);
        assert_eq!(all[4].timestamp_unix, 4);
        let recent = book.read_recent(2)?;
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].timestamp_unix, 3);
        assert_eq!(recent[1].timestamp_unix, 4);
        assert!(book.read_recent(0)?.is_empty());
        let raw = fs::read_to_string(book.path())?;
        assert_eq!(raw.lines().count(), 5);
        assert!(!raw.contains("audio"));
        Ok(())
    }

    #[test]
    fn rotation_keeps_bounded_files_and_newest_entries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let book = LogBook::with_limits(dir.path().join(LOG_FILE_NAME), 200, 3);
        for sequence in 0..30 {
            book.append(&entry(sequence))?;
        }
        assert!(book.path().exists());
        assert!(book.backup_path(1).exists());
        assert!(book.backup_path(2).exists());
        assert!(!book.backup_path(3).exists());
        for index in 0..=2 {
            let path = if index == 0 {
                book.path().to_path_buf()
            } else {
                book.backup_path(index)
            };
            let size = fs::metadata(&path)?.len();
            assert!(size <= 200, "archivo {index} con {size} bytes");
        }
        let entries = book.read_recent(100)?;
        assert!(!entries.is_empty());
        assert_eq!(entries.last().map(|item| item.timestamp_unix), Some(29));
        let recent = book.read_recent(1)?;
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].timestamp_unix, 29);
        Ok(())
    }

    #[test]
    fn clear_removes_current_and_rotated_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let book = LogBook::with_limits(dir.path().join(LOG_FILE_NAME), 120, 3);
        for sequence in 0..20 {
            book.append(&entry(sequence))?;
        }
        assert!(book.path().exists());
        assert!(book.backup_path(1).exists());
        book.clear()?;
        assert!(!book.path().exists());
        assert!(!book.backup_path(1).exists());
        assert!(!book.backup_path(2).exists());
        assert!(book.read_recent(10)?.is_empty());
        book.clear()?;
        Ok(())
    }

    #[test]
    fn corrupt_lines_are_ignored_without_failing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let book = LogBook::new(dir.path().join(LOG_FILE_NAME));
        book.append(&entry(1))?;
        let mut raw = fs::read_to_string(book.path())?;
        raw.push_str("{linea corrupta\n");
        raw.push_str("{\"schema_version\":999,\"timestamp_unix\":0,\"kind\":\"analysis\",\"operation\":\"x\"}\n");
        fs::write(book.path(), raw)?;
        book.append(&entry(2))?;
        let entries = book.read_recent(10)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].timestamp_unix, 1);
        assert_eq!(entries[1].timestamp_unix, 2);
        Ok(())
    }
}
