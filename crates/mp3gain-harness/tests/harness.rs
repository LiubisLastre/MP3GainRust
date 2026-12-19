//! Pruebas de integración del harness de desarrollo.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mp3gain_harness::{
    check_golden, generate_corpus, generate_wav_fixtures, verify_aac_golden, verify_corpus,
    verify_golden,
};
use tempfile::tempdir;

fn repo_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::canonicalize(manifest_dir.join("../..")).expect("repo root")
}

fn harness_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mp3gain-harness")
}

#[test]
fn generated_corpus_verifies_and_detects_tampering() {
    let dir = tempdir().expect("tempdir");
    generate_corpus(dir.path()).expect("generate corpus");
    verify_corpus(dir.path()).expect("verify corpus");

    let base = dir.path().join("cbr_128_stereo_44100.mp3");
    let mut bytes = fs::read(&base).expect("read base");
    bytes[0] ^= 0xFF;
    fs::write(&base, bytes).expect("tamper base");
    assert!(verify_corpus(dir.path()).is_err());
}

#[test]
fn wav_fixtures_are_generated_with_valid_headers() {
    let dir = tempdir().expect("tempdir");
    generate_wav_fixtures(dir.path()).expect("generate wavs");
    let expected = [
        "tone_44100_stereo.wav",
        "tone_44100_mono.wav",
        "tone_48000_stereo.wav",
        "tone_22050_stereo.wav",
        "tone_24000_mono.wav",
        "tone_11025_stereo.wav",
        "tone_8000_mono.wav",
        "noise_44100_stereo.wav",
        "sweep_44100_stereo.wav",
        "tone_44100_5_1.wav",
    ];
    for name in expected {
        let data = fs::read(dir.path().join(name)).expect("read wav");
        assert_eq!(&data[..4], b"RIFF", "{name}");
        assert_eq!(&data[8..12], b"WAVE", "{name}");
        assert!(data.len() > 44, "{name}");
    }
}

#[test]
fn cli_inspect_reports_frames_and_compare_gain_only() {
    let root = repo_root();
    let base = root.join("tests/corpus/fixtures/cbr_128_stereo_44100.mp3");
    let output = Command::new(harness_bin())
        .arg("inspect")
        .arg(&base)
        .output()
        .expect("run inspect");
    assert!(
        output.status.success(),
        "inspect falló: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("frames: 120"),
        "salida inesperada: {stdout}"
    );

    let dir = tempdir().expect("tempdir");
    let original = dir.path().join("original.mp3");
    let modified = dir.path().join("modified.mp3");
    let bytes = fs::read(&base).expect("read base");
    fs::write(&original, &bytes).expect("write original");
    let mut changed = bytes;
    // Byte 9 contiene bits del primer campo global_gain (side info MPEG1 estéreo).
    changed[9] ^= 0x01;
    fs::write(&modified, &changed).expect("write modified");

    let output = Command::new(harness_bin())
        .arg("compare")
        .arg(&original)
        .arg(&modified)
        .arg("--gain-only")
        .output()
        .expect("run compare");
    assert!(
        output.status.success(),
        "compare falló: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("RESULT: OK (solo diferencias en global_gain)"),
        "salida inesperada: {stdout}"
    );
}

#[test]
fn golden_baselines_are_internally_consistent() {
    let golden = repo_root().join("tests/golden");
    verify_golden(&golden).expect("golden baselines coherentes");
}

#[test]
fn aac_golden_baselines_are_internally_consistent() {
    let golden = repo_root().join("tests/golden-aac");
    verify_aac_golden(&golden).expect("golden AAC coherentes");
}

#[test]
fn aac_corpus_contains_expected_fixtures() {
    let corpus = repo_root().join("tests/corpus/aac");
    let expected = [
        "aac_stereo_44100_lc_128k.m4a",
        "aac_stereo_44100_lc_128k_faststart.m4a",
        "aac_stereo_44100_vbr_q3.m4a",
        "aac_stereo_48000_lc_192k.m4a",
        "aac_mono_44100_lc_64k.m4a",
        "aac_stereo_44100_noise_128k.m4a",
        "aac_5_1_44100_lc_256k.m4a",
        "aac_stereo_44100_metadata.m4a",
        "aac_stereo_44100_tagged.m4a",
        "video_with_audio.mp4",
        "alac_stereo_44100.m4a",
        "multi_audio.m4a",
        "truncated.m4a",
        "not_mp4.bin",
        "drm_fake.m4p",
    ];
    for name in expected {
        let data = fs::read(corpus.join(name)).expect(name);
        assert!(!data.is_empty(), "{name}");
    }
}

#[test]
fn golden_baselines_match_legacy_when_available() {
    let Ok(binary) = std::env::var("MP3GAIN_LEGACY_BIN") else {
        eprintln!("omitido: MP3GAIN_LEGACY_BIN no está definido");
        return;
    };
    let root = repo_root();
    check_golden(
        Path::new(&binary),
        &root.join("tests/corpus"),
        &root.join("tests/golden"),
    )
    .expect("golden baselines contra el oráculo legado");
}
