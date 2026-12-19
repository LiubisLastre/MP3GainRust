//! Subcomandos modernos de la CLI de MP3Gain.

use std::collections::HashMap;
use std::fmt::Write as FmtWrite;
use std::path::{Path, PathBuf};

use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, AudioFormat, EditOptions, Error as CoreError, LoudnessMetrics,
    ParseOptions, StreamInfo, TargetLoudness, db_to_gain_steps,
};
use mp3gain_engine::{
    AnalysisBatch, AnalysisRequest, ApplyRequest, BatchControl, ClipPolicy, EffectiveGain,
    ExportAlbum, ExportRow, FileFailure, FileOutcome, FormatRegistry, GainRangePolicy,
    OutcomeWarning, PresetId, Session, SessionEntry, SessionWarning, TagDeleteRequest, TagFields,
    TagFormat, TagSetRequest, TagShowRequest, TargetVolume, UndoRequest,
    analyze_paths_with_formats, apply_gain_batch_with_formats, default_jobs, logical_processors,
    recommended_jobs_for, render_export_csv, render_export_json, tag_delete_batch_with_formats,
    tag_set_batch_with_formats, tag_show_batch_with_formats, undo_batch_with_formats,
};
use mp3gain_tags::ReplayGainInfo;

use crate::CliEnv;
use crate::i18n::{Lang, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Human,
    Json,
    Csv,
}

#[derive(Debug, Clone)]
struct ParsedModern {
    format: OutputFormat,
    dry_run: bool,
    backup: Option<bool>,
    yes: bool,
    jobs: usize,
    album: Option<bool>,
    peak_only: bool,
    target_volume: Option<TargetVolume>,
    preset: Option<PresetId>,
    analysis_mode: Option<AnalysisMode>,
    target_lufs: Option<TargetLoudness>,
    save_session: Option<PathBuf>,
    load_session: Option<PathBuf>,
    clip_policy: ClipPolicy,
    tag_format: TagFormat,
    lang: Lang,
    help: bool,
    tag_fields: TagFields,
    files: Vec<PathBuf>,
}

fn prescan_lang(args: &[String]) -> Lang {
    let mut value: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        if let Some(rest) = args[index].strip_prefix("--lang=") {
            value = Some(rest.to_string());
        } else if args[index] == "--lang" {
            if let Some(next) = args.get(index + 1) {
                value = Some(next.clone());
            }
        }
        index += 1;
    }
    Lang::detect(value.as_deref())
}

fn parse_pair(value: &str, name: &str) -> std::result::Result<(i32, i32), String> {
    let (left, right) = value
        .split_once(',')
        .ok_or_else(|| format!("valor inválido para {name}: {value}"))?;
    let left = left
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("valor inválido para {name}: {value}"))?;
    let right = right
        .trim()
        .parse::<i32>()
        .map_err(|_| format!("valor inválido para {name}: {value}"))?;
    Ok((left.clamp(0, 255), right.clamp(0, 255)))
}

fn parse_undo(value: &str) -> std::result::Result<(i32, i32, bool), String> {
    let mut parts = value.splitn(3, ',');
    let left = parts
        .next()
        .ok_or_else(|| "valor inválido para --undo".to_string())?
        .trim()
        .parse::<i32>()
        .map_err(|_| "valor inválido para --undo".to_string())?;
    let right = parts
        .next()
        .ok_or_else(|| "valor inválido para --undo".to_string())?
        .trim()
        .parse::<i32>()
        .map_err(|_| "valor inválido para --undo".to_string())?;
    let flag = parts
        .next()
        .ok_or_else(|| "valor inválido para --undo".to_string())?
        .trim();
    let wrap = match flag.chars().next().map(|ch| ch.to_ascii_uppercase()) {
        Some('W') => true,
        Some('N') => false,
        _ => return Err("valor inválido para --undo".to_string()),
    };
    Ok((left, right, wrap))
}

fn take_value(
    name: &str,
    inline: Option<&str>,
    args: &[String],
    index: &mut usize,
) -> std::result::Result<String, String> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    if *index + 1 < args.len() {
        *index += 1;
        return Ok(args[*index].clone());
    }
    Err(format!("falta el valor para {name}"))
}

