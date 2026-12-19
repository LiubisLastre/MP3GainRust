//! Modelos de dominio, errores y utilidades compartidas del rewrite de MP3Gain.
//!
//! Este crate concentra los tipos comunes de análisis y edición, la taxonomía de
//! errores, las conversiones de ganancia compatibles con el legado y la
//! escritura atómica de archivos.

#![forbid(unsafe_code)]

mod atomic;
mod control;
mod error;
mod gain;
mod model;

pub use atomic::{AtomicWriteOptions, write_atomic};
pub use control::{CancelToken, Progress, ProgressCallback, ProgressStage, WorkControl};
pub use error::{Error, Result};
pub use gain::{
    DB_PER_GAIN_STEP, album_would_clip, db_to_gain_steps, gain_steps_to_db,
    max_album_steps_without_clipping, max_track_steps_without_clipping, track_would_clip,
};
pub use model::{
    AlbumAnalysis, AnalysisMode, AnalysisOptions, AudioCodec, AudioFormat, ChannelLayout,
    ChannelMode, EditOptions, GainChange, LoudnessMetrics, MpegVersion, ParseOptions, PeakAnalysis,
    StreamInfo, TargetLoudness, TrackAnalysis,
};
