//! Trabajos en segundo plano de la GUI: diálogos nativos, escaneo de carpetas,
//! carga de etiquetas y análisis de audio. Los resultados vuelven como
//! [`Message`] a través de un stream de Iced.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::channel::mpsc::UnboundedSender;
use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, CancelToken, EditOptions, Error, ParseOptions, Progress,
    ProgressCallback, TargetLoudness, TrackAnalysis, WorkControl,
};
use mp3gain_engine::{
    AnalysisBatch, AnalysisRequest, ApplyRequest, BatchControl, BatchProgressCallback, ClipPolicy,
    ConstantGainRequest, EffectiveGain, FileFailure, FileOutcome, FileStatus, FormatRegistry,
    GainRangePolicy, PrecomputedAnalysis, ReplayGainInfo, Session, TagDeleteRequest, TagFormat,
    TargetVolume, UndoRequest, analyze_paths_with_formats, apply_constant_gain_batch_with_formats,
    apply_gain_batch_with_formats, load_legacy_analysis_with_control,
    tag_delete_batch_with_formats, undo_batch_with_formats,
};

use crate::app::Message;
use crate::formats;
use crate::job::{
    ImportEvent, ImportProgress, ImportRow, ImportRowMetadata, JobEvent, JobKind, JobSummary,
    ProgressTracker, RowFormatInfo, UiBatchResult, UiFailure, UiOutcome,
};

/// Emisor de eventos de un trabajo en segundo plano.
pub type JobEmitter = Arc<dyn Fn(JobEvent) + Send + Sync>;

/// Subcarpeta que no se pudo leer durante el escaneo de una carpeta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderScanIssue {
    /// Ruta de la subcarpeta omitida.
    pub path: PathBuf,
    /// Causa legible del error de lectura.
    pub error: String,
}

/// Informe del escaneo de una carpeta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderScan {
    /// Archivos de audio encontrados en orden determinista.
    pub files: Vec<PathBuf>,
    /// Subcarpetas omitidas por errores de lectura.
    pub skipped: Vec<FolderScanIssue>,
}

/// Resultado de un escaneo de carpeta con control de cancelación.
pub(crate) enum FolderScanOutcome {
    /// Recorrido completo.
    Completed(FolderScan),
    /// Recorrido cancelado antes de terminar.
    Cancelled,
}

/// Grupo de filas que se analiza como una unidad (un álbum en modo álbum).
#[derive(Debug, Clone)]
pub struct AnalysisGroup {
    /// Filas del grupo (`id`, ruta) en orden determinista.
    pub rows: Vec<(u64, PathBuf)>,
}

/// Solicitud de un trabajo de análisis para la GUI.
#[derive(Debug, Clone)]
pub struct AnalysisJob {
    /// Tipo de análisis (`AnalyzeTrack`, `AnalyzeAlbum` o `AnalyzePeak`).
    pub kind: JobKind,
    /// Grupos de filas a analizar; los modos pista y peak usan un solo grupo.
    ///
    /// En modo álbum los grupos son independientes y se reparte `jobs` entre
    /// ellos; dentro de cada grupo el motor también usa hasta `jobs` hilos.
    pub groups: Vec<AnalysisGroup>,
    /// Concurrencia máxima de análisis (pista y álbum).
    pub jobs: usize,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
    /// Volumen objetivo para calcular las ganancias efectivas en modo clásico.
    pub target_volume: TargetVolume,
    /// Modo de análisis activo.
    pub analysis_mode: AnalysisMode,
    /// Sonoridad objetivo para calcular las ganancias efectivas en R128.
    pub target_loudness: TargetLoudness,
    /// Token de cancelación compartido con el trabajador.
    pub cancel: CancelToken,
    /// Progreso compartido que la GUI drena con un temporizador.
    pub progress: Arc<ProgressTracker>,
}

impl AnalysisJob {
    /// Total de archivos incluidos en el trabajo.
    #[must_use]
    pub fn total_files(&self) -> usize {
        self.groups.iter().map(|group| group.rows.len()).sum()
    }
}

/// Ejecuta `work` en un hilo y convierte los mensajes enviados por
/// `UnboundedSender` en un stream de Iced.
fn spawn_stream<F>(work: F) -> Task<Message>
where
    F: FnOnce(UnboundedSender<Message>) + Send + 'static,
{
    let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
    thread::spawn(move || work(sender));
    Task::stream(receiver)
}

/// Ejecuta un trabajo en segundo plano y envía `Message::JobTick` cada 100 ms
/// mientras haya progreso pendiente de drenar.
///
/// El progreso del trabajo se registra en un [`ProgressTracker`] y la GUI lo
/// drena al recibir cada tick. Así la frecuencia de actualización queda
/// acotada y los análisis muy rápidos (como el de solo peak) no inundan el
/// bucle de eventos ni retrasan acciones del usuario como "Detener".
fn spawn_job_stream<F>(progress: Arc<ProgressTracker>, work: F) -> Task<Message>
where
    F: FnOnce(UnboundedSender<Message>) + Send + 'static,
{
    spawn_stream(move |sender| {
        let stop = Arc::new(AtomicBool::new(false));
        let tick_sender = sender.clone();
        let tick_stop = Arc::clone(&stop);
        let ticker = thread::spawn(move || {
            while !tick_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                if tick_stop.load(Ordering::Relaxed) {
                    break;
                }
                if progress.has_pending() {
                    let _ = tick_sender.unbounded_send(Message::JobTick);
                }
            }
        });
        work(sender);
        stop.store(true, Ordering::Relaxed);
        let _ = ticker.join();
    })
}

fn configured_dialog(start_dir: Option<PathBuf>) -> rfd::FileDialog {
    let mut dialog = rfd::FileDialog::new();
    if let Some(dir) = start_dir.filter(|dir| dir.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog
}

/// Abre el diálogo nativo de selección de archivos de audio (MP3 y AAC/M4A).
pub fn pick_files_task(start_dir: Option<PathBuf>) -> Task<Message> {
    spawn_stream(move |sender| {
        let files = configured_dialog(start_dir)
            .add_filter("Audio (MP3, AAC/M4A)", &["mp3", "m4a", "mp4", "m4v"])
            .pick_files()
            .unwrap_or_default();
        let _ = sender.unbounded_send(Message::FilesChosen(files));
    })
}

/// Abre el diálogo nativo de selección de carpeta y devuelve la ruta elegida.
pub fn pick_folder_task(start_dir: Option<PathBuf>) -> Task<Message> {
    spawn_stream(move |sender| {
        let folder = configured_dialog(start_dir).pick_folder();
        let _ = sender.unbounded_send(Message::FolderPicked(folder));
    })
}

/// Escanea una carpeta de forma recursiva con progreso y cancelación.
///
/// Mientras dura el escaneo emite `ImportTick` cada 100 ms para animar la
/// barra indeterminada de la GUI.
pub fn scan_folder_task(root: PathBuf, cancel: CancelToken) -> Task<Message> {
    spawn_stream(move |sender| {
        let stop = Arc::new(AtomicBool::new(false));
        let tick_sender = sender.clone();
        let tick_stop = Arc::clone(&stop);
        let ticker = thread::spawn(move || {
            while !tick_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                if tick_stop.load(Ordering::Relaxed) {
                    break;
                }
                let _ = tick_sender.unbounded_send(Message::ImportTick);
            }
        });
        let progress_sender = sender.clone();
        let mut on_progress = move |found: usize| {
            let _ = progress_sender.unbounded_send(Message::ImportEvent(ImportEvent::Progress(
                ImportProgress::Scanning { found },
            )));
        };
        let outcome = collect_audio_files_with_control(&root, &cancel, &mut on_progress);
        stop.store(true, Ordering::Relaxed);
        let _ = ticker.join();
        match outcome {
            Ok(FolderScanOutcome::Completed(scan)) => {
                if cancel.is_cancelled() {
                    let _ = sender.unbounded_send(Message::ImportEvent(ImportEvent::Finished {
                        cancelled: true,
                    }));
                } else {
                    let _ = sender.unbounded_send(Message::FolderChosen {
                        root,
                        files: scan.files,
                        skipped: scan.skipped,
                    });
                }
            }
            Ok(FolderScanOutcome::Cancelled) => {
                let _ = sender.unbounded_send(Message::ImportEvent(ImportEvent::Finished {
                    cancelled: true,
                }));
            }
            Err(error) => {
                let _ = sender.unbounded_send(Message::FolderScanFailed(error.to_string()));
            }
        }
    })
}

/// Abre el diálogo nativo para importar una lista M3U/M3U8.
pub fn pick_playlist_task(start_dir: Option<PathBuf>) -> Task<Message> {
    spawn_stream(move |sender| {
        let Some(path) = configured_dialog(start_dir)
            .add_filter("M3U playlist", &["m3u", "m3u8"])
            .pick_file()
        else {
            return;
        };
        let _ = sender.unbounded_send(playlist_message(&path));
    })
}

/// Carga una lista M3U/M3U8 en segundo plano (arrastrar y soltar).
pub fn load_playlist_task(path: PathBuf) -> Task<Message> {
    spawn_stream(move |sender| {
        let _ = sender.unbounded_send(playlist_message(&path));
    })
}

fn playlist_message(path: &Path) -> Message {
    match mp3gain_engine::load_m3u(path) {
        Ok(import) => Message::PlaylistLoaded(Ok((path.to_path_buf(), import))),
        Err(error) => Message::PlaylistLoaded(Err(format!("{}: {error}", path.display()))),
    }
}

