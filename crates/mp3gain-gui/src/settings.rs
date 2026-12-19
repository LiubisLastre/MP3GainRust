//! Preferencias persistentes de la GUI en JSON versionado.
//!
//! El archivo se guarda en el directorio de configuración del sistema con
//! escritura atómica. Las claves desconocidas se ignoran y un archivo ausente,
//! corrupto o con una versión no soportada hace que se usen los valores por
//! defecto sin bloquear el arranque.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use mp3gain_core::{AnalysisMode, Error, Result};
use mp3gain_engine::default_jobs;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Versión actual del esquema de preferencias.
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Volumen objetivo por defecto en dB (estándar ReplayGain clásico).
pub const DEFAULT_TARGET_VOLUME_DB: f64 = 89.0;
/// Límite inferior del volumen objetivo en dB.
pub const MIN_TARGET_VOLUME_DB: f64 = 75.0;
/// Límite superior del volumen objetivo en dB.
pub const MAX_TARGET_VOLUME_DB: f64 = 105.0;
/// Sonoridad objetivo por defecto en LUFS (referencia ReplayGain 2.0).
pub const DEFAULT_TARGET_LUFS: f64 = -18.0;
/// Límite inferior de la sonoridad objetivo en LUFS.
pub const MIN_TARGET_LUFS: f64 = -30.0;
/// Límite superior de la sonoridad objetivo en LUFS.
pub const MAX_TARGET_LUFS: f64 = -5.0;

/// Modo de análisis preferido de la GUI.
///
/// Campo aditivo del esquema v1: si falta en un JSON antiguo se usa `classic`,
/// y cualquier valor desconocido cae también a `classic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalysisModeSetting {
    /// ReplayGain clásico de MP3Gain.
    #[default]
    Classic,
    /// EBU R128 / ReplayGain 2.0 con true peak.
    EbuR128,
}

impl AnalysisModeSetting {
    /// Convierte el ajuste al modo de análisis del núcleo.
    #[must_use]
    pub const fn to_mode(self) -> AnalysisMode {
        match self {
            Self::Classic => AnalysisMode::Classic,
            Self::EbuR128 => AnalysisMode::EbuR128,
        }
    }

    /// Convierte un modo del núcleo al ajuste persistido.
    #[must_use]
    pub const fn from_mode(mode: AnalysisMode) -> Self {
        match mode {
            AnalysisMode::Classic => Self::Classic,
            AnalysisMode::EbuR128 => Self::EbuR128,
        }
    }

    /// Identificador estable en minúsculas.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::EbuR128 => "r128",
        }
    }
}

impl Serialize for AnalysisModeSetting {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AnalysisModeSetting {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(AnalysisMode::parse(&value).map_or(Self::Classic, Self::from_mode))
    }
}

/// Tema visual preferido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Seguir el tema del sistema operativo.
    #[default]
    System,
    /// Tema claro.
    Light,
    /// Tema oscuro.
    Dark,
}

/// Idioma preferido de la interfaz.
///
/// Acepta `system`, los códigos embebidos `en`/`es` y códigos de catálogos
/// externos expuestos por `mp3gain-i18n`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LanguageChoice {
    /// Seguir el locale del sistema.
    #[default]
    System,
    /// Inglés.
    En,
    /// Español.
    Es,
    /// Código de catálogo externo normalizado (por ejemplo `fr`).
    Other(String),
}

impl LanguageChoice {
    /// Construye una preferencia a partir de un código de catálogo.
    #[must_use]
    pub fn from_code(code: &str) -> Self {
        let normalized = code.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "" | "system" => Self::System,
            "en" => Self::En,
            "es" => Self::Es,
            _ => Self::Other(normalized),
        }
    }

    /// Código de catálogo asociado, si no es `system`.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::System => None,
            Self::En => Some("en"),
            Self::Es => Some("es"),
            Self::Other(code) => Some(code),
        }
    }
}

impl Serialize for LanguageChoice {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.code().unwrap_or("system"))
    }
}

