//! Catálogos i18n versionados de MP3Gain.
//!
//! Los catálogos en inglés (`en`) y español (`es`) se compilan desde
//! `locales/en.json` y `locales/es.json`, con esquema `schema_version: 1`,
//! código, nombre visible y mapa de mensajes. En tiempo de ejecución se pueden
//! cargar catálogos externos válidos desde `locales/` junto al ejecutable y
//! desde `<directorio_de_datos>/locales`. Un idioma solo se expone si cubre al
//! menos el 95 % de las claves de inglés; el fallback es idioma → inglés →
//! clave.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

const EMBEDDED_EN: &str = include_str!("../../../locales/en.json");
const EMBEDDED_ES: &str = include_str!("../../../locales/es.json");

/// Versión del esquema aceptada para catálogos JSON.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;

/// Cobertura mínima respecto a inglés para exponer un idioma (95 %).
pub const EXPOSE_THRESHOLD: f64 = 0.95;

/// Tamaño máximo aceptado para un archivo de catálogo (1 MiB).
pub const MAX_CATALOG_BYTES: u64 = 1024 * 1024;

/// Idioma de los mensajes de la interfaz moderna.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    /// Inglés (base embebida).
    En,
    /// Español (embebido).
    Es,
    /// Catálogo externo expuesto, identificado por su código normalizado.
    Catalog(&'static str),
}

impl Lang {
    /// Código normalizado del idioma (`en`, `es` o el código del catálogo).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::Catalog(code) => code,
        }
    }

    /// Interpreta un código de idioma (`en`, `es`, `en-US`, `es-MX`, ...).
    ///
    /// Acepta variantes regionales y códigos de catálogos externos expuestos.
    /// Devuelve `None` si el idioma no está disponible.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        store().resolve_lang(value)
    }

    /// Detecta el idioma a partir de `--lang` o de las variables de entorno.
    ///
    /// Respeta el orden `LC_ALL`, `LC_MESSAGES`, `LANG` y cae a inglés si no
    /// encuentra un valor soportado. No consulta el locale del sistema; para
    /// eso existe [`Lang::detect_with_system_locale()`].
    #[must_use]
    pub fn detect(cli_value: Option<&str>) -> Self {
        Self::detect_from_cli_or_env(cli_value).unwrap_or(Self::En)
    }

    /// Detecta el idioma a partir de `--lang`, variables de entorno y, si no
    /// hay coincidencia, del locale activo del sistema operativo.
    #[must_use]
    pub fn detect_with_system_locale(cli_value: Option<&str>) -> Self {
        if let Some(lang) = Self::detect_from_cli_or_env(cli_value) {
            return lang;
        }
        sys_locale::get_locale()
            .as_deref()
            .and_then(Self::parse)
            .unwrap_or(Self::En)
    }

    fn detect_from_cli_or_env(cli_value: Option<&str>) -> Option<Self> {
        if let Some(value) = cli_value {
            if let Some(lang) = Self::parse(value) {
                return Some(lang);
            }
        }
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(key) {
                if let Some(lang) = Self::parse(&value) {
                    return Some(lang);
                }
            }
        }
        None
    }
}

