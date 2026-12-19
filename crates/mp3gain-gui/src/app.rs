//! Estado, mensajes y vistas de la GUI de MP3Gain.
//!
//! La lógica de estado y `update` es independiente de la ventana para poder
//! probarse sin abrir Iced.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use iced::{Point, Size, Subscription, Task, Theme};
use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, AudioFormat, CancelToken, EditOptions, ParseOptions, Progress,
    StreamInfo, TargetLoudness, TrackAnalysis, album_would_clip, db_to_gain_steps,
    gain_steps_to_db, max_album_steps_without_clipping, max_track_steps_without_clipping,
    track_would_clip,
};
use mp3gain_engine::{
    ApplyRequest, BatchControl, ClipPolicy, ConstantGainChannel, ConstantGainRequest,
    EffectiveGain, ExportAlbum, ExportRow, FileStatus, GainRangePolicy, LegacyAnalysisImport,
    LegacyImportedTrack, LogBook, LogEntry, LogKind, OutcomeWarning, PlaylistImport,
    PrecomputedAnalysis, PresetId, RegistryImportRow, RegistryImportStatus, RegistryLanguage,
    RegistryProposal, RegistrySnapshot, ReplayGainInfo, Session, SessionEntry, SessionEntryStatus,
    TagDeleteRequest, TagFormat, TargetVolume, UndoRequest, apply_constant_gain_batch_with_formats,
    apply_gain_batch_with_formats, effective_gain_for_mode, is_legacy_analysis_path,
    is_playlist_path, logical_processors, map_registry_snapshot, recommended_jobs_for,
    render_export_csv, render_export_json, tag_delete_batch_with_formats, undo_batch_with_formats,
};
use mp3gain_i18n::{Lang, text as tr};

use crate::formats;
use crate::job::{
    ImportEvent, ImportProgress, ImportRow, JobEvent, JobKind, ProgressTracker, RowFormatInfo,
    UiBatchResult, UiFailure, UiOutcome,
};
use crate::registry::read_legacy_registry;
use crate::settings::{
    AnalysisModeSetting, ClipPolicySetting, LanguageChoice, Settings, TagFormatSetting, ThemeChoice,
};
use crate::theme::{resolve_lang, resolve_theme};
use crate::workers::{self, AnalysisGroup, AnalysisJob, FolderScanIssue};

/// Estado de una fila de la lista de archivos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    /// Añadido, aún sin analizar.
    Queued,
    /// Análisis en curso.
    Analyzing,
    /// Analizado.
    Analyzed,
    /// Cambio planificado sin escribir.
    Planned,
    /// Ganancia aplicada.
    Applied,
    /// Omitido por la política de clipping.
    Skipped,
    /// Etiqueta actualizada.
    Updated,
    /// Etiquetas de ganancia borradas.
    Deleted,
    /// Cambio deshecho.
    Undone,
    /// Error.
    Error,
    /// Operación cancelada.
    Cancelled,
}

impl RowStatus {
    /// Clave de catálogo para mostrar el estado.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Queued => "gui_status_queued",
            Self::Analyzing => "gui_status_analyzing",
            Self::Analyzed => "gui_status_analyzed",
            Self::Planned => "gui_status_planned",
            Self::Applied => "gui_status_applied",
            Self::Skipped => "gui_status_skipped",
            Self::Updated => "gui_status_updated",
            Self::Deleted => "gui_status_deleted",
            Self::Undone => "gui_status_undone",
            Self::Error => "gui_status_error",
            Self::Cancelled => "gui_status_cancelled",
        }
    }
}

/// Fila de archivo en la lista de la GUI.
#[derive(Debug, Clone)]
pub struct FileRow {
    /// Identificador estable de la fila.
    pub id: u64,
    /// Clave canónica usada para deduplicar.
    pub key: String,
    /// Ruta del archivo.
    pub path: PathBuf,
    /// Formato de alto nivel detectado por contenido o análisis.
    pub format: Option<AudioFormat>,
    /// Información del flujo validado o analizado.
    pub stream: Option<StreamInfo>,
    /// Estado actual.
    pub status: RowStatus,
    /// Progreso de la operación activa sobre esta fila.
    pub progress: Option<Progress>,
    /// Análisis de pista.
    pub track: Option<TrackAnalysis>,
    /// Análisis de álbum.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de pista con el volumen objetivo.
    pub effective_track: Option<EffectiveGain>,
    /// `true` si la ganancia de pista proviene de un análisis completo.
    pub track_gain_known: bool,
    /// `true` si el análisis se importó de un archivo `.m3g`/`.csv` legado.
    pub legacy_imported: bool,
    /// Ganancia efectiva de álbum con el volumen objetivo.
    pub effective_album: Option<EffectiveGain>,
    /// Información de etiqueta conocida.
    pub tag_info: Option<ReplayGainInfo>,
    /// Pasos aplicados o planificados.
    pub applied_steps: Option<i32>,
    /// Avisos de la última operación.
    pub warnings: Vec<String>,
    /// Error de la última operación.
    pub error: Option<String>,
    /// Tamaño en bytes al añadir o analizar.
    pub size: Option<u64>,
    /// Fecha de modificación al añadir o analizar.
    pub modified: Option<SystemTime>,
}

impl FileRow {
    fn new(id: u64, path: PathBuf, key: String, format: Option<AudioFormat>) -> Self {
        let metadata = std::fs::metadata(&path).ok();
        Self {
            id,
            key,
            path,
            format,
            stream: None,
            status: RowStatus::Queued,
            progress: None,
            track: None,
            album: None,
            effective_track: None,
            track_gain_known: false,
            legacy_imported: false,
            effective_album: None,
            tag_info: None,
            applied_steps: None,
            warnings: Vec::new(),
            error: None,
            size: metadata.as_ref().map(std::fs::Metadata::len),
            modified: metadata.and_then(|metadata| metadata.modified().ok()),
        }
    }

    fn from_import(id: u64, row: ImportRow) -> Self {
        Self {
            id,
            key: row.key,
            path: row.path,
            format: row.format,
            stream: None,
            status: RowStatus::Queued,
            progress: None,
            track: None,
            album: None,
            effective_track: None,
            track_gain_known: false,
            legacy_imported: false,
            effective_album: None,
            tag_info: None,
            applied_steps: None,
            warnings: Vec::new(),
            error: None,
            size: row.size,
            modified: row.modified,
        }
    }

    /// Etiqueta corta del formato (`MP3`/`AAC`) si se conoce.
    #[must_use]
    pub fn format_label(&self) -> Option<&'static str> {
        self.stream
            .map(|stream| stream.format)
            .or(self.format)
            .map(formats::format_short_label)
    }

    /// Descripción del flujo para el panel de detalles.
    #[must_use]
    pub fn format_detail(&self) -> Option<String> {
        if let Some(stream) = self.stream {
            return Some(formats::stream_description(stream));
        }
        self.format
            .map(|format| formats::format_short_label(format).to_string())
    }

    /// Nombre visible del archivo.
    #[must_use]
    pub fn display_name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Carpeta padre que agrupa la fila en la tabla.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }

    /// Carpeta padre usada como etiqueta de álbum.
    #[must_use]
    pub fn album_label(&self) -> String {
        self.folder().display().to_string()
    }

    /// `true` si la ganancia efectiva de pista o álbum produciría clipping.
    ///
    /// En modo R128 la predicción usa el true peak lineal; en clásico usa el
    /// peak de muestra histórico.
    #[must_use]
    pub fn would_clip(&self) -> bool {
        let track_clip = self.track_gain_known
            && self
                .track
                .zip(self.effective_track)
                .is_some_and(|(track, effective)| {
                    let factor = 2.0_f64.powf(f64::from(effective.gain_steps) / 4.0);
                    match track.loudness {
                        Some(metrics) => metrics.true_peak * factor > 1.0,
                        None => track_would_clip(track.max_amplitude, effective.gain_steps),
                    }
                });
        let album_clip = self
            .album
            .zip(self.effective_album)
            .is_some_and(|(album, effective)| {
                let factor = 2.0_f64.powf(f64::from(effective.gain_steps) / 4.0);
                match album.loudness {
                    Some(metrics) => metrics.true_peak * factor > 1.0,
                    None => album_would_clip(album.max_peak, effective.gain_steps),
                }
            });
        track_clip || album_clip
    }

    /// Fracción de progreso de la fila en `0.0..=1.0`.
    #[must_use]
    pub fn progress_fraction(&self) -> Option<f32> {
        self.progress
            .and_then(|progress| progress.fraction())
            .map(|fraction| fraction as f32)
    }

    /// `true` si el tamaño o la fecha del archivo cambiaron desde la última lectura.
    #[must_use]
    pub fn changed_on_disk(&self) -> bool {
        let Ok(metadata) = std::fs::metadata(&self.path) else {
            return true;
        };
        let size_changed = self.size.is_some_and(|cached| cached != metadata.len());
        let modified_changed = match (self.modified, metadata.modified().ok()) {
            (Some(cached), Some(current)) => cached != current,
            _ => false,
        };
        size_changed || modified_changed
    }

    /// Refresca el tamaño y la fecha de modificación desde disco.
    pub fn refresh_metadata(&mut self) {
        if let Ok(metadata) = std::fs::metadata(&self.path) {
            self.size = Some(metadata.len());
            self.modified = metadata.modified().ok();
        }
    }
}

/// Grupo de filas que comparten carpeta padre en la tabla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderGroup {
    /// Carpeta padre común.
    pub folder: PathBuf,
    /// Índices en [`AppState::rows`] en orden de visualización.
    pub rows: Vec<usize>,
}

/// Agrupación de archivos en álbumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlbumGrouping {
    /// Cada carpeta padre es un álbum.
    #[default]
    PerFolder,
    /// Todos los archivos forman un solo álbum.
    SingleAlbum,
    /// Grupos definidos manualmente en la GUI.
    Manual,
}

/// Grupo manual de filas que se analiza como un álbum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualAlbumGroup {
    /// Identificador estable dentro de la sesión de la GUI.
    pub id: u64,
    /// Nombre visible único (no vacío).
    pub name: String,
    /// Filas asignadas al grupo.
    pub row_ids: BTreeSet<u64>,
}

/// Número máximo de entradas que carga el visor de registros.
const LOG_VIEW_LIMIT: usize = 500;

/// Filtro del visor de registros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogFilter {
    /// Mostrar todos los tipos.
    #[default]
    All,
    /// Solo errores.
    Error,
    /// Solo cambios.
    Change,
    /// Solo análisis.
    Analysis,
}

impl LogFilter {
    /// `true` si una entrada del tipo indicado pasa el filtro.
    #[must_use]
    pub const fn matches(self, kind: LogKind) -> bool {
        match self {
            Self::All => true,
            Self::Error => matches!(kind, LogKind::Error),
            Self::Change => matches!(kind, LogKind::Change),
            Self::Analysis => matches!(kind, LogKind::Analysis),
        }
    }
}

/// Arrastre activo de redimensionado de una columna.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnResizeDrag {
    /// Clave estable de la columna.
    pub key: String,
    /// Última posición horizontal global del puntero.
    pub last_x: Option<f32>,
    /// Ancho actual durante el arrastre.
    pub width: f32,
}

/// Columna ordenable de la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    /// Nombre de archivo.
    File,
    /// Estado.
    Status,
    /// Ganancia de pista.
    TrackGain,
    /// Peak de pista.
    TrackPeak,
    /// Ganancia de álbum.
    AlbumGain,
    /// Peak de álbum.
    AlbumPeak,
    /// Loudness integrado en LUFS (solo R128).
    Loudness,
    /// Loudness Range en LU (solo R128).
    Lra,
    /// True peak en dBTP (solo R128).
    TruePeak,
    /// Riesgo de clipping.
    Clip,
}

/// Orden activo de la tabla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortSpec {
    /// Columna por la que ordenar.
    pub column: SortColumn,
    /// `true` para orden ascendente.
    pub ascending: bool,
}

/// Diálogo abierto actualmente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogState {
    /// Sin diálogo.
    None,
    /// Ajustes.
    Settings,
    /// Acerca de.
    About,
    /// Visor de registros persistentes.
    Logs,
    /// Gestión de grupos manuales de álbumes.
    ManualGroups,
    /// Asistente de importación de ajustes clásicos del registro.
    RegistryImport,
    /// Ganancia constante.
    ConstantGain,
    /// Previsualización y confirmación de un plan.
    Preview,
    /// Elección ante riesgo de clipping.
    ClipChoice,
    /// Resumen posterior a una operación de escritura.
    Summary,
    /// Detalles de error de la última operación.
    ErrorDetails,
}

/// Trabajo en segundo plano activo en la GUI.
#[derive(Debug, Clone)]
pub struct ActiveJob {
    /// Tipo de trabajo.
    pub kind: JobKind,
    /// Token de cancelación compartido con el trabajador.
    pub cancel: CancelToken,
    /// Filas incluidas en el trabajo.
    pub row_ids: Vec<u64>,
    /// Progreso compartido que la GUI drena con un temporizador.
    pub progress: Arc<ProgressTracker>,
}

/// Origen de una importación en curso, usado para el resumen final.
#[derive(Debug, Clone)]
pub enum ImportSource {
    /// Archivos sueltos (diálogo o arrastrar y soltar).
    Files,
    /// Carpeta recorrida recursivamente.
    Folder {
        /// Archivos de audio encontrados en el escaneo.
        found: usize,
        /// Subcarpetas omitidas por errores de lectura.
        skipped: Vec<FolderScanIssue>,
    },
    /// Lista M3U/M3U8.
    Playlist {
        /// Ruta de la lista.
        path: PathBuf,
        /// Entradas parseadas.
        entries: usize,
        /// Entradas omitidas por el parser.
        parser_skipped: usize,
        /// Avisos del parser.
        warnings: usize,
    },
    /// Análisis legado `.m3g`/`.csv`.
    Legacy {
        /// Ruta del archivo de análisis.
        analysis_path: PathBuf,
        /// Pistas legadas pendientes de aplicar por clave canónica.
        pending: BTreeMap<String, LegacyImportedTrack>,
        /// Claves de pista en el orden original del archivo.
        order: Vec<String>,
        /// Entradas omitidas del archivo.
        skipped: usize,
        /// Avisos del archivo.
        warnings: usize,
        /// `true` si el álbum fue aceptado.
        album_accepted: bool,
        /// Filas que recibieron datos legados.
        imported: usize,
    },
}

/// Estado de una importación en curso.
#[derive(Debug, Clone)]
pub struct ImportState {
    /// Progreso visible de la fase actual.
    pub progress: ImportProgress,
    /// Token de cancelación compartido con el trabajador.
    pub cancel: CancelToken,
    /// Filas creadas por esta importación (para rollback).
    pub added_ids: Vec<u64>,
    /// Ids de filas pendientes de metadatos en orden de emisión.
    pub pending_metadata_ids: VecDeque<u64>,
    /// Rutas rechazadas por la fase de validación.
    pub rejected: Vec<PathBuf>,
    /// Origen de la importación.
    pub source: ImportSource,
    /// `true` si se pidió cancelar y se espera `Finished`.
    pub cancelling: bool,
    /// Contador de ticks para la animación indeterminada.
    pub tick: u64,
}

fn new_import_state(progress: ImportProgress, source: ImportSource) -> ImportState {
    ImportState {
        progress,
        cancel: CancelToken::new(),
        added_ids: Vec::new(),
        pending_metadata_ids: VecDeque::new(),
        rejected: Vec::new(),
        source,
        cancelling: false,
        tick: 0,
    }
}

/// Elección del diálogo de riesgo de clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipChoice {
    /// Ajustar la ganancia al máximo sin clipping.
    Clamp,
    /// Omitir los archivos afectados.
    Skip,
    /// Aplicar igualmente permitiendo clipping.
    Allow,
    /// Cancelar y volver a la previsualización.
    Cancel,
}

/// Estado del diálogo de ganancia constante.
#[derive(Debug, Clone)]
pub struct ConstantGainInput {
    /// Ganancia en dB escrita por el usuario.
    pub db_input: String,
    /// Pasos equivalentes escritos por el usuario.
    pub steps_input: String,
    /// Canal objetivo.
    pub channel: ConstantGainChannel,
    /// Error de validación.
    pub error: Option<String>,
}

impl Default for ConstantGainInput {
    fn default() -> Self {
        Self {
            db_input: "0.0".to_string(),
            steps_input: "0".to_string(),
            channel: ConstantGainChannel::Both,
            error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ApplyRowPlan {
    row_id: u64,
    path: PathBuf,
    track: Option<TrackAnalysis>,
}

#[derive(Debug, Clone)]
pub(crate) struct ApplyGroupPlan {
    rows: Vec<ApplyRowPlan>,
    album: Option<AlbumAnalysis>,
    /// Pasos explícitos para la acción de ganancia máxima sin clipping.
    steps_override: Option<Vec<i32>>,
}

#[derive(Debug, Clone)]
pub(crate) enum PendingOperation {
    Apply {
        album_mode: bool,
        groups: Vec<ApplyGroupPlan>,
    },
    Constant {
        rows: Vec<(u64, PathBuf)>,
        left_steps: i32,
        right_steps: i32,
    },
    Undo {
        rows: Vec<(u64, PathBuf)>,
    },
    DeleteTags {
        rows: Vec<(u64, PathBuf)>,
    },
}

impl PendingOperation {
    pub(crate) fn kind(&self) -> JobKind {
        match self {
            Self::Apply { album_mode, .. } => {
                if *album_mode {
                    JobKind::ApplyAlbum
                } else {
                    JobKind::ApplyTrack
                }
            }
            Self::Constant { .. } => JobKind::ConstantGain,
            Self::Undo { .. } => JobKind::Undo,
            Self::DeleteTags { .. } => JobKind::DeleteTags,
        }
    }

    fn row_ids(&self) -> Vec<u64> {
        match self {
            Self::Apply { groups, .. } => groups
                .iter()
                .flat_map(|group| group.rows.iter().map(|row| row.row_id))
                .collect(),
            Self::Constant { rows, .. } | Self::Undo { rows } | Self::DeleteTags { rows } => {
                rows.iter().map(|(id, _)| *id).collect()
            }
        }
    }
}

/// Plan de previsualización pendiente de confirmación.
#[derive(Debug, Clone)]
pub struct PreviewState {
    pub(crate) operation: PendingOperation,
    /// Resultado del dry-run mostrado al usuario.
    pub result: Arc<UiBatchResult>,
    /// Política usada al calcular la previsualización.
    pub policy: ClipPolicy,
    /// `true` si algún archivo produciría clipping con la política actual.
    pub has_clip: bool,
    /// `true` si la previsualización incluye archivos AAC.
    pub has_aac: bool,
    /// `true` si la operación AAC debe mostrar la advertencia de undo no bit a bit.
    pub aac_undo_warning: bool,
    /// `true` si se pidió APE/ID3v2 y se usará `ilst` para AAC con aviso.
    pub aac_tag_fallback: bool,
    /// `true` si la previsualización se calculó en modo EBU R128.
    pub r128: bool,
    /// `true` si la operación es de ganancia máxima sin clipping.
    pub max_no_clip: bool,
}

/// Resumen de la última operación de escritura.
#[derive(Debug, Clone)]
pub struct SummaryState {
    /// Filas afectadas por la operación.
    pub row_ids: Vec<u64>,
    /// Resultado completo del trabajo.
    pub result: Arc<UiBatchResult>,
}

enum PreviewStep {
    Ready,
    Analyze(AnalysisJob),
    Failed,
}

/// Nivel de advertencia para el valor actual de trabajos de análisis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobsWarningLevel {
    /// Supera el máximo recomendado pero no usa todos los procesadores lógicos.
    AboveRecommended,
    /// Usa todos los procesadores lógicos detectados.
    AllProcessors,
}

/// Mensajes de edición de ajustes.
#[derive(Debug, Clone)]
pub enum SettingsMessage {
    /// Cambiar tema.
    Theme(ThemeChoice),
    /// Cambiar idioma.
    Language(LanguageChoice),
    /// Editar número de trabajos.
    Jobs(String),
    /// Fijar el número de trabajos en el máximo recomendado.
    UseRecommendedJobs,
    /// Cambiar política de clipping.
    ClipPolicy(ClipPolicySetting),
    /// Cambiar formato de etiqueta.
    TagFormat(TagFormatSetting),
    /// Activar o desactivar backup.
    Backup(bool),
    /// Activar o desactivar la copia automática de AAC.
    BackupAac(bool),
    /// Activar o desactivar preservación de timestamps.
    PreserveTimestamps(bool),
    /// Activar o desactivar wrap.
    Wrap(bool),
    /// Activar o desactivar modo reckless.
    Reckless(bool),
    /// Activar o desactivar los registros persistentes.
    LogsEnabled(bool),
}

/// Mensajes de la GUI.
#[derive(Debug, Clone)]
pub enum Message {
    /// Abrir ajustes.
    OpenSettings,
    /// Guardar ajustes.
    SaveSettings,
    /// Cancelar ajustes.
    CancelSettings,
    /// Cerrar el diálogo actual.
    CloseDialog,
    /// Abrir acerca de.
    OpenAbout,
    /// Abrir el visor de registros persistentes.
    OpenLogs,
    /// Cambiar el filtro del visor de registros.
    LogFilterChanged(LogFilter),
    /// Recargar los registros desde disco.
    RefreshLogs,
    /// Pedir confirmación para borrar los registros.
    RequestClearLogs,
    /// Confirmar el borrado de los registros.
    ConfirmClearLogs,
    /// Cancelar el borrado de los registros.
    CancelClearLogs,
    /// Cambio en un ajuste.
    Settings(SettingsMessage),
    /// Cambio del texto de volumen objetivo.
    TargetVolumeChanged(String),
    /// Confirmar el volumen objetivo escrito.
    TargetVolumeSubmitted,
    /// Restablecer volumen objetivo a 89.0 dB.
    ResetTargetVolume,
    /// Cambiar modo de análisis (clásico/R128).
    AnalysisModeChanged(AnalysisModeSetting),
    /// Aplicar un preset integrado.
    PresetChosen(PresetId),
    /// Cambio del texto de sonoridad objetivo.
    TargetLufsChanged(String),
    /// Confirmar la sonoridad objetivo escrita.
    TargetLufsSubmitted,
    /// Restablecer la sonoridad objetivo a -18.0 LUFS.
    ResetTargetLufs,
    /// Cambiar agrupación de álbumes.
    AlbumGroupingChanged(AlbumGrouping),
    /// Abrir la gestión de grupos manuales de álbumes.
    OpenManualGroups,
    /// Cambiar el texto del nombre de un grupo nuevo.
    ManualGroupNameChanged(String),
    /// Crear un grupo manual con la selección actual.
    ManualGroupCreate,
    /// Cambiar el texto de renombrado de un grupo existente.
    ManualGroupNameEdited {
        /// Identificador del grupo.
        group_id: u64,
        /// Nuevo nombre propuesto.
        value: String,
    },
    /// Renombrar un grupo existente con el texto editado.
    ManualGroupRename(u64),
    /// Eliminar un grupo manual.
    ManualGroupDelete(u64),
    /// Asignar la selección actual a un grupo manual.
    ManualGroupAssign(u64),
    /// Quitar la selección actual de un grupo manual.
    ManualGroupUnassign(u64),
    /// Abrir el diálogo de archivos.
    AddFilesPressed,
    /// Abrir el diálogo de carpetas.
    AddFolderPressed,
    /// Carpeta elegida en el diálogo o descartada.
    FolderPicked(Option<PathBuf>),
    /// Fallo al escanear una carpeta.
    FolderScanFailed(String),
    /// Evento del trabajador de importación.
    ImportEvent(ImportEvent),
    /// Tick de animación de una importación en curso.
    ImportTick,
    /// Tick de drenaje del progreso del trabajo activo.
    JobTick,
    /// Rutas elegidas o descubiertas.
    FilesChosen(Vec<PathBuf>),
    /// Carpeta elegida o soltada junto con los archivos de audio encontrados.
    FolderChosen {
        /// Carpeta raíz seleccionada.
        root: PathBuf,
        /// Archivos de audio encontrados.
        files: Vec<PathBuf>,
        /// Subcarpetas omitidas por errores de lectura.
        skipped: Vec<FolderScanIssue>,
    },
    /// Abrir el diálogo de importación de una lista M3U/M3U8.
    ImportPlaylist,
    /// Resultado de cargar una lista M3U/M3U8.
    PlaylistLoaded(std::result::Result<(PathBuf, PlaylistImport), String>),
    /// Abrir el diálogo de importación de un análisis legado `.m3g`/`.csv`.
    ImportLegacyAnalysis,
    /// Resultado de cargar un análisis legado.
    LegacyAnalysisLoaded(std::result::Result<(PathBuf, LegacyAnalysisImport), String>),
    /// Ruta de análisis legado elegida en el diálogo o descartada.
    LegacyAnalysisPicked(Option<PathBuf>),
    /// Abrir el asistente de importación de ajustes clásicos del registro.
    OpenRegistryImport,
    /// Instantánea del registro clásico cargada para la vista previa.
    RegistryImportLoaded(std::result::Result<RegistrySnapshot, String>),
    /// Alternar la selección de una fila importable del asistente.
    RegistryToggleRow(String),
    /// Seleccionar todas las filas importables del asistente.
    RegistrySelectAll,
    /// Deseleccionar todas las filas importables del asistente.
    RegistrySelectNone,
    /// Aplicar las equivalencias seleccionadas del asistente.
    RegistryApply,
    /// Archivo o carpeta soltado sobre la ventana.
    FileDropped(PathBuf),
    /// Estado de arrastre sobre la ventana.
    DragHovered(bool),
    /// Alternar selección de una fila.
    ToggleRow(u64),
    /// Seleccionar o deseleccionar todas las filas de una carpeta.
    ToggleFolder(PathBuf),
    /// Seleccionar todas las filas.
    SelectAll,
    /// Deseleccionar todas las filas.
    SelectNone,
    /// Quitar filas seleccionadas.
    RemoveSelected,
    /// Quitar todas las filas.
    ClearAll,
    /// Ordenar por una columna.
    SortBy(SortColumn),
    /// Iniciar el redimensionado de una columna.
    ColumnResizeStarted {
        /// Clave estable de la columna.
        key: String,
        /// Ancho por defecto si no hay valor guardado.
        default_width: f32,
    },
    /// Movimiento global del puntero.
    PointerMoved(Point),
    /// Liberación global del botón izquierdo.
    PointerReleased,
    /// Restablecer los anchos de columna guardados.
    ResetColumns,
    /// Etiquetas cargadas en segundo plano.
    TagsLoaded(Vec<(u64, Option<ReplayGainInfo>)>),
    /// Formato y flujo detectados en segundo plano.
    FormatsLoaded(Vec<(u64, RowFormatInfo)>),
    /// Analizar ganancia de pista de las filas objetivo.
    AnalyzeTrack,
    /// Analizar ganancia de álbum por grupo.
    AnalyzeAlbum,
    /// Analizar solo la amplitud máxima (peak).
    AnalyzePeak,
    /// Limpiar resultados de análisis de las filas objetivo.
    ClearAnalysis,
    /// Cancelar el trabajo activo.
    CancelJob,
    /// Evento de un trabajo en segundo plano.
    JobEvent(JobEvent),
    /// Abrir el diálogo de ganancia constante.
    OpenConstantGain,
    /// Cambio del texto en dB del diálogo de ganancia constante.
    ConstantGainDbChanged(String),
    /// Cambio del texto en pasos del diálogo de ganancia constante.
    ConstantGainStepsChanged(String),
    /// Cambiar el canal de la ganancia constante.
    ConstantGainChannelChanged(ConstantGainChannel),
    /// Confirmar el diálogo de ganancia constante.
    ConstantGainConfirm,
    /// Aplicar ganancia de pista a las filas objetivo.
    ApplyTrack,
    /// Aplicar ganancia de álbum a las filas objetivo.
    ApplyAlbum,
    /// Aplicar la ganancia máxima sin clipping a cada pista.
    MaxNoClipTrack,
    /// Aplicar la ganancia máxima sin clipping a cada álbum.
    MaxNoClipAlbum,
    /// Deshacer cambios en las filas objetivo.
    Undo,
    /// Borrar etiquetas de ganancia de las filas objetivo.
    DeleteTags,
    /// Confirmar la previsualización actual.
    ConfirmPreview,
    /// Cancelar la previsualización actual.
    CancelPreview,
    /// Elegir una acción en el diálogo de clipping.
    ClipChoice(ClipChoice),
    /// Cerrar el resumen posterior.
    CloseSummary,
    /// Deshacer desde el resumen posterior.
    SummaryUndo,
    /// Abrir los detalles de errores de la última operación.
    OpenErrorDetails,
    /// Copiar los detalles de error al portapapeles.
    CopyErrorDetails,
    /// Error de estado generado por un trabajador.
    StatusError(String),
    /// Exportar resultados a JSON.
    ExportJson,
    /// Exportar resultados a CSV.
    ExportCsv,
    /// Resultados exportados a la ruta indicada.
    ExportSaved(PathBuf),
    /// Guardar la sesión de análisis actual.
    SaveSession,
    /// Sesión guardada en la ruta indicada.
    SessionSaved(PathBuf),
    /// Abrir y cargar una sesión de análisis.
    LoadSession,
    /// Sesión cargada desde disco o error legible.
    SessionLoaded(std::result::Result<Session, String>),
    /// La ventana cambió de tamaño.
    WindowResized(Size),
    /// La ventana se movió.
    WindowMoved(Point),
}

/// Estado completo de la aplicación.
pub struct AppState {
    /// Preferencias activas o en edición.
    pub settings: Settings,
    /// Aviso de carga de preferencias.
    pub settings_warning: Option<String>,
    /// Ruta de guardado de preferencias (útil para tests).
    pub settings_path: Option<PathBuf>,
    /// Copia para cancelar la edición de ajustes.
    pub settings_backup: Option<Settings>,
    /// Ancho lógico actual de la ventana para adaptar el diseño sin persistirlo.
    pub window_width: f32,
    /// Procesadores lógicos detectados al iniciar (mínimo 1).
    pub logical_processors: usize,
    /// Número máximo recomendado de trabajos de análisis.
    pub recommended_jobs: usize,
    /// Texto editable del número de trabajos.
    pub jobs_input: String,
    /// Filas de archivos en orden de inserción.
    pub rows: Vec<FileRow>,
    /// Filas seleccionadas por identificador.
    pub selected: BTreeSet<u64>,
    /// Siguiente identificador de fila.
    pub next_id: u64,
    /// Agrupación de álbumes.
    pub album_grouping: AlbumGrouping,
    /// Siguiente identificador de grupo manual.
    pub next_group_id: u64,
    /// Grupos manuales de álbumes definidos en la GUI.
    pub manual_groups: Vec<ManualAlbumGroup>,
    /// Texto editable para crear un grupo manual.
    pub manual_group_input: String,
    /// Textos editables de renombrado por identificador de grupo.
    pub manual_group_edits: BTreeMap<u64, String>,
    /// Error de validación de grupos manuales.
    pub manual_group_error: Option<String>,
    /// Volumen objetivo válido activo.
    pub target_volume: TargetVolume,
    /// Texto editable del volumen objetivo.
    pub target_volume_input: String,
    /// Error de validación del volumen objetivo.
    pub target_volume_error: Option<String>,
    /// Sonoridad objetivo válida activa (R128).
    pub target_loudness: TargetLoudness,
    /// Texto editable de la sonoridad objetivo.
    pub target_lufs_input: String,
    /// Error de validación de la sonoridad objetivo.
    pub target_lufs_error: Option<String>,
    /// Orden de la tabla.
    pub sort: Option<SortSpec>,
    /// Última posición horizontal global del puntero.
    pub pointer_x: Option<f32>,
    /// Arrastre activo de redimensionado de columna.
    pub column_resize: Option<ColumnResizeDrag>,
    /// Diálogo abierto.
    pub dialog: DialogState,
    /// `true` mientras se arrastran archivos sobre la ventana.
    pub drag_hover: bool,
    /// Mensaje de estado.
    pub status_message: Option<String>,
    /// Mensaje de error de estado.
    pub status_error: Option<String>,
    /// Trabajo en segundo plano activo, si existe.
    pub active_job: Option<ActiveJob>,
    /// Importación en curso, si existe.
    pub import: Option<ImportState>,
    /// Entrada del diálogo de ganancia constante.
    pub constant_gain: ConstantGainInput,
    /// Previsualización pendiente de confirmar.
    pub preview: Option<PreviewState>,
    /// Resumen de la última operación de escritura.
    pub summary: Option<SummaryState>,
    /// Acción que se reanudará al terminar un análisis automático.
    pub pending_message: Option<Message>,
    /// Error de validación del número de trabajos.
    pub jobs_error: Option<String>,
    /// Texto de detalles de error listo para copiar.
    pub error_details: Option<String>,
    /// Ruta del libro de registros (útil para tests).
    pub log_path: Option<PathBuf>,
    /// Entradas cargadas en el visor de registros.
    pub log_entries: Vec<LogEntry>,
    /// Filtro activo del visor de registros.
    pub log_filter: LogFilter,
    /// `true` mientras se pide confirmación para borrar los registros.
    pub log_clear_confirm: bool,
    /// Último error al leer o escribir registros.
    pub log_error: Option<String>,
    /// Filas de vista previa de la importación del registro clásico.
    pub registry_rows: Vec<RegistryImportRow>,
    /// Claves legadas seleccionadas para importar.
    pub registry_selected: BTreeSet<String>,
    /// Error del asistente de importación del registro.
    pub registry_error: Option<String>,
}

/// Icono de la ventana (barra de título y selector de tareas) generado a partir
/// del logotipo de la interfaz.
fn window_icon() -> iced::window::Icon {
    let mut reader = png::Decoder::new(std::io::Cursor::new(
        &include_bytes!("../assets/icons/logo.png")[..],
    ))
    .read_info()
    .expect("el PNG del icono de la aplicación debe ser válido");
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader
        .next_frame(&mut pixels)
        .expect("el PNG del icono de la aplicación debe contener una imagen");
    pixels.truncate(frame.buffer_size());
    iced::window::icon::from_rgba(pixels, frame.width, frame.height)
        .expect("el PNG del icono de la aplicación debe ser RGBA de 8 bits")
}

impl AppState {
    /// Crea el estado a partir de preferencias cargadas.
    #[must_use]
    pub fn new(settings: Settings, settings_warning: Option<String>) -> Self {
        Self::new_with_logical_processors(settings, settings_warning, logical_processors())
    }

    /// Crea el estado inyectando el número de procesadores lógicos detectados.
    #[must_use]
    fn new_with_logical_processors(
        mut settings: Settings,
        mut settings_warning: Option<String>,
        detected: usize,
    ) -> Self {
        let detected = detected.max(1);
        let recommended = recommended_jobs_for(detected);
        if settings.jobs == 0 {
            settings.jobs = recommended;
        }
        if settings.jobs > detected {
            let requested = settings.jobs;
            settings.jobs = detected;
            let lang = resolve_lang(&settings.language);
            let message = format!(
                "{}: {requested} → {detected}",
                tr(lang, "gui_settings_jobs_clamped")
            );
            settings_warning = Some(match settings_warning {
                Some(existing) => format!("{existing} · {message}"),
                None => message,
            });
        }
        let target_volume = TargetVolume::new(settings.target_volume_db).unwrap_or_default();
        let target_volume_input = format!("{:.1}", target_volume.db());
        let target_loudness = TargetLoudness::new(settings.target_lufs).unwrap_or_default();
        let target_lufs_input = format!("{:.1}", target_loudness.lufs());
        let window_width = settings.window.width;
        Self {
            jobs_input: settings.jobs.to_string(),
            logical_processors: detected,
            recommended_jobs: recommended,
            settings,
            settings_warning,
            settings_path: Settings::default_path(),
            settings_backup: None,
            window_width,
            rows: Vec::new(),
            selected: BTreeSet::new(),
            next_id: 1,
            album_grouping: AlbumGrouping::PerFolder,
            next_group_id: 1,
            manual_groups: Vec::new(),
            manual_group_input: String::new(),
            manual_group_edits: BTreeMap::new(),
            manual_group_error: None,
            target_volume,
            target_volume_input,
            target_volume_error: None,
            target_loudness,
            target_lufs_input,
            target_lufs_error: None,
            sort: None,
            pointer_x: None,
            column_resize: None,
            dialog: DialogState::None,
            drag_hover: false,
            status_message: None,
            status_error: None,
            active_job: None,
            import: None,
            constant_gain: ConstantGainInput::default(),
            preview: None,
            summary: None,
            pending_message: None,
            jobs_error: None,
            error_details: None,
            log_path: Settings::default_log_path(),
            log_entries: Vec::new(),
            log_filter: LogFilter::default(),
            log_clear_confirm: false,
            log_error: None,
            registry_rows: Vec::new(),
            registry_selected: BTreeSet::new(),
            registry_error: None,
        }
    }

    /// Nivel de advertencia del valor actual de trabajos de análisis.
    #[must_use]
    pub fn jobs_warning_level(&self) -> Option<JobsWarningLevel> {
        if self.jobs_error.is_some() {
            return None;
        }
        let jobs = self.settings.jobs;
        if jobs <= self.recommended_jobs {
            None
        } else if jobs >= self.logical_processors {
            Some(JobsWarningLevel::AllProcessors)
        } else {
            Some(JobsWarningLevel::AboveRecommended)
        }
    }

    /// Idioma efectivo de la interfaz.
    #[must_use]
    pub fn lang(&self) -> Lang {
        resolve_lang(&self.settings.language)
    }

    /// Tema efectivo de la interfaz.
    #[must_use]
    pub fn theme(&self) -> Theme {
        resolve_theme(self.settings.theme)
    }

    /// Configuración de ventana derivada de las preferencias.
    #[must_use]
    pub fn window_settings(&self) -> iced::window::Settings {
        let mut settings = iced::window::Settings {
            size: Size::new(
                self.settings.window.width.max(640.0),
                self.settings.window.height.max(480.0),
            ),
            min_size: Some(Size::new(640.0, 480.0)),
            icon: Some(window_icon()),
            ..Default::default()
        };
        settings.position = match (self.settings.window.x, self.settings.window.y) {
            (Some(x), Some(y)) => iced::window::Position::Specific(Point::new(x, y)),
            _ => iced::window::Position::Centered,
        };
        settings
    }

    /// Modo de análisis activo según las preferencias actuales.
    #[must_use]
    pub fn analysis_mode(&self) -> AnalysisMode {
        self.settings.analysis_mode.to_mode()
    }

    /// Preset integrado que coincide con el modo y objetivo actuales, si hay uno.
    #[must_use]
    pub fn active_preset(&self) -> Option<PresetId> {
        let mode = self.analysis_mode();
        let volume = self.target_volume.db();
        let lufs = self.target_loudness.lufs();
        PresetId::ALL.into_iter().find(|id| {
            id.resolve().is_ok_and(|preset| {
                preset.analysis_mode == mode
                    && match mode {
                        AnalysisMode::Classic => preset
                            .target_volume
                            .is_some_and(|target| (target.db() - volume).abs() < 1e-9),
                        AnalysisMode::EbuR128 => preset
                            .target_loudness
                            .is_some_and(|target| (target.lufs() - lufs).abs() < 1e-9),
                    }
            })
        })
    }

    /// Recalcula las ganancias efectivas de todas las filas con el modo y
    /// objetivo actuales sin volver a analizar audio.
    pub fn recompute_effective(&mut self) {
        let mode = self.analysis_mode();
        let target_volume = self.target_volume;
        let target_loudness = self.target_loudness;
        for row in &mut self.rows {
            row.effective_track = if row.track_gain_known {
                row.track.and_then(|track| {
                    effective_gain_for_mode(track.gain_db, mode, target_volume, target_loudness)
                        .ok()
                })
            } else {
                None
            };
            row.effective_album = row.album.and_then(|album| {
                effective_gain_for_mode(album.gain_db, mode, target_volume, target_loudness).ok()
            });
        }
    }

    /// `true` si hay un trabajo o importación en segundo plano activos.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.active_job.is_some() || self.import.is_some()
    }

    /// Progreso visible de la importación activa, si existe.
    #[must_use]
    pub fn import_progress(&self) -> Option<ImportProgress> {
        self.import.as_ref().map(|import| import.progress)
    }

    /// `true` si la importación activa está en fase de descubrimiento.
    #[must_use]
    pub fn import_is_scanning(&self) -> bool {
        self.import
            .as_ref()
            .is_some_and(|import| matches!(import.progress, ImportProgress::Scanning { .. }))
    }

    fn cancel_import(&mut self) {
        if let Some(import) = self.import.as_mut() {
            import.cancel.cancel();
            import.cancelling = true;
        }
    }

    /// Fracción de progreso global del trabajo activo en `0.0..=1.0`.
    #[must_use]
    pub fn global_progress(&self) -> Option<f32> {
        let job = self.active_job.as_ref()?;
        let total = job.row_ids.len().max(1) as f32;
        let sum: f32 = job
            .row_ids
            .iter()
            .map(|id| {
                self.rows
                    .iter()
                    .find(|row| row.id == *id)
                    .and_then(FileRow::progress_fraction)
                    .unwrap_or(0.0)
            })
            .sum();
        Some((sum / total).clamp(0.0, 1.0))
    }

    /// Limpia el análisis de las filas indicadas y las devuelve a `Queued`.
    pub fn clear_analysis_for(&mut self, ids: &[u64]) {
        let selected: BTreeSet<u64> = ids.iter().copied().collect();
        for row in &mut self.rows {
            if !selected.contains(&row.id) {
                continue;
            }
            row.status = RowStatus::Queued;
            row.progress = None;
            row.track = None;
            row.album = None;
            row.effective_track = None;
            row.effective_album = None;
            row.track_gain_known = false;
            row.legacy_imported = false;
            row.applied_steps = None;
            row.warnings.clear();
            row.error = None;
        }
    }

    /// Devuelve el grupo manual al que pertenece una fila, si existe.
    #[must_use]
    pub fn manual_group_for_row(&self, row_id: u64) -> Option<&ManualAlbumGroup> {
        self.manual_groups
            .iter()
            .find(|group| group.row_ids.contains(&row_id))
    }

    /// Etiqueta de álbum o grupo manual para una fila.
    #[must_use]
    pub fn album_group_label(&self, row: &FileRow) -> String {
        match self.album_grouping {
            AlbumGrouping::PerFolder => row.album_label(),
            AlbumGrouping::SingleAlbum => "album".to_string(),
            AlbumGrouping::Manual => self.manual_group_for_row(row.id).map_or_else(
                || tr(self.lang(), "gui_manual_group_ungrouped").to_string(),
                |group| group.name.clone(),
            ),
        }
    }

    /// Depura identificadores eliminados de los grupos manuales y borra los vacíos.
    fn prune_manual_groups(&mut self, removed: &BTreeSet<u64>) {
        if self.manual_groups.is_empty() {
            return;
        }
        let mut changed = false;
        for group in &mut self.manual_groups {
            for id in removed {
                if group.row_ids.remove(id) {
                    changed = true;
                }
            }
        }
        if !changed {
            return;
        }
        self.cleanup_empty_groups();
        if self.album_grouping == AlbumGrouping::Manual {
            self.clear_album_results();
        }
    }

    /// Elimina los grupos manuales sin filas y sus textos de edición.
    fn cleanup_empty_groups(&mut self) {
        let empty: Vec<u64> = self
            .manual_groups
            .iter()
            .filter(|group| group.row_ids.is_empty())
            .map(|group| group.id)
            .collect();
        self.manual_groups.retain(|group| !group.row_ids.is_empty());
        for id in empty {
            self.manual_group_edits.remove(&id);
        }
    }

    /// Descarta resultados de álbum potencialmente inválidos al cambiar la agrupación.
    pub fn clear_album_results(&mut self) {
        for row in &mut self.rows {
            row.album = None;
            row.effective_album = None;
        }
    }

    /// Añade rutas de audio soportadas (MP3 y AAC/MP4) evitando duplicados.
    ///
    /// La extensión actúa como pista de descubrimiento y el formato se detecta
    /// por contenido con el registro mixto. Devuelve los identificadores
    /// añadidos y las rutas rechazadas.
    pub fn add_paths(&mut self, paths: &[PathBuf]) -> (Vec<u64>, Vec<PathBuf>) {
        let registry = formats::registry();
        let mut added = Vec::new();
        let mut rejected = Vec::new();
        for path in paths {
            if !path.is_file() || !formats::is_supported_extension(path) {
                rejected.push(path.clone());
                continue;
            }
            let key = path_key(path);
            if self.rows.iter().any(|row| row.key == key) {
                continue;
            }
            let format = formats::detect_format_with(&registry, path);
            let id = self.next_id;
            self.next_id += 1;
            self.rows.push(FileRow::new(id, path.clone(), key, format));
            added.push(id);
        }
        (added, rejected)
    }

    /// Índices de filas en el orden visible actual.
    #[must_use]
    pub fn rows_in_display_order(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.rows.len()).collect();
        if let Some(sort) = self.sort {
            indices.sort_by(|&left, &right| {
                let ordering = compare_rows(&self.rows[left], &self.rows[right], sort.column);
                if sort.ascending {
                    ordering
                } else {
                    ordering.reverse()
                }
            });
        }
        indices
    }

