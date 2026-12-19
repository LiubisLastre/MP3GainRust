//! Pruebas de integración de `mp3gain-aac` sobre el corpus AAC/MP4.

use std::fs;
use std::path::{Path, PathBuf};

use mp3gain_aac::{
    AacError, AacTagUpdates, TAG_ALL, analyze, apply_gain, clear_tags, probe, read_tags, write_tags,
};
use tempfile::tempdir;

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("corpus")
        .join("aac")
}

fn fixture(name: &str) -> PathBuf {
    corpus_root().join(name)
}

fn copy_fixture(dir: &Path, fixture_name: &str, dest_name: &str) -> PathBuf {
    let dest = dir.join(dest_name);
    fs::copy(fixture(fixture_name), &dest).expect("copiar fixture");
    dest
}

#[test]
fn probe_accepts_aac_lc_variants() {
    let cases: &[(&str, u32, u8, u8)] = &[
        ("aac_stereo_44100_lc_128k.m4a", 44100, 2, 2),
        ("aac_stereo_44100_lc_128k_faststart.m4a", 44100, 2, 2),
        ("aac_stereo_44100_vbr_q3.m4a", 44100, 2, 2),
        ("aac_stereo_48000_lc_192k.m4a", 48000, 2, 2),
        ("aac_mono_44100_lc_64k.m4a", 44100, 1, 2),
        ("aac_stereo_44100_noise_128k.m4a", 44100, 2, 2),
        ("aac_5_1_44100_lc_256k.m4a", 44100, 6, 6),
        ("aac_stereo_44100_metadata.m4a", 44100, 2, 2),
        ("aac_stereo_44100_tagged.m4a", 44100, 2, 2),
        ("video_with_audio.mp4", 44100, 2, 2),
        ("unicode_canción_ñandú_日本語.m4a", 44100, 2, 2),
    ];
    for (name, sample_rate, channels, decode_channels) in cases {
        let info = probe(&fixture(name)).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(info.sample_rate, *sample_rate, "{name}");
        assert_eq!(info.channels, *channels, "{name}");
        assert_eq!(info.decode_channels, *decode_channels, "{name}");
        assert!(info.sample_count > 0, "{name}");
    }
}

#[test]
fn probe_rejects_unsupported_inputs() {
    assert!(matches!(
        probe(&fixture("alac_stereo_44100.m4a")),
        Err(AacError::AlacUnsupported)
    ));
    assert!(matches!(
        probe(&fixture("multi_audio.m4a")),
        Err(AacError::MultipleAudioTracks)
    ));
    assert!(matches!(
        probe(&fixture("not_mp4.bin")),
        Err(AacError::NotMp4)
    ));
    assert!(matches!(
        probe(&fixture("drm_fake.m4p")),
        Err(AacError::DrmProtected)
    ));
    assert!(matches!(
        probe(&fixture("truncated.m4a")),
        Err(AacError::Container(_))
    ));
    assert!(probe(&corpus_root().join("no_existe.m4a")).is_err());
}

