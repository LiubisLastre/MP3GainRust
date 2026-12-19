//! Pruebas del backend AAC integrado en el motor de análisis y del álbum mixto
//! MP3+AAC frente a los valores capturados con AACGain 1.9.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mp3gain_aac::AacBackend;
use mp3gain_core::{
    AnalysisOptions, AudioCodec, AudioFormat, CancelToken, ChannelLayout, Error, Progress,
    ProgressStage, TrackAnalysis,
};
use mp3gain_engine::{
    AnalysisRequest, BatchControl, BatchProgressCallback, FormatRegistry, Mp3Backend,
    analyze_paths_with_formats,
};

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

fn mp3_fixture(name: &str) -> PathBuf {
    repo_root()
        .join("tests")
        .join("corpus")
        .join("real")
        .join(name)
}

fn mixed_registry() -> FormatRegistry {
    let mut registry = FormatRegistry::new();
    registry.register(Arc::new(AacBackend::new()));
    registry.register(Arc::new(Mp3Backend::new()));
    registry
}

#[derive(Debug, Clone, Copy)]
struct Expected {
    gain_db: f64,
    gain_steps: i32,
    max_amplitude: f64,
    min_gain: u8,
    max_gain: u8,
}

fn assert_track(actual: &TrackAnalysis, expected: &Expected, label: &str) {
    assert!(
        (actual.gain_db - expected.gain_db).abs() <= 0.01 + 1e-9,
        "{label}: gain_db {} != {}",
        actual.gain_db,
        expected.gain_db
    );
    assert_eq!(
        actual.gain_steps, expected.gain_steps,
        "{label}: gain_steps"
    );
    assert!(
        (actual.max_amplitude - expected.max_amplitude).abs() <= 0.01 + 1e-6,
        "{label}: max_amplitude {} != {}",
        actual.max_amplitude,
        expected.max_amplitude
    );
    assert_eq!(
        actual.min_global_gain, expected.min_gain,
        "{label}: min_gain"
    );
    assert_eq!(
        actual.max_global_gain, expected.max_gain,
        "{label}: max_gain"
    );
}

fn analyze_one(
    registry: &FormatRegistry,
    path: PathBuf,
    options: AnalysisOptions,
) -> TrackAnalysis {
    let batch = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: vec![path],
            peak_only: options.max_amplitude_only,
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        registry,
    );
    batch.tracks[0].as_ref().expect("track").to_owned()
}

#[test]
fn aac_track_analysis_matches_golden_values() {
    let registry = mixed_registry();
    let base = Expected {
        gain_db: -8.85,
        gain_steps: -6,
        max_amplitude: 28_957.867_188,
        min_gain: 106,
        max_gain: 187,
    };
    let cases: &[(&str, Expected, u32, u8, u8)] = &[
        ("aac_stereo_44100_lc_128k.m4a", base, 44_100, 2, 2),
        ("aac_stereo_44100_lc_128k_faststart.m4a", base, 44_100, 2, 2),
        (
            "aac_stereo_44100_vbr_q3.m4a",
            Expected {
                gain_db: -8.82,
                gain_steps: -6,
                max_amplitude: 18_043.291_016,
                min_gain: 104,
                max_gain: 175,
            },
            44_100,
            2,
            2,
        ),
        (
            "aac_stereo_48000_lc_192k.m4a",
            Expected {
                gain_db: -8.72,
                gain_steps: -6,
                max_amplitude: 22_516.644_531,
                min_gain: 107,
                max_gain: 186,
            },
            48_000,
            2,
            2,
        ),
        (
            "aac_mono_44100_lc_64k.m4a",
            Expected {
                gain_db: -8.89,
                gain_steps: -6,
                max_amplitude: 27_819.679_688,
                min_gain: 110,
                max_gain: 187,
            },
            44_100,
            1,
            2,
        ),
        (
            "aac_stereo_44100_noise_128k.m4a",
            Expected {
                gain_db: -2.30,
                gain_steps: -2,
                max_amplitude: 23_412.667_969,
                min_gain: 140,
                max_gain: 167,
            },
            44_100,
            2,
            2,
        ),
        (
            "aac_5_1_44100_lc_256k.m4a",
            Expected {
                gain_db: -16.35,
                gain_steps: -11,
                max_amplitude: 22_812.037_109,
                min_gain: 116,
                max_gain: 182,
            },
            44_100,
            6,
            6,
        ),
        ("aac_stereo_44100_metadata.m4a", base, 44_100, 2, 2),
        ("video_with_audio.mp4", base, 44_100, 2, 2),
        ("unicode_canción_ñandú_日本語.m4a", base, 44_100, 2, 2),
    ];
    for (name, expected, sample_rate, channels, decode_channels) in cases {
        let analysis = analyze_one(&registry, aac_fixture(name), AnalysisOptions::default());
        assert_track(&analysis, expected, name);
        let stream = analysis.stream.expect("stream AAC");
        assert_eq!(stream.format, AudioFormat::Aac, "{name}");
        assert_eq!(stream.codec, AudioCodec::AacLc, "{name}");
        assert_eq!(stream.sample_rate, *sample_rate, "{name}");
        assert_eq!(stream.channels, *channels, "{name}");
        assert_eq!(
            stream.channel_layout,
            ChannelLayout::from_channels(*channels),
            "{name}"
        );
        assert_eq!(stream.decode_channels, *decode_channels, "{name}");
        assert!(stream.sample_count.is_some_and(|count| count > 0), "{name}");
    }
}