    /// Filas agrupadas por carpeta padre para la tabla.
    ///
    /// Las carpetas conservan el orden de su primera fila en la lista y, dentro
    /// de cada grupo, las filas siguen el orden visible actual (ordenación
    /// activa o orden de inserción).
    #[must_use]
    pub fn rows_grouped_by_folder(&self) -> Vec<FolderGroup> {
        let mut folder_positions: BTreeMap<PathBuf, usize> = BTreeMap::new();
        let mut groups: Vec<FolderGroup> = Vec::new();
        for row in &self.rows {
            let folder = row.folder();
            if folder_positions.contains_key(&folder) {
                continue;
            }
            folder_positions.insert(folder.clone(), groups.len());
            groups.push(FolderGroup {
                folder,
                rows: Vec::new(),
            });
        }
        for index in self.rows_in_display_order() {
            let folder = self.rows[index].folder();
            if let Some(&position) = folder_positions.get(&folder) {
                groups[position].rows.push(index);
            }
        }
        groups
    }

    /// `true` si todas las filas de la carpeta están seleccionadas.
    #[must_use]
    pub fn folder_all_selected(&self, folder: &Path) -> bool {
        let mut found = false;
        for row in &self.rows {
            if row.folder() == folder {
                found = true;
                if !self.selected.contains(&row.id) {
                    return false;
                }
            }
        }
        found
    }

    /// Selecciona todas las filas de la carpeta o las quita si ya estaban todas.
    pub fn toggle_folder_selection(&mut self, folder: &Path) {
        let ids: Vec<u64> = self
            .rows
            .iter()
            .filter(|row| row.folder() == folder)
            .map(|row| row.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let all_selected = ids.iter().all(|id| self.selected.contains(id));
        if all_selected {
            for id in ids {
                self.selected.remove(&id);
            }
        } else {
            self.selected.extend(ids);
        }
    }

    /// Filas sobre las que actuar: la selección si existe o toda la lista.
    #[must_use]
    pub fn target_row_ids(&self) -> Vec<u64> {
        let order = self.rows_in_display_order();
        if self.selected.is_empty() {
            order.into_iter().map(|index| self.rows[index].id).collect()
        } else {
            order
                .into_iter()
                .filter(|&index| self.selected.contains(&self.rows[index].id))
                .map(|index| self.rows[index].id)
                .collect()
        }
    }

    /// Alterna la selección de una fila.
    pub fn toggle_row(&mut self, id: u64) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
    }

    /// Selecciona todas las filas.
    pub fn select_all(&mut self) {
        self.selected = self.rows.iter().map(|row| row.id).collect();
    }

    /// Quita toda la selección.
    pub fn select_none(&mut self) {
        self.selected.clear();
    }

    /// Quita las filas seleccionadas.
    pub fn remove_selected(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        let removed = self.selected.clone();
        self.rows.retain(|row| !removed.contains(&row.id));
        self.selected.clear();
        self.prune_manual_groups(&removed);
    }

    /// Quita todas las filas.
    pub fn clear_all(&mut self) {
        self.rows.clear();
        self.selected.clear();
        self.manual_groups.clear();
        self.manual_group_edits.clear();
        self.manual_group_input.clear();
        self.manual_group_error = None;
    }

    /// Cambia el orden de la tabla.
    pub fn toggle_sort(&mut self, column: SortColumn) {
        self.sort = Some(match self.sort {
            Some(spec) if spec.column == column => SortSpec {
                column,
                ascending: !spec.ascending,
            },
            _ => SortSpec {
                column,
                ascending: true,
            },
        });
    }

    /// Aplica etiquetas cargadas en segundo plano.
    pub fn apply_tag_updates(&mut self, updates: Vec<(u64, Option<ReplayGainInfo>)>) {
        for (id, info) in updates {
            if let Some(info) = info {
                if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
                    row.tag_info = Some(info);
                }
            }
        }
    }

    /// Aplica la información de formato y flujo cargada en segundo plano.
    pub fn apply_format_updates(&mut self, updates: Vec<(u64, RowFormatInfo)>) {
        for (id, info) in updates {
            let Some(row) = self.rows.iter_mut().find(|row| row.id == id) else {
                continue;
            };
            if let Some(stream) = info.stream {
                row.format = Some(stream.format);
                row.stream = Some(stream);
            } else if let Some(format) = info.format {
                row.format = Some(format);
            }
        }
    }

    /// Primera fila seleccionada en orden visible, si existe.
    #[must_use]
    pub fn selected_row(&self) -> Option<&FileRow> {
        self.rows_in_display_order()
            .into_iter()
            .map(|index| &self.rows[index])
            .find(|row| self.selected.contains(&row.id))
    }

    /// Persiste los anchos de columna actuales de forma atómica.
    fn persist_column_widths(&mut self) {
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        let mut settings = self.settings.clone();
        settings.normalize();
        match settings.save_to(&path) {
            Ok(()) => {
                self.settings = settings;
            }
            Err(error) => {
                let lang = self.lang();
                self.status_error =
                    Some(format!("{}: {error}", tr(lang, "gui_settings_save_error")));
            }
        }
    }

    /// Restaura el estado de ajustes desde la copia de cancelación.
    fn restore_settings_backup(&mut self) {
        if let Some(backup) = self.settings_backup.take() {
            self.settings = backup;
            self.jobs_input = self.settings.jobs.to_string();
            self.jobs_error = None;
            if let Ok(volume) = TargetVolume::new(self.settings.target_volume_db) {
                self.target_volume = volume;
                self.target_volume_input = format!("{:.1}", volume.db());
                self.target_volume_error = None;
            }
            if let Ok(loudness) = TargetLoudness::new(self.settings.target_lufs) {
                self.target_loudness = loudness;
                self.target_lufs_input = format!("{:.1}", loudness.lufs());
                self.target_lufs_error = None;
            }
            self.recompute_effective();
        }
    }

    /// Guarda las preferencias en la ruta configurada.
    fn persist_settings(&mut self) {
        let lang = self.lang();
        let mut settings = self.settings.clone();
        settings.normalize();
        let Some(path) = self.settings_path.clone() else {
            self.status_error = Some(tr(lang, "gui_settings_save_error").to_string());
            self.record_log(
                LogKind::Error,
                "settings_save",
                None,
                Some("settings_save_error"),
                Some("settings path unavailable"),
            );
            return;
        };
        match settings.save_to(&path) {
            Ok(()) => {
                self.settings = settings;
                self.status_message = Some(tr(lang, "gui_settings_saved").to_string());
                self.status_error = None;
                self.settings_backup = None;
                self.jobs_error = None;
                self.dialog = DialogState::None;
            }
            Err(error) => {
                let message = format!("{}: {error}", tr(lang, "gui_settings_save_error"));
                self.status_error = Some(message.clone());
                self.record_log(
                    LogKind::Error,
                    "settings_save",
                    None,
                    Some("settings_save_error"),
                    Some(&message),
                );
            }
        }
    }

    /// Escribe una entrada en el libro de registros si está habilitado.
    ///
    /// Un fallo de escritura nunca aborta la operación; queda en `log_error`.
    fn record_log(
        &mut self,
        kind: LogKind,
        operation: &str,
        row_path: Option<&Path>,
        code: Option<&str>,
        detail: Option<&str>,
    ) {
        if !self.settings.logs_enabled {
            return;
        }
        let Some(path) = self.log_path.clone() else {
            return;
        };
        let book = LogBook::new(path);
        let entry = LogEntry::new(kind, operation, row_path, code, detail);
        match book.append(&entry) {
            Ok(()) => self.log_error = None,
            Err(error) => self.log_error = Some(error.to_string()),
        }
    }

    /// Recarga las entradas recientes del libro de registros para el visor.
    fn refresh_logs(&mut self) {
        let Some(path) = self.log_path.clone() else {
            self.log_entries.clear();
            return;
        };
        match LogBook::new(path).read_recent(LOG_VIEW_LIMIT) {
            Ok(entries) => {
                self.log_entries = entries;
                self.log_error = None;
            }
            Err(error) => {
                self.log_entries.clear();
                self.log_error = Some(error.to_string());
            }
        }
    }

    /// Borra el libro de registros y vacía el visor.
    fn clear_logs(&mut self) {
        let Some(path) = self.log_path.clone() else {
            self.log_entries.clear();
            return;
        };
        let lang = self.lang();
        match LogBook::new(path).clear() {
            Ok(()) => {
                self.log_entries.clear();
                self.log_error = None;
                self.log_clear_confirm = false;
                self.status_message = Some(tr(lang, "gui_logs_cleared").to_string());
                self.status_error = None;
            }
            Err(error) => {
                self.log_error = Some(error.to_string());
            }
        }
    }
}

fn clean_group_name(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(120)
        .collect()
}

fn open_manual_groups(state: &mut AppState) {
    if state.dialog != DialogState::None {
        return;
    }
    state.manual_group_edits = state
        .manual_groups
        .iter()
        .map(|group| (group.id, group.name.clone()))
        .collect();
    state.manual_group_error = None;
    state.dialog = DialogState::ManualGroups;
}

fn manual_group_selection(state: &AppState) -> BTreeSet<u64> {
    state
        .selected
        .iter()
        .copied()
        .filter(|id| state.rows.iter().any(|row| row.id == *id))
        .collect()
}

fn manual_group_create(state: &mut AppState) {
    let lang = state.lang();
    let name = clean_group_name(&state.manual_group_input);
    if name.is_empty() {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_empty_name").to_string());
        return;
    }
    if state.manual_groups.iter().any(|group| group.name == name) {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_duplicate").to_string());
        return;
    }
    let selection = manual_group_selection(state);
    if selection.is_empty() {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_no_selection").to_string());
        return;
    }
    for group in &mut state.manual_groups {
        group.row_ids.retain(|id| !selection.contains(id));
    }
    state.cleanup_empty_groups();
    let id = state.next_group_id;
    state.next_group_id += 1;
    state.manual_groups.push(ManualAlbumGroup {
        id,
        name: name.clone(),
        row_ids: selection,
    });
    state.manual_group_edits.insert(id, name);
    state.manual_group_input.clear();
    state.manual_group_error = None;
    state.clear_album_results();
    state.status_message = Some(tr(lang, "gui_manual_group_created").to_string());
    state.status_error = None;
}

fn manual_group_rename(state: &mut AppState, group_id: u64) {
    let lang = state.lang();
    let Some(index) = state
        .manual_groups
        .iter()
        .position(|group| group.id == group_id)
    else {
        return;
    };
    let proposed = state
        .manual_group_edits
        .get(&group_id)
        .cloned()
        .unwrap_or_else(|| state.manual_groups[index].name.clone());
    let name = clean_group_name(&proposed);
    if name.is_empty() {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_empty_name").to_string());
        return;
    }
    if state
        .manual_groups
        .iter()
        .any(|group| group.id != group_id && group.name == name)
    {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_duplicate").to_string());
        return;
    }
    state.manual_groups[index].name = name.clone();
    state.manual_group_edits.insert(group_id, name);
    state.manual_group_error = None;
    state.status_message = Some(tr(lang, "gui_manual_group_renamed").to_string());
    state.status_error = None;
}

fn manual_group_delete(state: &mut AppState, group_id: u64) {
    let Some(index) = state
        .manual_groups
        .iter()
        .position(|group| group.id == group_id)
    else {
        return;
    };
    state.manual_groups.remove(index);
    state.manual_group_edits.remove(&group_id);
    state.manual_group_error = None;
    state.clear_album_results();
    let lang = state.lang();
    state.status_message = Some(tr(lang, "gui_manual_group_deleted").to_string());
    state.status_error = None;
}

fn manual_group_assign(state: &mut AppState, group_id: u64) {
    let lang = state.lang();
    let selection = manual_group_selection(state);
    if selection.is_empty() {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_no_selection").to_string());
        return;
    }
    if !state.manual_groups.iter().any(|group| group.id == group_id) {
        return;
    }
    for group in &mut state.manual_groups {
        if group.id == group_id {
            group.row_ids.extend(selection.iter().copied());
        } else {
            group.row_ids.retain(|id| !selection.contains(id));
        }
    }
    state.cleanup_empty_groups();
    state.manual_group_error = None;
    state.clear_album_results();
    state.status_message = Some(tr(lang, "gui_manual_group_assigned").to_string());
    state.status_error = None;
}

fn manual_group_unassign(state: &mut AppState, group_id: u64) {
    let lang = state.lang();
    let selection = manual_group_selection(state);
    if selection.is_empty() {
        state.manual_group_error = Some(tr(lang, "gui_manual_group_no_selection").to_string());
        return;
    }
    let Some(group) = state
        .manual_groups
        .iter_mut()
        .find(|group| group.id == group_id)
    else {
        return;
    };
    group.row_ids.retain(|id| !selection.contains(id));
    state.cleanup_empty_groups();
    state.manual_group_error = None;
    state.clear_album_results();
    state.status_message = Some(tr(lang, "gui_manual_group_unassigned").to_string());
    state.status_error = None;
}

fn registry_loaded(state: &mut AppState, result: std::result::Result<RegistrySnapshot, String>) {
    let lang = state.lang();
    match result {
        Ok(snapshot) => {
            state.registry_rows = map_registry_snapshot(&snapshot);
            state.registry_selected = state
                .registry_rows
                .iter()
                .filter(|row| row.status == RegistryImportStatus::Importable)
                .map(|row| row.key.clone())
                .collect();
            state.registry_error = None;
            state.dialog = DialogState::RegistryImport;
        }
        Err(detail) => {
            let message = format!("{}: {detail}", tr(lang, "gui_registry_read_error"));
            state.status_error = Some(message.clone());
            state.record_log(
                LogKind::Error,
                "registry_import",
                None,
                Some("registry_read_error"),
                Some(&message),
            );
        }
    }
}

fn apply_registry_proposal(settings: &mut Settings, proposal: RegistryProposal) {
    match proposal {
        RegistryProposal::TargetVolumeDb(db) => settings.target_volume_db = db,
        RegistryProposal::PreserveTimestamps(value) => settings.preserve_timestamps = value,
        RegistryProposal::Reckless(value) => settings.reckless = value,
        RegistryProposal::Language(RegistryLanguage::En) => settings.language = LanguageChoice::En,
        RegistryProposal::Language(RegistryLanguage::Es) => settings.language = LanguageChoice::Es,
        RegistryProposal::LogsEnabled(value) => settings.logs_enabled = value,
        RegistryProposal::WindowWidth(width) => settings.window.width = width,
        RegistryProposal::WindowHeight(height) => settings.window.height = height,
    }
}

fn sync_controls_from_settings(state: &mut AppState) {
    state.jobs_input = state.settings.jobs.to_string();
    state.jobs_error = None;
    if let Ok(volume) = TargetVolume::new(state.settings.target_volume_db) {
        state.target_volume = volume;
        state.target_volume_input = format!("{:.1}", volume.db());
        state.target_volume_error = None;
    }
    if let Ok(loudness) = TargetLoudness::new(state.settings.target_lufs) {
        state.target_loudness = loudness;
        state.target_lufs_input = format!("{:.1}", loudness.lufs());
        state.target_lufs_error = None;
    }
}

fn apply_registry_import(state: &mut AppState) {
    let lang = state.lang();
    let proposals: Vec<RegistryProposal> = state
        .registry_rows
        .iter()
        .filter(|row| state.registry_selected.contains(&row.key))
        .filter_map(|row| row.proposal)
        .collect();
    if proposals.is_empty() {
        state.registry_error = Some(tr(lang, "gui_registry_nothing_selected").to_string());
        return;
    }
    let mut updated = state.settings.clone();
    for proposal in proposals.iter().copied() {
        apply_registry_proposal(&mut updated, proposal);
    }
    updated.normalize();
    let Some(path) = state.settings_path.clone() else {
        state.registry_error = Some(tr(lang, "gui_registry_apply_error").to_string());
        state.record_log(
            LogKind::Error,
            "registry_import",
            None,
            Some("registry_apply_error"),
            Some("settings path unavailable"),
        );
        return;
    };
    match updated.save_to(&path) {
        Ok(()) => {
            state.settings = updated;
            sync_controls_from_settings(state);
            state.recompute_effective();
            state.status_message = Some(tr(lang, "gui_registry_applied").to_string());
            state.status_error = None;
            state.registry_error = None;
            state.registry_rows.clear();
            state.registry_selected.clear();
            state.dialog = DialogState::None;
            let detail = format!("imported {} setting(s)", proposals.len());
            state.record_log(
                LogKind::Change,
                "registry_import",
                None,
                Some("registry_imported"),
                Some(&detail),
            );
        }
        Err(error) => {
            let message = format!("{}: {error}", tr(lang, "gui_registry_apply_error"));
            state.registry_error = Some(message.clone());
            state.record_log(
                LogKind::Error,
                "registry_import",
                None,
                Some("registry_apply_error"),
                Some(&message),
            );
        }
    }
}

fn legacy_import_block(state: &AppState) -> Option<(&'static str, &'static str)> {
    if state.analysis_mode() != AnalysisMode::Classic {
        Some(("r128_mode", "gui_legacy_import_r128_rejected"))
    } else if state.is_busy() {
        Some(("busy", "gui_legacy_import_busy"))
    } else {
        None
    }
}

fn legacy_analysis_loaded(
    state: &mut AppState,
    result: std::result::Result<(PathBuf, LegacyAnalysisImport), String>,
) -> Task<Message> {
    let lang = state.lang();
    let import_active = state
        .import
        .as_ref()
        .is_some_and(|import| matches!(import.progress, ImportProgress::Legacy { .. }));
    if state.analysis_mode() != AnalysisMode::Classic {
        if import_active {
            state.import = None;
        }
        let message = tr(lang, "gui_legacy_import_r128_rejected").to_string();
        state.status_error = Some(message.clone());
        state.record_log(
            LogKind::Error,
            "legacy_analysis_import",
            None,
            Some("r128_mode"),
            Some(&message),
        );
        return Task::none();
    }
    match result {
        Ok((analysis_path, legacy)) => {
            if !import_active && state.is_busy() {
                let message = tr(lang, "gui_legacy_import_busy").to_string();
                state.status_error = Some(message.clone());
                state.record_log(
                    LogKind::Error,
                    "legacy_analysis_import",
                    None,
                    Some("busy"),
                    Some(&message),
                );
                return Task::none();
            }
            let mut pending: BTreeMap<String, LegacyImportedTrack> = BTreeMap::new();
            let mut order = Vec::with_capacity(legacy.tracks.len());
            let mut paths = Vec::new();
            let mut imported = 0usize;
            for entry in &legacy.tracks {
                let key = path_key(&entry.path);
                order.push(key.clone());
                if let Some(row) = state.rows.iter_mut().find(|row| row.key == key) {
                    apply_legacy_track(row, entry);
                    row.refresh_metadata();
                    imported += 1;
                } else if pending.insert(key, entry.clone()).is_none() {
                    paths.push(entry.path.clone());
                }
            }
            let source = ImportSource::Legacy {
                analysis_path,
                pending,
                order,
                skipped: legacy.skipped,
                warnings: legacy.warnings.len(),
                album_accepted: legacy.album_accepted,
                imported,
            };
            if import_active {
                if let Some(import) = state.import.as_mut() {
                    import.source = source;
                }
            } else {
                state.import = Some(new_import_state(
                    ImportProgress::Adding {
                        done: 0,
                        total: paths.len(),
                    },
                    source,
                ));
            }
            state.recompute_effective();
            launch_import_paths(state, paths)
        }
        Err(error) => {
            if import_active {
                state.import = None;
            }
            let message = format!("{}: {error}", tr(lang, "gui_legacy_import_error"));
            state.status_error = Some(message.clone());
            state.record_log(
                LogKind::Error,
                "legacy_analysis_import",
                None,
                Some("legacy_load_error"),
                Some(&message),
            );
            Task::none()
        }
    }
}

