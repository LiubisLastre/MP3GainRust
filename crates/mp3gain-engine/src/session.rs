//! Sesión de análisis versionada (`mp3gain-session`, esquema 1).
//!
//! La sesión reutiliza análisis de pista y álbum entre CLI y GUI sin volver a
//! decodificar audio. No embebe audio ni escribe archivos de audio: solo lee
//! metadatos para validar tamaño y fecha de modificación de cada entrada.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, AudioCodec, AudioFormat, ChannelLayout, Error, LoudnessMetrics,
    ParseOptions, Result, StreamInfo, TargetLoudness, TrackAnalysis,
};
use serde::{Deserialize, Serialize};

use crate::format::FormatRegistry;
use crate::workflow::{
    AnalysisRequest, BatchControl, PrecomputedAnalysis, TargetVolume, analyze_paths_with_formats,
};

/// Identificador del formato de archivo de sesión.
pub const SESSION_FORMAT: &str = "mp3gain-session";
/// Versión del esquema de sesión soportada.
pub const SESSION_SCHEMA_VERSION: u32 = 1;

/// Estado de una entrada de sesión frente al archivo en disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEntryStatus {
    /// El archivo existe y su tamaño y fecha coinciden con la sesión.
    Valid,
    /// El archivo no existe o no se puede consultar.
    Missing,
    /// El tamaño del archivo cambió respecto a la sesión.
    SizeMismatch {
        /// Tamaño guardado en la sesión.
        expected: u64,
        /// Tamaño actual en disco.
        actual: u64,
    },
    /// La fecha de modificación cambió respecto a la sesión.
    Modified {
        /// Marca de tiempo guardada (segundos Unix).
        expected: i64,
        /// Marca de tiempo actual (segundos Unix).
        actual: i64,
    },
}

/// Entrada de una sesión de análisis.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEntry {
    /// Ruta del archivo analizado.
    pub path: PathBuf,
    /// Tamaño del archivo en bytes cuando se analizó.
    pub size_bytes: u64,
    /// Fecha de modificación en segundos Unix, si se pudo obtener.
    pub mtime_unix: Option<i64>,
    /// Información de flujo detectada, si el backend la conoce.
    pub stream: Option<StreamInfo>,
    /// Análisis de pista, si se completó.
    pub track: Option<TrackAnalysis>,
    /// Identificador opcional del grupo de álbum.
    pub album_group: Option<String>,
    /// Análisis de álbum del grupo, si existe.
    pub album: Option<AlbumAnalysis>,
}

impl SessionEntry {
    /// Crea una entrada capturando tamaño y fecha del archivo en disco.
    ///
    /// # Errors
    /// Devuelve un error de E/S si no se pueden leer los metadatos del archivo.
    pub fn capture(
        path: &Path,
        track: Option<&TrackAnalysis>,
        album_group: Option<&str>,
        album: Option<&AlbumAnalysis>,
    ) -> Result<Self> {
        let metadata = fs::metadata(path)?;
        let mtime_unix = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_secs()).ok());
        Ok(Self {
            path: path.to_path_buf(),
            size_bytes: metadata.len(),
            mtime_unix,
            stream: track.and_then(|track| track.stream),
            track: track.copied(),
            album_group: album_group.map(str::to_string),
            album: album.copied(),
        })
    }

    /// Compara la entrada con el archivo actual en disco.
    #[must_use]
    pub fn status(&self) -> SessionEntryStatus {
        match fs::metadata(&self.path) {
            Err(_) => SessionEntryStatus::Missing,
            Ok(metadata) => {
                let actual = metadata.len();
                if actual != self.size_bytes {
                    return SessionEntryStatus::SizeMismatch {
                        expected: self.size_bytes,
                        actual,
                    };
                }
                let actual_mtime = metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .and_then(|duration| i64::try_from(duration.as_secs()).ok());
                match (self.mtime_unix, actual_mtime) {
                    (Some(expected), Some(actual)) if expected != actual => {
                        SessionEntryStatus::Modified { expected, actual }
                    }
                    _ => SessionEntryStatus::Valid,
                }
            }
        }
    }
}

/// Aviso producido al validar o reutilizar una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionWarning {
    /// La ruta solicitada no existe en la sesión; se reanaliza.
    MissingEntry {
        /// Ruta solicitada.
        path: PathBuf,
    },
    /// La entrada apunta a un archivo ausente; se reanaliza o falla.
    MissingFile {
        /// Ruta de la entrada.
        path: PathBuf,
    },
    /// El tamaño del archivo cambió; la entrada se descarta y se reanaliza.
    SizeMismatch {
        /// Ruta de la entrada.
        path: PathBuf,
        /// Tamaño guardado.
        expected: u64,
        /// Tamaño actual.
        actual: u64,
    },
    /// La fecha del archivo cambió; la entrada se descarta y se reanaliza.
    ModifiedFile {
        /// Ruta de la entrada.
        path: PathBuf,
    },
    /// La entrada no tiene un análisis utilizable en el modo de la sesión.
    MissingAnalysis {
        /// Ruta de la entrada.
        path: PathBuf,
    },
    /// El análisis de álbum no se pudo reutilizar y se recalculó completo.
    AlbumRecomputed {
        /// Rutas del álbum recalculado.
        paths: Vec<PathBuf>,
    },
}

