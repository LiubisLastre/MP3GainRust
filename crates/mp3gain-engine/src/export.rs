//! Exportación determinista de resultados de análisis y aplicación a JSON/CSV.
//!
//! Los esquemas coinciden con la salida de la CLI moderna: `schema_version: 1`
//! para el modo clásico y `schema_version: 2` con campos aditivos para EBU R128.
//! La CLI y la GUI comparten estas funciones para evitar divergencias.

use std::fmt::Write as _;

use mp3gain_core::AnalysisMode;

/// Fila de resultado exportable a JSON o CSV.
///
/// Los campos opcionales se serializan como `null` en JSON y como celdas vacías
/// en CSV. El orden de los campos es estable y forma parte del contrato.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExportRow {
    /// Ruta del archivo tal como la mostró el comando.
    pub path: String,
    /// Estado final en minúsculas (`ok`, `planned`, `applied`, `error`, ...).
    pub status: String,
    /// Formato de alto nivel (`mp3` o `aac`).
    pub format: Option<&'static str>,
    /// Códec concreto (`aac-lc`, ...).
    pub codec: Option<&'static str>,
    /// Canales reales del audio.
    pub channels: Option<u8>,
    /// Frecuencia de muestreo en Hz.
    pub sample_rate_hz: Option<u32>,
    /// Ganancia de pista en dB.
    pub track_gain_db: Option<f64>,
    /// Ganancia de pista en pasos de `global_gain`.
    pub track_gain_steps: Option<i32>,
    /// Peak de pista (peak de muestra en clásico, true peak en R128).
    pub track_peak: Option<f64>,
    /// `global_gain` mínimo de pista.
    pub min_gain: Option<i32>,
    /// `global_gain` máximo de pista.
    pub max_gain: Option<i32>,
    /// Ganancia de álbum en dB.
    pub album_gain_db: Option<f64>,
    /// Ganancia de álbum en pasos de `global_gain`.
    pub album_gain_steps: Option<i32>,
    /// Peak de álbum (peak de muestra en clásico, true peak en R128).
    pub album_peak: Option<f64>,
    /// `global_gain` mínimo de álbum.
    pub album_min_gain: Option<i32>,
    /// `global_gain` máximo de álbum.
    pub album_max_gain: Option<i32>,
    /// Pasos de undo del canal izquierdo.
    pub undo_left: Option<i32>,
    /// Pasos de undo del canal derecho.
    pub undo_right: Option<i32>,
    /// Si el undo usa wrap.
    pub undo_wrap: Option<bool>,
    /// Pasos de ganancia aplicados o planificados.
    pub applied_steps: Option<i32>,
    /// Volumen objetivo clásico cuando se solicitó explícitamente.
    pub target_volume_db: Option<f64>,
    /// Ganancia efectiva de pista en dB.
    pub effective_track_gain_db: Option<f64>,
    /// Ganancia efectiva de pista en pasos.
    pub effective_track_gain_steps: Option<i32>,
    /// Ganancia efectiva de álbum en dB.
    pub effective_album_gain_db: Option<f64>,
    /// Ganancia efectiva de álbum en pasos.
    pub effective_album_gain_steps: Option<i32>,
    /// Loudness integrado en LUFS (solo R128).
    pub loudness_lufs: Option<f64>,
    /// Loudness Range en LU (solo R128).
    pub loudness_range_lu: Option<f64>,
    /// True peak lineal (solo R128).
    pub true_peak: Option<f64>,
    /// True peak en dBTP (solo R128).
    pub true_peak_db: Option<f64>,
    /// Avisos ya renderizados en el idioma del usuario.
    pub warnings: Vec<String>,
    /// Error ya renderizado en el idioma del usuario.
    pub error: Option<String>,
}

/// Análisis de álbum exportable a JSON o CSV.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportAlbum {
    /// Ganancia de álbum en dB.
    pub gain_db: f64,
    /// Ganancia de álbum en pasos de `global_gain`.
    pub gain_steps: i32,
    /// Peak de álbum (peak de muestra en clásico, true peak en R128).
    pub peak: f64,
    /// `global_gain` mínimo de álbum.
    pub min_gain: i32,
    /// `global_gain` máximo de álbum.
    pub max_gain: i32,
    /// Ganancia efectiva de álbum en dB.
    pub effective_gain_db: Option<f64>,
    /// Ganancia efectiva de álbum en pasos.
    pub effective_gain_steps: Option<i32>,
    /// Loudness integrado en LUFS (solo R128).
    pub loudness_lufs: Option<f64>,
    /// Loudness Range en LU (solo R128).
    pub loudness_range_lu: Option<f64>,
    /// True peak lineal (solo R128).
    pub true_peak: Option<f64>,
    /// True peak en dBTP (solo R128).
    pub true_peak_db: Option<f64>,
}

