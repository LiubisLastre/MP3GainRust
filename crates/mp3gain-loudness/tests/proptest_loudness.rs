//! Property tests del medidor de loudness y true peak.

use mp3gain_loudness::LoudnessMeter;
use proptest::prelude::*;
use std::f64::consts::SQRT_2;

const SAMPLE_RATES: [u32; 6] = [8_000, 11_025, 16_000, 22_050, 44_100, 48_000];

fn weights_for(layout: u8) -> Vec<f64> {
    match layout {
        0 => vec![1.0],
        1 => vec![1.0, 1.0],
        2 => vec![1.0, 1.0, 1.0, SQRT_2, SQRT_2, 0.0],
        _ => vec![1.0, 1.0, 1.0],
    }
}

/// Generador determinista de muestras en `-1.0..1.0` (xorshift64).
fn pseudo_random_samples(seed: u64, len: usize) -> Vec<f64> {
    let mut state = seed | 1;
    let mut samples = Vec::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
        samples.push(unit * 2.0 - 1.0);
    }
    samples
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn chunking_is_invariant(
        frames in 0_usize..1_500,
        seed in any::<u64>(),
        sample_rate_index in 0_usize..SAMPLE_RATES.len(),
        layout in 0_u8..3,
    ) {
        let weights = weights_for(layout);
        let channels = weights.len();
        let sample_rate = SAMPLE_RATES[sample_rate_index];
        let samples = pseudo_random_samples(seed, frames * channels);

        let mut whole = LoudnessMeter::new(sample_rate, &weights).expect("meter");
        whole.push_interleaved_f64(&samples).expect("push");
        let whole = whole.finish();

        let mut chunked = LoudnessMeter::new(sample_rate, &weights).expect("meter");
        let chunk_frames = (seed as usize % 97) + 1;
        for chunk in samples.chunks(chunk_frames * channels) {
            chunked.push_interleaved_f64(chunk).expect("push");
        }
        let chunked = chunked.finish();

        prop_assert_eq!(whole.metrics.integrated_lufs, chunked.metrics.integrated_lufs);
        prop_assert_eq!(whole.metrics.loudness_range_lu, chunked.metrics.loudness_range_lu);
        prop_assert_eq!(whole.metrics.true_peak, chunked.metrics.true_peak);
        prop_assert_eq!(whole.metrics.sample_peak, chunked.metrics.sample_peak);
    }

    #[test]
    fn arbitrary_samples_are_safe(
        frames in 0_usize..1_500,
        seed in any::<u64>(),
        sample_rate_index in 0_usize..SAMPLE_RATES.len(),
        layout in 0_u8..3,
    ) {
        let weights = weights_for(layout);
        let channels = weights.len();
        let sample_rate = SAMPLE_RATES[sample_rate_index];
        let samples = pseudo_random_samples(seed, frames * channels);

        let mut meter = LoudnessMeter::new(sample_rate, &weights).expect("meter");
        meter.push_interleaved_f64(&samples).expect("push");
        let analysis = meter.finish();

        prop_assert!(analysis.metrics.sample_peak.is_finite());
        prop_assert!(analysis.metrics.true_peak.is_finite());
        prop_assert!(analysis.metrics.sample_peak >= 0.0);
        prop_assert!(analysis.metrics.true_peak >= analysis.metrics.sample_peak - 1e-12);
        if let Some(lufs) = analysis.metrics.integrated_lufs {
            prop_assert!(lufs.is_finite());
        }
        if let Some(lra) = analysis.metrics.loudness_range_lu {
            prop_assert!(lra.is_finite());
            prop_assert!(lra >= 0.0);
        }
        if let Some(peak_db) = analysis.metrics.true_peak_db {
            prop_assert!(peak_db.is_finite());
        }
    }

    #[test]
    fn silence_has_no_loudness(
        frames in 0_usize..600,
        sample_rate_index in 0_usize..SAMPLE_RATES.len(),
        layout in 0_u8..3,
    ) {
        let weights = weights_for(layout);
        let channels = weights.len();
        let sample_rate = SAMPLE_RATES[sample_rate_index];
        let samples = vec![0.0_f64; frames * channels];

        let mut meter = LoudnessMeter::new(sample_rate, &weights).expect("meter");
        meter.push_interleaved_f64(&samples).expect("push");
        let analysis = meter.finish();

        prop_assert!(analysis.metrics.integrated_lufs.is_none());
        prop_assert!(analysis.metrics.loudness_range_lu.is_none());
        prop_assert!(analysis.metrics.true_peak == 0.0);
        prop_assert!(analysis.metrics.true_peak_db.is_none());
    }
}
