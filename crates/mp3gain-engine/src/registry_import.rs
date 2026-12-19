//! Importación en solo lectura de ajustes de la GUI clásica de MP3Gain
//! almacenados en el registro de Windows.
//!
//! La GUI clásica (VB6) guarda sus preferencias con `SaveSetting` bajo
//! `HKCU\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp`. Este
//! módulo es puro y multiplataforma: recibe una instantánea textual de esos
//! valores y produce filas de vista previa con la equivalencia segura
//! propuesta. La lectura real del registro vive en la GUI y solo se compila en
//! Windows; aquí nunca se escribe nada ni se toca audio.

use std::collections::BTreeMap;

use crate::workflow::{MAX_TARGET_VOLUME_DB, MIN_TARGET_VOLUME_DB, TargetVolume};

/// Ruta legible de la clave de ajustes de la GUI clásica.
pub const LEGACY_REGISTRY_PATH: &str =
    r"HKEY_CURRENT_USER\Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp";

/// Subclave relativa a `HKEY_CURRENT_USER` que usa el lector de Windows.
pub const LEGACY_REGISTRY_SUBKEY: &str =
    r"Software\VB and VBA Program Settings\MP3GainAnalysis\StartUp";

/// Ancho mínimo admitido para la ventana principal (píxeles lógicos).
pub const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Ancho máximo admitido para la ventana principal (píxeles lógicos).
pub const MAX_WINDOW_WIDTH: f32 = 7680.0;
/// Alto mínimo admitido para la ventana principal (píxeles lógicos).
pub const MIN_WINDOW_HEIGHT: f32 = 480.0;
/// Alto máximo admitido para la ventana principal (píxeles lógicos).
pub const MAX_WINDOW_HEIGHT: f32 = 4320.0;

/// VB6 expresa `FormWidth`/`FormHeight` en twips (1440 por pulgada); a
/// 96 ppp equivalen a 15 twips por píxel lógico.
const TWIPS_PER_PIXEL: f64 = 15.0;

/// Instantánea de los valores textuales de la clave legada.
///
/// La clave del registro es un mapa de nombre de valor a cadena; el orden
/// alfabético de [`BTreeMap`] hace determinista la vista previa.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistrySnapshot {
    /// Valores leídos del registro (`nombre` → `valor` textual).
    pub values: BTreeMap<String, String>,
}

impl RegistrySnapshot {
    /// Crea una instantánea a partir del mapa de valores.
    #[must_use]
    pub fn new(values: BTreeMap<String, String>) -> Self {
        Self { values }
    }
}

/// Idioma reconocido a partir de `LanguageFile`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryLanguage {
    /// Inglés.
    En,
    /// Español.
    Es,
}

/// Ajuste moderno propuesto para una clave legada.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RegistryProposal {
    /// `NormalTarget` → `target_volume_db` validado y redondeado a 0,1 dB.
    TargetVolumeDb(f64),
    /// `PreserveFileDate` → `preserve_timestamps`.
    PreserveTimestamps(bool),
    /// `NoLayerCheck` → `reckless`.
    Reckless(bool),
    /// `LanguageFile` → `language` cuando el nombre identifica inglés o español.
    Language(RegistryLanguage),
    /// Rutas de log no vacías → `logs_enabled = true`.
    LogsEnabled(bool),
    /// `FormWidth` → `window.width` (convertido de twips y recortado).
    WindowWidth(f32),
    /// `FormHeight` → `window.height` (convertido de twips y recortado).
    WindowHeight(f32),
}

/// Estado de una fila de la vista previa de importación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryImportStatus {
    /// La clave tiene una equivalencia segura y un valor válido.
    Importable,
    /// La clave no tiene equivalencia segura (conocida o desconocida).
    Unsupported,
    /// La clave tiene equivalencia, pero el valor está vacío o es inválido.
    Ignored,
}

/// Fila de vista previa clave legada → ajuste propuesto.
#[derive(Debug, Clone, PartialEq)]
pub struct RegistryImportRow {
    /// Nombre de la clave legada (por ejemplo `NormalTarget`).
    pub key: String,
    /// Valor actual leído del registro.
    pub legacy_value: String,
    /// Estado calculado de la fila.
    pub status: RegistryImportStatus,
    /// Ajuste moderno propuesto, solo si el estado es [`RegistryImportStatus::Importable`].
    pub proposal: Option<RegistryProposal>,
}

/// Convierte una instantánea del registro legado en filas de vista previa.
///
/// Las filas se devuelven en orden alfabético de clave y conservan todas las
/// entradas de la instantánea, incluidas las claves desconocidas.
#[must_use]
pub fn map_registry_snapshot(snapshot: &RegistrySnapshot) -> Vec<RegistryImportRow> {
    snapshot
        .values
        .iter()
        .map(|(key, value)| map_registry_value(key, value))
        .collect()
}

fn map_registry_value(key: &str, value: &str) -> RegistryImportRow {
    let (status, proposal) = classify(key, value);
    RegistryImportRow {
        key: key.to_string(),
        legacy_value: value.to_string(),
        status,
        proposal,
    }
}

