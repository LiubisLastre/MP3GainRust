//! Modelos de dominio compartidos por las fases de análisis y edición.

use crate::{Error, Result};

/// Versión del flujo MPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MpegVersion {
    /// MPEG 1.
    Mpeg1,
    /// MPEG 2.
    Mpeg2,
    /// MPEG 2.5.
    Mpeg2_5,
}

impl MpegVersion {
    /// Número de muestras PCM por canal que produce un frame Layer III.
    #[must_use]
    pub const fn samples_per_frame(self) -> usize {
        match self {
            Self::Mpeg1 => 1152,
            Self::Mpeg2 | Self::Mpeg2_5 => 576,
        }
    }

    /// `true` si la versión usa la side info de MPEG 1 (más grande).
    #[must_use]
    pub const fn is_mpeg1(self) -> bool {
        matches!(self, Self::Mpeg1)
    }
}

/// Modo de canal declarado en la cabecera de un frame Layer III.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelMode {
    /// Estéreo independiente.
    Stereo,
    /// Joint stereo.
    JointStereo,
    /// Canal dual (dos canales independientes).
    DualChannel,
    /// Mono.
    Mono,
}

impl ChannelMode {
    /// Número de canales de audio del frame.
    #[must_use]
    pub const fn channels(self) -> u8 {
        match self {
            Self::Mono => 1,
            Self::Stereo | Self::JointStereo | Self::DualChannel => 2,
        }
    }

    /// `true` si el modo admite ganancia distinta por canal (`-l`).
    #[must_use]
    pub const fn allows_single_channel_gain(self) -> bool {
        matches!(self, Self::Stereo | Self::DualChannel)
    }
}

/// Cambio de ganancia expresado en pasos de `global_gain`.
///
/// Un paso equivale a `5 * log10(2)` dB (aproximadamente 1,505 dB).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GainChange {
    /// Pasos a aplicar al canal izquierdo (o al canal único en mono).
    pub left: i32,
    /// Pasos a aplicar al canal derecho.
    pub right: i32,
}

impl GainChange {
    /// Construye un cambio de ganancia con valores para ambos canales.
    #[must_use]
    pub const fn new(left: i32, right: i32) -> Self {
        Self { left, right }
    }

    /// Construye un cambio uniforme para ambos canales.
    #[must_use]
    pub const fn uniform(steps: i32) -> Self {
        Self {
            left: steps,
            right: steps,
        }
    }

    /// `true` si no hay ningún cambio que aplicar.
    #[must_use]
    pub const fn is_noop(self) -> bool {
        self.left == 0 && self.right == 0
    }

    /// `true` si los canales reciben cambios distintos.
    #[must_use]
    pub const fn is_single_channel(self) -> bool {
        self.left != self.right
    }
}

/// Modo de análisis ReplayGain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AnalysisMode {
    /// ReplayGain clásico de MP3Gain (referencia 89 dB, peak de muestra).
    #[default]
    Classic,
    /// EBU R128 / ReplayGain 2.0 (referencia −18 LUFS, true peak).
    EbuR128,
}

impl AnalysisMode {
    /// Identificador estable en minúsculas usado en JSON, CSV y diagnósticos.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::EbuR128 => "r128",
        }
    }

    /// Interpreta un identificador de modo de análisis.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "classic" => Some(Self::Classic),
            "r128" => Some(Self::EbuR128),
            _ => None,
        }
    }

    /// Referencia en dB de las etiquetas de ganancia del modo.
    #[must_use]
    pub const fn reference_db(self) -> f64 {
        match self {
            Self::Classic => 89.0,
            Self::EbuR128 => -18.0,
        }
    }

    /// `true` si el modo usa true peak en lugar del peak de muestra.
    #[must_use]
    pub const fn uses_true_peak(self) -> bool {
        matches!(self, Self::EbuR128)
    }
}

/// Volumen objetivo en LUFS para el modo EBU R128 / ReplayGain 2.0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetLoudness(f64);

impl TargetLoudness {
    /// Objetivo por defecto en LUFS (referencia ReplayGain 2.0).
    pub const DEFAULT_LUFS: f64 = -18.0;
    /// Límite inferior admitido en LUFS.
    pub const MIN_LUFS: f64 = -30.0;
    /// Límite superior admitido en LUFS.
    pub const MAX_LUFS: f64 = -5.0;