/// Error de validación de un catálogo JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// El texto no es JSON válido o le faltan campos.
    InvalidJson(String),
    /// `schema_version` no corresponde a [`CATALOG_SCHEMA_VERSION`].
    UnsupportedSchema(u32),
    /// El código de idioma no es válido (2–16 caracteres `[a-z0-9_-]`).
    InvalidCode(String),
    /// El nombre visible está vacío.
    EmptyName,
    /// El mapa de mensajes contiene una clave duplicada.
    DuplicateKey(String),
    /// Una clave de mensaje está vacía o contiene caracteres de control.
    InvalidKey(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(detail) => write!(formatter, "JSON inválido: {detail}"),
            Self::UnsupportedSchema(version) => write!(
                formatter,
                "versión de esquema no soportada: {version} (esperada {CATALOG_SCHEMA_VERSION})"
            ),
            Self::InvalidCode(code) => write!(formatter, "código de idioma inválido: {code}"),
            Self::EmptyName => formatter.write_str("el nombre visible del catálogo está vacío"),
            Self::DuplicateKey(key) => write!(formatter, "clave duplicada en el catálogo: {key}"),
            Self::InvalidKey(key) => write!(formatter, "clave de mensaje inválida: {key:?}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// Catálogo de mensajes validado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    /// Versión del esquema (debe ser [`CATALOG_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Código normalizado del idioma.
    pub code: String,
    /// Nombre visible del idioma.
    pub name: String,
    /// Mensajes por clave estable.
    pub messages: BTreeMap<String, String>,
}

/// Estadísticas de cobertura de un catálogo respecto a inglés.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogStats {
    /// Código del catálogo analizado.
    pub code: String,
    /// Nombre visible del catálogo.
    pub name: String,
    /// Número de claves presentes en el catálogo.
    pub key_count: usize,
    /// Claves de inglés cubiertas con texto no vacío.
    pub covered_keys: usize,
    /// Total de claves de inglés de referencia.
    pub total_keys: usize,
    /// Fracción cubierta (`0.0..=1.0`).
    pub coverage: f64,
    /// `true` si alcanza [`EXPOSE_THRESHOLD`].
    pub exposed: bool,
    /// Claves de inglés ausentes o vacías.
    pub missing_keys: Vec<String>,
    /// Claves que no existen en inglés.
    pub unknown_keys: Vec<String>,
}

/// Información pública de un idioma expuesto por la aplicación.
#[derive(Debug, Clone, PartialEq)]
pub struct LanguageInfo {
    /// Código normalizado (`en`, `es`, `fr`, ...).
    pub code: String,
    /// Nombre visible del idioma.
    pub name: String,
    /// Cobertura respecto a inglés.
    pub coverage: f64,
    /// `true` si viene embebido en el binario.
    pub embedded: bool,
}

/// Aviso producido al cargar un catálogo externo inválido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogLoadIssue {
    /// Ruta del archivo o directorio afectado.
    pub path: PathBuf,
    /// Motivo legible del rechazo.
    pub message: String,
}

impl fmt::Display for CatalogLoadIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path.display(), self.message)
    }
}

#[derive(Deserialize)]
struct WireCatalog {
    schema_version: u32,
    code: String,
    name: String,
    messages: UniqueMessages,
}

struct UniqueMessages(BTreeMap<String, String>);

impl<'de> Deserialize<'de> for UniqueMessages {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct MessagesVisitor;

        impl<'de> Visitor<'de> for MessagesVisitor {
            type Value = UniqueMessages;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("un mapa de mensajes")
            }

            fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut messages: BTreeMap<String, String> = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, String>()? {
                    if messages.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate_key:{key}")));
                    }
                    messages.insert(key, value);
                }
                Ok(UniqueMessages(messages))
            }
        }

        deserializer.deserialize_map(MessagesVisitor)
    }
}

/// Parsea y valida un catálogo JSON versionado.
///
/// # Errors
/// Devuelve [`CatalogError`] si el JSON es inválido, el esquema no es
/// [`CATALOG_SCHEMA_VERSION`], el código o nombre no son válidos o hay claves
/// duplicadas o inválidas.
pub fn parse_catalog(input: &str) -> Result<Catalog, CatalogError> {
    if u64::try_from(input.len()).unwrap_or(u64::MAX) > MAX_CATALOG_BYTES {
        return Err(CatalogError::InvalidJson(format!(
            "el catálogo supera {MAX_CATALOG_BYTES} bytes"
        )));
    }
    let wire = match serde_json::from_str::<WireCatalog>(input) {
        Ok(wire) => wire,
        Err(error) => {
            let text = error.to_string();
            if let Some(rest) = text.split("duplicate_key:").nth(1) {
                let key = rest.split_whitespace().next().unwrap_or(rest).to_string();
                return Err(CatalogError::DuplicateKey(key));
            }
            return Err(CatalogError::InvalidJson(text));
        }
    };
    if wire.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(CatalogError::UnsupportedSchema(wire.schema_version));
    }
    let code = normalize_code(&wire.code)?;
    let name = wire.name.trim().to_string();
    if name.is_empty() {
        return Err(CatalogError::EmptyName);
    }
    for key in wire.messages.0.keys() {
        if key.is_empty() || key.chars().any(char::is_control) {
            return Err(CatalogError::InvalidKey(key.clone()));
        }
    }
    Ok(Catalog {
        schema_version: wire.schema_version,
        code,
        name,
        messages: wire.messages.0,
    })
}