impl<'de> Deserialize<'de> for LanguageChoice {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        let normalized = raw.trim().to_ascii_lowercase();
        if matches!(normalized.as_str(), "system" | "en" | "es") {
            return Ok(Self::from_code(&normalized));
        }
        let bytes = normalized.as_bytes();
        let valid = (2..=16).contains(&normalized.len())
            && bytes.first().is_some_and(u8::is_ascii_lowercase)
            && bytes.iter().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            });
        if valid {
            Ok(Self::Other(normalized))
        } else {
            Err(<D::Error as serde::de::Error>::custom(format!(
                "código de idioma inválido: {raw}"
            )))
        }
    }
}

/// Política predeterminada ante riesgo de clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClipPolicySetting {
    /// Preguntar al usuario en el diálogo de previsualización.
    #[default]
    Ask,
    /// Recortar la ganancia al máximo sin clipping.
    Clamp,
    /// Omitir los archivos que producirían clipping.
    Skip,
    /// Permitir el clipping.
    Allow,
}

/// Formato de etiqueta usado al aplicar ganancia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TagFormatSetting {
    /// Respetar el formato existente y caer a APE.
    #[default]
    Auto,
    /// Escribir APE.
    Ape,
    /// Escribir ID3v2.
    Id3v2,
    /// No leer ni escribir etiquetas.
    None,
}

/// Geometría persistida de la ventana principal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowSettings {
    /// Ancho en píxeles lógicos.
    pub width: f32,
    /// Alto en píxeles lógicos.
    pub height: f32,
    /// Posición horizontal recordada, si existe.
    pub x: Option<f32>,
    /// Posición vertical recordada, si existe.
    pub y: Option<f32>,
    /// Si la ventana estaba maximizada.
    pub maximized: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            width: 1200.0,
            height: 800.0,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

impl WindowSettings {
    fn normalize(&mut self) {
        self.width = clamp_finite(self.width, 640.0, 7680.0, 1200.0);
        self.height = clamp_finite(self.height, 480.0, 4320.0, 800.0);
        self.x = self.x.filter(|value| value.is_finite());
        self.y = self.y.filter(|value| value.is_finite());
    }
}

/// Preferencias completas de la GUI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Versión del esquema del archivo.
    pub schema_version: u32,
    /// Tema visual.
    pub theme: ThemeChoice,
    /// Idioma de la interfaz.
    pub language: LanguageChoice,
    /// Volumen objetivo en dB (75.0–105.0 con resolución de 0.1).
    pub target_volume_db: f64,
    /// Modo de análisis activo (`classic` o `r128`). Aditivo del esquema v1.
    pub analysis_mode: AnalysisModeSetting,
    /// Sonoridad objetivo en LUFS (-30.0 a -5.0 con resolución de 0.1).
    pub target_lufs: f64,
    /// Número máximo de trabajos de análisis en paralelo.
    ///
    /// La GUI aplica el rango efectivo 1–N según los procesadores lógicos
    /// detectados; el valor por defecto es el máximo recomendado.
    pub jobs: usize,
    /// Política predeterminada de clipping.
    pub clip_policy: ClipPolicySetting,
    /// Formato de etiqueta al aplicar ganancia.
    pub tag_format: TagFormatSetting,
    /// Si se crea una copia de seguridad antes de escribir.
    pub backup: bool,
    /// Si se crea una copia de seguridad automática antes de escribir AAC.
    ///
    /// Campo aditivo del esquema v1: si falta en un JSON antiguo se usa `true`
    /// para proteger el undo AAC, que no es bit a bit idéntico.
    #[serde(default = "default_backup_aac")]
    pub backup_aac: bool,
    /// Si se preservan las fechas del archivo.
    pub preserve_timestamps: bool,
    /// Si se permite el wrap de `global_gain` (avanzado, solo MP3).
    pub wrap: bool,
    /// Si se permite el modo *reckless* para capas MPEG I/II (avanzado).
    pub reckless: bool,
    /// Geometría de la ventana principal.
    pub window: WindowSettings,
    /// Anchos de columna por identificador estable.
    pub column_widths: BTreeMap<String, f32>,
    /// Último directorio usado al agregar archivos.
    pub last_files_dir: Option<String>,
    /// Último directorio usado al agregar carpetas.
    pub last_folder_dir: Option<String>,
    /// Si los registros persistentes de la GUI están activados.
    ///
    /// Campo aditivo del esquema v1: si falta en un JSON antiguo se usa `true`.
    pub logs_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            theme: ThemeChoice::System,
            language: LanguageChoice::System,
            target_volume_db: DEFAULT_TARGET_VOLUME_DB,
            analysis_mode: AnalysisModeSetting::Classic,
            target_lufs: DEFAULT_TARGET_LUFS,
            jobs: default_jobs(),
            clip_policy: ClipPolicySetting::Ask,
            tag_format: TagFormatSetting::Auto,
            backup: false,
            backup_aac: true,
            preserve_timestamps: false,
            wrap: false,
            reckless: false,
            window: WindowSettings::default(),
            column_widths: BTreeMap::new(),
            last_files_dir: None,
            last_folder_dir: None,
            logs_enabled: true,
        }
    }
}

