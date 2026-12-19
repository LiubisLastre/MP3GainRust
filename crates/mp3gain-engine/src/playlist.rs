//! Importación tolerante de listas M3U/M3U8.
//!
//! El parser no modifica archivos: resuelve rutas relativas al directorio de la
//! lista, omite URL y entradas inválidas con avisos, valida que los archivos
//! existan y tengan extensión de audio soportada, y deduplica por ruta

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use mp3gain_core::{Error, Result};

/// Tamaño máximo aceptado para una lista M3U (4 MiB).
pub const MAX_PLAYLIST_BYTES: u64 = 4 * 1024 * 1024;

/// Número máximo de entradas no comentario procesadas de una lista.
pub const MAX_PLAYLIST_ENTRIES: usize = 10_000;

/// Extensiones de audio reconocidas por defecto en listas M3U.
pub const PLAYLIST_AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "mp4", "m4v", "m4p"];

/// Motivo por el que se omitió una entrada de la lista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistWarningKind {
    /// La entrada es una URL o usa un esquema remoto.
    Url,
    /// La ruta no existe o no es un archivo regular.
    Missing,
    /// La extensión no corresponde a un formato de audio soportado.
    Unsupported,
    /// La ruta ya apareció antes en la misma lista.
    Duplicate,
    /// La línea contiene una ruta vacía o inválida.
    Invalid,
    /// Se alcanzó [`MAX_PLAYLIST_ENTRIES`] y se dejó de procesar.
    TooMany,
}

impl PlaylistWarningKind {
    /// Código estable en minúsculas para logs y resúmenes.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::Missing => "missing",
            Self::Unsupported => "unsupported",
            Self::Duplicate => "duplicate",
            Self::Invalid => "invalid",
            Self::TooMany => "too_many",
        }
    }
}

/// Aviso generado al omitir una entrada de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistWarning {
    /// Número de línea original (1-based).
    pub line: usize,
    /// Texto original saneado y acotado.
    pub raw: String,
    /// Motivo de la omisión.
    pub kind: PlaylistWarningKind,
}

impl PlaylistWarning {
    /// Código estable del motivo.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.kind.code()
    }
}

/// Resultado de interpretar una lista M3U/M3U8.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlaylistImport {
    /// Rutas existentes y soportadas en el orden de la lista, sin duplicados.
    pub entries: Vec<PathBuf>,
    /// Avisos por entradas omitidas.
    pub warnings: Vec<PlaylistWarning>,
    /// Número de entradas omitidas (URL, ausentes, no soportadas, duplicadas o inválidas).
    pub skipped: usize,
}

/// `true` si la ruta tiene extensión `.m3u` o `.m3u8` (sin distinguir mayúsculas).
#[must_use]
pub fn is_playlist_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("m3u") || extension.eq_ignore_ascii_case("m3u8")
        })
}

/// Decodifica los bytes de una lista M3U.
///
/// Acepta UTF-8 con o sin BOM, UTF-16 con BOM y, si los bytes no son UTF-8
/// válido, cae a CP1252. Nunca falla por bytes inválidos.
#[must_use]
pub fn decode_m3u(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => decode_cp1252(bytes),
    }
}

/// Carga y analiza una lista desde disco con límite de tamaño.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si la extensión no es `.m3u`/`.m3u8` o el
/// archivo supera [`MAX_PLAYLIST_BYTES`], y [`Error::Io`] ante errores de
/// lectura.
pub fn load_m3u(path: &Path) -> Result<PlaylistImport> {
    if !is_playlist_path(path) {
        return Err(Error::InvalidInput(
            "la lista debe tener extensión .m3u o .m3u8".to_string(),
        ));
    }
    let metadata = fs::metadata(path)?;
    if metadata.len() > MAX_PLAYLIST_BYTES {
        return Err(Error::InvalidInput(format!(
            "lista M3U demasiado grande (máximo {MAX_PLAYLIST_BYTES} bytes)"
        )));
    }
    let bytes = fs::read(path)?;
    parse_m3u(&bytes, path)
}

/// Analiza los bytes de una lista M3U/M3U8 relativa al archivo indicado.
///
/// Las rutas relativas se resuelven respecto al directorio de `playlist_path`.
/// Las líneas vacías, `#EXTM3U`, `#EXTINF`, comentarios y directivas `#` se
/// ignoran. Las URL, rutas ausentes, extensiones no soportadas y duplicados se
/// omiten con un [`PlaylistWarning`].
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si los bytes superan [`MAX_PLAYLIST_BYTES`].
pub fn parse_m3u(bytes: &[u8], playlist_path: &Path) -> Result<PlaylistImport> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_PLAYLIST_BYTES {
        return Err(Error::InvalidInput(format!(
            "lista M3U demasiado grande (máximo {MAX_PLAYLIST_BYTES} bytes)"
        )));
    }
    let text = decode_m3u(bytes);
    let base = playlist_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut import = PlaylistImport::default();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut processed = 0usize;

    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim().trim_start_matches('\u{feff}').trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if processed >= MAX_PLAYLIST_ENTRIES {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::TooMany));
            import.skipped += 1;
            break;
        }
        processed += 1;

        if is_url(line) {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::Url));
            import.skipped += 1;
            continue;
        }
        let Some(path) = resolve_candidate(base, line) else {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::Invalid));
            import.skipped += 1;
            continue;
        };
        if !path.is_file() {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::Missing));
            import.skipped += 1;
            continue;
        }
        if !has_supported_extension(&path) {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::Unsupported));
            import.skipped += 1;
            continue;
        }
        let key = dedupe_key(&path);
        if !seen.insert(key) {
            import
                .warnings
                .push(warning(line_number, line, PlaylistWarningKind::Duplicate));
            import.skipped += 1;
            continue;
        }
        import.entries.push(path);
    }
    Ok(import)
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_cp1252(bytes: &[u8]) -> String {
    const SPECIAL: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}',
        '\u{017D}', '\u{FFFD}', '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9F => SPECIAL[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

