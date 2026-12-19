#![no_main]

use std::cell::Cell;
use std::io::Write;

use libfuzzer_sys::fuzz_target;
use mp3gain_aac::{AacTagUpdates, analyze, apply_gain, probe, read_tags};

/// Entradas mayores que este límite se ignoran para acotar tiempo y memoria.
const MAX_INPUT: usize = 1 << 20;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > MAX_INPUT {
        return;
    }
    let Ok(mut file) = tempfile::NamedTempFile::new() else {
        return;
    };
    if file.write_all(data).is_err() {
        return;
    }
    let path = file.path();

    // Probe y lectura de etiquetas: el shim valida el layout antes de mp4v2 y
    // devuelve errores tipados sin pánico.
    let _ = probe(path);
    let _ = read_tags(path);

    // Análisis con cancelación temprana: decodifica como mucho dos frames.
    let frames = Cell::new(0u32);
    let _ = analyze(
        path,
        |_samples, _channels| {
            frames.set(frames.get() + 1);
            frames.get() < 2
        },
        |_percent| frames.get() < 2,
    );

    // Aplicación lossless solo sobre entradas aceptadas por probe, para
    // ejercitar la ruta de edición/optimización de mp4v2 con datos mutados.
    if probe(path).is_ok() {
        if let Ok(dir) = tempfile::tempdir() {
            let output = dir.path().join("out.m4a");
            let _ = apply_gain(
                path,
                &output,
                1,
                1,
                &AacTagUpdates::default(),
                0,
                |_percent| true,
            );
        }
    }
});
