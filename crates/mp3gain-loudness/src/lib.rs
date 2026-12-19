//! Medidor EBU R128 / ReplayGain 2.0 y true peak en Rust puro.
//!
//! El crate implementa el loudness integrado de ITU-R BS.1770 con K-weighting
//! derivado para la frecuencia de muestreo nativa, bloques de 400 ms con
//! solapamiento del 75 %, puertas absoluta de −70 LUFS y relativa de −10 LU,
//! Loudness Range (LRA) opcional, true peak con sobremuestreo 4× y acumulación
//! de álbum. El PCM de entrada está normalizado en `-1.0..=1.0`.
//!
//! No tiene dependencias externas ni usa `unsafe`.

#![forbid(unsafe_code)]

mod filter;
mod gating;
mod true_peak;

use std::fmt;

use filter::KWeighting;
use gating::{
    BLOCK_SEGMENTS, SHORT_TERM_SEGMENTS, SHORT_TERM_STEP_SEGMENTS, integrated_loudness,
    loudness_range, window_powers,
};
use true_peak::TruePeakMeter;

/// Frecuencia mínima admitida, en Hz.
const MIN_SAMPLE_RATE: u32 = 8_000;
/// Frecuencia máxima admitida, en Hz.
const MAX_SAMPLE_RATE: u32 = 192_000;
/// Número máximo de canales admitido.
const MAX_CHANNELS: usize = 16;

/// Errores de configuración o de alimentación del medidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoudnessError {
    /// La frecuencia de muestreo está fuera del rango soportado.
    UnsupportedSampleRate(u32),
    /// El número de canales está fuera de rango.
    InvalidChannelCount(usize),
    /// Los pesos de canal no son finitos, negativos o todos nulos.
    InvalidChannelWeights,
    /// El búfer de muestras no contiene tramas completas.
    IncompleteFrame {
        /// Número de canales esperado.
        channels: usize,
        /// Número de muestras recibido.
        samples: usize,
    },
}

impl fmt::Display for LoudnessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedSampleRate(sample_rate) => write!(
                formatter,
                "frecuencia de muestreo no soportada para loudness: {sample_rate} Hz"
            ),
            Self::InvalidChannelCount(channels) => write!(
                formatter,
                "número de canales no soportado para loudness: {channels}"
            ),
            Self::InvalidChannelWeights => {
                write!(formatter, "pesos de canal inválidos para loudness")
            }
            Self::IncompleteFrame { channels, samples } => write!(
                formatter,
                "el búfer de {samples} muestras no contiene tramas completas de {channels} canales"
            ),
        }
    }
}

impl std::error::Error for LoudnessError {}

/// Métricas de loudness y peak de una pista o de un álbum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessMetrics {
    /// Loudness integrado en LUFS, o `None` si no hay bloques suficientes o
    /// todos quedan por debajo de la puerta absoluta.
    pub integrated_lufs: Option<f64>,
    /// Loudness Range en LU, o `None` si no hay ventanas suficientes.
    pub loudness_range_lu: Option<f64>,
    /// Máximo absoluto de las muestras PCM sin interpolar.
    pub sample_peak: f64,
    /// True peak lineal estimado con sobremuestreo 4×.
    pub true_peak: f64,
    /// True peak en dBTP, o `None` si la señal es completamente silenciosa.
    pub true_peak_db: Option<f64>,
}

/// Resultado de un análisis de loudness completo.
#[derive(Debug, Clone, PartialEq)]
pub struct LoudnessAnalysis {
    /// Métricas calculadas.
    pub metrics: LoudnessMetrics,
    /// Potencias de los segmentos completos de 100 ms, usadas para la
    /// acumulación de álbum.
    segment_powers: Vec<f64>,
}

/// Medidor de loudness EBU R128 y true peak en streaming.
#[derive(Debug, Clone)]
pub struct LoudnessMeter {
    weights: Vec<f64>,
    filters: Vec<KWeighting>,
    segment_len: usize,
    segment_position: usize,
    segment_sums: Vec<f64>,
    segment_powers: Vec<f64>,
    sample_peak: f64,
    true_peak: TruePeakMeter,
}

