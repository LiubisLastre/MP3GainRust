//! Estimación de true peak con sobremuestreo 4× y filtro polifásico.

use std::f64::consts::PI;

/// Número de fases del sobremuestreo.
const PHASES: usize = 4;
/// Taps por fase; 48 taps en total, coherente con BS.1770.
const TAPS: usize = 12;
/// Factor de la ventana Kaiser del filtro de interpolación.
const KAISER_BETA: f64 = 8.6;
/// Frecuencia de corte del prototipo en ciclos por muestra original: 1/4 de la
/// frecuencia de Nyquist original expresada en la tasa interpolada.
const CUTOFF: f64 = 0.25;

/// Estado de interpolación de un canal.
#[derive(Debug, Clone)]
struct ChannelState {
    history: [f64; TAPS],
    newest: usize,
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            history: [0.0; TAPS],
            newest: 0,
        }
    }
}

/// Medidor de true peak con sobremuestreo 4×.
#[derive(Debug, Clone)]
pub(crate) struct TruePeakMeter {
    phases: [[f64; TAPS]; PHASES],
    channels: Vec<ChannelState>,
    peak: f64,
}

impl TruePeakMeter {
    /// Crea un medidor para el número de canales indicado.
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            phases: design_phases(),
            channels: vec![ChannelState::default(); channels],
            peak: 0.0,
        }
    }

    /// Procesa una trama intercalada y actualiza el máximo absoluto.
    pub(crate) fn push_frame<T: Copy + Into<f64>>(&mut self, frame: &[T]) {
        let Self {
            phases,
            channels,
            peak,
        } = self;
        let phases = &*phases;
        let mut current_peak = *peak;
        for (channel_index, &sample) in frame.iter().enumerate() {
            let x: f64 = sample.into();
            let sample_magnitude = x.abs();
            if sample_magnitude > current_peak {
                current_peak = sample_magnitude;
            }
            let channel = &mut channels[channel_index];
            channel.newest = (channel.newest + 1) % TAPS;
            channel.history[channel.newest] = x;
            for phase in phases {
                let mut value = 0.0_f64;
                let mut index = channel.newest;
                for &tap in phase {
                    value += tap * channel.history[index];
                    index = if index == 0 { TAPS - 1 } else { index - 1 };
                }
                let magnitude = value.abs();
                if magnitude > current_peak {
                    current_peak = magnitude;
                }
            }
        }
        *peak = current_peak;
    }

    /// Vacía la cola del filtro para capturar los picos finales.
    pub(crate) fn flush(&mut self) {
        let zeros = vec![0.0_f64; self.channels.len()];
        for _ in 0..TAPS {
            self.push_frame(&zeros);
        }
    }

    /// Devuelve el true peak lineal acumulado.
    pub(crate) fn peak(&self) -> f64 {
        self.peak
    }
}

/// Diseña las cuatro fases del filtro interpolador con ventana Kaiser.
fn design_phases() -> [[f64; TAPS]; PHASES] {
    let total = PHASES * TAPS;
    let center = (total as f64 - 1.0) / 2.0;
    let mut prototype = [0.0_f64; PHASES * TAPS];
    for (index, value) in prototype.iter_mut().enumerate() {
        let x = index as f64 - center;
        let sinc = if x.abs() < 1e-12 {
            1.0
        } else {
            let argument = PI * CUTOFF * x;
            argument.sin() / argument
        };
        let window = kaiser(index, total - 1, KAISER_BETA);
        *value = CUTOFF * sinc * window;
    }

    let mut phases = [[0.0_f64; TAPS]; PHASES];
    for (phase_index, phase) in phases.iter_mut().enumerate() {
        let mut sum = 0.0_f64;
        for (tap_index, tap) in phase.iter_mut().enumerate() {
            *tap = prototype[phase_index + PHASES * tap_index];
            sum += *tap;
        }
        if sum.abs() > f64::EPSILON {
            for tap in phase.iter_mut() {
                *tap /= sum;
            }
        }
    }
    phases
}

/// Ventana Kaiser normalizada para un índice de `0..=last`.
fn kaiser(index: usize, last: usize, beta: f64) -> f64 {
    if last == 0 {
        return 1.0;
    }
    let ratio = 2.0 * index as f64 / last as f64 - 1.0;
    let argument = beta * (1.0 - ratio * ratio).max(0.0).sqrt();
    bessel_i0(argument) / bessel_i0(beta)
}

/// Función de Bessel modificada de primera especie de orden cero.
fn bessel_i0(x: f64) -> f64 {
    let half = x / 2.0;
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    for k in 1..=40 {
        let factor = half / k as f64;
        term *= factor * factor;
        sum += term;
        if term <= sum * 1e-16 {
            break;
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::{PHASES, TAPS, TruePeakMeter, design_phases};

    #[test]
    fn phases_have_unit_dc_gain() {
        let phases = design_phases();
        assert_eq!(phases.len(), PHASES);
        for phase in phases {
            let sum: f64 = phase.iter().sum();
            assert!((sum - 1.0).abs() < 1e-9);
            assert_eq!(phase.len(), TAPS);
        }
    }

    #[test]
    fn constant_signal_peak_is_bounded_near_dc() {
        let mut meter = TruePeakMeter::new(1);
        for _ in 0..64 {
            meter.push_frame(&[0.25_f64]);
        }
        assert!(meter.peak() >= 0.25);
        assert!(meter.peak() < 0.30, "peak={}", meter.peak());
    }
}