fn normalize_code(raw: &str) -> Result<String, CatalogError> {
    let normalized = raw.trim().to_ascii_lowercase();
    let bytes = normalized.as_bytes();
    let valid = (2..=16).contains(&normalized.len())
        && bytes.first().is_some_and(u8::is_ascii_lowercase)
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        });
    if valid {
        Ok(normalized)
    } else {
        Err(CatalogError::InvalidCode(raw.trim().to_string()))
    }
}

static REFERENCE: OnceLock<Catalog> = OnceLock::new();

/// Catálogo inglés de referencia usado para calcular cobertura.
///
/// Si el catálogo embebido no pudiera parsearse (no debería ocurrir; las
/// pruebas lo verifican) devuelve un catálogo vacío en lugar de entrar en
/// pánico.
#[must_use]
pub fn reference_catalog() -> &'static Catalog {
    REFERENCE.get_or_init(|| match parse_catalog(EMBEDDED_EN) {
        Ok(catalog) => catalog,
        Err(_) => Catalog {
            schema_version: CATALOG_SCHEMA_VERSION,
            code: "en".to_string(),
            name: "English".to_string(),
            messages: BTreeMap::new(),
        },
    })
}

/// Analiza un catálogo frente al inglés embebido y calcula su cobertura.
#[must_use]
pub fn analyze_catalog(catalog: &Catalog) -> CatalogStats {
    analyze_catalog_against(catalog, reference_catalog())
}

/// Analiza `catalog` frente a un catálogo de referencia (normalmente inglés).
#[must_use]
pub fn analyze_catalog_against(catalog: &Catalog, reference: &Catalog) -> CatalogStats {
    let total_keys = reference.messages.len();
    let mut covered_keys = 0usize;
    let mut missing_keys = Vec::new();
    for key in reference.messages.keys() {
        match catalog.messages.get(key) {
            Some(value) if !value.trim().is_empty() => covered_keys += 1,
            _ => missing_keys.push(key.clone()),
        }
    }
    let unknown_keys: Vec<String> = catalog
        .messages
        .keys()
        .filter(|key| !reference.messages.contains_key(*key))
        .cloned()
        .collect();
    let coverage = if total_keys == 0 {
        0.0
    } else {
        covered_keys as f64 / total_keys as f64
    };
    CatalogStats {
        code: catalog.code.clone(),
        name: catalog.name.clone(),
        key_count: catalog.messages.len(),
        covered_keys,
        total_keys,
        coverage,
        exposed: coverage >= EXPOSE_THRESHOLD,
        missing_keys,
        unknown_keys,
    }
}

#[derive(Debug, Clone)]
struct RuntimeCatalog {
    code: &'static str,
    name: &'static str,
    messages: BTreeMap<&'static str, &'static str>,
    coverage: f64,
    exposed: bool,
    embedded: bool,
}

/// Conjunto de catálogos embebidos y externos cargados en memoria.
///
/// Los textos se internan una sola vez con vida `'static` para conservar la
/// API [`text()`], que devuelve `&'static str` sin pánico.
#[derive(Debug, Default)]
pub struct CatalogStore {
    catalogs: BTreeMap<&'static str, RuntimeCatalog>,
    warnings: Vec<String>,
}

