//! Flujo moderno de análisis, aplicación, undo y etiquetas compartido por la
//! CLI y la GUI.
//!
//! Todas las operaciones trabajan sobre lotes de archivos, preservan el orden
//! de la entrada, aceptan un [`BatchControl`] para progreso y cancelación
//! cooperativa y no dependen de ninguna interfaz de usuario.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;

use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, AnalysisOptions, AudioFormat, CancelToken, EditOptions, Error,
    GainChange, ParseOptions, Progress, ProgressCallback, Result, StreamInfo, TargetLoudness,
    TrackAnalysis, WorkControl, album_would_clip, db_to_gain_steps,
    max_album_steps_without_clipping, max_track_steps_without_clipping, track_would_clip,
};
use mp3gain_tags::{
    ReplayGainInfo, decode_gain_info, read_ape_context, read_id3_search, tag_has_gain_frames,
};

use crate::concurrency::default_jobs;
use crate::format::{
    AlbumAccumulator, BackendEditRequest, FormatRegistry, IsolatedTrackAnalysis,
    analyze_track_file_with_formats_mode, analyze_track_isolated, scan_gain_limits_with_backend,
};
use crate::tag_ops::TagWrite;

/// Volumen objetivo por defecto en dB (estándar ReplayGain clásico).
pub const DEFAULT_TARGET_VOLUME_DB: f64 = 89.0;
/// Límite inferior del volumen objetivo en dB.
pub const MIN_TARGET_VOLUME_DB: f64 = 75.0;
/// Límite superior del volumen objetivo en dB.
pub const MAX_TARGET_VOLUME_DB: f64 = 105.0;

/// Volumen objetivo configurable con resolución de 0.1 dB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetVolume(f64);

impl TargetVolume {
    /// Volumen objetivo por defecto en dB.
    pub const DEFAULT_DB: f64 = DEFAULT_TARGET_VOLUME_DB;
    /// Límite inferior admitido en dB.
    pub const MIN_DB: f64 = MIN_TARGET_VOLUME_DB;
    /// Límite superior admitido en dB.
    pub const MAX_DB: f64 = MAX_TARGET_VOLUME_DB;

    /// Crea un volumen objetivo validando rango y redondeando a 0.1 dB.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el valor no es finito o queda fuera
    /// de `75.0..=105.0` dB.
    pub fn new(db: f64) -> Result<Self> {
        if !db.is_finite() {
            return Err(Error::InvalidInput(
                "el volumen objetivo no es finito".to_string(),
            ));
        }
        if !(Self::MIN_DB..=Self::MAX_DB).contains(&db) {
            return Err(Error::InvalidInput(format!(
                "el volumen objetivo {db} dB está fuera del rango {}–{} dB",
                Self::MIN_DB,
                Self::MAX_DB
            )));
        }
        let rounded = (db * 10.0).round() / 10.0;
        Ok(Self(rounded))
    }

    /// Devuelve el volumen objetivo en dB.
    #[must_use]
    pub const fn db(self) -> f64 {
        self.0
    }

    /// Offset en dB respecto al estándar ReplayGain de 89 dB.
    #[must_use]
    pub fn offset_db(self) -> f64 {
        self.0 - Self::DEFAULT_DB
    }

    /// Calcula la ganancia efectiva para una ganancia cruda en dB.
    ///
    /// El offset se suma antes de convertir a pasos, igual que la GUI legada.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si la ganancia cruda no es finita o si
    /// la conversión a pasos falla.
    pub fn effective_gain(self, raw_gain_db: f64) -> Result<EffectiveGain> {
        effective_gain(raw_gain_db, self)
    }
}

impl Default for TargetVolume {
    fn default() -> Self {
        Self(Self::DEFAULT_DB)
    }
}

/// Ganancia efectiva en dB y pasos de `global_gain` tras aplicar el volumen
/// objetivo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveGain {
    /// Ganancia efectiva en dB.
    pub gain_db: f64,
    /// Pasos de `global_gain` calculados con el redondeo histórico.
    pub gain_steps: i32,
}

/// Calcula la ganancia efectiva de una ganancia cruda para un volumen objetivo.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si la ganancia cruda no es finita o si la
/// conversión a pasos falla.
pub fn effective_gain(raw_gain_db: f64, target: TargetVolume) -> Result<EffectiveGain> {
    if !raw_gain_db.is_finite() {
        return Err(Error::InvalidInput(
            "la ganancia cruda no es finita".to_string(),
        ));
    }
    let gain_db = raw_gain_db + target.offset_db();
    let gain_steps = db_to_gain_steps(gain_db)?;
    Ok(EffectiveGain {
        gain_db,
        gain_steps,
    })
}

/// Calcula la ganancia efectiva para un modo de análisis dado.
///
/// En modo clásico suma el offset de `target_volume` respecto a 89 dB; en modo
/// EBU R128 suma el offset de `target_loudness` respecto a −18 LUFS.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si la ganancia cruda no es finita o si la
/// conversión a pasos falla.
pub fn effective_gain_for_mode(
    raw_gain_db: f64,
    analysis_mode: AnalysisMode,
    target_volume: TargetVolume,
    target_loudness: TargetLoudness,
) -> Result<EffectiveGain> {
    if !raw_gain_db.is_finite() {
        return Err(Error::InvalidInput(
            "la ganancia cruda no es finita".to_string(),
        ));
    }
    let offset = match analysis_mode {
        AnalysisMode::Classic => target_volume.offset_db(),
        AnalysisMode::EbuR128 => target_loudness.offset_db(),
    };
    let gain_db = raw_gain_db + offset;
    let gain_steps = db_to_gain_steps(gain_db)?;
    Ok(EffectiveGain {
        gain_db,
        gain_steps,
    })
}

/// Política ante riesgo de clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipPolicy {
    /// Tratar el clipping como error del archivo.
    #[default]
    Error,
    /// Omitir los archivos que producirían clipping.
    Skip,
    /// Recortar la ganancia al máximo sin clipping.
    Clamp,
    /// Permitir el clipping.
    Allow,
}

/// Política ante pasos de ganancia que saldrían del rango 0–255 en AAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GainRangePolicy {
    /// Devolver error (comportamiento por defecto y de compatibilidad).
    #[default]
    Error,
    /// Limitar los pasos al máximo válido con advertencia.
    Clamp,
}

/// Formato de etiqueta solicitado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TagFormat {
    /// Respetar el formato existente y caer a APE.
    #[default]
    Auto,
    /// Usar APE.
    Ape,
    /// Usar ID3v2.
    Id3v2,
    /// No leer ni escribir etiquetas.
    None,
}

/// Formato de etiqueta resuelto para un archivo concreto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTagFormat {
    /// APE.
    Ape,
    /// ID3v2.
    Id3v2,
    /// Etiquetas freeform `ilst` de iTunes/MP4.
    Ilst,
    /// Sin etiquetas.
    None,
}

/// Estado final de un archivo en un lote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    /// Operación informativa correcta.
    Ok,
    /// Cambio planificado sin escribir (`dry-run`).
    Planned,
    /// Ganancia aplicada.
    Applied,
    /// Archivo omitido por la política de clipping.
    Skipped,
    /// Etiqueta actualizada.
    Updated,
    /// Etiqueta eliminada.
    Deleted,
    /// Cambio deshecho.
    Undone,
    /// Error en el archivo.
    Error,
}

impl FileStatus {
    /// Representación estable en minúsculas usada por la CLI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Planned => "planned",
            Self::Applied => "applied",
            Self::Skipped => "skipped",
            Self::Updated => "updated",
            Self::Deleted => "deleted",
            Self::Undone => "undone",
            Self::Error => "error",
        }
    }
}

/// Aviso estructurado producido por una operación de lote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutcomeWarning {
    /// Archivo omitido porque produciría clipping.
    ClipSkipped,
    /// Ganancia recortada para evitar clipping.
    ClipClamped {
        /// Pasos calculados antes del recorte.
        original_steps: i32,
        /// Pasos aplicados tras el recorte.
        clamped_steps: i32,
    },
    /// Clipping permitido explícitamente.
    ClipAllowed,
    /// Ganancia AAC recortada para no salir del rango 0–255.
    GainRangeClamped {
        /// Pasos calculados antes del recorte.
        original_steps: i32,
        /// Pasos aplicados tras el recorte.
        clamped_steps: i32,
    },
    /// El undo AAC no es bit a bit idéntico al archivo original.
    AacUndoNotBitExact,
    /// Se creó una copia de seguridad.
    BackupCreated {
        /// Ruta de la copia creada.
        path: PathBuf,
    },
}

/// Fallo estructurado de un archivo en un lote.
#[derive(Debug)]
pub enum FileFailure {
    /// Error del motor o de E/S.
    Engine(Error),
    /// El archivo fue rechazado por la política de clipping.
    ClipError,
    /// No hay información de undo disponible.
    NoUndo,
    /// El formato de etiqueta `none` no es válido para la operación.
    TagFormatNone,
    /// Falló el análisis de álbum necesario.
    AlbumAnalysisFailed,
    /// Falta el análisis previo necesario para aplicar ganancia.
    AnalysisNeeded,
}

