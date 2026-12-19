//! Pruebas de edición lossless AAC, etiquetas `ilst`, undo y escritura atómica
//! desde el motor con el backend AAC inyectado.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mp3gain_aac::{AacBackend, analyze, read_tags};
use mp3gain_core::{
    CancelToken, EditOptions, Error, Progress, ProgressStage, TrackAnalysis, db_to_gain_steps,
};
use mp3gain_engine::{
    AnalysisRequest, ApplyRequest, BatchControl, BatchProgressCallback, ConstantGainRequest,
    FileFailure, FileStatus, FormatRegistry, GainRangePolicy, Mp3Backend, OutcomeWarning,
    PrecomputedAnalysis, TagDeleteRequest, TagFields, TagFormat, TagSetRequest, TagShowRequest,
    UndoRequest, analyze_paths_with_formats, apply_constant_gain_batch_with_formats,
    apply_gain_batch_with_formats, tag_delete_batch_with_formats, tag_set_batch_with_formats,
    tag_show_batch_with_formats, undo_batch_with_formats,
};
use sha2::{Digest, Sha256};
use tempfile::tempdir;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn aac_fixture(name: &str) -> PathBuf {
    repo_root()
        .join("tests")
        .join("corpus")
        .join("aac")
        .join(name)
}

fn registry() -> FormatRegistry {
    let mut registry = FormatRegistry::new();
    registry.register(Arc::new(AacBackend::new()));
    registry.register(Arc::new(Mp3Backend::new()));
    registry
}

fn copy_fixture(dir: &Path, name: &str) -> PathBuf {
    let dest = dir.join(name);
    fs::copy(aac_fixture(name), &dest).expect("copiar fixture");
    dest
}

fn assert_no_temp_files(dir: &Path) {
    let leftovers: Vec<String> = fs::read_dir(dir)
        .expect("leer directorio")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".mp3gain-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "quedaron temporales huérfanos: {leftovers:?}"
    );
}

#[test]
fn apply_and_undo_aac_match_legacy_tags_and_audio() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let formats = registry();

    let applied = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let file = &applied.files[0];
    assert_eq!(file.status, FileStatus::Applied, "{:?}", file.error);
    assert_eq!(file.applied_steps, Some(-6));

    let tags = read_tags(&path).expect("leer etiquetas tras aplicar");
    assert!(
        (tags.track_gain.expect("track_gain") - 0.18).abs() < 0.01,
        "track_gain: {:?}",
        tags.track_gain
    );
    assert!(
        (tags.track_peak.expect("track_peak") - 0.31).abs() < 0.011,
        "track_peak: {:?}",
        tags.track_peak
    );
    assert_eq!(tags.track_minmax, Some((100, 181)));
    assert_eq!(tags.undo, Some((6, 6)));
    assert_eq!(tags.album_gain, None);
    let analysis = analyze(&path, |_, _| true, |_| true).expect("analizar tras aplicar");
    assert_eq!(analysis.min_gain, 100);
    assert_eq!(analysis.max_gain, 181);
    assert_no_temp_files(dir.path());

    let undone = undo_batch_with_formats(
        &UndoRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            ..UndoRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let file = &undone.files[0];
    assert_eq!(file.status, FileStatus::Undone, "{:?}", file.error);
    assert_eq!(file.applied_steps, Some(6));
    assert!(file.warnings.contains(&OutcomeWarning::AacUndoNotBitExact));

    let tags = read_tags(&path).expect("leer etiquetas tras undo");
    assert!(
        (tags.track_gain.expect("track_gain") - (-8.85)).abs() < 0.01,
        "track_gain: {:?}",
        tags.track_gain
    );
    assert!(
        (tags.track_peak.expect("track_peak") - 0.88).abs() < 0.011,
        "track_peak: {:?}",
        tags.track_peak
    );
    assert_eq!(tags.track_minmax, Some((106, 187)));
    assert_eq!(tags.undo, Some((0, 0)));
    let analysis = analyze(&path, |_, _| true, |_| true).expect("analizar tras undo");
    assert_eq!(analysis.min_gain, 106);
    assert_eq!(analysis.max_gain, 187);
    assert_no_temp_files(dir.path());
}