impl LoudnessMeter {
    /// Crea un medidor para una frecuencia de muestreo y pesos de canal.
    ///
    /// `weights` contiene un peso BS.1770 por canal en el orden del PCM
    /// intercalado; los canales con peso `0.0` (como LFE) no contribuyen al
    /// loudness, pero sí al peak.
    ///
    /// # Errors
    /// Devuelve [`LoudnessError::UnsupportedSampleRate`] si la frecuencia no
    /// está en `8000..=192000`, [`LoudnessError::InvalidChannelCount`] si el
    /// número de pesos está fuera de rango o [`LoudnessError::InvalidChannelWeights`]
    /// si los pesos no son finitos, negativos o todos nulos.
    pub fn new(sample_rate: u32, weights: &[f64]) -> Result<Self, LoudnessError> {
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(LoudnessError::UnsupportedSampleRate(sample_rate));
        }
        if weights.is_empty() || weights.len() > MAX_CHANNELS {
            return Err(LoudnessError::InvalidChannelCount(weights.len()));
        }
        if weights
            .iter()
            .any(|weight| !weight.is_finite() || *weight < 0.0)
            || !weights.iter().any(|weight| *weight > 0.0)
        {
            return Err(LoudnessError::InvalidChannelWeights);
        }

        let channels = weights.len();
        let segment_len = samples_per_segment(sample_rate).max(1);
        Ok(Self {
            weights: weights.to_vec(),
            filters: (0..channels)
                .map(|_| KWeighting::new(sample_rate))
                .collect(),
            segment_len,
            segment_position: 0,
            segment_sums: vec![0.0; channels],
            segment_powers: Vec::new(),
            sample_peak: 0.0,
            true_peak: TruePeakMeter::new(channels),
        })
    }

    /// Devuelve el número de canales configurado.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.weights.len()
    }

    /// Procesa muestras PCM normalizadas `f32` intercaladas.
    ///
    /// # Errors
    /// Devuelve [`LoudnessError::IncompleteFrame`] si la longitud no es
    /// múltiplo del número de canales.
    pub fn push_interleaved_f32(&mut self, samples: &[f32]) -> Result<(), LoudnessError> {
        self.push_interleaved(samples)
    }

    /// Procesa muestras PCM normalizadas `f64` intercaladas.
    ///
    /// # Errors
    /// Devuelve [`LoudnessError::IncompleteFrame`] si la longitud no es
    /// múltiplo del número de canales.
    pub fn push_interleaved_f64(&mut self, samples: &[f64]) -> Result<(), LoudnessError> {
        self.push_interleaved(samples)
    }

    fn push_interleaved<T: Copy + Into<f64>>(
        &mut self,
        samples: &[T],
    ) -> Result<(), LoudnessError> {
        let channels = self.weights.len();
        if samples.len() % channels != 0 {
            return Err(LoudnessError::IncompleteFrame {
                channels,
                samples: samples.len(),
            });
        }

        for frame in samples.chunks_exact(channels) {
            self.true_peak.push_frame(frame);
            for (channel, &sample) in frame.iter().enumerate() {
                let value: f64 = sample.into();
                let magnitude = value.abs();
                if magnitude > self.sample_peak {
                    self.sample_peak = magnitude;
                }
                let weighted = self.filters[channel].process(value);
                self.segment_sums[channel] += weighted * weighted;
            }
            self.segment_position += 1;
            if self.segment_position == self.segment_len {
                let power = self.segment_power();
                self.segment_powers.push(power);
                self.segment_sums.fill(0.0);
                self.segment_position = 0;
            }
        }
        Ok(())
    }

    fn segment_power(&self) -> f64 {
        let length = self.segment_len as f64;
        self.weights
            .iter()
            .zip(&self.segment_sums)
            .map(|(&weight, &sum)| weight * (sum / length))
            .sum()
    }

    /// Finaliza el análisis y devuelve las métricas.
    #[must_use]
    pub fn finish(mut self) -> LoudnessAnalysis {
        self.true_peak.flush();
        let metrics = metrics_from_segments(
            &self.segment_powers,
            self.sample_peak,
            self.true_peak.peak(),
        );
        LoudnessAnalysis {
            metrics,
            segment_powers: self.segment_powers,
        }
    }
}