fn classify(key: &str, value: &str) -> (RegistryImportStatus, Option<RegistryProposal>) {
    let proposal = match key {
        "NormalTarget" => map_normal_target(value),
        "PreserveFileDate" => parse_legacy_bool(value).map(RegistryProposal::PreserveTimestamps),
        "NoLayerCheck" => parse_legacy_bool(value).map(RegistryProposal::Reckless),
        "LanguageFile" => map_language_file(value),
        "ErrLog" | "ChangeLog" | "AnalysisLog" => map_log_path(value),
        "FormWidth" => map_window_size(value, MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH)
            .map(RegistryProposal::WindowWidth),
        "FormHeight" => map_window_size(value, MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT)
            .map(RegistryProposal::WindowHeight),
        _ => return (RegistryImportStatus::Unsupported, None),
    };
    match proposal {
        Some(proposal) => (RegistryImportStatus::Importable, Some(proposal)),
        None => {
            let status = if key == "LanguageFile" && !value.trim().is_empty() {
                RegistryImportStatus::Unsupported
            } else {
                RegistryImportStatus::Ignored
            };
            (status, None)
        }
    }
}

fn map_normal_target(value: &str) -> Option<RegistryProposal> {
    let raw = parse_legacy_number(value)?;
    let clamped = raw.clamp(MIN_TARGET_VOLUME_DB, MAX_TARGET_VOLUME_DB);
    let target = TargetVolume::new(clamped).ok()?;
    Some(RegistryProposal::TargetVolumeDb(target.db()))
}

fn map_language_file(value: &str) -> Option<RegistryProposal> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let file = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let lower = file.to_lowercase();
    let stem = lower.split('.').next().unwrap_or(lower.as_str()).trim();
    let compact: String = stem
        .chars()
        .filter(|character| !matches!(character, ' ' | '_' | '-'))
        .collect();
    if stem == "en"
        || stem.starts_with("en-")
        || stem.starts_with("en_")
        || compact.starts_with("english")
    {
        Some(RegistryProposal::Language(RegistryLanguage::En))
    } else if stem == "es"
        || stem.starts_with("es-")
        || stem.starts_with("es_")
        || compact.starts_with("espanol")
        || compact.starts_with("español")
        || compact.starts_with("spanish")
    {
        Some(RegistryProposal::Language(RegistryLanguage::Es))
    } else {
        None
    }
}

fn map_log_path(value: &str) -> Option<RegistryProposal> {
    (!value.trim().is_empty()).then_some(RegistryProposal::LogsEnabled(true))
}

fn map_window_size(value: &str, min: f32, max: f32) -> Option<f32> {
    let raw = parse_legacy_number(value)?;
    if raw <= 0.0 {
        return None;
    }
    let pixels = (raw / TWIPS_PER_PIXEL).clamp(f64::from(min), f64::from(max));
    Some(pixels.round() as f32)
}

