//! Modelo de información ReplayGain/MP3Gain y formatos de valores compatibles.

/// Constante histórica `5 * log10(2)` usada por el legado al actualizar etiquetas.
const LEGACY_DB_PER_STEP: f64 = 1.505;

/// Límite inferior de ganancia escribible en APE (`-99.99999`).
const APE_MIN_GAIN: f64 = -99.99999;
/// Límite superior de ganancia escribible en APE (`99.99999`).
const APE_MAX_GAIN: f64 = 99.99999;
/// Límite inferior de peak escribible en APE (`0.000000`).
const APE_MIN_PEAK: f64 = 0.0;
/// Límite superior de peak escribible en APE (`9.999999`).
const APE_MAX_PEAK: f64 = 9.999999;

/// Información de ganancia almacenada en etiquetas, equivalente a
/// `struct MP3GainTagInfo` del legado.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReplayGainInfo {
    /// `true` si existe ganancia de pista.
    pub have_track_gain: bool,
    /// Ganancia de pista en dB.
    pub track_gain: f64,
    /// `true` si existe peak de pista.
    pub have_track_peak: bool,
    /// Peak de pista normalizado.
    pub track_peak: f64,
    /// `true` si existe ganancia de álbum.
    pub have_album_gain: bool,
    /// Ganancia de álbum en dB.
    pub album_gain: f64,
    /// `true` si existe peak de álbum.
    pub have_album_peak: bool,
    /// Peak de álbum normalizado.
    pub album_peak: f64,
    /// `true` si existe rango min/max de pista.
    pub have_min_max: bool,
    /// Valor mínimo de `global_gain` observado en la pista.
    pub min_gain: i32,
    /// Valor máximo de `global_gain` observado en la pista.
    pub max_gain: i32,
    /// `true` si existe rango min/max de álbum.
    pub have_album_min_max: bool,
    /// Valor mínimo de `global_gain` observado en el álbum.
    pub album_min_gain: i32,
    /// Valor máximo de `global_gain` observado en el álbum.
    pub album_max_gain: i32,
    /// `true` si existe información de deshacer.
    pub have_undo: bool,
    /// Pasos de ganancia a aplicar al canal izquierdo para deshacer.
    pub undo_left: i32,
    /// Pasos de ganancia a aplicar al canal derecho para deshacer.
    pub undo_right: i32,
    /// `true` si el cambio original usó wrap.
    pub undo_wrap: bool,
}

impl ReplayGainInfo {
    /// `true` si hay algún campo de ganancia, min/max o undo.
    #[must_use]
    pub const fn has_any_gain(&self) -> bool {
        self.have_track_gain
            || self.have_album_gain
            || self.have_track_peak
            || self.have_album_peak
            || self.have_min_max
            || self.have_album_min_max
            || self.have_undo
    }

    /// `true` si hay algún campo de gain, peak o min/max (sin contar undo).
    #[must_use]
    pub const fn has_any_analysis_fields(&self) -> bool {
        self.have_track_gain
            || self.have_album_gain
            || self.have_track_peak
            || self.have_album_peak
            || self.have_min_max
            || self.have_album_min_max
    }

    /// Limpia los campos de análisis como `-s r` (`forceRecalculateTag`).
    ///
    /// No limpia la información de undo, igual que el legado. Devuelve `true`
    /// si se limpió algún campo.
    pub fn clear_analysis_fields(&mut self) -> bool {
        let mut cleared = false;
        if self.have_album_gain {
            self.have_album_gain = false;
            cleared = true;
        }
        if self.have_album_peak {
            self.have_album_peak = false;
            cleared = true;
        }
        if self.have_track_gain {
            self.have_track_gain = false;
            cleared = true;
        }
        if self.have_track_peak {
            self.have_track_peak = false;
            cleared = true;
        }
        if self.have_min_max {
            self.have_min_max = false;
            cleared = true;
        }
        if self.have_album_min_max {
            self.have_album_min_max = false;
            cleared = true;
        }
        cleared
    }

