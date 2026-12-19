//! Backend de análisis AAC-LC sobre MP4 para el motor de `mp3gain-engine`.
//!
//! Implementa [`FormatBackend`] sobre la API segura de este crate y entrega el
//! PCM `double` de FAAD2 al sumidero del motor, que aplica el mapeo de canales
//! y el escalado heredados de AACGain.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use mp3gain_core::{
    AudioCodec, AudioFormat, ChannelLayout, Error, ProgressStage, Result, StreamInfo, WorkControl,
};
use mp3gain_engine::{
    BackendEditRequest, BackendTrackOptions, BackendTrackResult, FormatBackend, PcmSink,
    ReplayGainInfo, ResolvedTagFormat, RewriteReport, TagFormat, TagWrite,
};

use crate::edit::edit_file_atomic;
use crate::{AacError, AacTagUpdates, AacTags, TAG_ALL, analyze, probe, read_tags};

/// Backend de análisis AAC-LC en contenedor MP4/M4A/M4V.
#[derive(Debug, Clone, Copy, Default)]
pub struct AacBackend;

impl AacBackend {
    /// Crea un backend AAC sin estado.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

pub(crate) fn map_aac_error(error: AacError) -> Error {
    match error {
        AacError::InvalidPath(message) | AacError::InvalidArgument(message) => {
            Error::InvalidInput(message)
        }
        AacError::Io(message) => Error::Io(std::io::Error::other(message)),
        AacError::NotMp4 => Error::InvalidContainer("el archivo no es un MP4 válido".to_string()),
        AacError::DrmProtected => Error::DrmProtected,
        AacError::AlacUnsupported => Error::AlacUnsupported,
        AacError::HeAacUnsupported => Error::HeAacUnsupported,
        AacError::MultipleAudioTracks => Error::MultipleAudioTracks,
        AacError::NoSamples => Error::NoAudioSamples,
        AacError::FormatNotRecognized(message) => Error::UnsupportedFormat(message),
        AacError::Decode(message) => Error::Decode(message),
        AacError::WrapNotAllowed => Error::GainOutOfRange,
        AacError::ChannelGainUnsupported => Error::InvalidChannelGain,
        AacError::Tags(message) => Error::InvalidTag(message),
        AacError::Container(message) => Error::InvalidContainer(message),
        AacError::Cancelled => Error::Cancelled,
        AacError::Internal(message) => Error::InvalidInput(format!("AAC: {message}")),
    }
}

fn tags_to_info(tags: &AacTags) -> ReplayGainInfo {
    ReplayGainInfo {
        have_track_gain: tags.track_gain.is_some(),
        track_gain: tags.track_gain.unwrap_or(0.0),
        have_track_peak: tags.track_peak.is_some(),
        track_peak: tags.track_peak.unwrap_or(0.0),
        have_album_gain: tags.album_gain.is_some(),
        album_gain: tags.album_gain.unwrap_or(0.0),
        have_album_peak: tags.album_peak.is_some(),
        album_peak: tags.album_peak.unwrap_or(0.0),
        have_min_max: tags.track_minmax.is_some(),
        min_gain: tags.track_minmax.map_or(0, |(min, _)| min),
        max_gain: tags.track_minmax.map_or(0, |(_, max)| max),
        have_album_min_max: tags.album_minmax.is_some(),
        album_min_gain: tags.album_minmax.map_or(0, |(min, _)| min),
        album_max_gain: tags.album_minmax.map_or(0, |(_, max)| max),
        have_undo: tags.undo.is_some(),
        undo_left: tags.undo.map_or(0, |(left, _)| left),
        undo_right: tags.undo.map_or(0, |(_, right)| right),
        undo_wrap: false,
    }
}

fn updates_from_info(info: &ReplayGainInfo) -> AacTagUpdates {
    AacTagUpdates {
        track_gain: info.have_track_gain.then_some(info.track_gain),
        album_gain: info.have_album_gain.then_some(info.album_gain),
        track_peak: info.have_track_peak.then_some(info.track_peak),
        album_peak: info.have_album_peak.then_some(info.album_peak),
        track_minmax: info.have_min_max.then_some((info.min_gain, info.max_gain)),
        album_minmax: info
            .have_album_min_max
            .then_some((info.album_min_gain, info.album_max_gain)),
        undo: info.have_undo.then_some((info.undo_left, info.undo_right)),
    }
}

impl FormatBackend for AacBackend {
    fn format(&self) -> AudioFormat {
        AudioFormat::Aac
    }

    fn matches(&self, path: &Path) -> Result<bool> {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("m4p"))
        {
            // El legado rechaza .m4p por DRM antes de inspeccionar el contenido.
            return Ok(true);
        }
        let mut file = File::open(path)?;
        let mut header = [0u8; 8];
        let mut read = 0usize;
        while read < header.len() {
            match file.read(&mut header[read..]) {
                Ok(0) => break,
                Ok(count) => read += count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(Error::Io(error)),
            }
        }
        Ok(read >= 8 && &header[4..8] == b"ftyp")
    }

