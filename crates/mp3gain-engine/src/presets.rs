//! Presets integrados e inmutables de análisis.
//!
//! Un preset fija solo el modo de análisis, el objetivo y el tipo de peak. Las
//! políticas de escritura (clipping, etiquetas, backup, timestamps y
//! confirmación) son opciones independientes.

use mp3gain_core::{AnalysisMode, Result, TargetLoudness};

use crate::workflow::TargetVolume;

/// Identificador de un preset integrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PresetId {
    /// ReplayGain clásico de MP3Gain con volumen objetivo de 89 dB.
    Classic,
    /// ReplayGain 2.0 estándar con −18 LUFS y true peak.
    ReplayGain2,
    /// EBU R128 para difusión con −23 LUFS y true peak.
    Broadcast,
    /// Objetivo de streaming con −14 LUFS y true peak.
    Streaming,
    /// Objetivo de podcast con −16 LUFS y true peak.
    Podcast,
}

impl PresetId {
    /// Todos los presets integrados en orden estable.
    pub const ALL: [Self; 5] = [
        Self::Classic,
        Self::ReplayGain2,
        Self::Broadcast,
        Self::Streaming,
        Self::Podcast,
    ];

    /// Identificador estable en minúsculas.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::ReplayGain2 => "replaygain2",
            Self::Broadcast => "broadcast",
            Self::Streaming => "streaming",
            Self::Podcast => "podcast",
        }
    }

    /// Interpreta un identificador de preset sin distinguir mayúsculas.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "classic" => Some(Self::Classic),
            "replaygain2" => Some(Self::ReplayGain2),
            "broadcast" => Some(Self::Broadcast),
            "streaming" => Some(Self::Streaming),
            "podcast" => Some(Self::Podcast),
            _ => None,
        }
    }

    /// Modo de análisis del preset.
    #[must_use]
    pub const fn analysis_mode(self) -> AnalysisMode {
        match self {
            Self::Classic => AnalysisMode::Classic,
            Self::ReplayGain2 | Self::Broadcast | Self::Streaming | Self::Podcast => {
                AnalysisMode::EbuR128
            }
        }
    }

    /// Volumen objetivo clásico en dB, si aplica.
    #[must_use]
    pub const fn target_volume_db(self) -> Option<f64> {
        match self {
            Self::Classic => Some(89.0),
            Self::ReplayGain2 | Self::Broadcast | Self::Streaming | Self::Podcast => None,
        }
    }

    /// Objetivo LUFS, si aplica.
    #[must_use]
    pub const fn target_loudness_lufs(self) -> Option<f64> {
        match self {
            Self::Classic => None,
            Self::ReplayGain2 => Some(-18.0),
            Self::Broadcast => Some(-23.0),
            Self::Streaming => Some(-14.0),
            Self::Podcast => Some(-16.0),
        }
    }

    /// `true` si el preset usa true peak.
    #[must_use]
    pub const fn uses_true_peak(self) -> bool {
        !matches!(self, Self::Classic)
    }

    /// Resuelve el preset a valores validados del motor.
    ///
    /// # Errors
    /// Devuelve [`mp3gain_core::Error::InvalidInput`] si algún objetivo
    /// interno dejara de ser válido.
    pub fn resolve(self) -> Result<Preset> {
        let target_volume = self.target_volume_db().map(TargetVolume::new).transpose()?;
        let target_loudness = self
            .target_loudness_lufs()
            .map(TargetLoudness::new)
            .transpose()?;
        Ok(Preset {
            id: self,
            analysis_mode: self.analysis_mode(),
            target_volume,
            target_loudness,
            uses_true_peak: self.uses_true_peak(),
        })
    }
}

/// Preset resuelto con valores validados del motor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preset {
    /// Identificador del preset.
    pub id: PresetId,
    /// Modo de análisis.
    pub analysis_mode: AnalysisMode,
    /// Volumen objetivo clásico, si aplica.
    pub target_volume: Option<TargetVolume>,
    /// Objetivo LUFS, si aplica.
    pub target_loudness: Option<TargetLoudness>,
    /// `true` si el preset usa true peak.
    pub uses_true_peak: bool,
}

#[cfg(test)]
mod tests {
    use super::PresetId;
    use mp3gain_core::AnalysisMode;

    #[test]
    fn parses_all_preset_names() {
        for id in PresetId::ALL {
            assert_eq!(PresetId::parse(id.as_str()), Some(id));
            assert_eq!(PresetId::parse(&id.as_str().to_uppercase()), Some(id));
        }
        assert_eq!(PresetId::parse("unknown"), None);
        assert_eq!(PresetId::parse(""), None);
    }

    #[test]
    fn resolves_classic_preset() {
        let preset = PresetId::Classic.resolve().expect("preset");
        assert_eq!(preset.analysis_mode, AnalysisMode::Classic);
        assert_eq!(preset.target_volume.expect("volume").db(), 89.0);
        assert!(preset.target_loudness.is_none());
        assert!(!preset.uses_true_peak);
    }

    #[test]
    fn resolves_modern_presets() {
        let cases = [
            (PresetId::ReplayGain2, -18.0),
            (PresetId::Broadcast, -23.0),
            (PresetId::Streaming, -14.0),
            (PresetId::Podcast, -16.0),
        ];
        for (id, expected_lufs) in cases {
            let preset = id.resolve().expect("preset");
            assert_eq!(preset.analysis_mode, AnalysisMode::EbuR128, "{id:?}");
            assert!(preset.target_volume.is_none(), "{id:?}");
            assert_eq!(
                preset.target_loudness.expect("loudness").lufs(),
                expected_lufs,
                "{id:?}"
            );
            assert!(preset.uses_true_peak, "{id:?}");
        }
    }
}