    /// Crea un objetivo LUFS validando rango y redondeando a 0,1 LUFS.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el valor no es finito o queda fuera
    /// de `-30.0..=-5.0` LUFS.
    pub fn new(lufs: f64) -> Result<Self> {
        if !lufs.is_finite() {
            return Err(Error::InvalidInput(
                "el objetivo LUFS no es finito".to_string(),
            ));
        }
        if !(Self::MIN_LUFS..=Self::MAX_LUFS).contains(&lufs) {
            return Err(Error::InvalidInput(format!(
                "el objetivo {lufs} LUFS está fuera del rango {}–{} LUFS",
                Self::MIN_LUFS,
                Self::MAX_LUFS
            )));
        }
        let rounded = (lufs * 10.0).round() / 10.0;
        Ok(Self(rounded))
    }

    /// Devuelve el objetivo en LUFS.
    #[must_use]
    pub const fn lufs(self) -> f64 {
        self.0
    }

    /// Offset en dB respecto a la referencia ReplayGain 2.0 de −18 LUFS.
    #[must_use]
    pub fn offset_db(self) -> f64 {
        self.0 - Self::DEFAULT_LUFS
    }
}

impl Default for TargetLoudness {
    fn default() -> Self {
        Self(Self::DEFAULT_LUFS)
    }
}

/// Métricas de loudness y peak de una pista o de un álbum en modo R128.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoudnessMetrics {
    /// Loudness integrado en LUFS, o `None` si no es calculable.
    pub integrated_lufs: Option<f64>,
    /// Loudness Range en LU, o `None` si no es calculable.
    pub loudness_range_lu: Option<f64>,
    /// Peak de muestra normalizado (`-1.0..=1.0` o superior si hay overs).
    pub sample_peak: f64,
    /// True peak lineal estimado con sobremuestreo 4×.
    pub true_peak: f64,
    /// True peak en dBTP, o `None` si la señal es silenciosa.
    pub true_peak_db: Option<f64>,
}

/// Opciones de análisis de una pista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AnalysisOptions {
    /// Si es `true`, solo se calcula la amplitud máxima y los límites de ganancia (`-x`).
    pub max_amplitude_only: bool,
}

/// Formato de audio de alto nivel soportado por el motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioFormat {
    /// MPEG Layer III en un flujo MP3.
    Mp3,
    /// AAC-LC en contenedor MP4/M4A/M4V.
    Aac,
}

impl AudioFormat {
    /// Identificador estable en minúsculas usado en JSON, CSV y diagnósticos.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Aac => "aac",
        }
    }
}

/// Códec concreto detectado dentro de un formato.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    /// MPEG Layer III (MP3).
    MpegLayer3,
    /// AAC Low Complexity (AAC-LC).
    AacLc,
}

impl AudioCodec {
    /// Identificador estable en minúsculas usado en JSON y diagnósticos.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MpegLayer3 => "mpeg-layer3",
            Self::AacLc => "aac-lc",
        }
    }
}

/// Layout de canales del PCM que entrega un backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelLayout {
    /// Un solo canal (mono).
    Mono,
    /// Dos canales (izquierdo y derecho).
    Stereo,
    /// Seis canales en orden de PCM `c, l, r, bl, br, lfe`, el orden heredado
    /// de AACGain/FAAD2.
    FivePointOne,
    /// Otro layout con el número de canales indicado.
    Other(u8),
}

const MONO_WEIGHTS: [f64; 1] = [1.0];
const STEREO_WEIGHTS: [f64; 2] = [1.0, 1.0];
const FIVE_POINT_ONE_WEIGHTS: [f64; 6] = [
    1.0,
    1.0,
    1.0,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    0.0,
];

impl ChannelLayout {
    /// Construye el layout a partir del número de canales reales del track.
    #[must_use]
    pub const fn from_channels(channels: u8) -> Self {
        match channels {
            1 => Self::Mono,
            2 => Self::Stereo,
            6 => Self::FivePointOne,
            other => Self::Other(other),
        }
    }

    /// Número de canales del layout.
    #[must_use]
    pub const fn channels(self) -> u8 {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
            Self::FivePointOne => 6,
            Self::Other(channels) => channels,
        }
    }

    /// Devuelve los pesos BS.1770 para loudness en el orden del PCM, o `None`
    /// si el layout no está soportado.
    ///
    /// Pesos: L/R/C = 1,0, Ls/Rs = 1,41 y LFE = 0,0. En `FivePointOne` el orden
    /// del PCM es `c, l, r, bl, br, lfe`.
    #[must_use]
    pub fn bs1770_weights(self) -> Option<&'static [f64]> {
        match self {
            Self::Mono => Some(&MONO_WEIGHTS),
            Self::Stereo => Some(&STEREO_WEIGHTS),
            Self::FivePointOne => Some(&FIVE_POINT_ONE_WEIGHTS),
            Self::Other(_) => None,
        }
    }
}