/// Renderiza el documento JSON de resultados.
///
/// `target_volume_db` solo debe informarse en modo clásico y `target_lufs` solo
/// en modo EBU R128; el llamador es responsable de esa coherencia, igual que en
/// la CLI.
#[must_use]
pub fn render_json(
    command: &str,
    rows: &[ExportRow],
    album: Option<&ExportAlbum>,
    analysis_mode: AnalysisMode,
    target_volume_db: Option<f64>,
    target_lufs: Option<f64>,
) -> String {
    let r128 = analysis_mode == AnalysisMode::EbuR128;
    let schema_version = if r128 { 2 } else { 1 };
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"schema_version\":{schema_version},\"command\":{}",
        json_string(command)
    );
    if r128 {
        let _ = write!(
            out,
            ",\"analysis_mode\":\"r128\",\"target_lufs\":{}",
            json_f64(target_lufs)
        );
    }
    out.push_str(",\"files\":[");
    for (index, row) in rows.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"path\":{},\"status\":{},\"format\":{},\"codec\":{},\"channels\":{},\"sample_rate_hz\":{},\"track_gain_db\":{},\"track_gain_steps\":{},\"track_peak\":{},\"min_gain\":{},\"max_gain\":{},\"album_gain_db\":{},\"album_gain_steps\":{},\"album_peak\":{},\"album_min_gain\":{},\"album_max_gain\":{},\"undo_left\":{},\"undo_right\":{},\"undo_wrap\":{},\"applied_steps\":{}",
            json_string(&row.path),
            json_string(&row.status),
            json_string_opt(row.format),
            json_string_opt(row.codec),
            json_u32(row.channels.map(u32::from)),
            json_u32(row.sample_rate_hz),
            json_f64(row.track_gain_db),
            json_i32(row.track_gain_steps),
            json_f64(row.track_peak),
            json_i32(row.min_gain),
            json_i32(row.max_gain),
            json_f64(row.album_gain_db),
            json_i32(row.album_gain_steps),
            json_f64(row.album_peak),
            json_i32(row.album_min_gain),
            json_i32(row.album_max_gain),
            json_i32(row.undo_left),
            json_i32(row.undo_right),
            json_bool(row.undo_wrap),
            json_i32(row.applied_steps),
        );
        if target_volume_db.is_some() {
            let _ = write!(
                out,
                ",\"target_volume_db\":{},\"effective_track_gain_db\":{},\"effective_track_gain_steps\":{},\"effective_album_gain_db\":{},\"effective_album_gain_steps\":{}",
                json_f64(row.target_volume_db),
                json_f64(row.effective_track_gain_db),
                json_i32(row.effective_track_gain_steps),
                json_f64(row.effective_album_gain_db),
                json_i32(row.effective_album_gain_steps),
            );
        }
        if r128 {
            let _ = write!(
                out,
                ",\"loudness_lufs\":{},\"loudness_range_lu\":{},\"true_peak\":{},\"true_peak_db\":{},\"effective_track_gain_db\":{},\"effective_track_gain_steps\":{},\"effective_album_gain_db\":{},\"effective_album_gain_steps\":{}",
                json_f64(row.loudness_lufs),
                json_f64(row.loudness_range_lu),
                json_f64(row.true_peak),
                json_f64(row.true_peak_db),
                json_f64(row.effective_track_gain_db),
                json_i32(row.effective_track_gain_steps),
                json_f64(row.effective_album_gain_db),
                json_i32(row.effective_album_gain_steps),
            );
        }
        out.push_str(",\"warnings\":[");
        for (warning_index, warning) in row.warnings.iter().enumerate() {
            if warning_index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(warning));
        }
        let _ = write!(
            out,
            "],\"error\":{}}}",
            json_string_opt(row.error.as_deref())
        );
    }
    out.push_str("],\"album\":");
    match album {
        Some(album) => {
            let _ = write!(
                out,
                "{{\"gain_db\":{},\"gain_steps\":{},\"peak\":{},\"min_gain\":{},\"max_gain\":{}",
                json_f64(Some(album.gain_db)),
                album.gain_steps,
                json_f64(Some(album.peak)),
                album.min_gain,
                album.max_gain
            );
            if target_volume_db.is_some() {
                let _ = write!(
                    out,
                    ",\"effective_gain_db\":{},\"effective_gain_steps\":{}",
                    json_f64(album.effective_gain_db),
                    json_i32(album.effective_gain_steps),
                );
            }
            if r128 {
                let _ = write!(
                    out,
                    ",\"loudness_lufs\":{},\"loudness_range_lu\":{},\"true_peak\":{},\"true_peak_db\":{},\"effective_gain_db\":{},\"effective_gain_steps\":{}",
                    json_f64(album.loudness_lufs),
                    json_f64(album.loudness_range_lu),
                    json_f64(album.true_peak),
                    json_f64(album.true_peak_db),
                    json_f64(album.effective_gain_db),
                    json_i32(album.effective_gain_steps),
                );
            }
            out.push('}');
        }
        None => out.push_str("null"),
    }
    out.push('}');
    out
}

