//! Subcomandos de locales: validación de catálogos y migración de los
//! `.mp3gain.ini` legados a borradores JSON.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use mp3gain_i18n::{
    CATALOG_SCHEMA_VERSION, Catalog, EXPOSE_THRESHOLD, MAX_CATALOG_BYTES, analyze_catalog_against,
    parse_catalog, reference_catalog,
};
use serde_json::json;

/// Valida los catálogos de un directorio `locales/`.
///
/// Comprueba esquema, claves duplicadas, cobertura de `en`/`es` al 100 %, que
/// los catálogos publicados alcancen el umbral del 95 % y que los borradores de
/// `locales/drafts/` sean válidos y no colisionen con códigos publicados.
///
/// # Errors
/// Devuelve un resumen con todos los errores encontrados.
pub fn check_locales(locales_dir: &Path) -> Result<(), String> {
    if !locales_dir.is_dir() {
        return Err(format!(
            "directorio de locales no encontrado: {}",
            locales_dir.display()
        ));
    }
    let mut errors: Vec<String> = Vec::new();
    let mut reports: Vec<String> = Vec::new();
    let mut published_codes: BTreeMap<String, PathBuf> = BTreeMap::new();

    let en_path = locales_dir.join("en.json");
    let es_path = locales_dir.join("es.json");
    let en = load_catalog_file(&en_path, &mut errors);
    let es = load_catalog_file(&es_path, &mut errors);

    if let Some(catalog) = &en {
        if catalog.code != "en" {
            errors.push(format!("{}: el código debe ser \"en\"", en_path.display()));
        }
        published_codes.insert(catalog.code.clone(), en_path.clone());
        reports.push(format!(
            "OK {}: {} claves",
            en_path.display(),
            catalog.messages.len()
        ));
    }

    if let Some(catalog) = &es {
        if catalog.code != "es" {
            errors.push(format!("{}: el código debe ser \"es\"", es_path.display()));
        }
        if let Some(previous) = published_codes.insert(catalog.code.clone(), es_path.clone()) {
            errors.push(format!(
                "código duplicado {} en {} y {}",
                catalog.code,
                previous.display(),
                es_path.display()
            ));
        }
        if let Some(en) = &en {
            let stats = analyze_catalog_against(catalog, en);
            if stats.coverage < 1.0 {
                errors.push(format!(
                    "{}: cobertura {:.1}% < 100% (faltan: {})",
                    es_path.display(),
                    stats.coverage * 100.0,
                    stats.missing_keys.join(", ")
                ));
            }
            if !stats.unknown_keys.is_empty() {
                errors.push(format!(
                    "{}: claves desconocidas: {}",
                    es_path.display(),
                    stats.unknown_keys.join(", ")
                ));
            }
            reports.push(format!(
                "OK {}: cobertura {:.1}%",
                es_path.display(),
                stats.coverage * 100.0
            ));
        } else {
            errors.push("no se puede validar es.json sin en.json".to_string());
        }
    }

    for path in json_files(locales_dir, &mut errors) {
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("en.json") || name.eq_ignore_ascii_case("es.json")
            })
        {
            continue;
        }
        let Some(catalog) = load_catalog_file(&path, &mut errors) else {
            continue;
        };
        if let Some(previous) = published_codes.insert(catalog.code.clone(), path.clone()) {
            errors.push(format!(
                "código duplicado {} en {} y {}",
                catalog.code,
                previous.display(),
                path.display()
            ));
            continue;
        }
        if let Some(en) = &en {
            let stats = analyze_catalog_against(&catalog, en);
            if stats.coverage < EXPOSE_THRESHOLD {
                errors.push(format!(
                    "{}: cobertura {:.1}% < {:.0}% para un catálogo publicado; mover a locales/drafts",
                    path.display(),
                    stats.coverage * 100.0,
                    EXPOSE_THRESHOLD * 100.0
                ));
            }
            reports.push(format!(
                "OK {}: código {} cobertura {:.1}%{}",
                path.display(),
                catalog.code,
                stats.coverage * 100.0,
                if stats.exposed { " (expuesto)" } else { "" }
            ));
        }
    }

    let drafts_dir = locales_dir.join("drafts");
    if drafts_dir.is_dir() {
        let mut draft_codes: BTreeMap<String, PathBuf> = BTreeMap::new();
        for path in json_files(&drafts_dir, &mut errors) {
            let Some(catalog) = load_catalog_file(&path, &mut errors) else {
                continue;
            };
            if let Some(previous) = published_codes.get(&catalog.code) {
                errors.push(format!(
                    "{}: el código {} ya está publicado o embebido en {}",
                    path.display(),
                    catalog.code,
                    previous.display()
                ));
            }
            if let Some(previous) = draft_codes.insert(catalog.code.clone(), path.clone()) {
                errors.push(format!(
                    "código de borrador duplicado {} en {} y {}",
                    catalog.code,
                    previous.display(),
                    path.display()
                ));
            }
            if let Some(en) = &en {
                let stats = analyze_catalog_against(&catalog, en);
                reports.push(format!(
                    "DRAFT {}: código {} cobertura {:.1}%",
                    path.display(),
                    catalog.code,
                    stats.coverage * 100.0
                ));
            }
        }
    }

    for line in &reports {
        println!("{line}");
    }
    if errors.is_empty() {
        println!("Locales verificados: {} avisos de catálogo", reports.len());
        Ok(())
    } else {
        Err(format!(
            "{} errores de locales:\n{}",
            errors.len(),
            errors.join("\n")
        ))
    }
}