#[test]
fn analyze_matches_golden_values() {
    let mut total_samples = 0usize;
    let mut channels_seen = 0u8;
    let mut pcm_calls = 0u64;
    let mut last_percent = 0u32;
    let analysis = analyze(
        &fixture("aac_stereo_44100_lc_128k.m4a"),
        |samples, channels| {
            total_samples += samples.len();
            channels_seen = channels;
            pcm_calls += 1;
            true
        },
        |percent| {
            assert!(percent <= 100);
            last_percent = percent;
            true
        },
    )
    .expect("analizar base");
    assert_eq!(analysis.sample_rate, 44100);
    assert_eq!(analysis.channels, 2);
    assert_eq!(analysis.decode_channels, 2);
    assert_eq!(analysis.min_gain, 106);
    assert_eq!(analysis.max_gain, 187);
    assert!(
        (analysis.peak_amplitude - 28957.867188).abs() <= 0.01,
        "peak inesperado: {}",
        analysis.peak_amplitude
    );
    assert_eq!(channels_seen, 2);
    assert!(total_samples > 0);
    assert_eq!(total_samples % 2, 0);
    assert_eq!(analysis.decoded_frames, pcm_calls);
    assert_eq!(last_percent, 100);

    let five_one = analyze(
        &fixture("aac_5_1_44100_lc_256k.m4a"),
        |_samples, _channels| true,
        |_percent| true,
    )
    .expect("analizar 5.1");
    assert_eq!(five_one.channels, 6);
    assert_eq!(five_one.decode_channels, 6);
    assert_eq!(five_one.min_gain, 116);
    assert_eq!(five_one.max_gain, 182);
    assert!(
        (five_one.peak_amplitude - 22812.037109).abs() <= 0.01,
        "peak 5.1 inesperado: {}",
        five_one.peak_amplitude
    );
}

#[test]
fn read_tags_parses_tagged_fixture() {
    let tags = read_tags(&fixture("aac_stereo_44100_tagged.m4a")).expect("leer etiquetas");
    let track_gain = tags.track_gain.expect("track_gain");
    assert!((track_gain - 0.18).abs() < 1e-9, "track_gain {track_gain}");
    let track_peak = tags.track_peak.expect("track_peak");
    assert!((track_peak - 0.31).abs() < 1e-9, "track_peak {track_peak}");
    assert_eq!(tags.track_minmax, Some((100, 181)));
    assert_eq!(tags.undo, Some((6, 6)));
    assert_eq!(tags.album_gain, None);
    assert_eq!(tags.album_peak, None);
    assert_eq!(tags.album_minmax, None);
}

#[test]
fn apply_gain_shifts_min_max_and_writes_tags() {
    let dir = tempdir().expect("tempdir");
    let scratch = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a", "scratch.m4a");
    let output = dir.path().join("output.m4a");
    apply_gain(
        &scratch,
        &output,
        5,
        5,
        &AacTagUpdates::default(),
        0,
        |_| true,
    )
    .expect("aplicar ganancia");
    let info = probe(&output).expect("probe salida");
    assert_eq!(info.sample_rate, 44100);
    let analysis = analyze(&output, |_samples, _channels| true, |_| true).expect("analizar salida");
    assert_eq!(analysis.min_gain, 111);
    assert_eq!(analysis.max_gain, 192);

    let updates = AacTagUpdates {
        track_gain: Some(0.18),
        track_peak: Some(0.31),
        track_minmax: Some((111, 192)),
        undo: Some((5, 5)),
        ..AacTagUpdates::default()
    };
    let scratch_tags = copy_fixture(
        dir.path(),
        "aac_stereo_44100_lc_128k.m4a",
        "scratch_tags.m4a",
    );
    let tagged_output = dir.path().join("tagged_output.m4a");
    apply_gain(&scratch_tags, &tagged_output, 5, 5, &updates, 0, |_| true)
        .expect("aplicar ganancia y etiquetas");
    let tags = read_tags(&tagged_output).expect("leer etiquetas escritas");
    assert!((tags.track_gain.unwrap_or_default() - 0.18).abs() < 1e-9);
    assert!((tags.track_peak.unwrap_or_default() - 0.31).abs() < 1e-9);
    assert_eq!(tags.track_minmax, Some((111, 192)));
    assert_eq!(tags.undo, Some((5, 5)));
    assert_eq!(tags.album_gain, None);

    let scratch_write = copy_fixture(
        dir.path(),
        "aac_stereo_44100_lc_128k.m4a",
        "scratch_write.m4a",
    );
    let written = dir.path().join("written.m4a");
    write_tags(&scratch_write, &written, &updates, |_| true).expect("escribir etiquetas");
    let written_tags = read_tags(&written).expect("leer etiquetas escritas sin ganancia");
    assert_eq!(written_tags.track_minmax, Some((111, 192)));
    assert_eq!(written_tags.undo, Some((5, 5)));

    let scratch_clear = dir.path().join("scratch_clear.m4a");
    fs::copy(&written, &scratch_clear).expect("copiar para clear");
    let cleared = dir.path().join("cleared.m4a");
    clear_tags(&scratch_clear, &cleared, TAG_ALL, |_| true).expect("borrar etiquetas");
    let cleared_tags = read_tags(&cleared).expect("leer etiquetas borradas");
    assert_eq!(cleared_tags, Default::default());
}

