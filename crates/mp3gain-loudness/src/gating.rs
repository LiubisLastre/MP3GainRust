//! Ventanas, puertas y percentiles de EBU R128 / ITU-R BS.1770.

use std::cmp::Ordering;

/// Constante de calibración de la loudness de bloque de BS.1770.
pub(crate) const LOUDNESS_OFFSET: f64 = -0.691;
/// Puerta absoluta de loudness integrado, en LUFS.
const ABSOLUTE_GATE_LUFS: f64 = -70.0;
/// Caída de la puerta relativa de loudness integrado, en LU.
const RELATIVE_GATE_LU: f64 = 10.0;
/// Caída de la puerta relativa de Loudness Range, en LU.
const LRA_RELATIVE_GATE_LU: f64 = 20.0;
/// Número de segmentos de 100 ms en un bloque de 400 ms.
pub(crate) const BLOCK_SEGMENTS: usize = 4;
/// Número de segmentos de 100 ms en una ventana de 3 s.
pub(crate) const SHORT_TERM_SEGMENTS: usize = 30;
/// Paso en segmentos de 100 ms entre ventanas de 3 s (1 s).
pub(crate) const SHORT_TERM_STEP_SEGMENTS: usize = 10;

/// Convierte una potencia media ponderada en loudness LUFS.
pub(crate) fn loudness_from_power(power: f64) -> f64 {
    if power > 0.0 {
        LOUDNESS_OFFSET + 10.0 * power.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// Calcula las potencias medias de ventanas solapadas de segmentos.
///
/// `window` y `step` se expresan en número de segmentos.
pub(crate) fn window_powers(segments: &[f64], window: usize, step: usize) -> Vec<f64> {
    if window == 0 || step == 0 || segments.len() < window {
        return Vec::new();
    }
    let count = (segments.len() - window) / step + 1;
    let mut powers = Vec::with_capacity(count);
    let mut start = 0usize;
    while start + window <= segments.len() {
        let sum: f64 = segments[start..start + window].iter().sum();
        powers.push(sum / window as f64);
        start += step;
    }
    powers
}

/// Calcula el loudness integrado con gating absoluto y relativo.
///
/// Devuelve `None` si no hay bloques que superen la puerta absoluta.
pub(crate) fn integrated_loudness(block_powers: &[f64]) -> Option<f64> {
    let mut absolute_sum = 0.0_f64;
    let mut absolute_count = 0usize;
    for &power in block_powers {
        if power > 0.0 && loudness_from_power(power) > ABSOLUTE_GATE_LUFS {
            absolute_sum += power;
            absolute_count += 1;
        }
    }
    if absolute_count == 0 {
        return None;
    }
    let absolute_mean = absolute_sum / absolute_count as f64;
    let relative_gate = loudness_from_power(absolute_mean) - RELATIVE_GATE_LU;

    let mut gated_sum = 0.0_f64;
    let mut gated_count = 0usize;
    for &power in block_powers {
        if power > 0.0 {
            let loudness = loudness_from_power(power);
            if loudness > ABSOLUTE_GATE_LUFS && loudness > relative_gate {
                gated_sum += power;
                gated_count += 1;
            }
        }
    }
    if gated_count == 0 {
        return None;
    }
    Some(loudness_from_power(gated_sum / gated_count as f64))
}

/// Calcula el Loudness Range (LRA) a partir de potencias de ventanas de 3 s.
///
/// Aplica la puerta absoluta de −70 LUFS y la puerta relativa de −20 LU bajo
/// el loudness integrado del programa, y devuelve la diferencia entre los
/// percentiles 95 y 10.
pub(crate) fn loudness_range(
    short_term_powers: &[f64],
    integrated_lufs: Option<f64>,
) -> Option<f64> {
    let integrated = integrated_lufs?;
    let relative_gate = integrated - LRA_RELATIVE_GATE_LU;
    let mut values: Vec<f64> = short_term_powers
        .iter()
        .copied()
        .filter(|&power| power > 0.0)
        .map(loudness_from_power)
        .filter(|&loudness| loudness > ABSOLUTE_GATE_LUFS && loudness > relative_gate)
        .collect();
    if values.is_empty() {
        return None;
    }
    values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(Ordering::Equal));
    let low = percentile(&values, 0.10);
    let high = percentile(&values, 0.95);
    Some((high - low).max(0.0))
}

/// Percentil con interpolación lineal sobre valores ya ordenados.
fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let len = sorted.len();
    if len == 0 {
        return 0.0;
    }
    if len == 1 {
        return sorted[0];
    }
    let index = fraction * (len - 1) as f64;
    let lower = index.floor() as usize;
    let upper = index.ceil() as usize;
    if lower == upper {
        return sorted[lower];
    }
    let weight = index - lower as f64;
    sorted[lower] + (sorted[upper] - sorted[lower]) * weight
}