impl Settings {
    /// Normaliza valores fuera de rango y descarta entradas inválidas.
    pub fn normalize(&mut self) {
        self.schema_version = SETTINGS_SCHEMA_VERSION;
        self.target_volume_db = if self.target_volume_db.is_finite() {
            let rounded = (self.target_volume_db * 10.0).round() / 10.0;
            rounded.clamp(MIN_TARGET_VOLUME_DB, MAX_TARGET_VOLUME_DB)
        } else {
            DEFAULT_TARGET_VOLUME_DB
        };
        self.target_lufs = if self.target_lufs.is_finite() {
            let rounded = (self.target_lufs * 10.0).round() / 10.0;
            rounded.clamp(MIN_TARGET_LUFS, MAX_TARGET_LUFS)
        } else {
            DEFAULT_TARGET_LUFS
        };
        if self.jobs == 0 {
            self.jobs = default_jobs();
        }
        self.window.normalize();
        self.column_widths.retain(|_, width| {
            if width.is_finite() {
                *width = width.clamp(20.0, 2000.0);
                true
            } else {
                false
            }
        });
        if self
            .last_files_dir
            .as_ref()
            .is_some_and(|value| value.trim().is_empty())
        {
            self.last_files_dir = None;
        }
        if self
            .last_folder_dir
            .as_ref()
            .is_some_and(|value| value.trim().is_empty())
        {
            self.last_folder_dir = None;
        }
    }