/// Abre el diálogo nativo para importar un análisis legado `.m3g`/`.csv`.
pub fn pick_legacy_analysis_task(start_dir: Option<PathBuf>) -> Task<Message> {
    spawn_stream(move |sender| {
        let path = configured_dialog(start_dir)
            .add_filter("Classic MP3Gain analysis (.m3g, .csv)", &["m3g", "csv"])
            .pick_file();
        let _ = sender.unbounded_send(Message::LegacyAnalysisPicked(path));
    })
}

/// Carga un análisis legado `.m3g`/`.csv` en segundo plano con progreso y
/// cancelación.
pub fn load_legacy_analysis_task(path: PathBuf, cancel: CancelToken) -> Task<Message> {
    spawn_stream(move |sender| {
        let progress_sender = sender.clone();
        let callback: ProgressCallback = Arc::new(move |progress: Progress| {
            let done = usize::try_from(progress.done).unwrap_or(usize::MAX);
            let total = progress
                .total
                .map(|total| usize::try_from(total).unwrap_or(usize::MAX));
            let _ = progress_sender.unbounded_send(Message::ImportEvent(ImportEvent::Progress(
                ImportProgress::Legacy { done, total },
            )));
        });
        let control = WorkControl::new(cancel.clone(), Some(callback));
        match load_legacy_analysis_with_control(&path, ParseOptions::default(), &control) {
            Ok(import) => {
                if cancel.is_cancelled() {
                    let _ = sender.unbounded_send(Message::ImportEvent(ImportEvent::Finished {
                        cancelled: true,
                    }));
                } else {
                    let _ =
                        sender.unbounded_send(Message::LegacyAnalysisLoaded(Ok((path, import))));
                }
            }
            Err(Error::Cancelled) => {
                let _ = sender.unbounded_send(Message::ImportEvent(ImportEvent::Finished {
                    cancelled: true,
                }));
            }
            Err(error) => {
                let _ = sender.unbounded_send(Message::LegacyAnalysisLoaded(Err(format!(
                    "{}: {error}",
                    path.display()
                ))));
            }
        }
    })
}

fn save_dialog_task(
    content: String,
    file_name: &'static str,
    extension: &'static str,
    message: fn(PathBuf) -> Message,
) -> Task<Message> {
    spawn_stream(move |sender| {
        let filter = extension.to_ascii_uppercase();
        let dialog = rfd::FileDialog::new()
            .add_filter(filter.as_str(), &[extension])
            .set_file_name(file_name);
        if let Some(path) = dialog.save_file() {
            match fs::write(&path, content.as_bytes()) {
                Ok(()) => {
                    let _ = sender.unbounded_send(message(path));
                }
                Err(error) => {
                    let _ = sender.unbounded_send(Message::StatusError(error.to_string()));
                }
            }
        }
    })
}

/// Abre el diálogo nativo para exportar los resultados en JSON.
pub fn save_export_task(content: String, extension: &'static str) -> Task<Message> {
    let file_name = if extension == "csv" {
        "mp3gain-results.csv"
    } else {
        "mp3gain-results.json"
    };
    save_dialog_task(content, file_name, extension, Message::ExportSaved)
}

/// Abre el diálogo nativo para guardar la sesión de análisis.
pub fn save_session_task(content: String) -> Task<Message> {
    save_dialog_task(
        content,
        "mp3gain-session.json",
        "json",
        Message::SessionSaved,
    )
}

/// Abre el diálogo nativo y carga una sesión JSON validada.
pub fn load_session_task() -> Task<Message> {
    spawn_stream(|sender| {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        let message = match Session::load(&path) {
            Ok(session) => Message::SessionLoaded(Ok(session)),
            Err(error) => Message::SessionLoaded(Err(error.to_string())),
        };
        let _ = sender.unbounded_send(message);
    })
}

/// Metadatos leídos para un lote de filas de la GUI.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub(crate) struct LoadedRowMetadata {
    /// Etiquetas ReplayGain por identificador de fila.
    pub tags: Vec<(u64, Option<ReplayGainInfo>)>,
    /// Formato y flujo detectados por identificador de fila.
    pub formats: Vec<(u64, RowFormatInfo)>,
}

/// Lee etiquetas ReplayGain y valida el flujo de una fila con el registro
/// mixto MP3+AAC.
fn load_row_metadata_one(registry: &FormatRegistry, path: &Path) -> ImportRowMetadata {
    let backend = registry.detect(path).ok();
    let detected_format = backend.as_ref().map(|backend| backend.format());
    let stream = backend
        .as_ref()
        .and_then(|backend| backend.validate(path).ok());
    let tags = backend
        .as_ref()
        .and_then(|backend| {
            let resolved = backend.resolve_tag_format(path, TagFormat::Auto).ok()?;
            backend.read_replaygain(path, resolved).ok()
        })
        .filter(ReplayGainInfo::has_any_gain);
    ImportRowMetadata {
        tags,
        format: RowFormatInfo {
            format: stream.map(|stream| stream.format).or(detected_format),
            stream,
        },
    }
}

/// Lee etiquetas ReplayGain y valida el flujo de cada fila con el registro
/// mixto MP3+AAC.
///
/// Es síncrono para poder probarse sin Iced ni hilos adicionales.
#[cfg(test)]
#[must_use]
pub(crate) fn load_row_metadata(rows: &[(u64, PathBuf)]) -> LoadedRowMetadata {
    let registry = formats::registry();
    let mut tags = Vec::with_capacity(rows.len());
    let mut format_info = Vec::with_capacity(rows.len());
    for (id, path) in rows {
        let loaded = load_row_metadata_one(&registry, path);
        tags.push((*id, loaded.tags));
        format_info.push((*id, loaded.format));
    }
    LoadedRowMetadata {
        tags,
        formats: format_info,
    }
}

/// Clave canónica de una ruta usada para deduplicar (minúsculas en Windows).
#[must_use]
pub(crate) fn path_key(path: &Path) -> String {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut key = canonical.to_string_lossy().into_owned();
    if cfg!(windows) {
        key.make_ascii_lowercase();
    }
    key
}

/// Tamaño por defecto de lote de importación.
pub const IMPORT_BATCH_SIZE: usize = 100;

/// Intervalo máximo por defecto entre lotes de importación.
pub const IMPORT_BATCH_INTERVAL: Duration = Duration::from_millis(50);

/// Solicitud de importación de una lista de rutas.
#[derive(Debug, Clone)]
pub struct ImportJob {
    /// Rutas de origen en orden de entrada.
    pub paths: Vec<PathBuf>,
    /// Claves canónicas ya presentes en la lista de la GUI.
    pub existing_keys: BTreeSet<String>,
    /// Token de cancelación compartido.
    pub cancel: CancelToken,
    /// Tamaño máximo de lote de filas o de metadatos.
    pub batch_size: usize,
    /// Intervalo máximo entre lotes.
    pub batch_interval: Duration,
}

impl ImportJob {
    /// Crea un trabajo con lotes por defecto.
    #[must_use]
    pub fn new(paths: Vec<PathBuf>, existing_keys: BTreeSet<String>, cancel: CancelToken) -> Self {
        Self {
            paths,
            existing_keys,
            cancel,
            batch_size: IMPORT_BATCH_SIZE,
            batch_interval: IMPORT_BATCH_INTERVAL,
        }
    }
}

/// Emisor de eventos de importación.
pub type ImportEmitter = Arc<dyn Fn(ImportEvent) + Send + Sync>;

/// Lanza un trabajo de importación en segundo plano.
pub fn import_paths_task(job: ImportJob) -> Task<Message> {
    spawn_stream(move |sender| {
        let emit: ImportEmitter = Arc::new(move |event| {
            let _ = sender.unbounded_send(Message::ImportEvent(event));
        });
        run_import_job(&job, &emit);
    })
}

/// Ejecuta un trabajo de importación completo: valida rutas, detecta formato y
/// lee etiquetas y metadatos, emitiendo lotes y progreso.
///
/// Es síncrono para poder probarse sin Iced ni hilos adicionales.
pub fn run_import_job(job: &ImportJob, emit: &ImportEmitter) {
    let registry = formats::registry();
    let total = job.paths.len();
    emit(ImportEvent::Progress(ImportProgress::Adding {
        done: 0,
        total,
    }));
    if job.cancel.is_cancelled() {
        emit(ImportEvent::Finished { cancelled: true });
        return;
    }
    let mut seen = job.existing_keys.clone();
    let mut accepted: Vec<PathBuf> = Vec::new();
    let mut rows: Vec<ImportRow> = Vec::new();
    let mut rejected: Vec<PathBuf> = Vec::new();
    let mut last_emit = Instant::now();
    for (index, path) in job.paths.iter().enumerate() {
        if job.cancel.is_cancelled() {
            emit(ImportEvent::Finished { cancelled: true });
            return;
        }
        if !formats::is_supported_extension(path) {
            rejected.push(path.clone());
        } else if let Ok(metadata) = fs::metadata(path) {
            if metadata.is_file() {
                let key = path_key(path);
                if seen.insert(key.clone()) {
                    let format = formats::detect_format_with(&registry, path);
                    accepted.push(path.clone());
                    rows.push(ImportRow {
                        path: path.clone(),
                        key,
                        format,
                        size: Some(metadata.len()),
                        modified: metadata.modified().ok(),
                    });
                }
            } else {
                rejected.push(path.clone());
            }
        } else {
            rejected.push(path.clone());
        }
        let done = index + 1;
        let flush = rows.len() >= job.batch_size
            || rejected.len() >= job.batch_size
            || last_emit.elapsed() >= job.batch_interval
            || done == total;
        if flush {
            if !rows.is_empty() || !rejected.is_empty() {
                emit(ImportEvent::Rows {
                    rows: std::mem::take(&mut rows),
                    rejected: std::mem::take(&mut rejected),
                });
            }
            emit(ImportEvent::Progress(ImportProgress::Adding {
                done,
                total,
            }));
            last_emit = Instant::now();
        }
    }
    let accepted_total = accepted.len();
    if accepted_total > 0 {
        emit(ImportEvent::Progress(ImportProgress::ReadingTags {
            done: 0,
            total: accepted_total,
        }));
        let mut updates: Vec<ImportRowMetadata> = Vec::new();
        let mut last_emit = Instant::now();
        for (index, path) in accepted.iter().enumerate() {
            if job.cancel.is_cancelled() {
                emit(ImportEvent::Finished { cancelled: true });
                return;
            }
            updates.push(load_row_metadata_one(&registry, path));
            let done = index + 1;
            if updates.len() >= job.batch_size
                || last_emit.elapsed() >= job.batch_interval
                || done == accepted_total
            {
                emit(ImportEvent::Metadata {
                    updates: std::mem::take(&mut updates),
                });
                emit(ImportEvent::Progress(ImportProgress::ReadingTags {
                    done,
                    total: accepted_total,
                }));
                last_emit = Instant::now();
            }
        }
    }
    emit(ImportEvent::Finished { cancelled: false });
}

