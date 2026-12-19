//! Importación de análisis clásicos guardados por la GUI legada de MP3Gain
//! en archivos `.m3g`/`.csv`.
//!
//! El formato es el producido por la instrucción `Write #` de Visual Basic:
//! hasta siete campos por línea (`ruta`, `nombre`, `fecha`, `tamaño`,
//! `maxAmp`, ganancia de pista y ganancia de álbum), con cadenas entre
//! comillas, fechas `#...#`, números y `?` para valores ausentes.
//!
//! La importación es de solo lectura: valida la ruta resuelta como el legado,
//! exige tamaño exacto y fecha de modificación coherente (tolerancia de 2 s
//! cuando la fecha es interpretable), escanea `global_gain` sin decodificar
//! audio y reconstruye análisis clásicos. Nunca escribe en los archivos de
//! audio.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime};
use mp3gain_core::{
    AlbumAnalysis, AudioCodec, AudioFormat, ChannelLayout, Error, ParseOptions, ProgressStage,
    Result, StreamInfo, TrackAnalysis, WorkControl, db_to_gain_steps,
};
use mp3gain_mp3::{ChunkSink, FrameRef, scan_mp3_with_control};

/// Tamaño máximo admitido para un archivo de análisis legado (8 MiB).
pub const MAX_LEGACY_ANALYSIS_BYTES: u64 = 8 * 1024 * 1024;

/// Número máximo de líneas de análisis procesadas de un archivo.
pub const MAX_LEGACY_ANALYSIS_ENTRIES: usize = 100_000;

/// Extensiones aceptadas para archivos de análisis legados.
pub const LEGACY_ANALYSIS_EXTENSIONS: [&str; 2] = ["m3g", "csv"];

/// Tolerancia en milisegundos al comparar la fecha guardada con el `mtime`.
pub const MTIME_TOLERANCE_MS: i64 = 2_000;

/// Motivo por el que se omitió una entrada del análisis legado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyWarningKind {
    /// La línea no tiene el formato esperado.
    InvalidLine,
    /// La ruta o el nombre de archivo no son utilizables.
    InvalidPath,
    /// El archivo resuelto no existe o no es regular.
    MissingFile,
    /// El archivo existe pero no es MP3.
    UnsupportedFormat,
    /// El tamaño del archivo no coincide con el guardado.
    SizeMismatch,
    /// La fecha de modificación difiere más de la tolerancia permitida.
    MtimeMismatch,
    /// Falta (`?`) o es inválido algún valor de `maxAmp`/ganancias.
    InvalidAnalysis,
    /// No se pudieron escanear los frames MP3.
    ScanFailed,
    /// El archivo ya fue importado en otra línea.
    Duplicate,
    /// Se alcanzó [`MAX_LEGACY_ANALYSIS_ENTRIES`] y se dejó de procesar.
    TooMany,
}

impl LegacyWarningKind {
    /// Código estable en minúsculas para logs y resúmenes.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidLine => "invalid_line",
            Self::InvalidPath => "invalid_path",
            Self::MissingFile => "missing_file",
            Self::UnsupportedFormat => "unsupported_format",
            Self::SizeMismatch => "size_mismatch",
            Self::MtimeMismatch => "mtime_mismatch",
            Self::InvalidAnalysis => "invalid_analysis",
            Self::ScanFailed => "scan_failed",
            Self::Duplicate => "duplicate",
            Self::TooMany => "too_many",
        }
    }
}

/// Aviso generado al omitir una entrada del archivo legado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyWarning {
    /// Número de línea original (1-based).
    pub line: usize,
    /// Texto original saneado y acotado.
    pub raw: String,
    /// Motivo de la omisión.
    pub kind: LegacyWarningKind,
}

impl LegacyWarning {
    /// Código estable del motivo.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.kind.code()
    }
}

/// Pista reconstruida a partir de una entrada válida del análisis legado.
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyImportedTrack {
    /// Número de línea original (1-based).
    pub line: usize,
    /// Ruta resuelta del archivo MP3.
    pub path: PathBuf,
    /// Análisis clásico de pista reconstruido.
    pub track: TrackAnalysis,
    /// Análisis de álbum, solo si todas las entradas comparten la ganancia de álbum.
    pub album: Option<AlbumAnalysis>,
}

/// Resultado de importar un archivo de análisis legado.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LegacyAnalysisImport {
    /// Pistas válidas reconstruidas en el orden del archivo.
    pub tracks: Vec<LegacyImportedTrack>,
    /// Avisos por entradas omitidas.
    pub warnings: Vec<LegacyWarning>,
    /// Número de líneas de entrada omitidas.
    pub skipped: usize,
    /// `true` si se aceptó la ganancia de álbum para todas las pistas importadas.
    pub album_accepted: bool,
}

/// `true` si la ruta tiene extensión `.m3g` o `.csv` (sin distinguir mayúsculas).
#[must_use]
pub fn is_legacy_analysis_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            LEGACY_ANALYSIS_EXTENSIONS
                .iter()
                .any(|candidate| extension.eq_ignore_ascii_case(candidate))
        })
}