impl SessionWarning {
    /// Ruta principal asociada al aviso.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::MissingEntry { path }
            | Self::MissingFile { path }
            | Self::SizeMismatch { path, .. }
            | Self::ModifiedFile { path }
            | Self::MissingAnalysis { path } => path,
            Self::AlbumRecomputed { paths } => paths
                .first()
                .map_or_else(|| Path::new(""), PathBuf::as_path),
        }
    }

    /// Identificador estable del tipo de aviso para i18n y diagnósticos.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::MissingEntry { .. } => "session_entry_missing",
            Self::MissingFile { .. } => "session_entry_missing_file",
            Self::SizeMismatch { .. } => "session_entry_size_mismatch",
            Self::ModifiedFile { .. } => "session_entry_modified",
            Self::MissingAnalysis { .. } => "session_entry_missing_analysis",
            Self::AlbumRecomputed { .. } => "session_album_recomputed",
        }
    }
}

/// Sesión de análisis completa.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Modo de análisis usado para todos los análisis de la sesión.
    pub analysis_mode: AnalysisMode,
    /// Volumen objetivo clásico (relevante en modo clásico).
    pub target_volume: TargetVolume,
    /// Objetivo LUFS (relevante en modo R128).
    pub target_loudness: TargetLoudness,
    /// Entradas en el orden en que se guardaron.
    pub entries: Vec<SessionEntry>,
}

/// Resultado de construir un análisis precomputado a partir de una sesión.
#[derive(Debug, Clone)]
pub struct SessionPrecomputed {
    /// Análisis precomputado alineado con las rutas solicitadas.
    pub precomputed: PrecomputedAnalysis,
    /// Avisos sobre entradas inválidas o recalculadas.
    pub warnings: Vec<SessionWarning>,
    /// Número de entradas reutilizadas sin decodificar audio.
    pub reused: usize,
    /// Número de archivos reanalizados porque faltaba una entrada válida.
    pub recomputed: usize,
}

impl Session {
    /// Crea una sesión vacía con el modo y los objetivos indicados.
    #[must_use]
    pub const fn new(
        analysis_mode: AnalysisMode,
        target_volume: TargetVolume,
        target_loudness: TargetLoudness,
    ) -> Self {
        Self {
            analysis_mode,
            target_volume,
            target_loudness,
            entries: Vec::new(),
        }
    }

    /// Serializa la sesión como JSON legible y determinista.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si la sesión contiene valores no
    /// finitos que JSON no puede representar.
    pub fn to_json(&self) -> Result<String> {
        let wire = WireSession {
            format: SESSION_FORMAT.to_string(),
            schema_version: SESSION_SCHEMA_VERSION,
            analysis_mode: self.analysis_mode.as_str().to_string(),
            target_volume_db: match self.analysis_mode {
                AnalysisMode::Classic => Some(self.target_volume.db()),
                AnalysisMode::EbuR128 => None,
            },
            target_lufs: match self.analysis_mode {
                AnalysisMode::Classic => None,
                AnalysisMode::EbuR128 => Some(self.target_loudness.lufs()),
            },
            entries: self.entries.iter().map(entry_to_wire).collect(),
        };
        serde_json::to_string_pretty(&wire).map_err(|error| {
            Error::InvalidInput(format!("no se pudo serializar la sesión: {error}"))
        })
    }

    /// Interpreta y valida una sesión desde JSON.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el JSON está mal formado, el formato
    /// o la versión no coinciden, el modo es desconocido, los objetivos no son
    /// coherentes con el modo o alguna entrada tiene valores inválidos.
    pub fn from_json(input: &str) -> Result<Self> {
        let wire: WireSession = serde_json::from_str(input)
            .map_err(|error| Error::InvalidInput(format!("sesión JSON inválida: {error}")))?;
        if wire.format != SESSION_FORMAT {
            return Err(Error::InvalidInput(format!(
                "formato de sesión no soportado: {}",
                wire.format
            )));
        }
        if wire.schema_version != SESSION_SCHEMA_VERSION {
            return Err(Error::InvalidInput(format!(
                "versión de sesión no soportada: {}",
                wire.schema_version
            )));
        }
        let analysis_mode = AnalysisMode::parse(&wire.analysis_mode).ok_or_else(|| {
            Error::InvalidInput(format!(
                "modo de análisis desconocido en la sesión: {}",
                wire.analysis_mode
            ))
        })?;
        let (target_volume, target_loudness) = match analysis_mode {
            AnalysisMode::Classic => {
                if wire.target_lufs.is_some() {
                    return Err(Error::InvalidInput(
                        "una sesión clásica no debe definir target_lufs".to_string(),
                    ));
                }
                let target = match wire.target_volume_db {
                    Some(value) => TargetVolume::new(value)?,
                    None => TargetVolume::default(),
                };
                (target, TargetLoudness::default())
            }
            AnalysisMode::EbuR128 => {
                if wire.target_volume_db.is_some() {
                    return Err(Error::InvalidInput(
                        "una sesión R128 no debe definir target_volume_db".to_string(),
                    ));
                }
                let target = match wire.target_lufs {
                    Some(value) => TargetLoudness::new(value)?,
                    None => TargetLoudness::default(),
                };
                (TargetVolume::default(), target)
            }
        };
        let mut entries = Vec::with_capacity(wire.entries.len());
        for wire_entry in wire.entries {
            entries.push(entry_from_wire(wire_entry)?);
        }
        Ok(Self {
            analysis_mode,
            target_volume,
            target_loudness,
            entries,
        })
    }

