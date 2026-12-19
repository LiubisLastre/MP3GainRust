//! Tipos de trabajos en segundo plano y eventos que la GUI consume.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use mp3gain_core::{AlbumAnalysis, AudioFormat, Error, Progress, StreamInfo, TrackAnalysis};
use mp3gain_engine::{EffectiveGain, FileStatus, OutcomeWarning, ReplayGainInfo};

/// Tipo de trabajo ejecutado por la GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// Análisis de pista.
    AnalyzeTrack,
    /// Análisis de álbum.
    AnalyzeAlbum,
    /// Análisis solo de amplitud máxima.
    AnalyzePeak,
    /// Aplicar ganancia de pista.
    ApplyTrack,
    /// Aplicar ganancia de álbum.
    ApplyAlbum,
    /// Aplicar ganancia constante.
    ConstantGain,
    /// Deshacer cambios.
    Undo,
    /// Borrar etiquetas de ganancia.
    DeleteTags,
}

impl JobKind {
    /// `true` si el trabajo es de análisis.
    #[must_use]
    pub const fn is_analysis(self) -> bool {
        matches!(
            self,
            Self::AnalyzeTrack | Self::AnalyzeAlbum | Self::AnalyzePeak
        )
    }

    /// `true` si el trabajo escribe en archivos.
    #[must_use]
    pub const fn writes_files(self) -> bool {
        !self.is_analysis()
    }
}

/// Información de formato y flujo detectada para una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RowFormatInfo {
    /// Formato de alto nivel detectado por contenido.
    pub format: Option<AudioFormat>,
    /// Información del flujo cuando el backend puede validarla sin decodificar.
    pub stream: Option<StreamInfo>,
}

/// Fallo de una fila ya convertido a texto o variante localizable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiFailure {
    /// Error del motor convertido a texto.
    Engine(String),
    /// Clipping rechazado por política.
    ClipError,
    /// No hay información de undo.
    NoUndo,
    /// Formato de etiqueta `none` no válido.
    TagFormatNone,
    /// Falló el análisis de álbum.
    AlbumAnalysisFailed,
    /// Falta análisis previo.
    AnalysisNeeded,
    /// Operación cancelada.
    Cancelled,
    /// Archivo protegido con DRM.
    Drm,
    /// Apple Lossless (ALAC) no soportado.
    Alac,
    /// HE-AAC/SBR no soportado.
    HeAac,
    /// El archivo contiene más de un track de audio.
    MultiAudio,
    /// El archivo no contiene muestras de audio.
    NoSamples,
    /// La ganancia saldría del rango 0–255.
    GainRange,
    /// Ganancia por canal no permitida.
    InvalidChannelGain,
    /// Layout de canales no soportado por el modo de análisis (R128).
    UnsupportedLayout,
    /// Contenedor inválido, corrupto o truncado.
    InvalidContainer,
    /// Formato no soportado.
    UnsupportedFormat,
    /// No se encontraron frames MP3 válidos.
    NoValidFrames,
    /// Frame MP3 truncado.
    TruncatedFrame,
}

impl UiFailure {
    /// Convierte un error del motor en la variante localizable de la GUI.
    #[must_use]
    pub(crate) fn from_error(error: &Error) -> Self {
        match error {
            Error::Cancelled => Self::Cancelled,
            Error::DrmProtected => Self::Drm,
            Error::AlacUnsupported => Self::Alac,
            Error::HeAacUnsupported => Self::HeAac,
            Error::MultipleAudioTracks => Self::MultiAudio,
            Error::NoAudioSamples => Self::NoSamples,
            Error::GainOutOfRange => Self::GainRange,
            Error::InvalidChannelGain => Self::InvalidChannelGain,
            Error::UnsupportedChannelLayout(_) => Self::UnsupportedLayout,
            Error::InvalidContainer(_) => Self::InvalidContainer,
            Error::UnsupportedFormat(_) => Self::UnsupportedFormat,
            Error::NoValidFrames => Self::NoValidFrames,
            Error::TruncatedFrame { .. } => Self::TruncatedFrame,
            other => Self::Engine(other.to_string()),
        }
    }
}