/// Resultado por archivo de una operación de lote.
#[derive(Debug)]
pub struct FileOutcome {
    /// Ruta del archivo.
    pub path: PathBuf,
    /// Estado final.
    pub status: FileStatus,
    /// Análisis de pista, si se calculó.
    pub track: Option<TrackAnalysis>,
    /// Ganancia efectiva de pista con el volumen objetivo, si aplica.
    pub effective_track: Option<EffectiveGain>,
    /// Análisis de álbum asociado, si aplica.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de álbum con el volumen objetivo, si aplica.
    pub effective_album: Option<EffectiveGain>,
    /// Información de etiqueta leída o resultante.
    pub tag_info: Option<ReplayGainInfo>,
    /// Información del flujo detectado cuando el backend la conoce.
    pub stream: Option<StreamInfo>,
    /// Pasos de ganancia aplicados o planificados.
    pub applied_steps: Option<i32>,
    /// Avisos producidos.
    pub warnings: Vec<OutcomeWarning>,
    /// Error producido, si lo hay.
    pub error: Option<FileFailure>,
}

impl FileOutcome {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            status: FileStatus::Ok,
            track: None,
            effective_track: None,
            album: None,
            effective_album: None,
            tag_info: None,
            stream: None,
            applied_steps: None,
            warnings: Vec::new(),
            error: None,
        }
    }

    fn fail(&mut self, failure: FileFailure) {
        self.status = FileStatus::Error;
        self.error = Some(failure);
    }
}

/// Resultado completo de un lote de análisis.
#[derive(Debug)]
pub struct AnalysisBatch {
    /// Análisis de álbum acumulado, si se solicitó.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de álbum con el volumen objetivo, si aplica.
    pub effective_album: Option<EffectiveGain>,
    /// Resultados por pista en el orden de la entrada.
    pub tracks: Vec<Result<TrackAnalysis>>,
    /// Ganancia efectiva por pista en el orden de la entrada.
    pub effective_tracks: Vec<Option<EffectiveGain>>,
}

/// Resultado completo de un lote de aplicación, undo o etiquetas.
#[derive(Debug)]
pub struct BatchOutcome {
    /// Análisis de álbum acumulado, si aplica.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de álbum con el volumen objetivo, si aplica.
    pub effective_album: Option<EffectiveGain>,
    /// Resultados por archivo en el orden de la entrada.
    pub files: Vec<FileOutcome>,
}

/// Callback de progreso de un lote: recibe el índice del archivo y el progreso.
pub type BatchProgressCallback = Arc<dyn Fn(usize, Progress) + Send + Sync>;

/// Control cooperativo de un lote de archivos.
#[derive(Clone, Default)]
pub struct BatchControl {
    cancel: Option<CancelToken>,
    progress: Option<BatchProgressCallback>,
}

impl BatchControl {
    /// Crea un control sin cancelación ni callback de progreso.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade un token de cancelación compartido por todos los archivos.
    #[must_use]
    pub fn with_cancel(mut self, token: CancelToken) -> Self {
        self.cancel = Some(token);
        self
    }

    /// Añade un callback de progreso que recibe el índice del archivo.
    #[must_use]
    pub fn with_progress(mut self, callback: BatchProgressCallback) -> Self {
        self.progress = Some(callback);
        self
    }

    /// Devuelve el token de cancelación compartido o uno nuevo sin cancelar.
    #[must_use]
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone().unwrap_or_default()
    }

    /// Devuelve `true` si el lote fue cancelado.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(CancelToken::is_cancelled)
    }

    /// Devuelve [`Error::Cancelled`] si el lote fue cancelado.
    ///
    /// # Errors
    /// Devuelve [`Error::Cancelled`] cuando el token compartido está cancelado.
    pub fn check_cancelled(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn file_control(&self, index: usize) -> WorkControl {
        let token = self.cancel_token();
        let progress: Option<ProgressCallback> = self.progress.clone().map(|observer| {
            let callback: ProgressCallback = Arc::new(move |progress| observer(index, progress));
            callback
        });
        WorkControl::new(token, progress)
    }
}

/// Solicitud de análisis de pista, álbum o solo peak.
#[derive(Debug, Clone)]
pub struct AnalysisRequest {
    /// Archivos a analizar.
    pub paths: Vec<PathBuf>,
    /// Si se analiza como un único álbum acumulado.
    pub album_mode: bool,
    /// Si solo se calcula amplitud máxima (`-x`).
    pub peak_only: bool,
    /// Concurrencia máxima para el análisis de pista o de álbum.
    pub jobs: usize,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
    /// Volumen objetivo para calcular la ganancia efectiva clásica.
    pub target_volume: TargetVolume,
    /// Modo de análisis ReplayGain.
    pub analysis_mode: AnalysisMode,
    /// Objetivo LUFS para el modo EBU R128.
    pub target_loudness: TargetLoudness,
}

impl Default for AnalysisRequest {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            album_mode: false,
            peak_only: false,
            jobs: default_jobs(),
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
        }
    }
}

/// Análisis precomputado para evitar reanalizar audio al aplicar ganancia.
#[derive(Debug, Clone, Default)]
pub struct PrecomputedAnalysis {
    /// Análisis de pista por archivo en el orden de `ApplyRequest::paths`.
    pub tracks: Vec<Option<TrackAnalysis>>,
    /// Análisis de álbum acumulado para todo el lote (modo álbum).
    pub album: Option<AlbumAnalysis>,
}

/// Solicitud de aplicación de ganancia y etiquetas.
#[derive(Debug, Clone)]
pub struct ApplyRequest {
    /// Archivos a procesar.
    pub paths: Vec<PathBuf>,
    /// Si se aplica la ganancia de álbum en lugar de la de pista.
    pub album_mode: bool,
    /// Volumen objetivo clásico.
    pub target_volume: TargetVolume,
    /// Modo de análisis ReplayGain.
    pub analysis_mode: AnalysisMode,
    /// Objetivo LUFS para el modo EBU R128.
    pub target_loudness: TargetLoudness,
    /// Política de clipping.
    pub clip_policy: ClipPolicy,
    /// Política ante desbordamiento del rango 0–255 en AAC.
    pub range_policy: GainRangePolicy,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
    /// Si no se escribe nada.
    pub dry_run: bool,
    /// Si se crea copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para archivos AAC.
    pub backup_aac: bool,
    /// Concurrencia máxima para el análisis previo.
    pub jobs: usize,
    /// Opciones de edición (wrap, timestamps).
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
    /// Análisis ya calculado para no volver a decodificar audio.
    pub precomputed: Option<PrecomputedAnalysis>,
    /// Pasos explícitos por archivo (misma longitud que `paths`).
    ///
    /// Si es `Some`, sustituye la ganancia calculada a partir del análisis;
    /// se usa para acciones de ganancia máxima sin clipping.
    pub steps_override: Option<Vec<i32>>,
}

impl Default for ApplyRequest {
    fn default() -> Self {
        Self {
            paths: Vec::new(),
            album_mode: false,
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            clip_policy: ClipPolicy::default(),
            range_policy: GainRangePolicy::default(),
            tag_format: TagFormat::default(),
            dry_run: false,
            backup: false,
            backup_aac: false,
            jobs: default_jobs(),
            edit_options: EditOptions::default(),
            parse_options: ParseOptions::default(),
            precomputed: None,
            steps_override: None,
        }
    }
}

/// Canal objetivo de una ganancia constante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConstantGainChannel {
    /// Ambos canales.
    #[default]
    Both,
    /// Solo el canal izquierdo.
    Left,
    /// Solo el canal derecho.
    Right,
}

/// Solicitud de ganancia constante por canal, sin análisis ReplayGain.
#[derive(Debug, Clone, Default)]
pub struct ConstantGainRequest {
    /// Archivos a procesar.
    pub paths: Vec<PathBuf>,
    /// Pasos aplicados al canal izquierdo.
    pub left_steps: i32,
    /// Pasos aplicados al canal derecho.
    pub right_steps: i32,
    /// Política ante desbordamiento del rango 0–255 en AAC.
    pub range_policy: GainRangePolicy,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
    /// Si no se escribe nada.
    pub dry_run: bool,
    /// Si se crea copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para archivos AAC.
    pub backup_aac: bool,
    /// Opciones de edición (wrap, timestamps).
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
}

/// Solicitud de deshacer.
#[derive(Debug, Clone, Default)]
pub struct UndoRequest {
    /// Archivos a deshacer.
    pub paths: Vec<PathBuf>,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
    /// Si no se escribe nada.
    pub dry_run: bool,
    /// Si se crea copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para archivos AAC.
    pub backup_aac: bool,
    /// Opciones de edición.
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
}

/// Solicitud de consulta de etiquetas.
#[derive(Debug, Clone, Default)]
pub struct TagShowRequest {
    /// Archivos a consultar.
    pub paths: Vec<PathBuf>,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
}

/// Campos ReplayGain/MP3Gain editables manualmente.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TagFields {
    /// Ganancia de pista en dB.
    pub track_gain: Option<f64>,
    /// Peak de pista.
    pub track_peak: Option<f64>,
    /// Ganancia de álbum en dB.
    pub album_gain: Option<f64>,
    /// Peak de álbum.
    pub album_peak: Option<f64>,
    /// Rango min/max de pista.
    pub min_max: Option<(i32, i32)>,
    /// Rango min/max de álbum.
    pub album_min_max: Option<(i32, i32)>,
    /// Información de undo: izquierda, derecha y wrap.
    pub undo: Option<(i32, i32, bool)>,
}

/// Solicitud de escritura manual de campos de etiqueta.
#[derive(Debug, Clone, Default)]
pub struct TagSetRequest {
    /// Archivos a actualizar.
    pub paths: Vec<PathBuf>,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
    /// Campos a escribir.
    pub fields: TagFields,
    /// Si no se escribe nada.
    pub dry_run: bool,
    /// Si se crea copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para archivos AAC.
    pub backup_aac: bool,
    /// Opciones de edición.
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
}