/// Actualiza el estado con un mensaje de la GUI.
pub fn update(state: &mut AppState, message: Message) -> Task<Message> {
    match message {
        Message::OpenSettings => {
            if state.dialog == DialogState::None {
                state.settings_backup = Some(state.settings.clone());
                state.jobs_input = state.settings.jobs.to_string();
                state.jobs_error = None;
                state.dialog = DialogState::Settings;
            }
        }
        Message::SaveSettings => {
            state.persist_settings();
        }
        Message::CancelSettings => {
            state.restore_settings_backup();
            state.dialog = DialogState::None;
        }
        Message::CloseDialog => match state.dialog {
            DialogState::Settings => {
                state.restore_settings_backup();
                state.dialog = DialogState::None;
            }
            DialogState::Preview => {
                state.preview = None;
                state.dialog = DialogState::None;
            }
            DialogState::ClipChoice => {
                state.dialog = DialogState::Preview;
            }
            DialogState::Summary => {
                state.summary = None;
                state.dialog = DialogState::None;
            }
            DialogState::ErrorDetails => {
                state.error_details = None;
                state.dialog = DialogState::None;
            }
            DialogState::Logs => {
                state.log_clear_confirm = false;
                state.dialog = DialogState::None;
            }
            DialogState::ManualGroups => {
                state.manual_group_error = None;
                state.dialog = DialogState::None;
            }
            DialogState::RegistryImport => {
                state.registry_error = None;
                state.registry_rows.clear();
                state.registry_selected.clear();
                state.dialog = DialogState::None;
            }
            DialogState::ConstantGain | DialogState::About | DialogState::None => {
                state.dialog = DialogState::None;
            }
        },
        Message::OpenAbout => {
            state.dialog = DialogState::About;
        }
        Message::OpenLogs => {
            state.refresh_logs();
            state.log_clear_confirm = false;
            state.dialog = DialogState::Logs;
        }
        Message::LogFilterChanged(filter) => {
            state.log_filter = filter;
            state.log_clear_confirm = false;
        }
        Message::RefreshLogs => state.refresh_logs(),
        Message::RequestClearLogs => {
            state.log_clear_confirm = true;
        }
        Message::CancelClearLogs => {
            state.log_clear_confirm = false;
        }
        Message::ConfirmClearLogs => state.clear_logs(),
        Message::Settings(settings_message) => apply_settings_message(state, settings_message),
        Message::TargetVolumeChanged(value) => {
            state.target_volume_input = value;
            match state.target_volume_input.trim().parse::<f64>() {
                Ok(number) => match TargetVolume::new(number) {
                    Ok(volume) => {
                        state.target_volume = volume;
                        state.settings.target_volume_db = volume.db();
                        state.target_volume_error = None;
                        state.recompute_effective();
                    }
                    Err(_) => {
                        let lang = state.lang();
                        state.target_volume_error =
                            Some(tr(lang, "gui_target_volume_invalid").to_string());
                    }
                },
                Err(_) => {
                    let lang = state.lang();
                    state.target_volume_error =
                        Some(tr(lang, "gui_target_volume_invalid").to_string());
                }
            }
        }
        Message::TargetVolumeSubmitted => {
            if state.target_volume_error.is_none() {
                state.target_volume_input = format!("{:.1}", state.target_volume.db());
            }
        }
        Message::ResetTargetVolume => {
            let volume = TargetVolume::default();
            state.target_volume = volume;
            state.target_volume_input = format!("{:.1}", volume.db());
            state.settings.target_volume_db = volume.db();
            state.target_volume_error = None;
            state.recompute_effective();
        }
        Message::AnalysisModeChanged(mode) => {
            if state.settings.analysis_mode != mode {
                state.settings.analysis_mode = mode;
                let ids: Vec<u64> = state.rows.iter().map(|row| row.id).collect();
                state.clear_analysis_for(&ids);
                state.recompute_effective();
            }
        }
        Message::PresetChosen(preset) => apply_preset(state, preset),
        Message::TargetLufsChanged(value) => {
            state.target_lufs_input = value;
            match state.target_lufs_input.trim().parse::<f64>() {
                Ok(number) => match TargetLoudness::new(number) {
                    Ok(loudness) => {
                        state.target_loudness = loudness;
                        state.settings.target_lufs = loudness.lufs();
                        state.target_lufs_error = None;
                        state.recompute_effective();
                    }
                    Err(_) => {
                        let lang = state.lang();
                        state.target_lufs_error =
                            Some(tr(lang, "gui_target_lufs_invalid").to_string());
                    }
                },
                Err(_) => {
                    let lang = state.lang();
                    state.target_lufs_error = Some(tr(lang, "gui_target_lufs_invalid").to_string());
                }
            }
        }
        Message::TargetLufsSubmitted => {
            if state.target_lufs_error.is_none() {
                state.target_lufs_input = format!("{:.1}", state.target_loudness.lufs());
            }
        }
        Message::ResetTargetLufs => {
            let loudness = TargetLoudness::default();
            state.target_loudness = loudness;
            state.target_lufs_input = format!("{:.1}", loudness.lufs());
            state.settings.target_lufs = loudness.lufs();
            state.target_lufs_error = None;
            state.recompute_effective();
        }
        Message::ExportJson => {
            return workers::save_export_task(export_results_json(state), "json");
        }
        Message::ExportCsv => {
            return workers::save_export_task(export_results_csv(state), "csv");
        }
        Message::ExportSaved(path) => {
            let lang = state.lang();
            state.status_message = Some(format!(
                "{}: {}",
                tr(lang, "gui_export_saved"),
                path.display()
            ));
            state.status_error = None;
        }
        Message::SaveSession => match session_from_state(state) {
            Ok(session) => match session.to_json() {
                Ok(mut content) => {
                    content.push('\n');
                    return workers::save_session_task(content);
                }
                Err(error) => {
                    let lang = state.lang();
                    let message = format!("{}: {error}", tr(lang, "gui_session_save_error"));
                    state.status_error = Some(message.clone());
                    state.record_log(
                        LogKind::Error,
                        "session_save",
                        None,
                        Some("session_save_error"),
                        Some(&message),
                    );
                }
            },
            Err(error) => {
                let lang = state.lang();
                let message = format!("{}: {error}", tr(lang, "gui_session_save_error"));
                state.status_error = Some(message.clone());
                state.record_log(
                    LogKind::Error,
                    "session_save",
                    None,
                    Some("session_save_error"),
                    Some(&message),
                );
            }
        },
        Message::SessionSaved(path) => {
            let lang = state.lang();
            state.status_message = Some(format!(
                "{}: {}",
                tr(lang, "gui_session_saved"),
                path.display()
            ));
            state.status_error = None;
        }
        Message::LoadSession => {
            if state.is_busy() {
                return Task::none();
            }
            return workers::load_session_task();
        }
        Message::SessionLoaded(result) => match result {
            Ok(session) => apply_session_to_state(state, session),
            Err(error) => {
                let lang = state.lang();
                let message = format!("{}: {error}", tr(lang, "gui_session_load_error"));
                state.status_error = Some(message.clone());
                state.record_log(
                    LogKind::Error,
                    "session_load",
                    None,
                    Some("session_load_error"),
                    Some(&message),
                );
            }
        },
        Message::AlbumGroupingChanged(grouping) => {
            if state.album_grouping != grouping {
                state.album_grouping = grouping;
                state.manual_group_error = None;
                state.clear_album_results();
            }
        }
        Message::OpenManualGroups => open_manual_groups(state),
        Message::ManualGroupNameChanged(value) => {
            state.manual_group_input = value;
            state.manual_group_error = None;
        }
        Message::ManualGroupCreate => manual_group_create(state),
        Message::ManualGroupNameEdited { group_id, value } => {
            state.manual_group_edits.insert(group_id, value);
            state.manual_group_error = None;
        }
        Message::ManualGroupRename(group_id) => manual_group_rename(state, group_id),
        Message::ManualGroupDelete(group_id) => manual_group_delete(state, group_id),
        Message::ManualGroupAssign(group_id) => manual_group_assign(state, group_id),
        Message::ManualGroupUnassign(group_id) => manual_group_unassign(state, group_id),
        Message::AddFilesPressed => {
            if state.is_busy() {
                return Task::none();
            }
            return workers::pick_files_task(
                state.settings.last_files_dir.as_ref().map(PathBuf::from),
            );
        }
        Message::AddFolderPressed => {
            if state.is_busy() {
                return Task::none();
            }
            return workers::pick_folder_task(
                state.settings.last_folder_dir.as_ref().map(PathBuf::from),
            );
        }
        Message::ImportPlaylist => {
            if state.is_busy() {
                return Task::none();
            }
            return workers::pick_playlist_task(
                state.settings.last_files_dir.as_ref().map(PathBuf::from),
            );
        }
        Message::PlaylistLoaded(result) => match result {
            Ok((playlist_path, import)) => {
                let source = ImportSource::Playlist {
                    path: playlist_path,
                    entries: import.entries.len(),
                    parser_skipped: import.skipped,
                    warnings: import.warnings.len(),
                };
                return start_paths_import(state, import.entries, source);
            }
            Err(error) => {
                let lang = state.lang();
                let message = format!("{}: {error}", tr(lang, "gui_playlist_load_error"));
                state.status_error = Some(message.clone());
                state.record_log(
                    LogKind::Error,
                    "playlist_import",
                    None,
                    Some("playlist_load_error"),
                    Some(&message),
                );
            }
        },
        Message::ImportLegacyAnalysis => {
            if let Some((code, key)) = legacy_import_block(state) {
                let lang = state.lang();
                let message = tr(lang, key).to_string();
                state.status_error = Some(message.clone());
                state.record_log(
                    LogKind::Error,
                    "legacy_analysis_import",
                    None,
                    Some(code),
                    Some(&message),
                );
            } else {
                return workers::pick_legacy_analysis_task(
                    state.settings.last_files_dir.as_ref().map(PathBuf::from),
                );
            }
        }
        Message::LegacyAnalysisPicked(path) => {
            let Some(path) = path else {
                return Task::none();
            };
            return start_legacy_import(state, path);
        }
        Message::LegacyAnalysisLoaded(result) => return legacy_analysis_loaded(state, result),
        Message::OpenRegistryImport => {
            if state.dialog == DialogState::None {
                let result = read_legacy_registry();
                registry_loaded(state, result);
            }
        }
        Message::RegistryImportLoaded(result) => registry_loaded(state, result),
        Message::RegistryToggleRow(key) => {
            let importable = state
                .registry_rows
                .iter()
                .any(|row| row.key == key && row.status == RegistryImportStatus::Importable);
            if importable && !state.registry_selected.remove(&key) {
                state.registry_selected.insert(key);
            }
            state.registry_error = None;
        }
        Message::RegistrySelectAll => {
            state.registry_selected = state
                .registry_rows
                .iter()
                .filter(|row| row.status == RegistryImportStatus::Importable)
                .map(|row| row.key.clone())
                .collect();
            state.registry_error = None;
        }
        Message::RegistrySelectNone => {
            state.registry_selected.clear();
            state.registry_error = None;
        }
        Message::RegistryApply => apply_registry_import(state),
        Message::FilesChosen(paths) => {
            if paths.is_empty() || state.is_busy() {
                return Task::none();
            }
            return start_paths_import(state, paths, ImportSource::Files);
        }
        Message::FolderPicked(path) => {
            let Some(root) = path else {
                return Task::none();
            };
            return start_folder_scan(state, root);
        }
        Message::FolderScanFailed(message) => {
            state.import = None;
            state.record_log(
                LogKind::Error,
                "status",
                None,
                Some("status_error"),
                Some(&message),
            );
            state.status_error = Some(message);
        }
        Message::ImportEvent(event) => return apply_import_event(state, event),
        Message::ImportTick => {
            if let Some(import) = state.import.as_mut() {
                import.tick = import.tick.wrapping_add(1);
            }
        }
        Message::FolderChosen {
            root,
            files,
            skipped,
        } => {
            state.settings.last_folder_dir = Some(root.to_string_lossy().into_owned());
            return folder_chosen(state, files, skipped);
        }
        Message::FileDropped(path) => {
            state.drag_hover = false;
            if state.is_busy() {
                return Task::none();
            }
            if is_legacy_analysis_path(&path) {
                return start_legacy_import(state, path);
            }
            if is_playlist_path(&path) {
                return workers::load_playlist_task(path);
            }
            if path.is_dir() {
                return start_folder_scan(state, path);
            }
            return start_paths_import(state, vec![path], ImportSource::Files);
        }
        Message::DragHovered(value) => {
            state.drag_hover = value;
        }
        Message::ToggleRow(id) => state.toggle_row(id),
        Message::ToggleFolder(folder) => state.toggle_folder_selection(&folder),
        Message::SelectAll => state.select_all(),
        Message::SelectNone => state.select_none(),
        Message::RemoveSelected => {
            if state.import.is_none() {
                state.remove_selected();
            }
        }
        Message::ClearAll => {
            if state.import.is_none() {
                state.clear_all();
            }
        }
        Message::SortBy(column) => state.toggle_sort(column),
        Message::ColumnResizeStarted { key, default_width } => {
            if state.column_resize.is_none() {
                let (min, max) = column_width_bounds(&key);
                let width = state
                    .settings
                    .column_widths
                    .get(&key)
                    .copied()
                    .unwrap_or(default_width)
                    .clamp(min, max);
                state.column_resize = Some(ColumnResizeDrag {
                    key,
                    last_x: state.pointer_x,
                    width,
                });
            }
        }
        Message::PointerMoved(point) => {
            state.pointer_x = point.x.is_finite().then_some(point.x);
            if let (Some(drag), Some(pointer_x)) = (state.column_resize.as_mut(), state.pointer_x) {
                if let Some(last_x) = drag.last_x {
                    let delta = pointer_x - last_x;
                    if delta != 0.0 {
                        let (min, max) = column_width_bounds(&drag.key);
                        drag.width = (drag.width + delta).clamp(min, max);
                        state
                            .settings
                            .column_widths
                            .insert(drag.key.clone(), drag.width);
                    }
                }
                drag.last_x = Some(pointer_x);
            }
        }
        Message::PointerReleased => {
            if state.column_resize.take().is_some() {
                state.persist_column_widths();
            }
        }
        Message::ResetColumns => {
            state.settings.column_widths.clear();
            state.column_resize = None;
            state.persist_column_widths();
            let lang = state.lang();
            state.status_message = Some(tr(lang, "gui_columns_reset").to_string());
            state.status_error = None;
        }
        Message::AnalyzeTrack => return start_analysis_task(state, JobKind::AnalyzeTrack),
        Message::AnalyzeAlbum => return start_analysis_task(state, JobKind::AnalyzeAlbum),
        Message::AnalyzePeak => return start_analysis_task(state, JobKind::AnalyzePeak),
        Message::ClearAnalysis => {
            if !state.is_busy() {
                let ids = state.target_row_ids();
                state.clear_analysis_for(&ids);
            }
        }
        Message::CancelJob => {
            if let Some(job) = &state.active_job {
                job.cancel.cancel();
            } else if state.import.is_some() {
                state.cancel_import();
            }
        }
        Message::JobEvent(event) => apply_job_event(state, event),
        Message::JobTick => apply_job_tick(state),
        Message::OpenConstantGain => {
            if !state.is_busy() {
                let channel = state.constant_gain.channel;
                state.constant_gain = ConstantGainInput {
                    channel,
                    ..ConstantGainInput::default()
                };
                state.dialog = DialogState::ConstantGain;
            }
        }
        Message::ConstantGainDbChanged(value) => {
            state.constant_gain.db_input = value;
            sync_constant_gain_from_db(state);
        }
        Message::ConstantGainStepsChanged(value) => {
            state.constant_gain.steps_input = value;
            sync_constant_gain_from_steps(state);
        }
        Message::ConstantGainChannelChanged(channel) => {
            state.constant_gain.channel = channel;
        }
        Message::ConstantGainConfirm => {
            let _ = prepare_constant_preview(state);
        }
        Message::ApplyTrack => {
            let step = prepare_apply_preview(state, JobKind::ApplyTrack, false);
            return run_preview_step(step);
        }
        Message::ApplyAlbum => {
            let step = prepare_apply_preview(state, JobKind::ApplyAlbum, false);
            return run_preview_step(step);
        }
        Message::MaxNoClipTrack => {
            let step = prepare_max_no_clip_preview(state, false, false);
            return run_preview_step(step);
        }
        Message::MaxNoClipAlbum => {
            let step = prepare_max_no_clip_preview(state, true, false);
            return run_preview_step(step);
        }
        Message::Undo => {
            let step = prepare_rows_preview(state, JobKind::Undo);
            return run_preview_step(step);
        }
        Message::DeleteTags => {
            let step = prepare_rows_preview(state, JobKind::DeleteTags);
            return run_preview_step(step);
        }
        Message::ConfirmPreview => return confirm_preview(state),
        Message::CancelPreview => {
            state.preview = None;
            state.dialog = DialogState::None;
        }
        Message::ClipChoice(choice) => return apply_clip_choice(state, choice),
        Message::CloseSummary => {
            state.summary = None;
            state.dialog = DialogState::None;
        }
        Message::SummaryUndo => return summary_undo(state),
        Message::OpenErrorDetails => {
            state.error_details = Some(build_error_details(state));
            state.dialog = DialogState::ErrorDetails;
        }
        Message::CopyErrorDetails => {
            if let Some(details) = state.error_details.clone() {
                let lang = state.lang();
                state.status_message = Some(tr(lang, "gui_details_copied").to_string());
                return iced::clipboard::write::<Message>(details);
            }
        }
        Message::TagsLoaded(updates) => state.apply_tag_updates(updates),
        Message::FormatsLoaded(updates) => state.apply_format_updates(updates),
        Message::StatusError(message) => {
            state.record_log(
                LogKind::Error,
                "status",
                None,
                Some("status_error"),
                Some(&message),
            );
            state.status_error = Some(message);
        }
        Message::WindowResized(size) => {
            if size.width >= 640.0 {
                state.window_width = size.width;
                state.settings.window.width = size.width;
            }
            if size.height >= 480.0 {
                state.settings.window.height = size.height;
            }
        }
        Message::WindowMoved(point) => {
            if point.x.is_finite() && point.y.is_finite() {
                state.settings.window.x = Some(point.x);
                state.settings.window.y = Some(point.y);
            }
        }
    }
    Task::none()
}

/// Equivalente en dB por paso usado por `changeGainAndTag` del legado al
/// actualizar las ganancias mostradas tras escribir.
const LEGACY_TAG_DB_PER_STEP: f64 = 1.505;

fn run_preview_step(step: PreviewStep) -> Task<Message> {
    match step {
        PreviewStep::Analyze(job) => workers::analyze_task(job),
        PreviewStep::Ready | PreviewStep::Failed => Task::none(),
    }
}

fn settings_tag_format(settings: &Settings) -> TagFormat {
    match settings.tag_format {
        TagFormatSetting::Auto => TagFormat::Auto,
        TagFormatSetting::Ape => TagFormat::Ape,
        TagFormatSetting::Id3v2 => TagFormat::Id3v2,
        TagFormatSetting::None => TagFormat::None,
    }
}

/// El borrado explícito de etiquetas se respeta aunque la preferencia sea `none`.
fn delete_tag_format(requested: TagFormat) -> TagFormat {
    if requested == TagFormat::None {
        TagFormat::Auto
    } else {
        requested
    }
}

fn edit_options(settings: &Settings) -> EditOptions {
    EditOptions {
        wrap: settings.wrap,
        preserve_timestamps: settings.preserve_timestamps,
    }
}

fn parse_options(settings: &Settings) -> ParseOptions {
    ParseOptions {
        reckless: settings.reckless,
    }
}

fn apply_preset(state: &mut AppState, preset: PresetId) {
    let Ok(resolved) = preset.resolve() else {
        return;
    };
    let previous_mode = state.settings.analysis_mode;
    state.settings.analysis_mode = AnalysisModeSetting::from_mode(resolved.analysis_mode);
    if let Some(volume) = resolved.target_volume {
        state.target_volume = volume;
        state.target_volume_input = format!("{:.1}", volume.db());
        state.settings.target_volume_db = volume.db();
        state.target_volume_error = None;
    }
    if let Some(loudness) = resolved.target_loudness {
        state.target_loudness = loudness;
        state.target_lufs_input = format!("{:.1}", loudness.lufs());
        state.settings.target_lufs = loudness.lufs();
        state.target_lufs_error = None;
    }
    if state.settings.analysis_mode != previous_mode {
        let ids: Vec<u64> = state.rows.iter().map(|row| row.id).collect();
        state.clear_analysis_for(&ids);
    }
    state.recompute_effective();
}

fn row_status_export(status: RowStatus) -> &'static str {
    match status {
        RowStatus::Queued => "queued",
        RowStatus::Analyzing => "analyzing",
        RowStatus::Analyzed => "analyzed",
        RowStatus::Planned => "planned",
        RowStatus::Applied => "applied",
        RowStatus::Skipped => "skipped",
        RowStatus::Updated => "updated",
        RowStatus::Deleted => "deleted",
        RowStatus::Undone => "undone",
        RowStatus::Error => "error",
        RowStatus::Cancelled => "cancelled",
    }
}

fn export_row_from_state_row(state: &AppState, row: &FileRow) -> ExportRow {
    let mode = state.analysis_mode();
    let track = row.track;
    let loudness = track.and_then(|track| track.loudness);
    let format = row.stream.map(|stream| stream.format).or(row.format);
    let codec = row
        .stream
        .filter(|stream| stream.format == AudioFormat::Aac)
        .map(|stream| stream.codec.as_str());
    let (undo_left, undo_right, undo_wrap) = match row.tag_info {
        Some(info) if info.have_undo => (
            Some(info.undo_left),
            Some(info.undo_right),
            Some(info.undo_wrap),
        ),
        _ => (None, None, None),
    };
    ExportRow {
        path: row.path.display().to_string(),
        status: row_status_export(row.status).to_string(),
        format: format.map(AudioFormat::as_str),
        codec,
        channels: row.stream.map(|stream| stream.channels),
        sample_rate_hz: row.stream.map(|stream| stream.sample_rate),
        track_gain_db: track.map(|track| track.gain_db),
        track_gain_steps: track.map(|track| track.gain_steps),
        track_peak: track.map(|track| {
            track
                .loudness
                .map_or(track.max_amplitude / 32_768.0, |metrics| metrics.true_peak)
        }),
        min_gain: track.map(|track| i32::from(track.min_global_gain)),
        max_gain: track.map(|track| i32::from(track.max_global_gain)),
        album_gain_db: row.album.map(|album| album.gain_db),
        album_gain_steps: row.album.map(|album| album.gain_steps),
        album_peak: row.album.map(|album| {
            album
                .loudness
                .map_or(album.max_peak, |metrics| metrics.true_peak)
        }),
        album_min_gain: row.album.map(|album| i32::from(album.min_global_gain)),
        album_max_gain: row.album.map(|album| i32::from(album.max_global_gain)),
        undo_left,
        undo_right,
        undo_wrap,
        applied_steps: row.applied_steps,
        target_volume_db: (mode == AnalysisMode::Classic).then_some(state.target_volume.db()),
        effective_track_gain_db: row.effective_track.map(|gain| gain.gain_db),
        effective_track_gain_steps: row.effective_track.map(|gain| gain.gain_steps),
        effective_album_gain_db: row.effective_album.map(|gain| gain.gain_db),
        effective_album_gain_steps: row.effective_album.map(|gain| gain.gain_steps),
        loudness_lufs: loudness.and_then(|metrics| metrics.integrated_lufs),
        loudness_range_lu: loudness.and_then(|metrics| metrics.loudness_range_lu),
        true_peak: loudness.map(|metrics| metrics.true_peak),
        true_peak_db: loudness.and_then(|metrics| metrics.true_peak_db),
        warnings: row.warnings.clone(),
        error: row.error.clone(),
    }
}

fn export_album_from_state(state: &AppState) -> Option<ExportAlbum> {
    let mut selected: Option<(AlbumAnalysis, Option<EffectiveGain>)> = None;
    for row in &state.rows {
        let Some(album) = row.album else {
            continue;
        };
        match &selected {
            None => selected = Some((album, row.effective_album)),
            Some((existing, _)) if *existing == album => {}
            Some(_) => return None,
        }
    }
    let (album, effective) = selected?;
    Some(ExportAlbum {
        gain_db: album.gain_db,
        gain_steps: album.gain_steps,
        peak: album
            .loudness
            .map_or(album.max_peak, |metrics| metrics.true_peak),
        min_gain: i32::from(album.min_global_gain),
        max_gain: i32::from(album.max_global_gain),
        effective_gain_db: effective.map(|gain| gain.gain_db),
        effective_gain_steps: effective.map(|gain| gain.gain_steps),
        loudness_lufs: album.loudness.and_then(|metrics| metrics.integrated_lufs),
        loudness_range_lu: album.loudness.and_then(|metrics| metrics.loudness_range_lu),
        true_peak: album.loudness.map(|metrics| metrics.true_peak),
        true_peak_db: album.loudness.and_then(|metrics| metrics.true_peak_db),
    })
}

fn export_rows(state: &AppState) -> Vec<ExportRow> {
    state
        .rows_in_display_order()
        .into_iter()
        .map(|index| export_row_from_state_row(state, &state.rows[index]))
        .collect()
}

/// Exporta los resultados visibles de la GUI a JSON con el esquema compartido.
#[must_use]
pub fn export_results_json(state: &AppState) -> String {
    let rows = export_rows(state);
    let album = export_album_from_state(state);
    let mode = state.analysis_mode();
    let target_volume_db = (mode == AnalysisMode::Classic).then_some(state.target_volume.db());
    let target_lufs = (mode == AnalysisMode::EbuR128).then_some(state.target_loudness.lufs());
    render_export_json(
        "export",
        &rows,
        album.as_ref(),
        mode,
        target_volume_db,
        target_lufs,
    )
}

/// Exporta los resultados visibles de la GUI a CSV con el esquema compartido.
#[must_use]
pub fn export_results_csv(state: &AppState) -> String {
    let rows = export_rows(state);
    let album = export_album_from_state(state);
    let mode = state.analysis_mode();
    let target_volume_db = (mode == AnalysisMode::Classic).then_some(state.target_volume.db());
    let target_lufs = (mode == AnalysisMode::EbuR128).then_some(state.target_loudness.lufs());
    render_export_csv(&rows, album.as_ref(), mode, target_volume_db, target_lufs)
}

fn album_group_label_for(state: &AppState, row: &FileRow) -> String {
    state.album_group_label(row)
}

/// Construye una sesión `mp3gain-session` con las filas actuales de la GUI.
///
/// # Errors
/// Devuelve un error de E/S si no se pueden leer los metadatos de algún archivo.
pub(crate) fn session_from_state(state: &AppState) -> mp3gain_core::Result<Session> {
    let mut session = Session::new(
        state.analysis_mode(),
        state.target_volume,
        state.target_loudness,
    );
    for row in &state.rows {
        let track = if row.track_gain_known {
            row.track
        } else {
            None
        };
        let album_group = row.album.map(|_| album_group_label_for(state, row));
        let entry = SessionEntry::capture(
            &row.path,
            track.as_ref(),
            album_group.as_deref(),
            row.album.as_ref(),
        )?;
        session.entries.push(entry);
    }
    Ok(session)
}

fn session_entry_warning(lang: Lang, entry: &SessionEntry) -> String {
    match entry.status() {
        SessionEntryStatus::Valid => tr(lang, "session_entry_missing_analysis").to_string(),
        SessionEntryStatus::Missing => tr(lang, "session_entry_missing_file").to_string(),
        SessionEntryStatus::SizeMismatch { expected, actual } => format!(
            "{} ({expected} -> {actual} bytes)",
            tr(lang, "session_entry_size_mismatch")
        ),
        SessionEntryStatus::Modified { .. } => tr(lang, "session_entry_modified").to_string(),
    }
}

/// Aplica una sesión cargada a las filas de la GUI sin decodificar audio.
pub(crate) fn apply_session_to_state(state: &mut AppState, session: Session) {
    let lang = state.lang();
    state.settings.analysis_mode = AnalysisModeSetting::from_mode(session.analysis_mode);
    state.target_volume = session.target_volume;
    state.target_volume_input = format!("{:.1}", state.target_volume.db());
    state.settings.target_volume_db = state.target_volume.db();
    state.target_volume_error = None;
    state.target_loudness = session.target_loudness;
    state.target_lufs_input = format!("{:.1}", state.target_loudness.lufs());
    state.settings.target_lufs = state.target_loudness.lufs();
    state.target_lufs_error = None;

    let session_paths: Vec<PathBuf> = session
        .entries
        .iter()
        .map(|entry| entry.path.clone())
        .collect();
    let (_, rejected) = state.add_paths(&session_paths);
    let mut invalid = rejected.len();
    let mut by_key: BTreeMap<String, &SessionEntry> = BTreeMap::new();
    for entry in &session.entries {
        by_key.insert(path_key(&entry.path), entry);
    }
    let mut reused = 0usize;
    for row in &mut state.rows {
        let Some(entry) = by_key.get(&path_key(&row.path)).copied() else {
            continue;
        };
        let track_usable = entry.track.is_some_and(|track| {
            session.analysis_mode != AnalysisMode::EbuR128 || track.loudness.is_some()
        });
        let usable = entry.status() == SessionEntryStatus::Valid && track_usable;
        if usable {
            if let Some(stream) = entry
                .stream
                .or_else(|| entry.track.and_then(|track| track.stream))
            {
                row.format = Some(stream.format);
                row.stream = Some(stream);
            }
            row.track = entry.track;
            row.track_gain_known = entry.track.is_some();
            row.legacy_imported = false;
            row.album = entry.album;
            row.status = RowStatus::Analyzed;
            row.error = None;
            row.warnings.clear();
            row.applied_steps = None;
            reused += 1;
        } else {
            row.track = None;
            row.album = None;
            row.track_gain_known = false;
            row.legacy_imported = false;
            row.effective_track = None;
            row.effective_album = None;
            row.status = RowStatus::Queued;
            row.error = None;
            row.applied_steps = None;
            row.warnings = vec![session_entry_warning(lang, entry)];
            invalid += 1;
        }
    }
    state.recompute_effective();
    state.status_message = Some(format!("{} ({reused})", tr(lang, "gui_session_loaded")));
    state.status_error = (invalid > 0).then(|| tr(lang, "gui_session_invalid_entries").to_string());
}

fn preview_policy(policy: ClipPolicySetting) -> ClipPolicy {
    match policy {
        ClipPolicySetting::Ask | ClipPolicySetting::Allow => ClipPolicy::Allow,
        ClipPolicySetting::Clamp => ClipPolicy::Clamp,
        ClipPolicySetting::Skip => ClipPolicy::Skip,
    }
}

fn rows_for_ids(state: &AppState, ids: &[u64]) -> Vec<(u64, PathBuf)> {
    ids.iter()
        .filter_map(|id| {
            state
                .rows
                .iter()
                .find(|row| row.id == *id)
                .map(|row| (*id, row.path.clone()))
        })
        .collect()
}

fn sync_constant_gain_from_db(state: &mut AppState) {
    let lang = state.lang();
    match state.constant_gain.db_input.trim().parse::<f64>() {
        Ok(db) if db.is_finite() => match db_to_gain_steps(db) {
            Ok(steps) => {
                state.constant_gain.steps_input = steps.to_string();
                state.constant_gain.error = None;
            }
            Err(_) => {
                state.constant_gain.error = Some(tr(lang, "gui_constant_gain_invalid").to_string());
            }
        },
        _ => {
            state.constant_gain.error = Some(tr(lang, "gui_constant_gain_invalid").to_string());
        }
    }
}

fn sync_constant_gain_from_steps(state: &mut AppState) {
    let lang = state.lang();
    match state.constant_gain.steps_input.trim().parse::<i32>() {
        Ok(steps) => {
            state.constant_gain.db_input = format!("{:.3}", gain_steps_to_db(steps));
            state.constant_gain.error = None;
        }
        Err(_) => {
            state.constant_gain.error = Some(tr(lang, "gui_constant_gain_invalid").to_string());
        }
    }
}

fn prepare_apply_preview(state: &mut AppState, kind: JobKind, retry: bool) -> PreviewStep {
    if state.is_busy() {
        return PreviewStep::Failed;
    }
    let ids = state.target_row_ids();
    if ids.is_empty() {
        let lang = state.lang();
        state.status_error = Some(tr(lang, "gui_no_rows_selected").to_string());
        return PreviewStep::Failed;
    }
    let album_mode = kind == JobKind::ApplyAlbum;
    if album_mode && state.album_grouping == AlbumGrouping::Manual {
        let ungrouped = ids
            .iter()
            .any(|id| state.manual_group_for_row(*id).is_none());
        if ungrouped {
            let lang = state.lang();
            state.status_error = Some(tr(lang, "gui_manual_group_ungrouped_apply").to_string());
            return PreviewStep::Failed;
        }
    }
    let missing = ids.iter().any(|id| {
        state
            .rows
            .iter()
            .find(|row| row.id == *id)
            .is_none_or(|row| {
                !row.track_gain_known || row.track.is_none() || (album_mode && row.album.is_none())
            })
    });
    if missing {
        if retry {
            let lang = state.lang();
            state.status_error = Some(tr(lang, "gui_analyze_needed").to_string());
            return PreviewStep::Failed;
        }
        state.pending_message = Some(if album_mode {
            Message::ApplyAlbum
        } else {
            Message::ApplyTrack
        });
        let analysis_kind = if album_mode {
            JobKind::AnalyzeAlbum
        } else {
            JobKind::AnalyzeTrack
        };
        return match build_analysis_job(state, analysis_kind) {
            Some(job) => PreviewStep::Analyze(job),
            None => {
                state.pending_message = None;
                PreviewStep::Failed
            }
        };
    }
    let changed: Vec<u64> = ids
        .iter()
        .filter(|id| {
            state
                .rows
                .iter()
                .find(|row| row.id == **id)
                .is_some_and(FileRow::changed_on_disk)
        })
        .copied()
        .collect();
    if !changed.is_empty() {
        mark_rows_changed(state, &changed);
        return PreviewStep::Failed;
    }
    let operation = if album_mode {
        let groups = build_apply_groups(state, &ids);
        if groups.is_empty() {
            return PreviewStep::Failed;
        }
        PendingOperation::Apply {
            album_mode: true,
            groups,
        }
    } else {
        let rows: Vec<ApplyRowPlan> = ids
            .iter()
            .filter_map(|id| {
                state
                    .rows
                    .iter()
                    .find(|row| row.id == *id)
                    .map(|row| ApplyRowPlan {
                        row_id: row.id,
                        path: row.path.clone(),
                        track: row.track,
                    })
            })
            .collect();
        PendingOperation::Apply {
            album_mode: false,
            groups: vec![ApplyGroupPlan {
                rows,
                album: None,
                steps_override: None,
            }],
        }
    };
    open_preview(state, operation)
}

