//! Filtros K-weighting de ITU-R BS.1770 con coeficientes derivados para la
//! frecuencia de muestreo nativa.

use std::f64::consts::PI;

/// Biquad de segundo orden con coeficientes normalizados (`a0 = 1`).
#[derive(Debug, Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    /// Procesa una muestra con la forma directa II transpuesta.
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Filtro K-weighting de dos etapas (shelving + RLB high-pass).
#[derive(Debug, Clone, Copy)]
pub(crate) struct KWeighting {
    shelf: Biquad,
    highpass: Biquad,
}

impl KWeighting {
    /// Construye el filtro para la frecuencia de muestreo indicada.
    ///
    /// Los parámetros analógicos son los de ITU-R BS.1770; los coeficientes
    /// biquad se derivan con la transformada bilineal para cualquier frecuencia
    /// de muestreo nativa, sin remuestrear.
    pub(crate) fn new(sample_rate: u32) -> Self {
        let sample_rate = f64::from(sample_rate);

        // Etapa 1: shelving de agudos (+4 dB).
        let f0 = 1_681.974_450_955_533_f64;
        let gain_db = 3.999_843_853_973_347_f64;
        let q = 0.707_175_236_955_419_6_f64;
        let k = (PI * f0 / sample_rate).tan();
        let vh = 10.0_f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1.0 + k / q + k * k;
        let shelf = Biquad {
            b0: (vh + vb * k / q + k * k) / a0,
            b1: 2.0 * (k * k - vh) / a0,
            b2: (vh - vb * k / q + k * k) / a0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        };

        // Etapa 2: high-pass RLB (38 Hz).
        let f0 = 38.135_470_876_024_44_f64;
        let q = 0.500_327_037_323_877_3_f64;
        let k = (PI * f0 / sample_rate).tan();
        let a0 = 1.0 + k / q + k * k;
        let highpass = Biquad {
            b0: 1.0,
            b1: -2.0,
            b2: 1.0,
            a1: 2.0 * (k * k - 1.0) / a0,
            a2: (1.0 - k / q + k * k) / a0,
            z1: 0.0,
            z2: 0.0,
        };

        Self { shelf, highpass }
    }

    /// Procesa una muestra y devuelve la salida ponderada.
    pub(crate) fn process(&mut self, x: f64) -> f64 {
        let filtered = self.shelf.process(x);
        self.highpass.process(filtered)
    }
}

#[cfg(test)]
mod tests {
    use super::Biquad;

    #[test]
    fn biquad_impulse_is_stable_and_bounded() {
        let mut filter = Biquad {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: -0.5,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        };
        let mut y = filter.process(1.0);
        assert!(y.is_finite());
        let mut previous = y;
        for _ in 0..64 {
            y = filter.process(0.0);
            assert!(y.is_finite());
            assert!(y.abs() <= previous.abs() + 1e-12);
            previous = y;
        }
    }
}