    /// Actualiza los campos de etiqueta tras aplicar un cambio de ganancia.
    ///
    /// Reproduce `changeGainAndTag()` del legado, incluido el redondeo de
    /// `1.505` dB por paso, el desplazamiento de min/max con clamp o wrap y la
    /// acumulación de undo.
    pub fn apply_gain_change(&mut self, left: i32, right: i32, wrap: bool) {
        if !self.have_undo {
            self.undo_left = 0;
            self.undo_right = 0;
        }
        self.undo_right -= right;
        self.undo_left -= left;
        self.undo_wrap = wrap;
        self.have_undo = true;

        if left != right {
            return;
        }

        let dbl_gain_change = f64::from(left) * LEGACY_DB_PER_STEP;
        let amplitude = 2.0_f64.powf(f64::from(left) / 4.0);
        if self.have_track_gain {
            self.track_gain -= dbl_gain_change;
        }
        if self.have_track_peak {
            self.track_peak *= amplitude;
        }
        if self.have_album_gain {
            self.album_gain -= dbl_gain_change;
        }
        if self.have_album_peak {
            self.album_peak *= amplitude;
        }
        if self.have_min_max {
            let cur_min = self.min_gain + left;
            let cur_max = self.max_gain + left;
            if wrap {
                if !(0..=255).contains(&cur_min) || !(0..=255).contains(&cur_max) {
                    self.have_min_max = false;
                }
            } else {
                self.min_gain = if self.min_gain == 0 {
                    0
                } else {
                    cur_min.clamp(0, 255)
                };
                self.max_gain = cur_max.clamp(0, 255);
            }
        }
        if self.have_album_min_max {
            let cur_min = self.album_min_gain + left;
            let cur_max = self.album_max_gain + left;
            if wrap {
                if !(0..=255).contains(&cur_min) || !(0..=255).contains(&cur_max) {
                    self.have_album_min_max = false;
                }
            } else {
                self.album_min_gain = if self.album_min_gain == 0 {
                    0
                } else {
                    cur_min.clamp(0, 255)
                };
                self.album_max_gain = cur_max.clamp(0, 255);
            }
        }
    }
}

/// Parsea un número flotante con la semántica de `atof` (prefijo numérico).
///
/// Ignora espacios iniciales y toma el prefijo válido más largo. Si no hay
/// prefijo numérico devuelve `0.0`.
#[must_use]
pub fn parse_leading_f64(bytes: &[u8]) -> f64 {
    let mut start = 0usize;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= bytes.len() {
        return 0.0;
    }
    let rest = &bytes[start..];
    let mut end = 0usize;
    let mut seen_digit = false;
    let mut seen_dot = false;
    let mut seen_exp = false;
    let mut index = 0usize;
    if rest[index] == b'+' || rest[index] == b'-' {
        index += 1;
    }
    while index < rest.len() {
        let byte = rest[index];
        if byte.is_ascii_digit() {
            seen_digit = true;
            index += 1;
            end = index;
        } else if byte == b'.' && !seen_dot && !seen_exp {
            seen_dot = true;
            index += 1;
            end = index;
        } else if (byte == b'e' || byte == b'E') && seen_digit && !seen_exp {
            seen_exp = true;
            index += 1;
            if index < rest.len() && (rest[index] == b'+' || rest[index] == b'-') {
                index += 1;
            }
            end = index;
        } else {
            break;
        }
    }
    if !seen_digit {
        return 0.0;
    }
    let text = match std::str::from_utf8(&rest[..end]) {
        Ok(text) => text,
        Err(_) => return 0.0,
    };
    text.parse::<f64>().unwrap_or(0.0)
}

/// Parsea un entero con la semántica de `atoi` (prefijo decimal).
#[must_use]
pub fn parse_leading_i32(bytes: &[u8]) -> i32 {
    let mut start = 0usize;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= bytes.len() {
        return 0;
    }
    let rest = &bytes[start..];
    let mut index = 0usize;
    let mut negative = false;
    if rest[index] == b'+' || rest[index] == b'-' {
        negative = rest[index] == b'-';
        index += 1;
    }
    let mut value: i64 = 0;
    let mut digits = 0usize;
    while index < rest.len() && rest[index].is_ascii_digit() {
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(rest[index] - b'0'));
        index += 1;
        digits += 1;
    }
    if digits == 0 {
        return 0;
    }
    let signed = if negative { -value } else { value };
    i32::try_from(signed).unwrap_or(if signed < 0 { i32::MIN } else { i32::MAX })
}

fn clamp_finite(value: f64, min: f64, max: f64) -> f64 {
    if !value.is_finite() {
        return min;
    }
    value.clamp(min, max)
}