fn json_files(dir: &Path, errors: &mut Vec<String>) -> Vec<PathBuf> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            errors.push(format!(
                "{}: no se pudo leer el directorio: {error}",
                dir.display()
            ));
            return Vec::new();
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
    files
}

fn load_catalog_file(path: &Path, errors: &mut Vec<String>) -> Option<Catalog> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => {
            errors.push(format!("{}: no se pudo leer: {error}", path.display()));
            return None;
        }
    };
    if metadata.len() > MAX_CATALOG_BYTES {
        errors.push(format!(
            "{}: supera el máximo de {MAX_CATALOG_BYTES} bytes",
            path.display()
        ));
        return None;
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            errors.push(format!(
                "{}: no se pudo leer como UTF-8: {error}",
                path.display()
            ));
            return None;
        }
    };
    match parse_catalog(&text) {
        Ok(catalog) => Some(catalog),
        Err(error) => {
            errors.push(format!("{}: {error}", path.display()));
            None
        }
    }
}

/// Migra archivos `.mp3gain.ini` legados a borradores de catálogo JSON.
///
/// Escribe un borrador por idioma en `output_dir` y un informe
/// `migration-report.md` con la cobertura y la tabla de equivalencias.
///
/// # Errors
/// Devuelve un error si la entrada no existe, hay códigos de idioma
/// duplicados o falla la escritura.
pub fn migrate_legacy_lang(input: &Path, output_dir: &Path) -> Result<(), String> {
    let files = legacy_ini_files(input)?;
    if files.is_empty() {
        return Err(format!(
            "no se encontraron archivos .mp3gain.ini en {}",
            input.display()
        ));
    }
    fs::create_dir_all(output_dir)
        .map_err(|error| format!("no se pudo crear {}: {error}", output_dir.display()))?;
    let reference = reference_catalog();
    let mut seen_codes: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut report = String::from(
        "# Migración de idiomas legados (.mp3gain.ini)\n\n\
         Generado por `mp3gain-harness migrate-legacy-lang`.\n\n\
         | Archivo | Código | Entradas | Mapeadas | Cobertura |\n\
         |---|---|---:|---:|---:|\n",
    );
    let mut processed = 0usize;

    for file in files {
        let legacy_name = legacy_language_name(&file);
        let code = match legacy_language_code(&legacy_name) {
            Some(code) => code,
            None => sanitize_language_code(&legacy_name).ok_or_else(|| {
                format!(
                    "{}: no se pudo derivar un código de idioma de {legacy_name:?}",
                    file.display()
                )
            })?,
        };
        if code == "en" || code == "es" {
            println!("{}: omitido (código {code} ya embebido)", file.display());
            continue;
        }
        if let Some(previous) = seen_codes.insert(code.clone(), file.clone()) {
            return Err(format!(
                "código de idioma duplicado {code}: {} y {}",
                previous.display(),
                file.display()
            ));
        }
        let bytes = fs::read(&file)
            .map_err(|error| format!("{}: no se pudo leer: {error}", file.display()))?;
        let text = decode_text(&bytes);
        let entries = parse_ini(&text);
        let mut messages: BTreeMap<String, String> = BTreeMap::new();
        let mut mapping_rows: Vec<(String, Option<String>)> = Vec::new();
        for entry in &entries {
            let modern = map_legacy_key(&entry.full_key)
                .filter(|key| reference.messages.contains_key(*key))
                .filter(|_| !entry.value.contains("%%"));
            if let Some(key) = modern {
                let value = clean_legacy_value(&entry.value);
                if !value.is_empty() {
                    messages.entry(key.to_string()).or_insert(value);
                }
            }
            mapping_rows.push((entry.full_key.clone(), modern.map(str::to_string)));
        }
        let draft_value = json!({
            "schema_version": CATALOG_SCHEMA_VERSION,
            "code": code,
            "name": legacy_name,
            "messages": messages,
        });
        let draft_text = serde_json::to_string_pretty(&draft_value).map_err(|error| {
            format!(
                "{}: no se pudo serializar el borrador: {error}",
                file.display()
            )
        })?;
        let draft_catalog = parse_catalog(&draft_text)
            .map_err(|error| format!("{}: borrador inválido: {error}", file.display()))?;
        let stats = analyze_catalog_against(&draft_catalog, reference);
        let output_path = output_dir.join(format!("{code}.json"));
        fs::write(&output_path, format!("{draft_text}\n"))
            .map_err(|error| format!("{}: no se pudo escribir: {error}", output_path.display()))?;

        let file_name = file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?");
        let _ = writeln!(
            report,
            "| {file_name} | {code} | {} | {} | {:.1}% |",
            entries.len(),
            messages.len(),
            stats.coverage * 100.0
        );
        let _ = writeln!(report, "\n## {legacy_name} (`{code}`)\n");
        let _ = writeln!(report, "| Clave legada | Clave moderna |\n|---|---|");
        for (legacy, modern) in &mapping_rows {
            match modern {
                Some(modern) => {
                    let _ = writeln!(report, "| `{legacy}` | `{modern}` |");
                }
                None => {
                    let _ = writeln!(report, "| `{legacy}` | — |");
                }
            }
        }
        report.push('\n');
        println!(
            "{file_name}: código {code}, {} entradas, {} mapeadas, cobertura {:.1}% -> {}",
            entries.len(),
            messages.len(),
            stats.coverage * 100.0,
            output_path.display()
        );
        processed += 1;
    }
    let report_path = output_dir.join("migration-report.md");
    fs::write(&report_path, report)
        .map_err(|error| format!("{}: no se pudo escribir: {error}", report_path.display()))?;
    println!(
        "Borradores generados: {processed} (informe: {})",
        report_path.display()
    );
    Ok(())
}

