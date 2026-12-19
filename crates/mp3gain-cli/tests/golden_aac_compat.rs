//! Verificación del binario `mp3gain` contra los golden baselines AAC/MP4.
//!
//! Los archivos AAC llevan extensión propia (`.m4a`, `.mp4`, `.m4p`, `.bin`) y
//! el hash de salida normaliza los timestamps de `mvhd`/`tkhd`/`mdhd`, igual
//! que el harness de captura del oráculo AACGain.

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

fn read_be_u32(data: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = data.get(offset..end)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_be_u64(data: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = data.get(offset..end)?;
    Some(u64::from_be_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn zero_full_box_times(data: &mut [u8], payload_start: usize, payload_end: usize) {
    let Some(&version) = data.get(payload_start) else {
        return;
    };
    if payload_start + 4 > payload_end {
        return;
    }
    let (creation_start, modification_start, width) = if version == 1 {
        (payload_start + 4, payload_start + 12, 8)
    } else {
        (payload_start + 4, payload_start + 8, 4)
    };
    for start in [creation_start, modification_start] {
        if let Some(slice) = data.get_mut(start..start.saturating_add(width)) {
            slice.fill(0);
        }
    }
}

fn normalize_mp4_boxes(data: &mut [u8], start: usize, end: usize) {
    let mut offset = start;
    while offset + 8 <= end {
        let Some(size32) = read_be_u32(data, offset) else {
            break;
        };
        let box_type = [
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ];
        let box_size = if size32 == 1 {
            match read_be_u64(data, offset + 8).and_then(|v| usize::try_from(v).ok()) {
                Some(size) if size >= 16 => size,
                _ => break,
            }
        } else if size32 == 0 {
            end - offset
        } else {
            match usize::try_from(size32) {
                Ok(size) => size,
                Err(_) => break,
            }
        };
        if box_size < 8 {
            break;
        }
        let Some(box_end) = offset.checked_add(box_size) else {
            break;
        };
        if box_end > end {
            break;
        }
        let payload_start = offset + if size32 == 1 { 16 } else { 8 };
        match &box_type {
            b"moov" | b"trak" | b"mdia" => normalize_mp4_boxes(data, payload_start, box_end),
            b"mvhd" | b"tkhd" | b"mdhd" => zero_full_box_times(data, payload_start, box_end),
            _ => {}
        }
        offset = box_end;
    }
}

fn normalize_mp4_timestamps(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    let end = out.len();
    normalize_mp4_boxes(&mut out, 0, end);
    out
}

fn is_mp4_like_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("m4a")
                || ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("m4p")
        })
}

fn golden_input_name(fixture_path: &Path) -> String {
    let extension = fixture_path
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .unwrap_or("mp3");
    format!("input.{extension}")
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
fn cli_matches_all_aac_compat_golden_cases() {
    let root = repo_root();
    let corpus_root = root.join("tests/corpus");
    let golden_dir = root.join("tests/golden-aac");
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
        let input_name = golden_input_name(&fixture);
        let input_path = work.path().join(&input_name);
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
        let actual_output_sha = if is_mp4_like_path(&fixture) {
            sha256_hex(&normalize_mp4_timestamps(&output_bytes))
        } else {
            sha256_hex(&output_bytes)
        };
        let mut replacements = vec![
            (input_path.display().to_string(), "<FILE>".to_string()),
            (
                work.path().join("input.TMP").display().to_string(),
                "<TMP>".to_string(),
            ),
            (input_name, "<FILE>".to_string()),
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
                case_id.starts_with("aac_analyze_o__") || case_id.starts_with("aac_peak_x_o__");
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
        "{} de {tested} casos golden AAC fallaron:\n{}",
        failures.len(),
        failures.join("\n")
    );
    println!("Golden CLI AAC verificados: {tested} casos coinciden");
}

fn run_cli_case(binary: &Path, args: &[&str], work: &Path) -> std::process::Output {
    Command::new(binary)
        .args(args)
        .current_dir(work)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run mp3gain")
}

#[test]
fn compat_aac_mixed_mp3_aac_album_matches_oracle() {
    let root = repo_root();
    let corpus_root = root.join("tests/corpus");
    let binary = Path::new(env!("CARGO_BIN_EXE_mp3gain"));
    let work = tempdir().expect("tempdir");
    let mp3_path = work.path().join("mixed.mp3");
    let aac_path = work.path().join("mixed.m4a");
    fs::copy(
        corpus_root.join("real/mpeg1_44100_stereo_cbr_128.mp3"),
        &mp3_path,
    )
    .expect("copy mp3");
    fs::copy(
        corpus_root.join("aac/aac_stereo_44100_lc_128k.m4a"),
        &aac_path,
    )
    .expect("copy aac");
    let mp3_arg = mp3_path.to_string_lossy().into_owned();
    let aac_arg = aac_path.to_string_lossy().into_owned();

    let output = run_cli_case(
        binary,
        &["-q", "-s", "s", "-o", &mp3_arg, &aac_arg],
        work.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "stdout: {stdout}");
    let check_row =
        |line: &str, name: &str, db: f64, amplitude: f64, max_gain: &str, min_gain: &str| {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields.len(), 6, "line: {line}");
            assert_eq!(fields[0], name, "line: {line}");
            assert_eq!(fields[1], "-6", "line: {line}");
            let actual_db: f64 = fields[2].parse().expect("db");
            assert!((actual_db - db).abs() <= 0.01, "line: {line}");
            let actual_amp: f64 = fields[3].parse().expect("amp");
            assert!((actual_amp - amplitude).abs() <= 0.01, "line: {line}");
            assert_eq!(fields[4], max_gain, "line: {line}");
            assert_eq!(fields[5], min_gain, "line: {line}");
        };
    check_row(lines[1], &mp3_arg, -8.34, 16_722.539_062, "210", "132");
    check_row(lines[2], &aac_arg, -8.85, 28_957.867_188, "187", "106");
    check_row(lines[3], "\"Album\"", -8.84, 28_957.867_188, "210", "106");
}