/// Resultado por fila de un trabajo.
#[derive(Debug, Clone)]
pub struct UiOutcome {
    /// Estado final según el motor.
    pub status: FileStatus,
    /// Análisis de pista resultante.
    pub track: Option<TrackAnalysis>,
    /// Información del flujo detectado, si el backend la conoce.
    pub stream: Option<StreamInfo>,
    /// Ganancia efectiva de pista.
    pub effective_track: Option<EffectiveGain>,
    /// Análisis de álbum resultante.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de álbum.
    pub effective_album: Option<EffectiveGain>,
    /// Información de etiqueta resultante.
    pub tag_info: Option<ReplayGainInfo>,
    /// Pasos aplicados o planificados.
    pub applied_steps: Option<i32>,
    /// Avisos estructurados.
    pub warnings: Vec<OutcomeWarning>,
    /// Fallo, si lo hay.
    pub failure: Option<UiFailure>,
}

/// Resumen de un trabajo para mostrar al usuario.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct JobSummary {
    /// Archivos procesados sin error.
    pub processed: usize,
    /// Archivos omitidos por clipping.
    pub skipped: usize,
    /// Errores.
    pub errors: usize,
    /// Archivos cancelados.
    pub cancelled: usize,
    /// Avisos.
    pub warnings: usize,
}

/// Resultado completo de un trabajo.
#[derive(Debug)]
pub struct UiBatchResult {
    /// Tipo de trabajo.
    pub kind: JobKind,
    /// Resultados por identificador de fila.
    pub outcomes: Vec<(u64, UiOutcome)>,
    /// Análisis de álbum si aplica.
    pub album: Option<AlbumAnalysis>,
    /// Ganancia efectiva de álbum si aplica.
    pub effective_album: Option<EffectiveGain>,
    /// Pasos uniformes aplicados a ambos canales (ganancia constante).
    pub uniform_steps: Option<i32>,
    /// Resumen del trabajo.
    pub summary: JobSummary,
}

/// Estado de progreso compartido entre un trabajador y la GUI.
///
/// El trabajador registra aquí el último progreso de cada fila sin emitir un
/// mensaje por evento; la GUI drena los cambios con un temporizador de baja
/// frecuencia. Así la cola de mensajes no se satura cuando el análisis es muy
/// rápido (por ejemplo el análisis de solo peak) y los clics del usuario, como
/// "Detener", se atienden de inmediato.
#[derive(Debug, Default)]
pub struct ProgressTracker {
    dirty: Mutex<BTreeMap<u64, Progress>>,
}

impl ProgressTracker {
    /// Crea un tracker vacío.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra el progreso de una fila.
    ///
    /// Si la fila ya tenía un progreso pendiente de aplicar, se reemplaza:
    /// a la interfaz solo le interesa el estado más reciente.
    pub fn record(&self, row_id: u64, progress: Progress) {
        let mut dirty = self.lock();
        dirty.insert(row_id, progress);
    }

    /// Devuelve los progresos pendientes en orden de identificador y los limpia.
    #[must_use]
    pub fn take_dirty(&self) -> Vec<(u64, Progress)> {
        let mut dirty = self.lock();
        std::mem::take(&mut *dirty).into_iter().collect()
    }