fn parse_legacy_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "-1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn parse_legacy_number(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed.replace(',', ".");
    let parsed = normalized.parse::<f64>().ok()?;
    parsed.is_finite().then_some(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(pairs: &[(&str, &str)]) -> RegistrySnapshot {
        let values = pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        RegistrySnapshot::new(values)
    }

    fn row<'a>(rows: &'a [RegistryImportRow], key: &str) -> &'a RegistryImportRow {
        rows.iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("falta la fila {key}"))
    }

    #[test]
    fn maps_safe_equivalences_and_validates_values() {
        let rows = map_registry_snapshot(&snapshot(&[
            ("NormalTarget", "92,5"),
            ("AddSubFolders", "False"),
            ("PreserveFileDate", "True"),
            ("NoLayerCheck", "-1"),
        ]));
        assert_eq!(
            row(&rows, "NormalTarget").proposal,
            Some(RegistryProposal::TargetVolumeDb(92.5))
        );
        assert_eq!(
            row(&rows, "NormalTarget").status,
            RegistryImportStatus::Importable
        );
        assert_eq!(
            row(&rows, "AddSubFolders").status,
            RegistryImportStatus::Unsupported
        );
        assert_eq!(row(&rows, "AddSubFolders").proposal, None);
        assert_eq!(
            row(&rows, "PreserveFileDate").proposal,
            Some(RegistryProposal::PreserveTimestamps(true))
        );
        assert_eq!(
            row(&rows, "NoLayerCheck").proposal,
            Some(RegistryProposal::Reckless(true))
        );

        let clamped = map_registry_snapshot(&snapshot(&[("NormalTarget", "120")]));
        assert_eq!(
            row(&clamped, "NormalTarget").proposal,
            Some(RegistryProposal::TargetVolumeDb(MAX_TARGET_VOLUME_DB))
        );

        let low = map_registry_snapshot(&snapshot(&[("NormalTarget", "40")]));
        assert_eq!(
            row(&low, "NormalTarget").proposal,
            Some(RegistryProposal::TargetVolumeDb(MIN_TARGET_VOLUME_DB))
        );

        let invalid = map_registry_snapshot(&snapshot(&[
            ("NormalTarget", "abc"),
            ("PreserveFileDate", ""),
            ("NoLayerCheck", "2"),
        ]));
        for key in ["NormalTarget", "PreserveFileDate", "NoLayerCheck"] {
            assert_eq!(row(&invalid, key).status, RegistryImportStatus::Ignored);
            assert_eq!(row(&invalid, key).proposal, None);
        }
    }

    #[test]
    fn recognizes_english_and_spanish_language_files_only() {
        let rows = map_registry_snapshot(&snapshot(&[(
            "LanguageFile",
            r"C:\Program Files\MP3Gain\EnglishUS.mp3gain.ini",
        )]));
        assert_eq!(
            row(&rows, "LanguageFile").proposal,
            Some(RegistryProposal::Language(RegistryLanguage::En))
        );

        let rows = map_registry_snapshot(&snapshot(&[(
            "LanguageFile",
            r".\Traducciones\Español.mp3gain.ini",
        )]));
        assert_eq!(
            row(&rows, "LanguageFile").proposal,
            Some(RegistryProposal::Language(RegistryLanguage::Es))
        );

        let rows = map_registry_snapshot(&snapshot(&[("LanguageFile", "es-MX.mp3gain.ini")]));
        assert_eq!(
            row(&rows, "LanguageFile").proposal,
            Some(RegistryProposal::Language(RegistryLanguage::Es))
        );

        let rows = map_registry_snapshot(&snapshot(&[("LanguageFile", "Deutsch.mp3gain.ini")]));
        assert_eq!(
            row(&rows, "LanguageFile").status,
            RegistryImportStatus::Unsupported
        );
        assert_eq!(row(&rows, "LanguageFile").proposal, None);

        let rows = map_registry_snapshot(&snapshot(&[("LanguageFile", "  ")]));
        assert_eq!(
            row(&rows, "LanguageFile").status,
            RegistryImportStatus::Ignored
        );
        assert_eq!(row(&rows, "LanguageFile").proposal, None);
    }

    #[test]
    fn non_empty_log_paths_enable_logs_and_empty_ones_are_ignored() {
        let rows = map_registry_snapshot(&snapshot(&[
            ("ErrLog", r"C:\MP3Gain\MP3GainErrors.log"),
            ("ChangeLog", "   "),
            ("AnalysisLog", "analysis.log"),
        ]));
        assert_eq!(
            row(&rows, "ErrLog").proposal,
            Some(RegistryProposal::LogsEnabled(true))
        );
        assert_eq!(
            row(&rows, "ChangeLog").status,
            RegistryImportStatus::Ignored
        );
        assert_eq!(row(&rows, "ChangeLog").proposal, None);
        assert_eq!(
            row(&rows, "AnalysisLog").proposal,
            Some(RegistryProposal::LogsEnabled(true))
        );
    }

    #[test]
    fn converts_twips_and_clamps_window_size() {
        let rows = map_registry_snapshot(&snapshot(&[
            ("FormWidth", "14250"),
            ("FormHeight", "12000"),
        ]));
        assert_eq!(
            row(&rows, "FormWidth").proposal,
            Some(RegistryProposal::WindowWidth(950.0))
        );
        assert_eq!(
            row(&rows, "FormHeight").proposal,
            Some(RegistryProposal::WindowHeight(800.0))
        );

        let small = map_registry_snapshot(&snapshot(&[("FormWidth", "10")]));
        assert_eq!(
            row(&small, "FormWidth").proposal,
            Some(RegistryProposal::WindowWidth(MIN_WINDOW_WIDTH))
        );
        let huge = map_registry_snapshot(&snapshot(&[("FormHeight", "9999999")]));
        assert_eq!(
            row(&huge, "FormHeight").proposal,
            Some(RegistryProposal::WindowHeight(MAX_WINDOW_HEIGHT))
        );
        let invalid =
            map_registry_snapshot(&snapshot(&[("FormWidth", "abc"), ("FormHeight", "-1")]));
        assert_eq!(
            row(&invalid, "FormWidth").status,
            RegistryImportStatus::Ignored
        );
        assert_eq!(
            row(&invalid, "FormHeight").status,
            RegistryImportStatus::Ignored
        );
    }

    #[test]
    fn shows_unsupported_known_and_unknown_keys_in_sorted_order() {
        let rows = map_registry_snapshot(&snapshot(&[
            ("AlwaysOnTop", "True"),
            ("UnknownValue", "x"),
            ("NormalTarget", "89.0"),
            ("Column01", "1200"),
        ]));
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["AlwaysOnTop", "Column01", "NormalTarget", "UnknownValue"]
        );
        assert_eq!(
            row(&rows, "AlwaysOnTop").status,
            RegistryImportStatus::Unsupported
        );
        assert_eq!(
            row(&rows, "Column01").status,
            RegistryImportStatus::Unsupported
        );
        assert_eq!(
            row(&rows, "UnknownValue").status,
            RegistryImportStatus::Unsupported
        );
        assert_eq!(
            row(&rows, "NormalTarget").status,
            RegistryImportStatus::Importable
        );
        assert_eq!(row(&rows, "Column01").legacy_value, "1200");
    }
}