#[test]
fn apply_gain_rejects_wrap_and_channel_adjustments_without_writing() {
    let dir = tempdir().expect("tempdir");
    let scratch = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a", "scratch.m4a");
    let before = fs::read(&scratch).expect("leer original");
    let output = dir.path().join("output.m4a");
    let result = apply_gain(
        &scratch,
        &output,
        200,
        200,
        &AacTagUpdates::default(),
        0,
        |_| true,
    );
    assert!(matches!(result, Err(AacError::WrapNotAllowed)));
    assert_eq!(fs::read(&scratch).expect("leer tras error"), before);
    assert!(!output.exists());

    let mono = copy_fixture(dir.path(), "aac_mono_44100_lc_64k.m4a", "mono.m4a");
    let mono_output = dir.path().join("mono_output.m4a");
    let result = apply_gain(
        &mono,
        &mono_output,
        1,
        2,
        &AacTagUpdates::default(),
        0,
        |_| true,
    );
    assert!(matches!(result, Err(AacError::ChannelGainUnsupported)));
    assert!(!mono_output.exists());
}

#[test]
fn analyze_and_apply_support_cancellation() {
    let path = fixture("aac_stereo_44100_lc_128k.m4a");
    let err = analyze(&path, |_samples, _channels| true, |_percent| false).expect_err("cancelar");
    assert!(matches!(err, AacError::Cancelled));
    let err =
        analyze(&path, |_samples, _channels| false, |_percent| true).expect_err("cancelar pcm");
    assert!(matches!(err, AacError::Cancelled));

    let dir = tempdir().expect("tempdir");
    let scratch = copy_fixture(dir.path(), "aac_stereo_44100_lc_128k.m4a", "scratch.m4a");
    let before = fs::read(&scratch).expect("leer original");
    let output = dir.path().join("output.m4a");
    let result = apply_gain(
        &scratch,
        &output,
        5,
        5,
        &AacTagUpdates::default(),
        0,
        |_percent| false,
    );
    assert!(matches!(result, Err(AacError::Cancelled)));
    assert_eq!(fs::read(&scratch).expect("leer tras cancelar"), before);
    assert!(!output.exists());
}

#[test]
fn unicode_paths_work_for_probe_and_apply() {
    let dir = tempdir().expect("tempdir");
    let scratch = copy_fixture(
        dir.path(),
        "aac_stereo_44100_lc_128k.m4a",
        "canción ñandú 日本語.m4a",
    );
    let info = probe(&scratch).expect("probe unicode");
    assert_eq!(info.channels, 2);
    let output = dir.path().join("salida ñandú 日本語.m4a");
    apply_gain(
        &scratch,
        &output,
        5,
        5,
        &AacTagUpdates::default(),
        0,
        |_| true,
    )
    .expect("aplicar en ruta unicode");
    let out_info = probe(&output).expect("probe salida unicode");
    assert_eq!(out_info.sample_rate, info.sample_rate);
}

#[test]
fn parallel_calls_are_serialized_without_deadlock() {
    let path = fixture("aac_stereo_44100_lc_128k.m4a");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| probe(&path).expect("probe hilo 1"));
        let second = scope.spawn(|| probe(&path).expect("probe hilo 2"));
        assert_eq!(first.join().expect("join 1").sample_rate, 44100);
        assert_eq!(second.join().expect("join 2").sample_rate, 44100);
    });
}