    fn analyze_track(
        &self,
        path: &Path,
        _options: &BackendTrackOptions,
        sink: &mut dyn PcmSink,
        control: &WorkControl,
    ) -> Result<BackendTrackResult> {
        control.check_cancelled()?;
        let info = probe(path).map_err(map_aac_error)?;
        sink.begin_stream(
            info.sample_rate,
            info.decode_channels,
            ChannelLayout::from_channels(info.channels),
        )?;
        let local = if control.total_bytes().is_some() {
            control.clone()
        } else {
            control.clone().with_total_bytes(100)
        };
        let mut sink_error: Option<Error> = None;
        let mut last_percent: i32 = -1;
        let analysis = analyze(
            path,
            |samples, channels| match sink.push_pcm_f64(samples, channels) {
                Ok(()) => true,
                Err(error) => {
                    sink_error = Some(error);
                    false
                }
            },
            |percent| {
                if local.is_cancelled() {
                    return false;
                }
                let Ok(percent_i32) = i32::try_from(percent) else {
                    return false;
                };
                if percent_i32 > last_percent {
                    last_percent = percent_i32;
                    local.report(ProgressStage::Decode, u64::from(percent), 0);
                }
                true
            },
        )
        .map_err(map_aac_error)?;
        if let Some(error) = sink_error {
            return Err(error);
        }
        sink.set_peak_amplitude(analysis.peak_amplitude);
        Ok(BackendTrackResult {
            min_global_gain: analysis.min_gain,
            max_global_gain: analysis.max_gain,
            stream: StreamInfo {
                format: AudioFormat::Aac,
                codec: AudioCodec::AacLc,
                sample_rate: analysis.sample_rate,
                channels: analysis.channels,
                channel_layout: ChannelLayout::from_channels(analysis.channels),
                decode_channels: analysis.decode_channels,
                sample_count: Some(analysis.sample_count),
            },
        })
    }

    fn validate(&self, path: &Path) -> Result<StreamInfo> {
        let info = probe(path).map_err(map_aac_error)?;
        Ok(StreamInfo {
            format: AudioFormat::Aac,
            codec: AudioCodec::AacLc,
            sample_rate: info.sample_rate,
            channels: info.channels,
            channel_layout: ChannelLayout::from_channels(info.channels),
            decode_channels: info.decode_channels,
            sample_count: Some(info.sample_count),
        })
    }

    fn resolve_tag_format(&self, path: &Path, requested: TagFormat) -> Result<ResolvedTagFormat> {
        match requested {
            TagFormat::Auto => Ok(ResolvedTagFormat::Ilst),
            TagFormat::None => Ok(ResolvedTagFormat::None),
            TagFormat::Ape | TagFormat::Id3v2 => Err(Error::InvalidInput(format!(
                "las etiquetas APE/ID3v2 no están soportadas en AAC ({}); use auto o none",
                path.display()
            ))),
        }
    }

    fn read_replaygain(&self, path: &Path, format: ResolvedTagFormat) -> Result<ReplayGainInfo> {
        match format {
            ResolvedTagFormat::None => Ok(ReplayGainInfo::default()),
            ResolvedTagFormat::Ilst => {
                let tags = read_tags(path).map_err(map_aac_error)?;
                Ok(tags_to_info(&tags))
            }
            ResolvedTagFormat::Ape | ResolvedTagFormat::Id3v2 => Err(Error::InvalidInput(
                "las etiquetas APE/ID3v2 no están soportadas en AAC".to_string(),
            )),
        }
    }

    fn edit_track(&self, request: &BackendEditRequest<'_>) -> Result<RewriteReport> {
        if matches!(request.tag_write, TagWrite::None) && request.change.is_noop() {
            return Ok(RewriteReport::default());
        }
        let (updates, clear_mask) = match request.tag_write {
            TagWrite::None => (AacTagUpdates::default(), 0),
            TagWrite::Ilst(info) => (updates_from_info(info), 0),
            TagWrite::Delete { .. } => (AacTagUpdates::default(), TAG_ALL),
            TagWrite::Ape(_) | TagWrite::Id3(_) => {
                return Err(Error::InvalidInput(
                    "las etiquetas APE/ID3v2 no están soportadas en AAC".to_string(),
                ));
            }
        };
        let outcome = edit_file_atomic(
            request.path,
            request.change.left,
            request.change.right,
            &updates,
            clear_mask,
            request.preserve_timestamps,
            request.control,
        )?;
        Ok(RewriteReport {
            changed: true,
            bytes_written: outcome.bytes_written,
            patched_frames: outcome.patched_fields,
        })
    }
}