/// Solicitud de borrado de campos de ganancia de etiqueta.
#[derive(Debug, Clone, Default)]
pub struct TagDeleteRequest {
    /// Archivos a procesar.
    pub paths: Vec<PathBuf>,
    /// Formato de etiqueta solicitado.
    pub tag_format: TagFormat,
    /// Si no se escribe nada.
    pub dry_run: bool,
    /// Si se crea copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para archivos AAC.
    pub backup_aac: bool,
    /// Opciones de edición.
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
}

/// Resuelve el formato de etiqueta efectivo para un archivo.
///
/// # Errors
/// Propaga errores de lectura de etiquetas.
pub fn resolve_tag_format(path: &Path, requested: TagFormat) -> Result<ResolvedTagFormat> {
    match requested {
        TagFormat::Auto => {
            let ape = read_ape_context(path)?;
            let id3 = read_id3_search(path)?;
            let id3_has = id3.as_ref().is_some_and(tag_has_gain_frames);
            if id3_has && !ape.info.has_any_gain() {
                Ok(ResolvedTagFormat::Id3v2)
            } else {
                Ok(ResolvedTagFormat::Ape)
            }
        }
        TagFormat::Ape => Ok(ResolvedTagFormat::Ape),
        TagFormat::Id3v2 => Ok(ResolvedTagFormat::Id3v2),
        TagFormat::None => Ok(ResolvedTagFormat::None),
    }
}

fn tag_write_for(resolved: ResolvedTagFormat, info: ReplayGainInfo) -> TagWrite {
    match resolved {
        ResolvedTagFormat::Ape => TagWrite::Ape(info),
        ResolvedTagFormat::Id3v2 => TagWrite::Id3(info),
        ResolvedTagFormat::Ilst => TagWrite::Ilst(info),
        ResolvedTagFormat::None => TagWrite::None,
    }
}

fn clamp_aac_steps(steps: i32, min_gain: u8, max_gain: u8) -> (i32, bool) {
    if min_gain == 255 && max_gain == 0 {
        return (steps, false);
    }
    let low = -i32::from(min_gain);
    let high = 255 - i32::from(max_gain);
    let clamped = if low > high {
        steps
    } else {
        steps.clamp(low, high)
    };
    (clamped, clamped != steps)
}

fn track_clip_check(
    analysis_mode: AnalysisMode,
    track: &TrackAnalysis,
    steps: i32,
) -> (bool, Option<i32>) {
    match analysis_mode {
        AnalysisMode::Classic => (
            track_would_clip(track.max_amplitude, steps),
            max_track_steps_without_clipping(track.max_amplitude),
        ),
        AnalysisMode::EbuR128 => {
            let true_peak = track.loudness.map_or(0.0, |metrics| metrics.true_peak);
            (
                album_would_clip(true_peak, steps),
                max_album_steps_without_clipping(true_peak),
            )
        }
    }
}

fn album_clip_check(
    analysis_mode: AnalysisMode,
    album: &AlbumAnalysis,
    steps: i32,
) -> (bool, Option<i32>) {
    match analysis_mode {
        AnalysisMode::Classic => (
            album_would_clip(album.max_peak, steps),
            max_album_steps_without_clipping(album.max_peak),
        ),
        AnalysisMode::EbuR128 => {
            let true_peak = album.loudness.map_or(0.0, |metrics| metrics.true_peak);
            (
                album_would_clip(true_peak, steps),
                max_album_steps_without_clipping(true_peak),
            )
        }
    }
}

fn track_peak_for_tags(analysis_mode: AnalysisMode, track: &TrackAnalysis) -> f64 {
    match analysis_mode {
        AnalysisMode::Classic => track.max_amplitude / 32_768.0,
        AnalysisMode::EbuR128 => track
            .loudness
            .map_or(track.max_amplitude / 32_768.0, |metrics| metrics.true_peak),
    }
}

fn album_peak_for_tags(analysis_mode: AnalysisMode, album: &AlbumAnalysis) -> f64 {
    match analysis_mode {
        AnalysisMode::Classic => album.max_peak,
        AnalysisMode::EbuR128 => album
            .loudness
            .map_or(album.max_peak, |metrics| metrics.true_peak),
    }
}

/// Lee la información de ganancia de un archivo según el formato resuelto.
///
/// # Errors
/// Propaga errores de lectura de etiquetas.
pub fn current_tag_info(path: &Path, format: ResolvedTagFormat) -> Result<ReplayGainInfo> {
    match format {
        ResolvedTagFormat::None => Ok(ReplayGainInfo::default()),
        ResolvedTagFormat::Ape => Ok(read_ape_context(path)?.info),
        ResolvedTagFormat::Id3v2 => {
            let mut info = read_ape_context(path)?.info;
            if let Some(tag) = read_id3_search(path)? {
                decode_gain_info(&tag, &mut info);
            }
            Ok(info)
        }
        ResolvedTagFormat::Ilst => Err(Error::UnsupportedFormat(
            "las etiquetas ilst requieren el backend AAC".to_string(),
        )),
    }
}

/// Aplica campos de etiqueta manuales a [`ReplayGainInfo`].
pub fn apply_tag_fields(info: &mut ReplayGainInfo, fields: &TagFields) {
    if let Some(value) = fields.track_gain {
        info.have_track_gain = true;
        info.track_gain = value;
    }
    if let Some(value) = fields.track_peak {
        info.have_track_peak = true;
        info.track_peak = value;
    }
    if let Some(value) = fields.album_gain {
        info.have_album_gain = true;
        info.album_gain = value;
    }
    if let Some(value) = fields.album_peak {
        info.have_album_peak = true;
        info.album_peak = value;
    }
    if let Some((min, max)) = fields.min_max {
        info.have_min_max = true;
        info.min_gain = min;
        info.max_gain = max;
    }
    if let Some((min, max)) = fields.album_min_max {
        info.have_album_min_max = true;
        info.album_min_gain = min;
        info.album_max_gain = max;
    }
    if let Some((left, right, wrap)) = fields.undo {
        info.have_undo = true;
        info.undo_left = left;
        info.undo_right = right;
        info.undo_wrap = wrap;
    }
}

/// Crea una copia de seguridad sidecar con nombre único.
///
/// # Errors
/// Propaga errores de E/S.
pub fn create_backup(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path.file_name().unwrap_or_default();
    let mut base = name.to_os_string();
    base.push(".mp3gain-backup");
    let mut candidate = parent.join(&base);
    let mut counter = 1usize;
    while candidate.exists() {
        let mut next = base.clone();
        next.push(format!(".{counter}"));
        candidate = parent.join(next);
        counter += 1;
    }
    fs::copy(path, &candidate)?;
    Ok(candidate)
}