/// Renderiza el documento CSV de resultados, incluida la fila `Album` final.
///
/// Las columnas de modo clásico se conservan tal cual; en R128 se añaden al
/// final `analysis_mode,loudness_lufs,loudness_range_lu,true_peak_db,target_lufs`.
#[must_use]
pub fn render_csv(
    rows: &[ExportRow],
    album: Option<&ExportAlbum>,
    analysis_mode: AnalysisMode,
    target_volume_db: Option<f64>,
    target_lufs: Option<f64>,
) -> String {
    let r128 = analysis_mode == AnalysisMode::EbuR128;
    let mut header = String::from(
        "path,status,track_gain_db,track_gain_steps,track_peak,min_gain,max_gain,album_gain_db,album_gain_steps,album_peak,album_min_gain,album_max_gain,undo_left,undo_right,undo_wrap,applied_steps,warnings,error",
    );
    if target_volume_db.is_some() {
        header.push_str(
            ",target_volume_db,effective_track_gain_db,effective_track_gain_steps,effective_album_gain_db,effective_album_gain_steps",
        );
    }
    header.push_str(",format");
    if r128 {
        header.push_str(",analysis_mode,loudness_lufs,loudness_range_lu,true_peak_db,target_lufs");
    }
    header.push('\n');
    let mut out = header;
    for row in rows {
        let _ = write!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            csv_field(&row.path),
            csv_field(&row.status),
            csv_f64(row.track_gain_db),
            csv_i32(row.track_gain_steps),
            csv_f64(row.track_peak),
            csv_i32(row.min_gain),
            csv_i32(row.max_gain),
            csv_f64(row.album_gain_db),
            csv_i32(row.album_gain_steps),
            csv_f64(row.album_peak),
            csv_i32(row.album_min_gain),
            csv_i32(row.album_max_gain),
            csv_i32(row.undo_left),
            csv_i32(row.undo_right),
            csv_bool(row.undo_wrap),
            csv_i32(row.applied_steps),
            csv_field(&row.warnings.join("; ")),
            csv_field(row.error.as_deref().unwrap_or("")),
        );
        if target_volume_db.is_some() {
            let _ = write!(
                out,
                ",{},{},{},{},{}",
                csv_f64(row.target_volume_db),
                csv_f64(row.effective_track_gain_db),
                csv_i32(row.effective_track_gain_steps),
                csv_f64(row.effective_album_gain_db),
                csv_i32(row.effective_album_gain_steps),
            );
        }
        let _ = write!(out, ",{}", csv_field(row.format.unwrap_or("")));
        if r128 {
            let _ = write!(
                out,
                ",r128,{},{},{},{}",
                csv_f64(row.loudness_lufs),
                csv_f64(row.loudness_range_lu),
                csv_f64(row.true_peak_db),
                csv_f64(target_lufs),
            );
        }
        out.push('\n');
    }
    if let Some(album) = album {
        let mut fields = vec![
            "Album".to_string(),
            "ok".to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            csv_f64(Some(album.gain_db)),
            album.gain_steps.to_string(),
            csv_f64(Some(album.peak)),
            album.min_gain.to_string(),
            album.max_gain.to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        if target_volume_db.is_some() {
            fields.push(csv_f64(target_volume_db));
            fields.push(String::new());
            fields.push(String::new());
            fields.push(csv_f64(album.effective_gain_db));
            fields.push(csv_i32(album.effective_gain_steps));
        }
        fields.push(String::new());
        if r128 {
            fields.push("r128".to_string());
            fields.push(csv_f64(album.loudness_lufs));
            fields.push(csv_f64(album.loudness_range_lu));
            fields.push(csv_f64(album.true_peak_db));
            fields.push(csv_f64(target_lufs));
        }
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn json_f64(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{number}"),
        _ => "null".to_string(),
    }
}

fn json_i32(value: Option<i32>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}

fn json_u32(value: Option<u32>) -> String {
    match value {
        Some(number) => number.to_string(),
        None => "null".to_string(),
    }
}

fn json_bool(value: Option<bool>) -> String {
    match value {
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
        None => "null".to_string(),
    }
}

fn json_string_opt(value: Option<&str>) -> String {
    match value {
        Some(value) => json_string(value),
        None => "null".to_string(),
    }
}

fn csv_field(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn csv_f64(value: Option<f64>) -> String {
    match value {
        Some(number) if number.is_finite() => format!("{number:.6}"),
        _ => String::new(),
    }
}

fn csv_i32(value: Option<i32>) -> String {
    value.map_or_else(String::new, |number| number.to_string())
}

fn csv_bool(value: Option<bool>) -> String {
    value.map_or_else(String::new, |flag| flag.to_string())
}

#[cfg(test)]
mod tests {
    use super::{ExportAlbum, ExportRow, render_csv, render_json};
    use mp3gain_core::AnalysisMode;

    fn sample_row() -> ExportRow {
        ExportRow {
            path: "c:/music/a, \"b\".mp3".to_string(),
            status: "ok".to_string(),
            format: Some("mp3"),
            track_gain_db: Some(-1.5),
            track_gain_steps: Some(-1),
            track_peak: Some(0.5),
            min_gain: Some(100),
            max_gain: Some(120),
            warnings: vec!["warn".to_string()],
            ..ExportRow::default()
        }
    }

    fn sample_album() -> ExportAlbum {
        ExportAlbum {
            gain_db: -2.0,
            gain_steps: -1,
            peak: 0.6,
            min_gain: 99,
            max_gain: 121,
            effective_gain_db: None,
            effective_gain_steps: None,
            loudness_lufs: None,
            loudness_range_lu: None,
            true_peak: None,
            true_peak_db: None,
        }
    }

    #[test]
    fn classic_json_has_schema_one_and_escapes_strings() {
        let json = render_json(
            "analyze",
            &[sample_row()],
            Some(&sample_album()),
            AnalysisMode::Classic,
            None,
            None,
        );
        assert!(json.starts_with("{\"schema_version\":1,\"command\":\"analyze\""));
        assert!(!json.contains("analysis_mode"));
        assert!(!json.contains("target_volume_db"));
        assert!(json.contains("c:/music/a, \\\"b\\\".mp3"));
        assert!(json.contains("\"album\":{\"gain_db\":-2"));
    }

    #[test]
    fn classic_csv_keeps_original_columns() {
        let csv = render_csv(
            &[sample_row()],
            Some(&sample_album()),
            AnalysisMode::Classic,
            None,
            None,
        );
        let header = csv.lines().next().expect("header");
        assert_eq!(
            header,
            "path,status,track_gain_db,track_gain_steps,track_peak,min_gain,max_gain,album_gain_db,album_gain_steps,album_peak,album_min_gain,album_max_gain,undo_left,undo_right,undo_wrap,applied_steps,warnings,error,format"
        );
        let row = csv.lines().nth(1).expect("row");
        assert!(row.starts_with("\"c:/music/a, \"\"b\"\".mp3\",ok,"));
        assert!(row.ends_with(",mp3"));
        assert_eq!(csv.matches("Album,ok").count(), 1);
    }

    #[test]
    fn r128_outputs_schema_two_and_extra_csv_columns() {
        let mut row = sample_row();
        row.loudness_lufs = Some(-18.2);
        row.loudness_range_lu = Some(3.5);
        row.true_peak = Some(0.9);
        row.true_peak_db = Some(-0.91);
        row.effective_track_gain_db = Some(0.2);
        row.effective_track_gain_steps = Some(0);
        let mut album = sample_album();
        album.loudness_lufs = Some(-17.8);
        album.loudness_range_lu = Some(4.0);
        album.true_peak = Some(0.95);
        album.true_peak_db = Some(-0.45);
        album.effective_gain_db = Some(0.2);
        album.effective_gain_steps = Some(0);
        let json = render_json(
            "analyze",
            &[row.clone()],
            Some(&album),
            AnalysisMode::EbuR128,
            None,
            Some(-18.0),
        );
        assert!(json.contains("\"schema_version\":2"));
        assert!(json.contains("\"analysis_mode\":\"r128\""));
        assert!(json.contains("\"target_lufs\":-18"));
        assert!(json.contains("\"loudness_lufs\":-18.2"));
        assert!(json.contains("\"true_peak_db\":-0.91"));
        assert!(json.contains("\"album\":{"));
        let csv = render_csv(
            &[row],
            Some(&album),
            AnalysisMode::EbuR128,
            None,
            Some(-18.0),
        );
        let header = csv.lines().next().expect("header");
        assert!(header.ends_with(
            ",format,analysis_mode,loudness_lufs,loudness_range_lu,true_peak_db,target_lufs"
        ));
        let album_row = csv.lines().last().expect("album row");
        assert!(album_row.starts_with("Album,ok"));
        assert!(album_row.contains(",r128,-17.800000,4.000000,-0.450000,-18.000000"));
    }
}
