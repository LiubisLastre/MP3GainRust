//! Motor de flujo de MP3Gain: análisis, edición de ganancia y etiquetas.

#![forbid(unsafe_code)]

pub mod compat;
pub mod concurrency;
pub mod export;
pub mod format;
pub mod legacy_analysis;
pub mod log;
pub mod playlist;
pub mod presets;
pub mod registry_import;
pub mod session;
pub mod tag_ops;
pub mod workflow;

pub use compat::{CompatIo, CompatOptions, CompatOutcome, run_compat, run_compat_with_formats};
pub use concurrency::{default_jobs, logical_processors, recommended_jobs, recommended_jobs_for};
pub use export::{
    ExportAlbum, ExportRow, render_csv as render_export_csv, render_json as render_export_json,
};
pub use format::{
    AlbumAccumulator, BackendEditRequest, BackendTrackOptions, BackendTrackResult, FormatBackend,
    FormatRegistry, Mp3Backend, PcmSink, analyze_track_file_with_formats,
    analyze_track_file_with_formats_mode,
};
pub use legacy_analysis::{
    LEGACY_ANALYSIS_EXTENSIONS, LegacyAnalysisImport, LegacyImportedTrack, LegacyWarning,
    LegacyWarningKind, MAX_LEGACY_ANALYSIS_BYTES, MAX_LEGACY_ANALYSIS_ENTRIES, MTIME_TOLERANCE_MS,
    import_legacy_analysis, import_legacy_analysis_with_control, is_legacy_analysis_path,
    load_legacy_analysis, load_legacy_analysis_with_control,
};
pub use log::{
    LOG_FILE_NAME, LOG_SCHEMA_VERSION, LogBook, LogEntry, LogKind, MAX_LOG_BYTES, MAX_LOG_FILES,
};
pub use mp3gain_tags::ReplayGainInfo;
pub use playlist::{
    MAX_PLAYLIST_BYTES, PlaylistImport, PlaylistWarning, PlaylistWarningKind, decode_m3u,
    is_playlist_path, load_m3u, parse_m3u,
};
pub use presets::{Preset, PresetId};
pub use registry_import::{
    LEGACY_REGISTRY_PATH, LEGACY_REGISTRY_SUBKEY, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH,
    MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, RegistryImportRow, RegistryImportStatus, RegistryLanguage,
    RegistryProposal, RegistrySnapshot, map_registry_snapshot,
};
pub use session::{
    SESSION_FORMAT, SESSION_SCHEMA_VERSION, Session, SessionEntry, SessionEntryStatus,
    SessionPrecomputed, SessionWarning,
};
pub use tag_ops::{
    RewriteReport, TagState, TagWrite, apply_gain_and_tags_file,
    apply_gain_and_tags_file_with_control, apply_gain_and_tags_file_with_parse_options,
    apply_gain_and_tags_file_with_parse_options_and_control, read_tag_state,
};
pub use workflow::{
    AnalysisBatch, AnalysisRequest, ApplyRequest, BatchControl, BatchOutcome,
    BatchProgressCallback, ClipPolicy, ConstantGainChannel, ConstantGainRequest,
    DEFAULT_TARGET_VOLUME_DB, EffectiveGain, FileFailure, FileOutcome, FileStatus, GainRangePolicy,
    MAX_TARGET_VOLUME_DB, MIN_TARGET_VOLUME_DB, OutcomeWarning, PrecomputedAnalysis,
    ResolvedTagFormat, TagDeleteRequest, TagFields, TagFormat, TagSetRequest, TagShowRequest,
    TargetVolume, UndoRequest, analyze_paths, analyze_paths_with_formats,
    apply_constant_gain_batch, apply_constant_gain_batch_with_formats, apply_gain_batch,
    apply_gain_batch_with_formats, apply_tag_fields, create_backup, current_tag_info,
    effective_gain, effective_gain_for_mode, resolve_tag_format, tag_delete_batch,
    tag_delete_batch_with_formats, tag_set_batch, tag_set_batch_with_formats, tag_show_batch,
    tag_show_batch_with_formats, undo_batch, undo_batch_with_formats,
};