/// Carga e importa un archivo de análisis legado desde disco.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si la extensión no es `.m3g`/`.csv` o el
/// archivo supera [`MAX_LEGACY_ANALYSIS_BYTES`], y [`Error::Io`] ante errores
/// de lectura.
pub fn load_legacy_analysis(
    path: &Path,
    parse_options: ParseOptions,
) -> Result<LegacyAnalysisImport> {
    load_legacy_analysis_with_control(path, parse_options, &WorkControl::default())
}

/// Variante de [`load_legacy_analysis()`] con progreso y cancelación
/// cooperativa.
///
/// # Errors
/// Además de los errores de [`load_legacy_analysis()`], devuelve
/// [`Error::Cancelled`] si el control se cancela.
pub fn load_legacy_analysis_with_control(
    path: &Path,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<LegacyAnalysisImport> {
    if !is_legacy_analysis_path(path) {
        return Err(Error::InvalidInput(
            "el archivo de análisis debe tener extensión .m3g o .csv".to_string(),
        ));
    }
    let metadata = fs::metadata(path)?;
    if metadata.len() > MAX_LEGACY_ANALYSIS_BYTES {
        return Err(Error::InvalidInput(format!(
            "archivo de análisis demasiado grande (máximo {MAX_LEGACY_ANALYSIS_BYTES} bytes)"
        )));
    }
    let bytes = fs::read(path)?;
    import_legacy_analysis_with_control(&bytes, path, parse_options, control)
}

/// Importa el contenido de un archivo de análisis legado relativo a
/// `analysis_path`.
///
/// Las rutas relativas se resuelven respecto al directorio del archivo de
/// análisis, reproduciendo la resolución del legado (unidad de la ruta base,
/// separadores `\`, limpieza de `.\` y `..\`).
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si los bytes superan
/// [`MAX_LEGACY_ANALYSIS_BYTES`].
pub fn import_legacy_analysis(
    bytes: &[u8],
    analysis_path: &Path,
    parse_options: ParseOptions,
) -> Result<LegacyAnalysisImport> {
    import_legacy_analysis_with_control(
        bytes,
        analysis_path,
        parse_options,
        &WorkControl::default(),
    )
}

/// Variante de [`import_legacy_analysis()`] con progreso y cancelación.
///
/// El progreso se notifica con la etapa [`ProgressStage::Scan`], `done` como
/// número de entradas procesadas y `total` como el total de entradas no
/// vacías (acotado a [`MAX_LEGACY_ANALYSIS_ENTRIES`]). La cancelación se
/// comprueba entre entradas y durante el escaneo de frames de cada MP3.
///
/// # Errors
/// Además de los errores de [`import_legacy_analysis()`], devuelve
/// [`Error::Cancelled`] si el control se cancela.
pub fn import_legacy_analysis_with_control(
    bytes: &[u8],
    analysis_path: &Path,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<LegacyAnalysisImport> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_LEGACY_ANALYSIS_BYTES {
        return Err(Error::InvalidInput(format!(
            "archivo de análisis demasiado grande (máximo {MAX_LEGACY_ANALYSIS_BYTES} bytes)"
        )));
    }
    let text = crate::playlist::decode_m3u(bytes);
    let base_dir = analysis_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let total_entries = u64::try_from(
        text.lines()
            .filter(|raw| !raw.trim_start_matches('\u{feff}').trim().is_empty())
            .count()
            .min(MAX_LEGACY_ANALYSIS_ENTRIES),
    )
    .unwrap_or(u64::MAX);

    let mut warnings: Vec<LegacyWarning> = Vec::new();
    let mut skipped = 0usize;
    let mut processed = 0usize;
    let mut pending: Vec<PendingTrack> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        control.check_cancelled()?;
        control.report_with_total(
            ProgressStage::Scan,
            processed as u64,
            Some(total_entries),
            0,
        );
        if processed >= MAX_LEGACY_ANALYSIS_ENTRIES {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::TooMany,
            );
            break;
        }
        processed += 1;

        let Some(record) = parse_write_line(line) else {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::InvalidLine,
            );
            continue;
        };

        let Some(resolved) = resolve_legacy_path(base_dir, &record.raw_path, &record.file_name)
        else {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::InvalidPath,
            );
            continue;
        };

        let metadata = match fs::metadata(&resolved) {
            Ok(metadata) if metadata.is_file() => metadata,
            _ => {
                push_warning(
                    &mut warnings,
                    &mut skipped,
                    line_number,
                    line,
                    LegacyWarningKind::MissingFile,
                );
                continue;
            }
        };

        if !has_mp3_extension(&resolved) {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::UnsupportedFormat,
            );
            continue;
        }

        if metadata.len() != record.size {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::SizeMismatch,
            );
            continue;
        }

        if let Some(raw_date) = &record.date_raw {
            if let Some(candidates) = parse_legacy_datetime_candidates(raw_date) {
                if let Ok(modified) = metadata.modified() {
                    let actual = DateTime::<Local>::from(modified).naive_local();
                    let matches = candidates.iter().any(|candidate| {
                        (actual - *candidate).num_milliseconds().abs() <= MTIME_TOLERANCE_MS
                    });
                    if !matches {
                        push_warning(
                            &mut warnings,
                            &mut skipped,
                            line_number,
                            line,
                            LegacyWarningKind::MtimeMismatch,
                        );
                        continue;
                    }
                }
            }
        }

        let (max_amp, track_gain_db, album_gain_db) =
            match (record.max_amp, record.track_gain_db, record.album_gain_db) {
                (Some(max_amp), Some(track_gain), Some(album_gain))
                    if max_amp.is_finite()
                        && max_amp >= 0.0
                        && track_gain.is_finite()
                        && album_gain.is_finite() =>
                {
                    (max_amp, track_gain, album_gain)
                }
                _ => {
                    push_warning(
                        &mut warnings,
                        &mut skipped,
                        line_number,
                        line,
                        LegacyWarningKind::InvalidAnalysis,
                    );
                    continue;
                }
            };
        let Ok(track_steps) = db_to_gain_steps(track_gain_db) else {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::InvalidAnalysis,
            );
            continue;
        };
        if db_to_gain_steps(album_gain_db).is_err() {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::InvalidAnalysis,
            );
            continue;
        }

        let (min_global_gain, max_global_gain, stream) =
            match scan_mp3_for_import(&resolved, parse_options, control) {
                Ok(scan) => scan,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => {
                    push_warning(
                        &mut warnings,
                        &mut skipped,
                        line_number,
                        line,
                        LegacyWarningKind::ScanFailed,
                    );
                    continue;
                }
            };

        if !seen.insert(dedupe_key(&resolved)) {
            push_warning(
                &mut warnings,
                &mut skipped,
                line_number,
                line,
                LegacyWarningKind::Duplicate,
            );
            continue;
        }

        pending.push(PendingTrack {
            line: line_number,
            path: resolved,
            album_gain_db,
            track: TrackAnalysis {
                gain_db: track_gain_db,
                gain_steps: track_steps,
                max_amplitude: max_amp,
                max_global_gain,
                min_global_gain,
                stream: Some(stream),
                loudness: None,
            },
        });
    }
    control.report_with_total(
        ProgressStage::Scan,
        processed as u64,
        Some(total_entries),
        0,
    );

    let mut import = LegacyAnalysisImport {
        tracks: Vec::with_capacity(pending.len()),
        warnings,
        skipped,
        album_accepted: false,
    };
    let Some(first) = pending.first() else {
        return Ok(import);
    };

    let first_album_gain = first.album_gain_db;
    let album_consistent = pending
        .iter()
        .all(|entry| (entry.album_gain_db - first_album_gain).abs() <= 1e-6);
    let album = if album_consistent {
        db_to_gain_steps(first_album_gain).ok().map(|steps| {
            let mut max_peak = 0.0_f64;
            let mut max_global_gain = 0u8;
            let mut min_global_gain = 255u8;
            for entry in &pending {
                max_peak = max_peak.max(entry.track.max_amplitude / 32_768.0);
                max_global_gain = max_global_gain.max(entry.track.max_global_gain);
                min_global_gain = min_global_gain.min(entry.track.min_global_gain);
            }
            AlbumAnalysis {
                gain_db: first_album_gain,
                gain_steps: steps,
                max_peak,
                max_global_gain,
                min_global_gain,
                loudness: None,
            }
        })
    } else {
        None
    };
    import.album_accepted = album.is_some();
    for entry in pending {
        import.tracks.push(LegacyImportedTrack {
            line: entry.line,
            path: entry.path,
            track: entry.track,
            album,
        });
    }
    Ok(import)
}