    /// Guarda la sesión en un archivo JSON.
    ///
    /// Solo escribe el archivo de sesión; nunca modifica archivos de audio.
    ///
    /// # Errors
    /// Devuelve un error si la serialización o la escritura fallan.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut json = self.to_json()?;
        json.push('\n');
        fs::write(path, json)?;
        Ok(())
    }

    /// Carga una sesión desde un archivo JSON.
    ///
    /// # Errors
    /// Devuelve un error de E/S o de validación si el archivo no se puede leer
    /// o no es una sesión válida.
    pub fn load(path: &Path) -> Result<Self> {
        let input = fs::read_to_string(path)?;
        Self::from_json(&input)
    }

    /// Construye un [`PrecomputedAnalysis`] para `paths` reutilizando las
    /// entradas válidas de la sesión y reanalizando solo lo necesario.
    ///
    /// En modo pista se reutiliza cada archivo válido y se reanalizan las
    /// entradas ausentes u obsoletas. En modo álbum se reutiliza el álbum solo
    /// si todas las rutas solicitadas coinciden exactamente con un grupo
    /// completo y válido de la sesión; en caso contrario se reanaliza el álbum
    /// completo. No escribe archivos de audio.
    #[must_use]
    pub fn precomputed_for_paths(
        &self,
        paths: &[PathBuf],
        album_mode: bool,
        parse_options: ParseOptions,
        jobs: usize,
        formats: &FormatRegistry,
        control: &BatchControl,
    ) -> SessionPrecomputed {
        let mut key_map: HashMap<PathBuf, &SessionEntry> = HashMap::new();
        for entry in &self.entries {
            key_map.entry(path_key(&entry.path)).or_insert(entry);
        }
        let lookups: Vec<Option<&SessionEntry>> = paths
            .iter()
            .map(|path| key_map.get(&path_key(path)).copied())
            .collect();
        if album_mode {
            return self.precomputed_album(paths, &lookups, parse_options, jobs, formats, control);
        }

        let mut tracks: Vec<Option<TrackAnalysis>> = vec![None; paths.len()];
        let mut warnings = Vec::new();
        let mut missing_indices = Vec::new();
        let mut reused = 0usize;
        for (index, (path, entry)) in paths.iter().zip(lookups.iter()).enumerate() {
            if let Some(entry) = entry {
                if self.entry_track_usable(entry) {
                    tracks[index] = entry.track;
                    reused += 1;
                    continue;
                }
            }
            warnings.push(entry_warning(path, *entry));
            missing_indices.push(index);
        }

        let mut recomputed = 0usize;
        if !missing_indices.is_empty() {
            let missing_paths: Vec<PathBuf> = missing_indices
                .iter()
                .map(|&index| paths[index].clone())
                .collect();
            let request = AnalysisRequest {
                paths: missing_paths,
                album_mode: false,
                peak_only: false,
                jobs: jobs.max(1),
                parse_options,
                target_volume: self.target_volume,
                analysis_mode: self.analysis_mode,
                target_loudness: self.target_loudness,
            };
            let batch = analyze_paths_with_formats(&request, control, formats);
            for (offset, &index) in missing_indices.iter().enumerate() {
                if let Some(Ok(track)) = batch.tracks.get(offset) {
                    tracks[index] = Some(*track);
                }
                recomputed += 1;
            }
        }

        SessionPrecomputed {
            precomputed: PrecomputedAnalysis {
                tracks,
                album: None,
            },
            warnings,
            reused,
            recomputed,
        }
    }

    fn entry_track_usable(&self, entry: &SessionEntry) -> bool {
        entry.status() == SessionEntryStatus::Valid
            && entry.track.is_some_and(|track| {
                self.analysis_mode != AnalysisMode::EbuR128 || track.loudness.is_some()
            })
    }

    fn precomputed_album(
        &self,
        paths: &[PathBuf],
        lookups: &[Option<&SessionEntry>],
        parse_options: ParseOptions,
        jobs: usize,
        formats: &FormatRegistry,
        control: &BatchControl,
    ) -> SessionPrecomputed {
        if let Some((tracks, album)) = self.try_reuse_album(paths, lookups) {
            return SessionPrecomputed {
                precomputed: PrecomputedAnalysis {
                    tracks,
                    album: Some(album),
                },
                warnings: Vec::new(),
                reused: paths.len(),
                recomputed: 0,
            };
        }

        let mut warnings = Vec::new();
        let mut grouping_problem_only = !paths.is_empty();
        for (path, entry) in paths.iter().zip(lookups.iter()) {
            let individually_valid = entry.is_some_and(|entry| {
                entry.status() == SessionEntryStatus::Valid
                    && entry.track.is_some()
                    && entry.album.is_some()
                    && entry.album_group.is_some()
            });
            if individually_valid {
                continue;
            }
            grouping_problem_only = false;
            warnings.push(entry_warning(path, *entry));
        }
        if grouping_problem_only {
            warnings.push(SessionWarning::AlbumRecomputed {
                paths: paths.to_vec(),
            });
        }

        let request = AnalysisRequest {
            paths: paths.to_vec(),
            album_mode: true,
            peak_only: false,
            jobs: jobs.max(1),
            parse_options,
            target_volume: self.target_volume,
            analysis_mode: self.analysis_mode,
            target_loudness: self.target_loudness,
        };
        let batch = analyze_paths_with_formats(&request, control, formats);
        let tracks = batch
            .tracks
            .iter()
            .map(|result| result.as_ref().ok().copied())
            .collect();
        SessionPrecomputed {
            precomputed: PrecomputedAnalysis {
                tracks,
                album: batch.album,
            },
            warnings,
            reused: 0,
            recomputed: paths.len(),
        }
    }

    fn try_reuse_album(
        &self,
        paths: &[PathBuf],
        lookups: &[Option<&SessionEntry>],
    ) -> Option<(Vec<Option<TrackAnalysis>>, AlbumAnalysis)> {
        if paths.is_empty() {
            return None;
        }
        let mut seen = HashSet::new();
        let mut group: Option<String> = None;
        let mut album: Option<AlbumAnalysis> = None;
        let mut tracks = Vec::with_capacity(paths.len());
        for (path, entry) in paths.iter().zip(lookups.iter()) {
            if !seen.insert(path_key(path)) {
                return None;
            }
            let entry = (*entry)?;
            if entry.status() != SessionEntryStatus::Valid {
                return None;
            }
            let track = entry.track?;
            if self.analysis_mode == AnalysisMode::EbuR128 && track.loudness.is_none() {
                return None;
            }
            let entry_album = entry.album?;
            let entry_group = entry.album_group.clone()?;
            match (&group, &album) {
                (None, None) => {
                    group = Some(entry_group);
                    album = Some(entry_album);
                }
                (Some(existing), Some(current))
                    if existing == &entry_group && current == &entry_album => {}
                _ => return None,
            }
            tracks.push(Some(track));
        }
        let group_name = group?;
        let album_value = album?;
        let group_count = self
            .entries
            .iter()
            .filter(|entry| {
                entry.album_group.as_deref() == Some(group_name.as_str()) && entry.album.is_some()
            })
            .count();
        if group_count != paths.len() {
            return None;
        }
        Some((tracks, album_value))
    }
}