#[test]
fn tag_set_show_delete_round_trip_preserves_metadata() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_metadata.m4a");
    let formats = registry();

    let set = tag_set_batch_with_formats(
        &TagSetRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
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
        &formats,
    );
    assert_eq!(
        set.files[0].status,
        FileStatus::Updated,
        "{:?}",
        set.files[0].error
    );
    let tags = read_tags(&path).expect("leer etiquetas");
    assert_eq!(tags.track_gain, Some(-1.5));
    assert_eq!(tags.track_peak, Some(0.5));
    assert_eq!(tags.track_minmax, Some((100, 120)));
    assert_eq!(tags.undo, Some((2, 2)));

    let shown = tag_show_batch_with_formats(
        &TagShowRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        shown.files[0].status,
        FileStatus::Ok,
        "{:?}",
        shown.files[0].error
    );
    let info = shown.files[0].tag_info.expect("info");
    assert!(info.have_track_gain);
    assert_eq!(info.min_gain, 100);

    let deleted = tag_delete_batch_with_formats(
        &TagDeleteRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            ..TagDeleteRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        deleted.files[0].status,
        FileStatus::Deleted,
        "{:?}",
        deleted.files[0].error
    );
    assert_eq!(
        read_tags(&path).expect("leer tras borrar"),
        Default::default()
    );
    assert!(analyze(&path, |_, _| true, |_| true).is_ok());
    assert_no_temp_files(dir.path());
}

#[test]
fn explicit_ape_or_id3_tag_format_on_aac_is_rejected() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let before = fs::read(&path).expect("leer original");
    let formats = registry();
    for tag_format in [TagFormat::Ape, TagFormat::Id3v2] {
        let outcome = apply_gain_batch_with_formats(
            &ApplyRequest {
                paths: vec![path.clone()],
                tag_format,
                ..ApplyRequest::default()
            },
            &BatchControl::new(),
            &formats,
        );
        assert_eq!(outcome.files[0].status, FileStatus::Error);
        assert!(matches!(
            outcome.files[0].error,
            Some(FileFailure::Engine(Error::InvalidInput(_)))
        ));
    }
    assert_eq!(fs::read(&path).expect("leer tras errores"), before);
}

fn huge_gain_track() -> TrackAnalysis {
    let gain_db = 200.0;
    TrackAnalysis {
        gain_db,
        gain_steps: db_to_gain_steps(gain_db).expect("steps"),
        max_amplitude: 0.0,
        max_global_gain: 187,
        min_global_gain: 106,
        stream: None,
        loudness: None,
    }
}

#[test]
fn aac_gain_range_is_clamped_or_rejected_without_writing() {
    let dir = tempdir().expect("tempdir");
    let formats = registry();
    let track = huge_gain_track();
    assert_eq!(track.gain_steps, 133);

    let clamped_path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let clamped = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![clamped_path.clone()],
            tag_format: TagFormat::None,
            range_policy: GainRangePolicy::Clamp,
            precomputed: Some(PrecomputedAnalysis {
                tracks: vec![Some(track)],
                album: None,
            }),
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let file = &clamped.files[0];
    assert_eq!(file.status, FileStatus::Applied, "{:?}", file.error);
    assert_eq!(file.applied_steps, Some(68));
    assert!(file.warnings.contains(&OutcomeWarning::GainRangeClamped {
        original_steps: 133,
        clamped_steps: 68,
    }));
    let analysis = analyze(&clamped_path, |_, _| true, |_| true).expect("analizar clamp");
    assert_eq!(analysis.min_gain, 174);
    assert_eq!(analysis.max_gain, 255);
    assert_eq!(
        read_tags(&clamped_path).expect("etiquetas sin tocar"),
        Default::default()
    );

    let strict_path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let before = fs::read(&strict_path).expect("leer original");
    let strict = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![strict_path.clone()],
            tag_format: TagFormat::None,
            range_policy: GainRangePolicy::Error,
            precomputed: Some(PrecomputedAnalysis {
                tracks: vec![Some(track)],
                album: None,
            }),
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(strict.files[0].status, FileStatus::Error);
    assert!(matches!(
        strict.files[0].error,
        Some(FileFailure::Engine(Error::GainOutOfRange))
    ));
    assert_eq!(fs::read(&strict_path).expect("leer tras error"), before);
    assert_no_temp_files(dir.path());
}