impl CatalogStore {
    /// Crea un almacén con los catálogos `en` y `es` embebidos.
    #[must_use]
    pub fn embedded() -> Self {
        let mut store = Self::default();
        let en_catalog = match parse_catalog(EMBEDDED_EN) {
            Ok(catalog) => catalog,
            Err(error) => {
                store
                    .warnings
                    .push(format!("catálogo embebido en inválido: {error}"));
                Catalog {
                    schema_version: CATALOG_SCHEMA_VERSION,
                    code: "en".to_string(),
                    name: "English".to_string(),
                    messages: BTreeMap::new(),
                }
            }
        };
        let total_keys = en_catalog.messages.len();
        store.catalogs.insert(
            "en",
            RuntimeCatalog {
                code: "en",
                name: "English",
                messages: leak_messages(&en_catalog.messages),
                coverage: if total_keys > 0 { 1.0 } else { 0.0 },
                exposed: true,
                embedded: true,
            },
        );
        let es_catalog = match parse_catalog(EMBEDDED_ES) {
            Ok(catalog) => catalog,
            Err(error) => {
                store
                    .warnings
                    .push(format!("catálogo embebido es inválido: {error}"));
                Catalog {
                    schema_version: CATALOG_SCHEMA_VERSION,
                    code: "es".to_string(),
                    name: "Español".to_string(),
                    messages: BTreeMap::new(),
                }
            }
        };
        let stats = analyze_catalog_against(&es_catalog, &en_catalog);
        let code = leak_str(&es_catalog.code);
        let name = leak_str(&es_catalog.name);
        store.catalogs.insert(
            code,
            RuntimeCatalog {
                code,
                name,
                messages: leak_messages(&es_catalog.messages),
                coverage: stats.coverage,
                exposed: stats.exposed,
                embedded: true,
            },
        );
        store
    }

    /// Crea un almacén embebido y carga los directorios externos por defecto
    /// (`locales/` junto al ejecutable y `<data_dir>/locales`).
    #[must_use]
    pub fn with_default_external() -> Self {
        let mut store = Self::embedded();
        for dir in default_external_dirs() {
            for issue in store.load_directory(&dir) {
                store.warnings.push(issue.to_string());
            }
        }
        store
    }

    /// Carga los archivos `*.json` de un directorio como catálogos externos.
    ///
    /// Los catálogos inválidos, duplicados o con código embebido se rechazan
    /// con un [`CatalogLoadIssue`] sin abortar la carga del resto.
    pub fn load_directory(&mut self, dir: &Path) -> Vec<CatalogLoadIssue> {
        let mut issues = Vec::new();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return issues,
            Err(error) => {
                issues.push(CatalogLoadIssue {
                    path: dir.to_path_buf(),
                    message: format!("no se pudo leer el directorio: {error}"),
                });
                return issues;
            }
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            })
            .collect();
        files.sort();
        for path in files {
            if let Err(issue) = self.load_file(&path) {
                issues.push(issue);
            }
        }
        issues
    }

    fn load_file(&mut self, path: &Path) -> std::result::Result<(), CatalogLoadIssue> {
        let issue = |message: String| CatalogLoadIssue {
            path: path.to_path_buf(),
            message,
        };
        let metadata =
            fs::metadata(path).map_err(|error| issue(format!("no se pudo leer: {error}")))?;
        if metadata.len() > MAX_CATALOG_BYTES {
            return Err(issue(format!(
                "el catálogo supera {MAX_CATALOG_BYTES} bytes"
            )));
        }
        let text = fs::read_to_string(path)
            .map_err(|error| issue(format!("no se pudo leer como UTF-8: {error}")))?;
        let catalog =
            parse_catalog(&text).map_err(|error| issue(format!("catálogo inválido: {error}")))?;
        if self.catalogs.contains_key(catalog.code.as_str()) {
            return Err(issue(format!(
                "código de idioma duplicado o reservado: {}",
                catalog.code
            )));
        }
        let stats = analyze_catalog(&catalog);
        let code = leak_str(&catalog.code);
        let name = leak_str(&catalog.name);
        let messages = leak_messages(&catalog.messages);
        self.catalogs.insert(
            code,
            RuntimeCatalog {
                code,
                name,
                messages,
                coverage: stats.coverage,
                exposed: stats.exposed,
                embedded: false,
            },
        );
        Ok(())
    }

    /// Idiomas expuestos (cobertura ≥ 95 %), incluidos `en` y `es`.
    #[must_use]
    pub fn available_languages(&self) -> Vec<LanguageInfo> {
        self.catalogs
            .values()
            .filter(|catalog| catalog.exposed)
            .map(|catalog| LanguageInfo {
                code: catalog.code.to_string(),
                name: catalog.name.to_string(),
                coverage: catalog.coverage,
                embedded: catalog.embedded,
            })
            .collect()
    }

    /// Avisos acumulados durante la carga de catálogos.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Resuelve un código de idioma contra los catálogos expuestos.
    #[must_use]
    pub fn resolve_lang(&self, value: &str) -> Option<Lang> {
        let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
        if normalized.is_empty() {
            return None;
        }
        match normalized.as_str() {
            "en" => return Some(Lang::En),
            "es" => return Some(Lang::Es),
            other => {
                if let Some(catalog) = self.catalogs.get(other) {
                    if catalog.exposed {
                        return Some(Lang::Catalog(catalog.code));
                    }
                }
            }
        }
        let base = normalized.split(['-', '.']).next().unwrap_or("");
        match base {
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            other => self
                .catalogs
                .get(other)
                .filter(|catalog| catalog.exposed)
                .map(|catalog| Lang::Catalog(catalog.code)),
        }
    }

    /// Devuelve el texto de `key` con fallback idioma → inglés → clave.
    #[must_use]
    pub fn text(&self, lang: Lang, key: &str) -> &'static str {
        let english = self
            .catalogs
            .get("en")
            .and_then(|catalog| catalog.messages.get(key))
            .copied()
            .filter(|value| !value.is_empty());
        let localized = match lang {
            Lang::En => None,
            Lang::Es => self
                .catalogs
                .get("es")
                .and_then(|catalog| catalog.messages.get(key))
                .copied()
                .filter(|value| !value.is_empty()),
            Lang::Catalog(code) => self
                .catalogs
                .get(code)
                .filter(|catalog| catalog.exposed)
                .and_then(|catalog| catalog.messages.get(key))
                .copied()
                .filter(|value| !value.is_empty()),
        };
        localized
            .or(english)
            .unwrap_or_else(|| intern_fallback_key(key))
    }
}