#[derive(Debug, Clone)]
struct PendingTrack {
    line: usize,
    path: PathBuf,
    track: TrackAnalysis,
    album_gain_db: f64,
}

#[derive(Debug)]
struct LegacyFields {
    raw_path: String,
    file_name: String,
    date_raw: Option<String>,
    size: u64,
    max_amp: Option<f64>,
    track_gain_db: Option<f64>,
    album_gain_db: Option<f64>,
    field_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RawField {
    Quoted(String),
    Date(String),
    Bare(String),
}

fn parse_write_line(line: &str) -> Option<LegacyFields> {
    let mut best: Option<LegacyFields> = None;
    for comma_space_only in [true, false] {
        let Some(fields) = tokenize_write_line(line, comma_space_only) else {
            continue;
        };
        let Some(parsed) = interpret_fields(fields) else {
            continue;
        };
        if best
            .as_ref()
            .is_none_or(|current| parsed.field_count > current.field_count)
        {
            best = Some(parsed);
        }
    }
    best
}

fn tokenize_write_line(line: &str, comma_space_only: bool) -> Option<Vec<RawField>> {
    let chars: Vec<char> = line.chars().collect();
    let length = chars.len();
    let mut index = 0usize;
    let mut fields = Vec::new();
    loop {
        while index < length && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= length {
            break;
        }
        let field = match chars[index] {
            '"' => {
                index += 1;
                let mut value = String::new();
                let mut closed = false;
                while index < length {
                    let current = chars[index];
                    if current == '"' {
                        if index + 1 < length && chars[index + 1] == '"' {
                            value.push('"');
                            index += 2;
                        } else {
                            index += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        value.push(current);
                        index += 1;
                    }
                }
                if !closed {
                    return None;
                }
                RawField::Quoted(value)
            }
            '#' => {
                index += 1;
                let start = index;
                while index < length && chars[index] != '#' {
                    index += 1;
                }
                if index >= length {
                    return None;
                }
                let value: String = chars[start..index].iter().collect();
                index += 1;
                RawField::Date(value)
            }
            _ => {
                let start = index;
                while index < length {
                    if chars[index] == ',' {
                        let separator = if comma_space_only {
                            chars.get(index + 1).is_none_or(|next| next.is_whitespace())
                        } else {
                            true
                        };
                        if separator {
                            break;
                        }
                    }
                    index += 1;
                }
                let value: String = chars[start..index].iter().collect();
                RawField::Bare(value.trim().to_string())
            }
        };
        while index < length && chars[index].is_whitespace() {
            index += 1;
        }
        if index < length {
            if chars[index] == ',' {
                index += 1;
            } else {
                return None;
            }
        }
        fields.push(field);
    }
    Some(fields)
}

fn interpret_fields(fields: Vec<RawField>) -> Option<LegacyFields> {
    if !(4..=7).contains(&fields.len()) {
        return None;
    }
    let raw_path = string_field(&fields[0])?;
    let file_name = string_field(&fields[1])?;
    let date_raw = match &fields[2] {
        RawField::Date(value) => (!is_missing(value)).then(|| value.clone()),
        RawField::Quoted(value) | RawField::Bare(value) => {
            (!is_missing(value) && !value.trim().is_empty()).then(|| value.clone())
        }
    };
    let size = parse_size_field(&fields[3])?;
    let field_count = fields.len();
    Some(LegacyFields {
        raw_path,
        file_name,
        date_raw,
        size,
        max_amp: parse_optional_number(fields.get(4)),
        track_gain_db: parse_optional_number(fields.get(5)),
        album_gain_db: parse_optional_number(fields.get(6)),
        field_count,
    })
}

fn string_field(field: &RawField) -> Option<String> {
    match field {
        RawField::Quoted(value) | RawField::Bare(value) => Some(value.clone()),
        RawField::Date(_) => None,
    }
}

fn is_missing(value: &str) -> bool {
    value.trim() == "?"
}

fn parse_size_field(field: &RawField) -> Option<u64> {
    let raw = match field {
        RawField::Bare(value) | RawField::Quoted(value) => value.trim(),
        RawField::Date(_) => return None,
    };
    if raw.is_empty() || raw == "?" {
        return None;
    }
    if let Ok(value) = raw.parse::<u64>() {
        return Some(value);
    }
    let normalized = raw.replace(',', ".");
    let value = normalized.parse::<f64>().ok()?;
    if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= 9_007_199_254_740_992.0
    {
        Some(value as u64)
    } else {
        None
    }
}

fn parse_optional_number(field: Option<&RawField>) -> Option<f64> {
    let field = field?;
    let raw = match field {
        RawField::Quoted(value) | RawField::Bare(value) => value.trim(),
        RawField::Date(_) => return None,
    };
    if raw.is_empty() || raw == "?" {
        return None;
    }
    let normalized = raw.replace(',', ".");
    let value = normalized.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

fn resolve_legacy_path(base_dir: &Path, raw_path: &str, file_name: &str) -> Option<PathBuf> {
    let trimmed = file_name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains(['/', '\\']) {
        return None;
    }
    let raw = raw_path.trim();
    let normalized_raw = raw.replace('\\', "/");
    let windows_absolute = has_windows_drive(&normalized_raw) || normalized_raw.starts_with("//");
    let joined = if windows_absolute {
        PathBuf::from(raw)
    } else if normalized_raw.starts_with('/') {
        root_relative_path(base_dir, &normalized_raw)
    } else {
        base_dir.join(&normalized_raw)
    };
    let cleaned = clean_path_components(&joined);
    Some(cleaned.join(file_name))
}

fn has_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

#[cfg(windows)]
fn root_relative_path(base_dir: &Path, normalized_raw: &str) -> PathBuf {
    let base = base_dir.to_string_lossy();
    let bytes = base.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let mut value = String::from(&base[..2]);
        value.push_str(&normalized_raw.replace('/', "\\"));
        PathBuf::from(value)
    } else {
        PathBuf::from(normalized_raw)
    }
}

#[cfg(not(windows))]
fn root_relative_path(_base_dir: &Path, normalized_raw: &str) -> PathBuf {
    PathBuf::from(normalized_raw)
}

fn clean_path_components(path: &Path) -> PathBuf {
    let mut cleaned = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(cleaned.components().next_back(), Some(Component::Normal(_))) {
                    cleaned.pop();
                }
            }
            other => cleaned.push(other.as_os_str()),
        }
    }
    cleaned
}