fn entry_warning(path: &Path, entry: Option<&SessionEntry>) -> SessionWarning {
    match entry {
        None => SessionWarning::MissingEntry {
            path: path.to_path_buf(),
        },
        Some(entry) => match entry.status() {
            SessionEntryStatus::Valid => SessionWarning::MissingAnalysis {
                path: path.to_path_buf(),
            },
            SessionEntryStatus::Missing => SessionWarning::MissingFile {
                path: path.to_path_buf(),
            },
            SessionEntryStatus::SizeMismatch { expected, actual } => SessionWarning::SizeMismatch {
                path: path.to_path_buf(),
                expected,
                actual,
            },
            SessionEntryStatus::Modified { .. } => SessionWarning::ModifiedFile {
                path: path.to_path_buf(),
            },
        },
    }
}

fn path_key(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Debug, Serialize, Deserialize)]
struct WireSession {
    format: String,
    schema_version: u32,
    analysis_mode: String,
    target_volume_db: Option<f64>,
    target_lufs: Option<f64>,
    entries: Vec<WireEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireEntry {
    path: String,
    size_bytes: u64,
    mtime_unix: Option<i64>,
    #[serde(default)]
    stream: Option<WireStream>,
    track: Option<WireTrack>,
    #[serde(default)]
    album_group: Option<String>,
    album: Option<WireAlbum>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireStream {
    format: String,
    codec: String,
    sample_rate_hz: u32,
    channels: u8,
    channel_layout: String,
    decode_channels: u8,
    sample_count: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireTrack {
    gain_db: f64,
    gain_steps: i32,
    max_amplitude: f64,
    max_global_gain: u8,
    min_global_gain: u8,
    loudness: Option<WireLoudness>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireAlbum {
    gain_db: f64,
    gain_steps: i32,
    max_peak: f64,
    max_global_gain: u8,
    min_global_gain: u8,
    loudness: Option<WireLoudness>,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireLoudness {
    integrated_lufs: Option<f64>,
    loudness_range_lu: Option<f64>,
    sample_peak: f64,
    true_peak: f64,
    true_peak_db: Option<f64>,
}

fn entry_to_wire(entry: &SessionEntry) -> WireEntry {
    WireEntry {
        path: entry.path.to_string_lossy().into_owned(),
        size_bytes: entry.size_bytes,
        mtime_unix: entry.mtime_unix,
        stream: entry.stream.map(stream_to_wire),
        track: entry.track.map(track_to_wire),
        album_group: entry.album_group.clone(),
        album: entry.album.map(album_to_wire),
    }
}

fn stream_to_wire(stream: StreamInfo) -> WireStream {
    WireStream {
        format: stream.format.as_str().to_string(),
        codec: stream.codec.as_str().to_string(),
        sample_rate_hz: stream.sample_rate,
        channels: stream.channels,
        channel_layout: layout_name(stream.channel_layout),
        decode_channels: stream.decode_channels,
        sample_count: stream.sample_count,
    }
}

fn track_to_wire(track: TrackAnalysis) -> WireTrack {
    WireTrack {
        gain_db: track.gain_db,
        gain_steps: track.gain_steps,
        max_amplitude: track.max_amplitude,
        max_global_gain: track.max_global_gain,
        min_global_gain: track.min_global_gain,
        loudness: track.loudness.map(loudness_to_wire),
    }
}

fn album_to_wire(album: AlbumAnalysis) -> WireAlbum {
    WireAlbum {
        gain_db: album.gain_db,
        gain_steps: album.gain_steps,
        max_peak: album.max_peak,
        max_global_gain: album.max_global_gain,
        min_global_gain: album.min_global_gain,
        loudness: album.loudness.map(loudness_to_wire),
    }
}

fn loudness_to_wire(metrics: LoudnessMetrics) -> WireLoudness {
    WireLoudness {
        integrated_lufs: metrics.integrated_lufs,
        loudness_range_lu: metrics.loudness_range_lu,
        sample_peak: metrics.sample_peak,
        true_peak: metrics.true_peak,
        true_peak_db: metrics.true_peak_db,
    }
}

fn entry_from_wire(wire: WireEntry) -> Result<SessionEntry> {
    if wire.path.is_empty() {
        return Err(Error::InvalidInput(
            "una entrada de sesión tiene una ruta vacía".to_string(),
        ));
    }
    let stream = wire.stream.as_ref().map(stream_from_wire).transpose()?;
    let track = wire
        .track
        .as_ref()
        .map(|track| track_from_wire(track, stream))
        .transpose()?;
    let album = wire.album.as_ref().map(album_from_wire).transpose()?;
    Ok(SessionEntry {
        path: PathBuf::from(wire.path),
        size_bytes: wire.size_bytes,
        mtime_unix: wire.mtime_unix,
        stream,
        track,
        album_group: wire.album_group,
        album,
    })
}

fn stream_from_wire(wire: &WireStream) -> Result<StreamInfo> {
    let format = match wire.format.as_str() {
        "mp3" => AudioFormat::Mp3,
        "aac" => AudioFormat::Aac,
        other => {
            return Err(Error::InvalidInput(format!(
                "formato de flujo desconocido en la sesión: {other}"
            )));
        }
    };
    let codec = match wire.codec.as_str() {
        "mpeg-layer3" => AudioCodec::MpegLayer3,
        "aac-lc" => AudioCodec::AacLc,
        other => {
            return Err(Error::InvalidInput(format!(
                "códec desconocido en la sesión: {other}"
            )));
        }
    };
    if wire.sample_rate_hz == 0 {
        return Err(Error::InvalidInput(
            "frecuencia de muestreo inválida en la sesión".to_string(),
        ));
    }
    if wire.channels == 0 || wire.decode_channels == 0 {
        return Err(Error::InvalidInput(
            "número de canales inválido en la sesión".to_string(),
        ));
    }
    let channel_layout = parse_layout(&wire.channel_layout, wire.channels)?;
    Ok(StreamInfo {
        format,
        codec,
        sample_rate: wire.sample_rate_hz,
        channels: wire.channels,
        channel_layout,
        decode_channels: wire.decode_channels,
        sample_count: wire.sample_count,
    })
}

fn track_from_wire(wire: &WireTrack, stream: Option<StreamInfo>) -> Result<TrackAnalysis> {
    Ok(TrackAnalysis {
        gain_db: check_finite("track.gain_db", wire.gain_db)?,
        gain_steps: wire.gain_steps,
        max_amplitude: check_finite("track.max_amplitude", wire.max_amplitude)?,
        max_global_gain: wire.max_global_gain,
        min_global_gain: wire.min_global_gain,
        stream,
        loudness: wire.loudness.as_ref().map(loudness_from_wire).transpose()?,
    })
}

fn album_from_wire(wire: &WireAlbum) -> Result<AlbumAnalysis> {
    Ok(AlbumAnalysis {
        gain_db: check_finite("album.gain_db", wire.gain_db)?,
        gain_steps: wire.gain_steps,
        max_peak: check_finite("album.max_peak", wire.max_peak)?,
        max_global_gain: wire.max_global_gain,
        min_global_gain: wire.min_global_gain,
        loudness: wire.loudness.as_ref().map(loudness_from_wire).transpose()?,
    })
}

fn loudness_from_wire(wire: &WireLoudness) -> Result<LoudnessMetrics> {
    let integrated_lufs = check_optional_finite("loudness.integrated_lufs", wire.integrated_lufs)?;
    let loudness_range_lu =
        check_optional_finite("loudness.loudness_range_lu", wire.loudness_range_lu)?;
    let sample_peak = check_finite("loudness.sample_peak", wire.sample_peak)?;
    let true_peak = check_finite("loudness.true_peak", wire.true_peak)?;
    if sample_peak < 0.0 || true_peak < 0.0 {
        return Err(Error::InvalidInput(
            "peak negativo en la sesión".to_string(),
        ));
    }
    Ok(LoudnessMetrics {
        integrated_lufs,
        loudness_range_lu,
        sample_peak,
        true_peak,
        true_peak_db: check_optional_finite("loudness.true_peak_db", wire.true_peak_db)?,
    })
}

fn check_finite(name: &str, value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Error::InvalidInput(format!(
            "valor no finito en la sesión: {name}"
        )))
    }
}

fn check_optional_finite(name: &str, value: Option<f64>) -> Result<Option<f64>> {
    match value {
        Some(value) => check_finite(name, value).map(Some),
        None => Ok(None),
    }
}

fn layout_name(layout: ChannelLayout) -> String {
    match layout {
        ChannelLayout::Mono => "mono".to_string(),
        ChannelLayout::Stereo => "stereo".to_string(),
        ChannelLayout::FivePointOne => "5.1".to_string(),
        ChannelLayout::Other(channels) => format!("other:{channels}"),
    }
}

fn parse_layout(value: &str, channels: u8) -> Result<ChannelLayout> {
    let layout = match value {
        "mono" => ChannelLayout::Mono,
        "stereo" => ChannelLayout::Stereo,
        "5.1" => ChannelLayout::FivePointOne,
        other => match other.strip_prefix("other:") {
            Some(rest) => {
                let count = rest.parse::<u8>().map_err(|_| {
                    Error::InvalidInput(format!("layout de canales inválido en la sesión: {other}"))
                })?;
                ChannelLayout::Other(count)
            }
            None => {
                return Err(Error::InvalidInput(format!(
                    "layout de canales desconocido en la sesión: {other}"
                )));
            }
        },
    };
    if layout.channels() != channels {
        return Err(Error::InvalidInput(format!(
            "el layout {value} no coincide con {channels} canales"
        )));
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use mp3gain_core::{
        AlbumAnalysis, AnalysisMode, ChannelLayout, LoudnessMetrics, ParseOptions, TargetLoudness,
        TrackAnalysis,
    };

    use super::{SESSION_FORMAT, Session, SessionEntry, SessionEntryStatus, SessionWarning};
    use crate::format::FormatRegistry;
    use crate::workflow::{BatchControl, TargetVolume};

    fn temp_file(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, bytes).expect("write temp file");
        path
    }

    fn classic_track(gain_db: f64) -> TrackAnalysis {
        TrackAnalysis {
            gain_db,
            gain_steps: -1,
            max_amplitude: 16_384.0,
            max_global_gain: 120,
            min_global_gain: 90,
            stream: None,
            loudness: None,
        }
    }

    fn r128_track(gain_db: f64) -> TrackAnalysis {
        TrackAnalysis {
            gain_db,
            gain_steps: 1,
            max_amplitude: 20_000.0,
            max_global_gain: 130,
            min_global_gain: 80,
            stream: None,
            loudness: Some(LoudnessMetrics {
                integrated_lufs: Some(-18.2),
                loudness_range_lu: Some(3.5),
                sample_peak: 0.6,
                true_peak: 0.8,
                true_peak_db: Some(-1.94),
            }),
        }
    }

    fn album_for(gain_db: f64, with_loudness: bool) -> AlbumAnalysis {
        AlbumAnalysis {
            gain_db,
            gain_steps: 0,
            max_peak: 0.7,
            max_global_gain: 121,
            min_global_gain: 89,
            loudness: with_loudness.then_some(LoudnessMetrics {
                integrated_lufs: Some(-17.5),
                loudness_range_lu: Some(4.0),
                sample_peak: 0.65,
                true_peak: 0.85,
                true_peak_db: Some(-1.41),
            }),
        }
    }

    #[test]
    fn session_roundtrip_preserves_entries_and_targets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = temp_file(&dir, "a.mp3", b"abc");
        let second = temp_file(&dir, "b.mp3", b"defg");
        let track = r128_track(-1.2);
        let album = album_for(-0.5, true);
        let mut session = Session::new(
            AnalysisMode::EbuR128,
            TargetVolume::default(),
            TargetLoudness::new(-15.0).expect("target"),
        );
        session.entries.push(
            SessionEntry::capture(&first, Some(&track), Some("album"), Some(&album))
                .expect("capture first"),
        );
        session.entries.push(
            SessionEntry::capture(&second, Some(&track), Some("album"), Some(&album))
                .expect("capture second"),
        );
        let json = session.to_json().expect("json");
        assert!(json.contains(SESSION_FORMAT));
        assert!(json.contains("\"schema_version\": 1"));
        assert!(json.contains("\"analysis_mode\": \"r128\""));
        assert!(json.contains("\"target_lufs\": -15.0"));
        let path = dir.path().join("session.json");
        session.save(&path).expect("save");
        let loaded = Session::load(&path).expect("load");
        assert_eq!(loaded, session);
        assert_eq!(
            loaded.entries[0].track.expect("track").loudness,
            Some(r128_track(-1.2).loudness.expect("loudness"))
        );
    }

    #[test]
    fn classic_session_roundtrip_and_validation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "classic.mp3", b"abc");
        let track = classic_track(-3.0);
        let mut session = Session::new(
            AnalysisMode::Classic,
            TargetVolume::new(95.0).expect("target"),
            TargetLoudness::default(),
        );
        session
            .entries
            .push(SessionEntry::capture(&path, Some(&track), None, None).expect("capture"));
        let json = session.to_json().expect("json");
        assert!(json.contains("\"target_volume_db\": 95.0"));
        assert!(json.contains("\"target_lufs\": null"));
        let loaded = Session::from_json(&json).expect("load");
        assert_eq!(loaded, session);
        assert_eq!(loaded.entries[0].status(), SessionEntryStatus::Valid);
    }