/// Lanza un trabajo de análisis en segundo plano y devuelve sus eventos como
/// mensajes de la GUI.
pub fn analyze_task(job: AnalysisJob) -> Task<Message> {
    let progress = Arc::clone(&job.progress);
    spawn_job_stream(progress, move |sender| {
        let emit: JobEmitter = Arc::new(move |event| {
            let _ = sender.unbounded_send(Message::JobEvent(event));
        });
        let _ = run_analysis_job(&job, &emit);
    })
}

/// Ejecuta un trabajo de análisis completo, emitiendo `Started` y `Finished`.
///
/// El progreso intra-archivo se registra en [`AnalysisJob::progress`] y la GUI
/// lo drena con un temporizador. Es síncrono para poder probarse sin Iced ni
/// hilos adicionales.
#[must_use]
pub fn run_analysis_job(job: &AnalysisJob, emit: &JobEmitter) -> Arc<UiBatchResult> {
    emit(JobEvent::Started {
        kind: job.kind,
        total_files: job.total_files(),
    });
    let result = Arc::new(run_analysis(job));
    emit(JobEvent::Finished {
        result: Arc::clone(&result),
    });
    result
}

fn run_analysis(job: &AnalysisJob) -> UiBatchResult {
    let album_mode = job.kind == JobKind::AnalyzeAlbum;
    let peak_only = job.kind == JobKind::AnalyzePeak;
    let single_group = job.groups.len() == 1;
    let registry = formats::registry();
    let mut outcomes = Vec::with_capacity(job.total_files());
    let mut album = None;
    let mut effective_album = None;

    for outcome in run_groups(job, album_mode, peak_only, &registry) {
        if single_group && album_mode {
            album = outcome.album;
            effective_album = outcome.effective_album;
        }
        outcomes.extend(outcome.outcomes);
    }

    let summary = summarize_outcomes(&outcomes);
    UiBatchResult {
        kind: job.kind,
        outcomes,
        album,
        effective_album,
        uniform_steps: None,
        summary,
    }
}

/// Ejecuta los grupos de análisis respetando el límite de concurrencia.
///
/// Los grupos de álbum son independientes entre sí. Si hay varios grupos y
/// `jobs > 1`, se reparte el presupuesto de concurrencia entre grupos y, cuando
/// hay más grupos que trabajadores, cada grupo se procesa de forma secuencial
/// para evitar anidar hilos en exceso. Los resultados se devuelven siempre en
/// el orden original de los grupos.
fn run_groups(
    job: &AnalysisJob,
    album_mode: bool,
    peak_only: bool,
    registry: &FormatRegistry,
) -> Vec<GroupOutcome> {
    let count = job.groups.len();
    let budget = job.jobs.max(1);
    if count <= 1 || budget <= 1 || !album_mode {
        return job
            .groups
            .iter()
            .map(|group| run_group(job, group, budget, album_mode, peak_only, registry))
            .collect();
    }

    let mut results: BTreeMap<usize, GroupOutcome> = BTreeMap::new();
    let next = AtomicUsize::new(0);
    let (sender, receiver) = mpsc::channel::<(usize, GroupOutcome)>();
    thread::scope(|scope| {
        if count >= budget {
            for _ in 0..budget {
                let sender = sender.clone();
                let next = &next;
                scope.spawn(move || {
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count {
                            break;
                        }
                        let outcome =
                            run_group(job, &job.groups[index], 1, album_mode, peak_only, registry);
                        if sender.send((index, outcome)).is_err() {
                            break;
                        }
                    }
                });
            }
        } else {
            for (index, group) in job.groups.iter().enumerate() {
                let per_group = budget / count + usize::from(index < budget % count);
                let sender = sender.clone();
                scope.spawn(move || {
                    let outcome = run_group(
                        job,
                        group,
                        per_group.max(1),
                        album_mode,
                        peak_only,
                        registry,
                    );
                    let _ = sender.send((index, outcome));
                });
            }
        }
        drop(sender);
        for (index, outcome) in receiver {
            results.insert(index, outcome);
        }
    });
    results.into_values().collect()
}

struct GroupOutcome {
    outcomes: Vec<(u64, UiOutcome)>,
    album: Option<AlbumAnalysis>,
    effective_album: Option<EffectiveGain>,
}

fn run_group(
    job: &AnalysisJob,
    group: &AnalysisGroup,
    jobs: usize,
    album_mode: bool,
    peak_only: bool,
    registry: &FormatRegistry,
) -> GroupOutcome {
    let row_ids: Vec<u64> = group.rows.iter().map(|(id, _)| *id).collect();
    let control = BatchControl::new()
        .with_cancel(job.cancel.clone())
        .with_progress(tracker_progress_callback(
            Arc::new(row_ids),
            Arc::clone(&job.progress),
        ));
    let request = AnalysisRequest {
        paths: group.rows.iter().map(|(_, path)| path.clone()).collect(),
        album_mode,
        peak_only,
        jobs,
        parse_options: job.parse_options,
        target_volume: job.target_volume,
        analysis_mode: job.analysis_mode,
        target_loudness: job.target_loudness,
    };
    let AnalysisBatch {
        album,
        effective_album,
        tracks,
        effective_tracks,
    } = analyze_paths_with_formats(&request, &control, registry);
    let album_failed = album_mode && !control.is_cancelled() && album.is_none();
    let mut outcomes = Vec::with_capacity(group.rows.len());
    for (((row_id, _), track_result), effective_track) in
        group.rows.iter().zip(tracks).zip(effective_tracks)
    {
        let mut failure = match &track_result {
            Ok(_) => None,
            Err(error) => Some(UiFailure::from_error(error)),
        };
        if failure.is_none() && album_failed {
            failure = Some(UiFailure::AlbumAnalysisFailed);
        }
        let status = if failure.is_some() {
            FileStatus::Error
        } else {
            FileStatus::Ok
        };
        let stream = track_result.as_ref().ok().and_then(|track| track.stream);
        outcomes.push((
            *row_id,
            UiOutcome {
                status,
                track: track_result.ok(),
                stream,
                effective_track,
                album: if album_mode { album } else { None },
                effective_album: if album_mode { effective_album } else { None },
                tag_info: None,
                applied_steps: None,
                warnings: Vec::new(),
                failure,
            },
        ));
    }
    GroupOutcome {
        outcomes,
        album,
        effective_album,
    }
}

/// Calcula el resumen de una lista de resultados.
#[must_use]
pub(crate) fn summarize_outcomes(outcomes: &[(u64, UiOutcome)]) -> JobSummary {
    let mut summary = JobSummary::default();
    for (_, outcome) in outcomes {
        if matches!(outcome.failure, Some(UiFailure::Cancelled)) {
            summary.cancelled += 1;
        } else if outcome.failure.is_some() {
            summary.errors += 1;
        } else if outcome.status == FileStatus::Skipped {
            summary.skipped += 1;
        } else {
            summary.processed += 1;
        }
        summary.warnings += outcome.warnings.len();
    }
    summary
}

/// Convierte el fallo del motor a la variante de la GUI.
fn convert_failure(failure: &FileFailure) -> UiFailure {
    match failure {
        FileFailure::Engine(error) => UiFailure::from_error(error),
        FileFailure::ClipError => UiFailure::ClipError,
        FileFailure::NoUndo => UiFailure::NoUndo,
        FileFailure::TagFormatNone => UiFailure::TagFormatNone,
        FileFailure::AlbumAnalysisFailed => UiFailure::AlbumAnalysisFailed,
        FileFailure::AnalysisNeeded => UiFailure::AnalysisNeeded,
    }
}