fn has_mp3_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
}

fn dedupe_key(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut key = canonical.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.make_ascii_lowercase();
    }
    key
}

fn push_warning(
    warnings: &mut Vec<LegacyWarning>,
    skipped: &mut usize,
    line: usize,
    raw: &str,
    kind: LegacyWarningKind,
) {
    warnings.push(LegacyWarning {
        line,
        raw: sanitize_raw(raw),
        kind,
    });
    *skipped += 1;
}

fn sanitize_raw(line: &str) -> String {
    line.chars()
        .filter(|character| !character.is_control())
        .take(256)
        .collect()
}

struct LegacyScanSink {
    min_global_gain: u8,
    max_global_gain: u8,
    first_header: Option<mp3gain_mp3::FrameHeader>,
    audio_frames: u64,
}

impl LegacyScanSink {
    fn new() -> Self {
        Self {
            min_global_gain: 255,
            max_global_gain: 0,
            first_header: None,
            audio_frames: 0,
        }
    }
}

impl ChunkSink for LegacyScanSink {
    fn raw(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
        if frame.index == 0 && frame.is_info_tag {
            return Ok(());
        }
        self.audio_frames += 1;
        if self.first_header.is_none() {
            self.first_header = Some(frame.header);
        }
        let (min, max) = frame.header.gain_min_max(frame.bytes)?;
        if min < self.min_global_gain {
            self.min_global_gain = min;
        }
        if max > self.max_global_gain {
            self.max_global_gain = max;
        }
        Ok(())
    }
}