#[test]
fn compat_aac_ignores_s_i_and_w_switches() {
    let root = repo_root();
    let corpus_root = root.join("tests/corpus");
    let binary = Path::new(env!("CARGO_BIN_EXE_mp3gain"));
    let base = fs::read(corpus_root.join("aac/aac_stereo_44100_lc_128k.m4a")).expect("base");

    let work = tempdir().expect("tempdir");
    let direct = work.path().join("direct.m4a");
    fs::write(&direct, &base).expect("write");
    let direct_arg = direct.to_string_lossy().into_owned();
    let output = run_cli_case(
        binary,
        &["-q", "-s", "i", "-g", "5", &direct_arg],
        work.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&direct).expect("read direct");
    assert_eq!(bytes.len(), 33_855);
    assert_eq!(
        sha256_hex(&normalize_mp4_timestamps(&bytes)),
        "2c896ecc10365844ad7d81c03f83ff1a2158e3b20f29c85c05301985f2c75063"
    );

    let wrap = work.path().join("wrap.m4a");
    fs::write(&wrap, &base).expect("write");
    let wrap_arg = wrap.to_string_lossy().into_owned();
    let before = fs::read(&wrap).expect("before");
    let output = run_cli_case(
        binary,
        &["-q", "-s", "s", "-g", "200", "-w", &wrap_arg],
        work.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "failed to modify gain\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "Error: Wrap while modifying gain.\n"
    );
    assert_eq!(fs::read(&wrap).expect("after"), before);

    let surround = work.path().join("surround.m4a");
    fs::copy(corpus_root.join("aac/aac_5_1_44100_lc_256k.m4a"), &surround).expect("copy surround");
    let surround_arg = surround.to_string_lossy().into_owned();
    let output = run_cli_case(
        binary,
        &["-q", "-s", "s", "-l", "0", "5", &surround_arg],
        work.path(),
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n");
    assert!(
        stderr.contains("individual channel adjustments are only supported on"),
        "stderr: {stderr}"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "failed to modify gain\n"
    );

    let stereo_left = work.path().join("stereo_left.m4a");
    fs::write(&stereo_left, &base).expect("write");
    let stereo_arg = stereo_left.to_string_lossy().into_owned();
    let before = fs::read(&stereo_left).expect("before stereo");
    let output = run_cli_case(
        binary,
        &["-q", "-s", "s", "-l", "0", "5", &stereo_arg],
        work.path(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_ne!(fs::read(&stereo_left).expect("after stereo"), before);
}

#[test]
fn compat_aac_preserves_timestamps_with_p() {
    let root = repo_root();
    let corpus_root = root.join("tests/corpus");
    let binary = Path::new(env!("CARGO_BIN_EXE_mp3gain"));
    let work = tempdir().expect("tempdir");
    let path = work.path().join("times.m4a");
    fs::copy(corpus_root.join("aac/aac_stereo_44100_lc_128k.m4a"), &path).expect("copy");
    let fixed = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    let file = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open");
    file.set_modified(fixed).expect("set modified");
    drop(file);
    let path_arg = path.to_string_lossy().into_owned();
    let output = run_cli_case(
        binary,
        &["-q", "-s", "s", "-g", "5", "-p", &path_arg],
        work.path(),
    );
    assert_eq!(output.status.code(), Some(0));
    let modified = fs::metadata(&path)
        .expect("meta")
        .modified()
        .expect("mtime");
    let difference = modified
        .duration_since(fixed)
        .unwrap_or_else(|error| error.duration());
    assert!(
        difference < std::time::Duration::from_secs(2),
        "timestamp no preservado: {difference:?}"
    );
}