/// Convierte el resultado de un archivo del motor al modelo de la GUI.
#[must_use]
pub(crate) fn outcome_from_file(file: &FileOutcome) -> UiOutcome {
    UiOutcome {
        status: file.status,
        track: file.track,
        stream: file
            .stream
            .or_else(|| file.track.and_then(|track| track.stream)),
        effective_track: file.effective_track,
        album: file.album,
        effective_album: file.effective_album,
        tag_info: file.tag_info,
        applied_steps: file.applied_steps,
        warnings: file.warnings.clone(),
        failure: file.error.as_ref().map(convert_failure),
    }
}

/// Callback de progreso que solo registra el último estado por fila.
///
/// No emite mensajes: la GUI drena el tracker con un temporizador, de modo que
/// la frecuencia de actualización no depende de la velocidad del motor.
fn tracker_progress_callback(
    row_ids: Arc<Vec<u64>>,
    tracker: Arc<ProgressTracker>,
) -> BatchProgressCallback {
    Arc::new(move |index: usize, progress: Progress| {
        let Some(&row_id) = row_ids.get(index) else {
            return;
        };
        tracker.record(row_id, progress);
    })
}

/// Grupo de filas de una aplicación con su análisis precomputado.
#[derive(Debug, Clone)]
pub(crate) struct ApplyGroupJob {
    /// Filas del grupo (`id`, ruta).
    pub rows: Vec<(u64, PathBuf)>,
    /// Análisis de pista por fila.
    pub tracks: Vec<Option<TrackAnalysis>>,
    /// Análisis de álbum del grupo.
    pub album: Option<AlbumAnalysis>,
    /// Pasos explícitos para ganancia máxima sin clipping.
    pub steps_override: Option<Vec<i32>>,
}

/// Trabajo de escritura o modificación de etiquetas de la GUI.
#[derive(Debug, Clone)]
pub(crate) enum MutationJob {
    /// Aplicar ganancia de pista o de álbum por grupos.
    Apply {
        /// Si se aplica la ganancia de álbum.
        album_mode: bool,
        /// Grupos a procesar (uno en modo pista).
        groups: Vec<ApplyGroupJob>,
    },
    /// Aplicar una ganancia constante por canal.
    Constant {
        /// Filas a procesar.
        rows: Vec<(u64, PathBuf)>,
        /// Pasos para el canal izquierdo.
        left_steps: i32,
        /// Pasos para el canal derecho.
        right_steps: i32,
    },
    /// Deshacer cambios usando las etiquetas de undo.
    Undo {
        /// Filas a procesar.
        rows: Vec<(u64, PathBuf)>,
    },
    /// Borrar las etiquetas de ganancia.
    DeleteTags {
        /// Filas a procesar.
        rows: Vec<(u64, PathBuf)>,
    },
}

impl MutationJob {
    /// Tipo de trabajo asociado.
    #[must_use]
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

    /// Identificadores de fila incluidos en el trabajo, en orden.
    #[must_use]
    pub(crate) fn row_ids(&self) -> Vec<u64> {
        match self {
            Self::Apply { groups, .. } => groups
                .iter()
                .flat_map(|group| group.rows.iter().map(|(id, _)| *id))
                .collect(),
            Self::Constant { rows, .. } | Self::Undo { rows } | Self::DeleteTags { rows } => {
                rows.iter().map(|(id, _)| *id).collect()
            }
        }
    }

    /// Total de archivos del trabajo.
    #[must_use]
    pub(crate) fn total_files(&self) -> usize {
        self.row_ids().len()
    }
}

/// Opciones comunes de un trabajo de mutación.
#[derive(Debug, Clone)]
pub(crate) struct MutationOptions {
    /// Volumen objetivo activo en modo clásico.
    pub target_volume: TargetVolume,
    /// Modo de análisis activo.
    pub analysis_mode: AnalysisMode,
    /// Sonoridad objetivo activa en modo R128.
    pub target_loudness: TargetLoudness,
    /// Política de clipping elegida.
    pub clip_policy: ClipPolicy,
    /// Formato de etiqueta configurado.
    pub tag_format: TagFormat,
    /// Si se crea copia de seguridad.
    pub backup: bool,
    /// Si se crea copia de seguridad automática solo para AAC.
    pub backup_aac: bool,
    /// Opciones de edición.
    pub edit_options: EditOptions,
    /// Opciones del parser MP3.
    pub parse_options: ParseOptions,
    /// Concurrencia para análisis auxiliares.
    pub jobs: usize,
    /// Token de cancelación compartido.
    pub cancel: CancelToken,
    /// Progreso compartido que la GUI drena con un temporizador.
    pub progress: Arc<ProgressTracker>,
}

/// Lanza un trabajo de mutación en segundo plano.
pub(crate) fn mutation_task(job: MutationJob, options: MutationOptions) -> Task<Message> {
    let progress = Arc::clone(&options.progress);
    spawn_job_stream(progress, move |sender| {
        let emit: JobEmitter = Arc::new(move |event| {
            let _ = sender.unbounded_send(Message::JobEvent(event));
        });
        let _ = run_mutation_job(&job, &options, &emit);
    })
}

/// Ejecuta un trabajo de mutación completo, emitiendo eventos de progreso.
#[must_use]
pub(crate) fn run_mutation_job(
    job: &MutationJob,
    options: &MutationOptions,
    emit: &JobEmitter,
) -> Arc<UiBatchResult> {
    let kind = job.kind();
    emit(JobEvent::Started {
        kind,
        total_files: job.total_files(),
    });
    let mut outcomes = Vec::with_capacity(job.total_files());
    let mut album = None;
    let mut effective_album = None;
    let mut uniform_steps = None;
    let registry = formats::registry();
    match job {
        MutationJob::Apply { album_mode, groups } => {
            for group in groups {
                let row_ids: Vec<u64> = group.rows.iter().map(|(id, _)| *id).collect();
                let paths: Vec<PathBuf> = group.rows.iter().map(|(_, path)| path.clone()).collect();
                let (tag_format, _) = formats::effective_tag_format(options.tag_format, &paths);
                let control = BatchControl::new()
                    .with_cancel(options.cancel.clone())
                    .with_progress(tracker_progress_callback(
                        Arc::new(row_ids),
                        Arc::clone(&options.progress),
                    ));
                let request = ApplyRequest {
                    paths,
                    album_mode: *album_mode,
                    target_volume: options.target_volume,
                    analysis_mode: options.analysis_mode,
                    target_loudness: options.target_loudness,
                    clip_policy: options.clip_policy,
                    range_policy: GainRangePolicy::Clamp,
                    tag_format,
                    dry_run: false,
                    backup: options.backup,
                    backup_aac: options.backup_aac,
                    jobs: options.jobs,
                    edit_options: options.edit_options,
                    parse_options: options.parse_options,
                    precomputed: Some(PrecomputedAnalysis {
                        tracks: group.tracks.clone(),
                        album: group.album,
                    }),
                    steps_override: group.steps_override.clone(),
                };
                let batch = apply_gain_batch_with_formats(&request, &control, &registry);
                for ((row_id, _), file) in group.rows.iter().zip(&batch.files) {
                    outcomes.push((*row_id, outcome_from_file(file)));
                }
                if groups.len() == 1 && *album_mode {
                    album = batch.album;
                    effective_album = batch.effective_album;
                }
            }
        }
        MutationJob::Constant {
            rows,
            left_steps,
            right_steps,
        } => {
            let row_ids: Vec<u64> = rows.iter().map(|(id, _)| *id).collect();
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let (tag_format, _) = formats::effective_tag_format(options.tag_format, &paths);
            let control = BatchControl::new()
                .with_cancel(options.cancel.clone())
                .with_progress(tracker_progress_callback(
                    Arc::new(row_ids),
                    Arc::clone(&options.progress),
                ));
            let request = ConstantGainRequest {
                paths,
                left_steps: *left_steps,
                right_steps: *right_steps,
                range_policy: GainRangePolicy::Clamp,
                tag_format,
                dry_run: false,
                backup: options.backup,
                backup_aac: options.backup_aac,
                edit_options: options.edit_options,
                parse_options: options.parse_options,
            };
            let batch = apply_constant_gain_batch_with_formats(&request, &control, &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, outcome_from_file(file)));
            }
            uniform_steps = (*left_steps == *right_steps).then_some(*left_steps);
        }
        MutationJob::Undo { rows } => {
            let row_ids: Vec<u64> = rows.iter().map(|(id, _)| *id).collect();
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let (tag_format, _) = formats::effective_tag_format(options.tag_format, &paths);
            let control = BatchControl::new()
                .with_cancel(options.cancel.clone())
                .with_progress(tracker_progress_callback(
                    Arc::new(row_ids),
                    Arc::clone(&options.progress),
                ));
            let request = UndoRequest {
                paths,
                tag_format,
                dry_run: false,
                backup: options.backup,
                backup_aac: options.backup_aac,
                edit_options: options.edit_options,
                parse_options: options.parse_options,
            };
            let batch = undo_batch_with_formats(&request, &control, &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, outcome_from_file(file)));
            }
        }
        MutationJob::DeleteTags { rows } => {
            let row_ids: Vec<u64> = rows.iter().map(|(id, _)| *id).collect();
            let paths: Vec<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
            let requested = if options.tag_format == TagFormat::None {
                TagFormat::Auto
            } else {
                options.tag_format
            };
            let (tag_format, _) = formats::effective_tag_format(requested, &paths);
            let control = BatchControl::new()
                .with_cancel(options.cancel.clone())
                .with_progress(tracker_progress_callback(
                    Arc::new(row_ids),
                    Arc::clone(&options.progress),
                ));
            let request = TagDeleteRequest {
                paths,
                tag_format,
                dry_run: false,
                backup: options.backup,
                backup_aac: options.backup_aac,
                edit_options: options.edit_options,
                parse_options: options.parse_options,
            };
            let batch = tag_delete_batch_with_formats(&request, &control, &registry);
            for ((row_id, _), file) in rows.iter().zip(&batch.files) {
                outcomes.push((*row_id, outcome_from_file(file)));
            }
        }
    }
    let summary = summarize_outcomes(&outcomes);
    let result = Arc::new(UiBatchResult {
        kind,
        outcomes,
        album,
        effective_album,
        uniform_steps,
        summary,
    });
    emit(JobEvent::Finished {
        result: Arc::clone(&result),
    });
    result
}