/// Información neutral del flujo de audio detectado en un archivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamInfo {
    /// Formato de alto nivel.
    pub format: AudioFormat,
    /// Códec concreto.
    pub codec: AudioCodec,
    /// Frecuencia de muestreo en Hz.
    pub sample_rate: u32,
    /// Canales reales del audio según el contenedor o la cabecera.
    pub channels: u8,
    /// Layout de canales del track real.
    pub channel_layout: ChannelLayout,
    /// Canales del PCM que entrega el backend. En AAC mono puede ser 2 por el
    /// upmix implícito de FAAD2, replicando el comportamiento de AACGain.
    pub decode_channels: u8,
    /// Número de muestras o frames de audio si el backend lo conoce.
    pub sample_count: Option<u64>,
}

/// Opciones de edición de ganancia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditOptions {
    /// Si es `true`, la ganancia envuelve módulo 256 en lugar de saturar (`-w`).
    pub wrap: bool,
    /// Si es `true`, se preserva la fecha de modificación del archivo.
    pub preserve_timestamps: bool,
}

/// Resultado del análisis ReplayGain de una pista.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackAnalysis {
    /// Ganancia recomendada en dB relativa a la referencia del modo.
    pub gain_db: f64,
    /// Ganancia recomendada en pasos de `global_gain`.
    pub gain_steps: i32,
    /// Amplitud máxima en escala PCM de 16 bits (equivalente a `maxsample`).
    pub max_amplitude: f64,
    /// Valor máximo de `global_gain` observado.
    pub max_global_gain: u8,
    /// Valor mínimo de `global_gain` observado.
    pub min_global_gain: u8,
    /// Información del flujo detectado cuando el backend la conoce.
    pub stream: Option<StreamInfo>,
    /// Métricas EBU R128 / true peak, presentes solo en modo `EbuR128`.
    pub loudness: Option<LoudnessMetrics>,
}

/// Resultado del análisis de solo amplitud máxima (`-x`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakAnalysis {
    /// Amplitud máxima en escala PCM de 16 bits (equivalente a `maxsample`).
    pub max_amplitude: f64,
    /// Valor máximo de `global_gain` observado.
    pub max_global_gain: u8,
    /// Valor mínimo de `global_gain` observado.
    pub min_global_gain: u8,
}

/// Resultado del análisis ReplayGain de un álbum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlbumAnalysis {
    /// Ganancia recomendada en dB relativa a la referencia del modo.
    pub gain_db: f64,
    /// Ganancia recomendada en pasos de `global_gain`.
    pub gain_steps: i32,
    /// Peak normalizado máximo del álbum (0.0..1.0, escala `maxsample / 32768`).
    pub max_peak: f64,
    /// Valor máximo de `global_gain` observado en el álbum.
    pub max_global_gain: u8,
    /// Valor mínimo de `global_gain` observado en el álbum.
    pub min_global_gain: u8,
    /// Métricas EBU R128 / true peak, presentes solo en modo `EbuR128`.
    pub loudness: Option<LoudnessMetrics>,
}

/// Opciones del parser de MP3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParseOptions {
    /// Si es `true`, no se aborta al encontrar capas MPEG I/II; se buscan frames Layer III.
    pub reckless: bool,
}

#[cfg(test)]
mod tests {
    use super::ChannelLayout;

    #[test]
    fn channel_layout_maps_channel_counts() {
        assert_eq!(ChannelLayout::from_channels(1), ChannelLayout::Mono);
        assert_eq!(ChannelLayout::from_channels(2), ChannelLayout::Stereo);
        assert_eq!(ChannelLayout::from_channels(6), ChannelLayout::FivePointOne);
        assert_eq!(ChannelLayout::from_channels(4), ChannelLayout::Other(4));
        assert_eq!(ChannelLayout::Mono.channels(), 1);
        assert_eq!(ChannelLayout::Stereo.channels(), 2);
        assert_eq!(ChannelLayout::FivePointOne.channels(), 6);
        assert_eq!(ChannelLayout::Other(4).channels(), 4);
    }

    #[test]
    fn bs1770_weights_match_standard() {
        assert_eq!(ChannelLayout::Mono.bs1770_weights(), Some(&[1.0][..]));
        assert_eq!(
            ChannelLayout::Stereo.bs1770_weights(),
            Some(&[1.0, 1.0][..])
        );
        let weights = ChannelLayout::FivePointOne
            .bs1770_weights()
            .expect("weights");
        assert_eq!(weights.len(), 6);
        assert_eq!(&weights[..3], &[1.0, 1.0, 1.0]);
        assert!((weights[3] - std::f64::consts::SQRT_2).abs() < 1e-12);
        assert!((weights[4] - std::f64::consts::SQRT_2).abs() < 1e-12);
        assert_eq!(weights[5], 0.0);
        assert!(ChannelLayout::Other(4).bs1770_weights().is_none());
    }
}