fn max_track_no_clip_steps(state: &AppState, track: &TrackAnalysis) -> i32 {
    let raw = match state.analysis_mode() {
        AnalysisMode::Classic => max_track_steps_without_clipping(track.max_amplitude),
        AnalysisMode::EbuR128 => max_album_steps_without_clipping(
            track.loudness.map_or(0.0, |metrics| metrics.true_peak),
        ),
    };
    let raw = raw.unwrap_or(0);
    raw.clamp(
        -i32::from(track.min_global_gain),
        255 - i32::from(track.max_global_gain),
    )
}

fn max_album_no_clip_steps(state: &AppState, album: &AlbumAnalysis) -> i32 {
    let raw = match state.analysis_mode() {
        AnalysisMode::Classic => max_album_steps_without_clipping(album.max_peak),
        AnalysisMode::EbuR128 => max_album_steps_without_clipping(
            album.loudness.map_or(0.0, |metrics| metrics.true_peak),
        ),
    };
    let raw = raw.unwrap_or(0);
    raw.clamp(
        -i32::from(album.min_global_gain),
        255 - i32::from(album.max_global_gain),
    )
}

fn prepare_max_no_clip_preview(state: &mut AppState, album_mode: bool, retry: bool) -> PreviewStep {
    if state.is_busy() {
        return PreviewStep::Failed;
    }
    let ids = state.target_row_ids();
    if ids.is_empty() {
        let lang = state.lang();
        state.status_error = Some(tr(lang, "gui_no_rows_selected").to_string());
        return PreviewStep::Failed;
    }
    if album_mode && state.album_grouping == AlbumGrouping::Manual {
        let ungrouped = ids
            .iter()
            .any(|id| state.manual_group_for_row(*id).is_none());
        if ungrouped {
            let lang = state.lang();
            state.status_error = Some(tr(lang, "gui_manual_group_ungrouped_apply").to_string());
            return PreviewStep::Failed;
        }
    }
    let missing = ids.iter().any(|id| {
        state
            .rows
            .iter()
            .find(|row| row.id == *id)
            .is_none_or(|row| {
                !row.track_gain_known || row.track.is_none() || (album_mode && row.album.is_none())
            })
    });
    if missing {
        if retry {
            let lang = state.lang();
            state.status_error = Some(tr(lang, "gui_analyze_needed").to_string());
            return PreviewStep::Failed;
        }
        state.pending_message = Some(if album_mode {
            Message::MaxNoClipAlbum
        } else {
            Message::MaxNoClipTrack
        });
        let analysis_kind = if album_mode {
            JobKind::AnalyzeAlbum
        } else {
            JobKind::AnalyzeTrack
        };
        return match build_analysis_job(state, analysis_kind) {
            Some(job) => PreviewStep::Analyze(job),
            None => {
                state.pending_message = None;
                PreviewStep::Failed
            }
        };
    }
    let changed: Vec<u64> = ids
        .iter()
        .filter(|id| {
            state
                .rows
                .iter()
                .find(|row| row.id == **id)
                .is_some_and(FileRow::changed_on_disk)
        })
        .copied()
        .collect();
    if !changed.is_empty() {
        mark_rows_changed(state, &changed);
        return PreviewStep::Failed;
    }
    if album_mode {
        let mut groups = build_apply_groups(state, &ids);
        if groups.is_empty() {
            return PreviewStep::Failed;
        }
        for group in &mut groups {
            let Some(album) = group.album else {
                return PreviewStep::Failed;
            };
            let steps = max_album_no_clip_steps(state, &album);
            group.steps_override = Some(vec![steps; group.rows.len()]);
        }
        open_preview(
            state,
            PendingOperation::Apply {
                album_mode: true,
                groups,
            },
        )
    } else {
        let mut rows = Vec::new();
        let mut steps = Vec::new();
        for id in &ids {
            let Some(row) = state.rows.iter().find(|row| row.id == *id) else {
                continue;
            };
            let Some(track) = row.track else {
                continue;
            };
            steps.push(max_track_no_clip_steps(state, &track));
            rows.push(ApplyRowPlan {
                row_id: row.id,
                path: row.path.clone(),
                track: Some(track),
            });
        }
        if rows.is_empty() {
            return PreviewStep::Failed;
        }
        open_preview(
            state,
            PendingOperation::Apply {
                album_mode: false,
                groups: vec![ApplyGroupPlan {
                    rows,
                    album: None,
                    steps_override: Some(steps),
                }],
            },
        )
    }
}

fn build_apply_groups(state: &AppState, ids: &[u64]) -> Vec<ApplyGroupPlan> {
    match state.album_grouping {
        AlbumGrouping::SingleAlbum => {
            let mut rows = Vec::new();
            let mut album = None;
            for id in ids {
                if let Some(row) = state.rows.iter().find(|row| row.id == *id) {
                    if album.is_none() {
                        album = row.album;
                    }
                    rows.push(ApplyRowPlan {
                        row_id: row.id,
                        path: row.path.clone(),
                        track: row.track,
                    });
                }
            }
            vec![ApplyGroupPlan {
                rows,
                album,
                steps_override: None,
            }]
        }
        AlbumGrouping::PerFolder => {
            let mut by_folder: BTreeMap<PathBuf, ApplyGroupPlan> = BTreeMap::new();
            for id in ids {
                let Some(row) = state.rows.iter().find(|row| row.id == *id) else {
                    continue;
                };
                let folder = row
                    .path
                    .parent()
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
                let group = by_folder.entry(folder).or_insert_with(|| ApplyGroupPlan {
                    rows: Vec::new(),
                    album: None,
                    steps_override: None,
                });
                if group.album.is_none() {
                    group.album = row.album;
                }
                group.rows.push(ApplyRowPlan {
                    row_id: row.id,
                    path: row.path.clone(),
                    track: row.track,
                });
            }
            by_folder.into_values().collect()
        }
        AlbumGrouping::Manual => {
            let mut plans = Vec::new();
            for manual in &state.manual_groups {
                let mut rows = Vec::new();
                let mut album = None;
                for id in ids {
                    if !manual.row_ids.contains(id) {
                        continue;
                    }
                    let Some(row) = state.rows.iter().find(|row| row.id == *id) else {
                        continue;
                    };
                    if album.is_none() {
                        album = row.album;
                    }
                    rows.push(ApplyRowPlan {
                        row_id: row.id,
                        path: row.path.clone(),
                        track: row.track,
                    });
                }
                if !rows.is_empty() {
                    plans.push(ApplyGroupPlan {
                        rows,
                        album,
                        steps_override: None,
                    });
                }
            }
            plans
        }
    }
}

fn prepare_rows_preview(state: &mut AppState, kind: JobKind) -> PreviewStep {
    if state.is_busy() {
        return PreviewStep::Failed;
    }
    let ids = state.target_row_ids();
    prepare_rows_preview_for_ids(state, kind, &ids)
}

fn prepare_rows_preview_for_ids(state: &mut AppState, kind: JobKind, ids: &[u64]) -> PreviewStep {
    if ids.is_empty() {
        let lang = state.lang();
        state.status_error = Some(tr(lang, "gui_no_rows_selected").to_string());
        return PreviewStep::Failed;
    }
    let rows = rows_for_ids(state, ids);
    if rows.is_empty() {
        return PreviewStep::Failed;
    }
    let operation = match kind {
        JobKind::Undo => PendingOperation::Undo { rows },
        JobKind::DeleteTags => PendingOperation::DeleteTags { rows },
        _ => return PreviewStep::Failed,
    };
    open_preview(state, operation)
}

fn prepare_constant_preview(state: &mut AppState) -> PreviewStep {
    if state.is_busy() {
        return PreviewStep::Failed;
    }
    let lang = state.lang();
    let steps = match state.constant_gain.steps_input.trim().parse::<i32>() {
        Ok(steps) => steps,
        Err(_) => {
            state.constant_gain.error = Some(tr(lang, "gui_constant_gain_invalid").to_string());
            return PreviewStep::Failed;
        }
    };
    let ids = state.target_row_ids();
    if ids.is_empty() {
        state.status_error = Some(tr(lang, "gui_no_rows_selected").to_string());
        return PreviewStep::Failed;
    }
    let rows = rows_for_ids(state, &ids);
    let (left_steps, right_steps) = match state.constant_gain.channel {
        ConstantGainChannel::Both => (steps, steps),
        ConstantGainChannel::Left => (steps, 0),
        ConstantGainChannel::Right => (0, steps),
    };
    state.constant_gain.error = None;
    open_preview(
        state,
        PendingOperation::Constant {
            rows,
            left_steps,
            right_steps,
        },
    )
}

fn open_preview(state: &mut AppState, operation: PendingOperation) -> PreviewStep {
    let policy = preview_policy(state.settings.clip_policy);
    let result = run_preview_operation(state, &operation, policy);
    let kind = operation.kind();
    let has_clip = result.outcomes.iter().any(|(_, outcome)| {
        outcome
            .warnings
            .iter()
            .any(|warning| matches!(warning, OutcomeWarning::ClipAllowed))
    });
    let has_aac = result.outcomes.iter().any(|(row_id, outcome)| {
        outcome
            .stream
            .is_some_and(|stream| stream.format == AudioFormat::Aac)
            || state
                .rows
                .iter()
                .find(|row| row.id == *row_id)
                .is_some_and(|row| {
                    row.format == Some(AudioFormat::Aac)
                        || (row.format.is_none() && formats::is_aac_file(&row.path))
                })
    });
    let aac_undo_warning = has_aac
        && matches!(
            kind,
            JobKind::ApplyTrack | JobKind::ApplyAlbum | JobKind::ConstantGain | JobKind::Undo
        );
    let aac_tag_fallback = has_aac
        && matches!(
            state.settings.tag_format,
            TagFormatSetting::Ape | TagFormatSetting::Id3v2
        );
    let max_no_clip = matches!(
        &operation,
        PendingOperation::Apply { groups, .. }
            if groups.iter().any(|group| group.steps_override.is_some())
    );
    state.preview = Some(PreviewState {
        operation,
        result,
        policy,
        has_clip,
        has_aac,
        aac_undo_warning,
        aac_tag_fallback,
        r128: state.analysis_mode() == AnalysisMode::EbuR128,
        max_no_clip,
    });
    state.dialog = DialogState::Preview;
    state.status_error = None;
    PreviewStep::Ready
}

fn run_preview_operation(
    state: &AppState,
    operation: &PendingOperation,
    policy: ClipPolicy,
) -> Arc<UiBatchResult> {
    let kind = operation.kind();
    let registry = formats::registry();
    let mut outcomes = Vec::new();
    let mut album = None;
    let mut effective_album = None;
    let mut uniform_steps = None;
    match operation {
        PendingOperation::Apply { album_mode, groups } => {
            for group in groups {
                let request = apply_request_for_group(state, group, *album_mode, policy);
                let batch =
                    apply_gain_batch_with_formats(&request, &BatchControl::new(), &registry);
                for (row, file) in group.rows.iter().zip(&batch.files) {
                    outcomes.push((row.row_id, workers::outcome_from_file(file)));
                }
                if groups.len() == 1 && *album_mode {
                    album = batch.album;
                    effective_album = batch.effective_album;
                }
            }
        }
        PendingOperation::Constant {
            rows,
            left_steps,
            right_steps,
        } => {
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let (tag_format, _) =
                formats::effective_tag_format(settings_tag_format(&state.settings), &paths);
            let request = ConstantGainRequest {
                paths,
                left_steps: *left_steps,
                right_steps: *right_steps,
                range_policy: GainRangePolicy::Clamp,
                tag_format,
                dry_run: true,
                backup: state.settings.backup,
                backup_aac: state.settings.backup_aac,
                edit_options: edit_options(&state.settings),
                parse_options: parse_options(&state.settings),
            };
            let batch =
                apply_constant_gain_batch_with_formats(&request, &BatchControl::new(), &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, workers::outcome_from_file(file)));
            }
            uniform_steps = (*left_steps == *right_steps).then_some(*left_steps);
        }
        PendingOperation::Undo { rows } => {
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let (tag_format, _) =
                formats::effective_tag_format(settings_tag_format(&state.settings), &paths);
            let request = UndoRequest {
                paths,
                tag_format,
                dry_run: true,
                backup: state.settings.backup,
                backup_aac: state.settings.backup_aac,
                edit_options: edit_options(&state.settings),
                parse_options: parse_options(&state.settings),
            };
            let batch = undo_batch_with_formats(&request, &BatchControl::new(), &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, workers::outcome_from_file(file)));
            }
        }
        PendingOperation::DeleteTags { rows } => {
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let requested = delete_tag_format(settings_tag_format(&state.settings));
            let (tag_format, _) = formats::effective_tag_format(requested, &paths);
            let request = TagDeleteRequest {
                paths,
                tag_format,
                dry_run: true,
                backup: state.settings.backup,
                backup_aac: state.settings.backup_aac,
                edit_options: edit_options(&state.settings),
                parse_options: parse_options(&state.settings),
            };
            let batch = tag_delete_batch_with_formats(&request, &BatchControl::new(), &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, workers::outcome_from_file(file)));
            }
        }
    }
    let summary = workers::summarize_outcomes(&outcomes);
    Arc::new(UiBatchResult {
        kind,
        outcomes,
        album,
        effective_album,
        uniform_steps,
        summary,
    })
}

fn apply_request_for_group(
    state: &AppState,
    group: &ApplyGroupPlan,
    album_mode: bool,
    policy: ClipPolicy,
) -> ApplyRequest {
    let paths: Vec<PathBuf> = group.rows.iter().map(|row| row.path.clone()).collect();
    let (tag_format, _) =
        formats::effective_tag_format(settings_tag_format(&state.settings), &paths);
    ApplyRequest {
        paths,
        album_mode,
        target_volume: state.target_volume,
        analysis_mode: state.analysis_mode(),
        target_loudness: state.target_loudness,
        clip_policy: policy,
        range_policy: GainRangePolicy::Clamp,
        tag_format,
        dry_run: true,
        backup: state.settings.backup,
        backup_aac: state.settings.backup_aac,
        jobs: state.settings.jobs,
        edit_options: edit_options(&state.settings),
        parse_options: parse_options(&state.settings),
        precomputed: Some(PrecomputedAnalysis {
            tracks: group.rows.iter().map(|row| row.track).collect(),
            album: group.album,
        }),
        steps_override: group.steps_override.clone(),
    }
}

fn mark_rows_changed(state: &mut AppState, changed: &[u64]) {
    let lang = state.lang();
    state.clear_analysis_for(changed);
    let selected: BTreeSet<u64> = changed.iter().copied().collect();
    let registry = formats::registry();
    let mut first_path = None;
    for row in &mut state.rows {
        if selected.contains(&row.id) {
            row.status = RowStatus::Error;
            row.error = Some(tr(lang, "gui_file_changed").to_string());
            row.stream = None;
            row.format = formats::detect_format_with(&registry, &row.path);
            if first_path.is_none() {
                first_path = Some(row.path.display().to_string());
            }
        }
    }
    let message = match first_path {
        Some(path) => format!("{}: {path}", tr(lang, "gui_file_changed")),
        None => tr(lang, "gui_file_changed").to_string(),
    };
    state.status_error = Some(message);
}

fn check_files_changed(state: &mut AppState, ids: &[u64]) -> bool {
    let selected: BTreeSet<u64> = ids.iter().copied().collect();
    let changed: Vec<u64> = state
        .rows
        .iter()
        .filter(|row| selected.contains(&row.id) && row.changed_on_disk())
        .map(|row| row.id)
        .collect();
    if changed.is_empty() {
        return false;
    }
    mark_rows_changed(state, &changed);
    true
}

fn confirm_preview(state: &mut AppState) -> Task<Message> {
    let Some(preview) = state.preview.take() else {
        return Task::none();
    };
    let ids = preview.operation.row_ids();
    if check_files_changed(state, &ids) {
        state.dialog = DialogState::None;
        return Task::none();
    }
    if preview.has_clip && state.settings.clip_policy == ClipPolicySetting::Ask {
        state.preview = Some(preview);
        state.dialog = DialogState::ClipChoice;
        return Task::none();
    }
    let policy = preview_policy(state.settings.clip_policy);
    start_preview_execution(state, preview, policy)
}

fn apply_clip_choice(state: &mut AppState, choice: ClipChoice) -> Task<Message> {
    let Some(preview) = state.preview.take() else {
        state.dialog = DialogState::None;
        return Task::none();
    };
    let policy = match choice {
        ClipChoice::Cancel => {
            state.preview = Some(preview);
            state.dialog = DialogState::Preview;
            return Task::none();
        }
        ClipChoice::Clamp => ClipPolicy::Clamp,
        ClipChoice::Skip => ClipPolicy::Skip,
        ClipChoice::Allow => ClipPolicy::Allow,
    };
    let ids = preview.operation.row_ids();
    if check_files_changed(state, &ids) {
        state.dialog = DialogState::None;
        return Task::none();
    }
    start_preview_execution(state, preview, policy)
}

fn summary_undo(state: &mut AppState) -> Task<Message> {
    let Some(summary) = state.summary.take() else {
        return Task::none();
    };
    state.dialog = DialogState::None;
    if state.is_busy() {
        return Task::none();
    }
    let row_ids: Vec<u64> = summary
        .result
        .outcomes
        .iter()
        .filter(|(_, outcome)| outcome.failure.is_none() && outcome.status == FileStatus::Applied)
        .map(|(id, _)| *id)
        .collect();
    if row_ids.is_empty() {
        return Task::none();
    }
    run_preview_step(prepare_rows_preview_for_ids(state, JobKind::Undo, &row_ids))
}

fn start_preview_execution(
    state: &mut AppState,
    preview: PreviewState,
    policy: ClipPolicy,
) -> Task<Message> {
    let (job, options) = build_mutation_plan(state, &preview, policy);
    let kind = job.kind();
    let row_ids = job.row_ids();
    let cancel = options.cancel.clone();
    let progress = options.progress.clone();
    let selected: BTreeSet<u64> = row_ids.iter().copied().collect();
    for row in &mut state.rows {
        if selected.contains(&row.id) {
            row.progress = None;
            row.error = None;
            row.warnings.clear();
        }
    }
    state.active_job = Some(ActiveJob {
        kind,
        cancel,
        row_ids,
        progress,
    });
    state.preview = None;
    state.dialog = DialogState::None;
    let lang = state.lang();
    state.status_message = Some(tr(lang, "gui_working").to_string());
    state.status_error = None;
    workers::mutation_task(job, options)
}

fn build_mutation_plan(
    state: &AppState,
    preview: &PreviewState,
    policy: ClipPolicy,
) -> (workers::MutationJob, workers::MutationOptions) {
    let job = match &preview.operation {
        PendingOperation::Apply { album_mode, groups } => workers::MutationJob::Apply {
            album_mode: *album_mode,
            groups: groups
                .iter()
                .map(|group| workers::ApplyGroupJob {
                    rows: group
                        .rows
                        .iter()
                        .map(|row| (row.row_id, row.path.clone()))
                        .collect(),
                    tracks: group.rows.iter().map(|row| row.track).collect(),
                    album: group.album,
                    steps_override: group.steps_override.clone(),
                })
                .collect(),
        },
        PendingOperation::Constant {
            rows,
            left_steps,
            right_steps,
        } => workers::MutationJob::Constant {
            rows: rows.clone(),
            left_steps: *left_steps,
            right_steps: *right_steps,
        },
        PendingOperation::Undo { rows } => workers::MutationJob::Undo { rows: rows.clone() },
        PendingOperation::DeleteTags { rows } => {
            workers::MutationJob::DeleteTags { rows: rows.clone() }
        }
    };
    let options = workers::MutationOptions {
        target_volume: state.target_volume,
        analysis_mode: state.analysis_mode(),
        target_loudness: state.target_loudness,
        clip_policy: policy,
        tag_format: settings_tag_format(&state.settings),
        backup: state.settings.backup,
        backup_aac: state.settings.backup_aac,
        edit_options: edit_options(&state.settings),
        parse_options: parse_options(&state.settings),
        jobs: state.settings.jobs,
        cancel: CancelToken::new(),
        progress: Arc::new(ProgressTracker::new()),
    };
    (job, options)
}

fn apply_steps_to_row(row: &mut FileRow, steps: i32, wrap: bool) {
    if steps == 0 {
        return;
    }
    let amplitude = 2.0_f64.powf(f64::from(steps) / 4.0);
    let delta_db = -f64::from(steps) * LEGACY_TAG_DB_PER_STEP;
    let shift_loudness = |metrics: &mut mp3gain_core::LoudnessMetrics| {
        if let Some(lufs) = metrics.integrated_lufs.as_mut() {
            *lufs -= delta_db;
        }
        metrics.sample_peak *= amplitude;
        metrics.true_peak *= amplitude;
        metrics.true_peak_db = (metrics.true_peak > 0.0).then(|| 20.0 * metrics.true_peak.log10());
    };
    if row.track_gain_known {
        if let Some(track) = row.track.as_mut() {
            track.gain_db += delta_db;
            if let Ok(new_steps) = db_to_gain_steps(track.gain_db) {
                track.gain_steps = new_steps;
            }
            track.max_amplitude *= amplitude;
            if let Some(metrics) = track.loudness.as_mut() {
                shift_loudness(metrics);
            }
            let (min, max) =
                shift_gain_range(track.min_global_gain, track.max_global_gain, steps, wrap);
            track.min_global_gain = min;
            track.max_global_gain = max;
        }
    }
    if let Some(album) = row.album.as_mut() {
        album.gain_db += delta_db;
        if let Ok(new_steps) = db_to_gain_steps(album.gain_db) {
            album.gain_steps = new_steps;
        }
        if let Some(metrics) = album.loudness.as_mut() {
            shift_loudness(metrics);
        }
        album.max_peak *= amplitude;
        let (min, max) =
            shift_gain_range(album.min_global_gain, album.max_global_gain, steps, wrap);
        album.min_global_gain = min;
        album.max_global_gain = max;
    }
}

fn shift_gain_range(min: u8, max: u8, steps: i32, wrap: bool) -> (u8, u8) {
    if wrap {
        (
            (i32::from(min) + steps).rem_euclid(256) as u8,
            (i32::from(max) + steps).rem_euclid(256) as u8,
        )
    } else {
        let shifted_min = if min == 0 {
            0
        } else {
            (i32::from(min) + steps).clamp(0, 255)
        };
        let shifted_max = (i32::from(max) + steps).clamp(0, 255);
        (shifted_min as u8, shifted_max as u8)
    }
}

fn start_analysis_task(state: &mut AppState, kind: JobKind) -> Task<Message> {
    let Some(job) = build_analysis_job(state, kind) else {
        return Task::none();
    };
    workers::analyze_task(job)
}

fn build_analysis_job(state: &mut AppState, kind: JobKind) -> Option<AnalysisJob> {
    if state.is_busy() {
        return None;
    }
    let target_ids = state.target_row_ids();
    if target_ids.is_empty() {
        let lang = state.lang();
        state.status_error = Some(tr(lang, "gui_no_rows_selected").to_string());
        return None;
    }
    let selected: Vec<(u64, PathBuf)> = target_ids
        .iter()
        .filter_map(|id| {
            state
                .rows
                .iter()
                .find(|row| row.id == *id)
                .map(|row| (*id, row.path.clone()))
        })
        .collect();
    let (groups, ungrouped) = build_analysis_groups(state, &selected, kind);
    if kind == JobKind::AnalyzeAlbum && state.album_grouping == AlbumGrouping::Manual {
        if groups.is_empty() {
            let lang = state.lang();
            state.status_error = Some(tr(lang, "gui_manual_group_no_groups").to_string());
            return None;
        }
        if !ungrouped.is_empty() {
            let warning = tr(state.lang(), "gui_manual_group_ungrouped_skipped").to_string();
            for row in &mut state.rows {
                if ungrouped.contains(&row.id) {
                    row.warnings.push(warning.clone());
                    row.album = None;
                    row.effective_album = None;
                }
            }
        }
    }
    let ids: Vec<u64> = groups
        .iter()
        .flat_map(|group| group.rows.iter().map(|(id, _)| *id))
        .collect();
    let id_set: BTreeSet<u64> = ids.iter().copied().collect();
    for row in &mut state.rows {
        if !id_set.contains(&row.id) {
            continue;
        }
        row.progress = None;
        row.status = RowStatus::Queued;
        row.legacy_imported = false;
        row.warnings.clear();
        row.error = None;
        match kind {
            JobKind::AnalyzeTrack => {
                row.track = None;
                row.effective_track = None;
                row.track_gain_known = false;
                row.applied_steps = None;
            }
            JobKind::AnalyzeAlbum => {
                row.track = None;
                row.album = None;
                row.effective_track = None;
                row.effective_album = None;
                row.track_gain_known = false;
                row.applied_steps = None;
            }
            _ => {}
        }
    }
    let cancel = CancelToken::new();
    let progress = Arc::new(ProgressTracker::new());
    state.active_job = Some(ActiveJob {
        kind,
        cancel: cancel.clone(),
        row_ids: ids,
        progress: Arc::clone(&progress),
    });
    let lang = state.lang();
    state.status_message = Some(tr(lang, "gui_working").to_string());
    state.status_error = None;
    Some(AnalysisJob {
        kind,
        groups,
        jobs: state.settings.jobs,
        parse_options: ParseOptions {
            reckless: state.settings.reckless,
        },
        target_volume: state.target_volume,
        analysis_mode: state.analysis_mode(),
        target_loudness: state.target_loudness,
        cancel,
        progress,
    })
}

fn build_analysis_groups(
    state: &AppState,
    rows: &[(u64, PathBuf)],
    kind: JobKind,
) -> (Vec<AnalysisGroup>, Vec<u64>) {
    if kind != JobKind::AnalyzeAlbum {
        return (
            vec![AnalysisGroup {
                rows: rows.to_vec(),
            }],
            Vec::new(),
        );
    }
    match state.album_grouping {
        AlbumGrouping::SingleAlbum => (
            vec![AnalysisGroup {
                rows: rows.to_vec(),
            }],
            Vec::new(),
        ),
        AlbumGrouping::PerFolder => {
            let mut by_folder: BTreeMap<PathBuf, Vec<(u64, PathBuf)>> = BTreeMap::new();
            for (id, path) in rows {
                let folder = path
                    .parent()
                    .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
                by_folder
                    .entry(folder)
                    .or_default()
                    .push((*id, path.clone()));
            }
            (
                by_folder
                    .into_values()
                    .map(|rows| AnalysisGroup { rows })
                    .collect(),
                Vec::new(),
            )
        }
        AlbumGrouping::Manual => {
            let mut groups = Vec::new();
            let mut grouped: BTreeSet<u64> = BTreeSet::new();
            for group in &state.manual_groups {
                let group_rows: Vec<(u64, PathBuf)> = rows
                    .iter()
                    .filter(|(id, _)| group.row_ids.contains(id))
                    .cloned()
                    .collect();
                if !group_rows.is_empty() {
                    for (id, _) in &group_rows {
                        grouped.insert(*id);
                    }
                    groups.push(AnalysisGroup { rows: group_rows });
                }
            }
            let ungrouped = rows
                .iter()
                .filter(|(id, _)| !grouped.contains(id))
                .map(|(id, _)| *id)
                .collect();
            (groups, ungrouped)
        }
    }
}