    #[test]
    fn invalid_format_version_and_targets_are_rejected() {
        let valid = r#"{
            "format": "mp3gain-session",
            "schema_version": 1,
            "analysis_mode": "classic",
            "target_volume_db": 89.0,
            "target_lufs": null,
            "entries": []
        }"#;
        assert!(Session::from_json(valid).is_ok());
        assert!(Session::from_json("{").is_err());
        assert!(Session::from_json(&valid.replace("mp3gain-session", "other")).is_err());
        assert!(
            Session::from_json(&valid.replace("\"schema_version\": 1", "\"schema_version\": 2"))
                .is_err()
        );
        assert!(Session::from_json(&valid.replace("\"classic\"", "\"unknown\"")).is_err());
        assert!(
            Session::from_json(&valid.replace("\"target_lufs\": null", "\"target_lufs\": -18.0"))
                .is_err()
        );
        assert!(Session::from_json(&valid.replace("89.0", "200.0")).is_err());
        let r128 = valid
            .replace("\"classic\"", "\"r128\"")
            .replace("\"target_volume_db\": 89.0", "\"target_volume_db\": null")
            .replace("\"target_lufs\": null", "\"target_lufs\": -18.0");
        assert!(Session::from_json(&r128).is_ok());
        let bad_r128 = r128.replace("\"target_lufs\": -18.0", "\"target_lufs\": -40.0");
        assert!(Session::from_json(&bad_r128).is_err());
    }

    #[test]
    fn corrupted_entries_are_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "bad.mp3", b"abc");
        let mut session = Session::new(
            AnalysisMode::Classic,
            TargetVolume::default(),
            TargetLoudness::default(),
        );
        session.entries.push(
            SessionEntry::capture(&path, Some(&classic_track(-1.0)), None, None).expect("capture"),
        );
        let json = session.to_json().expect("json");
        let bad_path = json.replace(&path.display().to_string().replace('\\', "\\\\"), "");
        assert!(Session::from_json(&bad_path).is_err());
    }

    #[test]
    fn valid_entries_are_reused_without_decoding_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "not-audio.bin", b"not an mp3 at all");
        let fake = classic_track(-7.25);
        let mut session = Session::new(
            AnalysisMode::Classic,
            TargetVolume::default(),
            TargetLoudness::default(),
        );
        session
            .entries
            .push(SessionEntry::capture(&path, Some(&fake), None, None).expect("capture"));
        let formats = FormatRegistry::mp3_only();
        let outcome = session.precomputed_for_paths(
            std::slice::from_ref(&path),
            false,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert_eq!(outcome.reused, 1);
        assert_eq!(outcome.recomputed, 0);
        assert!(outcome.warnings.is_empty());
        assert_eq!(outcome.precomputed.tracks, vec![Some(fake)]);
    }

    #[test]
    fn stale_entries_are_reported_and_recomputed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "stale.bin", b"1234");
        let track = classic_track(-2.0);
        let mut session = Session::new(
            AnalysisMode::Classic,
            TargetVolume::default(),
            TargetLoudness::default(),
        );
        let mut entry = SessionEntry::capture(&path, Some(&track), None, None).expect("capture");
        entry.mtime_unix = Some(entry.mtime_unix.unwrap_or(0) + 100);
        session.entries.push(entry);
        let formats = FormatRegistry::mp3_only();
        let outcome = session.precomputed_for_paths(
            std::slice::from_ref(&path),
            false,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert_eq!(outcome.reused, 0);
        assert_eq!(outcome.recomputed, 1);
        assert!(matches!(
            outcome.warnings.as_slice(),
            [SessionWarning::ModifiedFile { .. }]
        ));
        assert_eq!(outcome.precomputed.tracks, vec![None]);

        fs::write(&path, b"12345").expect("grow file");
        let size_outcome = session.precomputed_for_paths(
            std::slice::from_ref(&path),
            false,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert!(matches!(
            size_outcome.warnings.as_slice(),
            [SessionWarning::SizeMismatch {
                expected: 4,
                actual: 5,
                ..
            }]
        ));
        assert_eq!(size_outcome.recomputed, 1);
    }

    #[test]
    fn missing_entry_is_reported_and_recomputed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "other.bin", b"1234");
        let session = Session::new(
            AnalysisMode::Classic,
            TargetVolume::default(),
            TargetLoudness::default(),
        );
        let formats = FormatRegistry::mp3_only();
        let outcome = session.precomputed_for_paths(
            std::slice::from_ref(&path),
            false,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert_eq!(outcome.reused, 0);
        assert_eq!(outcome.recomputed, 1);
        assert!(matches!(
            outcome.warnings.as_slice(),
            [SessionWarning::MissingEntry { .. }]
        ));
    }

    #[test]
    fn album_is_reused_only_for_the_complete_matching_group() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = temp_file(&dir, "one.bin", b"not audio one");
        let second = temp_file(&dir, "two.bin", b"not audio two");
        let track = r128_track(0.5);
        let album = album_for(-0.25, true);
        let mut session = Session::new(
            AnalysisMode::EbuR128,
            TargetVolume::default(),
            TargetLoudness::default(),
        );
        for path in [&first, &second] {
            session.entries.push(
                SessionEntry::capture(path, Some(&track), Some("album"), Some(&album))
                    .expect("capture"),
            );
        }
        let formats = FormatRegistry::mp3_only();
        let paths = vec![first.clone(), second.clone()];
        let full = session.precomputed_for_paths(
            &paths,
            true,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert_eq!(full.reused, 2);
        assert_eq!(full.recomputed, 0);
        assert_eq!(full.precomputed.album, Some(album));
        assert_eq!(full.precomputed.tracks, vec![Some(track), Some(track)]);
        assert!(full.warnings.is_empty());

        let subset = session.precomputed_for_paths(
            std::slice::from_ref(&first),
            true,
            ParseOptions::default(),
            1,
            &formats,
            &BatchControl::new(),
        );
        assert_eq!(subset.reused, 0);
        assert_eq!(subset.recomputed, 1);
        assert!(matches!(
            subset.warnings.as_slice(),
            [SessionWarning::AlbumRecomputed { .. }]
        ));
        assert!(subset.precomputed.album.is_none());
    }

    #[test]
    fn stream_layout_and_r128_loudness_survive_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = temp_file(&dir, "surround.bin", b"1234");
        let stream = mp3gain_core::StreamInfo {
            format: mp3gain_core::AudioFormat::Aac,
            codec: mp3gain_core::AudioCodec::AacLc,
            sample_rate: 44_100,
            channels: 6,
            channel_layout: ChannelLayout::FivePointOne,
            decode_channels: 6,
            sample_count: Some(123_456),
        };
        let mut track = r128_track(-2.5);
        track.stream = Some(stream);
        let mut session = Session::new(
            AnalysisMode::EbuR128,
            TargetVolume::default(),
            TargetLoudness::new(-23.0).expect("target"),
        );
        session
            .entries
            .push(SessionEntry::capture(&path, Some(&track), None, None).expect("capture"));
        let loaded = Session::from_json(&session.to_json().expect("json")).expect("load");
        let stored = loaded.entries[0].stream.expect("stream");
        assert_eq!(stored.channel_layout, ChannelLayout::FivePointOne);
        assert_eq!(stored.sample_count, Some(123_456));
        assert_eq!(stored.channels, 6);
        assert_eq!(
            loaded.entries[0].track.expect("track").loudness,
            track.loudness
        );
    }
}