#[test]
fn aac_peak_only_and_album_match_golden() {
    let registry = mixed_registry();
    let base = analyze_one(
        &registry,
        aac_fixture("aac_stereo_44100_lc_128k.m4a"),
        AnalysisOptions {
            max_amplitude_only: true,
        },
    );
    assert_track(
        &base,
        &Expected {
            gain_db: 0.0,
            gain_steps: 0,
            max_amplitude: 28_957.867_188,
            min_gain: 106,
            max_gain: 187,
        },
        "peak base",
    );

    let five_one = analyze_one(
        &registry,
        aac_fixture("aac_5_1_44100_lc_256k.m4a"),
        AnalysisOptions {
            max_amplitude_only: true,
        },
    );
    assert_track(
        &five_one,
        &Expected {
            gain_db: 0.0,
            gain_steps: 0,
            max_amplitude: 22_812.037_109,
            min_gain: 116,
            max_gain: 182,
        },
        "peak 5.1",
    );

    let album = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: vec![aac_fixture("aac_stereo_44100_lc_128k.m4a")],
            album_mode: true,
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        &registry,
    );
    let album = album.album.expect("album");
    assert!((album.gain_db - (-8.85)).abs() <= 0.01 + 1e-9);
    assert_eq!(album.gain_steps, -6);
    assert!((album.max_peak * 32_768.0 - 28_957.867_188).abs() <= 0.01 + 1e-6);
    assert_eq!(album.min_global_gain, 106);
    assert_eq!(album.max_global_gain, 187);

    let album_peak = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: vec![aac_fixture("aac_5_1_44100_lc_256k.m4a")],
            album_mode: true,
            peak_only: true,
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        &registry,
    );
    let album_peak = album_peak.album.expect("album peak");
    assert_eq!(album_peak.gain_db, 0.0);
    assert_eq!(album_peak.gain_steps, 0);
    assert!((album_peak.max_peak * 32_768.0 - 22_812.037_109).abs() <= 0.01 + 1e-6);
    assert_eq!(album_peak.min_global_gain, 116);
    assert_eq!(album_peak.max_global_gain, 182);
}

#[test]
fn mixed_mp3_aac_album_matches_oracle() {
    // Valores capturados con el oráculo AACGain 1.9:
    //   aacgain -q -s s -o tests/corpus/real/mpeg1_44100_stereo_cbr_128.mp3 \
    //       tests/corpus/aac/aac_stereo_44100_lc_128k.m4a
    let registry = mixed_registry();
    let paths = vec![
        mp3_fixture("mpeg1_44100_stereo_cbr_128.mp3"),
        aac_fixture("aac_stereo_44100_lc_128k.m4a"),
    ];
    let batch = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: paths.clone(),
            album_mode: true,
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        &registry,
    );
    let mp3 = batch.tracks[0].as_ref().expect("mp3");
    let aac = batch.tracks[1].as_ref().expect("aac");
    assert_track(
        mp3,
        &Expected {
            gain_db: -8.34,
            gain_steps: -6,
            max_amplitude: 16_722.539_062,
            min_gain: 132,
            max_gain: 210,
        },
        "mixed mp3",
    );
    assert_track(
        aac,
        &Expected {
            gain_db: -8.85,
            gain_steps: -6,
            max_amplitude: 28_957.867_188,
            min_gain: 106,
            max_gain: 187,
        },
        "mixed aac",
    );
    assert_eq!(mp3.stream.expect("stream mp3").format, AudioFormat::Mp3);
    assert_eq!(aac.stream.expect("stream aac").format, AudioFormat::Aac);

    let album = batch.album.expect("album mixto");
    assert!(
        (album.gain_db - (-8.84)).abs() <= 0.01 + 1e-9,
        "{}",
        album.gain_db
    );
    assert_eq!(album.gain_steps, -6);
    assert!((album.max_peak * 32_768.0 - 28_957.867_188).abs() <= 0.01 + 1e-6);
    assert_eq!(album.min_global_gain, 106);
    assert_eq!(album.max_global_gain, 210);

    // El orden de los archivos no altera el histograma acumulado del álbum.
    let mut reversed_paths = paths;
    reversed_paths.reverse();
    let reversed = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: reversed_paths,
            album_mode: true,
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &BatchControl::new(),
        &registry,
    );
    let reversed_album = reversed.album.expect("album invertido");
    assert!((reversed_album.gain_db - album.gain_db).abs() <= 1e-9);
    assert_eq!(reversed_album.min_global_gain, album.min_global_gain);
    assert_eq!(reversed_album.max_global_gain, album.max_global_gain);
}