#[cfg(test)]
mod tests {
    use super::{
        BLOCK_SEGMENTS, integrated_loudness, loudness_from_power, loudness_range, percentile,
        window_powers,
    };

    fn power_for_lufs(lufs: f64) -> f64 {
        10.0_f64.powf((lufs + 0.691) / 10.0)
    }

    #[test]
    fn constant_blocks_yield_constant_loudness() {
        let power = power_for_lufs(-23.0);
        let blocks = [power; 8];
        let loudness = integrated_loudness(&blocks).expect("loudness");
        assert!((loudness - (-23.0)).abs() < 1e-9);
    }

    #[test]
    fn relative_gate_excludes_quiet_blocks() {
        let loud = power_for_lufs(-20.0);
        let quiet = power_for_lufs(-40.0);
        let blocks = [loud, quiet, loud, quiet];
        let loudness = integrated_loudness(&blocks).expect("loudness");
        assert!((loudness - (-20.0)).abs() < 1e-6);
    }

    #[test]
    fn all_blocks_below_absolute_gate_returns_none() {
        let quiet = power_for_lufs(-80.0);
        assert!(integrated_loudness(&[quiet; 4]).is_none());
        assert!(integrated_loudness(&[0.0; 4]).is_none());
    }

    #[test]
    fn window_powers_respects_window_and_step() {
        let segments: Vec<f64> = (1..=10).map(f64::from).collect();
        let powers = window_powers(&segments, 4, 1);
        assert_eq!(powers.len(), 7);
        assert!((powers[0] - 2.5).abs() < 1e-12);
        assert!((powers[1] - 3.5).abs() < 1e-12);
        let stepped = window_powers(&segments, 3, 2);
        assert_eq!(stepped.len(), 4);
        assert!((stepped[0] - 2.0).abs() < 1e-12);
        assert!((stepped[1] - 4.0).abs() < 1e-12);
        assert!(window_powers(&segments, 11, 1).is_empty());
    }

    #[test]
    fn loudness_range_is_zero_for_constant_signal() {
        let power = power_for_lufs(-23.0);
        let short_terms = [power; 10];
        let lra = loudness_range(&short_terms, Some(-23.0)).expect("lra");
        assert!(lra.abs() < 1e-9);
    }

    #[test]
    fn loudness_range_percentiles_match_known_values() {
        // Valores de loudness de ventanas: -40, -30, -20 y -20 LUFS.
        // Con integrado -23 LUFS la puerta relativa de LRA es -43 LUFS.
        let short_terms = [
            power_for_lufs(-40.0),
            power_for_lufs(-30.0),
            power_for_lufs(-20.0),
            power_for_lufs(-20.0),
        ];
        let lra = loudness_range(&short_terms, Some(-23.0)).expect("lra");
        // Ordenados: [-40, -30, -20, -20]; p10 = -37, p95 = -20.
        assert!((lra - 17.0).abs() < 1e-9, "lra={lra}");
    }

    #[test]
    fn loudness_range_requires_integrated_loudness() {
        let power = power_for_lufs(-23.0);
        assert!(loudness_range(&[power; 10], None).is_none());
    }

    #[test]
    fn percentile_interpolates() {
        let values = [10.0, 20.0, 30.0, 40.0];
        assert!((percentile(&values, 0.0) - 10.0).abs() < 1e-12);
        assert!((percentile(&values, 1.0) - 40.0).abs() < 1e-12);
        assert!((percentile(&values, 0.5) - 25.0).abs() < 1e-12);
        assert!((percentile(&values[..1], 0.95) - 10.0).abs() < 1e-12);
    }

    #[test]
    fn block_window_matches_expected_segment_count() {
        let segments = vec![1.0_f64; 10];
        let blocks = window_powers(&segments, BLOCK_SEGMENTS, 1);
        assert_eq!(blocks.len(), 7);
        assert!((loudness_from_power(blocks[0]) - loudness_from_power(1.0)).abs() < 1e-12);
    }
}