/// Devuelve los archivos de audio soportados encontrados en `root` de forma
/// recursiva, notificando el número de encontrados y comprobando cancelación.
///
/// Un error al leer la carpeta raíz es fatal; los errores en subcarpetas se
/// registran como omitidos y el resto del árbol se sigue recorriendo. No se
/// atraviesan enlaces simbólicos ni junctions/reparse points para evitar
/// ciclos y duplicados.
pub(crate) fn collect_audio_files_with_control(
    root: &Path,
    cancel: &CancelToken,
    on_progress: &mut dyn FnMut(usize),
) -> std::io::Result<FolderScanOutcome> {
    const PROGRESS_EVERY: usize = 100;
    const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    let mut visited = 0usize;
    let mut last_emit = Instant::now();
    while let Some(directory) = pending.pop() {
        if cancel.is_cancelled() {
            return Ok(FolderScanOutcome::Cancelled);
        }
        let read_dir = match fs::read_dir(&directory) {
            Ok(read_dir) => read_dir,
            Err(error) if directory == root => return Err(error),
            Err(error) => {
                skipped.push(FolderScanIssue {
                    path: directory,
                    error: error.to_string(),
                });
                continue;
            }
        };
        let mut entries = Vec::new();
        for entry in read_dir {
            match entry {
                Ok(entry) => entries.push(entry.path()),
                Err(error) => skipped.push(FolderScanIssue {
                    path: directory.clone(),
                    error: error.to_string(),
                }),
            }
        }
        entries.sort();
        for path in entries {
            if cancel.is_cancelled() {
                return Ok(FolderScanOutcome::Cancelled);
            }
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            let file_type = metadata.file_type();
            if is_traversable_dir(&metadata) {
                pending.push(path);
            } else if file_type.is_file() && formats::is_discovery_extension(&path) {
                files.push(path);
            }
            visited += 1;
            if visited % PROGRESS_EVERY == 0 || last_emit.elapsed() >= PROGRESS_INTERVAL {
                on_progress(files.len());
                last_emit = Instant::now();
            }
        }
    }
    files.sort();
    skipped.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.error.cmp(&right.error))
    });
    skipped.dedup();
    on_progress(files.len());
    Ok(FolderScanOutcome::Completed(FolderScan { files, skipped }))
}

/// Devuelve los archivos de audio soportados encontrados en `root` de forma
/// recursiva.
#[cfg(test)]
fn collect_audio_files(root: &Path) -> std::io::Result<FolderScan> {
    let cancel = CancelToken::new();
    match collect_audio_files_with_control(root, &cancel, &mut |_| {})? {
        FolderScanOutcome::Completed(scan) => Ok(scan),
        FolderScanOutcome::Cancelled => Ok(FolderScan::default()),
    }
}

