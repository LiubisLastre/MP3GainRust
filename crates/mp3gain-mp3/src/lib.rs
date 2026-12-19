//! Parser y editor lossless de MP3 (MPEG 1/2/2.5 Layer III).
//!
//! Incluye el escaneo streaming de frames, la edición de `global_gain` con
//! clamp/wrap y recálculo de CRC, la escritura atómica verificada y el análisis
//! ReplayGain clásico mediante un decodificador puro Rust.

#![forbid(unsafe_code)]

mod analyze;
mod editor;
mod header;
mod scanner;

pub use analyze::{
    AlbumAnalyzer, Mp3StreamScan, PcmStreamSink, analyze_track_file,
    analyze_track_file_with_control, decode_track_streaming, scan_gain_limits_file,
    scan_gain_limits_file_with_control, scan_gain_limits_file_with_options,
};
pub use editor::{
    EditReport, RegionDigests, apply_gain_file, apply_gain_file_with_control,
    apply_gain_file_with_parse_options, apply_gain_file_with_parse_options_and_control,
    edit_mp3_stream, edit_mp3_stream_digests, edit_mp3_stream_digests_with_control,
    edit_mp3_stream_with_control, hash_audio_region, hash_audio_region_with_control,
    hash_mp3_frames, hash_mp3_frames_with_control,
};
pub use header::{FrameHeader, GainField, GainValues, apply_gain_value, edit_frame, recompute_crc};
pub use scanner::{ChunkSink, FrameRef, ScanSummary, scan_mp3, scan_mp3_with_control};
