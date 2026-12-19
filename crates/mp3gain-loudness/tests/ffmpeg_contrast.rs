//! Contraste opcional con FFmpeg (`ebur128=peak=true`).
//!
//! Si FFmpeg no está disponible (o `MP3GAIN_FFMPEG_BIN` no apunta a un binario
//! ejecutable), la prueba se omite con un aviso.

use std::env;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

use mp3gain_loudness::LoudnessMeter;

fn write_wav_f32(path: &Path, sample_rate: u32, channels: u16, samples: &[f32]) -> io::Result<()> {
    let data_bytes = samples.len() * 4;
    let riff_size = 36u32.saturating_add(u32::try_from(data_bytes).unwrap_or(u32::MAX));
    let byte_rate = sample_rate
        .saturating_mul(u32::from(channels))
        .saturating_mul(4);
    let block_align = channels.saturating_mul(4);
    let mut file = File::create(path)?;
    file.write_all(b"RIFF")?;
    file.write_all(&riff_size.to_le_bytes())?;
    file.write_all(b"WAVE")?;
    file.write_all(b"fmt ")?;
    file.write_all(&16u32.to_le_bytes())?;
    file.write_all(&3u16.to_le_bytes())?; // IEEE float
    file.write_all(&channels.to_le_bytes())?;
    file.write_all(&sample_rate.to_le_bytes())?;
    file.write_all(&byte_rate.to_le_bytes())?;
    file.write_all(&block_align.to_le_bytes())?;
    file.write_all(&32u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&u32::try_from(data_bytes).unwrap_or(u32::MAX).to_le_bytes())?;
    for sample in samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    Ok(())
}

fn parse_metric(stderr: &str, prefix: &str, unit: &str) -> Option<f64> {
    let mut result = None;
    for line in stderr.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(prefix) else {
            continue;
        };
        let rest = rest.trim();
        let Some(number) = rest.strip_suffix(unit) else {
            continue;
        };
        if let Ok(value) = number.trim().parse::<f64>() {
            result = Some(value);
        }
    }
    result
}

#[test]
fn ffmpeg_ebur128_matches_if_available() {
    let binary = env::var_os("MP3GAIN_FFMPEG_BIN").unwrap_or_else(|| OsString::from("ffmpeg"));
    let temp = match tempfile::tempdir() {
        Ok(temp) => temp,
        Err(error) => {
            eprintln!("aviso: no se pudo crear el directorio temporal: {error}");
            return;
        }
    };
    let wav_path = temp.path().join("sine.wav");

    let sample_rate = 48_000_u32;
    let channels = 2_u16;
    let frames = sample_rate as usize * 2;
    let amplitude = 0.1_f64;
    let mut interleaved = Vec::with_capacity(frames * usize::from(channels));
    for frame in 0..frames {
        let time = frame as f64 / f64::from(sample_rate);
        let value = amplitude * (2.0 * std::f64::consts::PI * 1_000.0 * time).sin();
        for _ in 0..channels {
            interleaved.push(value);
        }
    }
    let samples_f32: Vec<f32> = interleaved.iter().map(|&sample| sample as f32).collect();
    if let Err(error) = write_wav_f32(&wav_path, sample_rate, channels, &samples_f32) {
        eprintln!("aviso: no se pudo escribir el WAV temporal: {error}");
        return;
    }

    let output = match Command::new(&binary)
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(&wav_path)
        .args(["-filter_complex", "ebur128=peak=true", "-f", "null", "-"])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("aviso: FFmpeg no disponible ({error}); prueba omitida");
            return;
        }
    };
    if !output.status.success() {
        eprintln!(
            "aviso: FFmpeg falló con estado {}; prueba omitida",
            output.status
        );
        return;
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let (Some(ffmpeg_integrated), Some(ffmpeg_peak)) = (
        parse_metric(&stderr, "I:", "LUFS"),
        parse_metric(&stderr, "Peak:", "dBFS"),
    ) else {
        eprintln!("aviso: no se pudo interpretar la salida de FFmpeg; prueba omitida");
        return;
    };

    let mut meter = LoudnessMeter::new(sample_rate, &[1.0, 1.0]).expect("meter");
    meter
        .push_interleaved_f32(&samples_f32)
        .expect("push interleaved");
    let analysis = meter.finish();
    let integrated = analysis.metrics.integrated_lufs.expect("integrated");
    let true_peak_db = analysis.metrics.true_peak_db.expect("true peak db");

    assert!(
        (integrated - ffmpeg_integrated).abs() <= 0.2,
        "loudness: propio={integrated}, ffmpeg={ffmpeg_integrated}"
    );
    assert!(
        (true_peak_db - ffmpeg_peak).abs() <= 0.2,
        "true peak: propio={true_peak_db}, ffmpeg={ffmpeg_peak}"
    );
}
