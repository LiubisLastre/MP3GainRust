//! Pruebas de integración de los subcomandos modernos de la CLI.

use std::fs;
use std::path::{Path, PathBuf};

use mp3gain_cli::{CliEnv, run};
use tempfile::tempdir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join(name)
}

fn run_cli(args: &[&str]) -> (i32, String, String) {
    let mut full = vec!["mp3gain".to_string()];
    full.extend(args.iter().map(|arg| (*arg).to_string()));
    let mut stdin: &[u8] = b"";
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut env = CliEnv {
        stdin: &mut stdin,
        stdout: &mut stdout,
        stderr: &mut stderr,
        interactive: false,
    };
    let code = run(&full, &mut env);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

#[test]
fn analyze_json_has_versioned_schema_and_csv_album_row() {
    let path = fixture("fixtures/cbr_128_stereo_44100_ape_id3v1.mp3");
    let path_text = path.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"schema_version\":1"));
    assert!(stdout.contains("\"command\":\"analyze\""));
    assert!(stdout.contains("\"status\":\"ok\""));
    assert!(stdout.contains("\"track_peak\":"));

    let (code, stdout, _stderr) = run_cli(&["analyze", "--csv", "--album", &path_text]);
    assert_eq!(code, 0);
    assert!(stdout.contains("path,status,track_gain_db"));
    assert!(stdout.contains("Album,ok"));
}

