//! Verificación del binario `mp3gain` contra los golden baselines versionados.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};
use tempfile::tempdir;

fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn repo_root() -> PathBuf {
    fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).expect("repo root")
}

fn normalize_output(bytes: &[u8], replacements: &[(String, String)]) -> Vec<u8> {
    let mut text = String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    for (from, to) in replacements {
        if !from.is_empty() {
            text = text.replace(from, to);
        }
    }
    text.into_bytes()
}

fn read_optional(golden_dir: &Path, field: &str) -> Vec<u8> {
    if field == "-" {
        return Vec::new();
    }
    fs::read(golden_dir.join(field)).unwrap_or_default()
}

const ANALYSIS_TOLERANCE: f64 = 0.01;

fn is_analysis_float_column(header: &str) -> bool {
    matches!(
        header,
        "dB gain" | "Max Amplitude" | "Album dB gain" | "Album Max Amplitude"
    )
}

fn compare_tabular_output(expected: &[u8], actual: &[u8]) -> Result<(), String> {
    let expected_text = String::from_utf8_lossy(expected);
    let actual_text = String::from_utf8_lossy(actual);
    let expected_lines: Vec<&str> = expected_text.lines().collect();
    let actual_lines: Vec<&str> = actual_text.lines().collect();
    if expected_lines.len() != actual_lines.len() {
        return Err(format!(
            "número de líneas distinto (esperado {}, actual {})",
            expected_lines.len(),
            actual_lines.len()
        ));
    }
    if expected_lines.is_empty() {
        return Ok(());
    }
    let headers: Vec<&str> = expected_lines[0].split('\t').collect();
    if expected_lines[0] != actual_lines[0] {
        return Err("cabecera distinta".to_string());
    }
    for (index, (expected_line, actual_line)) in expected_lines
        .iter()
        .zip(actual_lines.iter())
        .enumerate()
        .skip(1)
    {
        if expected_line == actual_line {
            continue;
        }
        let expected_fields: Vec<&str> = expected_line.split('\t').collect();
        let actual_fields: Vec<&str> = actual_line.split('\t').collect();
        if expected_fields.len() != headers.len() || actual_fields.len() != headers.len() {
            return Err(format!("línea {}: columnas distintas", index + 1));
        }
        for (column, (expected_field, actual_field)) in
            expected_fields.iter().zip(actual_fields.iter()).enumerate()
        {
            if expected_field == actual_field {
                continue;
            }
            let header = headers.get(column).copied().unwrap_or("");
            if is_analysis_float_column(header) {
                let expected_value = expected_field.parse::<f64>().map_err(|_| {
                    format!(
                        "línea {} columna {header}: valor esperado no numérico",
                        index + 1
                    )
                })?;
                let actual_value = actual_field.parse::<f64>().map_err(|_| {
                    format!(
                        "línea {} columna {header}: valor actual no numérico",
                        index + 1
                    )
                })?;
                let difference = (expected_value - actual_value).abs();
                if difference <= ANALYSIS_TOLERANCE {
                    continue;
                }
                return Err(format!(
                    "línea {} columna {header}: esperado {expected_field}, actual {actual_field} (diferencia {difference:.6})",
                    index + 1
                ));
            }
            return Err(format!(
                "línea {} columna {header}: esperado {expected_field:?}, actual {actual_field:?}",
                index + 1
            ));
        }
    }
    Ok(())
}

#[test]
fn cli_matches_all_phase3_golden_cases() {
    let root = repo_root();
    let corpus_root = root.join("tests/corpus");
    let golden_dir = root.join("tests/golden");
    let manifest = fs::read_to_string(golden_dir.join("manifest.tsv")).expect("manifest");
    let binary = Path::new(env!("CARGO_BIN_EXE_mp3gain"));
    let mut failures = Vec::new();
    let mut tested = 0usize;

    for line in manifest.lines().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 11 {
            failures.push(format!("línea de manifiesto inválida: {line}"));
            continue;
        }
        let case_id = cols[0];
        let fixture = corpus_root.join(cols[1]);
        let args = cols[2];
        let expected_exit: i32 = cols[3].parse().expect("exit_code");
        let expected_input_sha = cols[4];
        let expected_output_sha = cols[5];
        let expected_output_len: u64 = cols[6].parse().expect("output_len");
        let stdout_file = cols[7];
        let stderr_file = cols[9];

        let fixture_bytes = fs::read(&fixture).expect("fixture");
        let work = tempdir().expect("tempdir");
        let input_path = work.path().join("input.mp3");
        fs::write(&input_path, &fixture_bytes).expect("write input");

        let output = Command::new(binary)
            .args(args.split_whitespace())
            .arg(&input_path)
            .current_dir(work.path())
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("run mp3gain");

        let exit_code = output.status.code().unwrap_or(-1);
        let output_bytes = fs::read(&input_path).expect("read output");
        let actual_output_sha = sha256_hex(&output_bytes);
        let mut replacements = vec![
            (input_path.display().to_string(), "<FILE>".to_string()),
            (
                work.path().join("input.TMP").display().to_string(),
                "<TMP>".to_string(),
            ),
            ("input.mp3".to_string(), "<FILE>".to_string()),
            ("input.TMP".to_string(), "<TMP>".to_string()),
        ];
        replacements.sort_by_key(|entry| std::cmp::Reverse(entry.0.len()));
        let stdout = normalize_output(&output.stdout, &replacements);
        let stderr = normalize_output(&output.stderr, &replacements);
        let expected_stdout = read_optional(&golden_dir, stdout_file);
        let expected_stderr = read_optional(&golden_dir, stderr_file);

        let mut reasons = Vec::new();
        if sha256_hex(&fixture_bytes) != expected_input_sha {
            reasons.push("fixture distinto".to_string());
        }
        if exit_code != expected_exit {
            reasons.push(format!("exit esperado {expected_exit}, actual {exit_code}"));
        }
        if actual_output_sha != expected_output_sha {
            reasons.push(format!(
                "sha esperado {expected_output_sha}, actual {actual_output_sha}"
            ));
        }
        if output_bytes.len() as u64 != expected_output_len {
            reasons.push(format!(
                "len esperado {expected_output_len}, actual {}",
                output_bytes.len()
            ));
        }
        if stdout != expected_stdout {
            let is_analysis =
                case_id.starts_with("real_analyze_o__") || case_id.starts_with("real_peak_x_o__");
            let comparison = if is_analysis {
                compare_tabular_output(&expected_stdout, &stdout)
            } else {
                Err("contenido distinto".to_string())
            };
            if let Err(reason) = comparison {
                reasons.push(format!(
                    "stdout distinto ({reason})\n--- esperado ---\n{}\n--- actual ---\n{}\n--- fin ---",
                    String::from_utf8_lossy(&expected_stdout),
                    String::from_utf8_lossy(&stdout)
                ));
            }
        }
        if stderr != expected_stderr {
            reasons.push(format!(
                "stderr distinto\n--- esperado ---\n{:?}\n--- actual ---\n{:?}\n--- fin ---",
                String::from_utf8_lossy(&expected_stderr),
                String::from_utf8_lossy(&stderr)
            ));
        }
        tested += 1;
        if !reasons.is_empty() {
            let summary = reasons.join("; ");
            println!("FAIL {case_id}: {summary}");
            failures.push(format!("{case_id}: {summary}"));
        }
    }

    assert!(
        failures.is_empty(),
        "{} de {tested} casos golden fallaron:\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!("Golden CLI verificados: {tested} casos coinciden");
}