fn scan_mp3_for_import(
    path: &Path,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<(u8, u8, StreamInfo)> {
    let file = File::open(path)?;
    let mut sink = LegacyScanSink::new();
    let scan_control = WorkControl::cancellation_only(control.cancel_token().clone());
    scan_mp3_with_control(file, parse_options, &mut sink, &scan_control)?;
    let header = sink.first_header.ok_or(Error::NoValidFrames)?;
    if sink.audio_frames == 0 {
        return Err(Error::NoValidFrames);
    }
    let channels = header.channels();
    let stream = StreamInfo {
        format: AudioFormat::Mp3,
        codec: AudioCodec::MpegLayer3,
        sample_rate: header.sample_rate,
        channels,
        channel_layout: ChannelLayout::from_channels(channels),
        decode_channels: channels,
        sample_count: None,
    };
    Ok((sink.min_global_gain, sink.max_global_gain, stream))
}

fn parse_legacy_datetime_candidates(raw: &str) -> Option<Vec<NaiveDateTime>> {
    let normalized = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase();
    if normalized.is_empty() {
        return None;
    }
    const DATETIME_FORMATS: &[&str] = &[
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %I:%M:%S %p",
        "%m/%d/%Y %H:%M:%S",
        "%m/%d/%Y %I:%M:%S %p",
        "%d/%m/%Y %H:%M:%S",
        "%d/%m/%Y %I:%M:%S %p",
        "%d.%m.%Y %H:%M:%S",
        "%d.%m.%Y %I:%M:%S %p",
        "%m/%d/%y %H:%M:%S",
        "%m/%d/%y %I:%M:%S %p",
        "%d/%m/%y %H:%M:%S",
        "%d/%m/%y %I:%M:%S %p",
    ];
    const DATE_FORMATS: &[&str] = &[
        "%Y-%m-%d", "%m/%d/%Y", "%d/%m/%Y", "%d.%m.%Y", "%m/%d/%y", "%d/%m/%y",
    ];
    let mut candidates = Vec::new();
    for format in DATETIME_FORMATS {
        if let Ok(value) = NaiveDateTime::parse_from_str(&normalized, format) {
            if !candidates.contains(&value) {
                candidates.push(value);
            }
        }
    }
    if candidates.is_empty() {
        for format in DATE_FORMATS {
            if let Ok(date) = NaiveDate::parse_from_str(&normalized, format) {
                if let Some(value) = date.and_hms_opt(0, 0, 0) {
                    if !candidates.contains(&value) {
                        candidates.push(value);
                    }
                }
            }
        }
    }
    (!candidates.is_empty()).then_some(candidates)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn fixture_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus/fixtures/cbr_128_stereo_44100.mp3")
    }

    fn copy_fixture(dir: &Path, relative: &str) -> PathBuf {
        let target = dir.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("crear carpeta");
        }
        fs::copy(fixture_path(), &target).expect("copiar fixture");
        target
    }

    fn local_date(metadata: &fs::Metadata, format: &str) -> String {
        let modified = metadata.modified().expect("mtime");
        DateTime::<Local>::from(modified)
            .naive_local()
            .format(format)
            .to_string()
    }

    fn write_analysis(path: &Path, content: &str) {
        let mut file = File::create(path).expect("crear análisis");
        file.write_all(content.as_bytes()).expect("escribir");
    }

    fn record_line(
        raw_path: &str,
        name: &str,
        date: &str,
        size: u64,
        max_amp: &str,
        track: &str,
        album: &str,
    ) -> String {
        format!("\"{raw_path}\", \"{name}\", #{date}#, {size}, {max_amp}, {track}, {album}\r\n")
    }

    #[test]
    fn imports_vb_records_with_relative_paths_and_scans_global_gain() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "album/track.mp3");
        let original = fs::read(&mp3).expect("bytes originales");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let date = local_date(&metadata, "%Y-%m-%d %H:%M:%S");
        let analysis_path = dir.path().join("saved.m3g");
        let line = record_line(
            r".\album",
            "track.mp3",
            &date,
            metadata.len(),
            "16384.125",
            "-5.432",
            "-4.5",
        );
        write_analysis(&analysis_path, &line);

        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1);
        assert_eq!(import.skipped, 0);
        assert!(import.warnings.is_empty());
        assert!(import.album_accepted);
        let entry = &import.tracks[0];
        assert_eq!(entry.line, 1);
        assert_eq!(
            fs::canonicalize(&entry.path).expect("resolver"),
            fs::canonicalize(&mp3).expect("resolver")
        );
        assert_eq!(entry.track.gain_db, -5.432);
        assert_eq!(
            entry.track.gain_steps,
            db_to_gain_steps(-5.432).expect("pasos")
        );
        assert_eq!(entry.track.max_amplitude, 16_384.125);
        assert!(entry.track.loudness.is_none());
        let (min_gain, max_gain) = mp3gain_mp3::scan_gain_limits_file(&mp3).expect("límites");
        assert_eq!(entry.track.min_global_gain, min_gain);
        assert_eq!(entry.track.max_global_gain, max_gain);
        let stream = entry.track.stream.expect("stream");
        assert_eq!(stream.format, AudioFormat::Mp3);
        assert_eq!(stream.sample_rate, 44_100);
        assert_eq!(stream.channels, 2);
        let album = entry.album.expect("álbum");
        assert_eq!(album.gain_db, -4.5);
        assert_eq!(
            album.gain_steps,
            db_to_gain_steps(-4.5).expect("pasos álbum")
        );
        assert!((album.max_peak - 16_384.125 / 32_768.0).abs() < 1e-12);
        assert_eq!(fs::read(&mp3).expect("bytes tras importar"), original);
    }

    #[test]
    fn resolves_parent_relative_paths_like_legacy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "music/song.mp3");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let date = local_date(&metadata, "%d/%m/%Y %H:%M:%S");
        let analysis_dir = dir.path().join("lists");
        fs::create_dir_all(&analysis_dir).expect("carpeta");
        let analysis_path = analysis_dir.join("old.csv");
        let line = record_line(
            r"..\music",
            "song.mp3",
            &date,
            metadata.len(),
            "12000",
            "1.25",
            "0.0",
        );
        write_analysis(&analysis_path, &line);
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1, "avisos: {:?}", import.warnings);
        assert_eq!(
            fs::canonicalize(&import.tracks[0].path).expect("resolver"),
            fs::canonicalize(&mp3).expect("resolver")
        );
    }

    #[test]
    fn skips_invalid_entries_with_warnings_and_keeps_valid_ones() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "track.mp3");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let date = local_date(&metadata, "%Y-%m-%d %H:%M:%S");
        let text_file = dir.path().join("note.txt");
        fs::write(&text_file, b"texto").expect("txt");
        let txt_metadata = fs::metadata(&text_file).expect("metadata txt");
        let missing_line = record_line(
            ".",
            "missing.mp3",
            &date,
            metadata.len(),
            "1000",
            "-1.0",
            "-1.0",
        );
        let size_line = record_line(
            ".",
            "track.mp3",
            &date,
            metadata.len() + 1,
            "1000",
            "-1.0",
            "-1.0",
        );
        let mtime_line = record_line(
            ".",
            "track.mp3",
            "2001-01-01 00:00:00",
            metadata.len(),
            "1000",
            "-1.0",
            "-1.0",
        );
        let unsupported_line = record_line(
            ".",
            "note.txt",
            &local_date(&txt_metadata, "%Y-%m-%d %H:%M:%S"),
            txt_metadata.len(),
            "1000",
            "-1.0",
            "-1.0",
        );
        let invalid_analysis_line =
            record_line(".", "track.mp3", &date, metadata.len(), "1000", "?", "-1.0");
        let valid_line = record_line(
            ".",
            "track.mp3",
            &date,
            metadata.len(),
            "1000",
            "-2.5",
            "-2.5",
        );
        let duplicate_line = record_line(
            ".",
            "track.mp3",
            &date,
            metadata.len(),
            "1000",
            "-2.5",
            "-2.5",
        );
        let content = format!(
            "{missing_line}{size_line}{mtime_line}{unsupported_line}{invalid_analysis_line}not a valid record\n{valid_line}{duplicate_line}"
        );
        let analysis_path = dir.path().join("mixed.m3g");
        write_analysis(&analysis_path, &content);

        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1);
        let kinds: Vec<LegacyWarningKind> = import.warnings.iter().map(|w| w.kind).collect();
        assert_eq!(
            kinds,
            vec![
                LegacyWarningKind::MissingFile,
                LegacyWarningKind::SizeMismatch,
                LegacyWarningKind::MtimeMismatch,
                LegacyWarningKind::UnsupportedFormat,
                LegacyWarningKind::InvalidAnalysis,
                LegacyWarningKind::InvalidLine,
                LegacyWarningKind::Duplicate,
            ]
        );
        assert_eq!(import.skipped, 7);
        assert_eq!(import.warnings[5].line, 6);
    }

    #[test]
    fn accepts_album_gain_only_when_all_entries_share_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = copy_fixture(dir.path(), "a.mp3");
        let second = copy_fixture(dir.path(), "b.mp3");
        let first_meta = fs::metadata(&first).expect("metadata");
        let second_meta = fs::metadata(&second).expect("metadata");
        let first_line = record_line(
            ".",
            "a.mp3",
            &local_date(&first_meta, "%Y-%m-%d %H:%M:%S"),
            first_meta.len(),
            "10000",
            "-1.0",
            "-3.0",
        );
        let second_line = record_line(
            ".",
            "b.mp3",
            &local_date(&second_meta, "%Y-%m-%d %H:%M:%S"),
            second_meta.len(),
            "20000",
            "-2.0",
            "-3.0",
        );
        let consistent_path = dir.path().join("consistent.m3g");
        write_analysis(&consistent_path, &format!("{first_line}{second_line}"));
        let import =
            load_legacy_analysis(&consistent_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 2);
        assert!(import.album_accepted);
        let album = import.tracks[0].album.expect("álbum");
        assert_eq!(album.gain_db, -3.0);
        assert_eq!(import.tracks[1].album.expect("álbum"), album);
        assert!((album.max_peak - 20_000.0 / 32_768.0).abs() < 1e-12);
        assert!(import.tracks.iter().all(|track| track.album.is_some()));

        let second_line = record_line(
            ".",
            "b.mp3",
            &local_date(&second_meta, "%Y-%m-%d %H:%M:%S"),
            second_meta.len(),
            "20000",
            "-2.0",
            "-4.0",
        );
        let inconsistent_path = dir.path().join("inconsistent.m3g");
        write_analysis(&inconsistent_path, &format!("{first_line}{second_line}"));
        let import =
            load_legacy_analysis(&inconsistent_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 2);
        assert!(!import.album_accepted);
        assert!(import.tracks.iter().all(|track| track.album.is_none()));
    }

    #[test]
    fn decodes_cp1252_bom_and_tolerates_missing_dates_and_quoted_question_marks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "canción.mp3");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let line = format!(
            "\".\", \"canci\u{00F3}n.mp3\", ?, {}, 9000, -1.0, \"?\"\r\n",
            metadata.len()
        );
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend(line.as_bytes());
        let analysis_path = dir.path().join("bom.csv");
        let mut file = File::create(&analysis_path).expect("crear");
        file.write_all(&bytes).expect("escribir");
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert!(import.tracks.is_empty());
        assert_eq!(import.warnings.len(), 1);
        assert_eq!(import.warnings[0].kind, LegacyWarningKind::InvalidAnalysis);

        let cp1252_line: Vec<u8> = {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(b"\"\", \"canci\xF3n.mp3\", , ");
            bytes.extend_from_slice(metadata.len().to_string().as_bytes());
            bytes.extend_from_slice(b", 9000, -1.0, -0.5\r\n");
            bytes
        };
        let analysis_path = dir.path().join("cp1252.m3g");
        fs::write(&analysis_path, cp1252_line).expect("escribir cp1252");
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1, "avisos: {:?}", import.warnings);
        assert_eq!(
            import.tracks[0].path.file_name().expect("nombre"),
            "canción.mp3"
        );
    }

    #[test]
    fn parses_numeric_commas_no_space_delimiters_and_various_dates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "german.mp3");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let naive = DateTime::<Local>::from(metadata.modified().expect("mtime")).naive_local();
        let date = naive.format("%d.%m.%Y %H:%M:%S").to_string();
        let analysis_path = dir.path().join("german.m3g");
        let line = format!(
            "\".\",\"german.mp3\",#{date}#,{},\"5000,5\",\"-2,25\",\"-1,5\"\r\n",
            metadata.len()
        );
        write_analysis(&analysis_path, &line);
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1, "avisos: {:?}", import.warnings);
        assert_eq!(import.tracks[0].track.max_amplitude, 5000.5);
        assert_eq!(import.tracks[0].track.gain_db, -2.25);
        assert_eq!(import.tracks[0].album.expect("álbum").gain_db, -1.5);

        let analysis_path = dir.path().join("nospace.csv");
        let line = format!(
            "\".\",\"german.mp3\",#{date}#,{},{},-2.25,-1.5\r\n",
            metadata.len(),
            5000.5_f64
        );
        write_analysis(&analysis_path, &line);
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1, "avisos: {:?}", import.warnings);
        assert_eq!(import.tracks[0].track.max_amplitude, 5000.5);

        let analysis_path = dir.path().join("locale-date.m3g");
        let date = naive.format("%m/%d/%Y %I:%M:%S %p").to_string();
        let line = record_line(
            ".",
            "german.mp3",
            &date,
            metadata.len(),
            "5000",
            "-1.0",
            "-1.0",
        );
        write_analysis(&analysis_path, &line);
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert_eq!(import.tracks.len(), 1, "avisos: {:?}", import.warnings);
    }

    #[test]
    fn validates_extension_size_limit_and_field_syntax() {
        let dir = tempfile::tempdir().expect("tempdir");
        let not_legacy = dir.path().join("file.txt");
        fs::write(&not_legacy, b"x").expect("archivo");
        assert!(matches!(
            load_legacy_analysis(&not_legacy, ParseOptions::default()),
            Err(Error::InvalidInput(_))
        ));
        assert!(is_legacy_analysis_path(Path::new("analysis.M3G")));
        assert!(is_legacy_analysis_path(Path::new("analysis.csv")));
        assert!(!is_legacy_analysis_path(Path::new("analysis.m3u")));

        let analysis_path = dir.path().join("bad.m3g");
        write_analysis(
            &analysis_path,
            "\"solo\", \"dos\", #2020-01-01 00:00:00#\r\n\"unterminated\r\n",
        );
        let import =
            load_legacy_analysis(&analysis_path, ParseOptions::default()).expect("importar");
        assert!(import.tracks.is_empty());
        assert_eq!(import.warnings.len(), 2);
        assert!(
            import
                .warnings
                .iter()
                .all(|warning| warning.kind == LegacyWarningKind::InvalidLine)
        );

        let oversized = vec![b'a'; usize::try_from(MAX_LEGACY_ANALYSIS_BYTES).unwrap() + 1];
        assert!(matches!(
            import_legacy_analysis(&oversized, Path::new("x.m3g"), ParseOptions::default()),
            Err(Error::InvalidInput(_))
        ));
    }

    #[test]
    fn controlled_import_reports_line_progress_and_cancels() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = copy_fixture(dir.path(), "track.mp3");
        let metadata = fs::metadata(&mp3).expect("metadata");
        let date = local_date(&metadata, "%Y-%m-%d %H:%M:%S");
        let analysis_path = dir.path().join("progress.m3g");
        let line = record_line(
            ".",
            "track.mp3",
            &date,
            metadata.len(),
            "16384",
            "-5.0",
            "-5.0",
        );
        let mut content = line.clone();
        content.push_str(&line);
        write_analysis(&analysis_path, &content);

        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&events);
        let callback: mp3gain_core::ProgressCallback =
            std::sync::Arc::new(move |progress| sink.lock().expect("lock").push(progress));
        let control = WorkControl::new(mp3gain_core::CancelToken::new(), Some(callback));
        let import =
            load_legacy_analysis_with_control(&analysis_path, ParseOptions::default(), &control)
                .expect("importar");
        assert_eq!(import.tracks.len(), 1);
        assert_eq!(import.skipped, 1);
        let recorded = events.lock().expect("lock").clone();
        assert!(!recorded.is_empty());
        assert!(
            recorded
                .iter()
                .all(|progress| progress.stage == ProgressStage::Scan)
        );
        assert!(
            recorded
                .windows(2)
                .all(|window| window[0].done <= window[1].done)
        );
        assert_eq!(
            recorded.last().copied().map(|progress| progress.done),
            Some(2)
        );
        assert_eq!(recorded.last().and_then(|progress| progress.total), Some(2));

        let token = mp3gain_core::CancelToken::new();
        token.cancel();
        let control = WorkControl::cancellation_only(token);
        assert!(matches!(
            load_legacy_analysis_with_control(&analysis_path, ParseOptions::default(), &control),
            Err(Error::Cancelled)
        ));

        let token = mp3gain_core::CancelToken::new();
        let token_from_callback = token.clone();
        let callback: mp3gain_core::ProgressCallback =
            std::sync::Arc::new(move |progress: mp3gain_core::Progress| {
                if progress.done == 0 {
                    token_from_callback.cancel();
                }
            });
        let control = WorkControl::new(token, Some(callback));
        assert!(matches!(
            load_legacy_analysis_with_control(&analysis_path, ParseOptions::default(), &control),
            Err(Error::Cancelled)
        ));
    }
}