fn parse_modern_args(
    args: &[String],
    allow_tag_fields: bool,
) -> std::result::Result<ParsedModern, String> {
    let lang = prescan_lang(args);
    let mut parsed = ParsedModern {
        format: OutputFormat::Human,
        dry_run: false,
        backup: None,
        yes: false,
        jobs: default_jobs(),
        album: None,
        peak_only: false,
        target_volume: None,
        preset: None,
        analysis_mode: None,
        target_lufs: None,
        save_session: None,
        load_session: None,
        clip_policy: ClipPolicy::Error,
        tag_format: TagFormat::Auto,
        lang,
        help: false,
        tag_fields: TagFields::default(),
        files: Vec::new(),
    };
    let mut index = 0usize;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            index += 1;
            while index < args.len() {
                parsed.files.push(PathBuf::from(&args[index]));
                index += 1;
            }
            break;
        }
        if !arg.starts_with('-') {
            parsed.files.push(PathBuf::from(arg));
            index += 1;
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (arg.as_str(), None),
        };
        match name {
            "--help" | "-h" => parsed.help = true,
            "--json" => parsed.format = OutputFormat::Json,
            "--csv" => parsed.format = OutputFormat::Csv,
            "--format" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.format = match value.as_str() {
                    "human" => OutputFormat::Human,
                    "json" => OutputFormat::Json,
                    "csv" => OutputFormat::Csv,
                    other => return Err(format!("formato desconocido: {other}")),
                };
            }
            "--lang" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.lang =
                    Lang::parse(&value).ok_or_else(|| format!("idioma no soportado: {value}"))?;
            }
            "--jobs" => {
                let value = take_value(name, inline, args, &mut index)?;
                let jobs = value
                    .parse::<usize>()
                    .map_err(|_| format!("valor inválido para --jobs: {value}"))?;
                if jobs == 0 {
                    return Err("--jobs debe ser mayor que 0".to_string());
                }
                parsed.jobs = jobs;
            }
            "--target-volume" => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --target-volume: {value}"))?;
                parsed.target_volume =
                    Some(TargetVolume::new(number).map_err(|error| error.to_string())?);
            }
            "--preset" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.preset = Some(
                    PresetId::parse(&value)
                        .ok_or_else(|| format!("preset desconocido: {value}"))?,
                );
            }
            "--analysis-mode" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.analysis_mode = Some(
                    AnalysisMode::parse(&value)
                        .ok_or_else(|| format!("modo de análisis desconocido: {value}"))?,
                );
            }
            "--target-lufs" => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --target-lufs: {value}"))?;
                parsed.target_lufs =
                    Some(TargetLoudness::new(number).map_err(|error| error.to_string())?);
            }
            "--save-session" => {
                let value = take_value(name, inline, args, &mut index)?;
                if value.is_empty() {
                    return Err("--save-session requiere una ruta".to_string());
                }
                parsed.save_session = Some(PathBuf::from(value));
            }
            "--load-session" => {
                let value = take_value(name, inline, args, &mut index)?;
                if value.is_empty() {
                    return Err("--load-session requiere una ruta".to_string());
                }
                parsed.load_session = Some(PathBuf::from(value));
            }
            "--clip-policy" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.clip_policy = match value.as_str() {
                    "error" => ClipPolicy::Error,
                    "skip" => ClipPolicy::Skip,
                    "clamp" => ClipPolicy::Clamp,
                    "allow" => ClipPolicy::Allow,
                    other => return Err(format!("política de clipping desconocida: {other}")),
                };
            }
            "--tag-format" => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.tag_format = match value.as_str() {
                    "auto" => TagFormat::Auto,
                    "ape" => TagFormat::Ape,
                    "id3v2" => TagFormat::Id3v2,
                    "none" => TagFormat::None,
                    other => return Err(format!("formato de etiqueta desconocido: {other}")),
                };
            }
            "--track" => parsed.album = Some(false),
            "--album" => parsed.album = Some(true),
            "--peak" => parsed.peak_only = true,
            "--dry-run" => parsed.dry_run = true,
            "--backup" => parsed.backup = Some(true),
            "--no-backup" => parsed.backup = Some(false),
            "--yes" => parsed.yes = true,
            "--track-gain" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --track-gain: {value}"))?;
                if !number.is_finite() {
                    return Err("--track-gain no es finito".to_string());
                }
                parsed.tag_fields.track_gain = Some(number);
            }
            "--track-peak" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --track-peak: {value}"))?;
                if !number.is_finite() {
                    return Err("--track-peak no es finito".to_string());
                }
                parsed.tag_fields.track_peak = Some(number);
            }
            "--album-gain" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --album-gain: {value}"))?;
                if !number.is_finite() {
                    return Err("--album-gain no es finito".to_string());
                }
                parsed.tag_fields.album_gain = Some(number);
            }
            "--album-peak" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                let number = value
                    .parse::<f64>()
                    .map_err(|_| format!("valor inválido para --album-peak: {value}"))?;
                if !number.is_finite() {
                    return Err("--album-peak no es finito".to_string());
                }
                parsed.tag_fields.album_peak = Some(number);
            }
            "--min-max" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.tag_fields.min_max = Some(parse_pair(&value, "--min-max")?);
            }
            "--album-min-max" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.tag_fields.album_min_max = Some(parse_pair(&value, "--album-min-max")?);
            }
            "--undo" if allow_tag_fields => {
                let value = take_value(name, inline, args, &mut index)?;
                parsed.tag_fields.undo = Some(parse_undo(&value)?);
            }
            other => return Err(format!("opción desconocida: {other}")),
        }
        index += 1;
    }
    Ok(parsed)
}

struct ResolvedAnalysis {
    mode: AnalysisMode,
    target_volume: TargetVolume,
    target_loudness: TargetLoudness,
}

fn has_analysis_options(options: &ParsedModern) -> bool {
    options.preset.is_some()
        || options.analysis_mode.is_some()
        || options.target_lufs.is_some()
        || options.target_volume.is_some()
}

fn resolve_analysis_options(
    options: &ParsedModern,
) -> std::result::Result<ResolvedAnalysis, String> {
    let preset = options
        .preset
        .map(PresetId::resolve)
        .transpose()
        .map_err(|error| error.to_string())?;
    let preset_mode = preset.map_or(AnalysisMode::Classic, |preset| preset.analysis_mode);
    let mode = options.analysis_mode.unwrap_or(preset_mode);
    let mut target_volume = preset
        .and_then(|preset| preset.target_volume)
        .unwrap_or_default();
    let mut target_loudness = preset
        .and_then(|preset| preset.target_loudness)
        .unwrap_or_default();
    if let Some(value) = options.target_volume {
        target_volume = value;
    }
    if let Some(value) = options.target_lufs {
        target_loudness = value;
    }

    match mode {
        AnalysisMode::Classic => {
            if options.target_lufs.is_some() {
                return Err("--target-lufs requiere el modo R128".to_string());
            }
            if options.analysis_mode == Some(AnalysisMode::Classic)
                && options
                    .preset
                    .is_some_and(|preset| preset.analysis_mode() == AnalysisMode::EbuR128)
            {
                return Err(
                    "--analysis-mode classic no es compatible con un preset R128".to_string(),
                );
            }
        }
        AnalysisMode::EbuR128 => {
            if options.target_volume.is_some() {
                return Err("--target-volume solo es válido en modo clásico".to_string());
            }
        }
    }

    Ok(ResolvedAnalysis {
        mode,
        target_volume,
        target_loudness,
    })
}