fn is_url(line: &str) -> bool {
    if line.len() >= 5 && line[..5].eq_ignore_ascii_case("file:") {
        return true;
    }
    if let Some(index) = line.find("://") {
        let scheme = &line[..index];
        return !scheme.is_empty()
            && scheme
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'));
    }
    false
}

fn strip_quotes(line: &str) -> &str {
    let trimmed = line.trim();
    for quote in ['"', '\''] {
        if trimmed.len() >= 2 && trimmed.starts_with(quote) && trimmed.ends_with(quote) {
            return trimmed[1..trimmed.len() - 1].trim();
        }
    }
    trimmed
}

fn resolve_candidate(base: &Path, line: &str) -> Option<PathBuf> {
    let raw = strip_quotes(line);
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let candidate = resolve_against(base, raw);
    if candidate.is_file() {
        return Some(candidate);
    }
    if raw.contains('\\') {
        let replaced = raw.replace('\\', "/");
        let alternate = resolve_against(base, &replaced);
        if alternate.is_file() {
            return Some(alternate);
        }
    }
    Some(candidate)
}

fn resolve_against(base: &Path, value: &str) -> PathBuf {
    let path = PathBuf::from(value);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn has_supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            PLAYLIST_AUDIO_EXTENSIONS
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

fn dedupe_key(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut key = canonical.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.make_ascii_lowercase();
    }
    key
}

fn warning(line: usize, raw: &str, kind: PlaylistWarningKind) -> PlaylistWarning {
    let sanitized: String = raw
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(160)
        .collect();
    PlaylistWarning {
        line,
        raw: sanitized,
        kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_utf8_bom_cp1252_and_utf16() {
        assert_eq!(decode_m3u(b"\xEF\xBB\xBFa.mp3\r\n"), "a.mp3\r\n");
        assert_eq!(decode_m3u(b"canci\xF3n.mp3"), "canción.mp3");
        assert_eq!(decode_m3u(b"\x80"), "€");
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in "ñ.mp3".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_m3u(&utf16), "ñ.mp3");
    }

    #[test]
    fn parses_relative_entries_ignores_comments_and_warns() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        fs::write(base.join("a.mp3"), b"x")?;
        fs::create_dir(base.join("sub"))?;
        fs::write(base.join("sub/b.m4a"), b"x")?;
        fs::write(base.join("note.txt"), b"x")?;
        let playlist = base.join("list.m3u");
        let text = "#EXTM3U\n#EXTINF:1,Title\na.mp3\n\na.mp3\nsub\\b.m4a\nnote.txt\nmissing.mp3\nhttps://example.com/x.mp3\n";
        let import = parse_m3u(text.as_bytes(), &playlist)?;
        assert_eq!(import.entries.len(), 2);
        assert_eq!(
            import.entries[0].file_name().and_then(|name| name.to_str()),
            Some("a.mp3")
        );
        assert_eq!(
            import.entries[1].file_name().and_then(|name| name.to_str()),
            Some("b.m4a")
        );
        assert_eq!(import.skipped, 4);
        let kinds: Vec<_> = import.warnings.iter().map(|item| item.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PlaylistWarningKind::Duplicate,
                PlaylistWarningKind::Unsupported,
                PlaylistWarningKind::Missing,
                PlaylistWarningKind::Url,
            ]
        );
        let lines: Vec<_> = import.warnings.iter().map(|item| item.line).collect();
        assert_eq!(lines, vec![5, 7, 8, 9]);
        assert_eq!(import.warnings[0].code(), "duplicate");
        assert_eq!(import.warnings[3].code(), "url");
        Ok(())
    }

    #[test]
    fn cp1252_accents_resolve_to_existing_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        let name = "canción.mp3";
        fs::write(base.join(name), b"x")?;
        let import = parse_m3u(b"canci\xF3n.mp3\n", &base.join("list.m3u"))?;
        assert_eq!(import.entries.len(), 1);
        assert_eq!(
            import.entries[0]
                .file_name()
                .and_then(|value| value.to_str()),
            Some(name)
        );
        assert!(import.warnings.is_empty());
        Ok(())
    }

    #[test]
    fn load_m3u_validates_extension_and_size() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        fs::write(base.join("track.mp3"), b"x")?;
        let playlist = base.join("list.m3u8");
        fs::write(&playlist, "track.mp3\n")?;
        let import = load_m3u(&playlist)?;
        assert_eq!(import.entries.len(), 1);
        assert!(is_playlist_path(&playlist));
        assert!(!is_playlist_path(&base.join("list.txt")));

        let bad = base.join("list.txt");
        fs::write(&bad, "")?;
        assert!(matches!(load_m3u(&bad), Err(Error::InvalidInput(_))));

        let oversized_len = usize::try_from(MAX_PLAYLIST_BYTES).expect("cabe en usize") + 1;
        let oversized = vec![b'\n'; oversized_len];
        assert!(matches!(
            parse_m3u(&oversized, &playlist),
            Err(Error::InvalidInput(_))
        ));
        Ok(())
    }
}