fn legacy_ini_files(input: &Path) -> Result<Vec<PathBuf>, String> {
    if input.is_file() {
        return Ok(vec![input.to_path_buf()]);
    }
    if !input.is_dir() {
        return Err(format!("entrada no encontrada: {}", input.display()));
    }
    let entries = fs::read_dir(input)
        .map_err(|error| format!("{}: no se pudo leer: {error}", input.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.to_ascii_lowercase().ends_with(".ini"))
        })
        .collect();
    files.sort();
    Ok(files)
}

fn legacy_language_name(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    const SUFFIX: &str = ".mp3gain.ini";
    if name.len() >= SUFFIX.len() && name[name.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
    {
        return name[..name.len() - SUFFIX.len()].to_string();
    }
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name)
        .to_string()
}

fn legacy_language_code(name: &str) -> Option<String> {
    let normalized = name.trim().to_ascii_lowercase();
    let code = match normalized.as_str() {
        "english" | "englishus" => "en",
        "espanol" | "español" | "spanish" => "es",
        "arabic" => "ar",
        "bulgarian" => "bg",
        "catala" | "catalan" => "ca",
        "cesky" => "cs",
        "chinese(simplified)" | "chinesesimplified" => "zh-cn",
        "chinese(traditional)" | "chinesetraditional" => "zh-tw",
        "danish" | "dansk" => "da",
        "deutsch" | "german" => "de",
        "dutch" | "nederlands" => "nl",
        "finnish" => "fi",
        "french" => "fr",
        "greek" | "hellenic" => "el",
        "hebrew" => "he",
        "hrvatski" => "hr",
        "indonesian" | "indonesia" => "id",
        "italian" | "italiano" => "it",
        "japanese" => "ja",
        "korean" => "ko",
        "latvian" => "lv",
        "lithuanian" => "lt",
        "macedonian" => "mk",
        "magyar" => "hu",
        "norsk" => "no",
        "polish" => "pl",
        "portugues" => "pt",
        "portugues (brasil)" | "portugues_brasil" | "portuguese (brazil)" => "pt-br",
        "romanian" => "ro",
        "russian" => "ru",
        "slovak" => "sk",
        "slovenscina" => "sl",
        "srpski" => "sr",
        "swedish" | "svenska" => "sv",
        "tagalog" => "tl",
        "thai" => "th",
        "turkish" => "tr",
        "ukrainian" => "uk",
        "uzbek" => "uz",
        _ => return None,
    };
    Some(code.to_string())
}