fn default_external_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.join("locales")))
    {
        dirs.push(dir);
    }
    if let Some(dirs_project) = directories::ProjectDirs::from("", "", "MP3Gain") {
        let data_locales = dirs_project.data_dir().join("locales");
        if !dirs.contains(&data_locales) {
            dirs.push(data_locales);
        }
    }
    dirs
}

fn leak_str(value: &str) -> &'static str {
    Box::leak(value.to_string().into_boxed_str())
}

fn leak_messages(messages: &BTreeMap<String, String>) -> BTreeMap<&'static str, &'static str> {
    messages
        .iter()
        .map(|(key, value)| (leak_str(key), leak_str(value)))
        .collect()
}

fn intern_fallback_key(key: &str) -> &'static str {
    if key.is_empty() {
        return "";
    }
    static KEYS: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let mut keys = KEYS
        .get_or_init(|| Mutex::new(BTreeSet::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = keys.get(key) {
        return existing;
    }
    let leaked = leak_str(key);
    keys.insert(leaked);
    leaked
}

static GLOBAL: OnceLock<CatalogStore> = OnceLock::new();

fn store() -> &'static CatalogStore {
    GLOBAL.get_or_init(CatalogStore::with_default_external)
}

/// Idiomas expuestos por el proceso actual (≥ 95 % de cobertura).
#[must_use]
pub fn available_languages() -> Vec<LanguageInfo> {
    store().available_languages()
}

/// Avisos de carga de catálogos externos del proceso actual.
#[must_use]
pub fn catalog_warnings() -> Vec<String> {
    store().warnings().to_vec()
}

/// Claves estables del catálogo inglés embebido, en orden alfabético.
#[must_use]
pub fn all_keys() -> &'static [&'static str] {
    static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
    KEYS.get_or_init(|| {
        reference_catalog()
            .messages
            .keys()
            .map(|key| leak_str(key))
            .collect()
    })
}