fn apply_job_event(state: &mut AppState, event: JobEvent) {
    match event {
        JobEvent::Started { .. } => {}
        JobEvent::Finished { result } => {
            let analysis_ok = result.kind.is_analysis()
                && result.summary.errors == 0
                && result.summary.cancelled == 0;
            finish_job(state, &result);
            if result.kind.is_analysis() {
                if let Some(pending) = state.pending_message.take() {
                    if analysis_ok {
                        match pending {
                            Message::ApplyTrack => {
                                let _ = prepare_apply_preview(state, JobKind::ApplyTrack, true);
                            }
                            Message::ApplyAlbum => {
                                let _ = prepare_apply_preview(state, JobKind::ApplyAlbum, true);
                            }
                            Message::MaxNoClipTrack => {
                                let _ = prepare_max_no_clip_preview(state, false, true);
                            }
                            Message::MaxNoClipAlbum => {
                                let _ = prepare_max_no_clip_preview(state, true, true);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        JobEvent::Failed { message, .. } => {
            state.active_job = None;
            state.pending_message = None;
            state.record_log(
                LogKind::Error,
                "job",
                None,
                Some("job_failed"),
                Some(&message),
            );
            state.status_error = Some(message);
        }
    }
}

/// Aplica a las filas el último progreso registrado por el trabajador activo.
///
/// Se invoca desde el temporizador de la interfaz, no desde el hilo del
/// trabajador, de modo que la frecuencia de actualización es independiente de
/// la velocidad del motor.
fn apply_job_tick(state: &mut AppState) {
    let updates = state
        .active_job
        .as_ref()
        .map(|job| job.progress.take_dirty())
        .unwrap_or_default();
    if updates.is_empty() {
        return;
    }
    let is_analysis = state
        .active_job
        .as_ref()
        .is_some_and(|job| job.kind.is_analysis());
    for (row_id, progress) in updates {
        if let Some(row) = state.rows.iter_mut().find(|row| row.id == row_id) {
            if is_analysis {
                row.status = RowStatus::Analyzing;
            }
            row.progress = Some(progress);
        }
    }
}

struct PendingLog {
    kind: LogKind,
    operation: &'static str,
    path: PathBuf,
    code: Option<String>,
    detail: Option<String>,
}

fn job_operation(kind: JobKind) -> &'static str {
    match kind {
        JobKind::AnalyzeTrack => "analyze_track",
        JobKind::AnalyzeAlbum => "analyze_album",
        JobKind::AnalyzePeak => "analyze_peak",
        JobKind::ApplyTrack => "apply_track",
        JobKind::ApplyAlbum => "apply_album",
        JobKind::ConstantGain => "constant_gain",
        JobKind::Undo => "undo",
        JobKind::DeleteTags => "delete_tags",
    }
}

fn finish_job(state: &mut AppState, result: &Arc<UiBatchResult>) {
    let lang = state.lang();
    let wrap = state.settings.wrap;
    let operation = job_operation(result.kind);
    let mut log_records: Vec<PendingLog> = Vec::new();
    state.active_job = None;
    for (row_id, outcome) in &result.outcomes {
        let Some(row) = state.rows.iter_mut().find(|row| row.id == *row_id) else {
            continue;
        };
        row.progress = None;
        if let Some(stream) = outcome
            .stream
            .or_else(|| outcome.track.and_then(|track| track.stream))
        {
            row.format = Some(stream.format);
            row.stream = Some(stream);
        }
        let is_aac = outcome
            .stream
            .is_some_and(|stream| stream.format == AudioFormat::Aac)
            || row
                .stream
                .is_some_and(|stream| stream.format == AudioFormat::Aac)
            || row.format == Some(AudioFormat::Aac);
        let mut warnings: Vec<String> = outcome
            .warnings
            .iter()
            .map(|warning| render_warning(lang, warning))
            .collect();
        if is_aac
            && result.kind.writes_files()
            && matches!(
                state.settings.tag_format,
                TagFormatSetting::Ape | TagFormatSetting::Id3v2
            )
        {
            let fallback = tr(lang, "gui_aac_tag_format_fallback").to_string();
            if !warnings.contains(&fallback) {
                warnings.push(fallback);
            }
        }
        row.warnings = warnings;
        row.error = outcome
            .failure
            .as_ref()
            .map(|failure| render_failure(lang, failure));
        row.status = row_status_from_outcome(outcome);
        if let Some(failure) = &outcome.failure {
            if !matches!(failure, UiFailure::Cancelled) {
                log_records.push(PendingLog {
                    kind: LogKind::Error,
                    operation,
                    path: row.path.clone(),
                    code: Some("error".to_string()),
                    detail: row.error.clone(),
                });
            }
        } else if result.kind.is_analysis() {
            let detail =
                (!row.warnings.is_empty()).then(|| format!("warnings: {}", row.warnings.len()));
            log_records.push(PendingLog {
                kind: LogKind::Analysis,
                operation,
                path: row.path.clone(),
                code: Some("ok".to_string()),
                detail,
            });
        } else {
            log_records.push(PendingLog {
                kind: LogKind::Change,
                operation,
                path: row.path.clone(),
                code: Some(row_status_export(row.status).to_string()),
                detail: None,
            });
        }
        if let Some(steps) = outcome.applied_steps {
            row.applied_steps = Some(steps);
        }
        if result.kind.is_analysis() {
            row.legacy_imported = false;
        }
        match result.kind {
            JobKind::AnalyzeTrack => {
                row.track = outcome.track;
                row.effective_track = outcome.effective_track;
                row.track_gain_known = outcome.track.is_some() && outcome.failure.is_none();
            }
            JobKind::AnalyzeAlbum => {
                row.track = outcome.track;
                row.effective_track = outcome.effective_track;
                row.album = outcome.album;
                row.effective_album = outcome.effective_album;
                row.track_gain_known = outcome.track.is_some() && outcome.failure.is_none();
            }
            JobKind::AnalyzePeak => apply_peak_outcome(row, outcome),
            JobKind::ApplyTrack | JobKind::ApplyAlbum => {
                if let Some(info) = &outcome.tag_info {
                    row.tag_info = Some(*info);
                }
                if outcome.failure.is_none() && outcome.status == FileStatus::Applied {
                    if let Some(steps) = outcome.applied_steps {
                        apply_steps_to_row(row, steps, wrap && !is_aac);
                    }
                    row.refresh_metadata();
                }
            }
            JobKind::ConstantGain => {
                if let Some(info) = &outcome.tag_info {
                    row.tag_info = Some(*info);
                }
                if outcome.failure.is_none() && outcome.status == FileStatus::Applied {
                    let steps = if is_aac {
                        result.uniform_steps.and(outcome.applied_steps)
                    } else {
                        result.uniform_steps
                    };
                    if let Some(steps) = steps {
                        apply_steps_to_row(row, steps, wrap && !is_aac);
                    }
                    row.refresh_metadata();
                }
            }
            JobKind::Undo => {
                if let Some(info) = &outcome.tag_info {
                    row.tag_info = Some(*info);
                }
                if outcome.failure.is_none() && outcome.status == FileStatus::Undone {
                    if let Some(steps) = outcome.applied_steps {
                        apply_steps_to_row(row, steps, false);
                    }
                    row.refresh_metadata();
                }
            }
            JobKind::DeleteTags => {
                if outcome.failure.is_none() && outcome.status == FileStatus::Deleted {
                    row.tag_info = None;
                    row.refresh_metadata();
                }
            }
        }
    }
    for record in log_records {
        state.record_log(
            record.kind,
            record.operation,
            Some(&record.path),
            record.code.as_deref(),
            record.detail.as_deref(),
        );
    }
    state.recompute_effective();
    let summary = result.summary;
    let line = if summary.cancelled > 0 && summary.processed == 0 && summary.errors == 0 {
        state.status_message = Some(tr(lang, "gui_cancelled").to_string());
        state.status_error = None;
        None
    } else {
        Some(format!(
            "{}: {} · {}: {} · {}: {}",
            tr(lang, "gui_summary_processed"),
            summary.processed,
            tr(lang, "gui_summary_warnings"),
            summary.warnings,
            tr(lang, "gui_summary_errors"),
            summary.errors
        ))
    };
    if let Some(line) = line {
        if summary.errors > 0 {
            state.status_error = Some(line);
            state.status_message = None;
        } else {
            state.status_message = Some(line);
            state.status_error = None;
        }
    }
    if !result.kind.is_analysis() {
        state.summary = Some(SummaryState {
            row_ids: result.outcomes.iter().map(|(id, _)| *id).collect(),
            result: Arc::clone(result),
        });
        state.dialog = DialogState::Summary;
    }
}

fn apply_peak_outcome(row: &mut FileRow, outcome: &UiOutcome) {
    if outcome.failure.is_some() {
        return;
    }
    let Some(peak) = outcome.track else {
        return;
    };
    row.track = Some(match row.track {
        Some(existing) if row.track_gain_known => TrackAnalysis {
            max_amplitude: peak.max_amplitude,
            min_global_gain: peak.min_global_gain,
            max_global_gain: peak.max_global_gain,
            ..existing
        },
        _ => peak,
    });
    if !row.track_gain_known {
        row.effective_track = None;
    }
}

pub(crate) fn row_status_from_outcome(outcome: &UiOutcome) -> RowStatus {
    if matches!(outcome.failure, Some(UiFailure::Cancelled)) {
        return RowStatus::Cancelled;
    }
    if outcome.failure.is_some() {
        return RowStatus::Error;
    }
    match outcome.status {
        FileStatus::Ok => RowStatus::Analyzed,
        FileStatus::Planned => RowStatus::Planned,
        FileStatus::Applied => RowStatus::Applied,
        FileStatus::Skipped => RowStatus::Skipped,
        FileStatus::Updated => RowStatus::Updated,
        FileStatus::Deleted => RowStatus::Deleted,
        FileStatus::Undone => RowStatus::Undone,
        FileStatus::Error => RowStatus::Error,
    }
}

pub(crate) fn render_warning(lang: Lang, warning: &OutcomeWarning) -> String {
    match warning {
        OutcomeWarning::ClipSkipped => tr(lang, "clip_skipped").to_string(),
        OutcomeWarning::ClipClamped {
            original_steps,
            clamped_steps,
        } => format!(
            "{} ({original_steps} -> {clamped_steps})",
            tr(lang, "clip_clamped")
        ),
        OutcomeWarning::ClipAllowed => tr(lang, "clip_allowed").to_string(),
        OutcomeWarning::GainRangeClamped {
            original_steps,
            clamped_steps,
        } => format!(
            "{} ({original_steps} -> {clamped_steps})",
            tr(lang, "gain_range_clamped")
        ),
        OutcomeWarning::AacUndoNotBitExact => tr(lang, "aac_undo_not_bit_exact").to_string(),
        OutcomeWarning::BackupCreated { path } => {
            format!("{}: {}", tr(lang, "backup"), path.display())
        }
    }
}

pub(crate) fn render_failure(lang: Lang, failure: &UiFailure) -> String {
    match failure {
        UiFailure::Engine(message) => message.clone(),
        UiFailure::ClipError => tr(lang, "clip_error").to_string(),
        UiFailure::NoUndo => tr(lang, "no_undo").to_string(),
        UiFailure::TagFormatNone => tr(lang, "gui_tag_format_none_invalid").to_string(),
        UiFailure::AlbumAnalysisFailed => tr(lang, "gui_album_failed").to_string(),
        UiFailure::AnalysisNeeded => tr(lang, "gui_analyze_needed").to_string(),
        UiFailure::Cancelled => tr(lang, "cancelled").to_string(),
        UiFailure::Drm => tr(lang, "error_drm").to_string(),
        UiFailure::Alac => tr(lang, "error_alac").to_string(),
        UiFailure::HeAac => tr(lang, "error_he_aac").to_string(),
        UiFailure::MultiAudio => tr(lang, "error_multi_audio").to_string(),
        UiFailure::NoSamples => tr(lang, "error_no_samples").to_string(),
        UiFailure::GainRange => tr(lang, "error_gain_range").to_string(),
        UiFailure::InvalidChannelGain => tr(lang, "error_invalid_channel_gain").to_string(),
        UiFailure::UnsupportedLayout => tr(lang, "error_unsupported_layout").to_string(),
        UiFailure::InvalidContainer => tr(lang, "error_invalid_container").to_string(),
        UiFailure::UnsupportedFormat => tr(lang, "error_unsupported_format").to_string(),
        UiFailure::NoValidFrames => tr(lang, "error_no_valid_frames").to_string(),
        UiFailure::TruncatedFrame => tr(lang, "error_truncated_frame").to_string(),
    }
}

/// Lanza la fase de validación y lectura de etiquetas sobre un estado de
/// importación ya creado.
fn launch_import_paths(state: &mut AppState, paths: Vec<PathBuf>) -> Task<Message> {
    let existing_keys: BTreeSet<String> = state.rows.iter().map(|row| row.key.clone()).collect();
    let Some(import) = state.import.as_mut() else {
        return Task::none();
    };
    import.progress = ImportProgress::Adding {
        done: 0,
        total: paths.len(),
    };
    let job = workers::ImportJob::new(paths, existing_keys, import.cancel.clone());
    workers::import_paths_task(job)
}

fn start_paths_import(
    state: &mut AppState,
    paths: Vec<PathBuf>,
    source: ImportSource,
) -> Task<Message> {
    if state.is_busy() {
        return Task::none();
    }
    state.import = Some(new_import_state(
        ImportProgress::Adding {
            done: 0,
            total: paths.len(),
        },
        source,
    ));
    launch_import_paths(state, paths)
}

fn start_folder_scan(state: &mut AppState, root: PathBuf) -> Task<Message> {
    if state.is_busy() {
        return Task::none();
    }
    let import_state = new_import_state(
        ImportProgress::Scanning { found: 0 },
        ImportSource::Folder {
            found: 0,
            skipped: Vec::new(),
        },
    );
    let cancel = import_state.cancel.clone();
    state.import = Some(import_state);
    workers::scan_folder_task(root, cancel)
}

fn start_legacy_import(state: &mut AppState, path: PathBuf) -> Task<Message> {
    if let Some((code, key)) = legacy_import_block(state) {
        let lang = state.lang();
        let message = tr(lang, key).to_string();
        state.status_error = Some(message.clone());
        state.record_log(
            LogKind::Error,
            "legacy_analysis_import",
            Some(&path),
            Some(code),
            Some(&message),
        );
        return Task::none();
    }
    let import_state = new_import_state(
        ImportProgress::Legacy {
            done: 0,
            total: None,
        },
        ImportSource::Legacy {
            analysis_path: path.clone(),
            pending: BTreeMap::new(),
            order: Vec::new(),
            skipped: 0,
            warnings: 0,
            album_accepted: false,
            imported: 0,
        },
    );
    let cancel = import_state.cancel.clone();
    state.import = Some(import_state);
    workers::load_legacy_analysis_task(path, cancel)
}

fn apply_legacy_track(row: &mut FileRow, entry: &LegacyImportedTrack) {
    row.track = Some(entry.track);
    row.track_gain_known = true;
    row.album = entry.album;
    row.effective_track = None;
    row.effective_album = None;
    if let Some(stream) = entry.track.stream {
        row.stream = Some(stream);
        row.format = Some(stream.format);
    }
    row.status = RowStatus::Analyzed;
    row.legacy_imported = true;
    row.applied_steps = None;
    row.progress = None;
    row.warnings.clear();
    row.error = None;
}

fn finish_import_cancelled(state: &mut AppState) {
    let Some(import) = state.import.take() else {
        return;
    };
    if !import.added_ids.is_empty() {
        let removed: BTreeSet<u64> = import.added_ids.iter().copied().collect();
        state.rows.retain(|row| !removed.contains(&row.id));
        state.selected.retain(|id| !removed.contains(id));
        state.prune_manual_groups(&removed);
    }
    let lang = state.lang();
    let counts = match import.progress {
        ImportProgress::Adding { done, total } | ImportProgress::ReadingTags { done, total } => {
            Some((done, total))
        }
        ImportProgress::Legacy { done, total } => total.map(|total| (done, total)),
        ImportProgress::Scanning { .. } => None,
    };
    let message = match counts {
        Some((done, total)) => format!("{}: {done}/{total}", tr(lang, "gui_import_cancelled")),
        None => tr(lang, "gui_import_cancelled").to_string(),
    };
    state.status_message = Some(message);
    state.status_error = None;
}

fn finish_import(state: &mut AppState) {
    let Some(import) = state.import.take() else {
        return;
    };
    let lang = state.lang();
    let added = import.added_ids.len();
    match import.source {
        ImportSource::Files => {
            if let Some(first) = import.rejected.first() {
                state.status_error = Some(format!(
                    "{}: {}",
                    tr(lang, "gui_unsupported_file"),
                    first.display()
                ));
            } else if added > 0 {
                state.status_error = None;
            }
        }
        ImportSource::Folder { found, skipped } => {
            let mut parts = Vec::new();
            if found == 0 {
                parts.push(tr(lang, "gui_folder_no_audio").to_string());
            } else {
                parts.push(format!("{}: {}", tr(lang, "gui_folder_added"), added));
            }
            if !skipped.is_empty() {
                parts.push(format_skipped_folders(lang, &skipped));
            }
            if let Some(first) = import.rejected.first() {
                parts.push(format!(
                    "{}: {}",
                    tr(lang, "gui_unsupported_file"),
                    first.display()
                ));
            }
            let summary = parts.join(" · ");
            let has_warnings = !skipped.is_empty() || !import.rejected.is_empty();
            if added == 0 && has_warnings {
                state.status_error = Some(summary);
                state.status_message = None;
            } else {
                state.status_message = Some(summary);
                state.status_error = None;
            }
        }
        ImportSource::Playlist {
            path,
            entries,
            parser_skipped,
            warnings,
        } => {
            let skipped = parser_skipped + entries.saturating_sub(added);
            let summary = format!(
                "{}: {} — {}: {} · {}: {} · {}: {}",
                tr(lang, "gui_playlist_imported"),
                path.display(),
                tr(lang, "gui_playlist_added"),
                added,
                tr(lang, "gui_playlist_skipped"),
                skipped,
                tr(lang, "gui_summary_warnings"),
                warnings
            );
            if added == 0 && (skipped > 0 || warnings > 0) {
                state.status_error = Some(summary);
                state.status_message = None;
            } else {
                state.status_message = Some(summary);
                state.status_error = None;
            }
        }
        ImportSource::Legacy {
            analysis_path,
            pending: _,
            order,
            skipped,
            warnings,
            album_accepted,
            imported,
        } => {
            state.recompute_effective();
            if state.selected.is_empty() {
                if let Some(id) = order.iter().find_map(|key| {
                    state
                        .rows
                        .iter()
                        .find(|row| row.key == *key)
                        .map(|row| row.id)
                }) {
                    state.selected.insert(id);
                }
            }
            let mut summary = format!(
                "{}: {} — {}: {} · {}: {} · {}: {}",
                tr(lang, "gui_legacy_imported"),
                analysis_path.display(),
                tr(lang, "gui_legacy_import_imported"),
                imported,
                tr(lang, "gui_playlist_skipped"),
                skipped,
                tr(lang, "gui_summary_warnings"),
                warnings
            );
            if imported > 0 {
                summary.push_str(" · ");
                summary.push_str(if album_accepted {
                    tr(lang, "gui_legacy_album_accepted")
                } else {
                    tr(lang, "gui_legacy_album_rejected")
                });
            }
            if imported == 0 && (skipped > 0 || warnings > 0) {
                state.status_error = Some(summary);
                state.status_message = None;
            } else {
                state.status_message = Some(summary);
                state.status_error = None;
            }
            let detail = format!(
                "imported={imported} skipped={skipped} warnings={warnings} album={album_accepted}"
            );
            state.record_log(
                LogKind::Analysis,
                "legacy_analysis_import",
                Some(&analysis_path),
                Some(if imported == 0 { "no_entries" } else { "ok" }),
                Some(&detail),
            );
        }
    }
}

fn apply_import_event(state: &mut AppState, event: ImportEvent) -> Task<Message> {
    match event {
        ImportEvent::Progress(progress) => {
            if let Some(import) = state.import.as_mut() {
                if !import.cancelling {
                    import.progress = progress;
                }
            }
        }
        ImportEvent::Rows { rows, rejected } => {
            let Some(import) = state.import.as_mut() else {
                return Task::none();
            };
            if import.cancelling {
                return Task::none();
            }
            import.rejected.extend(rejected);
            if rows.is_empty() {
                return Task::none();
            }
            if import.added_ids.is_empty() {
                if let Some(first) = rows.first() {
                    if let Some(parent) = first.path.parent() {
                        state.settings.last_files_dir = Some(parent.to_string_lossy().into_owned());
                    }
                }
            }
            for row in rows {
                let id = state.next_id;
                state.next_id += 1;
                let mut file_row = FileRow::from_import(id, row);
                if let ImportSource::Legacy {
                    pending, imported, ..
                } = &mut import.source
                {
                    if let Some(entry) = pending.remove(&file_row.key) {
                        apply_legacy_track(&mut file_row, &entry);
                        *imported += 1;
                    }
                }
                state.rows.push(file_row);
                import.added_ids.push(id);
                import.pending_metadata_ids.push_back(id);
            }
        }
        ImportEvent::Metadata { updates } => {
            let mut tags = Vec::with_capacity(updates.len());
            let mut formats = Vec::with_capacity(updates.len());
            {
                let Some(import) = state.import.as_mut() else {
                    return Task::none();
                };
                if import.cancelling {
                    return Task::none();
                }
                for update in updates {
                    let Some(id) = import.pending_metadata_ids.pop_front() else {
                        break;
                    };
                    tags.push((id, update.tags));
                    formats.push((id, update.format));
                }
            }
            state.apply_tag_updates(tags);
            state.apply_format_updates(formats);
        }
        ImportEvent::Finished { cancelled } => {
            let should_cancel = cancelled
                || state
                    .import
                    .as_ref()
                    .is_some_and(|import| import.cancelling || import.cancel.is_cancelled());
            if should_cancel {
                finish_import_cancelled(state);
            } else {
                finish_import(state);
            }
        }
    }
    Task::none()
}

fn folder_chosen(
    state: &mut AppState,
    files: Vec<PathBuf>,
    skipped: Vec<FolderScanIssue>,
) -> Task<Message> {
    for issue in &skipped {
        state.record_log(
            LogKind::Error,
            "folder_scan",
            Some(&issue.path),
            Some("folder_unreadable"),
            Some(&issue.error),
        );
    }
    let scanning = state.import_is_scanning();
    if state.import.is_some() {
        let cancelled = state
            .import
            .as_ref()
            .is_some_and(|import| import.cancelling || import.cancel.is_cancelled());
        if cancelled || !scanning {
            return Task::none();
        }
        if let Some(import) = state.import.as_mut() {
            import.source = ImportSource::Folder {
                found: files.len(),
                skipped,
            };
        }
        return launch_import_paths(state, files);
    }
    if state.is_busy() {
        return Task::none();
    }
    let found = files.len();
    state.import = Some(new_import_state(
        ImportProgress::Adding {
            done: 0,
            total: files.len(),
        },
        ImportSource::Folder { found, skipped },
    ));
    launch_import_paths(state, files)
}

fn format_skipped_folders(lang: Lang, skipped: &[FolderScanIssue]) -> String {
    const MAX_VISIBLE: usize = 3;
    let visible = skipped
        .iter()
        .take(MAX_VISIBLE)
        .map(|issue| format!("{} ({})", issue.path.display(), issue.error))
        .collect::<Vec<_>>()
        .join(" · ");
    let suffix = if skipped.len() > MAX_VISIBLE {
        " …"
    } else {
        ""
    };
    format!(
        "{}: {} — {visible}{suffix}",
        tr(lang, "gui_folder_skipped"),
        skipped.len()
    )
}

fn apply_settings_message(state: &mut AppState, message: SettingsMessage) {
    match message {
        SettingsMessage::Theme(choice) => state.settings.theme = choice,
        SettingsMessage::Language(choice) => state.settings.language = choice,
        SettingsMessage::Jobs(value) => {
            state.jobs_input = value;
            let lang = state.lang();
            let max_jobs = state.logical_processors;
            let parsed = state.jobs_input.trim().parse::<usize>();
            match parsed {
                Ok(jobs) if (1..=max_jobs).contains(&jobs) => {
                    state.settings.jobs = jobs;
                    state.jobs_error = None;
                }
                _ => {
                    state.jobs_error = Some(format!(
                        "{} {max_jobs}",
                        tr(lang, "gui_settings_jobs_invalid")
                    ));
                }
            }
        }
        SettingsMessage::UseRecommendedJobs => {
            state.settings.jobs = state.recommended_jobs;
            state.jobs_input = state.recommended_jobs.to_string();
            state.jobs_error = None;
        }
        SettingsMessage::ClipPolicy(policy) => state.settings.clip_policy = policy,
        SettingsMessage::TagFormat(format) => state.settings.tag_format = format,
        SettingsMessage::Backup(value) => state.settings.backup = value,
        SettingsMessage::BackupAac(value) => state.settings.backup_aac = value,
        SettingsMessage::PreserveTimestamps(value) => state.settings.preserve_timestamps = value,
        SettingsMessage::Wrap(value) => state.settings.wrap = value,
        SettingsMessage::Reckless(value) => state.settings.reckless = value,
        SettingsMessage::LogsEnabled(value) => state.settings.logs_enabled = value,
    }
}

fn path_key(path: &Path) -> String {
    workers::path_key(path)
}

fn status_rank(status: RowStatus) -> u8 {
    match status {
        RowStatus::Queued => 0,
        RowStatus::Analyzing => 1,
        RowStatus::Analyzed => 2,
        RowStatus::Planned => 3,
        RowStatus::Applied => 4,
        RowStatus::Skipped => 5,
        RowStatus::Updated => 6,
        RowStatus::Deleted => 7,
        RowStatus::Undone => 8,
        RowStatus::Error => 9,
        RowStatus::Cancelled => 10,
    }
}

fn compare_opt_f64(left: Option<f64>, right: Option<f64>) -> Ordering {
    match (left, right) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_rows(left: &FileRow, right: &FileRow, column: SortColumn) -> Ordering {
    match column {
        SortColumn::File => left
            .display_name()
            .to_lowercase()
            .cmp(&right.display_name().to_lowercase())
            .then_with(|| left.path.cmp(&right.path)),
        SortColumn::Status => status_rank(left.status).cmp(&status_rank(right.status)),
        SortColumn::TrackGain => compare_opt_f64(
            left.effective_track.map(|gain| gain.gain_db),
            right.effective_track.map(|gain| gain.gain_db),
        ),
        SortColumn::TrackPeak => compare_opt_f64(
            left.track.map(|track| track.max_amplitude),
            right.track.map(|track| track.max_amplitude),
        ),
        SortColumn::AlbumGain => compare_opt_f64(
            left.effective_album.map(|gain| gain.gain_db),
            right.effective_album.map(|gain| gain.gain_db),
        ),
        SortColumn::AlbumPeak => compare_opt_f64(
            left.album.map(|album| album.max_peak),
            right.album.map(|album| album.max_peak),
        ),
        SortColumn::Loudness => compare_opt_f64(
            left.track
                .and_then(|track| track.loudness.and_then(|metrics| metrics.integrated_lufs)),
            right
                .track
                .and_then(|track| track.loudness.and_then(|metrics| metrics.integrated_lufs)),
        ),
        SortColumn::Lra => compare_opt_f64(
            left.track
                .and_then(|track| track.loudness.and_then(|metrics| metrics.loudness_range_lu)),
            right
                .track
                .and_then(|track| track.loudness.and_then(|metrics| metrics.loudness_range_lu)),
        ),
        SortColumn::TruePeak => compare_opt_f64(
            left.track.and_then(|track| {
                track
                    .loudness
                    .map(|metrics| metrics.true_peak_db.unwrap_or(metrics.true_peak))
            }),
            right.track.and_then(|track| {
                track
                    .loudness
                    .map(|metrics| metrics.true_peak_db.unwrap_or(metrics.true_peak))
            }),
        ),
        SortColumn::Clip => left.would_clip().cmp(&right.would_clip()),
    }
}

/// Tema de la aplicación para Iced.
#[must_use]
pub fn theme(state: &AppState) -> Theme {
    state.theme()
}

/// Suscripciones de teclado y ventana.
pub fn subscription(_state: &AppState) -> Subscription<Message> {
    let keys = iced::keyboard::on_key_press(|key, modifiers| {
        use iced::keyboard::{Key, key::Named};
        match key {
            Key::Named(Named::Escape) => Some(Message::CloseDialog),
            Key::Named(Named::Delete) => Some(Message::RemoveSelected),
            Key::Character(character) if modifiers.control() => {
                let value = character.as_ref();
                if value.eq_ignore_ascii_case("o") {
                    if modifiers.shift() {
                        Some(Message::AddFolderPressed)
                    } else {
                        Some(Message::AddFilesPressed)
                    }
                } else if value == "," {
                    Some(Message::OpenSettings)
                } else if value.eq_ignore_ascii_case("t") {
                    Some(Message::AnalyzeTrack)
                } else if value.eq_ignore_ascii_case("u") {
                    Some(Message::AnalyzeAlbum)
                } else if value.eq_ignore_ascii_case("g") {
                    Some(Message::ApplyTrack)
                } else if value.eq_ignore_ascii_case("b") {
                    Some(Message::ApplyAlbum)
                } else if value.eq_ignore_ascii_case("x") {
                    Some(Message::MaxNoClipTrack)
                } else if value.eq_ignore_ascii_case("l") {
                    Some(Message::MaxNoClipAlbum)
                } else if value.eq_ignore_ascii_case("z") {
                    Some(Message::Undo)
                } else {
                    None
                }
            }
            _ => None,
        }
    });
    let window_events = iced::event::listen_with(|event, _status, _window| match event {
        iced::Event::Window(window_event) => match window_event {
            iced::window::Event::Resized(size) => Some(Message::WindowResized(size)),
            iced::window::Event::Moved(point) => Some(Message::WindowMoved(point)),
            iced::window::Event::FileHovered(_) => Some(Message::DragHovered(true)),
            iced::window::Event::FilesHoveredLeft => Some(Message::DragHovered(false)),
            iced::window::Event::FileDropped(path) => Some(Message::FileDropped(path)),
            _ => None,
        },
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            Some(Message::PointerMoved(position))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::PointerReleased)
        }
        _ => None,
    });
    Subscription::batch([keys, window_events])
}

/// Vista principal de la aplicación, resuelta en el módulo de interfaz.
pub use crate::ui::view;

fn build_error_details(state: &AppState) -> String {
    let lang = state.lang();
    let Some(summary) = &state.summary else {
        return String::new();
    };
    let mut lines = vec![format!(
        "{}: {}",
        tr(lang, "gui_error_details_title"),
        action_label(lang, summary.result.kind)
    )];
    for (row_id, outcome) in &summary.result.outcomes {
        let Some(failure) = &outcome.failure else {
            continue;
        };
        let path = state.rows.iter().find(|row| row.id == *row_id).map_or_else(
            || format!("#{row_id}"),
            |row| row.path.display().to_string(),
        );
        lines.push(format!("{path}: {}", render_failure(lang, failure)));
    }
    lines.join("\n")
}

fn action_label(lang: Lang, kind: JobKind) -> &'static str {
    match kind {
        JobKind::ApplyTrack => tr(lang, "gui_apply_track"),
        JobKind::ApplyAlbum => tr(lang, "gui_apply_album"),
        JobKind::ConstantGain => tr(lang, "gui_constant_gain"),
        JobKind::Undo => tr(lang, "gui_undo"),
        JobKind::DeleteTags => tr(lang, "gui_delete_tags"),
        JobKind::AnalyzeTrack => tr(lang, "gui_analyze_track"),
        JobKind::AnalyzeAlbum => tr(lang, "gui_analyze_album"),
        JobKind::AnalyzePeak => tr(lang, "gui_analyze_peak"),
    }
}

/// Límites de ancho de una columna de la tabla.
pub(crate) fn column_width_bounds(key: &str) -> (f32, f32) {
    if key == "file" {
        (200.0, 900.0)
    } else {
        (60.0, 600.0)
    }
}

/// Ancho efectivo de una columna, aplicando límites y valor por defecto.
pub(crate) fn column_width_value(state: &AppState, key: &str, default: f32) -> f32 {
    let (min, max) = column_width_bounds(key);
    state
        .settings
        .column_widths
        .get(key)
        .copied()
        .map_or(default, |width| width.clamp(min, max))
}

/// Ancho configurado de la columna de archivo, antes del ajuste automático al
/// ancho de la ventana.
pub(crate) fn file_column_width_value(state: &AppState) -> f32 {
    state
        .settings
        .column_widths
        .get("file")
        .copied()
        .map_or(240.0, |width| width.clamp(200.0, 900.0))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mp3gain_core::ProgressStage;

    use super::*;

    fn test_state() -> (tempfile::TempDir, AppState) {
        test_state_with_detected(8)
    }

    fn test_state_with_detected(detected: usize) -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().expect("tempdir");
        let detected = detected.max(1);
        let settings = Settings {
            jobs: recommended_jobs_for(detected),
            ..Settings::default()
        };
        let mut state = AppState::new_with_logical_processors(settings, None, detected);
        state.settings_path = Some(dir.path().join("settings.json"));
        state.log_path = Some(dir.path().join("logs").join("gui.jsonl"));
        (dir, state)
    }

    fn send(state: &mut AppState, message: Message) {
        let _ = update(state, message);
    }

    fn fixture_path(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus")
            .join(relative)
    }

    fn noop_emitter() -> workers::JobEmitter {
        Arc::new(|_| {})
    }

    fn copy_fixture(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::copy(fixture_path("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        path
    }

    fn copy_named_fixture(dir: &Path, relative: &str, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::copy(fixture_path(relative), &path).expect("copy fixture");
        path
    }

    fn copy_aac_fixture(dir: &Path, name: &str) -> PathBuf {
        copy_named_fixture(dir, "aac/aac_stereo_44100_lc_128k.m4a", name)
    }

    fn finish_analysis(state: &mut AppState, kind: JobKind) {
        let job = build_analysis_job(state, kind).expect("analysis job");
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(state, Message::JobEvent(JobEvent::Finished { result }));
    }

    /// Ejecuta de forma síncrona la importación activa sobre `paths` y
    /// devuelve los eventos generados.
    fn collect_import_events(state: &mut AppState, paths: Vec<PathBuf>) -> Vec<ImportEvent> {
        let existing_keys = state.rows.iter().map(|row| row.key.clone()).collect();
        let cancel = state
            .import
            .as_ref()
            .map_or_else(CancelToken::new, |import| import.cancel.clone());
        let job = workers::ImportJob::new(paths, existing_keys, cancel);
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emit: workers::ImportEmitter = Arc::new(move |event| {
            sink.lock().expect("lock").push(event);
        });
        workers::run_import_job(&job, &emit);
        events.lock().expect("lock").clone()
    }

    /// Ejecuta de forma síncrona la importación activa sobre `paths` y envía
    /// sus eventos al estado como haría Iced.
    fn drive_import(state: &mut AppState, paths: Vec<PathBuf>) {
        let recorded = collect_import_events(state, paths);
        for event in recorded {
            send(state, Message::ImportEvent(event));
        }
    }

    #[test]
    fn settings_dialog_can_cancel_and_restore() {
        let (_dir, mut state) = test_state();
        let original = state.settings.clone();
        send(&mut state, Message::OpenSettings);
        assert_eq!(state.dialog, DialogState::Settings);
        send(
            &mut state,
            Message::Settings(SettingsMessage::Theme(ThemeChoice::Dark)),
        );
        assert_eq!(state.settings.theme, ThemeChoice::Dark);
        send(&mut state, Message::CancelSettings);
        assert_eq!(state.dialog, DialogState::None);
        assert_eq!(state.settings, original);
    }

    #[test]
    fn target_volume_updates_and_rejects_out_of_range() {
        let (_dir, mut state) = test_state();
        send(&mut state, Message::TargetVolumeChanged("95".to_string()));
        assert_eq!(state.target_volume.db(), 95.0);
        assert!(state.target_volume_error.is_none());
        send(&mut state, Message::TargetVolumeChanged("200".to_string()));
        assert_eq!(state.target_volume.db(), 95.0);
        assert!(state.target_volume_error.is_some());
        send(&mut state, Message::ResetTargetVolume);
        assert_eq!(state.target_volume.db(), 89.0);
        assert!(state.target_volume_error.is_none());
        assert_eq!(state.target_volume_input, "89.0");
    }

    #[test]
    fn saves_settings_to_configured_path() {
        let (_dir, mut state) = test_state();
        let path = state.settings_path.clone().expect("path");
        send(&mut state, Message::Settings(SettingsMessage::Backup(true)));
        send(&mut state, Message::OpenSettings);
        send(
            &mut state,
            Message::Settings(SettingsMessage::Theme(ThemeChoice::Light)),
        );
        send(&mut state, Message::SaveSettings);
        assert_eq!(state.dialog, DialogState::None);
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.theme, ThemeChoice::Light);
        assert!(loaded.settings.backup);
    }

    #[test]
    fn theme_and_language_resolve_from_settings() {
        let (_dir, mut state) = test_state();
        state.settings.theme = ThemeChoice::Dark;
        state.settings.language = LanguageChoice::Es;
        assert_eq!(state.lang(), Lang::Es);
        assert!(state.theme().extended_palette().is_dark);
        state.settings.theme = ThemeChoice::Light;
        assert!(!state.theme().extended_palette().is_dark);
    }

    #[test]
    fn add_paths_filters_dedupes_and_accepts_unicode() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = files.path().join("Canción ñandú 日本語.MP3");
        std::fs::write(&mp3, b"x").expect("mp3");
        let txt = files.path().join("note.txt");
        std::fs::write(&txt, b"x").expect("txt");
        let missing = files.path().join("missing.mp3");
        let (_dir, mut state) = test_state();

        let (added, rejected) = state.add_paths(&[mp3.clone(), mp3.clone(), txt.clone(), missing]);
        assert_eq!(added.len(), 1);
        assert_eq!(rejected.len(), 2);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].path, mp3);

        let (added_again, rejected_again) = state.add_paths(&[mp3]);
        assert!(added_again.is_empty());
        assert!(rejected_again.is_empty());
        assert_eq!(state.rows.len(), 1);
    }

    #[test]
    fn selection_and_target_semantics_work() {
        let files = tempfile::tempdir().expect("files");
        let first = files.path().join("a.mp3");
        let second = files.path().join("b.mp3");
        std::fs::write(&first, b"x").expect("a");
        std::fs::write(&second, b"x").expect("b");
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(&[first, second]);
        assert_eq!(added.len(), 2);

        state.select_none();
        assert_eq!(state.target_row_ids(), added);
        state.toggle_row(added[0]);
        assert_eq!(state.target_row_ids(), vec![added[0]]);
        state.select_all();
        assert_eq!(state.target_row_ids(), added);
        state.toggle_row(added[0]);
        state.remove_selected();
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].id, added[0]);
        assert!(state.selected.is_empty());
    }

    #[test]
    fn sorting_orders_rows_and_toggles_direction() {
        let files = tempfile::tempdir().expect("files");
        let first = files.path().join("b.mp3");
        let second = files.path().join("a.mp3");
        std::fs::write(&first, b"x").expect("b");
        std::fs::write(&second, b"x").expect("a");
        let (_dir, mut state) = test_state();
        state.add_paths(&[first, second]);
        state.toggle_sort(SortColumn::File);
        let order = state.rows_in_display_order();
        assert_eq!(state.rows[order[0]].display_name(), "a.mp3");
        state.toggle_sort(SortColumn::File);
        let order = state.rows_in_display_order();
        assert_eq!(state.rows[order[0]].display_name(), "b.mp3");
    }

    #[test]
    fn folder_groups_keep_folder_order_and_sort_rows_inside() {
        let files = tempfile::tempdir().expect("files");
        std::fs::create_dir_all(files.path().join("album_b")).expect("album b");
        std::fs::create_dir_all(files.path().join("album_a")).expect("album a");
        let first = files.path().join("album_b/zeta.mp3");
        let second = files.path().join("album_a/beta.mp3");
        let third = files.path().join("album_b/alpha.mp3");
        let fourth = files.path().join("album_a/omega.mp3");
        for path in [&first, &second, &third, &fourth] {
            std::fs::write(path, b"x").expect("write");
        }
        let (_dir, mut state) = test_state();
        state.add_paths(&[first, second, third, fourth]);

        let groups = state.rows_grouped_by_folder();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].folder, files.path().join("album_b"));
        assert_eq!(groups[1].folder, files.path().join("album_a"));
        let names_b: Vec<String> = groups[0]
            .rows
            .iter()
            .map(|&index| state.rows[index].display_name())
            .collect();
        assert_eq!(
            names_b,
            vec!["zeta.mp3".to_string(), "alpha.mp3".to_string()]
        );

        state.toggle_sort(SortColumn::File);
        let groups = state.rows_grouped_by_folder();
        assert_eq!(groups.len(), 2);
        let ascending_b: Vec<String> = groups[0]
            .rows
            .iter()
            .map(|&index| state.rows[index].display_name())
            .collect();
        assert_eq!(
            ascending_b,
            vec!["alpha.mp3".to_string(), "zeta.mp3".to_string()]
        );
        let ascending_a: Vec<String> = groups[1]
            .rows
            .iter()
            .map(|&index| state.rows[index].display_name())
            .collect();
        assert_eq!(
            ascending_a,
            vec!["beta.mp3".to_string(), "omega.mp3".to_string()]
        );

        state.toggle_sort(SortColumn::File);
        let groups = state.rows_grouped_by_folder();
        let descending_b: Vec<String> = groups[0]
            .rows
            .iter()
            .map(|&index| state.rows[index].display_name())
            .collect();
        assert_eq!(
            descending_b,
            vec!["zeta.mp3".to_string(), "alpha.mp3".to_string()]
        );
        let _element = view(&state);
    }

    #[test]
    fn folder_selection_toggles_all_rows_in_folder() {
        let files = tempfile::tempdir().expect("files");
        std::fs::create_dir_all(files.path().join("a")).expect("a");
        std::fs::create_dir_all(files.path().join("b")).expect("b");
        let first = files.path().join("a/one.mp3");
        let second = files.path().join("a/two.mp3");
        let third = files.path().join("b/three.mp3");
        for path in [&first, &second, &third] {
            std::fs::write(path, b"x").expect("write");
        }
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(&[first, second, third]);
        let folder_a = files.path().join("a");
        let folder_b = files.path().join("b");

        assert!(!state.folder_all_selected(&folder_a));
        send(&mut state, Message::ToggleFolder(folder_a.clone()));
        assert!(state.folder_all_selected(&folder_a));
        assert!(!state.folder_all_selected(&folder_b));
        assert!(state.selected.contains(&added[0]));
        assert!(state.selected.contains(&added[1]));
        assert!(!state.selected.contains(&added[2]));

        send(&mut state, Message::ToggleFolder(folder_a.clone()));
        assert!(state.selected.is_empty());

        state.toggle_row(added[0]);
        assert!(!state.folder_all_selected(&folder_a));
        send(&mut state, Message::ToggleFolder(folder_a.clone()));
        assert!(state.folder_all_selected(&folder_a));
        assert_eq!(state.selected.len(), 2);

        send(&mut state, Message::ToggleFolder(folder_b));
        assert_eq!(state.selected.len(), 3);
        let _element = view(&state);
    }

    #[test]
    fn tag_updates_populate_rows_and_view_builds() {
        let files = tempfile::tempdir().expect("files");
        let path = files.path().join("a.mp3");
        std::fs::write(&path, b"x").expect("mp3");
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(&[path]);
        let info = ReplayGainInfo {
            have_track_gain: true,
            track_gain: -3.0,
            ..ReplayGainInfo::default()
        };
        state.apply_tag_updates(vec![(added[0], Some(info))]);
        assert!(state.rows[0].tag_info.is_some());
        state.toggle_row(added[0]);
        let _element = view(&state);
    }

    #[test]
    fn track_analysis_populates_rows_and_blocks_concurrent_jobs() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(&[path]);
        let job = build_analysis_job(&mut state, JobKind::AnalyzeTrack).expect("job");
        assert!(state.is_busy());
        assert_eq!(state.rows[0].status, RowStatus::Queued);
        assert!(build_analysis_job(&mut state, JobKind::AnalyzeTrack).is_none());
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        assert!(!state.is_busy());
        let row = &state.rows[0];
        assert_eq!(row.id, added[0]);
        assert_eq!(row.status, RowStatus::Analyzed);
        assert!(row.track.is_some());
        assert!(row.track_gain_known);
        assert!(row.effective_track.is_some());
        assert!(row.album.is_none());
        assert!(row.error.is_none());
        assert!(state.status_message.is_some());
    }

    #[test]
    fn job_tick_updates_rows_and_cancel_aborts_analysis() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(&[path]);
        let job = build_analysis_job(&mut state, JobKind::AnalyzeTrack).expect("job");
        let progress = Progress {
            stage: ProgressStage::Decode,
            done: 50,
            total: Some(100),
            frames: 1,
        };
        job.progress.record(added[0], progress);
        send(&mut state, Message::JobTick);
        assert_eq!(state.rows[0].status, RowStatus::Analyzing);
        assert_eq!(state.rows[0].progress, Some(progress));
        assert_eq!(state.global_progress(), Some(0.5));
        {
            let _element = view(&state);
        }
        send(&mut state, Message::CancelJob);
        assert!(
            state
                .active_job
                .as_ref()
                .expect("active job")
                .cancel
                .is_cancelled()
        );
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        assert!(!state.is_busy());
        assert_eq!(state.rows[0].status, RowStatus::Cancelled);
        assert!(state.rows[0].track.is_none());
        assert!(state.rows[0].progress.is_none());
        assert_eq!(
            state.status_message.as_deref(),
            Some(tr(state.lang(), "gui_cancelled"))
        );
    }

    #[test]
    fn target_volume_recalculates_effective_without_reanalysis() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let raw = state.rows[0].track.expect("track").gain_db;
        let base_steps = state.rows[0].effective_track.expect("effective").gain_steps;
        send(&mut state, Message::TargetVolumeChanged("95.0".to_string()));
        let effective = state.rows[0].effective_track.expect("effective");
        assert!((effective.gain_db - (raw + 6.0)).abs() < 1e-9);
        assert_eq!(effective.gain_steps, base_steps + 4);
        assert!(state.rows[0].track.is_some());
    }

    #[test]
    fn clear_analysis_resets_rows_to_queued() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        assert_eq!(state.rows[0].status, RowStatus::Analyzed);
        send(&mut state, Message::ClearAnalysis);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Queued);
        assert!(row.track.is_none());
        assert!(row.effective_track.is_none());
        assert!(!row.track_gain_known);
        assert!(row.warnings.is_empty());
    }

    #[test]
    fn album_job_groups_rows_by_folder_or_single_album() {
        let files = tempfile::tempdir().expect("files");
        std::fs::create_dir(files.path().join("album_a")).expect("dir a");
        std::fs::create_dir(files.path().join("album_b")).expect("dir b");
        let first = files.path().join("album_a/one.mp3");
        let second = files.path().join("album_a/two.mp3");
        let third = files.path().join("album_b/three.mp3");
        for path in [&first, &second, &third] {
            std::fs::write(path, b"x").expect("write");
        }
        let (_dir, mut state) = test_state();
        state.add_paths(&[first, second, third]);
        let job = build_analysis_job(&mut state, JobKind::AnalyzeAlbum).expect("per folder");
        assert_eq!(job.groups.len(), 2);
        let sizes: Vec<usize> = job.groups.iter().map(|group| group.rows.len()).collect();
        assert_eq!(sizes, vec![2, 1]);
        send(&mut state, Message::CancelJob);
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        assert!(
            state
                .rows
                .iter()
                .all(|row| row.status == RowStatus::Cancelled)
        );

        state.album_grouping = AlbumGrouping::SingleAlbum;
        let single = build_analysis_job(&mut state, JobKind::AnalyzeAlbum).expect("single");
        assert_eq!(single.groups.len(), 1);
        assert_eq!(single.groups[0].rows.len(), 3);
        send(&mut state, Message::CancelJob);
        let result = workers::run_analysis_job(&single, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
    }

    #[test]
    fn album_analysis_sets_album_and_track_values() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Analyzed);
        assert!(row.track.is_some());
        assert!(row.album.is_some());
        assert!(row.track_gain_known);
        assert!(row.effective_track.is_some());
        assert!(row.effective_album.is_some());
    }

    #[test]
    fn peak_analysis_keeps_previous_gain_and_does_not_fake_one() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzePeak);
        assert_eq!(state.rows[0].status, RowStatus::Analyzed);
        assert!(state.rows[0].track.is_some());
        assert!(!state.rows[0].track_gain_known);
        assert!(state.rows[0].effective_track.is_none());
        assert!(!state.rows[0].would_clip());

        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let raw_gain = state.rows[0].track.expect("track").gain_db;
        let base_steps = state.rows[0].effective_track.expect("effective").gain_steps;
        finish_analysis(&mut state, JobKind::AnalyzePeak);
        let row = &state.rows[0];
        assert!(row.track_gain_known);
        assert!((row.track.expect("track").gain_db - raw_gain).abs() < 1e-12);
        assert_eq!(
            row.effective_track.expect("effective").gain_steps,
            base_steps
        );
    }

    #[test]
    fn changing_album_grouping_clears_album_results() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        assert!(state.rows[0].album.is_some());
        send(
            &mut state,
            Message::AlbumGroupingChanged(AlbumGrouping::SingleAlbum),
        );
        assert_eq!(state.album_grouping, AlbumGrouping::SingleAlbum);
        assert!(state.rows[0].album.is_none());
        assert!(state.rows[0].effective_album.is_none());
        assert!(state.rows[0].track.is_some());
    }

    fn execute_preview_sync(state: &mut AppState, policy: ClipPolicy) {
        let preview = state.preview.take().expect("preview");
        let (job, options) = build_mutation_plan(state, &preview, policy);
        let kind = job.kind();
        let row_ids = job.row_ids();
        let cancel = options.cancel.clone();
        let progress = options.progress.clone();
        state.active_job = Some(ActiveJob {
            kind,
            cancel,
            row_ids,
            progress,
        });
        state.dialog = DialogState::None;
        let result = workers::run_mutation_job(&job, &options, &noop_emitter());
        send(state, Message::JobEvent(JobEvent::Finished { result }));
    }

    #[test]
    fn apply_track_previews_and_applies_with_tags_and_backup() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.settings.backup = true;
        state.settings.tag_format = TagFormatSetting::Ape;
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let raw_before = state.rows[0].track.expect("track").gain_db;
        let expected_steps = state.rows[0].effective_track.expect("eff").gain_steps;
        let original = std::fs::read(&path).expect("read");

        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::ApplyTrack);
            assert_eq!(preview.result.outcomes.len(), 1);
            assert_eq!(preview.result.outcomes[0].1.status, FileStatus::Planned);
            assert_eq!(
                preview.result.outcomes[0].1.applied_steps,
                Some(expected_steps)
            );
            let _element = view(&state);
        }

        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.dialog, DialogState::Summary);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        assert_eq!(row.applied_steps, Some(expected_steps));
        assert!(row.tag_info.expect("tags").have_undo);
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "backup")))
        );
        let track_after = row.track.expect("track");
        let expected_after = raw_before - f64::from(expected_steps) * 1.505;
        assert!((track_after.gain_db - expected_after).abs() < 1e-9);
        assert_eq!(
            row.effective_track.expect("eff").gain_steps,
            db_to_gain_steps(expected_after).expect("steps")
        );
        assert!(!row.changed_on_disk());
        let backup = files.path().join("track.mp3.mp3gain-backup");
        assert_eq!(std::fs::read(&backup).expect("backup"), original);
        assert_ne!(std::fs::read(&path).expect("read"), original);
        let summary = state.summary.as_ref().expect("summary");
        assert_eq!(summary.result.kind, JobKind::ApplyTrack);
    }

    #[test]
    fn undo_from_summary_restores_audio_and_displayed_gain() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.settings.tag_format = TagFormatSetting::Ape;
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let raw_before = state.rows[0].track.expect("track").gain_db;
        let original = std::fs::read(&path).expect("read");
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let applied_steps = state.rows[0].applied_steps.expect("steps");
        assert_eq!(state.rows[0].status, RowStatus::Applied);

        send(&mut state, Message::SummaryUndo);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("undo preview");
            assert_eq!(preview.result.kind, JobKind::Undo);
            assert_eq!(
                preview.result.outcomes[0].1.applied_steps,
                Some(-applied_steps)
            );
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.dialog, DialogState::Summary);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Undone);
        let info = row.tag_info.expect("tags");
        assert_eq!(info.undo_left, 0);
        assert_eq!(info.undo_right, 0);
        assert!((row.track.expect("track").gain_db - raw_before).abs() < 1e-9);
        let after = std::fs::read(&path).expect("read");
        assert!(after.len() >= original.len());
        assert_eq!(&after[..original.len()], original.as_slice());
    }

    #[test]
    fn clipping_preview_opens_dialog_and_clamps_when_configured() {
        let files = tempfile::tempdir().expect("files");
        let path = files.path().join("noise.mp3");
        std::fs::copy(
            fixture_path("real/mpeg1_44100_stereo_noise_vbr_q4.mp3"),
            &path,
        )
        .expect("copy");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(
            &mut state,
            Message::TargetVolumeChanged("105.0".to_string()),
        );
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert!(preview.has_clip);
            assert_eq!(preview.policy, ClipPolicy::Allow);
        }
        let original = std::fs::read(&path).expect("read");

        send(&mut state, Message::ConfirmPreview);
        assert_eq!(state.dialog, DialogState::ClipChoice);
        assert!(state.preview.is_some());
        send(&mut state, Message::ClipChoice(ClipChoice::Cancel));
        assert_eq!(state.dialog, DialogState::Preview);
        assert_eq!(std::fs::read(&path).expect("read"), original);

        send(&mut state, Message::CancelPreview);
        assert!(state.preview.is_none());
        state.settings.clip_policy = ClipPolicySetting::Clamp;
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.policy, ClipPolicy::Clamp);
            assert!(!preview.has_clip);
            assert!(
                preview.result.outcomes[0]
                    .1
                    .warnings
                    .iter()
                    .any(|warning| matches!(warning, OutcomeWarning::ClipClamped { .. }))
            );
            let _element = view(&state);
        }
        execute_preview_sync(&mut state, ClipPolicy::Clamp);
        assert_eq!(state.rows[0].status, RowStatus::Applied);
        assert!(
            state.rows[0]
                .warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "clip_clamped")))
        );
    }

    #[test]
    fn changed_file_invalidates_analysis_before_preview() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let mut bytes = std::fs::read(&path).expect("read");
        bytes.extend_from_slice(b"externally-changed");
        std::fs::write(&path, &bytes).expect("write");
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Failed));
        assert!(state.preview.is_none());
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Error);
        assert!(
            row.error
                .as_deref()
                .is_some_and(|error| error.contains(tr(state.lang(), "gui_file_changed")))
        );
        assert!(row.track.is_none());
        assert!(!row.track_gain_known);
        assert!(state.status_error.is_some());
    }

    #[test]
    fn missing_analysis_runs_automatically_before_preview() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        let PreviewStep::Analyze(job) = step else {
            panic!("expected automatic analysis");
        };
        assert_eq!(job.kind, JobKind::AnalyzeTrack);
        assert!(matches!(state.pending_message, Some(Message::ApplyTrack)));
        assert!(state.is_busy());
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        assert!(!state.is_busy());
        assert!(state.pending_message.is_none());
        assert_eq!(state.dialog, DialogState::Preview);
        assert!(state.preview.is_some());
        assert!(state.rows[0].track_gain_known);
        assert!(state.rows[0].track.is_some());
    }

    #[test]
    fn constant_gain_dialog_syncs_db_and_steps_and_previews() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::OpenConstantGain);
        assert_eq!(state.dialog, DialogState::ConstantGain);
        send(
            &mut state,
            Message::ConstantGainStepsChanged("x".to_string()),
        );
        assert!(state.constant_gain.error.is_some());
        send(&mut state, Message::ConstantGainConfirm);
        assert_eq!(state.dialog, DialogState::ConstantGain);
        assert!(state.preview.is_none());

        send(
            &mut state,
            Message::ConstantGainDbChanged("3.0".to_string()),
        );
        assert_eq!(state.constant_gain.steps_input, "2");
        assert!(state.constant_gain.error.is_none());
        send(
            &mut state,
            Message::ConstantGainStepsChanged("-4".to_string()),
        );
        assert_eq!(
            state.constant_gain.db_input,
            format!("{:.3}", gain_steps_to_db(-4))
        );
        send(
            &mut state,
            Message::ConstantGainChannelChanged(ConstantGainChannel::Left),
        );
        send(&mut state, Message::ConstantGainConfirm);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::ConstantGain);
            assert_eq!(preview.result.uniform_steps, None);
            assert_eq!(preview.result.outcomes[0].1.applied_steps, Some(-4));
            let _element = view(&state);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.rows[0].status, RowStatus::Applied);
        assert_eq!(state.rows[0].applied_steps, Some(-4));
        let info = state.rows[0].tag_info.expect("tags");
        assert_eq!(info.undo_left, 4);
        assert_eq!(info.undo_right, 0);
    }

    #[test]
    fn delete_tags_previews_and_clears_tags() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::OpenConstantGain);
        send(
            &mut state,
            Message::ConstantGainStepsChanged("2".to_string()),
        );
        send(&mut state, Message::ConstantGainConfirm);
        assert_eq!(state.dialog, DialogState::Preview);
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert!(state.rows[0].tag_info.is_some());
        assert_eq!(state.dialog, DialogState::Summary);
        send(&mut state, Message::CloseSummary);
        assert_eq!(state.dialog, DialogState::None);

        send(&mut state, Message::DeleteTags);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::DeleteTags);
            assert_eq!(preview.result.outcomes[0].1.status, FileStatus::Planned);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.dialog, DialogState::Summary);
        assert_eq!(state.rows[0].status, RowStatus::Deleted);
        assert!(state.rows[0].tag_info.is_none());
    }

    #[test]
    fn album_apply_uses_precomputed_group_album() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[path]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        let album_steps = state.rows[0].effective_album.expect("eff album").gain_steps;
        let step = prepare_apply_preview(&mut state, JobKind::ApplyAlbum, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::ApplyAlbum);
            assert_eq!(
                preview.result.outcomes[0].1.applied_steps,
                Some(album_steps)
            );
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.rows[0].status, RowStatus::Applied);
        assert!(state.rows[0].tag_info.expect("tags").have_undo);
        assert_eq!(state.rows[0].applied_steps, Some(album_steps));
    }

    #[test]
    fn folder_chosen_updates_last_folder_and_adds_rows() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = files.path().join("track.mp3");
        std::fs::write(&mp3, b"x").expect("mp3");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderChosen {
                root: files.path().to_path_buf(),
                files: vec![mp3.clone()],
                skipped: Vec::new(),
            },
        );
        drive_import(&mut state, vec![mp3.clone()]);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].path, mp3);
        let root_text = files.path().to_string_lossy().into_owned();
        assert_eq!(
            state.settings.last_folder_dir.as_deref(),
            Some(root_text.as_str())
        );
        assert_eq!(
            state.settings.last_files_dir.as_deref(),
            Some(root_text.as_str())
        );
    }

    #[test]
    fn folder_chosen_summarizes_added_files_and_skipped_folders() {
        let files = tempfile::tempdir().expect("files");
        let nested = files.path().join("sub");
        std::fs::create_dir(&nested).expect("mkdir");
        let mp3 = nested.join("track.mp3");
        std::fs::write(&mp3, b"x").expect("mp3");
        let omitted = files.path().join("locked");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderChosen {
                root: files.path().to_path_buf(),
                files: vec![mp3.clone()],
                skipped: vec![FolderScanIssue {
                    path: omitted.clone(),
                    error: "acceso denegado".to_string(),
                }],
            },
        );
        drive_import(&mut state, vec![mp3.clone()]);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].path, mp3);
        let message = state.status_message.as_deref().expect("status");
        assert!(message.contains(tr(state.lang(), "gui_folder_added")));
        assert!(message.contains(&omitted.display().to_string()));
        assert!(state.status_error.is_none());

        let logs = LogBook::new(state.log_path.clone().expect("log path"))
            .read_recent(10)
            .expect("logs");
        assert!(logs.iter().any(|entry| {
            entry.kind == LogKind::Error
                && entry.operation == "folder_scan"
                && entry.path.as_deref() == Some(omitted.to_string_lossy().as_ref())
                && entry.detail.as_deref() == Some("acceso denegado")
        }));
    }

    #[test]
    fn folder_chosen_without_audio_shows_explicit_message() {
        let files = tempfile::tempdir().expect("files");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderChosen {
                root: files.path().to_path_buf(),
                files: Vec::new(),
                skipped: Vec::new(),
            },
        );
        drive_import(&mut state, Vec::new());
        assert!(state.rows.is_empty());
        assert_eq!(
            state.status_message.as_deref(),
            Some(tr(state.lang(), "gui_folder_no_audio"))
        );
        assert!(state.status_error.is_none());
    }

    #[test]
    fn folder_chosen_with_skipped_and_no_added_files_sets_error() {
        let files = tempfile::tempdir().expect("files");
        let omitted = files.path().join("locked");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderChosen {
                root: files.path().to_path_buf(),
                files: Vec::new(),
                skipped: vec![FolderScanIssue {
                    path: omitted.clone(),
                    error: "permiso denegado".to_string(),
                }],
            },
        );
        drive_import(&mut state, Vec::new());
        assert!(state.rows.is_empty());
        let error = state.status_error.as_deref().expect("status error");
        assert!(error.contains(tr(state.lang(), "gui_folder_no_audio")));
        assert!(error.contains(&omitted.display().to_string()));
        assert!(state.status_message.is_none());
    }

    #[test]
    fn skipped_folders_summary_caps_visible_paths() {
        let issues: Vec<FolderScanIssue> = (0..4)
            .map(|index| FolderScanIssue {
                path: PathBuf::from(format!("folder-{index}")),
                error: "denegado".to_string(),
            })
            .collect();
        let summary = format_skipped_folders(Lang::Es, &issues);
        assert!(summary.contains('4'), "summary: {summary}");
        assert!(summary.contains("folder-0"), "summary: {summary}");
        assert!(summary.contains("folder-2"), "summary: {summary}");
        assert!(!summary.contains("folder-3"), "summary: {summary}");
        assert!(summary.contains('…'), "summary: {summary}");
    }

    #[test]
    fn jobs_setting_validates_range_and_warns() {
        let (_dir, mut state) = test_state();
        assert_eq!(state.logical_processors, 8);
        assert_eq!(state.recommended_jobs, 6);
        let original = state.settings.jobs;
        assert_eq!(original, 6);
        send(&mut state, Message::OpenSettings);
        assert_eq!(state.jobs_warning_level(), None);

        send(
            &mut state,
            Message::Settings(SettingsMessage::Jobs("0".to_string())),
        );
        assert!(state.jobs_error.is_some());
        assert_eq!(state.settings.jobs, original);
        assert_eq!(state.jobs_warning_level(), None);

        send(
            &mut state,
            Message::Settings(SettingsMessage::Jobs("9".to_string())),
        );
        assert!(state.jobs_error.is_some());
        assert_eq!(state.settings.jobs, original);
        assert_eq!(state.jobs_warning_level(), None);

        send(
            &mut state,
            Message::Settings(SettingsMessage::Jobs("7".to_string())),
        );
        assert!(state.jobs_error.is_none());
        assert_eq!(state.settings.jobs, 7);
        assert_eq!(
            state.jobs_warning_level(),
            Some(JobsWarningLevel::AboveRecommended)
        );
        let _ = crate::ui::view(&state);

        send(
            &mut state,
            Message::Settings(SettingsMessage::Jobs("8".to_string())),
        );
        assert!(state.jobs_error.is_none());
        assert_eq!(state.settings.jobs, 8);
        assert_eq!(
            state.jobs_warning_level(),
            Some(JobsWarningLevel::AllProcessors)
        );
        let _ = crate::ui::view(&state);

        send(
            &mut state,
            Message::Settings(SettingsMessage::UseRecommendedJobs),
        );
        assert_eq!(state.settings.jobs, 6);
        assert_eq!(state.jobs_input, "6");
        assert!(state.jobs_error.is_none());
        assert_eq!(state.jobs_warning_level(), None);

        send(
            &mut state,
            Message::Settings(SettingsMessage::Jobs("abc".to_string())),
        );
        assert!(state.jobs_error.is_some());
        assert_eq!(state.settings.jobs, 6);

        send(&mut state, Message::CancelSettings);
        assert_eq!(state.settings.jobs, original);
        assert!(state.jobs_error.is_none());
    }

    #[test]
    fn jobs_above_detected_are_clamped_with_warning_on_load() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"schema_version":1,"jobs":40}"#).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.settings.jobs, 40);
        assert!(loaded.warning.is_none());

        let state = AppState::new_with_logical_processors(loaded.settings, loaded.warning, 16);
        assert_eq!(state.logical_processors, 16);
        assert_eq!(state.recommended_jobs, 12);
        assert_eq!(state.settings.jobs, 16);
        assert_eq!(state.jobs_input, "16");
        let warning = state.settings_warning.expect("warning");
        assert!(
            warning.contains("40") && warning.contains("16"),
            "warning: {warning}"
        );

        let with_existing = AppState::new_with_logical_processors(
            Settings {
                jobs: 40,
                ..Settings::default()
            },
            Some("aviso previo".to_string()),
            8,
        );
        assert_eq!(with_existing.settings.jobs, 8);
        assert!(
            with_existing
                .settings_warning
                .as_deref()
                .is_some_and(|text| text.contains("aviso previo")),
            "warning: {:?}",
            with_existing.settings_warning
        );

        let zero = AppState::new_with_logical_processors(
            Settings {
                jobs: 0,
                ..Settings::default()
            },
            None,
            8,
        );
        assert_eq!(zero.settings.jobs, 6);
        assert_eq!(zero.jobs_input, "6");
    }

    #[test]
    fn error_details_are_built_and_copied() {
        let files = tempfile::tempdir().expect("files");
        let path = files.path().join("broken.mp3");
        std::fs::write(&path, b"x").expect("mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        let row_id = state.rows[0].id;
        state.summary = Some(SummaryState {
            row_ids: vec![row_id],
            result: Arc::new(UiBatchResult {
                kind: JobKind::Undo,
                outcomes: vec![(
                    row_id,
                    UiOutcome {
                        status: FileStatus::Error,
                        track: None,
                        stream: None,
                        effective_track: None,
                        album: None,
                        effective_album: None,
                        tag_info: None,
                        applied_steps: None,
                        warnings: Vec::new(),
                        failure: Some(UiFailure::NoUndo),
                    },
                )],
                album: None,
                effective_album: None,
                uniform_steps: None,
                summary: crate::job::JobSummary {
                    errors: 1,
                    ..crate::job::JobSummary::default()
                },
            }),
        });
        send(&mut state, Message::OpenErrorDetails);
        assert_eq!(state.dialog, DialogState::ErrorDetails);
        let details = state.error_details.clone().expect("details");
        assert!(details.contains("broken.mp3"));
        assert!(details.contains(tr(state.lang(), "no_undo")));
        {
            let _element = view(&state);
        }
        let _task = update(&mut state, Message::CopyErrorDetails);
        assert_eq!(
            state.status_message.as_deref(),
            Some(tr(state.lang(), "gui_details_copied"))
        );
        send(&mut state, Message::CloseDialog);
        assert_eq!(state.dialog, DialogState::None);
        assert!(state.error_details.is_none());
    }

    #[test]
    fn column_widths_from_settings_are_honored() {
        let files = tempfile::tempdir().expect("files");
        let path = files.path().join("a.mp3");
        std::fs::write(&path, b"x").expect("mp3");
        let (_dir, mut state) = test_state();
        state
            .settings
            .column_widths
            .insert("status".to_string(), 140.0);
        state
            .settings
            .column_widths
            .insert("file".to_string(), 320.0);
        state.add_paths(std::slice::from_ref(&path));
        assert!((column_width_value(&state, "status", 100.0) - 140.0).abs() < 0.01);
        assert!((file_column_width_value(&state) - 320.0).abs() < 0.01);
        state.settings.column_widths.remove("file");
        assert!((file_column_width_value(&state) - 240.0).abs() < 0.01);
        let _element = view(&state);
    }

    #[test]
    fn add_paths_accepts_aac_detects_format_and_rejects_unknown() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "track.mp3");
        let m4a = copy_aac_fixture(files.path(), "track.m4a");
        let unicode = copy_aac_fixture(files.path(), "Canción ñandú 日本語.m4a");
        let m4p = files.path().join("protected.m4p");
        std::fs::write(&m4p, b"x").expect("m4p");
        let txt = files.path().join("note.txt");
        std::fs::write(&txt, b"x").expect("txt");
        let missing = files.path().join("missing.m4a");
        let (_dir, mut state) = test_state();

        let (added, rejected) = state.add_paths(&[
            mp3.clone(),
            m4a.clone(),
            unicode.clone(),
            m4p.clone(),
            txt,
            missing,
        ]);
        assert_eq!(added.len(), 4);
        assert_eq!(rejected.len(), 2);
        assert_eq!(state.rows.len(), 4);
        let find = |path: &Path| {
            state
                .rows
                .iter()
                .find(|row| row.path.as_path() == path)
                .expect("fila")
                .format
        };
        assert_eq!(find(&mp3), Some(AudioFormat::Mp3));
        assert_eq!(find(&m4a), Some(AudioFormat::Aac));
        assert_eq!(find(&unicode), Some(AudioFormat::Aac));
        assert_eq!(find(&m4p), Some(AudioFormat::Aac));
    }

    #[test]
    fn formats_loaded_updates_row_stream_and_details() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "song.m4a");
        let (_dir, mut state) = test_state();
        let (added, _) = state.add_paths(std::slice::from_ref(&path));
        assert_eq!(added.len(), 1);
        let loaded = workers::load_row_metadata(&[(added[0], path.clone())]);
        send(&mut state, Message::FormatsLoaded(loaded.formats));
        let row = &state.rows[0];
        assert_eq!(row.format, Some(AudioFormat::Aac));
        let stream = row.stream.expect("stream");
        assert_eq!(stream.codec, mp3gain_core::AudioCodec::AacLc);
        assert_eq!(stream.sample_rate, 44_100);
        assert_eq!(stream.channels, 2);
        assert_eq!(row.format_label(), Some("AAC"));
        let detail = row.format_detail().expect("detalle");
        assert!(detail.contains("AAC-LC"));
        assert!(detail.contains("44100"));
        state.toggle_row(added[0]);
        let _element = view(&state);
    }

    #[test]
    fn aac_track_analysis_matches_golden_values() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "track.m4a");
        let (_dir, mut state) = test_state();
        let (added, rejected) = state.add_paths(std::slice::from_ref(&path));
        assert!(rejected.is_empty());
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let row = &state.rows[0];
        assert_eq!(row.id, added[0]);
        assert_eq!(row.status, RowStatus::Analyzed);
        assert_eq!(row.format, Some(AudioFormat::Aac));
        let stream = row.stream.expect("stream");
        assert_eq!(stream.format, AudioFormat::Aac);
        assert_eq!(stream.codec, mp3gain_core::AudioCodec::AacLc);
        assert_eq!(stream.sample_rate, 44_100);
        assert_eq!(stream.channels, 2);
        let track = row.track.expect("track");
        assert!(
            (track.gain_db + 8.85).abs() <= 0.01 + 1e-9,
            "{}",
            track.gain_db
        );
        assert_eq!(track.gain_steps, -6);
        assert_eq!(track.min_global_gain, 106);
        assert_eq!(track.max_global_gain, 187);
        assert!((track.max_amplitude - 28_957.867_188).abs() <= 0.02);
        assert!(row.effective_track.is_some());
        let _element = view(&state);
    }

    #[test]
    fn mixed_mp3_aac_album_analysis_matches_oracle() {
        let files = tempfile::tempdir().expect("files");
        let album_dir = files.path().join("album");
        std::fs::create_dir(&album_dir).expect("mkdir");
        let mp3 = copy_named_fixture(
            &album_dir,
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "track.mp3",
        );
        let aac = copy_aac_fixture(&album_dir, "track.m4a");
        let (_dir, mut state) = test_state();
        state.add_paths(&[mp3.clone(), aac.clone()]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        for row in &state.rows {
            assert_eq!(row.status, RowStatus::Analyzed);
            assert!(row.album.is_some());
            assert!(row.effective_album.is_some());
        }
        let album = state.rows[0].album.expect("álbum");
        assert!(
            (album.gain_db + 8.84).abs() <= 0.01 + 1e-9,
            "{}",
            album.gain_db
        );
        assert_eq!(album.gain_steps, -6);
        assert_eq!(album.min_global_gain, 106);
        assert_eq!(album.max_global_gain, 210);
        let mp3_row = state
            .rows
            .iter()
            .find(|row| row.path.as_path() == mp3.as_path())
            .expect("fila MP3");
        let aac_row = state
            .rows
            .iter()
            .find(|row| row.path.as_path() == aac.as_path())
            .expect("fila AAC");
        assert!((mp3_row.track.expect("pista MP3").gain_db + 8.34).abs() <= 0.01 + 1e-9);
        assert!((aac_row.track.expect("pista AAC").gain_db + 8.85).abs() <= 0.01 + 1e-9);
        assert_eq!(mp3_row.format, Some(AudioFormat::Mp3));
        assert_eq!(aac_row.format, Some(AudioFormat::Aac));
    }

    #[test]
    fn aac_apply_preview_warns_backs_up_and_summary_undo_restores() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "song.m4a");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let expected_steps = state.rows[0].effective_track.expect("efectiva").gain_steps;
        let original = std::fs::read(&path).expect("leer");

        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::ApplyTrack);
            assert!(preview.has_aac);
            assert!(preview.aac_undo_warning);
            assert!(!preview.aac_tag_fallback);
            assert_eq!(preview.result.outcomes[0].1.status, FileStatus::Planned);
            assert!(
                preview.result.outcomes[0]
                    .1
                    .warnings
                    .iter()
                    .any(|warning| matches!(warning, OutcomeWarning::AacUndoNotBitExact))
            );
            let _element = view(&state);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.dialog, DialogState::Summary);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        assert_eq!(row.applied_steps, Some(expected_steps));
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "aac_undo_not_bit_exact")))
        );
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "backup")))
        );
        assert_eq!(row.stream.expect("stream").format, AudioFormat::Aac);
        assert!(row.tag_info.expect("etiquetas").have_undo);
        let backup = files.path().join("song.m4a.mp3gain-backup");
        assert_eq!(std::fs::read(&backup).expect("backup"), original);
        assert_ne!(std::fs::read(&path).expect("después"), original);
        {
            let _element = view(&state);
        }

        send(&mut state, Message::SummaryUndo);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview undo");
            assert_eq!(preview.result.kind, JobKind::Undo);
            assert!(preview.aac_undo_warning);
            let _element = view(&state);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Undone);
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "aac_undo_not_bit_exact")))
        );
        let info = row.tag_info.expect("etiquetas");
        assert_eq!(info.undo_left, 0);
        assert_eq!(info.undo_right, 0);
    }

    #[test]
    fn aac_backup_preference_can_disable_automatic_copy() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "song.m4a");
        let (_dir, mut state) = test_state();
        state.settings.backup = false;
        state.settings.backup_aac = false;
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.rows[0].status, RowStatus::Applied);
        assert!(!files.path().join("song.m4a.mp3gain-backup").exists());
        assert!(
            !state.rows[0]
                .warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "backup")))
        );
    }

    #[test]
    fn aac_backup_preference_does_not_affect_mp3() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "track.mp3");
        let (_dir, mut state) = test_state();
        state.settings.backup = false;
        state.settings.backup_aac = true;
        state.settings.tag_format = TagFormatSetting::Ape;
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        assert_eq!(state.rows[0].status, RowStatus::Applied);
        assert!(!files.path().join("track.mp3.mp3gain-backup").exists());
    }

    #[test]
    fn aac_ape_tag_format_falls_back_to_ilst_with_warning() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "song.m4a");
        let (_dir, mut state) = test_state();
        state.settings.tag_format = TagFormatSetting::Ape;
        state.settings.backup_aac = false;
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyTrack, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert!(preview.aac_tag_fallback);
            assert!(preview.aac_undo_warning);
            let _element = view(&state);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        assert!(row.error.is_none());
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "gui_aac_tag_format_fallback")))
        );
        let info = row.tag_info.expect("etiquetas");
        assert!(info.have_track_gain);
        assert!(info.have_undo);
        assert!(!files.path().join("song.m4a.mp3gain-backup").exists());
    }

    #[test]
    fn aac_constant_gain_clamps_to_valid_range_with_warning() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_aac_fixture(files.path(), "song.m4a");
        let (_dir, mut state) = test_state();
        state.settings.backup_aac = false;
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::OpenConstantGain);
        send(
            &mut state,
            Message::ConstantGainStepsChanged("300".to_string()),
        );
        send(&mut state, Message::ConstantGainConfirm);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::ConstantGain);
            let outcome = &preview.result.outcomes[0].1;
            assert_eq!(outcome.status, FileStatus::Planned);
            assert_eq!(outcome.applied_steps, Some(68));
            assert!(outcome.warnings.iter().any(|warning| matches!(
                warning,
                OutcomeWarning::GainRangeClamped {
                    original_steps: 300,
                    clamped_steps: 68
                }
            )));
            assert!(preview.aac_undo_warning);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        assert_eq!(row.applied_steps, Some(68));
        assert!(
            row.warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "gain_range_clamped")))
        );
        assert!(row.error.is_none());
    }

    #[test]
    fn aac_delete_tags_previews_deletes_and_backs_up() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "aac/aac_stereo_44100_tagged.m4a",
            "tagged.m4a",
        );
        let original = std::fs::read(&path).expect("leer");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::DeleteTags);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.kind, JobKind::DeleteTags);
            assert!(preview.has_aac);
            assert!(!preview.aac_undo_warning);
            assert_eq!(preview.result.outcomes[0].1.status, FileStatus::Planned);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Deleted);
        assert!(row.tag_info.is_none());
        assert!(row.error.is_none());
        let backup = files.path().join("tagged.m4a.mp3gain-backup");
        assert_eq!(std::fs::read(&backup).expect("backup"), original);
        assert_ne!(std::fs::read(&path).expect("después"), original);
    }

    #[test]
    fn mixed_mp3_aac_apply_uses_ilst_for_aac_without_breaking_mp3() {
        let files = tempfile::tempdir().expect("files");
        let album_dir = files.path().join("album");
        std::fs::create_dir(&album_dir).expect("mkdir");
        let mp3 = copy_named_fixture(
            &album_dir,
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "track.mp3",
        );
        let aac = copy_aac_fixture(&album_dir, "track.m4a");
        let (_dir, mut state) = test_state();
        state.settings.tag_format = TagFormatSetting::Ape;
        state.settings.backup = false;
        state.settings.backup_aac = false;
        state.add_paths(&[mp3.clone(), aac.clone()]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        let step = prepare_apply_preview(&mut state, JobKind::ApplyAlbum, false);
        assert!(matches!(step, PreviewStep::Ready));
        {
            let preview = state.preview.as_ref().expect("preview");
            assert!(preview.has_aac);
            assert!(preview.aac_tag_fallback);
            assert!(preview.aac_undo_warning);
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        for row in &state.rows {
            assert_eq!(row.status, RowStatus::Applied);
            assert!(row.error.is_none());
        }
        let mp3_row = state
            .rows
            .iter()
            .find(|row| row.path.as_path() == mp3.as_path())
            .expect("fila MP3");
        let aac_row = state
            .rows
            .iter()
            .find(|row| row.path.as_path() == aac.as_path())
            .expect("fila AAC");
        assert!(mp3_row.tag_info.expect("etiquetas MP3").have_album_gain);
        assert!(mp3_row.tag_info.expect("etiquetas MP3").have_undo);
        assert!(aac_row.tag_info.expect("etiquetas AAC").have_album_gain);
        assert!(aac_row.tag_info.expect("etiquetas AAC").have_undo);
        assert!(
            aac_row
                .warnings
                .iter()
                .any(|warning| warning.contains(tr(state.lang(), "gui_aac_tag_format_fallback")))
        );
        assert!(!files.path().join("album/track.m4a.mp3gain-backup").exists());
        assert!(!files.path().join("album/track.mp3.mp3gain-backup").exists());
    }

    #[test]
    fn aac_rejections_are_localized_and_do_not_modify_files() {
        let files = tempfile::tempdir().expect("files");
        let cases = [
            ("aac/alac_stereo_44100.m4a", "alac.m4a", "error_alac"),
            ("aac/multi_audio.m4a", "multi.m4a", "error_multi_audio"),
            ("aac/drm_fake.m4p", "drm.m4p", "error_drm"),
            (
                "aac/truncated.m4a",
                "truncated.m4a",
                "error_invalid_container",
            ),
        ];
        for (relative, name, key) in cases {
            let path = copy_named_fixture(files.path(), relative, name);
            let before = std::fs::read(&path).expect("leer");
            let (_dir, mut state) = test_state();
            let (added, rejected) = state.add_paths(std::slice::from_ref(&path));
            assert_eq!(
                added.len(),
                1,
                "{relative} debe aceptarse para reportar el rechazo"
            );
            assert!(rejected.is_empty(), "{relative}");
            finish_analysis(&mut state, JobKind::AnalyzeTrack);
            let row = &state.rows[0];
            assert_eq!(row.status, RowStatus::Error, "{relative}");
            assert!(row.track.is_none(), "{relative}");
            let error = row.error.clone().expect("error");
            assert!(error.contains(tr(state.lang(), key)), "{relative}: {error}");
            assert_eq!(std::fs::read(&path).expect("después"), before, "{relative}");
        }
    }

    #[test]
    fn settings_backup_aac_can_be_disabled_and_persisted() {
        let (_dir, mut state) = test_state();
        assert!(state.settings.backup_aac);
        send(&mut state, Message::OpenSettings);
        send(
            &mut state,
            Message::Settings(SettingsMessage::BackupAac(false)),
        );
        send(&mut state, Message::SaveSettings);
        let path = state.settings_path.clone().expect("ruta");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert!(!loaded.settings.backup_aac);
    }

    #[test]
    fn aac_delete_tags_respects_explicit_action_when_tag_format_is_none() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "aac/aac_stereo_44100_tagged.m4a",
            "tagged.m4a",
        );
        let (_dir, mut state) = test_state();
        state.settings.tag_format = TagFormatSetting::None;
        state.settings.backup_aac = false;
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::DeleteTags);
        assert_eq!(state.dialog, DialogState::Preview);
        {
            let preview = state.preview.as_ref().expect("preview");
            assert_eq!(preview.result.outcomes[0].1.status, FileStatus::Planned);
            assert!(preview.result.outcomes[0].1.failure.is_none());
        }
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Deleted);
        assert!(row.tag_info.is_none());
        assert!(row.error.is_none());
    }

    #[test]
    fn analysis_mode_presets_target_lufs_validation_and_persistence() {
        let (_dir, mut state) = test_state();
        assert_eq!(state.analysis_mode(), AnalysisMode::Classic);
        assert_eq!(state.active_preset(), Some(PresetId::Classic));
        assert_eq!(state.target_loudness.lufs(), -18.0);

        send(
            &mut state,
            Message::AnalysisModeChanged(AnalysisModeSetting::EbuR128),
        );
        assert_eq!(state.analysis_mode(), AnalysisMode::EbuR128);
        assert_eq!(state.active_preset(), Some(PresetId::ReplayGain2));

        send(&mut state, Message::TargetLufsChanged("-23".to_string()));
        assert_eq!(state.target_loudness.lufs(), -23.0);
        assert_eq!(state.settings.target_lufs, -23.0);
        assert!(state.target_lufs_error.is_none());
        send(&mut state, Message::TargetLufsChanged("-40".to_string()));
        assert_eq!(state.target_loudness.lufs(), -23.0);
        assert!(state.target_lufs_error.is_some());
        send(&mut state, Message::ResetTargetLufs);
        assert_eq!(state.target_loudness.lufs(), -18.0);
        assert_eq!(state.target_lufs_input, "-18.0");
        assert!(state.target_lufs_error.is_none());

        send(&mut state, Message::PresetChosen(PresetId::Broadcast));
        assert_eq!(state.analysis_mode(), AnalysisMode::EbuR128);
        assert_eq!(state.target_loudness.lufs(), -23.0);
        assert_eq!(state.active_preset(), Some(PresetId::Broadcast));

        send(&mut state, Message::PresetChosen(PresetId::Classic));
        assert_eq!(state.analysis_mode(), AnalysisMode::Classic);
        assert_eq!(state.target_volume.db(), 89.0);
        assert_eq!(state.active_preset(), Some(PresetId::Classic));

        send(&mut state, Message::PresetChosen(PresetId::Streaming));
        send(&mut state, Message::OpenSettings);
        let _ = view(&state);
        send(&mut state, Message::SaveSettings);
        let path = state.settings_path.clone().expect("path");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.analysis_mode, AnalysisModeSetting::EbuR128);
        assert_eq!(loaded.settings.target_lufs, -14.0);
    }

    #[test]
    fn r128_analysis_populates_metrics_true_peak_clipping_and_clears_on_mode_change() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "r128.mp3",
        );
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(&mut state, Message::PresetChosen(PresetId::Broadcast));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Analyzed, "error: {:?}", row.error);
        assert!(row.error.is_none());
        let track = row.track.expect("track");
        let metrics = track.loudness.expect("loudness metrics");
        assert!(metrics.integrated_lufs.is_some());
        assert!(metrics.true_peak >= metrics.sample_peak);
        assert!(metrics.true_peak_db.is_some());
        assert!(row.effective_track.is_some());
        let _ = view(&state);

        // True peak drives clipping prediction in R128; classic peak does not.
        let mut high = metrics;
        high.true_peak = 0.8;
        high.true_peak_db = Some(20.0 * 0.8_f64.log10());
        let mut track_high = track;
        track_high.max_amplitude = 1000.0;
        track_high.loudness = Some(high);
        let mut row_copy = state.rows[0].clone();
        row_copy.effective_track = Some(EffectiveGain {
            gain_db: 3.0,
            gain_steps: 2,
        });
        row_copy.track = Some(track_high);
        assert!(row_copy.would_clip(), "true peak 0.8 + 2 steps should clip");
        let mut classic_track = track_high;
        classic_track.loudness = None;
        let mut classic_row = row_copy.clone();
        classic_row.track = Some(classic_track);
        assert!(
            !classic_row.would_clip(),
            "sample peak 1000/32768 + 2 steps must not clip"
        );

        send(&mut state, Message::ApplyTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        let preview = state.preview.as_ref().expect("preview");
        assert!(preview.r128);
        assert!(preview.result.outcomes[0].1.failure.is_none());
        let _ = view(&state);
        send(&mut state, Message::CancelPreview);

        send(
            &mut state,
            Message::AnalysisModeChanged(AnalysisModeSetting::Classic),
        );
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Queued);
        assert!(row.track.is_none());
        assert!(row.album.is_none());
        assert!(row.effective_track.is_none());
        assert_eq!(state.active_preset(), Some(PresetId::Classic));
        let _ = view(&state);

        assert_eq!(
            UiFailure::from_error(&mp3gain_core::Error::UnsupportedChannelLayout(4)),
            UiFailure::UnsupportedLayout
        );
        let english = render_failure(Lang::En, &UiFailure::UnsupportedLayout);
        assert!(english.contains("channel layout"), "message: {english}");
        let spanish = render_failure(Lang::Es, &UiFailure::UnsupportedLayout);
        assert!(spanish.contains("layout de canales"), "message: {spanish}");
    }

    #[test]
    fn r128_album_analysis_sets_album_loudness_in_gui() {
        let files = tempfile::tempdir().expect("files");
        let first = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "one.mp3",
        );
        let second =
            copy_named_fixture(files.path(), "real/mpeg1_44100_mono_cbr_64.mp3", "two.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[first, second]);
        send(&mut state, Message::PresetChosen(PresetId::ReplayGain2));
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        for row in &state.rows {
            assert_eq!(row.status, RowStatus::Analyzed, "error: {:?}", row.error);
            let album = row.album.expect("album");
            let metrics = album.loudness.expect("album loudness");
            assert!(metrics.integrated_lufs.is_some());
            assert!(row.effective_album.is_some());
        }
        let _ = view(&state);
        send(&mut state, Message::ApplyAlbum);
        assert_eq!(state.dialog, DialogState::Preview);
        assert!(state.preview.as_ref().expect("preview").r128);
        let _ = view(&state);
    }

    #[test]
    fn gui_export_json_and_csv_use_shared_schema() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "export.mp3",
        );
        let before = std::fs::read(&path).expect("read");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let json = export_results_json(&state);
        assert!(json.contains("\"schema_version\":1"), "json: {json}");
        assert!(json.contains("\"command\":\"export\""), "json: {json}");
        assert!(json.contains("\"status\":\"analyzed\""), "json: {json}");
        assert!(json.contains("\"format\":\"mp3\""), "json: {json}");
        assert!(json.contains("\"album\":null"), "json: {json}");
        let csv = export_results_csv(&state);
        let header = csv.lines().next().expect("header");
        assert!(header.ends_with(",format"), "header: {header}");
        assert!(csv.lines().any(|line| line.ends_with(",mp3")), "csv: {csv}");

        send(&mut state, Message::PresetChosen(PresetId::Broadcast));
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        let r128_json = export_results_json(&state);
        assert!(
            r128_json.contains("\"schema_version\":2"),
            "json: {r128_json}"
        );
        assert!(
            r128_json.contains("\"analysis_mode\":\"r128\""),
            "json: {r128_json}"
        );
        assert!(
            r128_json.contains("\"target_lufs\":-23"),
            "json: {r128_json}"
        );
        assert!(
            r128_json.contains("\"loudness_lufs\":"),
            "json: {r128_json}"
        );
        assert!(r128_json.contains("\"true_peak_db\":"), "json: {r128_json}");
        assert!(r128_json.contains("\"album\":{"), "json: {r128_json}");
        let r128_csv = export_results_csv(&state);
        let r128_header = r128_csv.lines().next().expect("header");
        assert!(
            r128_header.ends_with(
                ",format,analysis_mode,loudness_lufs,loudness_range_lu,true_peak_db,target_lufs"
            ),
            "header: {r128_header}"
        );
        assert!(
            r128_csv.lines().any(|line| line.starts_with("Album,ok")),
            "csv: {r128_csv}"
        );
        assert_eq!(std::fs::read(&path).expect("unchanged"), before);
    }

    #[test]
    fn gui_session_roundtrip_reuses_analysis_and_invalidates_stale_entries() {
        let files = tempfile::tempdir().expect("files");
        let first = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "one.mp3",
        );
        let second =
            copy_named_fixture(files.path(), "real/mpeg1_44100_mono_cbr_64.mp3", "two.mp3");
        let first_before = std::fs::read(&first).expect("read first");
        let second_before = std::fs::read(&second).expect("read second");
        let (_dir, mut state) = test_state();
        state.add_paths(&[first.clone(), second.clone()]);
        send(&mut state, Message::PresetChosen(PresetId::ReplayGain2));
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);

        let session = session_from_state(&state).expect("session");
        let json = session.to_json().expect("json");
        assert!(
            json.contains("\"format\": \"mp3gain-session\""),
            "json: {json}"
        );
        assert!(json.contains("\"schema_version\": 1"), "json: {json}");
        assert!(json.contains("\"analysis_mode\": \"r128\""), "json: {json}");
        assert!(json.contains("\"album_group\":"), "json: {json}");
        let loaded = Session::from_json(&json).expect("load session");

        let (_dir2, mut fresh) = test_state();
        apply_session_to_state(&mut fresh, loaded.clone());
        assert_eq!(fresh.rows.len(), 2);
        assert_eq!(fresh.settings.analysis_mode, AnalysisModeSetting::EbuR128);
        assert_eq!(fresh.target_loudness.lufs(), -18.0);
        assert_eq!(fresh.status_error, None);
        for row in &fresh.rows {
            assert_eq!(row.status, RowStatus::Analyzed, "error: {:?}", row.error);
            assert!(row.track_gain_known);
            assert!(row.track.and_then(|track| track.loudness).is_some());
            assert!(row.album.is_some());
            assert!(row.effective_track.is_some());
            assert!(row.effective_album.is_some());
        }
        assert_eq!(
            std::fs::read(&first).expect("first unchanged"),
            first_before
        );
        assert_eq!(
            std::fs::read(&second).expect("second unchanged"),
            second_before
        );

        let replacement = fixture_path("fixtures/cbr_128_stereo_44100_ape_id3v1.mp3");
        let replacement_bytes = std::fs::read(&replacement).expect("replacement");
        std::fs::write(&second, &replacement_bytes).expect("write replacement");
        let (_dir3, mut stale) = test_state();
        let lang = stale.lang();
        apply_session_to_state(&mut stale, loaded);
        assert_eq!(stale.rows.len(), 2);
        let row_one = stale
            .rows
            .iter()
            .find(|row| row.path == first)
            .expect("row one");
        assert_eq!(row_one.status, RowStatus::Analyzed);
        assert!(row_one.track.is_some());
        let row_two = stale
            .rows
            .iter()
            .find(|row| row.path == second)
            .expect("row two");
        assert_eq!(row_two.status, RowStatus::Queued);
        assert!(row_two.track.is_none());
        let expected_warning = tr(lang, "session_entry_size_mismatch");
        assert!(
            row_two
                .warnings
                .iter()
                .any(|warning| warning.starts_with(expected_warning)),
            "warnings: {:?}",
            row_two.warnings
        );
        assert!(stale.status_error.is_some());
        assert!(
            stale
                .status_message
                .as_deref()
                .is_some_and(|message| message.starts_with(tr(lang, "gui_session_loaded"))),
            "status: {:?}",
            stale.status_message
        );
        assert_eq!(
            std::fs::read(&second).expect("second after load"),
            replacement_bytes
        );
    }

    #[test]
    fn logs_capture_analysis_changes_and_errors_without_touching_audio() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "logged.mp3");
        let original = std::fs::read(&path).expect("original");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        assert_eq!(state.rows[0].status, RowStatus::Analyzed);
        assert_eq!(std::fs::read(&path).expect("after analysis"), original);
        let log_path = state.log_path.clone().expect("log path");
        let entries = LogBook::new(&log_path).read_recent(100).expect("read logs");
        assert!(entries.iter().any(|entry| {
            entry.kind == LogKind::Analysis
                && entry.operation == "analyze_track"
                && entry
                    .path
                    .as_deref()
                    .is_some_and(|value| value.ends_with("logged.mp3"))
        }));

        send(&mut state, Message::ApplyTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        let policy = state.preview.as_ref().expect("preview").policy;
        execute_preview_sync(&mut state, policy);
        let entries = LogBook::new(&log_path).read_recent(100).expect("read logs");
        assert!(
            entries
                .iter()
                .any(|entry| { entry.kind == LogKind::Change && entry.operation == "apply_track" })
        );

        let bad = files.path().join("broken.mp3");
        std::fs::write(&bad, b"not audio").expect("write bad");
        state.add_paths(std::slice::from_ref(&bad));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        assert_eq!(std::fs::read(&bad).expect("bad file"), b"not audio");
        let entries = LogBook::new(&log_path).read_recent(100).expect("read logs");
        assert!(entries.iter().any(|entry| {
            entry.kind == LogKind::Error
                && entry.operation == "analyze_track"
                && entry
                    .path
                    .as_deref()
                    .is_some_and(|value| value.ends_with("broken.mp3"))
        }));
        let _ = view(&state);
    }

    #[test]
    fn logs_can_be_disabled_filtered_and_cleared() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "log-toggle.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        send(
            &mut state,
            Message::Settings(SettingsMessage::LogsEnabled(false)),
        );
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let log_path = state.log_path.clone().expect("log path");
        assert!(!log_path.exists());
        send(&mut state, Message::OpenLogs);
        assert_eq!(state.dialog, DialogState::Logs);
        assert!(state.log_entries.is_empty());
        let _ = view(&state);

        send(
            &mut state,
            Message::Settings(SettingsMessage::LogsEnabled(true)),
        );
        state.record_log(
            LogKind::Analysis,
            "analyze_track",
            Some(&path),
            Some("ok"),
            None,
        );
        state.record_log(
            LogKind::Error,
            "session_load",
            None,
            Some("session_load_error"),
            Some("bad json"),
        );
        state.record_log(LogKind::Change, "undo", Some(&path), Some("undone"), None);
        send(&mut state, Message::RefreshLogs);
        assert_eq!(state.log_entries.len(), 3);
        send(&mut state, Message::LogFilterChanged(LogFilter::Error));
        let filtered: Vec<&LogEntry> = state
            .log_entries
            .iter()
            .filter(|entry| state.log_filter.matches(entry.kind))
            .collect();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].operation, "session_load");
        let _ = view(&state);

        send(&mut state, Message::RequestClearLogs);
        assert!(state.log_clear_confirm);
        assert!(log_path.exists());
        send(&mut state, Message::CancelClearLogs);
        assert!(!state.log_clear_confirm);
        send(&mut state, Message::RequestClearLogs);
        send(&mut state, Message::ConfirmClearLogs);
        assert!(!state.log_clear_confirm);
        assert!(state.log_entries.is_empty());
        assert!(!log_path.exists());
        assert!(state.status_message.is_some());
        let _ = view(&state);
    }

    #[test]
    fn log_write_failure_is_non_fatal() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_fixture(files.path(), "log-blocked.mp3");
        let (_dir, mut state) = test_state();
        let blocked = files.path().join("blocked-file");
        std::fs::write(&blocked, b"x").expect("write blocked");
        state.log_path = Some(blocked.join("gui.jsonl"));
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Analyzed, "error: {:?}", row.error);
        assert!(state.log_error.is_some());
        let _ = view(&state);
    }

    #[test]
    fn playlist_import_adds_valid_entries_and_reports_summary() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "playlist-track.mp3");
        let original = std::fs::read(&mp3).expect("original");
        let playlist = files.path().join("list.m3u");
        std::fs::write(
            &playlist,
            "playlist-track.mp3\nmissing.mp3\nhttps://example.com/a.mp3\n",
        )
        .expect("playlist");
        let bytes = std::fs::read(&playlist).expect("read playlist");
        let import = mp3gain_engine::parse_m3u(&bytes, &playlist).expect("parse");
        assert_eq!(import.entries.len(), 1);
        assert_eq!(import.skipped, 2);
        let (_dir, mut state) = test_state();
        let _ = update(
            &mut state,
            Message::PlaylistLoaded(Ok((playlist.clone(), import))),
        );
        drive_import(&mut state, vec![mp3.clone()]);
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].path, mp3);
        assert_eq!(std::fs::read(&mp3).expect("after import"), original);
        let message = state.status_message.as_deref().expect("status");
        assert!(message.contains(tr(state.lang(), "gui_playlist_added")));
        let _ = view(&state);

        let import =
            mp3gain_engine::parse_m3u(&std::fs::read(&playlist).expect("read playlist"), &playlist)
                .expect("parse again");
        let _ = update(&mut state, Message::PlaylistLoaded(Ok((playlist, import))));
        drive_import(&mut state, vec![mp3.clone()]);
        assert_eq!(state.rows.len(), 1);
        assert!(state.status_error.is_some());
        let _ = view(&state);
    }

    #[test]
    fn playlist_load_error_is_logged_and_localized() {
        let (_dir, mut state) = test_state();
        let _ = update(
            &mut state,
            Message::PlaylistLoaded(Err("bad playlist".to_string())),
        );
        let message = state.status_error.as_deref().expect("error");
        assert!(message.contains(tr(state.lang(), "gui_playlist_load_error")));
        let log_path = state.log_path.clone().expect("log path");
        let entries = LogBook::new(log_path).read_recent(20).expect("read logs");
        assert!(
            entries.iter().any(|entry| {
                entry.kind == LogKind::Error && entry.operation == "playlist_import"
            })
        );
        let _ = view(&state);
    }

    #[test]
    fn manual_groups_create_assign_rename_analyze_and_export() {
        let files = tempfile::tempdir().expect("files");
        let a = copy_fixture(files.path(), "manual-a.mp3");
        let b = copy_fixture(files.path(), "manual-b.mp3");
        let c = copy_fixture(files.path(), "manual-c.mp3");
        let original_a = std::fs::read(&a).expect("a bytes");
        let (_dir, mut state) = test_state();
        state.add_paths(&[a.clone(), b.clone(), c.clone()]);
        let id_a = state
            .rows
            .iter()
            .find(|row| row.path == a)
            .expect("a row")
            .id;
        let id_b = state
            .rows
            .iter()
            .find(|row| row.path == b)
            .expect("b row")
            .id;
        let id_c = state
            .rows
            .iter()
            .find(|row| row.path == c)
            .expect("c row")
            .id;

        send(
            &mut state,
            Message::AlbumGroupingChanged(AlbumGrouping::Manual),
        );
        assert_eq!(state.album_grouping, AlbumGrouping::Manual);
        send(&mut state, Message::OpenManualGroups);
        assert_eq!(state.dialog, DialogState::ManualGroups);
        let _ = view(&state);

        send(&mut state, Message::ManualGroupCreate);
        assert_eq!(
            state.manual_group_error.as_deref(),
            Some(tr(state.lang(), "gui_manual_group_empty_name"))
        );
        state.selected = BTreeSet::from([id_a, id_b]);
        send(
            &mut state,
            Message::ManualGroupNameChanged("Álbum A".to_string()),
        );
        send(&mut state, Message::ManualGroupCreate);
        assert_eq!(state.manual_groups.len(), 1);
        let group_id = state.manual_groups[0].id;
        assert_eq!(state.manual_groups[0].name, "Álbum A");
        assert_eq!(state.manual_groups[0].row_ids, BTreeSet::from([id_a, id_b]));
        assert!(state.manual_group_error.is_none());
        let _ = view(&state);

        send(
            &mut state,
            Message::ManualGroupNameEdited {
                group_id,
                value: "Álbum B".to_string(),
            },
        );
        send(&mut state, Message::ManualGroupRename(group_id));
        assert_eq!(state.manual_groups[0].name, "Álbum B");
        let row_a = state.rows.iter().find(|row| row.id == id_a).unwrap();
        assert_eq!(state.album_group_label(row_a), "Álbum B");
        assert_eq!(
            state.album_group_label(state.rows.iter().find(|row| row.id == id_c).unwrap()),
            tr(state.lang(), "gui_manual_group_ungrouped")
        );

        send(&mut state, Message::CloseDialog);
        assert_eq!(state.dialog, DialogState::None);
        state.selected = BTreeSet::from([id_a, id_b]);
        let job = build_analysis_job(&mut state, JobKind::AnalyzeAlbum).expect("album job");
        assert_eq!(job.groups.len(), 1);
        let group_ids: BTreeSet<u64> = job.groups[0].rows.iter().map(|(id, _)| *id).collect();
        assert_eq!(group_ids, BTreeSet::from([id_a, id_b]));
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        let row_a = state.rows.iter().find(|row| row.id == id_a).unwrap();
        let row_b = state.rows.iter().find(|row| row.id == id_b).unwrap();
        let row_c = state.rows.iter().find(|row| row.id == id_c).unwrap();
        assert!(row_a.album.is_some(), "a album: {:?}", row_a.error);
        assert!(row_b.album.is_some(), "b album: {:?}", row_b.error);
        assert!(row_a.track.is_some());
        assert!(row_c.album.is_none());
        assert_eq!(std::fs::read(&a).expect("a after"), original_a);

        let session = session_from_state(&state).expect("session");
        let entry_a = session
            .entries
            .iter()
            .find(|entry| entry.path == a)
            .expect("entry a");
        assert_eq!(entry_a.album_group.as_deref(), Some("Álbum B"));

        state.selected = BTreeSet::from([id_c]);
        send(&mut state, Message::ManualGroupAssign(group_id));
        assert!(state.manual_groups[0].row_ids.contains(&id_c));
        assert!(state.rows.iter().all(|row| row.album.is_none()));
        send(&mut state, Message::ManualGroupUnassign(group_id));
        assert!(!state.manual_groups[0].row_ids.contains(&id_c));
        assert_eq!(state.manual_groups[0].row_ids, BTreeSet::from([id_a, id_b]));

        state.selected.clear();
        let step = prepare_apply_preview(&mut state, JobKind::ApplyAlbum, true);
        assert!(matches!(step, PreviewStep::Failed));
        assert!(state.status_error.as_deref().is_some_and(|message| {
            message.contains(tr(state.lang(), "gui_manual_group_ungrouped_apply"))
        }));
        let _ = view(&state);
    }

    #[test]
    fn manual_group_validation_and_pruning_on_remove() {
        let files = tempfile::tempdir().expect("files");
        let a = copy_fixture(files.path(), "prune-a.mp3");
        let b = copy_fixture(files.path(), "prune-b.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[a, b.clone()]);
        let id_a = state.rows[0].id;
        let id_b = state.rows[1].id;
        send(
            &mut state,
            Message::AlbumGroupingChanged(AlbumGrouping::Manual),
        );

        send(&mut state, Message::AnalyzeAlbum);
        assert!(state.active_job.is_none());
        assert!(state.status_error.as_deref().is_some_and(|message| {
            message.contains(tr(state.lang(), "gui_manual_group_no_groups"))
        }));

        send(
            &mut state,
            Message::ManualGroupNameChanged("Uno".to_string()),
        );
        send(&mut state, Message::ManualGroupCreate);
        assert!(state.manual_groups.is_empty());
        assert!(state.manual_group_error.as_deref().is_some_and(|error| {
            error.contains(tr(state.lang(), "gui_manual_group_no_selection"))
        }));

        state.selected = BTreeSet::from([id_a]);
        send(
            &mut state,
            Message::ManualGroupNameChanged("Uno".to_string()),
        );
        send(&mut state, Message::ManualGroupCreate);
        assert_eq!(state.manual_groups.len(), 1);
        assert_eq!(state.manual_groups[0].name, "Uno");
        let group_id = state.manual_groups[0].id;

        send(
            &mut state,
            Message::ManualGroupNameEdited {
                group_id,
                value: "   ".to_string(),
            },
        );
        send(&mut state, Message::ManualGroupRename(group_id));
        assert_eq!(state.manual_groups[0].name, "Uno");
        assert!(state.manual_group_error.as_deref().is_some_and(|error| {
            error.contains(tr(state.lang(), "gui_manual_group_empty_name"))
        }));

        state.selected = BTreeSet::from([id_b]);
        send(
            &mut state,
            Message::ManualGroupNameChanged("Uno".to_string()),
        );
        send(&mut state, Message::ManualGroupCreate);
        assert_eq!(state.manual_groups.len(), 1);
        assert!(state.manual_group_error.as_deref().is_some_and(|error| {
            error.contains(tr(state.lang(), "gui_manual_group_duplicate"))
        }));

        state.selected = BTreeSet::from([id_a, id_b]);
        let job = build_analysis_job(&mut state, JobKind::AnalyzeAlbum).expect("job");
        assert_eq!(job.groups.len(), 1);
        assert_eq!(job.groups[0].rows.len(), 1);
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        let row_b = state.rows.iter().find(|row| row.id == id_b).unwrap();
        assert!(row_b.album.is_none());
        assert!(row_b.warnings.iter().any(|warning| {
            warning.contains(tr(state.lang(), "gui_manual_group_ungrouped_skipped"))
        }));

        state.selected = BTreeSet::from([id_a]);
        send(&mut state, Message::RemoveSelected);
        assert!(state.manual_groups.is_empty());

        state.selected.clear();
        state.add_paths(&[b]);
        let remaining = state.rows[0].id;
        state.selected = BTreeSet::from([remaining]);
        send(
            &mut state,
            Message::ManualGroupNameChanged("Dos".to_string()),
        );
        send(&mut state, Message::ManualGroupCreate);
        assert_eq!(state.manual_groups.len(), 1);
        send(&mut state, Message::ClearAll);
        assert!(state.manual_groups.is_empty());
        let _ = view(&state);
    }

    #[test]
    fn window_resize_tracks_runtime_width_for_table_reflow() {
        let (_dir, mut state) = test_state();
        assert!((state.window_width - 1200.0).abs() < 0.01);
        send(
            &mut state,
            Message::WindowResized(Size::new(1920.0, 1080.0)),
        );
        assert!((state.window_width - 1920.0).abs() < 0.01);
        assert!((state.settings.window.width - 1920.0).abs() < 0.01);
        send(&mut state, Message::WindowResized(Size::new(320.0, 200.0)));
        assert!((state.window_width - 1920.0).abs() < 0.01);
        assert!((state.settings.window.width - 1920.0).abs() < 0.01);
    }

    #[test]
    fn column_resize_clamps_persists_and_resets() {
        let (_dir, mut state) = test_state();
        let path = state.settings_path.clone().expect("path");
        send(&mut state, Message::PointerMoved(Point::new(100.0, 10.0)));
        send(
            &mut state,
            Message::ColumnResizeStarted {
                key: "status".to_string(),
                default_width: 100.0,
            },
        );
        assert!(state.column_resize.is_some());
        send(&mut state, Message::PointerMoved(Point::new(160.0, 10.0)));
        assert!((state.settings.column_widths["status"] - 160.0).abs() < 0.01);
        send(&mut state, Message::PointerMoved(Point::new(5000.0, 10.0)));
        assert_eq!(state.settings.column_widths["status"], 600.0);
        send(&mut state, Message::PointerMoved(Point::new(-5000.0, 10.0)));
        assert_eq!(state.settings.column_widths["status"], 60.0);
        send(&mut state, Message::PointerReleased);
        assert!(state.column_resize.is_none());
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.column_widths.get("status"), Some(&60.0));

        send(&mut state, Message::PointerMoved(Point::new(0.0, 10.0)));
        send(
            &mut state,
            Message::ColumnResizeStarted {
                key: "file".to_string(),
                default_width: 300.0,
            },
        );
        send(&mut state, Message::PointerMoved(Point::new(1000.0, 10.0)));
        assert_eq!(state.settings.column_widths["file"], 900.0);
        send(&mut state, Message::PointerReleased);
        assert_eq!(
            Settings::load_from(&path)
                .settings
                .column_widths
                .get("file"),
            Some(&900.0)
        );
        let _ = view(&state);

        send(&mut state, Message::ResetColumns);
        assert!(state.settings.column_widths.is_empty());
        assert!(Settings::load_from(&path).settings.column_widths.is_empty());
        assert_eq!(
            state.status_message.as_deref(),
            Some(tr(state.lang(), "gui_columns_reset"))
        );
        let _ = view(&state);
    }

    #[test]
    fn column_resize_first_move_without_pointer_does_not_jump() {
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::ColumnResizeStarted {
                key: "format".to_string(),
                default_width: 64.0,
            },
        );
        assert_eq!(
            state.column_resize.as_ref().map(|drag| drag.last_x),
            Some(None)
        );
        send(&mut state, Message::PointerMoved(Point::new(200.0, 0.0)));
        assert!(!state.settings.column_widths.contains_key("format"));
        send(&mut state, Message::PointerMoved(Point::new(250.0, 0.0)));
        assert_eq!(state.settings.column_widths["format"], 114.0);
        send(&mut state, Message::PointerReleased);
        let _ = view(&state);
    }

    #[test]
    fn max_no_clip_track_applies_maximum_steps_and_handles_negative_and_r128() {
        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "max-track.mp3",
        );
        let original = std::fs::read(&path).expect("original");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let track = state.rows[0].track.expect("track");
        let expected = max_track_no_clip_steps(&state, &track);
        assert!(expected >= 0);
        let peak = track.max_amplitude / 32_768.0;
        assert!(peak * 2.0_f64.powf(f64::from(expected) / 4.0) <= 1.0 + 1e-9);
        assert!(peak * 2.0_f64.powf(f64::from(expected + 1) / 4.0) > 1.0);

        send(&mut state, Message::MaxNoClipTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        let preview = state.preview.as_ref().expect("preview");
        assert!(preview.max_no_clip);
        assert!(!preview.has_clip);
        assert_eq!(preview.result.outcomes[0].1.applied_steps, Some(expected));
        let _ = view(&state);
        execute_preview_sync(&mut state, ClipPolicy::Allow);
        let row = &state.rows[0];
        assert_eq!(row.status, RowStatus::Applied);
        assert_eq!(row.applied_steps, Some(expected));
        assert_ne!(std::fs::read(&path).expect("changed"), original);

        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "clipping.mp3",
        );
        let (_dir2, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        let mut track = state.rows[0].track.expect("track");
        track.max_amplitude = 40_000.0;
        state.rows[0].track = Some(track);
        let expected = max_track_no_clip_steps(&state, &track);
        assert!(expected < 0);
        send(&mut state, Message::MaxNoClipTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        let preview = state.preview.as_ref().expect("preview");
        assert_eq!(preview.result.outcomes[0].1.applied_steps, Some(expected));
        send(&mut state, Message::CancelPreview);

        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "r128-max.mp3",
        );
        let (_dir3, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        finish_analysis(&mut state, JobKind::AnalyzeTrack);
        state.settings.analysis_mode = AnalysisModeSetting::EbuR128;
        let mut track = state.rows[0].track.expect("track");
        track.loudness = Some(mp3gain_core::LoudnessMetrics {
            integrated_lufs: Some(-10.0),
            loudness_range_lu: None,
            sample_peak: 0.4,
            true_peak: 0.8,
            true_peak_db: Some(20.0 * 0.8_f64.log10()),
        });
        state.rows[0].track = Some(track);
        let expected = max_track_no_clip_steps(&state, &track);
        assert_eq!(expected, 1);
        send(&mut state, Message::MaxNoClipTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        let preview = state.preview.as_ref().expect("preview r128");
        assert!(preview.r128);
        assert!(preview.max_no_clip);
        assert_eq!(preview.result.outcomes[0].1.applied_steps, Some(1));
        let _ = view(&state);
    }

    #[test]
    fn max_no_clip_album_and_auto_analysis_work() {
        let files = tempfile::tempdir().expect("files");
        let first = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "one.mp3",
        );
        let second =
            copy_named_fixture(files.path(), "real/mpeg1_44100_mono_cbr_64.mp3", "two.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(&[first, second]);
        finish_analysis(&mut state, JobKind::AnalyzeAlbum);
        let album = state.rows[0].album.expect("album");
        let expected = max_album_no_clip_steps(&state, &album);
        assert!(expected >= 0);
        send(&mut state, Message::MaxNoClipAlbum);
        assert_eq!(state.dialog, DialogState::Preview);
        let preview = state.preview.as_ref().expect("preview");
        assert!(preview.max_no_clip);
        assert!(!preview.has_clip);
        let steps: Vec<Option<i32>> = preview
            .result
            .outcomes
            .iter()
            .map(|(_, outcome)| outcome.applied_steps)
            .collect();
        assert_eq!(steps, vec![Some(expected), Some(expected)]);
        let _ = view(&state);
        send(&mut state, Message::CancelPreview);

        let files = tempfile::tempdir().expect("files");
        let path = copy_named_fixture(
            files.path(),
            "real/mpeg1_44100_stereo_cbr_128.mp3",
            "auto.mp3",
        );
        let (_dir2, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&path));
        let step = prepare_max_no_clip_preview(&mut state, false, false);
        let PreviewStep::Analyze(job) = step else {
            panic!("expected analysis step");
        };
        assert!(matches!(
            state.pending_message,
            Some(Message::MaxNoClipTrack)
        ));
        let result = workers::run_analysis_job(&job, &noop_emitter());
        send(&mut state, Message::JobEvent(JobEvent::Finished { result }));
        assert_eq!(state.dialog, DialogState::Preview);
        assert!(
            state
                .preview
                .as_ref()
                .is_some_and(|preview| preview.max_no_clip)
        );
        let _ = view(&state);
    }

    fn registry_snapshot() -> RegistrySnapshot {
        RegistrySnapshot::new(BTreeMap::from([
            ("NormalTarget".to_string(), "92,5".to_string()),
            ("AddSubFolders".to_string(), "False".to_string()),
            ("PreserveFileDate".to_string(), "True".to_string()),
            ("NoLayerCheck".to_string(), "True".to_string()),
            (
                "LanguageFile".to_string(),
                r"C:\MP3Gain\Español.mp3gain.ini".to_string(),
            ),
            ("ErrLog".to_string(), "err.log".to_string()),
            ("FormWidth".to_string(), "14250".to_string()),
            ("FormHeight".to_string(), "12000".to_string()),
            ("AlwaysOnTop".to_string(), "True".to_string()),
            ("Mystery".to_string(), "value".to_string()),
        ]))
    }

    #[test]
    fn registry_import_previews_selects_and_applies_settings_atomically() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "registry.mp3");
        let original = std::fs::read(&mp3).expect("original");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&mp3));
        let original_settings = state.settings.clone();

        send(
            &mut state,
            Message::RegistryImportLoaded(Ok(registry_snapshot())),
        );
        assert_eq!(state.dialog, DialogState::RegistryImport);
        assert_eq!(state.registry_rows.len(), 10);
        assert_eq!(state.registry_selected.len(), 7);
        assert!(!state.registry_selected.contains("AddSubFolders"));
        assert!(!state.registry_selected.contains("AlwaysOnTop"));
        assert!(!state.registry_selected.contains("Mystery"));
        let add_subfolders = state
            .registry_rows
            .iter()
            .find(|row| row.key == "AddSubFolders")
            .expect("fila AddSubFolders");
        assert_eq!(add_subfolders.status, RegistryImportStatus::Unsupported);
        let _ = view(&state);

        send(
            &mut state,
            Message::RegistryToggleRow("NormalTarget".to_string()),
        );
        assert!(!state.registry_selected.contains("NormalTarget"));
        send(
            &mut state,
            Message::RegistryToggleRow("AlwaysOnTop".to_string()),
        );
        assert!(!state.registry_selected.contains("AlwaysOnTop"));

        send(&mut state, Message::RegistrySelectNone);
        send(&mut state, Message::RegistryApply);
        assert!(state.registry_error.is_some());
        assert_eq!(state.dialog, DialogState::RegistryImport);
        assert_eq!(state.settings, original_settings);
        assert_eq!(std::fs::read(&mp3).expect("unchanged"), original);

        send(&mut state, Message::RegistrySelectAll);
        assert_eq!(state.registry_selected.len(), 7);
        let applied_message = tr(state.lang(), "gui_registry_applied").to_string();
        send(&mut state, Message::RegistryApply);
        assert_eq!(state.dialog, DialogState::None);
        assert_eq!(state.settings.target_volume_db, 92.5);
        assert!(state.settings.preserve_timestamps);
        assert!(state.settings.reckless);
        assert_eq!(state.settings.language, LanguageChoice::Es);
        assert!(state.settings.logs_enabled);
        assert_eq!(state.settings.window.width, 950.0);
        assert_eq!(state.settings.window.height, 800.0);
        assert_eq!(state.target_volume.db(), 92.5);
        assert_eq!(state.target_volume_input, "92.5");
        assert_eq!(state.status_message, Some(applied_message));
        assert_eq!(std::fs::read(&mp3).expect("unchanged"), original);

        let path = state.settings_path.clone().expect("path");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings, state.settings);
        let logs = LogBook::new(state.log_path.clone().expect("log path"))
            .read_recent(10)
            .expect("logs");
        assert!(
            logs.iter()
                .any(|entry| entry.operation == "registry_import" && entry.kind == LogKind::Change)
        );
    }

    #[test]
    fn registry_import_errors_are_reported_and_keep_state() {
        let (_dir, mut state) = test_state();
        let original_settings = state.settings.clone();
        send(
            &mut state,
            Message::RegistryImportLoaded(Err("acceso denegado".to_string())),
        );
        assert_eq!(state.dialog, DialogState::None);
        let status = state.status_error.clone().expect("status error");
        assert!(status.contains("acceso denegado"));
        assert!(status.contains(tr(state.lang(), "gui_registry_read_error")));
        assert_eq!(state.settings, original_settings);
        let logs = LogBook::new(state.log_path.clone().expect("log path"))
            .read_recent(10)
            .expect("logs");
        assert!(
            logs.iter()
                .any(|entry| entry.operation == "registry_import" && entry.kind == LogKind::Error)
        );

        let (_dir2, mut state) = test_state();
        send(
            &mut state,
            Message::RegistryImportLoaded(Ok(RegistrySnapshot::new(BTreeMap::from([(
                "NormalTarget".to_string(),
                "95.0".to_string(),
            )])))),
        );
        assert_eq!(state.dialog, DialogState::RegistryImport);
        let blocker = tempfile::tempdir().expect("blocker");
        let blocker_file = blocker.path().join("not-a-directory");
        std::fs::write(&blocker_file, b"x").expect("blocker file");
        state.settings_path = Some(blocker_file.join("settings.json"));
        send(&mut state, Message::RegistryApply);
        assert!(state.registry_error.is_some());
        assert_eq!(state.dialog, DialogState::RegistryImport);
        assert_eq!(state.settings.target_volume_db, 89.0);
        assert!(!state.registry_rows.is_empty());

        state.settings_path = None;
        send(&mut state, Message::RegistryApply);
        assert_eq!(
            state.registry_error.as_deref(),
            Some(tr(state.lang(), "gui_registry_apply_error"))
        );
        assert_eq!(state.dialog, DialogState::RegistryImport);

        send(&mut state, Message::CloseDialog);
        assert_eq!(state.dialog, DialogState::None);
        assert!(state.registry_rows.is_empty());
        assert!(state.registry_selected.is_empty());
        assert!(state.registry_error.is_none());
    }

    fn legacy_analysis_fixture(dir: &Path) -> (PathBuf, PathBuf, Vec<u8>) {
        let mp3 = copy_fixture(dir, "legacy-import.mp3");
        let original = std::fs::read(&mp3).expect("original");
        let metadata = std::fs::metadata(&mp3).expect("metadata");
        let analysis_path = dir.join("legacy.m3g");
        let line = format!(
            "\".\", \"legacy-import.mp3\", ?, {}, 16384.0, -5.0, -4.0\r\n",
            metadata.len()
        );
        std::fs::write(&analysis_path, line).expect("analysis");
        (mp3, analysis_path, original)
    }

    #[test]
    fn legacy_analysis_import_marks_rows_requires_preview_and_rejects_r128() {
        let files = tempfile::tempdir().expect("files");
        let (mp3, analysis_path, original) = legacy_analysis_fixture(files.path());
        let import = mp3gain_engine::load_legacy_analysis(&analysis_path, ParseOptions::default())
            .expect("import");
        let (_dir, mut state) = test_state();
        let legacy_paths: Vec<PathBuf> = import
            .tracks
            .iter()
            .map(|entry| entry.path.clone())
            .collect();

        send(
            &mut state,
            Message::LegacyAnalysisLoaded(Ok((analysis_path.clone(), import))),
        );
        drive_import(&mut state, legacy_paths);
        assert_eq!(state.rows.len(), 1);
        let row = &state.rows[0];
        assert_eq!(
            std::fs::canonicalize(&row.path).expect("resolver"),
            std::fs::canonicalize(&mp3).expect("resolver")
        );
        assert_eq!(row.track.expect("track").gain_db, -5.0);
        assert_eq!(row.album.expect("album").gain_db, -4.0);
        assert!(row.track_gain_known);
        assert!(row.effective_track.is_some());
        assert!(row.legacy_imported);
        assert_eq!(row.status, RowStatus::Analyzed);
        assert!(state.selected.contains(&row.id));
        let status = state.status_message.clone().expect("status");
        assert!(status.contains(tr(state.lang(), "gui_legacy_imported")));
        assert!(status.contains(tr(state.lang(), "gui_legacy_album_accepted")));
        assert_eq!(std::fs::read(&mp3).expect("unchanged"), original);
        let _ = view(&state);
        let logs = LogBook::new(state.log_path.clone().expect("log path"))
            .read_recent(10)
            .expect("logs");
        assert!(logs.iter().any(|entry| {
            entry.operation == "legacy_analysis_import" && entry.kind == LogKind::Analysis
        }));

        send(&mut state, Message::ApplyTrack);
        assert_eq!(state.dialog, DialogState::Preview);
        assert_eq!(std::fs::read(&mp3).expect("unchanged"), original);
        send(&mut state, Message::CancelPreview);

        let row_id = state.rows[0].id;
        state.clear_analysis_for(&[row_id]);
        assert!(!state.rows[0].legacy_imported);
        assert!(state.rows[0].track.is_none());

        state.settings.analysis_mode = AnalysisModeSetting::EbuR128;
        send(&mut state, Message::ImportLegacyAnalysis);
        assert_eq!(
            state.status_error.as_deref(),
            Some(tr(state.lang(), "gui_legacy_import_r128_rejected"))
        );
        let import = mp3gain_engine::load_legacy_analysis(&analysis_path, ParseOptions::default())
            .expect("import");
        send(
            &mut state,
            Message::LegacyAnalysisLoaded(Ok((analysis_path, import))),
        );
        assert_eq!(
            state.status_error.as_deref(),
            Some(tr(state.lang(), "gui_legacy_import_r128_rejected"))
        );
        assert_eq!(state.dialog, DialogState::None);
        assert!(!state.rows[0].legacy_imported);

        let (_dir2, mut busy_state) = test_state();
        busy_state.active_job = Some(ActiveJob {
            kind: JobKind::AnalyzeTrack,
            cancel: CancelToken::new(),
            row_ids: Vec::new(),
            progress: Arc::new(ProgressTracker::new()),
        });
        send(&mut busy_state, Message::ImportLegacyAnalysis);
        assert_eq!(
            busy_state.status_error.as_deref(),
            Some(tr(busy_state.lang(), "gui_legacy_import_busy"))
        );

        let (_dir3, mut error_state) = test_state();
        send(
            &mut error_state,
            Message::LegacyAnalysisLoaded(Err("archivo roto".to_string())),
        );
        let error = error_state.status_error.clone().expect("error");
        assert!(error.contains(tr(error_state.lang(), "gui_legacy_import_error")));
        assert!(error.contains("archivo roto"));
    }

    #[test]
    fn files_import_reports_phases_and_updates_rows_in_batches() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "phase-track.mp3");
        let aac = copy_named_fixture(files.path(), "aac/aac_stereo_44100_tagged.m4a", "phase.m4a");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FilesChosen(vec![mp3.clone(), aac.clone()]),
        );
        assert!(state.is_busy());
        assert_eq!(
            state.import_progress(),
            Some(ImportProgress::Adding { done: 0, total: 2 })
        );
        let _ = view(&state);
        let events = collect_import_events(&mut state, vec![mp3.clone(), aac.clone()]);
        assert!(matches!(
            events.first(),
            Some(ImportEvent::Progress(ImportProgress::Adding {
                done: 0,
                total: 2
            }))
        ));
        assert!(matches!(
            events.last(),
            Some(ImportEvent::Finished { cancelled: false })
        ));
        let mut saw_rows = false;
        let mut saw_metadata = false;
        let mut saw_reading = false;
        for event in events {
            send(&mut state, Message::ImportEvent(event.clone()));
            match event {
                ImportEvent::Progress(ImportProgress::Adding { done, total }) => {
                    assert_eq!(
                        state.import_progress(),
                        Some(ImportProgress::Adding { done, total })
                    );
                }
                ImportEvent::Progress(ImportProgress::ReadingTags { done, total }) => {
                    saw_reading = true;
                    assert_eq!(
                        state.import_progress(),
                        Some(ImportProgress::ReadingTags { done, total })
                    );
                    let _ = view(&state);
                }
                ImportEvent::Rows { rows, .. } if !rows.is_empty() => {
                    saw_rows = true;
                    assert!(state.is_busy());
                    assert!(!state.rows.is_empty());
                }
                ImportEvent::Metadata { .. } => {
                    saw_metadata = true;
                    assert!(state.is_busy());
                }
                ImportEvent::Finished { .. } => {
                    assert!(!state.is_busy());
                    assert!(state.import.is_none());
                }
                _ => {}
            }
        }
        assert!(saw_rows && saw_reading && saw_metadata);
        assert_eq!(state.rows.len(), 2);
        assert_eq!(state.rows[0].path, mp3);
        assert_eq!(state.rows[1].path, aac);
        assert!(state.rows[0].size.is_some());
        assert_eq!(state.rows[1].format, Some(AudioFormat::Aac));
        assert!(state.rows[1].tag_info.is_some());
        assert!(state.status_error.is_none());
        let _ = view(&state);
    }

    #[test]
    fn files_import_reports_unsupported_path_and_ignores_duplicates() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "duplicate-track.mp3");
        let txt = files.path().join("notes.txt");
        std::fs::write(&txt, b"x").expect("txt");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&mp3));
        send(&mut state, Message::FilesChosen(vec![mp3.clone()]));
        drive_import(&mut state, vec![mp3.clone()]);
        assert_eq!(state.rows.len(), 1);
        send(&mut state, Message::FilesChosen(vec![txt.clone()]));
        drive_import(&mut state, vec![txt.clone()]);
        assert_eq!(state.rows.len(), 1);
        let error = state.status_error.as_deref().expect("error");
        assert!(error.contains(tr(state.lang(), "gui_unsupported_file")));
        assert!(error.contains(&txt.display().to_string()));
    }

    #[test]
    fn cancel_import_rolls_back_only_new_rows_and_reports_cancelled() {
        let files = tempfile::tempdir().expect("files");
        let existing = copy_fixture(files.path(), "existing-keep.mp3");
        let first = copy_fixture(files.path(), "new-one.mp3");
        let second = copy_fixture(files.path(), "new-two.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&existing));
        let existing_id = state.rows[0].id;
        send(
            &mut state,
            Message::FilesChosen(vec![first.clone(), second.clone()]),
        );
        let events = collect_import_events(&mut state, vec![first.clone(), second.clone()]);
        for event in events {
            if !matches!(event, ImportEvent::Finished { .. }) {
                send(&mut state, Message::ImportEvent(event));
            }
        }
        assert_eq!(state.rows.len(), 3);
        let added_ids: Vec<u64> = state
            .rows
            .iter()
            .filter(|row| row.id != existing_id)
            .map(|row| row.id)
            .collect();
        assert_eq!(added_ids.len(), 2);
        state.selected.extend(added_ids);
        send(&mut state, Message::CancelJob);
        assert!(
            state
                .import
                .as_ref()
                .is_some_and(|import| import.cancelling)
        );
        send(
            &mut state,
            Message::ImportEvent(ImportEvent::Finished { cancelled: true }),
        );
        assert!(!state.is_busy());
        assert!(state.import.is_none());
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].id, existing_id);
        assert!(state.selected.is_empty());
        let message = state.status_message.as_deref().expect("status");
        assert!(message.starts_with(tr(state.lang(), "gui_import_cancelled")));
        assert!(state.status_error.is_none());
    }

    #[test]
    fn cancel_import_before_rows_leaves_list_unchanged() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "cancel-track.mp3");
        let (_dir, mut state) = test_state();
        send(&mut state, Message::FilesChosen(vec![mp3.clone()]));
        assert!(state.is_busy());
        send(&mut state, Message::CancelJob);
        let events = collect_import_events(&mut state, vec![mp3]);
        for event in events {
            send(&mut state, Message::ImportEvent(event));
        }
        assert!(state.rows.is_empty());
        assert!(!state.is_busy());
        let message = state.status_message.as_deref().expect("status");
        assert!(message.starts_with(tr(state.lang(), "gui_import_cancelled")));
    }

    #[test]
    fn import_blocks_conflicting_actions_until_finished() {
        let files = tempfile::tempdir().expect("files");
        let existing = copy_fixture(files.path(), "busy-existing.mp3");
        let added = copy_fixture(files.path(), "busy-added.mp3");
        let dropped = copy_fixture(files.path(), "busy-dropped.mp3");
        let (_dir, mut state) = test_state();
        state.add_paths(std::slice::from_ref(&existing));
        state.select_all();
        send(&mut state, Message::FilesChosen(vec![added.clone()]));
        assert!(state.is_busy());
        let phase = state.import_progress();
        send(&mut state, Message::RemoveSelected);
        assert_eq!(state.rows.len(), 1);
        send(&mut state, Message::ClearAll);
        assert_eq!(state.rows.len(), 1);
        send(&mut state, Message::FileDropped(dropped.clone()));
        assert_eq!(state.import_progress(), phase);
        send(&mut state, Message::ImportPlaylist);
        assert_eq!(state.import_progress(), phase);
        send(&mut state, Message::AnalyzeTrack);
        assert!(state.active_job.is_none());
        drive_import(&mut state, vec![added.clone()]);
        assert!(!state.is_busy());
        assert_eq!(state.rows.len(), 2);
        send(&mut state, Message::RemoveSelected);
        assert_eq!(state.rows.len(), 1);
    }

    #[test]
    fn folder_scan_shows_scanning_then_adding_phases() {
        let files = tempfile::tempdir().expect("files");
        let mp3 = copy_fixture(files.path(), "folder-phase.mp3");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderPicked(Some(files.path().to_path_buf())),
        );
        assert_eq!(
            state.import_progress(),
            Some(ImportProgress::Scanning { found: 0 })
        );
        assert!(state.is_busy());
        send(
            &mut state,
            Message::ImportEvent(ImportEvent::Progress(ImportProgress::Scanning { found: 1 })),
        );
        assert_eq!(
            state.import_progress(),
            Some(ImportProgress::Scanning { found: 1 })
        );
        let _ = view(&state);
        send(&mut state, Message::ImportTick);
        assert_eq!(state.import.as_ref().expect("import").tick, 1);
        send(
            &mut state,
            Message::FolderChosen {
                root: files.path().to_path_buf(),
                files: vec![mp3.clone()],
                skipped: Vec::new(),
            },
        );
        assert_eq!(
            state.import_progress(),
            Some(ImportProgress::Adding { done: 0, total: 1 })
        );
        drive_import(&mut state, vec![mp3.clone()]);
        assert!(!state.is_busy());
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].path, mp3);
    }

    #[test]
    fn cancel_during_folder_scan_clears_import_state() {
        let files = tempfile::tempdir().expect("files");
        let (_dir, mut state) = test_state();
        send(
            &mut state,
            Message::FolderPicked(Some(files.path().to_path_buf())),
        );
        send(&mut state, Message::CancelJob);
        assert!(
            state
                .import
                .as_ref()
                .is_some_and(|import| import.cancelling)
        );
        send(
            &mut state,
            Message::ImportEvent(ImportEvent::Finished { cancelled: true }),
        );
        assert!(!state.is_busy());
        assert!(state.rows.is_empty());
        assert_eq!(
            state.status_message.as_deref(),
            Some(tr(state.lang(), "gui_import_cancelled"))
        );
    }

    #[test]
    fn window_settings_include_the_ui_logo_as_icon() {
        let (_dir, state) = test_state();
        let icon = state
            .window_settings()
            .icon
            .expect("la ventana debe incluir el icono de la aplicación");
        let (rgba, size) = icon.into_raw();
        assert_eq!((size.width, size.height), (256, 256));
        assert_eq!(rgba.len(), 256 * 256 * 4);
    }
}