/// `true` si los metadatos corresponden a una carpeta que se puede recorrer
/// sin seguir enlaces simbólicos ni junctions/reparse points.
fn is_traversable_dir(metadata: &fs::Metadata) -> bool {
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    file_type.is_dir()
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use mp3gain_core::{AudioFormat, db_to_gain_steps};
    use mp3gain_engine::{OutcomeWarning, analyze_paths, effective_gain};

    use super::*;

    fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fixture(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus")
            .join(relative)
    }

    fn noop_emitter() -> JobEmitter {
        Arc::new(|_| {})
    }

    fn collect_emitter() -> (JobEmitter, Arc<Mutex<Vec<JobEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emitter: JobEmitter = Arc::new(move |event| {
            lock_unpoisoned(&sink).push(event);
        });
        (emitter, events)
    }

    fn job_for(kind: JobKind, rows: Vec<(u64, PathBuf)>) -> AnalysisJob {
        AnalysisJob {
            kind,
            groups: vec![AnalysisGroup { rows }],
            jobs: 1,
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        }
    }

    #[test]
    fn folder_scan_filters_audio_recursively() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::write(root.join("a.mp3"), b"x").expect("write");
        fs::write(root.join("b.txt"), b"x").expect("write");
        fs::write(root.join("song.m4a"), b"x").expect("write");
        fs::write(root.join("protected.m4p"), b"x").expect("write");
        fs::create_dir(root.join("sub")).expect("mkdir");
        fs::write(root.join("sub/c.MP3"), b"x").expect("write");
        fs::write(root.join("sub/video.mp4"), b"x").expect("write");

        let scan = collect_audio_files(root).expect("scan");
        assert_eq!(
            scan.files,
            vec![
                root.join("a.mp3"),
                root.join("song.m4a"),
                root.join("sub/c.MP3"),
                root.join("sub/video.mp4"),
            ]
        );
        assert!(scan.skipped.is_empty());
    }

    #[test]
    fn folder_scan_is_recursive_and_deterministic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join("zeta/deep")).expect("mkdir");
        fs::create_dir_all(root.join("alpha")).expect("mkdir");
        fs::write(root.join("zeta/deep/last.mp3"), b"x").expect("write");
        fs::write(root.join("alpha/first.mp3"), b"x").expect("write");
        fs::write(root.join("root.mp3"), b"x").expect("write");
        fs::write(root.join("zeta/ignore.txt"), b"x").expect("write");

        let scan = collect_audio_files(root).expect("scan");
        assert_eq!(
            scan.files,
            vec![
                root.join("alpha/first.mp3"),
                root.join("root.mp3"),
                root.join("zeta/deep/last.mp3"),
            ]
        );
        assert!(scan.skipped.is_empty());
    }

    #[test]
    fn folder_scan_missing_root_returns_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("missing");
        assert!(collect_audio_files(&missing).is_err());
    }

    #[test]
    fn traversable_dir_helper_rejects_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("track.mp3");
        fs::write(&file, b"x").expect("write");
        let dir_metadata = fs::symlink_metadata(dir.path()).expect("dir metadata");
        let file_metadata = fs::symlink_metadata(&file).expect("file metadata");
        assert!(is_traversable_dir(&dir_metadata));
        assert!(!is_traversable_dir(&file_metadata));
    }

    #[cfg(unix)]
    #[test]
    fn folder_scan_does_not_follow_symlink_directories() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let real = root.join("real");
        fs::create_dir(&real).expect("mkdir");
        fs::write(real.join("track.mp3"), b"x").expect("write");
        if symlink(&real, root.join("link")).is_err() {
            return;
        }

        let scan = collect_audio_files(root).expect("scan");
        assert_eq!(scan.files, vec![real.join("track.mp3")]);
        assert!(scan.skipped.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn folder_scan_does_not_follow_symlink_directories() {
        use std::os::windows::fs::symlink_dir;

        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let real = root.join("real");
        fs::create_dir(&real).expect("mkdir");
        fs::write(real.join("track.mp3"), b"x").expect("write");
        if symlink_dir(&real, root.join("link")).is_err() {
            return;
        }

        let scan = collect_audio_files(root).expect("scan");
        assert_eq!(scan.files, vec![real.join("track.mp3")]);
        assert!(scan.skipped.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn folder_scan_skips_unreadable_subfolders_and_continues() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::write(root.join("root.mp3"), b"x").expect("write");
        let locked = root.join("locked");
        fs::create_dir(&locked).expect("mkdir");
        fs::write(locked.join("hidden.mp3"), b"x").expect("write");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("chmod");

        let scan = collect_audio_files(root).expect("scan");
        let _ = fs::set_permissions(&locked, fs::Permissions::from_mode(0o700));
        if scan.skipped.is_empty() {
            return;
        }
        assert_eq!(scan.files, vec![root.join("root.mp3")]);
        assert_eq!(scan.skipped.len(), 1);
        assert_eq!(scan.skipped[0].path, locked);
        assert!(!scan.skipped[0].error.is_empty());
    }

    #[test]
    fn supported_extension_check_is_case_insensitive() {
        assert!(formats::is_supported_extension(Path::new("track.mp3")));
        assert!(formats::is_supported_extension(Path::new("track.MP3")));
        assert!(formats::is_supported_extension(Path::new("track.M4A")));
        assert!(formats::is_supported_extension(Path::new("video.MP4")));
        assert!(formats::is_supported_extension(Path::new("clip.m4v")));
        assert!(formats::is_supported_extension(Path::new("protected.m4p")));
        assert!(!formats::is_supported_extension(Path::new("track.txt")));
        assert!(!formats::is_supported_extension(Path::new("track")));
        assert!(formats::is_discovery_extension(Path::new("video.MP4")));
        assert!(!formats::is_discovery_extension(Path::new("protected.m4p")));
    }

    #[test]
    fn progress_tracker_keeps_only_the_latest_progress_per_row() {
        let tracker = ProgressTracker::new();
        assert!(!tracker.has_pending());
        let first = Progress {
            stage: mp3gain_core::ProgressStage::Decode,
            done: 10,
            total: Some(1000),
            frames: 1,
        };
        let latest = Progress {
            stage: mp3gain_core::ProgressStage::Decode,
            done: 500,
            total: Some(1000),
            frames: 20,
        };
        tracker.record(7, first);
        tracker.record(7, latest);
        tracker.record(3, first);
        assert!(tracker.has_pending());
        let drained = tracker.take_dirty();
        assert_eq!(drained, vec![(3, first), (7, latest)]);
        assert!(!tracker.has_pending());
        assert!(tracker.take_dirty().is_empty());
    }

    #[test]
    fn track_analysis_tracks_progress_and_matches_engine() {
        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let job = job_for(JobKind::AnalyzeTrack, vec![(7, path.clone())]);
        let (emit, events) = collect_emitter();
        let result = run_analysis_job(&job, &emit);

        assert_eq!(result.kind, JobKind::AnalyzeTrack);
        assert_eq!(result.outcomes.len(), 1);
        let (row_id, outcome) = &result.outcomes[0];
        assert_eq!(*row_id, 7);
        assert_eq!(outcome.status, FileStatus::Ok);
        assert!(outcome.failure.is_none());
        assert!(outcome.album.is_none());
        assert!(outcome.effective_track.is_some());
        let track = outcome.track.expect("track");
        assert!(!outcome.effective_track.expect("effective").gain_db.is_nan());

        let expected_len = fs::metadata(&path).expect("metadata").len();
        let direct = analyze_paths(
            &AnalysisRequest {
                paths: vec![path],
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let expected = direct.tracks[0].as_ref().expect("direct track");
        assert!((track.gain_db - expected.gain_db).abs() < 1e-12);
        assert_eq!(track.gain_steps, expected.gain_steps);
        assert_eq!(result.summary.processed, 1);
        assert_eq!(result.summary.errors, 0);
        assert_eq!(result.summary.cancelled, 0);

        let recorded = lock_unpoisoned(&events);
        assert_eq!(recorded.len(), 2, "solo deben emitirse Started y Finished");
        assert!(matches!(
            recorded.first(),
            Some(JobEvent::Started {
                kind: JobKind::AnalyzeTrack,
                total_files: 1
            })
        ));
        assert!(matches!(recorded.last(), Some(JobEvent::Finished { .. })));
        let tracked = job.progress.take_dirty();
        let (row_id, progress) = tracked.last().expect("progreso registrado");
        assert_eq!(*row_id, 7);
        assert!(progress.done > 0);
        assert_eq!(progress.total, Some(expected_len));
    }

    #[test]
    fn album_analysis_keeps_each_group_independent() {
        let cbr = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let vbr = fixture("real/mpeg1_44100_stereo_noise_vbr_q4.mp3");
        let job = AnalysisJob {
            kind: JobKind::AnalyzeAlbum,
            groups: vec![
                AnalysisGroup {
                    rows: vec![(1, cbr.clone())],
                },
                AnalysisGroup {
                    rows: vec![(2, vbr)],
                },
            ],
            jobs: 1,
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        };
        let result = run_analysis_job(&job, &noop_emitter());
        assert_eq!(result.outcomes.len(), 2);
        assert!(result.album.is_none());
        assert!(result.effective_album.is_none());
        for (_, outcome) in &result.outcomes {
            assert_eq!(outcome.status, FileStatus::Ok);
            assert!(outcome.album.is_some());
            assert!(outcome.effective_album.is_some());
            assert!(outcome.track.is_some());
        }
        let direct = analyze_paths(
            &AnalysisRequest {
                paths: vec![cbr],
                album_mode: true,
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        let expected = direct.album.expect("direct album");
        let actual = result.outcomes[0].1.album.expect("group album");
        assert!((actual.gain_db - expected.gain_db).abs() < 1e-12);
        assert_eq!(actual.gain_steps, expected.gain_steps);
    }

    #[test]
    fn album_groups_run_in_parallel_and_keep_order() {
        let paths = [
            fixture("real/mpeg1_44100_stereo_cbr_128.mp3"),
            fixture("real/mpeg1_44100_stereo_noise_vbr_q4.mp3"),
            fixture("real/mpeg1_44100_mono_cbr_64.mp3"),
            fixture("real/mpeg1_48000_stereo_cbr_128.mp3"),
        ];
        let job = AnalysisJob {
            kind: JobKind::AnalyzeAlbum,
            groups: paths
                .iter()
                .enumerate()
                .map(|(index, path)| AnalysisGroup {
                    rows: vec![(10 + index as u64, path.clone())],
                })
                .collect(),
            jobs: 4,
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        };
        let result = run_analysis_job(&job, &noop_emitter());
        let ids: Vec<u64> = result.outcomes.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![10, 11, 12, 13]);
        for (index, path) in paths.iter().enumerate() {
            let (id, outcome) = &result.outcomes[index];
            assert_eq!(*id, 10 + index as u64);
            assert_eq!(outcome.status, FileStatus::Ok);
            let direct = analyze_paths(
                &AnalysisRequest {
                    paths: vec![path.clone()],
                    album_mode: true,
                    jobs: 1,
                    ..AnalysisRequest::default()
                },
                &BatchControl::new(),
            );
            let expected = direct.album.expect("direct album");
            let actual = outcome.album.expect("group album");
            assert!((actual.gain_db - expected.gain_db).abs() < 1e-12);
            assert_eq!(actual.gain_steps, expected.gain_steps);
        }
        assert!(result.album.is_none());
        assert!(result.effective_album.is_none());
    }

    #[test]
    fn album_group_parallel_tracks_keep_order_and_results() {
        let first = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let second = fixture("real/mpeg1_44100_stereo_noise_vbr_q4.mp3");
        let mut job = job_for(
            JobKind::AnalyzeAlbum,
            vec![(1, first.clone()), (2, second.clone())],
        );
        job.jobs = 4;
        let result = run_analysis_job(&job, &noop_emitter());
        let ids: Vec<u64> = result.outcomes.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![1, 2]);
        let parallel_album = result.album.expect("álbum paralelo");

        let sequential = analyze_paths(
            &AnalysisRequest {
                paths: vec![first, second],
                album_mode: true,
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
        );
        assert_eq!(parallel_album, sequential.album.expect("álbum secuencial"));
        for (_, outcome) in &result.outcomes {
            assert_eq!(outcome.status, FileStatus::Ok);
            assert!(outcome.album.is_some());
            assert!(outcome.effective_album.is_some());
            assert!(outcome.track.is_some());
        }
    }

    #[test]
    fn cancelled_job_marks_every_row_cancelled_without_writing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("copy.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let before = fs::read(&path).expect("read");
        let job = job_for(
            JobKind::AnalyzeTrack,
            vec![(1, path.clone()), (2, path.clone())],
        );
        job.cancel.cancel();
        let result = run_analysis_job(&job, &noop_emitter());
        assert_eq!(result.outcomes.len(), 2);
        for (_, outcome) in &result.outcomes {
            assert!(matches!(outcome.failure, Some(UiFailure::Cancelled)));
            assert_eq!(outcome.status, FileStatus::Error);
            assert!(outcome.track.is_none());
        }
        assert_eq!(result.summary.cancelled, 2);
        assert_eq!(result.summary.processed, 0);
        assert_eq!(result.summary.errors, 0);
        assert_eq!(fs::read(&path).expect("read"), before);
    }

    #[test]
    fn mid_file_cancellation_aborts_analysis_cooperatively() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("copy.mp3");
        fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
        let before = fs::read(&path).expect("read");
        let job = job_for(JobKind::AnalyzeTrack, vec![(5, path.clone())]);
        let cancel = job.cancel.clone();
        let progress = Arc::clone(&job.progress);
        let canceller = thread::spawn(move || {
            while !progress.has_pending() {
                thread::yield_now();
            }
            cancel.cancel();
        });
        let result = run_analysis_job(&job, &noop_emitter());
        canceller.join().expect("canceller");
        let (_, outcome) = &result.outcomes[0];
        assert!(matches!(outcome.failure, Some(UiFailure::Cancelled)));
        assert_eq!(result.summary.cancelled, 1);
        assert_eq!(fs::read(&path).expect("read"), before);
    }

    #[test]
    fn successful_analysis_never_modifies_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("copy.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let before = fs::read(&path).expect("read");
        let job = job_for(JobKind::AnalyzeTrack, vec![(1, path.clone())]);
        let result = run_analysis_job(&job, &noop_emitter());
        assert_eq!(result.summary.processed, 1);
        assert_eq!(fs::read(&path).expect("read"), before);
    }

    fn mutation_options(cancel: CancelToken) -> MutationOptions {
        MutationOptions {
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            clip_policy: ClipPolicy::Clamp,
            tag_format: TagFormat::Ape,
            backup: true,
            backup_aac: true,
            edit_options: EditOptions::default(),
            parse_options: ParseOptions::default(),
            jobs: 1,
            cancel,
            progress: Arc::new(ProgressTracker::new()),
        }
    }

    fn fake_track() -> TrackAnalysis {
        TrackAnalysis {
            gain_db: -3.0,
            gain_steps: db_to_gain_steps(-3.0).expect("steps"),
            max_amplitude: 1000.0,
            max_global_gain: 200,
            min_global_gain: 100,
            stream: None,
            loudness: None,
        }
    }

    #[test]
    fn mutation_job_applies_precomputed_track_with_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("copy.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let original = fs::read(&path).expect("read");
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(9, path.clone())],
                tracks: vec![Some(fake_track())],
                album: None,
                steps_override: None,
            }],
        };
        let options = mutation_options(CancelToken::new());
        let (emit, events) = collect_emitter();
        let result = run_mutation_job(&job, &options, &emit);
        assert_eq!(result.kind, JobKind::ApplyTrack);
        let (row_id, outcome) = &result.outcomes[0];
        assert_eq!(*row_id, 9);
        assert_eq!(outcome.status, FileStatus::Applied);
        assert!(outcome.failure.is_none());
        let expected = effective_gain(-3.0, TargetVolume::default())
            .expect("effective")
            .gain_steps;
        assert_eq!(outcome.applied_steps, Some(expected));
        assert!(outcome.tag_info.expect("info").have_undo);
        assert!(
            outcome
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );
        assert!(dir.path().join("copy.mp3.mp3gain-backup").exists());
        assert_ne!(fs::read(&path).expect("read"), original);
        let recorded = lock_unpoisoned(&events);
        assert!(recorded.iter().any(|event| matches!(
            event,
            JobEvent::Started {
                kind: JobKind::ApplyTrack,
                total_files: 1
            }
        )));
        assert!(matches!(recorded.last(), Some(JobEvent::Finished { .. })));
    }

    #[test]
    fn cancelled_mutation_job_does_not_write_or_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("copy.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
        let before = fs::read(&path).expect("read");
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(1, path.clone())],
                tracks: vec![Some(fake_track())],
                album: None,
                steps_override: None,
            }],
        };
        let token = CancelToken::new();
        token.cancel();
        let options = mutation_options(token);
        let result = run_mutation_job(&job, &options, &noop_emitter());
        assert_eq!(result.outcomes.len(), 1);
        assert!(matches!(
            result.outcomes[0].1.failure,
            Some(UiFailure::Cancelled)
        ));
        assert_eq!(result.summary.cancelled, 1);
        assert_eq!(fs::read(&path).expect("read"), before);
        assert!(!dir.path().join("copy.mp3.mp3gain-backup").exists());
    }

    fn analyze_gui_track(path: &Path) -> (TrackAnalysis, EffectiveGain) {
        let job = AnalysisJob {
            kind: JobKind::AnalyzeTrack,
            groups: vec![AnalysisGroup {
                rows: vec![(1, path.to_path_buf())],
            }],
            jobs: 1,
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        };
        let result = run_analysis_job(&job, &noop_emitter());
        let outcome = &result.outcomes[0].1;
        assert_eq!(outcome.status, FileStatus::Ok);
        assert!(outcome.failure.is_none());
        (
            outcome.track.expect("track"),
            outcome.effective_track.expect("effective"),
        )
    }

    fn mutation_options_for(
        tag_format: TagFormat,
        backup: bool,
        backup_aac: bool,
    ) -> MutationOptions {
        MutationOptions {
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            clip_policy: ClipPolicy::Clamp,
            tag_format,
            backup,
            backup_aac,
            edit_options: EditOptions::default(),
            parse_options: ParseOptions::default(),
            jobs: 1,
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        }
    }

    #[test]
    fn load_row_metadata_reads_aac_ilst_tags_and_stream_info() {
        let tagged = fixture("aac/aac_stereo_44100_tagged.m4a");
        let base = fixture("aac/aac_stereo_44100_lc_128k.m4a");
        let loaded = load_row_metadata(&[(1, tagged), (2, base)]);
        let tags = loaded.tags;
        let format_info = loaded.formats;

        let info = tags[0].1.expect("etiquetas AAC");
        assert!(info.have_track_gain);
        assert!((info.track_gain - 0.18).abs() < 0.01);
        assert!(info.have_track_peak);
        assert!((info.track_peak - 0.31).abs() < 0.01);
        assert!(info.have_min_max);
        assert_eq!((info.min_gain, info.max_gain), (100, 181));
        assert!(info.have_undo);
        assert_eq!((info.undo_left, info.undo_right), (6, 6));
        assert!(tags[1].1.is_none());

        let detected = format_info[0].1;
        assert_eq!(detected.format, Some(mp3gain_core::AudioFormat::Aac));
        let stream = detected.stream.expect("flujo AAC");
        assert_eq!(stream.format, mp3gain_core::AudioFormat::Aac);
        assert_eq!(stream.codec, mp3gain_core::AudioCodec::AacLc);
        assert_eq!(stream.sample_rate, 44_100);
        assert_eq!(stream.channels, 2);
        assert_eq!(
            format_info[1].1.format,
            Some(mp3gain_core::AudioFormat::Aac)
        );
    }

    #[test]
    fn aac_mutation_backs_up_automatically_and_writes_ilst_tags() {
        let dir = tempfile::tempdir().expect("tempdir");
        let aac = dir.path().join("song.m4a");
        fs::copy(fixture("aac/aac_stereo_44100_lc_128k.m4a"), &aac).expect("copy");
        let original = fs::read(&aac).expect("read");
        let (track, effective) = analyze_gui_track(&aac);
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(1, aac.clone())],
                tracks: vec![Some(track)],
                album: None,
                steps_override: None,
            }],
        };
        let options = mutation_options_for(TagFormat::Auto, false, true);
        let result = run_mutation_job(&job, &options, &noop_emitter());
        let outcome = &result.outcomes[0].1;
        assert_eq!(outcome.status, FileStatus::Applied);
        assert_eq!(outcome.applied_steps, Some(effective.gain_steps));
        assert!(outcome.failure.is_none());
        assert!(
            outcome
                .stream
                .is_some_and(|stream| stream.format == mp3gain_core::AudioFormat::Aac)
        );
        assert!(
            outcome
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::AacUndoNotBitExact))
        );
        assert!(
            outcome
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );
        let backup = dir.path().join("song.m4a.mp3gain-backup");
        assert_eq!(fs::read(&backup).expect("backup"), original);
        assert_ne!(fs::read(&aac).expect("después"), original);
        assert!(outcome.tag_info.expect("etiquetas").have_undo);
    }

    #[test]
    fn aac_auto_backup_can_be_disabled_and_does_not_affect_mp3() {
        let dir = tempfile::tempdir().expect("tempdir");

        let aac = dir.path().join("song.m4a");
        fs::copy(fixture("aac/aac_stereo_44100_lc_128k.m4a"), &aac).expect("copy");
        let (track, _) = analyze_gui_track(&aac);
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(1, aac.clone())],
                tracks: vec![Some(track)],
                album: None,
                steps_override: None,
            }],
        };
        let options = mutation_options_for(TagFormat::Auto, false, false);
        let result = run_mutation_job(&job, &options, &noop_emitter());
        assert_eq!(result.outcomes[0].1.status, FileStatus::Applied);
        assert!(!dir.path().join("song.m4a.mp3gain-backup").exists());
        assert!(
            !result.outcomes[0]
                .1
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );

        let mp3 = dir.path().join("track.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &mp3).expect("copy");
        let (track, _) = analyze_gui_track(&mp3);
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(2, mp3.clone())],
                tracks: vec![Some(track)],
                album: None,
                steps_override: None,
            }],
        };
        let options = mutation_options_for(TagFormat::Ape, false, true);
        let result = run_mutation_job(&job, &options, &noop_emitter());
        assert_eq!(result.outcomes[0].1.status, FileStatus::Applied);
        assert!(!dir.path().join("track.mp3.mp3gain-backup").exists());
        assert!(
            !result.outcomes[0]
                .1
                .warnings
                .iter()
                .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
        );
    }

    #[test]
    fn aac_explicit_ape_tag_format_falls_back_to_ilst() {
        let dir = tempfile::tempdir().expect("tempdir");
        let aac = dir.path().join("song.m4a");
        fs::copy(fixture("aac/aac_stereo_44100_lc_128k.m4a"), &aac).expect("copy");

        let (effective, fallback) =
            formats::effective_tag_format(TagFormat::Ape, std::slice::from_ref(&aac));
        assert_eq!(effective, TagFormat::Auto);
        assert!(fallback);

        let (track, _) = analyze_gui_track(&aac);
        let job = MutationJob::Apply {
            album_mode: false,
            groups: vec![ApplyGroupJob {
                rows: vec![(3, aac.clone())],
                tracks: vec![Some(track)],
                album: None,
                steps_override: None,
            }],
        };
        let options = mutation_options_for(TagFormat::Ape, false, false);
        let result = run_mutation_job(&job, &options, &noop_emitter());
        let outcome = &result.outcomes[0].1;
        assert_eq!(outcome.status, FileStatus::Applied);
        assert!(outcome.failure.is_none());
        assert!(outcome.tag_info.expect("etiquetas").have_track_gain);

        let mp3 = fixture("fixtures/cbr_128_stereo_44100.mp3");
        assert_eq!(
            formats::effective_tag_format(TagFormat::Ape, &[mp3]),
            (TagFormat::Ape, false)
        );
    }

    fn collect_import_events() -> (ImportEmitter, Arc<Mutex<Vec<ImportEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emitter: ImportEmitter = Arc::new(move |event| {
            lock_unpoisoned(&sink).push(event);
        });
        (emitter, events)
    }

    #[test]
    fn import_job_validates_dedupes_and_reads_metadata_in_batches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mp3 = dir.path().join("track.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &mp3).expect("copy mp3");
        let aac = dir.path().join("song.m4a");
        fs::copy(fixture("aac/aac_stereo_44100_tagged.m4a"), &aac).expect("copy aac");
        let existing = dir.path().join("existing.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &existing).expect("copy existing");
        let txt = dir.path().join("notes.txt");
        fs::write(&txt, b"not audio").expect("write txt");
        let missing = dir.path().join("missing.mp3");

        let job = ImportJob {
            paths: vec![
                mp3.clone(),
                mp3.clone(),
                txt.clone(),
                missing.clone(),
                existing.clone(),
                aac.clone(),
            ],
            existing_keys: BTreeSet::from([path_key(&existing)]),
            cancel: CancelToken::new(),
            batch_size: 1,
            batch_interval: Duration::from_secs(3600),
        };
        let (emit, events) = collect_import_events();
        run_import_job(&job, &emit);
        let events = lock_unpoisoned(&events).clone();

        assert!(matches!(
            events.first(),
            Some(ImportEvent::Progress(ImportProgress::Adding {
                done: 0,
                total: 6
            }))
        ));
        assert!(matches!(
            events.last(),
            Some(ImportEvent::Finished { cancelled: false })
        ));

        let mut rows = Vec::new();
        let mut rejected = Vec::new();
        let mut metadata = Vec::new();
        let mut rows_batches = 0usize;
        let mut metadata_batches = 0usize;
        for event in &events {
            match event {
                ImportEvent::Rows {
                    rows: batch,
                    rejected: rejected_batch,
                } => {
                    rows_batches += 1;
                    rows.extend(batch.clone());
                    rejected.extend(rejected_batch.clone());
                }
                ImportEvent::Metadata { updates } => {
                    metadata_batches += 1;
                    metadata.extend(updates.clone());
                }
                _ => {}
            }
        }
        assert_eq!(rows_batches, 4);
        assert_eq!(metadata_batches, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, mp3);
        assert_eq!(rows[0].format, Some(AudioFormat::Mp3));
        assert_eq!(rows[1].path, aac);
        assert_eq!(rows[1].format, Some(AudioFormat::Aac));
        assert!(rows[0].size.is_some());
        assert!(rows[0].modified.is_some());
        assert_eq!(rejected, vec![txt, missing]);
        assert_eq!(metadata.len(), 2);

        let expected = load_row_metadata(&[(10, mp3.clone()), (11, aac.clone())]);
        assert_eq!(metadata[0].tags, expected.tags[0].1);
        assert_eq!(metadata[0].format, expected.formats[0].1);
        assert_eq!(metadata[1].tags, expected.tags[1].1);
        assert_eq!(metadata[1].format, expected.formats[1].1);

        let mut last_adding = 0usize;
        let mut last_reading = 0usize;
        for event in &events {
            if let ImportEvent::Progress(progress) = event {
                match progress {
                    ImportProgress::Adding { done, total } => {
                        assert_eq!(*total, 6);
                        assert!(*done >= last_adding);
                        last_adding = *done;
                    }
                    ImportProgress::ReadingTags { done, total } => {
                        assert_eq!(*total, 2);
                        assert!(*done >= last_reading);
                        last_reading = *done;
                    }
                    other => panic!("fase inesperada: {other:?}"),
                }
            }
        }
        assert_eq!(last_adding, 6);
        assert_eq!(last_reading, 2);
    }

    #[test]
    fn import_job_cancels_cooperatively_in_each_phase() {
        let dir = tempfile::tempdir().expect("tempdir");
        let first = dir.path().join("a.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &first).expect("copy a");
        let second = dir.path().join("b.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &second).expect("copy b");
        let third = dir.path().join("c.mp3");
        fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &third).expect("copy c");

        let cancel = CancelToken::new();
        cancel.cancel();
        let job = ImportJob::new(vec![first.clone(), second.clone()], BTreeSet::new(), cancel);
        let (emit, events) = collect_import_events();
        run_import_job(&job, &emit);
        let events = lock_unpoisoned(&events).clone();
        assert!(matches!(
            events.as_slice(),
            [
                ImportEvent::Progress(ImportProgress::Adding { done: 0, total: 2 }),
                ImportEvent::Finished { cancelled: true }
            ]
        ));

        let cancel = CancelToken::new();
        let token = cancel.clone();
        let job = ImportJob {
            paths: vec![first.clone(), second.clone(), third.clone()],
            existing_keys: BTreeSet::new(),
            cancel,
            batch_size: 1,
            batch_interval: Duration::from_secs(3600),
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emit: ImportEmitter = Arc::new(move |event| {
            if matches!(&event, ImportEvent::Rows { .. }) {
                token.cancel();
            }
            lock_unpoisoned(&sink).push(event);
        });
        run_import_job(&job, &emit);
        let events = lock_unpoisoned(&events).clone();
        assert!(matches!(
            events.last(),
            Some(ImportEvent::Finished { cancelled: true })
        ));
        let rows: usize = events
            .iter()
            .filter_map(|event| match event {
                ImportEvent::Rows { rows, .. } => Some(rows.len()),
                _ => None,
            })
            .sum();
        assert_eq!(rows, 1);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, ImportEvent::Metadata { .. }))
        );

        let cancel = CancelToken::new();
        let token = cancel.clone();
        let job = ImportJob {
            paths: vec![first.clone(), second.clone()],
            existing_keys: BTreeSet::new(),
            cancel,
            batch_size: 1,
            batch_interval: Duration::from_secs(3600),
        };
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let emit: ImportEmitter = Arc::new(move |event| {
            if matches!(&event, ImportEvent::Metadata { .. }) {
                token.cancel();
            }
            lock_unpoisoned(&sink).push(event);
        });
        run_import_job(&job, &emit);
        let events = lock_unpoisoned(&events).clone();
        assert!(matches!(
            events.last(),
            Some(ImportEvent::Finished { cancelled: true })
        ));
        let metadata: usize = events
            .iter()
            .filter_map(|event| match event {
                ImportEvent::Metadata { updates } => Some(updates.len()),
                _ => None,
            })
            .sum();
        assert_eq!(metadata, 1);
    }

    #[test]
    fn import_job_batches_large_inputs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = fixture("fixtures/cbr_128_stereo_44100.mp3");
        let mut paths = Vec::new();
        for index in 0..120 {
            let path = dir.path().join(format!("bulk-{index:03}.mp3"));
            fs::copy(&source, &path).expect("copy");
            paths.push(path);
        }
        let job = ImportJob {
            paths,
            existing_keys: BTreeSet::new(),
            cancel: CancelToken::new(),
            batch_size: 50,
            batch_interval: Duration::from_secs(3600),
        };
        let (emit, events) = collect_import_events();
        run_import_job(&job, &emit);
        let events = lock_unpoisoned(&events).clone();
        let batches = events
            .iter()
            .filter(|event| matches!(event, ImportEvent::Rows { .. }))
            .count();
        assert!(batches <= 3, "lotes: {batches}");
        let rows: usize = events
            .iter()
            .filter_map(|event| match event {
                ImportEvent::Rows { rows, .. } => Some(rows.len()),
                _ => None,
            })
            .sum();
        assert_eq!(rows, 120);
        assert!(matches!(
            events.last(),
            Some(ImportEvent::Finished { cancelled: false })
        ));
    }

    #[test]
    fn folder_scan_control_reports_found_and_cancels() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        for index in 0..250 {
            fs::write(root.join(format!("track-{index:03}.mp3")), b"x").expect("write");
        }
        let cancel = CancelToken::new();
        let mut found = Vec::new();
        let outcome = collect_audio_files_with_control(root, &cancel, &mut |count| {
            found.push(count);
        })
        .expect("scan");
        match outcome {
            FolderScanOutcome::Completed(scan) => assert_eq!(scan.files.len(), 250),
            FolderScanOutcome::Cancelled => panic!("no debía cancelarse"),
        }
        assert!(!found.is_empty());
        assert!(found.windows(2).all(|window| window[0] <= window[1]));
        assert_eq!(found.last().copied(), Some(250));

        let cancel = CancelToken::new();
        let mut calls = 0usize;
        let outcome = collect_audio_files_with_control(root, &cancel, &mut |_| {
            calls += 1;
            cancel.cancel();
        })
        .expect("scan");
        assert!(matches!(outcome, FolderScanOutcome::Cancelled));
        assert!(calls >= 1);
    }

    #[test]
    fn peak_analysis_does_not_flood_the_event_queue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = fixture("fixtures/cbr_128_stereo_44100.mp3");
        let mut rows = Vec::new();
        for index in 0..50 {
            let path = dir.path().join(format!("peak-{index:03}.mp3"));
            fs::copy(&source, &path).expect("copy");
            rows.push((index as u64 + 1, path));
        }
        let job = AnalysisJob {
            kind: JobKind::AnalyzePeak,
            groups: vec![AnalysisGroup { rows }],
            jobs: 8,
            parse_options: ParseOptions::default(),
            target_volume: TargetVolume::default(),
            analysis_mode: AnalysisMode::Classic,
            target_loudness: TargetLoudness::default(),
            cancel: CancelToken::new(),
            progress: Arc::new(ProgressTracker::new()),
        };
        let (emit, events) = collect_emitter();
        let result = run_analysis_job(&job, &emit);
        assert_eq!(result.summary.processed, 50);
        let recorded = lock_unpoisoned(&events);
        assert_eq!(
            recorded.len(),
            2,
            "el análisis peak no debe emitir un evento por porcentaje"
        );
        let tracked = job.progress.take_dirty();
        assert_eq!(tracked.len(), 50, "cada fila conserva su último progreso");
        assert!(tracked.iter().all(|(_, progress)| progress.done > 0));
    }
}