/// Devuelve el mensaje asociado a `key` en el idioma indicado.
///
/// Fallback: catálogo solicitado → inglés → propia clave.
#[must_use]
pub fn text(lang: Lang, key: &str) -> &'static str {
    store().text(lang, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog_json(code: &str, name: &str, messages: &BTreeMap<String, String>) -> String {
        serde_json::json!({
            "schema_version": CATALOG_SCHEMA_VERSION,
            "code": code,
            "name": name,
            "messages": messages,
        })
        .to_string()
    }

    #[test]
    fn parses_locale_variants() {
        assert_eq!(Lang::parse("es-MX"), Some(Lang::Es));
        assert_eq!(Lang::parse("EN_us"), Some(Lang::En));
        assert_eq!(Lang::parse("fr-FR"), None);
        let codes: Vec<String> = available_languages()
            .into_iter()
            .map(|info| info.code)
            .collect();
        assert!(codes.contains(&"en".to_string()));
        assert!(codes.contains(&"es".to_string()));
    }

    #[test]
    fn every_catalog_key_has_english_and_spanish_text() {
        let keys = all_keys();
        assert!(!keys.is_empty());
        for key in keys {
            assert!(
                !text(Lang::En, key).is_empty(),
                "falta texto en inglés para {key}"
            );
            assert!(
                !text(Lang::Es, key).is_empty(),
                "falta texto en español para {key}"
            );
        }
        assert_eq!(text(Lang::En, "unknown_key_xyz"), "unknown_key_xyz");
    }

    #[test]
    fn embedded_catalogs_have_full_coverage() {
        let en = parse_catalog(EMBEDDED_EN).expect("en embebido");
        let es = parse_catalog(EMBEDDED_ES).expect("es embebido");
        assert_eq!(en.code, "en");
        assert_eq!(es.code, "es");
        assert!(!en.messages.is_empty());
        let stats_en = analyze_catalog_against(&en, &en);
        assert_eq!(stats_en.coverage, 1.0);
        let stats_es = analyze_catalog_against(&es, &en);
        assert_eq!(stats_es.coverage, 1.0);
        assert!(stats_es.missing_keys.is_empty());
        assert!(stats_es.unknown_keys.is_empty());
        let keys = all_keys();
        assert_eq!(keys.len(), en.messages.len());
        assert_eq!(keys.len(), es.messages.len());
    }

    #[test]
    fn parses_catalog_and_rejects_invalid_schema_duplicates_and_codes() {
        let messages = BTreeMap::from([("error_prefix".to_string(), "erreur : ".to_string())]);
        let catalog = parse_catalog(&catalog_json("FR", "Français", &messages)).expect("válido");
        assert_eq!(catalog.schema_version, CATALOG_SCHEMA_VERSION);
        assert_eq!(catalog.code, "fr");
        assert_eq!(catalog.name, "Français");

        let duplicate =
            r#"{"schema_version":1,"code":"dup","name":"Dup","messages":{"a":"1","a":"2"}}"#;
        assert_eq!(
            parse_catalog(duplicate),
            Err(CatalogError::DuplicateKey("a".to_string()))
        );
        let wrong_schema = r#"{"schema_version":2,"code":"fr","name":"Français","messages":{}}"#;
        assert_eq!(
            parse_catalog(wrong_schema),
            Err(CatalogError::UnsupportedSchema(2))
        );
        let invalid_code = r#"{"schema_version":1,"code":"bad code","name":"X","messages":{}}"#;
        assert!(matches!(
            parse_catalog(invalid_code),
            Err(CatalogError::InvalidCode(_))
        ));
        let empty_name = r#"{"schema_version":1,"code":"fr","name":"  ","messages":{}}"#;
        assert_eq!(parse_catalog(empty_name), Err(CatalogError::EmptyName));
        assert!(matches!(
            parse_catalog("not json"),
            Err(CatalogError::InvalidJson(_))
        ));
    }

    #[test]
    fn coverage_threshold_is_applied_and_fallback_uses_english_then_key() {
        let mut reference_messages = BTreeMap::new();
        for index in 0..20 {
            reference_messages.insert(format!("k{index}"), format!("en{index}"));
        }
        let reference = Catalog {
            schema_version: 1,
            code: "en".to_string(),
            name: "English".to_string(),
            messages: reference_messages,
        };
        let mut nineteen = BTreeMap::new();
        for index in 0..19 {
            nineteen.insert(format!("k{index}"), format!("fr{index}"));
        }
        let exposed = Catalog {
            schema_version: 1,
            code: "fr".to_string(),
            name: "Français".to_string(),
            messages: nineteen.clone(),
        };
        let stats = analyze_catalog_against(&exposed, &reference);
        assert!((stats.coverage - 0.95).abs() < 1e-12);
        assert!(stats.exposed);
        assert_eq!(stats.missing_keys, vec!["k19".to_string()]);

        let mut eighteen = nineteen;
        eighteen.remove("k18");
        let hidden = Catalog {
            schema_version: 1,
            code: "de".to_string(),
            name: "Deutsch".to_string(),
            messages: eighteen,
        };
        let stats = analyze_catalog_against(&hidden, &reference);
        assert!(stats.coverage < EXPOSE_THRESHOLD);
        assert!(!stats.exposed);
    }

    #[test]
    fn external_catalogs_load_only_when_exposed_and_fallback_works() {
        let dir = tempfile::tempdir().expect("tempdir");
        let reference = reference_catalog();
        let mut french = BTreeMap::new();
        let mut omitted_key = None;
        for (index, key) in reference.messages.keys().enumerate() {
            if index == 0 {
                omitted_key = Some(key.clone());
                continue;
            }
            french.insert(key.clone(), format!("fr:{key}"));
        }
        let mut german = BTreeMap::new();
        for key in reference.messages.keys().take(reference.messages.len() / 2) {
            german.insert(key.clone(), format!("de:{key}"));
        }
        fs::write(
            dir.path().join("fr.json"),
            catalog_json("fr", "Français", &french),
        )
        .expect("fr");
        fs::write(
            dir.path().join("de.json"),
            catalog_json("de", "Deutsch", &german),
        )
        .expect("de");
        fs::write(
            dir.path().join("broken.json"),
            r#"{"schema_version":1,"code":"xx","name":"X","messages":{"a":"1","a":"2"}}"#,
        )
        .expect("broken");
        fs::write(
            dir.path().join("override_en.json"),
            catalog_json("en", "English override", &french),
        )
        .expect("en");
        fs::create_dir_all(dir.path().join("drafts")).expect("drafts");
        fs::write(
            dir.path().join("drafts").join("ignored.json"),
            catalog_json("zz", "Ignorado", &french),
        )
        .expect("draft");

        let mut store = CatalogStore::embedded();
        let issues = store.load_directory(dir.path());
        assert_eq!(issues.len(), 2, "avisos: {issues:?}");
        let codes: Vec<String> = store
            .available_languages()
            .into_iter()
            .map(|info| info.code)
            .collect();
        assert!(codes.contains(&"en".to_string()));
        assert!(codes.contains(&"es".to_string()));
        assert!(codes.contains(&"fr".to_string()));
        assert!(!codes.contains(&"de".to_string()));
        assert!(!codes.contains(&"zz".to_string()));

        let fr = store.resolve_lang("fr-FR").expect("fr expuesto");
        assert_eq!(fr, Lang::Catalog("fr"));
        let omitted = omitted_key.expect("clave omitida");
        assert_eq!(
            store.text(fr, &omitted),
            reference.messages.get(&omitted).expect("inglés")
        );
        let translated_key = reference
            .messages
            .keys()
            .find(|key| *key != &omitted)
            .expect("clave");
        assert_eq!(
            store.text(fr, translated_key),
            format!("fr:{translated_key}")
        );
        assert_eq!(store.text(fr, "no_such_key"), "no_such_key");
        assert_eq!(store.resolve_lang("de-DE"), None);
        assert_eq!(
            store.text(Lang::Catalog("de"), translated_key),
            reference.messages.get(translated_key).expect("inglés")
        );
    }

    #[test]
    fn version_and_help_are_stable() {
        assert!(
            text(Lang::En, "version")
                .starts_with(&format!("mp3gain {}", env!("CARGO_PKG_VERSION")))
        );
        assert!(text(Lang::Es, "help").contains("interfaz de línea de comandos moderna"));
        assert!(text(Lang::En, "help").contains("modern command line interface"));
        assert!(text(Lang::En, "help").contains("--target-volume"));
        assert!(text(Lang::En, "help").contains("--preset"));
        assert!(text(Lang::En, "help").contains("--analysis-mode"));
        assert!(text(Lang::En, "help").contains("--target-lufs"));
        let mut seen = BTreeSet::new();
        for key in all_keys() {
            assert!(seen.insert(*key), "clave duplicada en el catálogo: {key}");
        }
    }
}
