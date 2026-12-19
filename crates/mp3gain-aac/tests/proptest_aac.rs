//! Property-based tests del wrapper seguro de `mp3gain-aac`.
//!
//! Verifican que entradas arbitrarias, truncadas o mutadas nunca provoquen
//! pánicos ni escrituras inesperadas en la API pública.

use std::fs;
use std::path::{Path, PathBuf};

use mp3gain_aac::{AacError, AacTagUpdates, analyze, apply_gain, probe, read_tags};
use proptest::prelude::*;
use tempfile::tempdir;

fn base_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("corpus")
        .join("aac")
        .join("aac_stereo_44100_lc_128k.m4a")
}

fn write_temp(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).expect("escribir temporal");
    path
}

fn fixture_len() -> usize {
    usize::try_from(fs::metadata(base_fixture()).expect("metadata").len()).expect("longitud")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn arbitrary_bytes_never_panic_in_probe_read_tags_and_apply(data in prop::collection::vec(any::<u8>(), 0..2048)) {
        let dir = tempdir().expect("tempdir");
        let path = write_temp(dir.path(), "input.bin", &data);
        let _ = probe(&path);
        let _ = read_tags(&path);

        let output = dir.path().join("output.m4a");
        let result = apply_gain(
            &path,
            &output,
            1,
            1,
            &AacTagUpdates::default(),
            0,
            |_percent| true,
        );
        prop_assert!(result.is_err());
        prop_assert!(!output.exists());
        prop_assert_eq!(fs::read(&path).expect("leer original"), data);
    }

    #[test]
    fn truncated_valid_fixture_is_rejected(cut in 0usize..fixture_len()) {
        let base = fs::read(base_fixture()).expect("leer fixture");
        let dir = tempdir().expect("tempdir");
        let path = write_temp(dir.path(), "truncated.m4a", &base[..cut]);
        prop_assert!(probe(&path).is_err());
        prop_assert!(read_tags(&path).is_err());
        let output = dir.path().join("output.m4a");
        let result = analyze(&path, |_samples, _channels| true, |_percent| true);
        prop_assert!(result.is_err());
        prop_assert!(!output.exists());
    }

    #[test]
    fn mutated_valid_fixture_never_panics(
        mutations in prop::collection::vec((0usize..fixture_len(), any::<u8>()), 1..4),
    ) {
        let base = fs::read(base_fixture()).expect("leer fixture");
        let dir = tempdir().expect("tempdir");
        let mut data = base.clone();
        for (index, value) in mutations {
            if let Some(byte) = data.get_mut(index) {
                *byte = value;
            }
        }
        let path = write_temp(dir.path(), "mutated.m4a", &data);
        // Cualquier resultado es aceptable; lo importante es que no haya
        // pánicos, abortos ni bloqueos en el shim ni en mp4v2/FAAD2.
        if probe(&path).is_ok() {
            let _ = read_tags(&path);
            let frames = std::cell::Cell::new(0u32);
            let _ = analyze(
                &path,
                |_samples, _channels| {
                    frames.set(frames.get() + 1);
                    frames.get() < 2
                },
                |_percent| frames.get() < 2,
            );
        }
    }

    #[test]
    fn generated_mp4_prefixed_noise_never_panics(payload in prop::collection::vec(any::<u8>(), 0..512)) {
        let dir = tempdir().expect("tempdir");
        let mut data = Vec::with_capacity(payload.len() + 16);
        data.extend_from_slice(&0x10u32.to_be_bytes());
        data.extend_from_slice(b"ftyp");
        data.extend_from_slice(b"isom");
        data.extend_from_slice(&[0u8; 4]);
        data.extend_from_slice(&payload);
        let path = write_temp(dir.path(), "ftyp.bin", &data);
        let _ = probe(&path);
        let _ = read_tags(&path);
        if let Err(error) = probe(&path) {
            prop_assert!(!matches!(error, AacError::Internal(_)));
        }
    }
}