#[test]
fn constant_gain_clamps_for_aac() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let formats = registry();
    let outcome = apply_constant_gain_batch_with_formats(
        &ConstantGainRequest {
            paths: vec![path.clone()],
            left_steps: 200,
            right_steps: 200,
            range_policy: GainRangePolicy::Clamp,
            tag_format: TagFormat::None,
            ..ConstantGainRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let file = &outcome.files[0];
    assert_eq!(file.status, FileStatus::Applied, "{:?}", file.error);
    assert_eq!(file.applied_steps, Some(68));
    assert!(file.warnings.contains(&OutcomeWarning::GainRangeClamped {
        original_steps: 200,
        clamped_steps: 68,
    }));
    let analysis = analyze(&path, |_, _| true, |_| true).expect("analizar");
    assert_eq!(analysis.min_gain, 174);
    assert_eq!(analysis.max_gain, 255);
    assert_no_temp_files(dir.path());
}

#[test]
fn aac_cancellation_during_edit_and_verify_cleans_temporaries() {
    let formats = registry();
    let dir = tempdir().expect("tempdir");

    for cancel_stage in [ProgressStage::Edit, ProgressStage::Verify] {
        let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
        let before = fs::read(&path).expect("leer original");
        let token = CancelToken::new();
        let token_from_callback = token.clone();
        let callback: BatchProgressCallback = Arc::new(move |_index, progress: Progress| {
            if progress.stage == cancel_stage && progress.done >= 10 {
                token_from_callback.cancel();
            }
        });
        let control = BatchControl::new()
            .with_cancel(token)
            .with_progress(callback);
        let outcome = apply_gain_batch_with_formats(
            &ApplyRequest {
                paths: vec![path.clone()],
                tag_format: TagFormat::Auto,
                ..ApplyRequest::default()
            },
            &control,
            &formats,
        );
        assert_eq!(outcome.files[0].status, FileStatus::Error);
        assert!(matches!(
            outcome.files[0].error,
            Some(FileFailure::Engine(Error::Cancelled))
        ));
        assert_eq!(fs::read(&path).expect("leer tras cancelar"), before);
        assert_no_temp_files(dir.path());
        fs::remove_file(&path).expect("limpiar");
    }
}

fn read_be_u32(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = data.get(offset..end)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_be_u64(data: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = data.get(offset..end)?;
    Some(u64::from_be_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn zero_full_box_times(data: &mut [u8], payload_start: usize, payload_end: usize) {
    let Some(&version) = data.get(payload_start) else {
        return;
    };
    if payload_start + 4 > payload_end {
        return;
    }
    let (creation_start, modification_start, width) = if version == 1 {
        (payload_start + 4, payload_start + 12, 8)
    } else {
        (payload_start + 4, payload_start + 8, 4)
    };
    for start in [creation_start, modification_start] {
        if let Some(slice) = data.get_mut(start..start.saturating_add(width)) {
            slice.fill(0);
        }
    }
}

fn normalize_mp4_boxes(data: &mut [u8], start: usize, end: usize) {
    let mut offset = start;
    while offset + 8 <= end {
        let Some(size32) = read_be_u32(data, offset) else {
            break;
        };
        let box_type = [
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ];
        let box_size = if size32 == 1 {
            match read_be_u64(data, offset + 8).and_then(|v| usize::try_from(v).ok()) {
                Some(size) if size >= 16 => size,
                _ => break,
            }
        } else if size32 == 0 {
            end - offset
        } else {
            match usize::try_from(size32) {
                Ok(size) => size,
                Err(_) => break,
            }
        };
        if box_size < 8 {
            break;
        }
        let Some(box_end) = offset.checked_add(box_size) else {
            break;
        };
        if box_end > end {
            break;
        }
        let payload_start = offset + if size32 == 1 { 16 } else { 8 };
        match &box_type {
            b"moov" | b"trak" | b"mdia" => normalize_mp4_boxes(data, payload_start, box_end),
            b"mvhd" | b"tkhd" | b"mdhd" => zero_full_box_times(data, payload_start, box_end),
            _ => {}
        }
        offset = box_end;
    }
}

fn normalized_sha256(path: &Path) -> String {
    let mut data = fs::read(path).expect("leer archivo");
    let end = data.len();
    normalize_mp4_boxes(&mut data, 0, end);
    let digest = Sha256::digest(&data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[test]
fn apply_delete_and_undo_match_oracle_golden_hashes() {
    let dir = tempdir().expect("tempdir");
    let formats = registry();

    let applied = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![applied.clone()],
            tag_format: TagFormat::Auto,
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        outcome.files[0].status,
        FileStatus::Applied,
        "{:?}",
        outcome.files[0].error
    );
    assert_eq!(
        normalized_sha256(&applied),
        "34ca1465d172a2353ee1d1c972f4f8f8b3d74375dab15f45d20a90e09a937181"
    );

    let undone = copy_fixture(dir.path(), "aac_stereo_44100_tagged.m4a");
    let outcome = undo_batch_with_formats(
        &UndoRequest {
            paths: vec![undone.clone()],
            tag_format: TagFormat::Auto,
            ..UndoRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        outcome.files[0].status,
        FileStatus::Undone,
        "{:?}",
        outcome.files[0].error
    );
    assert_eq!(
        normalized_sha256(&undone),
        "6f25a702627fe7207c8008dfb1f49bf3f875f4d8f25eff745aa1fa5a0b045a80"
    );

    let deleted = copy_fixture(dir.path(), "aac_stereo_44100_tagged.m4a");
    let outcome = tag_delete_batch_with_formats(
        &TagDeleteRequest {
            paths: vec![deleted.clone()],
            tag_format: TagFormat::Auto,
            ..TagDeleteRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        outcome.files[0].status,
        FileStatus::Deleted,
        "{:?}",
        outcome.files[0].error
    );
    assert_eq!(
        normalized_sha256(&deleted),
        "461b31307ea9e8b37eb421f90026a8a9e6bf1215e5720f56db4686dc312466bd"
    );
    assert_no_temp_files(dir.path());
}

#[test]
fn aac_backup_and_timestamps_are_preserved() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let original = fs::read(&path).expect("leer original");
    let expected_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::File::options()
        .write(true)
        .open(&path)
        .expect("abrir")
        .set_modified(expected_time)
        .expect("fijar mtime");
    let formats = registry();
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::None,
            backup: true,
            edit_options: EditOptions {
                wrap: false,
                preserve_timestamps: true,
            },
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let file = &outcome.files[0];
    assert_eq!(file.status, FileStatus::Applied, "{:?}", file.error);
    assert!(
        file.warnings
            .iter()
            .any(|warning| matches!(warning, OutcomeWarning::BackupCreated { .. }))
    );
    let backup = dir
        .path()
        .join("aac_stereo_44100_lc_128k.m4a.mp3gain-backup");
    assert_eq!(fs::read(&backup).expect("leer backup"), original);
    let modified = fs::metadata(&path)
        .expect("metadata")
        .modified()
        .expect("mtime");
    let difference = modified
        .duration_since(expected_time)
        .or_else(|_| expected_time.duration_since(modified))
        .unwrap_or_default();
    assert!(
        difference.as_secs() <= 2,
        "mtime no preservado: {modified:?}"
    );
    assert_no_temp_files(dir.path());
}

#[test]
fn externally_modified_aac_file_is_not_overwritten() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let formats = registry();
    let analysis = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: vec![path.clone()],
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    let track = *analysis.tracks[0].as_ref().expect("track");

    let garbage = b"not an aac or mp3 file anymore";
    fs::write(&path, garbage).expect("modificar externamente");
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            precomputed: Some(PrecomputedAnalysis {
                tracks: vec![Some(track)],
                album: None,
            }),
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(outcome.files[0].status, FileStatus::Error);
    assert!(outcome.files[0].error.is_some());
    assert_eq!(fs::read(&path).expect("leer tras error"), garbage);
    assert_no_temp_files(dir.path());
}

#[test]
fn missing_input_fails_without_creating_temporaries() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("no_existe.m4a");
    let formats = registry();
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![missing.clone()],
            tag_format: TagFormat::Auto,
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(outcome.files[0].status, FileStatus::Error);
    assert!(outcome.files[0].error.is_some());
    assert!(!missing.exists());
    assert_no_temp_files(dir.path());
}

#[cfg(windows)]
#[test]
fn read_only_target_fails_and_preserves_original() {
    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let original = fs::read(&path).expect("leer original");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).expect("marcar solo lectura");

    let formats = registry();
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );
    assert_eq!(
        outcome.files[0].status,
        FileStatus::Error,
        "el reemplazo de un archivo de solo lectura debe fallar"
    );
    assert!(outcome.files[0].error.is_some());
    assert_eq!(fs::read(&path).expect("leer tras error"), original);
    assert_no_temp_files(dir.path());

    // Restaurar permisos para que TempDir pueda eliminar el archivo.
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).expect("quitar solo lectura");
}

#[cfg(unix)]
#[test]
fn unwritable_directory_fails_without_leaving_temporaries() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempdir().expect("tempdir");
    let path = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a");
    let original = fs::read(&path).expect("leer original");

    let mut permissions = fs::metadata(dir.path()).expect("metadata").permissions();
    permissions.set_mode(0o555);
    fs::set_permissions(dir.path(), permissions).expect("quitar escritura al directorio");
    let readable_only = fs::write(dir.path().join("probe"), b"x").is_err();
    if !readable_only {
        // En contenedores ejecutados como root los permisos no bloquean la
        // escritura; no se puede simular el fallo de E/S de forma fiable.
        let mut permissions = fs::metadata(dir.path()).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(dir.path(), permissions).expect("restaurar permisos");
        let _ = fs::remove_file(dir.path().join("probe"));
        return;
    }

    let formats = registry();
    let outcome = apply_gain_batch_with_formats(
        &ApplyRequest {
            paths: vec![path.clone()],
            tag_format: TagFormat::Auto,
            ..ApplyRequest::default()
        },
        &BatchControl::new(),
        &formats,
    );

    let mut permissions = fs::metadata(dir.path()).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(dir.path(), permissions).expect("restaurar permisos");

    assert_eq!(outcome.files[0].status, FileStatus::Error);
    assert!(outcome.files[0].error.is_some());
    assert_eq!(fs::read(&path).expect("leer tras error"), original);
    assert_no_temp_files(dir.path());
}