/// Formatea una ganancia para APE con el formato histórico `%-+9.6f`.
#[must_use]
pub fn format_ape_gain(value: f64) -> String {
    let clamped = clamp_finite(value, APE_MIN_GAIN, APE_MAX_GAIN);
    let mut text = format!("{clamped:<+9.6}");
    if text.len() < 9 {
        text.push_str(&" ".repeat(9 - text.len()));
    }
    text.truncate(9);
    text
}

/// Formatea un peak para APE con el formato histórico `%-8.6f`.
#[must_use]
pub fn format_ape_peak(value: f64) -> String {
    let clamped = clamp_finite(value, APE_MIN_PEAK, APE_MAX_PEAK);
    let mut text = format!("{clamped:<8.6}");
    if text.len() < 8 {
        text.push_str(&" ".repeat(8 - text.len()));
    }
    text.truncate(8);
    text
}

/// Formatea un rango min/max para APE con el formato histórico `%03d,%03d`.
#[must_use]
pub fn format_ape_minmax(min: i32, max: i32) -> String {
    format!("{:03},{:03}", min.clamp(0, 255), max.clamp(0, 255))
}

fn format_signed_4(value: i32) -> String {
    let clamped = value.clamp(-999, 999);
    let mut text = format!("{clamped:+04}");
    if text.len() != 4 {
        text.truncate(4);
    }
    text
}

/// Formatea la información de undo con el formato histórico `%+04d,%+04d,%c`.
#[must_use]
pub fn format_ape_undo(left: i32, right: i32, wrap: bool) -> String {
    format!(
        "{},{},{}",
        format_signed_4(left),
        format_signed_4(right),
        if wrap { 'W' } else { 'N' }
    )
}

/// Formatea una ganancia para TXXX de ID3v2 con `%-+9.6f`.
#[must_use]
pub fn format_id3_gain(value: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    format!("{value:<+9.6} dB")
}

/// Formatea un peak para TXXX de ID3v2 con `%-8.6f`.
#[must_use]
pub fn format_id3_peak(value: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    format!("{value:<8.6}")
}

/// Formatea la información de undo para TXXX de ID3v2.
#[must_use]
pub fn format_id3_undo(left: i32, right: i32, wrap: bool) -> String {
    format!(
        "{},{},{}",
        format_signed_4(left),
        format_signed_4(right),
        if wrap { 'W' } else { 'N' }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_leading_numbers_like_atof_and_atoi() {
        assert!((parse_leading_f64(b" -3.456789 dB") + 3.456789).abs() < 1e-12);
        assert!((parse_leading_f64(b"0.987654") - 0.987654).abs() < 1e-12);
        assert_eq!(parse_leading_f64(b"no number"), 0.0);
        assert_eq!(parse_leading_i32(b"+003,+003,N"), 3);
        assert_eq!(parse_leading_i32(b"-005"), -5);
        assert_eq!(parse_leading_i32(b"abc"), 0);
    }

    #[test]
    fn formats_ape_values_like_legacy() {
        assert_eq!(format_ape_gain(-3.456789), "-3.456789");
        assert_eq!(format_ape_gain(2.456789), "+2.456789");
        assert_eq!(format_ape_gain(0.0), "+0.000000");
        assert_eq!(format_ape_gain(150.0), "+99.99999");
        assert_eq!(format_ape_peak(0.987654), "0.987654");
        assert_eq!(format_ape_peak(12.0), "9.999999");
        assert_eq!(format_ape_minmax(90, 140), "090,140");
        assert_eq!(format_ape_undo(3, 3, false), "+003,+003,N");
        assert_eq!(format_ape_undo(-5, -5, true), "-005,-005,W");
        assert_eq!(format_ape_undo(0, 0, false), "+000,+000,N");
    }

    #[test]
    fn updates_tag_fields_like_change_gain_and_tag() {
        let mut info = ReplayGainInfo {
            have_track_gain: true,
            track_gain: -3.0,
            have_track_peak: true,
            track_peak: 0.5,
            have_min_max: true,
            min_gain: 0,
            max_gain: 250,
            ..ReplayGainInfo::default()
        };
        info.apply_gain_change(4, 4, false);
        assert!((info.track_gain - (-9.02)).abs() < 1e-12);
        assert!((info.track_peak - 1.0).abs() < 1e-12);
        assert_eq!(info.min_gain, 0);
        assert_eq!(info.max_gain, 254);
        assert_eq!(info.undo_left, -4);
        assert_eq!(info.undo_right, -4);
        assert!(!info.undo_wrap);
    }
}