/// Acumulador de loudness de álbum.
///
/// Une las potencias de segmentos de 100 ms de cada pista para aplicar el
/// gating sobre el conjunto del álbum y conserva el máximo true peak.
#[derive(Debug, Default, Clone)]
pub struct AlbumLoudness {
    segment_powers: Vec<f64>,
    sample_peak: f64,
    true_peak: f64,
    tracks: usize,
}

impl AlbumLoudness {
    /// Crea un acumulador vacío.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Añade el análisis de una pista al álbum.
    pub fn add_track(&mut self, analysis: &LoudnessAnalysis) {
        self.segment_powers
            .extend_from_slice(&analysis.segment_powers);
        self.sample_peak = self.sample_peak.max(analysis.metrics.sample_peak);
        self.true_peak = self.true_peak.max(analysis.metrics.true_peak);
        self.tracks += 1;
    }

    /// Número de pistas añadidas.
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.tracks
    }

    /// Calcula las métricas conjuntas sin consumir el acumulador.
    #[must_use]
    pub fn metrics(&self) -> LoudnessMetrics {
        metrics_from_segments(&self.segment_powers, self.sample_peak, self.true_peak)
    }

    /// Finaliza el álbum y devuelve las métricas conjuntas.
    #[must_use]
    pub fn finish(self) -> LoudnessAnalysis {
        let metrics = self.metrics();
        LoudnessAnalysis {
            metrics,
            segment_powers: self.segment_powers,
        }
    }
}

/// Número de muestras de un segmento de 100 ms.
fn samples_per_segment(sample_rate: u32) -> usize {
    ((u64::from(sample_rate) + 5) / 10) as usize
}

/// Calcula las métricas a partir de las potencias de segmentos y los peaks.
fn metrics_from_segments(
    segment_powers: &[f64],
    sample_peak: f64,
    true_peak: f64,
) -> LoudnessMetrics {
    let blocks = window_powers(segment_powers, BLOCK_SEGMENTS, 1);
    let integrated_lufs = integrated_loudness(&blocks);
    let short_terms = window_powers(
        segment_powers,
        SHORT_TERM_SEGMENTS,
        SHORT_TERM_STEP_SEGMENTS,
    );
    let loudness_range_lu = loudness_range(&short_terms, integrated_lufs);
    let true_peak_db = if true_peak > 0.0 {
        Some(20.0 * true_peak.log10())
    } else {
        None
    };
    LoudnessMetrics {
        integrated_lufs,
        loudness_range_lu,
        sample_peak,
        true_peak,
        true_peak_db,
    }
}

#[cfg(test)]
mod tests {
    use super::{LoudnessError, LoudnessMeter, samples_per_segment};
    use std::f64::consts::{PI, SQRT_2};

    const STEREO_WEIGHTS: [f64; 2] = [1.0, 1.0];

    /// Genera una senoidal intercalada de `seconds` segundos.
    fn sine_wave(
        sample_rate: u32,
        seconds: f64,
        frequency: f64,
        amplitude: f64,
        channels: usize,
        phase: f64,
    ) -> Vec<f64> {
        let frames = (f64::from(sample_rate) * seconds).round() as usize;
        let mut samples = Vec::with_capacity(frames * channels);
        for frame in 0..frames {
            let time = frame as f64 / f64::from(sample_rate);
            let value = amplitude * (2.0 * PI * frequency * time + phase).sin();
            for _ in 0..channels {
                samples.push(value);
            }
        }
        samples
    }

    fn analysis_for(sample_rate: u32, weights: &[f64], samples: &[f64]) -> super::LoudnessAnalysis {
        let mut meter = LoudnessMeter::new(sample_rate, weights).expect("meter");
        meter.push_interleaved_f64(samples).expect("push");
        meter.finish()
    }

    #[test]
    fn stereo_sine_minus_23_lufs_at_44100_and_48000() {
        let amplitude = 10.0_f64.powf(-23.0 / 20.0);
        for sample_rate in [44_100_u32, 48_000_u32] {
            let samples = sine_wave(sample_rate, 2.0, 1_000.0, amplitude, 2, 0.0);
            let analysis = analysis_for(sample_rate, &STEREO_WEIGHTS, &samples);
            let lufs = analysis.metrics.integrated_lufs.expect("integrated");
            assert!(
                (lufs - (-23.0)).abs() < 0.1,
                "sample rate {sample_rate}: lufs={lufs}"
            );
        }
    }