fn sanitize_language_code(name: &str) -> Option<String> {
    let mut code = String::new();
    for character in name.chars() {
        let lowered = character.to_ascii_lowercase();
        if lowered.is_ascii_alphanumeric() {
            code.push(lowered);
        } else if !code.is_empty() && !code.ends_with('-') {
            code.push('-');
        }
    }
    let code = code.trim_matches('-').chars().take(16).collect::<String>();
    let code = code.trim_end_matches('-').to_string();
    let valid = code.len() >= 2 && code.as_bytes().first().is_some_and(u8::is_ascii_lowercase);
    valid.then_some(code)
}

struct IniEntry {
    full_key: String,
    value: String,
}

fn parse_ini(input: &str) -> Vec<IniEntry> {
    let mut section = String::new();
    let mut entries = Vec::new();
    for raw_line in input.lines() {
        let line = raw_line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let full_key = if section.is_empty() {
            key.to_string()
        } else {
            format!("{section}.{key}")
        };
        entries.push(IniEntry {
            full_key,
            value: value.trim().to_string(),
        });
    }
    entries
}

fn clean_legacy_value(value: &str) -> String {
    let sentinel = "\u{1}";
    let mut cleaned = value.replace("&&", sentinel);
    cleaned = cleaned.replace('&', "");
    cleaned = cleaned.replace(sentinel, "&");
    cleaned.trim().to_string()
}

fn map_legacy_key(full_key: &str) -> Option<&'static str> {
    let lower = full_key.to_ascii_lowercase();
    LEGACY_EQUIVALENCES
        .iter()
        .find(|(legacy, _)| *legacy == lower)
        .map(|(_, modern)| *modern)
}