/// Analiza un lote de archivos en modo pista o álbum.
///
/// En modo pista usa hasta `jobs` hilos con resultados en el orden de entrada.
/// En modo álbum analiza cada pista de forma aislada con hasta `jobs` hilos y
/// fusiona las aportaciones en el orden de entrada, obteniendo el mismo
/// resultado que la acumulación secuencial clásica. Usa solo el backend MP3,
/// igual que el comportamiento anterior a la Fase 5.
#[must_use]
pub fn analyze_paths(request: &AnalysisRequest, control: &BatchControl) -> AnalysisBatch {
    analyze_paths_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Analiza un lote de archivos con un registro de formatos inyectado.
///
/// En modo pista usa hasta `jobs` hilos con resultados en el orden de entrada.
/// En modo álbum analiza cada pista de forma aislada con hasta `jobs` hilos y
/// fusiona los histogramas o segmentos de loudness en el orden de entrada,
/// preservando la semántica exacta del algoritmo clásico también en álbumes
/// mixtos MP3+AAC. Los backends AAC serializan sus operaciones en la capa FFI
/// mientras los MP3 conservan el paralelismo.
#[must_use]
pub fn analyze_paths_with_formats(
    request: &AnalysisRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> AnalysisBatch {
    let analysis_options = AnalysisOptions {
        max_amplitude_only: request.peak_only,
    };
    let count = request.paths.len();
    let mut slots: Vec<Option<Result<TrackAnalysis>>> = (0..count).map(|_| None).collect();
    let mut album = None;

    if request.album_mode {
        if request.jobs <= 1 || count <= 1 {
            let mut accumulator =
                AlbumAccumulator::new_with_mode(request.parse_options, request.analysis_mode);
            for (index, path) in request.paths.iter().enumerate() {
                if control.check_cancelled().is_err() {
                    slots[index] = Some(Err(Error::Cancelled));
                    break;
                }
                let file_control = control.file_control(index);
                let result = match formats.detect(path) {
                    Ok(backend) => accumulator.analyze_track_with_control(
                        backend.as_ref(),
                        path,
                        analysis_options,
                        &file_control,
                    ),
                    Err(error) => Err(error),
                };
                let cancelled = matches!(result, Err(Error::Cancelled));
                slots[index] = Some(result);
                if cancelled {
                    break;
                }
            }
            if !control.is_cancelled() {
                album = accumulator.album_analysis(request.peak_only).ok();
            }
        } else {
            let mut isolated: Vec<Option<IsolatedTrackAnalysis>> =
                (0..count).map(|_| None).collect();
            let workers = request.jobs.min(count).max(1);
            let next = AtomicUsize::new(0);
            let (sender, receiver) = mpsc::channel::<(usize, IsolatedTrackAnalysis)>();
            thread::scope(|scope| {
                for _ in 0..workers {
                    let sender = sender.clone();
                    let next = &next;
                    let paths = &request.paths;
                    scope.spawn(move || {
                        loop {
                            let index = next.fetch_add(1, Ordering::Relaxed);
                            if index >= paths.len() {
                                break;
                            }
                            if control.check_cancelled().is_err() {
                                let _ = sender.send((
                                    index,
                                    IsolatedTrackAnalysis {
                                        track: Err(Error::Cancelled),
                                        contribution: None,
                                    },
                                ));
                                break;
                            }
                            let file_control = control.file_control(index);
                            let result = match formats.detect(&paths[index]) {
                                Ok(backend) => analyze_track_isolated(
                                    request.parse_options,
                                    request.analysis_mode,
                                    backend.as_ref(),
                                    &paths[index],
                                    analysis_options,
                                    &file_control,
                                ),
                                Err(error) => IsolatedTrackAnalysis {
                                    track: Err(error),
                                    contribution: None,
                                },
                            };
                            let cancelled = matches!(result.track, Err(Error::Cancelled));
                            if sender.send((index, result)).is_err() {
                                break;
                            }
                            if cancelled {
                                break;
                            }
                        }
                    });
                }
                drop(sender);
                for (index, result) in receiver {
                    isolated[index] = Some(result);
                }
            });
            if !control.is_cancelled() {
                let mut accumulator =
                    AlbumAccumulator::new_with_mode(request.parse_options, request.analysis_mode);
                for result in isolated.iter().flatten() {
                    if let Some(contribution) = &result.contribution {
                        accumulator.merge_contribution(contribution);
                    }
                }
                album = accumulator.album_analysis(request.peak_only).ok();
            }
            for (index, result) in isolated.into_iter().enumerate() {
                slots[index] = Some(result.map_or_else(
                    || {
                        if control.is_cancelled() {
                            Err(Error::Cancelled)
                        } else {
                            Err(Error::InvalidInput(
                                "análisis de álbum no completado".to_string(),
                            ))
                        }
                    },
                    |isolated| isolated.track,
                ));
            }
        }
    } else if request.jobs <= 1 || count <= 1 {
        for (index, path) in request.paths.iter().enumerate() {
            if control.check_cancelled().is_err() {
                slots[index] = Some(Err(Error::Cancelled));
                break;
            }
            let file_control = control.file_control(index);
            let result = analyze_track_file_with_formats_mode(
                formats,
                path,
                analysis_options,
                request.parse_options,
                request.analysis_mode,
                &file_control,
            );
            let cancelled = matches!(result, Err(Error::Cancelled));
            slots[index] = Some(result);
            if cancelled {
                break;
            }
        }
    } else {
        let workers = request.jobs.min(count).max(1);
        let next = AtomicUsize::new(0);
        let (sender, receiver) = mpsc::channel::<(usize, Result<TrackAnalysis>)>();
        thread::scope(|scope| {
            for _ in 0..workers {
                let sender = sender.clone();
                let next = &next;
                let paths = &request.paths;
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= paths.len() {
                            break;
                        }
                        if control.check_cancelled().is_err() {
                            let _ = sender.send((index, Err(Error::Cancelled)));
                            break;
                        }
                        let file_control = control.file_control(index);
                        let result = analyze_track_file_with_formats_mode(
                            formats,
                            &paths[index],
                            analysis_options,
                            request.parse_options,
                            request.analysis_mode,
                            &file_control,
                        );
                        let cancelled = matches!(result, Err(Error::Cancelled));
                        if sender.send((index, result)).is_err() {
                            break;
                        }
                        if cancelled {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            for (index, result) in receiver {
                slots[index] = Some(result);
            }
        });
    }

    let tracks: Vec<Result<TrackAnalysis>> = slots
        .into_iter()
        .map(|slot| {
            slot.unwrap_or_else(|| {
                if control.is_cancelled() {
                    Err(Error::Cancelled)
                } else {
                    Err(Error::InvalidInput(
                        "análisis paralelo no completado".to_string(),
                    ))
                }
            })
        })
        .collect();
    let effective_tracks = if request.peak_only {
        vec![None; tracks.len()]
    } else {
        tracks
            .iter()
            .map(|result| {
                result.as_ref().ok().and_then(|track| {
                    effective_gain_for_mode(
                        track.gain_db,
                        request.analysis_mode,
                        request.target_volume,
                        request.target_loudness,
                    )
                    .ok()
                })
            })
            .collect()
    };
    let effective_album = if request.peak_only {
        None
    } else {
        album.as_ref().and_then(|album| {
            effective_gain_for_mode(
                album.gain_db,
                request.analysis_mode,
                request.target_volume,
                request.target_loudness,
            )
            .ok()
        })
    };
    AnalysisBatch {
        album,
        effective_album,
        tracks,
        effective_tracks,
    }
}

/// Aplica ganancia y etiquetas a un lote de archivos.
#[must_use]
pub fn apply_gain_batch(request: &ApplyRequest, control: &BatchControl) -> BatchOutcome {
    apply_gain_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`apply_gain_batch()`] con un registro de formatos inyectado.
#[must_use]
pub fn apply_gain_batch_with_formats(
    request: &ApplyRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    if let Some(steps) = &request.steps_override {
        if steps.len() != request.paths.len() {
            let files = request
                .paths
                .iter()
                .map(|path| {
                    let mut file = FileOutcome::new(path);
                    file.fail(FileFailure::Engine(Error::InvalidInput(
                        "la cantidad de pasos explícitos no coincide con los archivos".to_string(),
                    )));
                    file
                })
                .collect();
            return BatchOutcome {
                album: None,
                effective_album: None,
                files,
            };
        }
    }
    let (analysis, missing_tracks, album_missing) = if let Some(precomputed) = &request.precomputed
    {
        let count = request.paths.len();
        let mut missing_tracks = Vec::with_capacity(count);
        let mut tracks = Vec::with_capacity(count);
        for index in 0..count {
            let track = precomputed.tracks.get(index).and_then(|slot| *slot);
            let valid = track.is_some_and(|track| {
                request.analysis_mode != AnalysisMode::EbuR128 || track.loudness.is_some()
            });
            missing_tracks.push(!valid);
            match track {
                Some(track) if valid => tracks.push(Ok(track)),
                _ => tracks.push(Err(Error::InvalidInput(
                    "se requiere análisis previo".to_string(),
                ))),
            }
        }
        let effective_tracks = tracks
            .iter()
            .map(|result| {
                result.as_ref().ok().and_then(|track| {
                    effective_gain_for_mode(
                        track.gain_db,
                        request.analysis_mode,
                        request.target_volume,
                        request.target_loudness,
                    )
                    .ok()
                })
            })
            .collect();
        let album = if request.album_mode {
            precomputed.album
        } else {
            None
        };
        let album_missing = request.album_mode
            && album.is_none_or(|album| {
                request.analysis_mode == AnalysisMode::EbuR128 && album.loudness.is_none()
            });
        let effective_album = album.and_then(|album| {
            effective_gain_for_mode(
                album.gain_db,
                request.analysis_mode,
                request.target_volume,
                request.target_loudness,
            )
            .ok()
        });
        (
            AnalysisBatch {
                album,
                effective_album,
                tracks,
                effective_tracks,
            },
            missing_tracks,
            album_missing,
        )
    } else {
        let analysis_request = AnalysisRequest {
            paths: request.paths.clone(),
            album_mode: request.album_mode,
            peak_only: false,
            jobs: request.jobs,
            parse_options: request.parse_options,
            target_volume: request.target_volume,
            analysis_mode: request.analysis_mode,
            target_loudness: request.target_loudness,
        };
        let analysis = analyze_paths_with_formats(&analysis_request, control, formats);
        (analysis, vec![false; request.paths.len()], false)
    };
    let mut files = Vec::with_capacity(request.paths.len());

    for (index, ((path, track_result), effective_track)) in request
        .paths
        .iter()
        .zip(analysis.tracks)
        .zip(analysis.effective_tracks)
        .enumerate()
    {
        let mut file = FileOutcome::new(path);
        if control.check_cancelled().is_err() {
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        file.effective_track = effective_track;
        if missing_tracks.get(index).copied().unwrap_or(false) {
            file.fail(FileFailure::AnalysisNeeded);
            files.push(file);
            continue;
        }
        let track = match track_result {
            Ok(track) => track,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        if request.analysis_mode == AnalysisMode::EbuR128 && track.loudness.is_none() {
            file.fail(FileFailure::AnalysisNeeded);
            files.push(file);
            continue;
        }
        file.track = Some(track);
        file.stream = track.stream;
        file.album = analysis.album;
        file.effective_album = analysis.effective_album;
        if album_missing {
            file.fail(FileFailure::AnalysisNeeded);
            files.push(file);
            continue;
        }
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };

        let override_steps = request
            .steps_override
            .as_ref()
            .and_then(|values| values.get(index).copied());
        let (mut steps, album_result) = if request.album_mode {
            let Some(album) = analysis.album else {
                file.fail(FileFailure::AlbumAnalysisFailed);
                files.push(file);
                continue;
            };
            if request.analysis_mode == AnalysisMode::EbuR128 && album.loudness.is_none() {
                file.fail(FileFailure::AnalysisNeeded);
                files.push(file);
                continue;
            }
            let effective = analysis.effective_album.or_else(|| {
                effective_gain_for_mode(
                    album.gain_db,
                    request.analysis_mode,
                    request.target_volume,
                    request.target_loudness,
                )
                .ok()
            });
            let Some(effective) = effective else {
                file.fail(FileFailure::Engine(Error::InvalidInput(
                    "no se pudo calcular la ganancia de álbum".to_string(),
                )));
                files.push(file);
                continue;
            };
            file.effective_album = Some(effective);
            let applied_steps = override_steps.unwrap_or(effective.gain_steps);
            let (would_clip, max_no_clip) =
                album_clip_check(request.analysis_mode, &album, applied_steps);
            (
                applied_steps,
                Some((applied_steps, would_clip, max_no_clip)),
            )
        } else {
            let Some(effective) = effective_track.or_else(|| {
                effective_gain_for_mode(
                    track.gain_db,
                    request.analysis_mode,
                    request.target_volume,
                    request.target_loudness,
                )
                .ok()
            }) else {
                file.fail(FileFailure::Engine(Error::InvalidInput(
                    "no se pudo calcular la ganancia de pista".to_string(),
                )));
                files.push(file);
                continue;
            };
            file.effective_track = Some(effective);
            let applied_steps = override_steps.unwrap_or(effective.gain_steps);
            let (would_clip, max_no_clip) =
                track_clip_check(request.analysis_mode, &track, applied_steps);
            (
                applied_steps,
                Some((applied_steps, would_clip, max_no_clip)),
            )
        };

        let Some((_gain_steps, would_clip, max_no_clip)) = album_result else {
            files.push(file);
            continue;
        };

        if would_clip {
            match request.clip_policy {
                ClipPolicy::Error => {
                    file.fail(FileFailure::ClipError);
                    files.push(file);
                    continue;
                }
                ClipPolicy::Skip => {
                    file.status = FileStatus::Skipped;
                    file.warnings.push(OutcomeWarning::ClipSkipped);
                    files.push(file);
                    continue;
                }
                ClipPolicy::Clamp => {
                    if let Some(max_steps) = max_no_clip {
                        if steps > max_steps {
                            file.warnings.push(OutcomeWarning::ClipClamped {
                                original_steps: steps,
                                clamped_steps: max_steps,
                            });
                            steps = max_steps;
                        }
                    }
                }
                ClipPolicy::Allow => {
                    file.warnings.push(OutcomeWarning::ClipAllowed);
                }
            }
        }
        if backend.format() == AudioFormat::Aac && request.range_policy == GainRangePolicy::Clamp {
            let (min_gain, max_gain) = if request.album_mode {
                analysis.album.map_or((255, 0), |album| {
                    (album.min_global_gain, album.max_global_gain)
                })
            } else {
                (track.min_global_gain, track.max_global_gain)
            };
            let (clamped, changed) = clamp_aac_steps(steps, min_gain, max_gain);
            if changed {
                file.warnings.push(OutcomeWarning::GainRangeClamped {
                    original_steps: steps,
                    clamped_steps: clamped,
                });
                steps = clamped;
            }
        }
        file.applied_steps = Some(steps);
        if backend.format() == AudioFormat::Aac && steps != 0 {
            file.warnings.push(OutcomeWarning::AacUndoNotBitExact);
        }
        if request.dry_run {
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }

        let resolved = match backend.resolve_tag_format(path, request.tag_format) {
            Ok(format) => format,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        let mut new_info = None;
        let tag_write = match resolved {
            ResolvedTagFormat::None => TagWrite::None,
            ResolvedTagFormat::Ape | ResolvedTagFormat::Id3v2 | ResolvedTagFormat::Ilst => {
                let mut info = match backend.read_replaygain(path, resolved) {
                    Ok(info) => info,
                    Err(error) => {
                        file.fail(FileFailure::Engine(error));
                        files.push(file);
                        continue;
                    }
                };
                if request.album_mode {
                    if let Some(album) = analysis.album {
                        info.have_album_gain = true;
                        info.album_gain = album.gain_db;
                        info.have_album_peak = true;
                        info.album_peak = album_peak_for_tags(request.analysis_mode, &album);
                        info.have_album_min_max = true;
                        info.album_min_gain = i32::from(album.min_global_gain);
                        info.album_max_gain = i32::from(album.max_global_gain);
                    }
                } else {
                    info.have_track_gain = true;
                    info.track_gain = track.gain_db;
                    info.have_track_peak = true;
                    info.track_peak = track_peak_for_tags(request.analysis_mode, &track);
                    info.have_min_max = true;
                    info.min_gain = i32::from(track.min_global_gain);
                    info.max_gain = i32::from(track.max_global_gain);
                }
                if steps != 0 {
                    let wrap = backend.format() == AudioFormat::Mp3 && request.edit_options.wrap;
                    info.apply_gain_change(steps, steps, wrap);
                }
                new_info = Some(info);
                tag_write_for(resolved, info)
            }
        };

        if request.backup || (request.backup_aac && backend.format() == AudioFormat::Aac) {
            match create_backup(path) {
                Ok(backup) => file
                    .warnings
                    .push(OutcomeWarning::BackupCreated { path: backup }),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        }

        let file_control = control.file_control(index);
        let edit_request = BackendEditRequest {
            path,
            change: GainChange::uniform(steps),
            edit_options: request.edit_options,
            tag_write: &tag_write,
            preserve_timestamps: request.edit_options.preserve_timestamps,
            parse_options: request.parse_options,
            control: &file_control,
        };
        match backend.edit_track(&edit_request) {
            Ok(_) => {
                file.status = FileStatus::Applied;
                file.tag_info = new_info;
                file.applied_steps = Some(steps);
            }
            Err(error) => {
                file.fail(FileFailure::Engine(error));
            }
        }
        files.push(file);
    }

    BatchOutcome {
        album: analysis.album,
        effective_album: analysis.effective_album,
        files,
    }
}

/// Aplica una ganancia constante por canal y actualiza las etiquetas del lote.
#[must_use]
pub fn apply_constant_gain_batch(
    request: &ConstantGainRequest,
    control: &BatchControl,
) -> BatchOutcome {
    apply_constant_gain_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`apply_constant_gain_batch()`] con un registro de formatos.
#[must_use]
pub fn apply_constant_gain_batch_with_formats(
    request: &ConstantGainRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    let mut files = Vec::with_capacity(request.paths.len());
    for (index, path) in request.paths.iter().enumerate() {
        let mut file = FileOutcome::new(path);
        if control.check_cancelled().is_err() {
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        file.stream = backend.validate(path).ok();
        if request.dry_run && backend.format() != AudioFormat::Aac {
            let display_steps = if request.left_steps == request.right_steps {
                request.left_steps
            } else {
                request.left_steps + request.right_steps
            };
            file.applied_steps = Some(display_steps);
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }
        let resolved = match backend.resolve_tag_format(path, request.tag_format) {
            Ok(format) => format,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        let current_info = if resolved == ResolvedTagFormat::None {
            None
        } else {
            match backend.read_replaygain(path, resolved) {
                Ok(info) => Some(info),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        };
        let mut left = request.left_steps;
        let mut right = request.right_steps;
        if backend.format() == AudioFormat::Aac
            && request.range_policy == GainRangePolicy::Clamp
            && left == right
        {
            let limits = match current_info {
                Some(info) if info.have_min_max => Some((
                    info.min_gain.clamp(0, 255) as u8,
                    info.max_gain.clamp(0, 255) as u8,
                )),
                _ => {
                    let scan_control = control.file_control(index);
                    match scan_gain_limits_with_backend(
                        backend.as_ref(),
                        path,
                        request.parse_options,
                        &scan_control,
                    ) {
                        Ok(limits) => Some(limits),
                        Err(error) => {
                            file.fail(FileFailure::Engine(error));
                            files.push(file);
                            continue;
                        }
                    }
                }
            };
            if let Some((min_gain, max_gain)) = limits {
                let (clamped, changed) = clamp_aac_steps(left, min_gain, max_gain);
                if changed {
                    file.warnings.push(OutcomeWarning::GainRangeClamped {
                        original_steps: left,
                        clamped_steps: clamped,
                    });
                    left = clamped;
                    right = clamped;
                }
            }
        }
        let display_steps = if left == right { left } else { left + right };
        file.applied_steps = Some(display_steps);
        if backend.format() == AudioFormat::Aac && (left != 0 || right != 0) {
            file.warnings.push(OutcomeWarning::AacUndoNotBitExact);
        }
        if request.dry_run {
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }
        let mut new_info = None;
        let tag_write = match resolved {
            ResolvedTagFormat::None => TagWrite::None,
            ResolvedTagFormat::Ape | ResolvedTagFormat::Id3v2 | ResolvedTagFormat::Ilst => {
                let Some(mut info) = current_info else {
                    file.fail(FileFailure::Engine(Error::InvalidInput(
                        "no se pudo leer la etiqueta del archivo".to_string(),
                    )));
                    files.push(file);
                    continue;
                };
                let wrap = backend.format() == AudioFormat::Mp3 && request.edit_options.wrap;
                info.apply_gain_change(left, right, wrap);
                new_info = Some(info);
                tag_write_for(resolved, info)
            }
        };
        if request.backup || (request.backup_aac && backend.format() == AudioFormat::Aac) {
            match create_backup(path) {
                Ok(backup) => file
                    .warnings
                    .push(OutcomeWarning::BackupCreated { path: backup }),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        }
        let file_control = control.file_control(index);
        let edit_request = BackendEditRequest {
            path,
            change: GainChange::new(left, right),
            edit_options: request.edit_options,
            tag_write: &tag_write,
            preserve_timestamps: request.edit_options.preserve_timestamps,
            parse_options: request.parse_options,
            control: &file_control,
        };
        match backend.edit_track(&edit_request) {
            Ok(_) => {
                file.status = FileStatus::Applied;
                file.tag_info = new_info;
            }
            Err(error) => {
                file.fail(FileFailure::Engine(error));
            }
        }
        files.push(file);
    }
    BatchOutcome {
        album: None,
        effective_album: None,
        files,
    }
}

/// Deshace los cambios de ganancia de un lote usando la etiqueta de undo.
#[must_use]
pub fn undo_batch(request: &UndoRequest, control: &BatchControl) -> BatchOutcome {
    undo_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`undo_batch()`] con un registro de formatos inyectado.
#[must_use]
pub fn undo_batch_with_formats(
    request: &UndoRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    let mut files = Vec::with_capacity(request.paths.len());
    for (index, path) in request.paths.iter().enumerate() {
        let mut file = FileOutcome::new(path);
        if control.check_cancelled().is_err() {
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        let resolved = match backend.resolve_tag_format(path, request.tag_format) {
            Ok(format) => format,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        if resolved == ResolvedTagFormat::None {
            file.fail(FileFailure::TagFormatNone);
            files.push(file);
            continue;
        }
        file.stream = backend.validate(path).ok();
        let info = match backend.read_replaygain(path, resolved) {
            Ok(info) => info,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        file.tag_info = Some(info);
        if !info.have_undo || (info.undo_left == 0 && info.undo_right == 0) {
            file.fail(FileFailure::NoUndo);
            files.push(file);
            continue;
        }
        let left = info.undo_left;
        let right = info.undo_right;
        file.applied_steps = Some(left);
        if backend.format() == AudioFormat::Aac {
            file.warnings.push(OutcomeWarning::AacUndoNotBitExact);
        }
        if request.dry_run {
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }
        if request.backup || (request.backup_aac && backend.format() == AudioFormat::Aac) {
            match create_backup(path) {
                Ok(backup) => file
                    .warnings
                    .push(OutcomeWarning::BackupCreated { path: backup }),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        }
        let mut new_info = info;
        new_info.apply_gain_change(left, right, false);
        let tag_write = tag_write_for(resolved, new_info);
        let file_control = control.file_control(index);
        let edit_request = BackendEditRequest {
            path,
            change: GainChange::new(left, right),
            edit_options: request.edit_options,
            tag_write: &tag_write,
            preserve_timestamps: request.edit_options.preserve_timestamps,
            parse_options: request.parse_options,
            control: &file_control,
        };
        match backend.edit_track(&edit_request) {
            Ok(_) => {
                file.status = FileStatus::Undone;
                file.tag_info = Some(new_info);
                file.applied_steps = Some(left);
            }
            Err(error) => {
                file.fail(FileFailure::Engine(error));
            }
        }
        files.push(file);
    }
    BatchOutcome {
        album: None,
        effective_album: None,
        files,
    }
}

/// Consulta las etiquetas ReplayGain/MP3Gain de un lote.
#[must_use]
pub fn tag_show_batch(request: &TagShowRequest, control: &BatchControl) -> BatchOutcome {
    tag_show_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`tag_show_batch()`] con un registro de formatos inyectado.
#[must_use]
pub fn tag_show_batch_with_formats(
    request: &TagShowRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    let mut files = Vec::with_capacity(request.paths.len());
    for (index, path) in request.paths.iter().enumerate() {
        if control.check_cancelled().is_err() {
            let mut file = FileOutcome::new(path);
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        let mut file = FileOutcome::new(path);
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        let resolved = match backend.resolve_tag_format(path, request.tag_format) {
            Ok(format) => format,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        if resolved == ResolvedTagFormat::None {
            file.fail(FileFailure::TagFormatNone);
            files.push(file);
            continue;
        }
        file.stream = backend.validate(path).ok();
        match backend.read_replaygain(path, resolved) {
            Ok(info) => {
                file.status = FileStatus::Ok;
                file.tag_info = Some(info);
            }
            Err(error) => file.fail(FileFailure::Engine(error)),
        }
        let _ = index;
        files.push(file);
    }
    BatchOutcome {
        album: None,
        effective_album: None,
        files,
    }
}

/// Escribe campos ReplayGain/MP3Gain seleccionados sin tocar el audio.
#[must_use]
pub fn tag_set_batch(request: &TagSetRequest, control: &BatchControl) -> BatchOutcome {
    tag_set_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`tag_set_batch()`] con un registro de formatos inyectado.
#[must_use]
pub fn tag_set_batch_with_formats(
    request: &TagSetRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    let mut files = Vec::with_capacity(request.paths.len());
    for (index, path) in request.paths.iter().enumerate() {
        if control.check_cancelled().is_err() {
            let mut file = FileOutcome::new(path);
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        let mut file = FileOutcome::new(path);
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        let resolved = match backend.resolve_tag_format(path, request.tag_format) {
            Ok(format) => format,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        if resolved == ResolvedTagFormat::None {
            file.fail(FileFailure::TagFormatNone);
            files.push(file);
            continue;
        }
        file.stream = backend.validate(path).ok();
        let mut info = match backend.read_replaygain(path, resolved) {
            Ok(info) => info,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        apply_tag_fields(&mut info, &request.fields);
        file.tag_info = Some(info);
        if request.dry_run {
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }
        if request.backup || (request.backup_aac && backend.format() == AudioFormat::Aac) {
            match create_backup(path) {
                Ok(backup) => file
                    .warnings
                    .push(OutcomeWarning::BackupCreated { path: backup }),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        }
        let tag_write = tag_write_for(resolved, info);
        let file_control = control.file_control(index);
        let edit_request = BackendEditRequest {
            path,
            change: GainChange::uniform(0),
            edit_options: request.edit_options,
            tag_write: &tag_write,
            preserve_timestamps: request.edit_options.preserve_timestamps,
            parse_options: request.parse_options,
            control: &file_control,
        };
        match backend.edit_track(&edit_request) {
            Ok(_) => {
                file.status = FileStatus::Updated;
                file.tag_info = Some(info);
            }
            Err(error) => file.fail(FileFailure::Engine(error)),
        }
        files.push(file);
    }
    BatchOutcome {
        album: None,
        effective_album: None,
        files,
    }
}

/// Elimina los campos de ganancia ReplayGain/MP3Gain de un lote.
#[must_use]
pub fn tag_delete_batch(request: &TagDeleteRequest, control: &BatchControl) -> BatchOutcome {
    tag_delete_batch_with_formats(request, control, &FormatRegistry::mp3_only())
}

/// Variante de [`tag_delete_batch()`] con un registro de formatos inyectado.
#[must_use]
pub fn tag_delete_batch_with_formats(
    request: &TagDeleteRequest,
    control: &BatchControl,
    formats: &FormatRegistry,
) -> BatchOutcome {
    let mut files = Vec::with_capacity(request.paths.len());
    for (index, path) in request.paths.iter().enumerate() {
        if control.check_cancelled().is_err() {
            let mut file = FileOutcome::new(path);
            file.fail(FileFailure::Engine(Error::Cancelled));
            files.push(file);
            continue;
        }
        let mut file = FileOutcome::new(path);
        let backend = match formats.detect(path) {
            Ok(backend) => backend,
            Err(error) => {
                file.fail(FileFailure::Engine(error));
                files.push(file);
                continue;
            }
        };
        file.stream = backend.validate(path).ok();
        let tag_write = if backend.format() == AudioFormat::Aac {
            match backend.resolve_tag_format(path, request.tag_format) {
                Ok(ResolvedTagFormat::None) => {
                    file.fail(FileFailure::TagFormatNone);
                    files.push(file);
                    continue;
                }
                Ok(_) => TagWrite::Delete { use_id3: false },
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        } else {
            let use_id3 = match request.tag_format {
                TagFormat::Auto | TagFormat::Id3v2 => true,
                TagFormat::Ape => false,
                TagFormat::None => {
                    file.fail(FileFailure::TagFormatNone);
                    files.push(file);
                    continue;
                }
            };
            TagWrite::Delete { use_id3 }
        };
        if request.dry_run {
            file.status = FileStatus::Planned;
            files.push(file);
            continue;
        }
        if request.backup || (request.backup_aac && backend.format() == AudioFormat::Aac) {
            match create_backup(path) {
                Ok(backup) => file
                    .warnings
                    .push(OutcomeWarning::BackupCreated { path: backup }),
                Err(error) => {
                    file.fail(FileFailure::Engine(error));
                    files.push(file);
                    continue;
                }
            }
        }
        let file_control = control.file_control(index);
        let edit_request = BackendEditRequest {
            path,
            change: GainChange::uniform(0),
            edit_options: request.edit_options,
            tag_write: &tag_write,
            preserve_timestamps: request.edit_options.preserve_timestamps,
            parse_options: request.parse_options,
            control: &file_control,
        };
        match backend.edit_track(&edit_request) {
            Ok(_) => file.status = FileStatus::Deleted,
            Err(error) => file.fail(FileFailure::Engine(error)),
        }
        files.push(file);
    }
    BatchOutcome {
        album: None,
        effective_album: None,
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(relative: &str) -> PathBuf {
        Path::new("../..").join("tests/corpus").join(relative)
    }

    #[test]
    fn target_volume_validation_and_rounding() {
        let default = TargetVolume::default();
        assert_eq!(default.db(), 89.0);
        assert_eq!(default.offset_db(), 0.0);
        let rounded = TargetVolume::new(89.04).expect("target");
        assert_eq!(rounded.db(), 89.0);
        let rounded_up = TargetVolume::new(89.06).expect("target");
        assert_eq!(rounded_up.db(), 89.1);
        assert!(TargetVolume::new(74.9).is_err());
        assert!(TargetVolume::new(105.1).is_err());
        assert!(TargetVolume::new(f64::NAN).is_err());
    }

    #[test]
    fn target_offset_is_applied_before_step_conversion() {
        let target = TargetVolume::new(95.0).expect("target");
        let raw = -3.456_789_f64;
        let effective = target.effective_gain(raw).expect("effective");
        assert!((effective.gain_db - (raw + 6.0)).abs() < 1e-9);
        assert_eq!(
            effective.gain_steps,
            db_to_gain_steps(raw + 6.0).expect("steps")
        );
        let default_effective = TargetVolume::default()
            .effective_gain(raw)
            .expect("effective");
        assert_eq!(
            default_effective.gain_steps,
            db_to_gain_steps(raw).expect("steps")
        );
    }

    #[test]
    fn effective_gain_for_mode_applies_each_reference_offset() {
        let volume = TargetVolume::new(95.0).expect("volume");
        let loudness = TargetLoudness::new(-14.0).expect("loudness");
        let classic =
            effective_gain_for_mode(2.0, AnalysisMode::Classic, volume, loudness).expect("classic");
        assert!((classic.gain_db - 8.0).abs() < 1e-12);
        assert_eq!(
            classic.gain_steps,
            db_to_gain_steps(8.0).expect("classic steps")
        );
        let r128 =
            effective_gain_for_mode(2.0, AnalysisMode::EbuR128, volume, loudness).expect("r128");
        assert!((r128.gain_db - 6.0).abs() < 1e-12);
        assert_eq!(r128.gain_steps, db_to_gain_steps(6.0).expect("r128 steps"));
        let default_loudness = TargetLoudness::default();
        assert_eq!(default_loudness.lufs(), -18.0);
        assert_eq!(default_loudness.offset_db(), 0.0);
        assert!(TargetLoudness::new(-30.1).is_err());
        assert!(TargetLoudness::new(-4.9).is_err());
        assert!(TargetLoudness::new(f64::NAN).is_err());
    }

    #[test]
    fn r128_apply_writes_rg2_tags_and_undo_restores_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("r128.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");

        let analysis = analyze_paths(
            &AnalysisRequest {
                paths: vec![path.clone()],
                analysis_mode: AnalysisMode::EbuR128,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let track = analysis.tracks[0].as_ref().expect("track");
        let metrics = track.loudness.expect("loudness");
        let lufs = metrics.integrated_lufs.expect("lufs");
        assert!((track.gain_db - (-18.0 - lufs)).abs() < 1e-12);
        assert_eq!(
            track.gain_steps,
            db_to_gain_steps(track.gain_db).expect("steps")
        );

        let applied = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                analysis_mode: AnalysisMode::EbuR128,
                clip_policy: ClipPolicy::Allow,
                tag_format: TagFormat::Ape,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(applied.files[0].status, FileStatus::Applied);
        let applied_steps = applied.files[0].applied_steps.expect("applied steps");
        assert_eq!(applied_steps, track.gain_steps);

        let expected_gain = track.gain_db - f64::from(applied_steps) * 1.505;
        let expected_peak = metrics.true_peak * 2.0_f64.powf(f64::from(applied_steps) / 4.0);
        let info = applied.files[0].tag_info.expect("tag info");
        assert!((info.track_gain - expected_gain).abs() < 1e-6);
        assert!((info.track_peak - expected_peak).abs() < 1e-3);

        let persisted = read_ape_context(&path).expect("ape").info;
        assert!(persisted.have_track_gain);
        assert!(persisted.have_track_peak);
        assert!((persisted.track_gain - expected_gain).abs() < 1e-4);
        assert!((persisted.track_peak - expected_peak).abs() < 1e-4);

        let undone = undo_batch(
            &UndoRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                ..UndoRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(undone.files[0].status, FileStatus::Undone);
        let after = fs::read(&path).expect("read after undo");
        assert!(after.len() >= original.len());
        assert_eq!(&after[..original.len()], original.as_slice());
    }

    #[test]
    fn analyze_track_and_album_match_between_sequential_and_parallel() {
        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let sequential = analyze_paths(
            &AnalysisRequest {
                paths: vec![path.clone()],
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let parallel = analyze_paths(
            &AnalysisRequest {
                paths: vec![path.clone(), path.clone()],
                jobs: 2,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let first = sequential.tracks[0].as_ref().expect("track");
        let second = parallel.tracks[0].as_ref().expect("track");
        assert!((first.gain_db - second.gain_db).abs() < 1e-12);
        assert_eq!(first.gain_steps, second.gain_steps);
        assert!(sequential.effective_tracks[0].is_some());

        let album = analyze_paths(
            &AnalysisRequest {
                paths: vec![path],
                album_mode: true,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        assert!(album.album.is_some());
        assert!(album.effective_album.is_some());
    }

    #[test]
    fn album_analysis_parallel_matches_sequential() {
        let paths = vec![
            fixture("real/mpeg1_44100_stereo_cbr_128.mp3"),
            fixture("real/mpeg1_44100_mono_cbr_64.mp3"),
            fixture("real/mpeg1_48000_stereo_cbr_128.mp3"),
            fixture("real/mpeg2_22050_stereo_cbr_64.mp3"),
            fixture("real/mpeg25_11025_stereo_cbr_32.mp3"),
        ];
        let cases = [
            (AnalysisMode::Classic, false),
            (AnalysisMode::EbuR128, false),
            (AnalysisMode::Classic, true),
            (AnalysisMode::EbuR128, true),
        ];
        for (analysis_mode, peak_only) in cases {
            let run = |jobs: usize| {
                analyze_paths(
                    &AnalysisRequest {
                        paths: paths.clone(),
                        album_mode: true,
                        peak_only,
                        jobs,
                        analysis_mode,
                        ..AnalysisRequest::default()
                    },
                    &BatchControl::new(),
                )
            };
            let sequential = run(1);
            let parallel = run(4);
            assert_eq!(sequential.tracks.len(), parallel.tracks.len());
            for (index, (seq, par)) in sequential.tracks.iter().zip(&parallel.tracks).enumerate() {
                let seq = seq
                    .as_ref()
                    .unwrap_or_else(|error| panic!("secuencial {index}: {error}"));
                let par = par
                    .as_ref()
                    .unwrap_or_else(|error| panic!("paralelo {index}: {error}"));
                assert_eq!(
                    seq, par,
                    "pista {index} en modo {analysis_mode:?} peak={peak_only}"
                );
            }
            assert_eq!(
                sequential.album, parallel.album,
                "álbum en modo {analysis_mode:?} peak={peak_only}"
            );
            assert_eq!(sequential.effective_album, parallel.effective_album);
            assert_eq!(sequential.effective_tracks, parallel.effective_tracks);
        }
    }

    #[test]
    fn album_analysis_discards_failed_track_state() {
        let valid = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let corrupt = fixture("fixtures/corrupt_truncated_frame.mp3");
        let standalone = analyze_paths(
            &AnalysisRequest {
                paths: vec![valid.clone()],
                album_mode: true,
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let expected_track = standalone.tracks[0].as_ref().expect("pista válida");
        let expected_album = standalone.album.expect("álbum de la pista válida");

        let run = |jobs: usize| {
            analyze_paths(
                &AnalysisRequest {
                    paths: vec![corrupt.clone(), valid.clone()],
                    album_mode: true,
                    jobs,
                    ..AnalysisRequest::default()
                },
                &BatchControl::new(),
            )
        };
        let parallel = run(4);
        let sequential = run(1);
        for batch in [&parallel, &sequential] {
            assert!(batch.tracks[0].is_err(), "el archivo corrupto debe fallar");
            assert_eq!(
                batch.tracks[1]
                    .as_ref()
                    .expect("pista válida tras corrupta"),
                expected_track
            );
            assert_eq!(
                batch.album.expect("álbum con una pista válida"),
                expected_album
            );
        }
        assert!(parallel.tracks[0].is_err());
        assert!(sequential.tracks[0].is_err());
        assert_eq!(
            parallel.tracks[1].as_ref().ok(),
            sequential.tracks[1].as_ref().ok()
        );
        assert_eq!(parallel.album, sequential.album);
    }

    #[test]
    fn album_analysis_cancelled_before_start_marks_every_track_cancelled() {
        let paths = vec![
            fixture("real/mpeg1_44100_stereo_cbr_128.mp3"),
            fixture("real/mpeg1_44100_mono_cbr_64.mp3"),
        ];
        let cancel = CancelToken::new();
        cancel.cancel();
        for jobs in [1, 4] {
            let batch = analyze_paths(
                &AnalysisRequest {
                    paths: paths.clone(),
                    album_mode: true,
                    jobs,
                    ..AnalysisRequest::default()
                },
                &BatchControl::new().with_cancel(cancel.clone()),
            );
            assert!(batch.album.is_none());
            assert_eq!(batch.tracks.len(), paths.len());
            assert!(
                batch
                    .tracks
                    .iter()
                    .all(|track| matches!(track, Err(Error::Cancelled)))
            );
        }
    }

    #[test]
    fn dry_run_does_not_modify_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let outcome = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                dry_run: true,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(outcome.files.len(), 1);
        assert_eq!(outcome.files[0].status, FileStatus::Planned);
        assert!(outcome.files[0].error.is_none());
        assert_eq!(fs::read(&path).expect("read after"), original);
    }

    #[test]
    fn clipping_policies_behave_as_expected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = fixture("real/mpeg1_44100_stereo_noise_vbr_q4.mp3");
        let high_target = TargetVolume::new(105.0).expect("target");

        let skipped_path = dir.path().join("skipped.mp3");
        fs::copy(&source, &skipped_path).expect("copy");
        let skipped = apply_gain_batch(
            &ApplyRequest {
                paths: vec![skipped_path.clone()],
                target_volume: high_target,
                clip_policy: ClipPolicy::Skip,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(skipped.files[0].status, FileStatus::Skipped);
        assert!(
            skipped.files[0]
                .warnings
                .contains(&OutcomeWarning::ClipSkipped)
        );

        let error_path = dir.path().join("error.mp3");
        fs::copy(&source, &error_path).expect("copy");
        let error_outcome = apply_gain_batch(
            &ApplyRequest {
                paths: vec![error_path],
                target_volume: high_target,
                clip_policy: ClipPolicy::Error,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(error_outcome.files[0].status, FileStatus::Error);
        assert!(matches!(
            error_outcome.files[0].error,
            Some(FileFailure::ClipError)
        ));

        let clamped_path = dir.path().join("clamped.mp3");
        fs::copy(&source, &clamped_path).expect("copy");
        let clamped = apply_gain_batch(
            &ApplyRequest {
                paths: vec![clamped_path],
                target_volume: high_target,
                clip_policy: ClipPolicy::Clamp,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(clamped.files[0].status, FileStatus::Applied);
        assert!(
            clamped.files[0]
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::ClipClamped { .. }))
        );
    }

    #[test]
    fn apply_with_backup_and_undo_restores_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("track.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let applied = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                backup: true,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(applied.files[0].status, FileStatus::Applied);
        assert!(
            applied.files[0]
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );
        let backup = dir.path().join("track.mp3.mp3gain-backup");
        assert_eq!(fs::read(&backup).expect("backup"), original);

        let undone = undo_batch(
            &UndoRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                ..UndoRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(undone.files[0].status, FileStatus::Undone);
        let after = fs::read(&path).expect("read after undo");
        assert!(after.len() >= original.len());
        assert_eq!(&after[..original.len()], original.as_slice());
    }

    #[test]
    fn tag_show_set_delete_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let set = tag_set_batch(
            &TagSetRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                fields: TagFields {
                    track_gain: Some(-1.5),
                    track_peak: Some(0.5),
                    min_max: Some((100, 120)),
                    undo: Some((2, 2, false)),
                    ..TagFields::default()
                },
                ..TagSetRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(set.files[0].status, FileStatus::Updated);

        let shown = tag_show_batch(
            &TagShowRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
            },
            &BatchControl::new(),
        );
        let info = shown.files[0].tag_info.expect("info");
        assert!((info.track_gain + 1.5).abs() < 1e-9);
        assert_eq!(info.min_gain, 100);
        assert_eq!(info.undo_left, 2);

        let deleted = tag_delete_batch(
            &TagDeleteRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                ..TagDeleteRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(deleted.files[0].status, FileStatus::Deleted);
        let shown = tag_show_batch(
            &TagShowRequest {
                paths: vec![path],
                tag_format: TagFormat::Ape,
            },
            &BatchControl::new(),
        );
        assert!(!shown.files[0].tag_info.expect("info").has_any_gain());
    }

    #[test]
    fn cancelled_batch_does_not_modify_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let token = CancelToken::new();
        token.cancel();
        let control = BatchControl::new().with_cancel(token);
        let outcome = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                ..ApplyRequest::default()
            },
            &control,
        );
        assert_eq!(outcome.files[0].status, FileStatus::Error);
        assert!(matches!(
            outcome.files[0].error,
            Some(FileFailure::Engine(Error::Cancelled))
        ));
        assert_eq!(fs::read(&path).expect("read after"), original);
    }

    #[test]
    fn cancelled_r128_batch_does_not_modify_or_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("r128.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let token = CancelToken::new();
        token.cancel();
        let control = BatchControl::new().with_cancel(token);
        let outcome = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                analysis_mode: AnalysisMode::EbuR128,
                backup: true,
                ..ApplyRequest::default()
            },
            &control,
        );
        assert_eq!(outcome.files[0].status, FileStatus::Error);
        assert!(matches!(
            outcome.files[0].error,
            Some(FileFailure::Engine(Error::Cancelled))
        ));
        assert_eq!(fs::read(&path).expect("read after"), original);
        assert!(!dir.path().join("r128.mp3.mp3gain-backup").exists());
    }

    #[test]
    fn precomputed_analysis_is_used_without_reanalysis() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("track.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let analysis = analyze_paths(
            &AnalysisRequest {
                paths: vec![path.clone()],
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let real_track = *analysis.tracks[0].as_ref().expect("track");
        let real_steps = effective_gain(real_track.gain_db, TargetVolume::default())
            .expect("real")
            .gain_steps;
        let fake_gain = real_track.gain_db - 10.0;
        let fake_track = TrackAnalysis {
            gain_db: fake_gain,
            gain_steps: db_to_gain_steps(fake_gain).expect("steps"),
            ..real_track
        };
        let expected_steps = effective_gain(fake_gain, TargetVolume::default())
            .expect("fake")
            .gain_steps;
        assert_ne!(expected_steps, real_steps);
        let applied = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::None,
                precomputed: Some(PrecomputedAnalysis {
                    tracks: vec![Some(fake_track)],
                    album: None,
                }),
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(applied.files[0].status, FileStatus::Applied);
        assert_eq!(applied.files[0].applied_steps, Some(expected_steps));

        let missing_path = dir.path().join("missing.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &missing_path).expect("copy");
        let before = fs::read(&missing_path).expect("read");
        let missing = apply_gain_batch(
            &ApplyRequest {
                paths: vec![missing_path.clone()],
                precomputed: Some(PrecomputedAnalysis::default()),
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(missing.files[0].status, FileStatus::Error);
        assert!(matches!(
            missing.files[0].error,
            Some(FileFailure::AnalysisNeeded)
        ));
        assert_eq!(fs::read(&missing_path).expect("read"), before);
    }

    #[test]
    fn constant_gain_applies_tags_and_undo_restores_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("track.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let applied = apply_constant_gain_batch(
            &ConstantGainRequest {
                paths: vec![path.clone()],
                left_steps: 2,
                right_steps: 2,
                tag_format: TagFormat::Ape,
                backup: true,
                ..ConstantGainRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(applied.files[0].status, FileStatus::Applied);
        assert_eq!(applied.files[0].applied_steps, Some(2));
        assert!(
            applied.files[0]
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );
        let info = applied.files[0].tag_info.expect("info");
        assert!(info.have_undo);
        assert_eq!(info.undo_left, -2);
        assert_eq!(info.undo_right, -2);
        let backup = dir.path().join("track.mp3.mp3gain-backup");
        assert_eq!(fs::read(&backup).expect("backup"), original);

        let undone = undo_batch(
            &UndoRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                ..UndoRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(undone.files[0].status, FileStatus::Undone);
        let after = fs::read(&path).expect("read after undo");
        assert!(after.len() >= original.len());
        assert_eq!(&after[..original.len()], original.as_slice());

        let left_path = dir.path().join("left.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &left_path).expect("copy");
        let left_only = apply_constant_gain_batch(
            &ConstantGainRequest {
                paths: vec![left_path],
                left_steps: 1,
                right_steps: 0,
                tag_format: TagFormat::None,
                ..ConstantGainRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(left_only.files[0].status, FileStatus::Applied);
        assert_eq!(left_only.files[0].applied_steps, Some(1));
    }

    #[test]
    fn backup_failure_leaves_file_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let long_name = format!("{}.mp3", "a".repeat(250));
        let path = dir.path().join(long_name);
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let outcome = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::None,
                backup: true,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(outcome.files[0].status, FileStatus::Error);
        assert!(outcome.files[0].error.is_some());
        assert_eq!(fs::read(&path).expect("read"), original);
    }

    #[test]
    fn explicit_steps_override_apply_and_undo() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("override.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("original");
        let analysis = analyze_paths(
            &AnalysisRequest {
                paths: vec![path.clone()],
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let track = *analysis.tracks[0].as_ref().expect("track");
        let precomputed = PrecomputedAnalysis {
            tracks: vec![Some(track)],
            album: None,
        };
        let preview = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                steps_override: Some(vec![3]),
                precomputed: Some(precomputed.clone()),
                dry_run: true,
                tag_format: TagFormat::Ape,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(preview.files[0].status, FileStatus::Planned);
        assert_eq!(preview.files[0].applied_steps, Some(3));

        let applied = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path.clone()],
                steps_override: Some(vec![3]),
                precomputed: Some(precomputed),
                tag_format: TagFormat::Ape,
                backup: true,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(
            applied.files[0].status,
            FileStatus::Applied,
            "{:?}",
            applied.files[0].error
        );
        assert_eq!(applied.files[0].applied_steps, Some(3));
        let info = applied.files[0].tag_info.expect("tags");
        assert!(info.have_undo);
        assert_eq!(info.undo_left, -3);
        assert_ne!(fs::read(&path).expect("changed"), original);

        let undone = undo_batch(
            &UndoRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Ape,
                ..UndoRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(undone.files[0].status, FileStatus::Undone);
        let after = fs::read(&path).expect("after undo");
        assert_eq!(&after[..original.len()], original.as_slice());

        let mismatch = apply_gain_batch(
            &ApplyRequest {
                paths: vec![path],
                steps_override: Some(vec![1, 2]),
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(mismatch.files.len(), 1);
        assert!(matches!(
            mismatch.files[0].error,
            Some(FileFailure::Engine(Error::InvalidInput(_)))
        ));
    }
}