    #[test]
    fn mono_sine_loudness_relation_is_linear() {
        let amplitude = 0.1_f64;
        let full = sine_wave(48_000, 1.0, 1_000.0, amplitude, 1, 0.0);
        let half = sine_wave(48_000, 1.0, 1_000.0, amplitude / 2.0, 1, 0.0);
        let full_lufs = analysis_for(48_000, &[1.0], &full)
            .metrics
            .integrated_lufs
            .expect("full");
        let half_lufs = analysis_for(48_000, &[1.0], &half)
            .metrics
            .integrated_lufs
            .expect("half");
        assert!((full_lufs - half_lufs - 6.020_599_913_279_624).abs() < 0.02);
    }

    #[test]
    fn chunking_does_not_change_metrics() {
        let samples = sine_wave(44_100, 1.0, 1_000.0, 0.08, 2, 0.3);
        let whole = analysis_for(44_100, &STEREO_WEIGHTS, &samples);

        let mut meter = LoudnessMeter::new(44_100, &STEREO_WEIGHTS).expect("meter");
        let chunk_frames = 137usize;
        for chunk in samples.chunks(chunk_frames * 2) {
            meter.push_interleaved_f64(chunk).expect("push");
        }
        let chunked = meter.finish();
        assert_eq!(
            whole.metrics.integrated_lufs,
            chunked.metrics.integrated_lufs
        );
        assert_eq!(whole.metrics.true_peak, chunked.metrics.true_peak);
        assert_eq!(whole.metrics.sample_peak, chunked.metrics.sample_peak);
    }

    #[test]
    fn true_peak_detects_intersample_peak() {
        // Senoidal a fs/4 con fase de 45°: las muestras caen en ±A/√2 pero los
        // picos de la onda están entre muestras.
        let amplitude = 0.9_f64;
        let sample_rate = 48_000_u32;
        let frequency = f64::from(sample_rate) / 4.0;
        let samples = sine_wave(sample_rate, 0.5, frequency, amplitude, 1, PI / 4.0);
        let analysis = analysis_for(sample_rate, &[1.0], &samples);
        let sample_peak = analysis.metrics.sample_peak;
        let true_peak = analysis.metrics.true_peak;
        assert!(sample_peak < 0.70, "sample_peak={sample_peak}");
        assert!(true_peak > sample_peak * 1.2, "true_peak={true_peak}");
        let db = analysis.metrics.true_peak_db.expect("db");
        let expected = 20.0 * amplitude.log10();
        assert!((db - expected).abs() < 0.2, "db={db}, expected={expected}");
    }

    #[test]
    fn stereo_sine_is_uniform_across_supported_sample_rates() {
        let amplitude = 10.0_f64.powf(-23.0 / 20.0);
        for sample_rate in [
            8_000_u32, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 96_000,
        ] {
            let samples = sine_wave(sample_rate, 1.5, 1_000.0, amplitude, 2, 0.0);
            let analysis = analysis_for(sample_rate, &STEREO_WEIGHTS, &samples);
            let lufs = analysis.metrics.integrated_lufs.expect("integrated");
            assert!(
                (lufs - (-23.0)).abs() < 0.1,
                "sample rate {sample_rate}: lufs={lufs}"
            );
        }
    }

    #[test]
    fn surround_weight_adds_expected_energy() {
        let samples = sine_wave(48_000, 1.0, 1_000.0, 0.1, 2, 0.0);
        let front = analysis_for(48_000, &[1.0, 1.0], &samples);
        let surround = analysis_for(48_000, &[SQRT_2, SQRT_2], &samples);
        let front_lufs = front.metrics.integrated_lufs.expect("front");
        let surround_lufs = surround.metrics.integrated_lufs.expect("surround");
        let expected = 10.0 * SQRT_2.log10();
        assert!(
            (surround_lufs - front_lufs - expected).abs() < 0.01,
            "front={front_lufs}, surround={surround_lufs}, expected={expected}"
        );
    }

    #[test]
    fn album_of_single_track_matches_track() {
        let samples = sine_wave(44_100, 1.0, 1_000.0, 0.08, 2, 0.0);
        let track = analysis_for(44_100, &STEREO_WEIGHTS, &samples);
        let mut album = super::AlbumLoudness::new();
        album.add_track(&track);
        let album = album.finish();
        assert_eq!(track.metrics, album.metrics);
    }