const LEGACY_EQUIVALENCES: &[(&str, &str)] = &[
    // frmAbout / frmDisclaimer / frmDonate.
    ("frmabout.lbldescription.caption", "gui_about_text"),
    ("frmabout.cmdok.caption", "gui_ok"),
    ("frmdisclaimer.cmdok.caption", "gui_ok"),
    ("frmdonate.cmdok.caption", "gui_ok"),
    // frmGetGain (ganancia constante).
    ("frmgetgain.frmgetgain.caption", "gui_constant_gain_title"),
    ("frmgetgain.optleft.caption", "gui_channel_left"),
    ("frmgetgain.optright.caption", "gui_channel_right"),
    ("frmgetgain.cmdok.caption", "gui_ok"),
    ("frmgetgain.cmdcancel.caption", "gui_cancel"),
    // frmLogs.
    ("frmlogs.frmlogs.caption", "gui_logs_title"),
    ("frmlogs.cmdok.caption", "gui_ok"),
    ("frmlogs.cmdcancel.caption", "gui_cancel"),
    // frmMain: columnas y acciones.
    ("frmmain.lcl_column_radio_gain", "gui_col_track_gain"),
    ("frmmain.lcl_column_radio_clip", "gui_col_clip"),
    ("frmmain.lcl_column_maximum_noclip", "gui_max_track"),
    ("frmmain.lcl_column_album_gain", "gui_col_album_gain"),
    ("frmmain.lcl_column_path_file", "gui_col_file"),
    ("frmmain.lcl_column_maximum_amplitude", "gui_col_track_peak"),
    ("frmmain.label2.caption", "gui_target_volume"),
    ("frmmain.cmdcancel.caption", "gui_cancel"),
    ("frmmain.cmdexit.caption", "gui_close"),
    ("frmmain.lblfileprog.caption", "gui_col_progress"),
    ("frmmain.lbltotprog.caption", "gui_progress_global"),
    ("frmmain.button1menu1.text", "gui_analyze_track"),
    ("frmmain.button1menu2.text", "gui_analyze_album"),
    ("frmmain.button1menu4.text", "gui_clear_analysis"),
    ("frmmain.button2menu1.text", "gui_apply_track"),
    ("frmmain.button2menu2.text", "gui_apply_album"),
    ("frmmain.button2menu3.text", "gui_constant_gain"),
    ("frmmain.button4.caption", "gui_add_files"),
    ("frmmain.button5.caption", "gui_add_folder"),
    ("frmmain.button7.caption", "gui_remove_selected"),
    ("frmmain.button8.caption", "gui_clear_all"),
    (
        "frmmain.mnuloadanalysis.caption",
        "gui_import_legacy_analysis",
    ),
    ("frmmain.mnuaddfile.caption", "gui_add_files"),
    ("frmmain.mnuaddfolder.caption", "gui_add_folder"),
    ("frmmain.mnuselectall.caption", "gui_select_all"),
    ("frmmain.mnuselectnone.caption", "gui_select_none"),
    ("frmmain.mnuclearfiles.caption", "gui_remove_selected"),
    ("frmmain.mnuclearall.caption", "gui_clear_all"),
    ("frmmain.mnualbum.caption", "gui_analyze_album"),
    ("frmmain.mnumaxamp.caption", "gui_analyze_peak"),
    ("frmmain.mnuclearanalysis.caption", "gui_clear_analysis"),
    ("frmmain.mnualbumgain.caption", "gui_apply_album"),
    ("frmmain.mnuconstantgain.caption", "gui_constant_gain"),
    ("frmmain.mnumaxnoclipgain.caption", "gui_max_no_clip_track"),
    ("frmmain.mnugroupnoclip.caption", "gui_max_no_clip_album"),
    ("frmmain.mnuoptions.caption", "gui_settings"),
    ("frmmain.mnueachalbum.caption", "gui_group_by_folder"),
    ("frmmain.mnukeeptime.caption", "gui_settings_preserve"),
    ("frmmain.mnureckless.caption", "gui_settings_reckless"),
    ("frmmain.mnulogs.caption", "gui_logs"),
    ("frmmain.mnuresetcolumns.caption", "gui_reset_columns"),
    (
        "frmmain.mnuadvancedoptions.caption",
        "gui_settings_advanced",
    ),
    ("frmmain.mnulanguagelist.caption", "gui_settings_language"),
    ("frmmain.mnuabout.caption", "gui_about"),
    ("frmmain.mnuundogain.caption", "gui_undo"),
    ("frmmain.mnudeletetags.caption", "gui_delete_tags"),
    ("frmmain.mnuradio.caption", "gui_analyze_track"),
    ("frmmain.mnuradiogain.caption", "gui_apply_track"),
    ("frmmain.lcl_choose_folder", "gui_add_folder"),
    ("frmmain.lcl_cancelling", "gui_cancelled"),
    ("frmmain.lcl_doing_album", "gui_analyze_album"),
    ("frmmain.lcl_clip_yes", "gui_yes"),
    // frmOptions.
    ("frmoptions.frmoptions.caption", "gui_settings_advanced"),
    ("frmoptions.cmdok.caption", "gui_ok"),
    // frmMaximizing.
    ("frmmaximizing.okbutton.caption", "gui_ok"),
    // frmReadOnly.
    ("frmreadonly.cmdyes.caption", "gui_yes"),
    ("frmreadonly.cmdno.caption", "gui_no"),
    ("frmreadonly.cancelbutton.caption", "gui_cancel"),
    // frmResetWarn.
    ("frmresetwarn.frmresetwarn.caption", "gui_clear_analysis"),
    ("frmresetwarn.cmdyes.caption", "gui_yes"),
    ("frmresetwarn.cmdno.caption", "gui_no"),
    // Avisos de capas/estéreo/etiquetas.
    ("frmstereowarning.okbutton.caption", "gui_ok"),
    ("frmlayercheckwarning.okbutton.caption", "gui_ok"),
    ("frmskiptagswarn.okbutton.caption", "gui_ok"),
];

fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => decode_cp1252(bytes),
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_cp1252(bytes: &[u8]) -> String {
    const SPECIAL: [char; 32] = [
        '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}',
        '\u{017D}', '\u{FFFD}', '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9F => SPECIAL[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_catalog(dir: &Path, code: &str, messages: &BTreeMap<String, String>) {
        let value = json!({
            "schema_version": CATALOG_SCHEMA_VERSION,
            "code": code,
            "name": code,
            "messages": messages,
        });
        fs::write(
            dir.join(format!("{code}.json")),
            serde_json::to_string_pretty(&value).expect("json"),
        )
        .expect("write catalog");
    }

    #[test]
    fn check_locales_requires_full_es_and_exposes_only_high_coverage_published() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut en_messages = BTreeMap::new();
        for index in 0..20 {
            en_messages.insert(format!("k{index}"), format!("en{index}"));
        }
        write_catalog(dir.path(), "en", &en_messages);
        write_catalog(dir.path(), "es", &en_messages);

        let mut low = BTreeMap::new();
        for index in 0..10 {
            low.insert(format!("k{index}"), format!("xx{index}"));
        }
        write_catalog(dir.path(), "xx", &low);

        let error = check_locales(dir.path()).expect_err("debe fallar xx");
        assert!(error.contains("xx.json"), "error: {error}");
        assert!(error.contains("95%"), "error: {error}");

        fs::create_dir_all(dir.path().join("drafts")).expect("drafts");
        fs::rename(
            dir.path().join("xx.json"),
            dir.path().join("drafts").join("xx.json"),
        )
        .expect("mover a drafts");
        let mut high = BTreeMap::new();
        for index in 0..19 {
            high.insert(format!("k{index}"), format!("yy{index}"));
        }
        write_catalog(dir.path(), "yy", &high);
        check_locales(dir.path()).expect("locales válidos");

        high.remove("k18");
        write_catalog(dir.path(), "yy", &high);
        let error = check_locales(dir.path()).expect_err("yy queda bajo el umbral");
        assert!(error.contains("yy.json"), "error: {error}");
    }

    #[test]
    fn check_locales_rejects_duplicate_keys_in_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(
            dir.path().join("en.json"),
            r#"{"schema_version":1,"code":"en","name":"English","messages":{"a":"1","a":"2"}}"#,
        )
        .expect("en");
        let error = check_locales(dir.path()).expect_err("duplicado");
        assert!(error.contains("duplicada"), "error: {error}");
    }

    #[test]
    fn migrate_legacy_ini_writes_draft_and_mapping_report() {
        let dir = tempfile::tempdir().expect("tempdir");
        let input = dir.path().join("legacy");
        fs::create_dir_all(&input).expect("legacy");
        let ini = "[frmMain]\r\n\
                   mnuUndoGain.Caption=&Undo Gain changes\r\n\
                   mnuKeepTime.Caption=Preserve file &date/time\r\n\
                   mnuUnknown.Caption=Sin equivalente\r\n\
                   [frmGetGain]\r\n\
                   cmdOK.Caption=&OK\r\n";
        fs::write(input.join("Deutsch.mp3gain.ini"), ini).expect("ini");
        let output = dir.path().join("drafts");
        migrate_legacy_lang(&input, &output).expect("migrar");

        let draft_path = output.join("de.json");
        let text = fs::read_to_string(&draft_path).expect("borrador");
        let catalog = parse_catalog(&text).expect("catálogo válido");
        assert_eq!(catalog.code, "de");
        assert_eq!(catalog.name, "Deutsch");
        assert_eq!(
            catalog.messages.get("gui_undo").map(String::as_str),
            Some("Undo Gain changes")
        );
        assert_eq!(
            catalog
                .messages
                .get("gui_settings_preserve")
                .map(String::as_str),
            Some("Preserve file date/time")
        );
        assert_eq!(
            catalog.messages.get("gui_ok").map(String::as_str),
            Some("OK")
        );
        assert!(!catalog.messages.contains_key("frmMain.mnuUnknown.Caption"));
        let stats = analyze_catalog_against(&catalog, reference_catalog());
        assert!(stats.coverage < EXPOSE_THRESHOLD);

        let report = fs::read_to_string(output.join("migration-report.md")).expect("informe");
        assert!(
            report.contains("| Deutsch.mp3gain.ini | de |"),
            "report: {report}"
        );
        assert!(report.contains("`frmMain.mnuUndoGain.Caption` | `gui_undo`"));
        assert!(report.contains("`frmMain.mnuUnknown.Caption` | —"));
    }

    #[test]
    fn migrate_legacy_ini_decodes_cp1252_and_rejects_duplicate_codes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let input = dir.path().join("legacy");
        fs::create_dir_all(&input).expect("legacy");
        let bytes = b"[frmMain]\r\nmnuAbout.Caption=\xDCber\r\n";
        fs::write(input.join("Deutsch.mp3gain.ini"), bytes).expect("ini");
        let output = dir.path().join("drafts");
        migrate_legacy_lang(&input, &output).expect("migrar");
        let catalog = parse_catalog(&fs::read_to_string(output.join("de.json")).expect("borrador"))
            .expect("catálogo");
        assert_eq!(
            catalog.messages.get("gui_about").map(String::as_str),
            Some("Über")
        );

        fs::write(input.join("German.mp3gain.ini"), b"[frmMain]\r\n").expect("duplicado");
        let error = migrate_legacy_lang(&input, &output).expect_err("código duplicado");
        assert!(error.contains("duplicado"), "error: {error}");
    }
}