#[test]
fn dry_run_does_not_modify_file() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("track.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let original = fs::read(&path).expect("read");
    let path_text = path.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["apply", "--dry-run", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(stdout.contains("\"status\":\"planned\""));
    assert_eq!(fs::read(&path).expect("read after"), original);
}

#[test]
fn apply_with_backup_and_undo_restores_audio() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("track.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let original = fs::read(&path).expect("read");
    let path_text = path.display().to_string();

    let (code, stdout, stderr) = run_cli(&[
        "apply",
        "--yes",
        "--backup",
        "--tag-format",
        "ape",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"status\":\"applied\""));
    assert!(stdout.contains("backup created"));
    let backup = dir.path().join("track.mp3.mp3gain-backup");
    assert_eq!(fs::read(&backup).expect("backup"), original);

    let (code, show, _stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(show.contains("\"undo_left\":6"), "show: {show}");

    let (code, undo_out, stderr) = run_cli(&["undo", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(undo_out.contains("\"status\":\"undone\""));
    let after = fs::read(&path).expect("read after undo");
    assert!(after.len() >= original.len());
    assert_eq!(&after[..original.len()], original.as_slice());
}

#[test]
fn tag_set_show_delete_round_trip() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("base.mp3");
    fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &path).expect("copy");
    let path_text = path.display().to_string();

    let (code, stdout, stderr) = run_cli(&[
        "tag",
        "set",
        "--yes",
        "--tag-format",
        "ape",
        "--track-gain=-1.5",
        "--track-peak=0.5",
        "--min-max=100,120",
        "--undo=2,2,N",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(stdout.contains("\"status\":\"updated\""));

    let (code, show, _stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(show.contains("\"track_gain_db\":-1.5"), "show: {show}");
    assert!(show.contains("\"track_peak\":0.5"));
    assert!(show.contains("\"min_gain\":100"));
    assert!(show.contains("\"max_gain\":120"));
    assert!(show.contains("\"undo_left\":2"));

    let (code, deleted, stderr) = run_cli(&["tag", "delete", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(deleted.contains("\"status\":\"deleted\""));

    let (code, show, _stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(show.contains("\"track_gain_db\":null"), "show: {show}");
}

#[test]
fn exit_codes_distinguish_usage_error_and_partial_success() {
    let dir = tempdir().expect("tempdir");
    let good = dir.path().join("good.mp3");
    fs::copy(fixture("fixtures/cbr_128_stereo_44100.mp3"), &good).expect("copy");
    let bad = fixture("fixtures/not_mp3.bin");

    let (code, _stdout, _stderr) = run_cli(&["analyze"]);
    assert_eq!(code, 2);
    let (code, _stdout, _stderr) =
        run_cli(&["analyze", "--unknown-option", &good.display().to_string()]);
    assert_eq!(code, 2);
    let (code, _stdout, _stderr) = run_cli(&["apply", "--yes", &bad.display().to_string()]);
    assert_eq!(code, 1);
    let (code, stdout, _stderr) = run_cli(&[
        "analyze",
        "--json",
        &good.display().to_string(),
        &bad.display().to_string(),
    ]);
    assert_eq!(code, 3);
    assert!(stdout.contains("\"status\":\"error\""));
    assert!(stdout.contains("\"status\":\"ok\""));
}

#[test]
fn help_and_version_support_spanish() {
    let (code, stdout, _stderr) = run_cli(&["help", "--lang=es"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("interfaz de línea de comandos moderna"));
    let (code, stdout, _stderr) = run_cli(&["version", "--lang=en"]);
    assert_eq!(code, 0);
    assert!(stdout.contains(&format!("mp3gain {}", env!("CARGO_PKG_VERSION"))));
}

#[test]
fn jobs_above_recommended_warns_on_stderr_without_changing_output() {
    let path = fixture("fixtures/cbr_128_stereo_44100_ape_id3v1.mp3");
    let path_text = path.display().to_string();
    let detected = mp3gain_engine::logical_processors();
    let recommended = mp3gain_engine::recommended_jobs_for(detected);
    let over = recommended + 1;
    let over_text = over.to_string();
    let (code, stdout, stderr) = run_cli(&[
        "analyze",
        "--lang=en",
        "--json",
        "--jobs",
        &over_text,
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"status\":\"ok\""), "stdout: {stdout}");
    assert!(stderr.contains("warning:"), "stderr: {stderr}");
    assert!(stderr.contains(&over_text), "stderr: {stderr}");
    assert!(
        stderr.contains(&recommended.to_string()),
        "stderr: {stderr}"
    );
    assert!(stderr.contains(&detected.to_string()), "stderr: {stderr}");

    let (code, stdout, stderr) = run_cli(&["analyze", "--lang=en", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"status\":\"ok\""), "stdout: {stdout}");
    assert!(!stderr.contains("warning:"), "stderr: {stderr}");

    let too_many = (detected + 1).to_string();
    let (code, stdout, stderr) = run_cli(&[
        "analyze",
        "--lang=en",
        "--json",
        "--jobs",
        &too_many,
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"status\":\"ok\""), "stdout: {stdout}");
    assert!(
        stderr.contains("detected logical processors"),
        "stderr: {stderr}"
    );
}

#[test]
fn compatibility_mode_can_be_forced_with_flag() {
    let path = fixture("fixtures/cbr_128_stereo_44100_ape_id3v1.mp3");
    let (code, stdout, _stderr) = run_cli(&[
        "--compat",
        "-q",
        "-s",
        "c",
        "-o",
        &path.display().to_string(),
    ]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("File\tMP3 gain\tdB gain"));
    assert!(stdout.contains("\t-2\t-3.456789\t"));
}

#[test]
fn target_volume_adds_effective_fields_only_when_requested() {
    let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let path_text = path.display().to_string();

    let (code, stdout, _stderr) = run_cli(&["analyze", "--album", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(!stdout.contains("target_volume_db"));

    let (code, stdout, _stderr) = run_cli(&[
        "analyze",
        "--album",
        "--target-volume=95",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout}");
    assert!(
        stdout.contains("\"target_volume_db\":95"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("\"effective_track_gain_db\":"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("\"effective_track_gain_steps\":"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("\"effective_album_gain_db\":"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("\"effective_gain_db\":"),
        "stdout: {stdout}"
    );

    let (code, csv, _stderr) = run_cli(&[
        "analyze",
        "--album",
        "--target-volume=95",
        "--csv",
        &path_text,
    ]);
    assert_eq!(code, 0);
    assert!(csv.contains("target_volume_db,effective_track_gain_db"));
    assert!(csv.contains("Album,ok"));

    let (code, _stdout, stderr) = run_cli(&["analyze", "--target-volume=200", &path_text]);
    assert_eq!(code, 2);
    assert!(stderr.contains("error:"));
}

#[test]
fn apply_target_volume_changes_planned_steps() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("track.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let path_text = path.display().to_string();

    let (code, default_out, _stderr) = run_cli(&["apply", "--dry-run", "--json", &path_text]);
    assert_eq!(code, 0);
    let default_steps = extract_json_i32(&default_out, "applied_steps");

    let (code, target_out, _stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--target-volume=95",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0);
    assert!(target_out.contains("\"target_volume_db\":95"));
    let target_steps = extract_json_i32(&target_out, "applied_steps");
    assert_ne!(default_steps, target_steps);
}

fn extract_json_i32(text: &str, field: &str) -> i32 {
    let marker = format!("\"{field}\":");
    let start = text.find(&marker).expect("campo json") + marker.len();
    let rest = &text[start..];
    let end = rest.find([',', '}']).expect("fin de campo");
    rest[..end].parse::<i32>().expect("entero json")
}

fn aac_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/aac")
        .join(name)
}

#[test]
fn aac_analyze_json_and_csv_expose_format_and_stream_fields() {
    let path = aac_fixture("aac_stereo_44100_lc_128k.m4a");
    let path_text = path.display().to_string();

    let (code, stdout, stderr) = run_cli(&["analyze", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"schema_version\":1"));
    assert!(stdout.contains("\"format\":\"aac\""), "stdout: {stdout}");
    assert!(stdout.contains("\"codec\":\"aac-lc\""), "stdout: {stdout}");
    assert!(stdout.contains("\"channels\":2"), "stdout: {stdout}");
    assert!(
        stdout.contains("\"sample_rate_hz\":44100"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("\"track_gain_steps\":-6"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("\"min_gain\":106"), "stdout: {stdout}");
    assert!(stdout.contains("\"max_gain\":187"), "stdout: {stdout}");

    let (code, csv, stderr) = run_cli(&["analyze", "--csv", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let header = csv.lines().next().expect("header");
    assert!(header.ends_with(",format"), "header: {header}");
    let row = csv.lines().nth(1).expect("row");
    assert!(row.ends_with(",aac"), "row: {row}");

    let mp3 = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let mp3_text = mp3.display().to_string();
    let (code, mp3_json, _stderr) = run_cli(&["analyze", "--json", &mp3_text]);
    assert_eq!(code, 0);
    assert!(mp3_json.contains("\"format\":\"mp3\""), "json: {mp3_json}");
    assert!(mp3_json.contains("\"codec\":null"), "json: {mp3_json}");
    let (code, mp3_csv, _stderr) = run_cli(&["analyze", "--csv", &mp3_text]);
    assert_eq!(code, 0);
    assert!(mp3_csv.lines().nth(1).expect("row").ends_with(",mp3"));

    let surround = aac_fixture("aac_5_1_44100_lc_256k.m4a");
    let surround_text = surround.display().to_string();
    let (code, surround_json, _stderr) = run_cli(&["analyze", "--json", &surround_text]);
    assert_eq!(code, 0);
    assert!(
        surround_json.contains("\"channels\":6"),
        "json: {surround_json}"
    );
    assert!(surround_json.contains("\"sample_rate_hz\":44100"));
}

#[test]
fn mixed_mp3_aac_album_analyze_json_includes_both_formats() {
    let mp3 = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let aac = aac_fixture("aac_stereo_44100_lc_128k.m4a");
    let mp3_text = mp3.display().to_string();
    let aac_text = aac.display().to_string();

    let (code, stdout, stderr) = run_cli(&["analyze", "--album", "--json", &mp3_text, &aac_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"format\":\"mp3\""), "stdout: {stdout}");
    assert!(stdout.contains("\"format\":\"aac\""), "stdout: {stdout}");
    assert!(stdout.contains("\"album\":"), "stdout: {stdout}");
    assert!(stdout.contains("\"gain_steps\":-6"), "stdout: {stdout}");
    assert!(stdout.contains("\"min_gain\":106"), "stdout: {stdout}");
    assert!(stdout.contains("\"max_gain\":210"), "stdout: {stdout}");

    let (code, csv, stderr) = run_cli(&["analyze", "--album", "--csv", &mp3_text, &aac_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(csv.lines().any(|line| line.ends_with(",mp3")), "csv: {csv}");
    assert!(csv.lines().any(|line| line.ends_with(",aac")), "csv: {csv}");
    assert!(csv.contains("Album,ok"), "csv: {csv}");
    let header = csv.lines().next().expect("header");
    assert!(header.ends_with(",format"), "header: {header}");
}

#[test]
fn aac_apply_backs_up_by_default_and_no_backup_disables_it() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("track.m4a");
    let original = fs::read(aac_fixture("aac_stereo_44100_lc_128k.m4a")).expect("fixture");
    fs::write(&path, &original).expect("write");
    let path_text = path.display().to_string();

    let (code, stdout, stderr) = run_cli(&["apply", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(
        stdout.contains("\"status\":\"applied\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("\"format\":\"aac\""), "stdout: {stdout}");
    assert!(stdout.contains("\"codec\":\"aac-lc\""), "stdout: {stdout}");
    assert!(stdout.contains("\"channels\":2"), "stdout: {stdout}");
    assert!(
        stdout.contains("\"sample_rate_hz\":44100"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("backup created"), "stdout: {stdout}");
    assert!(stdout.contains("AAC undo is not bit-exact"));
    let backup = dir.path().join("track.m4a.mp3gain-backup");
    assert_eq!(fs::read(&backup).expect("backup"), original);
    assert_ne!(fs::read(&path).expect("modified"), original);

    let no_backup = dir.path().join("track2.m4a");
    fs::write(&no_backup, &original).expect("write");
    let no_backup_text = no_backup.display().to_string();
    let (code, stdout, stderr) =
        run_cli(&["apply", "--yes", "--no-backup", "--json", &no_backup_text]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(
        stdout.contains("\"status\":\"applied\""),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("backup created"), "stdout: {stdout}");
    assert!(stdout.contains("AAC undo is not bit-exact"));
    assert!(!dir.path().join("track2.m4a.mp3gain-backup").exists());

    let (code, undo_out, stderr) = run_cli(&["undo", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stdout: {undo_out} stderr: {stderr}");
    assert!(
        undo_out.contains("\"status\":\"undone\""),
        "out: {undo_out}"
    );
    assert!(undo_out.contains("AAC undo is not bit-exact"));
    assert!(undo_out.contains("backup created"), "out: {undo_out}");
    assert!(dir.path().join("track.m4a.mp3gain-backup.1").exists());

    let (code, undo_out, stderr) =
        run_cli(&["undo", "--yes", "--no-backup", "--json", &no_backup_text]);
    assert_eq!(code, 0, "stdout: {undo_out} stderr: {stderr}");
    assert!(undo_out.contains("\"status\":\"undone\""));
    assert!(!undo_out.contains("backup created"));
    assert!(!dir.path().join("track2.m4a.mp3gain-backup").exists());
}

#[test]
fn aac_tag_format_rules_and_tag_round_trip() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("tags.m4a");
    let original = fs::read(aac_fixture("aac_stereo_44100_lc_128k.m4a")).expect("fixture");
    fs::write(&path, &original).expect("write");
    let path_text = path.display().to_string();

    let (code, _stdout, stderr) = run_cli(&["apply", "--yes", "--tag-format=ape", &path_text]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("not supported for AAC"), "stderr: {stderr}");
    assert_eq!(fs::read(&path).expect("unchanged"), original);

    let (code, _stdout, stderr) = run_cli(&[
        "apply",
        "--yes",
        "--tag-format=id3v2",
        "--lang=es",
        &path_text,
    ]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.contains("archivos AAC"), "stderr: {stderr}");
    assert_eq!(fs::read(&path).expect("unchanged"), original);

    let (code, stdout, stderr) = run_cli(&[
        "tag",
        "set",
        "--yes",
        "--json",
        "--track-gain=-1.5",
        "--track-peak=0.5",
        "--min-max=100,120",
        "--undo=2,2,N",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(
        stdout.contains("\"status\":\"updated\""),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("\"format\":\"aac\""), "stdout: {stdout}");
    assert!(stdout.contains("backup created"), "stdout: {stdout}");
    assert!(dir.path().join("tags.m4a.mp3gain-backup").exists());

    let (code, show, stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(show.contains("\"track_gain_db\":-1.5"), "show: {show}");
    assert!(show.contains("\"track_peak\":0.5"), "show: {show}");
    assert!(show.contains("\"min_gain\":100"), "show: {show}");
    assert!(show.contains("\"max_gain\":120"), "show: {show}");
    assert!(show.contains("\"undo_left\":2"), "show: {show}");
    assert!(show.contains("\"format\":\"aac\""), "show: {show}");
    assert!(show.contains("\"codec\":\"aac-lc\""), "show: {show}");
    assert!(show.contains("\"sample_rate_hz\":44100"), "show: {show}");

    let (code, deleted, stderr) = run_cli(&[
        "tag",
        "delete",
        "--yes",
        "--no-backup",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {deleted} stderr: {stderr}");
    assert!(deleted.contains("\"status\":\"deleted\""), "out: {deleted}");
    assert!(!deleted.contains("backup created"), "out: {deleted}");
    assert!(!dir.path().join("tags.m4a.mp3gain-backup.1").exists());

    let (code, show, _stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(show.contains("\"track_gain_db\":null"), "show: {show}");

    let (code, stdout, stderr) = run_cli(&[
        "apply",
        "--yes",
        "--no-backup",
        "--tag-format=none",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(
        stdout.contains("\"status\":\"applied\""),
        "stdout: {stdout}"
    );
}

#[test]
fn aac_rejections_and_localized_errors() {
    let alac = aac_fixture("alac_stereo_44100.m4a");
    let alac_text = alac.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", &alac_text]);
    assert_eq!(code, 1);
    assert!(stdout.contains("\"status\":\"error\""), "stdout: {stdout}");
    assert!(
        stdout.contains("\"error\":\"Apple Lossless (ALAC) files are not supported\""),
        "stdout: {stdout}"
    );
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", "--lang=es", &alac_text]);
    assert_eq!(code, 1);
    assert!(
        stdout.contains("Los archivos Apple Lossless (ALAC) no están soportados"),
        "stdout: {stdout}"
    );

    let drm = aac_fixture("drm_fake.m4p");
    let drm_text = drm.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", &drm_text]);
    assert_eq!(code, 1);
    assert!(
        stdout.contains("DRM protected AAC/MP4 files are not supported"),
        "stdout: {stdout}"
    );

    let multi = aac_fixture("multi_audio.m4a");
    let multi_text = multi.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", &multi_text]);
    assert_eq!(code, 1);
    assert!(
        stdout.contains("the file must contain a single audio track"),
        "stdout: {stdout}"
    );

    let not_mp4 = aac_fixture("not_mp4.bin");
    let not_mp4_text = not_mp4.display().to_string();
    let (code, stdout, _stderr) = run_cli(&["analyze", "--json", &not_mp4_text]);
    assert_eq!(code, 1);
    assert!(
        stdout.contains("no valid MP3 frames found"),
        "stdout: {stdout}"
    );
}

#[test]
fn mixed_album_apply_backs_up_only_aac_by_default() {
    let dir = tempdir().expect("tempdir");
    let mp3_path = dir.path().join("mixed.mp3");
    let aac_path = dir.path().join("mixed.m4a");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &mp3_path).expect("copy mp3");
    fs::copy(aac_fixture("aac_stereo_44100_lc_128k.m4a"), &aac_path).expect("copy aac");
    let mp3_text = mp3_path.display().to_string();
    let aac_text = aac_path.display().to_string();

    let (code, stdout, stderr) =
        run_cli(&["apply", "--yes", "--album", "--json", &mp3_text, &aac_text]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(stdout.contains("\"format\":\"mp3\""), "stdout: {stdout}");
    assert!(stdout.contains("\"format\":\"aac\""), "stdout: {stdout}");
    assert_eq!(
        stdout.matches("\"status\":\"applied\"").count(),
        2,
        "stdout: {stdout}"
    );
    assert_eq!(
        stdout.matches("backup created").count(),
        1,
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("AAC undo is not bit-exact"),
        "stdout: {stdout}"
    );
    assert!(!dir.path().join("mixed.mp3.mp3gain-backup").exists());
    assert!(dir.path().join("mixed.m4a.mp3gain-backup").exists());
}

#[test]
fn r128_analyze_emits_schema2_fields_and_csv_columns() {
    let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let path_text = path.display().to_string();

    let (code, classic, _stderr) = run_cli(&["analyze", "--json", &path_text]);
    assert_eq!(code, 0);
    assert!(classic.contains("\"schema_version\":1"), "out: {classic}");
    assert!(!classic.contains("analysis_mode"), "out: {classic}");
    assert!(!classic.contains("loudness_lufs"), "out: {classic}");

    let (code, preset_classic, _stderr) =
        run_cli(&["analyze", "--preset=classic", "--json", &path_text]);
    assert_eq!(code, 0);
    assert_eq!(
        preset_classic, classic,
        "classic preset must not change output"
    );
    let (code, mode_classic, _stderr) =
        run_cli(&["analyze", "--analysis-mode=classic", "--json", &path_text]);
    assert_eq!(code, 0);
    assert_eq!(mode_classic, classic, "classic mode must not change output");

    let (code, r128, stderr) = run_cli(&["analyze", "--preset=replaygain2", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(r128.contains("\"schema_version\":2"), "out: {r128}");
    assert!(r128.contains("\"analysis_mode\":\"r128\""), "out: {r128}");
    assert!(r128.contains("\"target_lufs\":-18"), "out: {r128}");
    assert!(r128.contains("\"loudness_lufs\":"), "out: {r128}");
    assert!(!r128.contains("\"loudness_lufs\":null"), "out: {r128}");
    assert!(r128.contains("\"loudness_range_lu\":"), "out: {r128}");
    assert!(r128.contains("\"true_peak\":"), "out: {r128}");
    assert!(!r128.contains("\"true_peak\":null"), "out: {r128}");
    assert!(r128.contains("\"true_peak_db\":"), "out: {r128}");
    assert!(r128.contains("\"effective_track_gain_db\":"), "out: {r128}");
    assert!(
        r128.contains("\"effective_track_gain_steps\":"),
        "out: {r128}"
    );

    let (code, custom, stderr) = run_cli(&[
        "analyze",
        "--analysis-mode=r128",
        "--target-lufs=-23",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(custom.contains("\"target_lufs\":-23"), "out: {custom}");
    let rg2_steps = extract_json_i32(&r128, "effective_track_gain_steps");
    let custom_steps = extract_json_i32(&custom, "effective_track_gain_steps");
    assert_ne!(rg2_steps, custom_steps, "target loudness must shift gain");

    let (code, streaming, stderr) =
        run_cli(&["analyze", "--preset=streaming", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        streaming.contains("\"target_lufs\":-14"),
        "out: {streaming}"
    );
    let (code, override_target, stderr) = run_cli(&[
        "analyze",
        "--preset=replaygain2",
        "--target-lufs=-15",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        override_target.contains("\"target_lufs\":-15"),
        "out: {override_target}"
    );

    let (code, album, stderr) = run_cli(&[
        "analyze",
        "--preset=broadcast",
        "--album",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(album.contains("\"loudness_lufs\":"), "out: {album}");
    assert!(album.contains("\"effective_gain_db\":"), "out: {album}");
    assert!(album.contains("\"effective_gain_steps\":"), "out: {album}");

    let (code, csv, stderr) = run_cli(&[
        "analyze",
        "--preset=broadcast",
        "--album",
        "--csv",
        &path_text,
    ]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let header = csv.lines().next().expect("header");
    assert!(
        header.ends_with(
            ",format,analysis_mode,loudness_lufs,loudness_range_lu,true_peak_db,target_lufs"
        ),
        "header: {header}"
    );
    let row = csv.lines().nth(1).expect("row");
    assert!(row.contains(",r128,"), "row: {row}");
    assert!(
        csv.lines().any(|line| line.starts_with("Album,ok")),
        "csv: {csv}"
    );

    let (code, human, stderr) =
        run_cli(&["analyze", "--preset=broadcast", "--lang=es", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(human.contains("modo de análisis: r128"), "human: {human}");
    assert!(human.contains("sonoridad:"), "human: {human}");
    assert!(human.contains("pico real:"), "human: {human}");
    assert!(human.contains("sonoridad objetivo:"), "human: {human}");
}

#[test]
fn analysis_option_conflicts_are_usage_errors() {
    let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let path_text = path.display().to_string();
    let cases: &[&[&str]] = &[
        &[
            "analyze",
            "--analysis-mode=classic",
            "--target-lufs=-18",
            &path_text,
        ],
        &[
            "analyze",
            "--analysis-mode=r128",
            "--target-volume=89",
            &path_text,
        ],
        &[
            "analyze",
            "--preset=replaygain2",
            "--analysis-mode=classic",
            &path_text,
        ],
        &[
            "analyze",
            "--preset=broadcast",
            "--target-volume=89",
            &path_text,
        ],
        &["analyze", "--preset=unknown", &path_text],
        &["analyze", "--target-lufs=-31", &path_text],
        &["analyze", "--analysis-mode=foo", &path_text],
        &["undo", "--preset=replaygain2", &path_text],
        &["tag", "show", "--target-lufs=-18", &path_text],
        &["tag", "set", "--analysis-mode=r128", &path_text],
    ];
    for args in cases {
        let (code, _stdout, stderr) = run_cli(args);
        assert_eq!(code, 2, "args: {args:?} stderr: {stderr}");
        assert!(
            stderr.starts_with("error:"),
            "args: {args:?} stderr: {stderr}"
        );
    }
}

#[test]
fn r128_apply_writes_true_peak_tags_and_undo_restores() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("r128.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let original = fs::read(&path).expect("read");
    let path_text = path.display().to_string();

    let (code, stdout, stderr) = run_cli(&[
        "apply",
        "--yes",
        "--analysis-mode=r128",
        "--tag-format=ape",
        "--clip-policy=allow",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(stdout.contains("\"schema_version\":2"), "out: {stdout}");
    assert!(stdout.contains("\"status\":\"applied\""), "out: {stdout}");
    assert!(stdout.contains("\"true_peak_db\":"), "out: {stdout}");
    assert!(stdout.contains("\"loudness_lufs\":"), "out: {stdout}");
    assert!(stdout.contains("\"applied_steps\":"), "out: {stdout}");
    assert_ne!(fs::read(&path).expect("modified"), original);

    let (code, show, stderr) = run_cli(&["tag", "show", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(!show.contains("\"track_gain_db\":null"), "show: {show}");
    assert!(!show.contains("\"track_peak\":null"), "show: {show}");
    assert!(!show.contains("\"undo_left\":null"), "show: {show}");

    let (code, undo_out, stderr) = run_cli(&["undo", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stdout: {undo_out} stderr: {stderr}");
    assert!(
        undo_out.contains("\"status\":\"undone\""),
        "out: {undo_out}"
    );
    let after = fs::read(&path).expect("read after undo");
    assert!(after.len() >= original.len());
    assert_eq!(&after[..original.len()], original.as_slice());
}

#[test]
fn session_save_and_load_reuses_analysis_without_decoding() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("session_track.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let original = fs::read(&path).expect("read");
    let path_text = path.display().to_string();
    let session_path = dir.path().join("analysis-session.json");
    let session_text = session_path.display().to_string();

    let (code, stdout, stderr) = run_cli(&[
        "analyze",
        "--save-session",
        &session_text,
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert_eq!(fs::read(&path).expect("unchanged"), original);
    let saved = fs::read_to_string(&session_path).expect("session file");
    assert!(
        saved.contains("\"format\": \"mp3gain-session\""),
        "saved: {saved}"
    );
    assert!(saved.contains("\"schema_version\": 1"), "saved: {saved}");
    assert!(
        saved.contains("\"analysis_mode\": \"classic\""),
        "saved: {saved}"
    );
    assert!(
        saved.contains("\"target_volume_db\": 89.0"),
        "saved: {saved}"
    );

    let (code, fresh, stderr) = run_cli(&["apply", "--dry-run", "--yes", "--json", &path_text]);
    assert_eq!(code, 0, "stderr: {stderr}");
    let fresh_steps = extract_json_i32(&fresh, "applied_steps");

    let track_marker = "\"track\": {";
    let track_start = saved.find(track_marker).expect("track marker");
    let gain_marker = "\"gain_db\": ";
    let gain_rel = saved[track_start..].find(gain_marker).expect("gain marker");
    let gain_start = track_start + gain_rel + gain_marker.len();
    let gain_end = saved[gain_start..].find(',').expect("gain end") + gain_start;
    let tampered = format!("{}{}{}", &saved[..gain_start], -10.0, &saved[gain_end..]);
    fs::write(&session_path, tampered).expect("write tampered session");

    let (code, session_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        &session_text,
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {session_out} stderr: {stderr}");
    assert!(
        session_out.contains("\"status\":\"planned\""),
        "out: {session_out}"
    );
    let session_steps = extract_json_i32(&session_out, "applied_steps");
    assert_ne!(
        session_steps, fresh_steps,
        "session analysis must be reused instead of decoded again"
    );
    assert_eq!(session_steps, -7, "out: {session_out}");

    let (code, auto_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        &session_text,
        "--json",
    ]);
    assert_eq!(code, 0, "stdout: {auto_out} stderr: {stderr}");
    assert_eq!(extract_json_i32(&auto_out, "applied_steps"), -7);
    assert_eq!(fs::read(&path).expect("unchanged after dry-run"), original);
}

#[test]
fn session_conflicts_corruption_and_stale_entries() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("stale.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &path).expect("copy");
    let path_text = path.display().to_string();
    let session_path = dir.path().join("session.json");
    let session_text = session_path.display().to_string();
    let st = session_text.as_str();
    let pt = path_text.as_str();

    let (code, _stdout, stderr) = run_cli(&["analyze", "--save-session", st, "--json", pt]);
    assert_eq!(code, 0, "stderr: {stderr}");

    let conflict_cases: &[&[&str]] = &[
        &["apply", "--load-session", st, "--analysis-mode=r128", pt],
        &["apply", "--load-session", st, "--preset=broadcast", pt],
        &["apply", "--load-session", st, "--target-volume=95", pt],
        &["apply", "--load-session", st, "--preset=replaygain2", pt],
        &["undo", "--load-session", st, pt],
        &["analyze", "--load-session", st, pt],
        &["apply", "--save-session", st, pt],
        &["tag", "show", "--load-session", st, pt],
    ];
    for args in conflict_cases {
        let (code, _stdout, stderr) = run_cli(args);
        assert_eq!(code, 2, "args: {args:?} stderr: {stderr}");
        assert!(stderr.starts_with("error:"), "stderr: {stderr}");
    }

    let (code, ok_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        st,
        "--analysis-mode=classic",
        "--target-volume=89",
        "--json",
        pt,
    ]);
    assert_eq!(code, 0, "out: {ok_out} stderr: {stderr}");
    let (code, ok_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        st,
        "--preset=classic",
        "--json",
        pt,
    ]);
    assert_eq!(code, 0, "out: {ok_out} stderr: {stderr}");

    let corrupt_path = dir.path().join("corrupt.json");
    fs::write(&corrupt_path, b"{ not json").expect("write corrupt");
    let corrupt_text = corrupt_path.display().to_string();
    let (code, _stdout, stderr) =
        run_cli(&["apply", "--load-session", &corrupt_text, "--json", pt]);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stderr.starts_with("error:"), "stderr: {stderr}");
    let missing_session = dir.path().join("missing-session.json");
    let missing_text = missing_session.display().to_string();
    let (code, _stdout, _stderr) =
        run_cli(&["apply", "--load-session", &missing_text, "--json", pt]);
    assert_eq!(code, 2);

    let replacement = fixture("fixtures/cbr_128_stereo_44100_ape_id3v1.mp3");
    fs::copy(&replacement, &path).expect("replace");
    let (code, stale_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        st,
        "--json",
        pt,
    ]);
    assert_eq!(code, 0, "out: {stale_out} stderr: {stderr}");
    assert!(
        stale_out.contains("\"status\":\"planned\""),
        "out: {stale_out}"
    );
    assert!(
        stale_out.contains("session entry ignored because the file size changed"),
        "out: {stale_out}"
    );
    let (code, es_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--load-session",
        st,
        "--lang=es",
        pt,
    ]);
    assert_eq!(code, 0, "out: {es_out} stderr: {stderr}");
    assert!(
        es_out.contains("cambió el tamaño del archivo"),
        "out: {es_out}"
    );
}

#[test]
fn r128_album_session_roundtrip_reuses_album_analysis() {
    let dir = tempdir().expect("tempdir");
    let first = dir.path().join("one.mp3");
    let second = dir.path().join("two.mp3");
    fs::copy(fixture("real/mpeg1_44100_stereo_cbr_128.mp3"), &first).expect("copy one");
    fs::copy(fixture("real/mpeg1_44100_mono_cbr_64.mp3"), &second).expect("copy two");
    let first_text = first.display().to_string();
    let second_text = second.display().to_string();
    let session_path = dir.path().join("r128-session.json");
    let session_text = session_path.display().to_string();

    let (code, analyze_out, stderr) = run_cli(&[
        "analyze",
        "--album",
        "--preset=broadcast",
        "--save-session",
        &session_text,
        "--json",
        &first_text,
        &second_text,
    ]);
    assert_eq!(code, 0, "out: {analyze_out} stderr: {stderr}");
    let saved = fs::read_to_string(&session_path).expect("session");
    assert!(
        saved.contains("\"analysis_mode\": \"r128\""),
        "saved: {saved}"
    );
    assert!(saved.contains("\"target_lufs\": -23.0"), "saved: {saved}");
    assert!(
        saved.contains("\"album_group\": \"album\""),
        "saved: {saved}"
    );

    let (code, apply_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--album",
        "--preset=broadcast",
        "--load-session",
        &session_text,
        "--json",
        &first_text,
        &second_text,
    ]);
    assert_eq!(code, 0, "out: {apply_out} stderr: {stderr}");
    assert!(
        apply_out.contains("\"schema_version\":2"),
        "out: {apply_out}"
    );
    assert!(
        apply_out.contains("\"target_lufs\":-23"),
        "out: {apply_out}"
    );
    assert!(apply_out.contains("\"loudness_lufs\":"), "out: {apply_out}");
    assert!(apply_out.contains("\"true_peak_db\":"), "out: {apply_out}");
    assert_eq!(
        apply_out.matches("\"status\":\"planned\"").count(),
        2,
        "out: {apply_out}"
    );
    assert!(
        apply_out.contains("\"effective_gain_steps\":"),
        "out: {apply_out}"
    );

    let (code, single_out, stderr) = run_cli(&[
        "apply",
        "--dry-run",
        "--yes",
        "--album",
        "--preset=broadcast",
        "--load-session",
        &session_text,
        "--json",
        &first_text,
    ]);
    assert_eq!(code, 0, "out: {single_out} stderr: {stderr}");
    assert!(
        single_out.contains("album analysis was recomputed"),
        "out: {single_out}"
    );
}

#[test]
fn peak_analyze_reports_true_peak_and_is_analyze_only() {
    let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
    let path_text = path.display().to_string();
    let (code, stdout, stderr) = run_cli(&[
        "analyze",
        "--analysis-mode=r128",
        "--peak",
        "--json",
        &path_text,
    ]);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert!(stdout.contains("\"schema_version\":2"), "out: {stdout}");
    assert!(stdout.contains("\"true_peak_db\":"), "out: {stdout}");
    assert!(stdout.contains("\"applied_steps\":null"), "out: {stdout}");

    let (code, _stdout, stderr) = run_cli(&["apply", "--peak", "--yes", &path_text]);
    assert_eq!(code, 2, "stderr: {stderr}");
    let (code, _stdout, stderr) = run_cli(&["tag", "show", "--peak", &path_text]);
    assert_eq!(code, 2, "stderr: {stderr}");
}