    #[test]
    fn lfe_channel_is_excluded_from_loudness_but_included_in_peak() {
        let weights = [1.0, 1.0, 1.0, SQRT_2, SQRT_2, 0.0];
        let frames = 48_000usize;
        let mut samples = Vec::with_capacity(frames * 6);
        for frame in 0..frames {
            let time = frame as f64 / 48_000.0;
            let lfe = 0.5 * (2.0 * PI * 100.0 * time).sin();
            samples.extend_from_slice(&[0.0, 0.0, 0.0, 0.0, 0.0, lfe]);
        }
        let analysis = analysis_for(48_000, &weights, &samples);
        assert!(analysis.metrics.integrated_lufs.is_none());
        assert!(analysis.metrics.true_peak > 0.3);
        assert!(analysis.metrics.sample_peak > 0.49);
    }

    #[test]
    fn album_gating_combines_segment_powers_and_max_peak() {
        let amplitude = 0.08_f64;
        let first = sine_wave(44_100, 1.0, 1_000.0, amplitude, 2, 0.0);
        let second = sine_wave(48_000, 1.0, 1_000.0, amplitude * 0.5, 2, 0.0);
        let first_analysis = analysis_for(44_100, &STEREO_WEIGHTS, &first);
        let second_analysis = analysis_for(48_000, &STEREO_WEIGHTS, &second);

        let mut album = super::AlbumLoudness::new();
        album.add_track(&first_analysis);
        album.add_track(&second_analysis);
        assert_eq!(album.track_count(), 2);
        let album_analysis = album.finish();
        let album_lufs = album_analysis.metrics.integrated_lufs.expect("album");
        let first_lufs = first_analysis.metrics.integrated_lufs.expect("first");
        // La pista segunda está 6 dB por debajo; el gating de álbum debe quedar
        // entre ambas, a unos 2 dB de la primera.
        assert!(album_lufs < first_lufs);
        assert!(
            album_lufs > first_lufs - 2.2,
            "album={album_lufs}, first={first_lufs}"
        );
        assert!(
            (album_analysis.metrics.true_peak - first_analysis.metrics.true_peak).abs() < 1e-12
        );
    }

    #[test]
    fn short_signal_has_no_integrated_loudness() {
        let samples = sine_wave(48_000, 0.2, 1_000.0, 0.1, 2, 0.0);
        let analysis = analysis_for(48_000, &STEREO_WEIGHTS, &samples);
        assert!(analysis.metrics.integrated_lufs.is_none());
        assert!(analysis.metrics.loudness_range_lu.is_none());
        assert!(analysis.metrics.true_peak > 0.0);
    }

    #[test]
    fn invalid_configuration_is_rejected() {
        assert!(matches!(
            LoudnessMeter::new(4_000, &[1.0]),
            Err(LoudnessError::UnsupportedSampleRate(4_000))
        ));
        assert!(matches!(
            LoudnessMeter::new(48_000, &[]),
            Err(LoudnessError::InvalidChannelCount(0))
        ));
        assert!(matches!(
            LoudnessMeter::new(48_000, &[1.0, f64::NAN]),
            Err(LoudnessError::InvalidChannelWeights)
        ));
        assert!(matches!(
            LoudnessMeter::new(48_000, &[1.0, -1.0]),
            Err(LoudnessError::InvalidChannelWeights)
        ));
        assert!(matches!(
            LoudnessMeter::new(48_000, &[0.0, 0.0]),
            Err(LoudnessError::InvalidChannelWeights)
        ));
    }

    #[test]
    fn incomplete_frame_is_rejected() {
        let mut meter = LoudnessMeter::new(48_000, &[1.0, 1.0]).expect("meter");
        let error = meter
            .push_interleaved_f64(&[0.0, 0.0, 0.0])
            .expect_err("error");
        assert_eq!(
            error,
            LoudnessError::IncompleteFrame {
                channels: 2,
                samples: 3
            }
        );
    }

    #[test]
    fn segment_length_rounds_to_nearest_sample() {
        assert_eq!(samples_per_segment(48_000), 4_800);
        assert_eq!(samples_per_segment(44_100), 4_410);
        assert_eq!(samples_per_segment(11_025), 1_103);
        assert_eq!(samples_per_segment(8_000), 800);
    }
}
