//! Conversiones y cálculos de ganancia compatibles con el comportamiento legado.

use crate::error::{Error, Result};

/// Equivalente en dB de un paso de `global_gain` (`5 * log10(2)`).
pub const DB_PER_GAIN_STEP: f64 = 5.0 * std::f64::consts::LOG10_2;

/// Convierte un cambio en dB a pasos de `global_gain` usando el redondeo histórico.
///
/// El legado trunca cuando la parte fraccionaria del valor absoluto es menor que
/// 0,5 y, en caso contrario, redondea alejándose de cero.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si `db` no es finito.
pub fn db_to_gain_steps(db: f64) -> Result<i32> {
    if !db.is_finite() {
        return Err(Error::InvalidInput(format!("cambio en dB no finito: {db}")));
    }
    let steps = db / (5.0 * 2.0_f64.log10());
    let truncated = steps.trunc();
    let fraction = (steps - truncated).abs();
    let rounded = if fraction < 0.5 {
        truncated
    } else if steps < 0.0 {
        truncated - 1.0
    } else {
        truncated + 1.0
    };
    Ok(rounded as i32)
}

/// Convierte pasos de `global_gain` a dB con la constante exacta del formato MP3.
#[must_use]
pub fn gain_steps_to_db(steps: i32) -> f64 {
    f64::from(steps) * DB_PER_GAIN_STEP
}

/// Comprueba si aplicar `steps` a una pista produciría clipping.
///
/// `max_amplitude` está en la escala PCM de 16 bits usada por el legado.
#[must_use]
pub fn track_would_clip(max_amplitude: f64, steps: i32) -> bool {
    max_amplitude * 2.0_f64.powf(f64::from(steps) / 4.0) > 32767.0
}

/// Comprueba si aplicar `steps` a un álbum produciría clipping.
///
/// `max_peak` es el peak normalizado del álbum (`max_amplitude / 32768`).
#[must_use]
pub fn album_would_clip(max_peak: f64, steps: i32) -> bool {
    max_peak * 2.0_f64.powf(f64::from(steps) / 4.0) > 1.0
}

/// Máximo cambio de ganancia sin clipping para una pista.
///
/// Reproduce `floor(4 * log10(32767 / maxsample) / log10(2))`. Devuelve `None`
/// cuando no hay límite práctico (amplitud cero o no finita).
#[must_use]
pub fn max_track_steps_without_clipping(max_amplitude: f64) -> Option<i32> {
    if !max_amplitude.is_finite() || max_amplitude <= 0.0 {
        return None;
    }
    let value = 4.0 * (32767.0 / max_amplitude).log10() / 2.0_f64.log10();
    Some(value.floor() as i32)
}

/// Máximo cambio de ganancia sin clipping para un álbum.
///
/// Reproduce `floor(-4 * log10(maxpeak) / log10(2))`. Devuelve `None` cuando no
/// hay límite práctico (peak cero o no finito).
#[must_use]
pub fn max_album_steps_without_clipping(max_peak: f64) -> Option<i32> {
    if !max_peak.is_finite() || max_peak <= 0.0 {
        return None;
    }
    let value = -4.0 * max_peak.log10() / 2.0_f64.log10();
    Some(value.floor() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_matches_legacy_half_away_from_zero() {
        assert_eq!(db_to_gain_steps(0.0).expect("0"), 0);
        assert_eq!(db_to_gain_steps(0.7).expect("0.7"), 0);
        assert_eq!(db_to_gain_steps(0.76).expect("0.76"), 1);
        assert_eq!(db_to_gain_steps(-0.7).expect("-0.7"), 0);
        assert_eq!(db_to_gain_steps(-0.76).expect("-0.76"), -1);
        // Un paso exacto son ~1.50515 dB.
        assert_eq!(db_to_gain_steps(DB_PER_GAIN_STEP).expect("1 step"), 1);
        assert_eq!(db_to_gain_steps(-DB_PER_GAIN_STEP).expect("-1 step"), -1);
    }

    #[test]
    fn clipping_thresholds_match_legacy() {
        assert!(track_would_clip(20000.0, 4));
        assert!(!track_would_clip(10000.0, 4));
        assert!(album_would_clip(0.9, 4));
        assert!(!album_would_clip(0.5, 4));
        assert_eq!(max_track_steps_without_clipping(32767.0), Some(0));
        assert_eq!(max_album_steps_without_clipping(1.0), Some(0));
        assert_eq!(max_track_steps_without_clipping(0.0), None);
    }
}