#[derive(Debug, Clone, Default)]
struct FileResult {
    path: String,
    status: String,
    format: Option<&'static str>,
    codec: Option<&'static str>,
    channels: Option<u8>,
    sample_rate_hz: Option<u32>,
    track_gain_db: Option<f64>,
    track_gain_steps: Option<i32>,
    track_peak: Option<f64>,
    min_gain: Option<i32>,
    max_gain: Option<i32>,
    album_gain_db: Option<f64>,
    album_gain_steps: Option<i32>,
    album_peak: Option<f64>,
    album_min_gain: Option<i32>,
    album_max_gain: Option<i32>,
    undo_left: Option<i32>,
    undo_right: Option<i32>,
    undo_wrap: Option<bool>,
    applied_steps: Option<i32>,
    target_volume_db: Option<f64>,
    effective_track_gain_db: Option<f64>,
    effective_track_gain_steps: Option<i32>,
    effective_album_gain_db: Option<f64>,
    effective_album_gain_steps: Option<i32>,
    loudness_lufs: Option<f64>,
    loudness_range_lu: Option<f64>,
    true_peak: Option<f64>,
    true_peak_db: Option<f64>,
    warnings: Vec<String>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
struct AlbumOutput {
    gain_db: f64,
    gain_steps: i32,
    peak: f64,
    min_gain: i32,
    max_gain: i32,
    effective_gain_db: Option<f64>,
    effective_gain_steps: Option<i32>,
    loudness_lufs: Option<f64>,
    loudness_range_lu: Option<f64>,
    true_peak: Option<f64>,
    true_peak_db: Option<f64>,
}

fn fill_loudness_fields(result: &mut FileResult, metrics: Option<LoudnessMetrics>) {
    if let Some(metrics) = metrics {
        result.loudness_lufs = metrics.integrated_lufs;
        result.loudness_range_lu = metrics.loudness_range_lu;
        result.true_peak = Some(metrics.true_peak);
        result.true_peak_db = metrics.true_peak_db;
    }
}

fn fill_info(result: &mut FileResult, info: &ReplayGainInfo) {
    if info.have_track_gain {
        result.track_gain_db = Some(info.track_gain);
        result.track_gain_steps = db_to_gain_steps(info.track_gain).ok();
    }
    if info.have_track_peak {
        result.track_peak = Some(info.track_peak);
    }
    if info.have_min_max {
        result.min_gain = Some(info.min_gain);
        result.max_gain = Some(info.max_gain);
    }
    if info.have_album_gain {
        result.album_gain_db = Some(info.album_gain);
        result.album_gain_steps = db_to_gain_steps(info.album_gain).ok();
    }
    if info.have_album_peak {
        result.album_peak = Some(info.album_peak);
    }
    if info.have_album_min_max {
        result.album_min_gain = Some(info.album_min_gain);
        result.album_max_gain = Some(info.album_max_gain);
    }
    if info.have_undo {
        result.undo_left = Some(info.undo_left);
        result.undo_right = Some(info.undo_right);
        result.undo_wrap = Some(info.undo_wrap);
    }
}

fn fill_stream_info(result: &mut FileResult, stream: Option<StreamInfo>) {
    if let Some(stream) = stream {
        result.format = Some(stream.format.as_str());
        if stream.format == AudioFormat::Aac {
            result.codec = Some(stream.codec.as_str());
            result.channels = Some(stream.channels);
            result.sample_rate_hz = Some(stream.sample_rate);
        }
    }
}

fn fill_file_format(
    result: &mut FileResult,
    formats: &FormatRegistry,
    path: &Path,
    stream: Option<StreamInfo>,
) {
    fill_stream_info(result, stream);
    if result.format.is_none() {
        if let Ok(format) = formats.detect_format(path) {
            result.format = Some(format.as_str());
        }
    }
}

fn backup_flags(options: &ParsedModern) -> (bool, bool) {
    (options.backup == Some(true), options.backup.is_none())
}

fn confirm_if_needed(env: &mut CliEnv<'_>, options: &ParsedModern) -> bool {
    if options.dry_run || options.yes || !env.interactive {
        return true;
    }
    let prompt = text(options.lang, "confirm");
    let _ = write!(env.stderr, "{prompt}");
    let _ = env.stderr.flush();
    let mut line = String::new();
    match env.stdin.read_line(&mut line) {
        Ok(0) | Err(_) => false,
        Ok(_) => {
            let answer = line.trim().to_ascii_lowercase();
            matches!(answer.as_str(), "y" | "yes" | "s" | "si" | "sí")
        }
    }
}

fn render_warning(lang: Lang, warning: &OutcomeWarning) -> String {
    match warning {
        OutcomeWarning::ClipSkipped => text(lang, "clip_skipped").to_string(),
        OutcomeWarning::ClipClamped {
            original_steps,
            clamped_steps,
        } => format!(
            "{} ({original_steps} -> {clamped_steps})",
            text(lang, "clip_clamped")
        ),
        OutcomeWarning::ClipAllowed => text(lang, "clip_allowed").to_string(),
        OutcomeWarning::GainRangeClamped {
            original_steps,
            clamped_steps,
        } => format!(
            "{} ({original_steps} -> {clamped_steps})",
            text(lang, "gain_range_clamped")
        ),
        OutcomeWarning::AacUndoNotBitExact => text(lang, "aac_undo_not_bit_exact").to_string(),
        OutcomeWarning::BackupCreated { path } => {
            format!("{}: {}", text(lang, "backup"), path.display())
        }
    }
}

fn render_engine_error(lang: Lang, error: &CoreError) -> String {
    match error {
        CoreError::DrmProtected => text(lang, "error_drm").to_string(),
        CoreError::AlacUnsupported => text(lang, "error_alac").to_string(),
        CoreError::HeAacUnsupported => text(lang, "error_he_aac").to_string(),
        CoreError::MultipleAudioTracks => text(lang, "error_multi_audio").to_string(),
        CoreError::NoAudioSamples => text(lang, "error_no_samples").to_string(),
        CoreError::GainOutOfRange => text(lang, "error_gain_range").to_string(),
        CoreError::InvalidChannelGain => text(lang, "error_invalid_channel_gain").to_string(),
        CoreError::InvalidContainer(_) => text(lang, "error_invalid_container").to_string(),
        CoreError::UnsupportedFormat(_) => text(lang, "error_unsupported_format").to_string(),
        CoreError::UnsupportedChannelLayout(channels) => {
            format!("{} ({channels})", text(lang, "error_unsupported_layout"))
        }
        CoreError::NoValidFrames => text(lang, "error_no_valid_frames").to_string(),
        CoreError::TruncatedFrame { .. } => text(lang, "error_truncated_frame").to_string(),
        other => other.to_string(),
    }
}

fn render_failure(lang: Lang, failure: &FileFailure) -> String {
    match failure {
        FileFailure::Engine(error) => render_engine_error(lang, error),
        FileFailure::ClipError => text(lang, "clip_error").to_string(),
        FileFailure::NoUndo => text(lang, "no_undo").to_string(),
        FileFailure::TagFormatNone => text(lang, "tag_format_none").to_string(),
        FileFailure::AlbumAnalysisFailed => text(lang, "album_failed").to_string(),
        FileFailure::AnalysisNeeded => text(lang, "gui_analyze_needed").to_string(),
    }
}

fn outcome_to_result(outcome: &FileOutcome, lang: Lang, formats: &FormatRegistry) -> FileResult {
    let mut result = FileResult {
        path: outcome.path.display().to_string(),
        status: outcome.status.as_str().to_string(),
        ..FileResult::default()
    };
    if let Some(track) = outcome.track {
        result.track_gain_db = Some(track.gain_db);
        result.track_gain_steps = Some(track.gain_steps);
        result.track_peak = Some(
            track
                .loudness
                .map_or(track.max_amplitude / 32_768.0, |metrics| metrics.true_peak),
        );
        result.min_gain = Some(i32::from(track.min_global_gain));
        result.max_gain = Some(i32::from(track.max_global_gain));
        fill_loudness_fields(&mut result, track.loudness);
    }
    if let Some(album) = outcome.album {
        result.album_gain_db = Some(album.gain_db);
        result.album_gain_steps = Some(album.gain_steps);
        result.album_peak = Some(
            album
                .loudness
                .map_or(album.max_peak, |metrics| metrics.true_peak),
        );
        result.album_min_gain = Some(i32::from(album.min_global_gain));
        result.album_max_gain = Some(i32::from(album.max_global_gain));
    }
    if let Some(info) = &outcome.tag_info {
        fill_info(&mut result, info);
    }
    result.applied_steps = outcome.applied_steps;
    if let Some(effective) = outcome.effective_track {
        result.effective_track_gain_db = Some(effective.gain_db);
        result.effective_track_gain_steps = Some(effective.gain_steps);
    }
    if let Some(effective) = outcome.effective_album {
        result.effective_album_gain_db = Some(effective.gain_db);
        result.effective_album_gain_steps = Some(effective.gain_steps);
    }
    let stream = outcome
        .stream
        .or_else(|| outcome.track.and_then(|track| track.stream));
    fill_file_format(&mut result, formats, &outcome.path, stream);
    result.warnings = outcome
        .warnings
        .iter()
        .map(|warning| render_warning(lang, warning))
        .collect();
    result.error = outcome
        .error
        .as_ref()
        .map(|failure| render_failure(lang, failure));
    result
}

fn export_row(file: &FileResult) -> ExportRow {
    ExportRow {
        path: file.path.clone(),
        status: file.status.clone(),
        format: file.format,
        codec: file.codec,
        channels: file.channels,
        sample_rate_hz: file.sample_rate_hz,
        track_gain_db: file.track_gain_db,
        track_gain_steps: file.track_gain_steps,
        track_peak: file.track_peak,
        min_gain: file.min_gain,
        max_gain: file.max_gain,
        album_gain_db: file.album_gain_db,
        album_gain_steps: file.album_gain_steps,
        album_peak: file.album_peak,
        album_min_gain: file.album_min_gain,
        album_max_gain: file.album_max_gain,
        undo_left: file.undo_left,
        undo_right: file.undo_right,
        undo_wrap: file.undo_wrap,
        applied_steps: file.applied_steps,
        target_volume_db: file.target_volume_db,
        effective_track_gain_db: file.effective_track_gain_db,
        effective_track_gain_steps: file.effective_track_gain_steps,
        effective_album_gain_db: file.effective_album_gain_db,
        effective_album_gain_steps: file.effective_album_gain_steps,
        loudness_lufs: file.loudness_lufs,
        loudness_range_lu: file.loudness_range_lu,
        true_peak: file.true_peak,
        true_peak_db: file.true_peak_db,
        warnings: file.warnings.clone(),
        error: file.error.clone(),
    }
}

fn export_album(album: &AlbumOutput) -> ExportAlbum {
    ExportAlbum {
        gain_db: album.gain_db,
        gain_steps: album.gain_steps,
        peak: album.peak,
        min_gain: album.min_gain,
        max_gain: album.max_gain,
        effective_gain_db: album.effective_gain_db,
        effective_gain_steps: album.effective_gain_steps,
        loudness_lufs: album.loudness_lufs,
        loudness_range_lu: album.loudness_range_lu,
        true_peak: album.true_peak,
        true_peak_db: album.true_peak_db,
    }
}

fn render_json(
    command: &str,
    files: &[FileResult],
    album: Option<&AlbumOutput>,
    target_volume_db: Option<f64>,
    analysis_mode: AnalysisMode,
    target_lufs: Option<f64>,
) -> String {
    let rows: Vec<ExportRow> = files.iter().map(export_row).collect();
    let album = album.map(export_album);
    render_export_json(
        command,
        &rows,
        album.as_ref(),
        analysis_mode,
        target_volume_db,
        target_lufs,
    )
}

fn render_csv(
    files: &[FileResult],
    album: Option<&AlbumOutput>,
    target_volume_db: Option<f64>,
    analysis_mode: AnalysisMode,
    target_lufs: Option<f64>,
) -> String {
    let rows: Vec<ExportRow> = files.iter().map(export_row).collect();
    let album = album.map(export_album);
    render_export_csv(
        &rows,
        album.as_ref(),
        analysis_mode,
        target_volume_db,
        target_lufs,
    )
}

fn render_human(
    lang: Lang,
    command: &str,
    files: &[FileResult],
    album: Option<&AlbumOutput>,
    target_volume_db: Option<f64>,
    analysis_mode: AnalysisMode,
    target_lufs: Option<f64>,
) -> String {
    let mut out = String::new();
    if analysis_mode == AnalysisMode::EbuR128 {
        let _ = writeln!(out, "{}: r128", text(lang, "analysis_mode"));
    }
    for file in files {
        let _ = writeln!(
            out,
            "{}: {}{}",
            file.path,
            file.status,
            file.error
                .as_deref()
                .map_or_else(String::new, |error| format!(" — {error}"))
        );
        if let Some(gain) = file.track_gain_db {
            let steps = file.track_gain_steps.unwrap_or(0);
            let _ = writeln!(
                out,
                "  {}: {gain:.6} dB ({steps} steps)",
                text(lang, "cli_track_gain")
            );
        }
        if command == "tag" {
            if let Some(peak) = file.track_peak {
                let _ = writeln!(out, "  track_peak: {peak:.6}");
            }
            if let (Some(min), Some(max)) = (file.min_gain, file.max_gain) {
                let _ = writeln!(out, "  min/max: {min},{max}");
            }
            if let Some(gain) = file.album_gain_db {
                let _ = writeln!(out, "  album_gain: {gain:.6} dB");
            }
            if let Some(peak) = file.album_peak {
                let _ = writeln!(out, "  album_peak: {peak:.6}");
            }
            if let (Some(left), Some(right)) = (file.undo_left, file.undo_right) {
                let _ = writeln!(
                    out,
                    "  undo: {left},{right},{}",
                    if file.undo_wrap.unwrap_or(false) {
                        'W'
                    } else {
                        'N'
                    }
                );
            }
        }
        if let (Some(target), Some(gain)) = (target_volume_db, file.effective_track_gain_db) {
            let steps = file.effective_track_gain_steps.unwrap_or(0);
            let _ = writeln!(
                out,
                "  target volume: {target:.1} dB; effective track gain: {gain:.6} dB ({steps} steps)"
            );
        }
        if analysis_mode == AnalysisMode::EbuR128 {
            if let Some(lufs) = file.loudness_lufs {
                let _ = writeln!(out, "  {}: {lufs:.2} LUFS", text(lang, "loudness_lufs"));
            }
            if let Some(range) = file.loudness_range_lu {
                let _ = writeln!(out, "  {}: {range:.2} LU", text(lang, "loudness_range"));
            }
            if let Some(peak_db) = file.true_peak_db {
                let _ = writeln!(out, "  {}: {peak_db:.2} dBTP", text(lang, "true_peak"));
            }
            if let (Some(target), Some(gain)) = (target_lufs, file.effective_track_gain_db) {
                let steps = file.effective_track_gain_steps.unwrap_or(0);
                let _ = writeln!(
                    out,
                    "  {}: {target:.1} LUFS; effective track gain: {gain:.6} dB ({steps} steps)",
                    text(lang, "target_loudness")
                );
            }
        }
        if let Some(steps) = file.applied_steps {
            let _ = writeln!(out, "  {}: {steps}", text(lang, "cli_applied_steps"));
        }
        for warning in &file.warnings {
            let _ = writeln!(out, "  warning: {warning}");
        }
    }
    if let Some(album) = album {
        let _ = writeln!(
            out,
            "{}: {:.6} dB ({} steps), peak {:.6}, min/max {},{}",
            text(lang, "cli_album"),
            album.gain_db,
            album.gain_steps,
            album.peak,
            album.min_gain,
            album.max_gain
        );
        if let (Some(target), Some(gain), Some(steps)) = (
            target_volume_db,
            album.effective_gain_db,
            album.effective_gain_steps,
        ) {
            let _ = writeln!(
                out,
                "  target volume: {target:.1} dB; effective album gain: {gain:.6} dB ({steps} steps)"
            );
        }
        if analysis_mode == AnalysisMode::EbuR128 {
            if let Some(lufs) = album.loudness_lufs {
                let _ = writeln!(out, "  {}: {lufs:.2} LUFS", text(lang, "loudness_lufs"));
            }
            if let Some(range) = album.loudness_range_lu {
                let _ = writeln!(out, "  {}: {range:.2} LU", text(lang, "loudness_range"));
            }
            if let Some(peak_db) = album.true_peak_db {
                let _ = writeln!(out, "  {}: {peak_db:.2} dBTP", text(lang, "true_peak"));
            }
            if let (Some(target), Some(gain), Some(steps)) = (
                target_lufs,
                album.effective_gain_db,
                album.effective_gain_steps,
            ) {
                let _ = writeln!(
                    out,
                    "  {}: {target:.1} LUFS; effective album gain: {gain:.6} dB ({steps} steps)",
                    text(lang, "target_loudness")
                );
            }
        }
    }
    out
}

fn output_results(
    env: &mut CliEnv<'_>,
    options: &ParsedModern,
    command: &str,
    files: &[FileResult],
    album: Option<&AlbumOutput>,
    analysis_mode: AnalysisMode,
    target_lufs: Option<f64>,
) -> i32 {
    let target_volume_db =
        if matches!(command, "analyze" | "apply") && analysis_mode == AnalysisMode::Classic {
            options.target_volume.map(TargetVolume::db)
        } else {
            None
        };
    let rendered = match options.format {
        OutputFormat::Human => render_human(
            options.lang,
            command,
            files,
            album,
            target_volume_db,
            analysis_mode,
            target_lufs,
        ),
        OutputFormat::Json => render_json(
            command,
            files,
            album,
            target_volume_db,
            analysis_mode,
            target_lufs,
        ),
        OutputFormat::Csv => render_csv(files, album, target_volume_db, analysis_mode, target_lufs),
    };
    if let Err(error) = env.stdout.write_all(rendered.as_bytes()) {
        let _ = writeln!(env.stderr, "error: {error}");
        return 1;
    }
    if options.format == OutputFormat::Json {
        let _ = writeln!(env.stdout);
    }
    let errors = files.iter().filter(|file| file.error.is_some()).count();
    let ok = files.len().saturating_sub(errors);
    if errors == 0 {
        0
    } else if ok == 0 {
        1
    } else {
        3
    }
}

fn usage_error(env: &mut CliEnv<'_>, lang: Lang, message: &str) -> i32 {
    let _ = writeln!(env.stderr, "{}{message}", text(lang, "error_prefix"));
    2
}

fn warn_if_jobs_exceed_recommended(options: &ParsedModern, env: &mut CliEnv<'_>) {
    let detected = logical_processors();
    let recommended = recommended_jobs_for(detected);
    if options.jobs <= recommended {
        return;
    }
    let key = if options.jobs > detected {
        "cli_jobs_above_detected"
    } else {
        "cli_jobs_above_recommended"
    };
    let _ = writeln!(
        env.stderr,
        "{} ({} > {}; {} {})",
        text(options.lang, key),
        options.jobs,
        recommended,
        detected,
        text(options.lang, "cli_logical_processors")
    );
}

fn album_output(album: &AlbumAnalysis, effective: Option<EffectiveGain>) -> AlbumOutput {
    AlbumOutput {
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
    }
}

fn validate_tag_format(
    formats: &FormatRegistry,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> Option<i32> {
    if !matches!(options.tag_format, TagFormat::Ape | TagFormat::Id3v2) {
        return None;
    }
    for path in paths {
        if formats.detect_format(path).ok() == Some(AudioFormat::Aac) {
            return Some(usage_error(
                env,
                options.lang,
                text(options.lang, "aac_tag_format_unsupported"),
            ));
        }
    }
    None
}

fn cmd_analyze(
    program: &str,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> i32 {
    if paths.is_empty() {
        return usage_error(env, options.lang, "analyze requiere al menos un archivo");
    }
    let analysis = match resolve_analysis_options(options) {
        Ok(analysis) => analysis,
        Err(message) => return usage_error(env, options.lang, &message),
    };
    let r128 = analysis.mode == AnalysisMode::EbuR128;
    let want_album = options.album.unwrap_or(paths.len() > 1);
    let target_volume = analysis.target_volume;
    let formats = crate::format_registry();
    let request = AnalysisRequest {
        paths: paths.to_vec(),
        album_mode: want_album,
        peak_only: options.peak_only,
        jobs: options.jobs,
        parse_options: ParseOptions::default(),
        target_volume,
        analysis_mode: analysis.mode,
        target_loudness: analysis.target_loudness,
    };
    let batch = analyze_paths_with_formats(&request, &BatchControl::new(), &formats);
    let target_explicit = options.target_volume.is_some();
    let album_out = batch
        .album
        .as_ref()
        .map(|album| album_output(album, batch.effective_album));
    let mut files = Vec::with_capacity(paths.len());
    for (index, (path, result)) in paths.iter().zip(batch.tracks.iter()).enumerate() {
        let mut file = FileResult {
            path: path.display().to_string(),
            ..FileResult::default()
        };
        match result {
            Ok(track) => {
                file.status = "ok".to_string();
                file.track_gain_db = Some(track.gain_db);
                file.track_gain_steps = Some(track.gain_steps);
                file.track_peak = Some(
                    track
                        .loudness
                        .map_or(track.max_amplitude / 32_768.0, |metrics| metrics.true_peak),
                );
                fill_loudness_fields(&mut file, track.loudness);
                file.min_gain = Some(i32::from(track.min_global_gain));
                file.max_gain = Some(i32::from(track.max_global_gain));
                if target_explicit {
                    file.target_volume_db = Some(target_volume.db());
                }
                if target_explicit || r128 {
                    if let Some(effective) = batch.effective_tracks.get(index).copied().flatten() {
                        file.effective_track_gain_db = Some(effective.gain_db);
                        file.effective_track_gain_steps = Some(effective.gain_steps);
                    }
                }
            }
            Err(error) => {
                file.status = "error".to_string();
                file.error = Some(render_engine_error(options.lang, error));
            }
        }
        let stream = result.as_ref().ok().and_then(|track| track.stream);
        fill_file_format(&mut file, &formats, path, stream);
        if let Some(album) = &album_out {
            if file.error.is_none() {
                file.album_gain_db = Some(album.gain_db);
                file.album_gain_steps = Some(album.gain_steps);
                file.album_peak = Some(album.peak);
                file.album_min_gain = Some(album.min_gain);
                file.album_max_gain = Some(album.max_gain);
                if target_explicit || r128 {
                    file.effective_album_gain_db = album.effective_gain_db;
                    file.effective_album_gain_steps = album.effective_gain_steps;
                }
            }
        }
        files.push(file);
    }
    if let Some(session_path) = &options.save_session {
        let session = match build_session(&analysis, paths, &batch, want_album) {
            Ok(session) => session,
            Err(error) => {
                let _ = writeln!(env.stderr, "{}{error}", text(options.lang, "error_prefix"));
                return 1;
            }
        };
        if let Err(error) = session.save(session_path) {
            let _ = writeln!(env.stderr, "{}{error}", text(options.lang, "error_prefix"));
            return 1;
        }
    }
    let _ = program;
    let target_lufs = r128.then_some(analysis.target_loudness.lufs());
    output_results(
        env,
        options,
        "analyze",
        &files,
        album_out.as_ref(),
        analysis.mode,
        target_lufs,
    )
}

fn cmd_apply(
    program: &str,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> i32 {
    let session = match &options.load_session {
        Some(session_path) => match Session::load(session_path) {
            Ok(session) => Some(session),
            Err(error) => {
                let _ = writeln!(env.stderr, "{}{error}", text(options.lang, "error_prefix"));
                return 2;
            }
        },
        None => None,
    };
    let effective_paths: Vec<PathBuf> = if paths.is_empty() {
        session
            .as_ref()
            .map(|session| {
                session
                    .entries
                    .iter()
                    .map(|entry| entry.path.clone())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        paths.to_vec()
    };
    if effective_paths.is_empty() {
        return usage_error(env, options.lang, "apply requiere al menos un archivo");
    }
    let analysis = match &session {
        Some(session) => match resolve_session_analysis(options, session) {
            Ok(analysis) => analysis,
            Err(message) => return usage_error(env, options.lang, &message),
        },
        None => match resolve_analysis_options(options) {
            Ok(analysis) => analysis,
            Err(message) => return usage_error(env, options.lang, &message),
        },
    };
    let formats = crate::format_registry();
    if let Some(code) = validate_tag_format(&formats, &effective_paths, options, env) {
        return code;
    }
    if !confirm_if_needed(env, options) {
        let _ = writeln!(env.stderr, "{}", text(options.lang, "cancelled"));
        return 1;
    }
    let (backup, backup_aac) = backup_flags(options);
    let target_volume = analysis.target_volume;
    let album_mode = options.album.unwrap_or(false);
    let (precomputed, session_warnings) = match &session {
        Some(session) => {
            let outcome = session.precomputed_for_paths(
                &effective_paths,
                album_mode,
                ParseOptions::default(),
                options.jobs,
                &formats,
                &BatchControl::new(),
            );
            (Some(outcome.precomputed), outcome.warnings)
        }
        None => (None, Vec::new()),
    };
    let request = ApplyRequest {
        paths: effective_paths.clone(),
        album_mode,
        target_volume,
        analysis_mode: analysis.mode,
        target_loudness: analysis.target_loudness,
        clip_policy: options.clip_policy,
        range_policy: GainRangePolicy::Clamp,
        tag_format: options.tag_format,
        dry_run: options.dry_run,
        backup,
        backup_aac,
        jobs: options.jobs,
        edit_options: EditOptions::default(),
        parse_options: ParseOptions::default(),
        precomputed,
        steps_override: None,
    };
    let batch = apply_gain_batch_with_formats(&request, &BatchControl::new(), &formats);
    let target_explicit = options.target_volume.is_some();
    let warning_map = session_warning_map(options.lang, &session_warnings);
    let files: Vec<FileResult> = batch
        .files
        .iter()
        .map(|outcome| {
            let mut result = outcome_to_result(outcome, options.lang, &formats);
            if target_explicit {
                result.target_volume_db = Some(target_volume.db());
            }
            if let Some(messages) = warning_map.get(&outcome.path) {
                let mut merged = messages.clone();
                merged.append(&mut result.warnings);
                result.warnings = merged;
            }
            result
        })
        .collect();
    let album_out = batch
        .album
        .as_ref()
        .map(|album| album_output(album, batch.effective_album));
    let _ = program;
    let target_lufs =
        (analysis.mode == AnalysisMode::EbuR128).then_some(analysis.target_loudness.lufs());
    output_results(
        env,
        options,
        "apply",
        &files,
        album_out.as_ref(),
        analysis.mode,
        target_lufs,
    )
}

fn resolve_session_analysis(
    options: &ParsedModern,
    session: &Session,
) -> std::result::Result<ResolvedAnalysis, String> {
    if !has_analysis_options(options) {
        return Ok(ResolvedAnalysis {
            mode: session.analysis_mode,
            target_volume: session.target_volume,
            target_loudness: session.target_loudness,
        });
    }
    let preset = options
        .preset
        .map(PresetId::resolve)
        .transpose()
        .map_err(|error| error.to_string())?;
    let defined_mode = options
        .analysis_mode
        .or_else(|| preset.map(|preset| preset.analysis_mode));
    if options.analysis_mode == Some(AnalysisMode::Classic)
        && options
            .preset
            .is_some_and(|preset| preset.analysis_mode() == AnalysisMode::EbuR128)
    {
        return Err("--analysis-mode classic no es compatible con un preset R128".to_string());
    }
    if options.target_lufs.is_some() && defined_mode != Some(AnalysisMode::EbuR128) {
        return Err("--target-lufs requiere el modo R128".to_string());
    }
    if options.target_volume.is_some() && defined_mode == Some(AnalysisMode::EbuR128) {
        return Err("--target-volume solo es válido en modo clásico".to_string());
    }
    let mode = defined_mode.unwrap_or(session.analysis_mode);
    if options.target_volume.is_some() && mode == AnalysisMode::EbuR128 {
        return Err("--target-volume solo es válido en modo clásico".to_string());
    }
    if let Some(explicit_mode) = defined_mode {
        if explicit_mode != session.analysis_mode {
            return Err(format!(
                "el modo de la sesión es {} y las opciones piden {}",
                session.analysis_mode.as_str(),
                explicit_mode.as_str()
            ));
        }
    }
    let explicit_volume = match mode {
        AnalysisMode::Classic => options.target_volume.map(TargetVolume::db).or_else(|| {
            preset
                .filter(|preset| preset.analysis_mode == AnalysisMode::Classic)
                .and_then(|preset| preset.target_volume)
                .map(TargetVolume::db)
        }),
        AnalysisMode::EbuR128 => None,
    };
    let explicit_lufs = match mode {
        AnalysisMode::EbuR128 => options.target_lufs.map(TargetLoudness::lufs).or_else(|| {
            preset
                .filter(|preset| preset.analysis_mode == AnalysisMode::EbuR128)
                .and_then(|preset| preset.target_loudness)
                .map(TargetLoudness::lufs)
        }),
        AnalysisMode::Classic => None,
    };
    if let Some(target) = explicit_volume {
        if (target - session.target_volume.db()).abs() > 1e-9 {
            return Err(format!(
                "el volumen objetivo de la sesión es {} dB y las opciones piden {target} dB",
                session.target_volume.db()
            ));
        }
    }
    if let Some(target) = explicit_lufs {
        if (target - session.target_loudness.lufs()).abs() > 1e-9 {
            return Err(format!(
                "la sonoridad objetivo de la sesión es {} LUFS y las opciones piden {target} LUFS",
                session.target_loudness.lufs()
            ));
        }
    }
    Ok(ResolvedAnalysis {
        mode: session.analysis_mode,
        target_volume: session.target_volume,
        target_loudness: session.target_loudness,
    })
}

fn build_session(
    analysis: &ResolvedAnalysis,
    paths: &[PathBuf],
    batch: &AnalysisBatch,
    album_mode: bool,
) -> mp3gain_core::Result<Session> {
    let mut session = Session::new(
        analysis.mode,
        analysis.target_volume,
        analysis.target_loudness,
    );
    let album_group = (album_mode && batch.album.is_some()).then_some("album");
    for (path, result) in paths.iter().zip(batch.tracks.iter()) {
        if let Ok(track) = result {
            session.entries.push(SessionEntry::capture(
                path,
                Some(track),
                album_group,
                batch.album.as_ref(),
            )?);
        }
    }
    Ok(session)
}

fn render_session_warning(lang: Lang, warning: &SessionWarning) -> String {
    let base = text(lang, warning.kind()).to_string();
    match warning {
        SessionWarning::SizeMismatch {
            expected, actual, ..
        } => format!("{base} ({expected} -> {actual} bytes)"),
        _ => base,
    }
}

fn session_warning_map(lang: Lang, warnings: &[SessionWarning]) -> HashMap<PathBuf, Vec<String>> {
    let mut map: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for warning in warnings {
        let message = render_session_warning(lang, warning);
        match warning {
            SessionWarning::AlbumRecomputed { paths } => {
                for path in paths {
                    map.entry(path.clone()).or_default().push(message.clone());
                }
            }
            _ => map
                .entry(warning.path().to_path_buf())
                .or_default()
                .push(message),
        }
    }
    map
}

fn cmd_undo(program: &str, paths: &[PathBuf], options: &ParsedModern, env: &mut CliEnv<'_>) -> i32 {
    if paths.is_empty() {
        return usage_error(env, options.lang, "undo requiere al menos un archivo");
    }
    let formats = crate::format_registry();
    if let Some(code) = validate_tag_format(&formats, paths, options, env) {
        return code;
    }
    if !confirm_if_needed(env, options) {
        let _ = writeln!(env.stderr, "{}", text(options.lang, "cancelled"));
        return 1;
    }
    let (backup, backup_aac) = backup_flags(options);
    let request = UndoRequest {
        paths: paths.to_vec(),
        tag_format: options.tag_format,
        dry_run: options.dry_run,
        backup,
        backup_aac,
        edit_options: EditOptions::default(),
        parse_options: ParseOptions::default(),
    };
    let batch = undo_batch_with_formats(&request, &BatchControl::new(), &formats);
    let files: Vec<FileResult> = batch
        .files
        .iter()
        .map(|outcome| outcome_to_result(outcome, options.lang, &formats))
        .collect();
    let _ = program;
    output_results(
        env,
        options,
        "undo",
        &files,
        None,
        AnalysisMode::Classic,
        None,
    )
}

fn cmd_tag_show(
    program: &str,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> i32 {
    if paths.is_empty() {
        return usage_error(env, options.lang, "tag show requiere al menos un archivo");
    }
    let formats = crate::format_registry();
    if let Some(code) = validate_tag_format(&formats, paths, options, env) {
        return code;
    }
    let request = TagShowRequest {
        paths: paths.to_vec(),
        tag_format: options.tag_format,
    };
    let batch = tag_show_batch_with_formats(&request, &BatchControl::new(), &formats);
    let files: Vec<FileResult> = batch
        .files
        .iter()
        .map(|outcome| outcome_to_result(outcome, options.lang, &formats))
        .collect();
    let _ = program;
    output_results(
        env,
        options,
        "tag",
        &files,
        None,
        AnalysisMode::Classic,
        None,
    )
}

fn tag_fields_present(fields: &TagFields) -> bool {
    fields.track_gain.is_some()
        || fields.track_peak.is_some()
        || fields.album_gain.is_some()
        || fields.album_peak.is_some()
        || fields.min_max.is_some()
        || fields.album_min_max.is_some()
        || fields.undo.is_some()
}

fn cmd_tag_set(
    program: &str,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> i32 {
    if paths.is_empty() {
        return usage_error(env, options.lang, "tag set requiere al menos un archivo");
    }
    if !tag_fields_present(&options.tag_fields) {
        return usage_error(
            env,
            options.lang,
            "tag set requiere al menos un campo ReplayGain/MP3Gain",
        );
    }
    let formats = crate::format_registry();
    if let Some(code) = validate_tag_format(&formats, paths, options, env) {
        return code;
    }
    if !confirm_if_needed(env, options) {
        let _ = writeln!(env.stderr, "{}", text(options.lang, "cancelled"));
        return 1;
    }
    let (backup, backup_aac) = backup_flags(options);
    let request = TagSetRequest {
        paths: paths.to_vec(),
        tag_format: options.tag_format,
        fields: options.tag_fields,
        dry_run: options.dry_run,
        backup,
        backup_aac,
        edit_options: EditOptions::default(),
        parse_options: ParseOptions::default(),
    };
    let batch = tag_set_batch_with_formats(&request, &BatchControl::new(), &formats);
    let files: Vec<FileResult> = batch
        .files
        .iter()
        .map(|outcome| outcome_to_result(outcome, options.lang, &formats))
        .collect();
    let _ = program;
    output_results(
        env,
        options,
        "tag",
        &files,
        None,
        AnalysisMode::Classic,
        None,
    )
}

fn cmd_tag_delete(
    program: &str,
    paths: &[PathBuf],
    options: &ParsedModern,
    env: &mut CliEnv<'_>,
) -> i32 {
    if paths.is_empty() {
        return usage_error(env, options.lang, "tag delete requiere al menos un archivo");
    }
    if options.tag_format == TagFormat::None {
        return usage_error(
            env,
            options.lang,
            "--tag-format=none no es válido para delete",
        );
    }
    let formats = crate::format_registry();
    if let Some(code) = validate_tag_format(&formats, paths, options, env) {
        return code;
    }
    if !confirm_if_needed(env, options) {
        let _ = writeln!(env.stderr, "{}", text(options.lang, "cancelled"));
        return 1;
    }
    let (backup, backup_aac) = backup_flags(options);
    let request = TagDeleteRequest {
        paths: paths.to_vec(),
        tag_format: options.tag_format,
        dry_run: options.dry_run,
        backup,
        backup_aac,
        edit_options: EditOptions::default(),
        parse_options: ParseOptions::default(),
    };
    let batch = tag_delete_batch_with_formats(&request, &BatchControl::new(), &formats);
    let files: Vec<FileResult> = batch
        .files
        .iter()
        .map(|outcome| outcome_to_result(outcome, options.lang, &formats))
        .collect();
    let _ = program;
    output_results(
        env,
        options,
        "tag",
        &files,
        None,
        AnalysisMode::Classic,
        None,
    )
}

/// Punto de entrada de la CLI moderna.
pub fn run_modern(program: &str, subcommand: &str, args: &[String], env: &mut CliEnv<'_>) -> i32 {
    let lang = prescan_lang(args);
    match subcommand {
        "version" | "--version" => {
            let parsed = parse_modern_args(args, false).unwrap_or_else(|_| ParsedModern {
                format: OutputFormat::Human,
                dry_run: false,
                backup: None,
                yes: false,
                jobs: default_jobs(),
                album: None,
                peak_only: false,
                target_volume: None,
                preset: None,
                analysis_mode: None,
                target_lufs: None,
                save_session: None,
                load_session: None,
                clip_policy: ClipPolicy::Error,
                tag_format: TagFormat::Auto,
                lang,
                help: false,
                tag_fields: TagFields::default(),
                files: Vec::new(),
            });
            let _ = env
                .stdout
                .write_all(text(parsed.lang, "version").as_bytes());
            0
        }
        "help" | "--help" => {
            let _ = env.stdout.write_all(text(lang, "help").as_bytes());
            0
        }
        "analyze" | "apply" | "undo" => {
            let parsed = match parse_modern_args(args, false) {
                Ok(parsed) => parsed,
                Err(message) => return usage_error(env, lang, &message),
            };
            if parsed.help {
                let _ = env.stdout.write_all(text(parsed.lang, "help").as_bytes());
                return 0;
            }
            if subcommand != "analyze" && parsed.peak_only {
                return usage_error(env, parsed.lang, "--peak solo es válido en analyze");
            }
            if subcommand != "analyze" && parsed.save_session.is_some() {
                return usage_error(env, parsed.lang, "--save-session solo es válido en analyze");
            }
            if subcommand != "apply" && parsed.load_session.is_some() {
                return usage_error(env, parsed.lang, "--load-session solo es válido en apply");
            }
            if subcommand == "undo" && has_analysis_options(&parsed) {
                return usage_error(
                    env,
                    parsed.lang,
                    "las opciones de análisis solo se aplican a analyze y apply",
                );
            }
            if matches!(subcommand, "analyze" | "apply") {
                warn_if_jobs_exceed_recommended(&parsed, env);
            }
            match subcommand {
                "analyze" => cmd_analyze(program, &parsed.files, &parsed, env),
                "apply" => cmd_apply(program, &parsed.files, &parsed, env),
                "undo" => cmd_undo(program, &parsed.files, &parsed, env),
                _ => 2,
            }
        }
        "tag" => {
            let Some(tag_sub) = args.first().map(String::as_str) else {
                return usage_error(
                    env,
                    lang,
                    "uso: mp3gain tag show|set|delete [opciones] <archivos>",
                );
            };
            if matches!(tag_sub, "help" | "--help" | "-h") {
                let _ = env.stdout.write_all(text(lang, "help").as_bytes());
                return 0;
            }
            let rest = &args[1..];
            let allow_fields = tag_sub == "set";
            let parsed = match parse_modern_args(rest, allow_fields) {
                Ok(parsed) => parsed,
                Err(message) => return usage_error(env, lang, &message),
            };
            if parsed.help {
                let _ = env.stdout.write_all(text(parsed.lang, "help").as_bytes());
                return 0;
            }
            if has_analysis_options(&parsed)
                || parsed.peak_only
                || parsed.save_session.is_some()
                || parsed.load_session.is_some()
            {
                return usage_error(
                    env,
                    parsed.lang,
                    "las opciones de análisis y sesión solo se aplican a analyze y apply",
                );
            }
            match tag_sub {
                "show" => cmd_tag_show(program, &parsed.files, &parsed, env),
                "set" => cmd_tag_set(program, &parsed.files, &parsed, env),
                "delete" => cmd_tag_delete(program, &parsed.files, &parsed, env),
                other => usage_error(
                    env,
                    parsed.lang,
                    &format!("subcomando tag desconocido: {other}"),
                ),
            }
        }
        other => usage_error(env, lang, &format!("subcomando desconocido: {other}")),
    }
}