    /// `true` si hay progreso pendiente de drenar.
    #[must_use]
    pub fn has_pending(&self) -> bool {
        !self.lock().is_empty()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, Progress>> {
        self.dirty
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Eventos emitidos por los trabajadores.
///
/// El progreso intra-archivo no viaja como evento: se consulta a través de
/// [`ProgressTracker`] para no saturar el bucle de eventos de la GUI.
#[derive(Debug, Clone)]
pub enum JobEvent {
    /// Un trabajo arrancó.
    Started {
        /// Tipo de trabajo.
        kind: JobKind,
        /// Total de archivos.
        total_files: usize,
    },
    /// Un trabajo terminó.
    Finished {
        /// Resultado completo.
        result: Arc<UiBatchResult>,
    },
    /// Un trabajo falló de forma global.
    Failed {
        /// Tipo de trabajo.
        kind: JobKind,
        /// Mensaje de error.
        message: String,
    },
}

/// Fase visible de una importación en curso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportPhase {
    /// Descubrimiento recursivo de archivos en una carpeta.
    Scanning,
    /// Validación, deduplicación y detección de formato por archivo.
    Adding,
    /// Lectura de etiquetas ReplayGain y metadatos de flujo.
    ReadingTags,
    /// Carga y escaneo de un archivo de análisis legado `.m3g`/`.csv`.
    Legacy,
}

/// Instantánea de progreso de una importación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportProgress {
    /// Descubrimiento de carpeta con `found` archivos de audio encontrados.
    Scanning {
        /// Archivos de audio encontrados hasta el momento.
        found: usize,
    },
    /// Ingesta de archivos validados sobre un total conocido.
    Adding {
        /// Entradas de origen procesadas.
        done: usize,
        /// Total de entradas de origen.
        total: usize,
    },
    /// Lectura de etiquetas y metadatos sobre un total conocido.
    ReadingTags {
        /// Filas procesadas.
        done: usize,
        /// Total de filas aceptadas.
        total: usize,
    },
    /// Carga de un análisis legado; el total es `None` hasta leer el archivo.
    Legacy {
        /// Entradas procesadas.
        done: usize,
        /// Total de entradas cuando ya se conoce.
        total: Option<usize>,
    },
}

impl ImportProgress {
    /// Fase visible asociada al progreso.
    #[must_use]
    pub const fn phase(self) -> ImportPhase {
        match self {
            Self::Scanning { .. } => ImportPhase::Scanning,
            Self::Adding { .. } => ImportPhase::Adding,
            Self::ReadingTags { .. } => ImportPhase::ReadingTags,
            Self::Legacy { .. } => ImportPhase::Legacy,
        }
    }

    /// Fracción completada en `0.0..=1.0` si se conoce el total.
    #[must_use]
    pub fn fraction(self) -> Option<f32> {
        match self {
            Self::Scanning { .. } => None,
            Self::Adding { done, total } | Self::ReadingTags { done, total } => {
                fraction_from_counts(done, total)
            }
            Self::Legacy { done, total } => {
                total.and_then(|total| fraction_from_counts(done, total))
            }
        }
    }
}

fn fraction_from_counts(done: usize, total: usize) -> Option<f32> {
    (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0))
}

/// Fila validada durante la importación, lista para insertarse en la lista.
#[derive(Debug, Clone)]
pub struct ImportRow {
    /// Ruta original del archivo.
    pub path: PathBuf,
    /// Clave canónica usada para deduplicar.
    pub key: String,
    /// Formato de alto nivel detectado por contenido.
    pub format: Option<AudioFormat>,
    /// Tamaño en bytes al validar la ruta.
    pub size: Option<u64>,
    /// Fecha de modificación al validar la ruta.
    pub modified: Option<SystemTime>,
}

/// Etiquetas y metadatos leídos para una fila importada.
#[derive(Debug, Clone)]
pub struct ImportRowMetadata {
    /// Etiquetas ReplayGain encontradas con alguna ganancia.
    pub tags: Option<ReplayGainInfo>,
    /// Formato y flujo detectados.
    pub format: RowFormatInfo,
}

/// Eventos emitidos por el trabajador de importación.
#[derive(Debug, Clone)]
pub enum ImportEvent {
    /// Progreso de la fase activa.
    Progress(ImportProgress),
    /// Lote de filas validadas y rutas rechazadas.
    Rows {
        /// Filas aceptadas en orden de entrada.
        rows: Vec<ImportRow>,
        /// Rutas rechazadas por no ser archivos soportados.
        rejected: Vec<PathBuf>,
    },
    /// Lote de metadatos en el mismo orden que las filas emitidas.
    Metadata {
        /// Actualizaciones de etiquetas y formato.
        updates: Vec<ImportRowMetadata>,
    },
    /// La importación terminó, cancelada o completa.
    Finished {
        /// `true` si se detuvo por cancelación.
        cancelled: bool,
    },
}