    /// Ruta por defecto del archivo de preferencias en el directorio de
    /// configuración del sistema operativo.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        ProjectDirs::from("", "", "MP3Gain").map(|dirs| dirs.config_dir().join("settings.json"))
    }

    /// Ruta por defecto del libro de registros en el directorio de datos del
    /// sistema operativo (`<data_dir>/logs/gui.jsonl`).
    #[must_use]
    pub fn default_log_path() -> Option<PathBuf> {
        ProjectDirs::from("", "", "MP3Gain")
            .map(|dirs| dirs.data_dir().join("logs").join("gui.jsonl"))
    }

    /// Carga las preferencias de la ruta indicada sin fallar ante ausencia,
    /// corrupción o versión no soportada.
    #[must_use]
    pub fn load_from(path: &Path) -> LoadedSettings {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return LoadedSettings::default();
            }
            Err(error) => {
                return LoadedSettings {
                    settings: Settings::default(),
                    warning: Some(format!(
                        "no se pudo leer la configuración {}: {error}",
                        path.display()
                    )),
                };
            }
        };
        let parsed: Settings = match serde_json::from_slice(&bytes) {
            Ok(parsed) => parsed,
            Err(error) => {
                return LoadedSettings {
                    settings: Settings::default(),
                    warning: Some(format!(
                        "configuración inválida en {}; se usan valores por defecto: {error}",
                        path.display()
                    )),
                };
            }
        };
        if parsed.schema_version != SETTINGS_SCHEMA_VERSION {
            return LoadedSettings {
                settings: Settings::default(),
                warning: Some(format!(
                    "versión de configuración no soportada ({}) en {}; se usan valores por defecto",
                    parsed.schema_version,
                    path.display()
                )),
            };
        }
        let mut settings = parsed;
        settings.normalize();
        LoadedSettings {
            settings,
            warning: None,
        }
    }

    /// Carga las preferencias desde la ruta por defecto del sistema.
    #[must_use]
    pub fn load_default() -> LoadedSettings {
        match Self::default_path() {
            Some(path) => Self::load_from(&path),
            None => LoadedSettings {
                settings: Settings::default(),
                warning: Some(
                    "no se pudo determinar el directorio de configuración del sistema".to_string(),
                ),
            },
        }
    }

    /// Guarda las preferencias de forma atómica en la ruta indicada.
    ///
    /// Crea los directorios padre si faltan, escribe en un temporal del mismo
    /// directorio, sincroniza y reemplaza el destino.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si la serialización falla y
    /// [`Error::Io`] ante errores de E/S.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        let mut normalized = self.clone();
        normalized.normalize();
        let json = serde_json::to_string_pretty(&normalized)
            .map_err(|error| Error::InvalidInput(format!("serializando preferencias: {error}")))?;
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::Builder::new()
            .prefix(".mp3gain-settings-")
            .suffix(".tmp")
            .tempfile_in(parent)?;
        temp.write_all(json.as_bytes())?;
        temp.write_all(b"\n")?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|error| Error::Io(error.error))?;
        Ok(())
    }

    /// Guarda las preferencias en la ruta por defecto del sistema.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si no se puede determinar la ruta y
    /// propaga los errores de [`Settings::save_to()`].
    pub fn save_default(&self) -> Result<PathBuf> {
        let path = Self::default_path().ok_or_else(|| {
            Error::InvalidInput(
                "no se pudo determinar el directorio de configuración del sistema".to_string(),
            )
        })?;
        self.save_to(&path)?;
        Ok(path)
    }
}

/// Resultado de una carga de preferencias.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LoadedSettings {
    /// Preferencias efectivas (normalizadas o por defecto).
    pub settings: Settings,
    /// Aviso legible si el archivo no se pudo usar.
    pub warning: Option<String>,
}