#[test]
fn sequential_and_parallel_analysis_are_deterministic() {
    let registry = mixed_registry();
    let paths = vec![
        mp3_fixture("mpeg1_44100_stereo_cbr_128.mp3"),
        aac_fixture("aac_stereo_44100_lc_128k.m4a"),
        aac_fixture("aac_5_1_44100_lc_256k.m4a"),
    ];
    let run = |jobs: usize| {
        analyze_paths_with_formats(
            &AnalysisRequest {
                paths: paths.clone(),
                jobs,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
            &registry,
        )
    };
    let sequential = run(1);
    let parallel = run(4);
    assert_eq!(sequential.tracks.len(), paths.len());
    for (index, (seq, par)) in sequential.tracks.iter().zip(&parallel.tracks).enumerate() {
        let seq = seq
            .as_ref()
            .unwrap_or_else(|error| panic!("seq {index}: {error}"));
        let par = par
            .as_ref()
            .unwrap_or_else(|error| panic!("par {index}: {error}"));
        assert!((seq.gain_db - par.gain_db).abs() <= 1e-12, "gain {index}");
        assert_eq!(seq.gain_steps, par.gain_steps, "steps {index}");
        assert_eq!(seq.max_amplitude, par.max_amplitude, "amplitude {index}");
        assert_eq!(seq.min_global_gain, par.min_global_gain, "min {index}");
        assert_eq!(seq.max_global_gain, par.max_global_gain, "max {index}");
        assert_eq!(seq.stream, par.stream, "stream {index}");
    }
}

#[test]
fn mixed_mp3_aac_album_parallel_matches_sequential() {
    let registry = mixed_registry();
    let paths = vec![
        mp3_fixture("mpeg1_44100_stereo_cbr_128.mp3"),
        aac_fixture("aac_stereo_44100_lc_128k.m4a"),
        aac_fixture("aac_5_1_44100_lc_256k.m4a"),
    ];
    let run = |jobs: usize| {
        analyze_paths_with_formats(
            &AnalysisRequest {
                paths: paths.clone(),
                album_mode: true,
                jobs,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
            &registry,
        )
    };
    let sequential = run(1);
    let parallel = run(4);
    assert_eq!(sequential.album, parallel.album);
    assert_eq!(sequential.effective_album, parallel.effective_album);
    for (index, (seq, par)) in sequential.tracks.iter().zip(&parallel.tracks).enumerate() {
        let seq = seq
            .as_ref()
            .unwrap_or_else(|error| panic!("seq {index}: {error}"));
        let par = par
            .as_ref()
            .unwrap_or_else(|error| panic!("par {index}: {error}"));
        assert_eq!(seq, par, "pista {index}");
    }
}

#[test]
fn aac_cancellation_stops_without_writing() {
    let path = aac_fixture("aac_stereo_44100_lc_128k.m4a");
    let before = fs::read(&path).expect("read before");
    let token = CancelToken::new();
    let token_from_callback = token.clone();
    let callback: BatchProgressCallback = Arc::new(move |_index, progress: Progress| {
        if progress.stage == ProgressStage::Decode && progress.done >= 10 {
            token_from_callback.cancel();
        }
    });
    let control = BatchControl::new()
        .with_cancel(token)
        .with_progress(callback);
    let batch = analyze_paths_with_formats(
        &AnalysisRequest {
            paths: vec![path.clone()],
            jobs: 1,
            ..AnalysisRequest::default()
        },
        &control,
        &mixed_registry(),
    );
    assert!(matches!(batch.tracks[0], Err(Error::Cancelled)));
    assert_eq!(fs::read(&path).expect("read after"), before);
}

#[test]
fn aac_rejections_map_to_neutral_errors() {
    let registry = mixed_registry();
    type ErrorMatcher = fn(&Error) -> bool;
    let cases: &[(&str, ErrorMatcher)] = &[
        ("alac_stereo_44100.m4a", |error| {
            matches!(error, Error::AlacUnsupported)
        }),
        ("multi_audio.m4a", |error| {
            matches!(error, Error::MultipleAudioTracks)
        }),
        ("drm_fake.m4p", |error| matches!(error, Error::DrmProtected)),
        ("truncated.m4a", |error| {
            matches!(error, Error::InvalidContainer(_))
        }),
        ("not_mp4.bin", |error| matches!(error, Error::NoValidFrames)),
    ];
    for (name, matches_error) in cases {
        let batch = analyze_paths_with_formats(
            &AnalysisRequest {
                paths: vec![aac_fixture(name)],
                jobs: 1,
                ..AnalysisRequest::default()
            },
            &BatchControl::new(),
            &registry,
        );
        let error = batch.tracks[0]
            .as_ref()
            .err()
            .unwrap_or_else(|| panic!("{name}: se esperaba error"));
        assert!(matches_error(error), "{name}: error inesperado: {error}");
    }
}