fn default_backup_aac() -> bool {
    true
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(name);
        (dir, path)
    }

    #[test]
    fn defaults_match_contract() {
        let settings = Settings::default();
        assert_eq!(settings.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(settings.target_volume_db, 89.0);
        assert_eq!(settings.theme, ThemeChoice::System);
        assert_eq!(settings.language, LanguageChoice::System);
        assert_eq!(settings.clip_policy, ClipPolicySetting::Ask);
        assert_eq!(settings.tag_format, TagFormatSetting::Auto);
        assert!(!settings.backup);
        assert!(settings.backup_aac);
        assert!(settings.logs_enabled);
        assert!(!settings.preserve_timestamps);
        assert_eq!(settings.jobs, default_jobs());
        assert!(settings.jobs >= 1);
        assert_eq!(settings.window.width, 1200.0);
        assert_eq!(settings.window.height, 800.0);
        assert!(settings.column_widths.is_empty());
    }

    #[test]
    fn missing_file_returns_defaults_without_warning() {
        let (_dir, path) = temp_path("missing.json");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.warning, None);
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults_with_warning() {
        let (_dir, path) = temp_path("corrupt.json");
        fs::write(&path, b"{ not json").expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.is_some());
    }

    #[test]
    fn unknown_schema_version_falls_back_to_defaults() {
        let (_dir, path) = temp_path("future.json");
        fs::write(&path, br#"{"schema_version":99,"target_volume_db":95.0}"#).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.warning.is_some());
    }

    #[test]
    fn roundtrip_preserves_values_and_ignores_unknown_fields() {
        let (_dir, path) = temp_path("settings.json");
        let json = r#"{
            "schema_version": 1,
            "theme": "dark",
            "language": "es",
            "target_volume_db": 95.0,
            "jobs": 2,
            "clip_policy": "clamp",
            "tag_format": "id3v2",
            "backup": true,
            "backup_aac": false,
            "preserve_timestamps": true,
            "wrap": true,
            "reckless": true,
            "window": {"width": 1400.0, "height": 900.0, "x": 10.0, "y": 20.0, "maximized": true},
            "column_widths": {"file": 320.0},
            "last_files_dir": "/music",
            "campo_desconocido": {"ignorar": true}
        }"#;
        fs::write(&path, json).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.theme, ThemeChoice::Dark);
        assert_eq!(loaded.settings.language, LanguageChoice::Es);
        assert_eq!(loaded.settings.target_volume_db, 95.0);
        assert_eq!(loaded.settings.jobs, 2);
        assert_eq!(loaded.settings.clip_policy, ClipPolicySetting::Clamp);
        assert_eq!(loaded.settings.tag_format, TagFormatSetting::Id3v2);
        assert!(loaded.settings.backup);
        assert!(!loaded.settings.backup_aac);
        assert!(loaded.settings.preserve_timestamps);
        assert!(loaded.settings.wrap);
        assert!(loaded.settings.reckless);
        assert_eq!(loaded.settings.window.width, 1400.0);
        assert_eq!(loaded.settings.column_widths.get("file"), Some(&320.0));

        let saved = path.with_file_name("saved.json");
        loaded.settings.save_to(&saved).expect("save");
        let reloaded = Settings::load_from(&saved);
        assert_eq!(reloaded.warning, None);
        assert_eq!(reloaded.settings, loaded.settings);
    }

    #[test]
    fn normalizes_out_of_range_values() {
        let mut settings = Settings {
            target_volume_db: 200.0,
            jobs: 0,
            ..Settings::default()
        };
        settings.window.width = 10.0;
        settings.window.height = f32::NAN;
        settings.column_widths.insert("ok".to_string(), 5.0);
        settings.column_widths.insert("bad".to_string(), f32::NAN);
        settings.last_files_dir = Some("  ".to_string());
        settings.normalize();
        assert_eq!(settings.target_volume_db, 105.0);
        assert_eq!(settings.jobs, default_jobs());
        assert_eq!(settings.window.width, 640.0);
        assert_eq!(settings.window.height, 800.0);
        assert_eq!(settings.column_widths.get("ok"), Some(&20.0));
        assert!(!settings.column_widths.contains_key("bad"));
        assert_eq!(settings.last_files_dir, None);

        let mut low = Settings {
            target_volume_db: 60.0,
            ..Settings::default()
        };
        low.normalize();
        assert_eq!(low.target_volume_db, 75.0);

        let mut rounded = Settings {
            target_volume_db: 89.04,
            ..Settings::default()
        };
        rounded.normalize();
        assert_eq!(rounded.target_volume_db, 89.0);

        let mut high = Settings {
            jobs: 96,
            ..Settings::default()
        };
        high.normalize();
        assert_eq!(high.jobs, 96);
    }

    #[test]
    fn save_creates_parent_directories_and_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested/deep/settings.json");
        let settings = Settings::default();
        settings.save_to(&path).expect("save");
        assert!(path.is_file());
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings, settings);
    }

    #[test]
    fn legacy_add_subfolders_setting_is_ignored() {
        let (_dir, path) = temp_path("legacy_subfolders.json");
        fs::write(&path, br#"{"schema_version":1,"add_subfolders":false}"#).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings, Settings::default());
    }

    #[test]
    fn legacy_schema_v1_without_backup_aac_defaults_to_true() {
        let (_dir, path) = temp_path("legacy.json");
        fs::write(&path, br#"{"schema_version":1,"backup":false}"#).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert!(!loaded.settings.backup);
        assert!(loaded.settings.backup_aac);
        assert_eq!(loaded.settings.analysis_mode, AnalysisModeSetting::Classic);
        assert_eq!(loaded.settings.target_lufs, DEFAULT_TARGET_LUFS);
    }

    #[test]
    fn analysis_mode_and_target_lufs_roundtrip_and_tolerate_unknown_mode() {
        let (_dir, path) = temp_path("r128.json");
        let json = r#"{
            "schema_version": 1,
            "analysis_mode": "r128",
            "target_lufs": -23.0
        }"#;
        fs::write(&path, json).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.analysis_mode, AnalysisModeSetting::EbuR128);
        assert_eq!(loaded.settings.target_lufs, -23.0);
        let saved = path.with_file_name("saved.json");
        loaded.settings.save_to(&saved).expect("save");
        let reloaded = Settings::load_from(&saved);
        assert_eq!(reloaded.settings, loaded.settings);
        let text = fs::read_to_string(&saved).expect("read saved");
        assert!(
            text.contains("\"analysis_mode\": \"r128\""),
            "saved: {text}"
        );

        let unknown = path.with_file_name("unknown.json");
        fs::write(
            &unknown,
            br#"{"schema_version":1,"analysis_mode":"something-else","target_lufs":-40.0}"#,
        )
        .expect("write");
        let loaded = Settings::load_from(&unknown);
        assert_eq!(loaded.warning, None);
        assert_eq!(loaded.settings.analysis_mode, AnalysisModeSetting::Classic);
        assert_eq!(loaded.settings.target_lufs, MIN_TARGET_LUFS);
    }

    #[test]
    fn language_choice_accepts_catalog_codes_and_keeps_legacy_values() {
        let settings = Settings {
            language: LanguageChoice::from_code("FR"),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).expect("serializar");
        assert!(json.contains("\"language\":\"fr\""), "json: {json}");
        let back: Settings = serde_json::from_str(&json).expect("deserializar");
        assert_eq!(back.language, LanguageChoice::Other("fr".to_string()));
        assert_eq!(LanguageChoice::from_code("en"), LanguageChoice::En);
        assert_eq!(LanguageChoice::from_code("es"), LanguageChoice::Es);
        assert_eq!(LanguageChoice::from_code("SYSTEM"), LanguageChoice::System);
        let legacy: Settings = serde_json::from_str(r#"{"language":"es"}"#).expect("idioma legado");
        assert_eq!(legacy.language, LanguageChoice::Es);
        let invalid: std::result::Result<Settings, _> =
            serde_json::from_str(r#"{"language":"bad code!"}"#);
        assert!(invalid.is_err());
    }

    #[test]
    fn logs_enabled_defaults_true_and_roundtrips() {
        let (_dir, path) = temp_path("logs.json");
        fs::write(&path, br#"{"schema_version":1}"#).expect("write");
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.warning, None);
        assert!(loaded.settings.logs_enabled);
        let settings = Settings {
            logs_enabled: false,
            ..Settings::default()
        };
        let saved = path.with_file_name("saved.json");
        settings.save_to(&saved).expect("save");
        let reloaded = Settings::load_from(&saved);
        assert!(!reloaded.settings.logs_enabled);
    }

    #[test]
    fn normalizes_target_lufs_range_and_rounding() {
        let mut high = Settings {
            target_lufs: 10.0,
            ..Settings::default()
        };
        high.normalize();
        assert_eq!(high.target_lufs, MAX_TARGET_LUFS);
        let mut low = Settings {
            target_lufs: -60.0,
            ..Settings::default()
        };
        low.normalize();
        assert_eq!(low.target_lufs, MIN_TARGET_LUFS);
        let mut rounded = Settings {
            target_lufs: -18.04,
            ..Settings::default()
        };
        rounded.normalize();
        assert_eq!(rounded.target_lufs, -18.0);
        let mut nan = Settings {
            target_lufs: f64::NAN,
            ..Settings::default()
        };
        nan.normalize();
        assert_eq!(nan.target_lufs, DEFAULT_TARGET_LUFS);
    }
}
