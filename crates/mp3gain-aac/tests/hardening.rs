//! Pruebas de endurecimiento de `mp3gain-aac`: rutas largas, archivos grandes
//! con buffers acotados, concurrencia y operaciones sobre entradas inválidas.

use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use mp3gain_aac::{AacError, AacTagUpdates, analyze, apply_gain, probe, read_tags};
use tempfile::tempdir;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("corpus")
        .join("aac")
        .join(name)
}

fn append_free_box(path: &Path, payload: u64) {
    let mut file = OpenOptions::new()
        .write(true)
        .open(path)
        .expect("abrir para anexar");
    file.seek(SeekFrom::End(0)).expect("ir al final");
    let box_size = payload + 8;
    let box_size = u32::try_from(box_size).expect("caja free de 32 bits");
    file.write_all(&box_size.to_be_bytes())
        .expect("escribir tamaño free");
    file.write_all(b"free").expect("escribir tipo free");
    let target_len = file.metadata().expect("metadata").len() + payload;
    file.set_len(target_len).expect("extender archivo");
    file.sync_all().expect("sincronizar archivo");
}

#[test]
fn large_padded_file_is_processed_with_bounded_buffers() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("large.m4a");
    fs::copy(fixture("aac_stereo_44100_lc_128k.m4a"), &path).expect("copiar fixture");
    append_free_box(&path, 4 * 1024 * 1024);
    assert!(fs::metadata(&path).expect("metadata").len() > 4 * 1024 * 1024);

    let info = probe(&path).expect("probe archivo grande");
    assert_eq!(info.sample_rate, 44100);
    assert_eq!(info.channels, 2);

    let analysis = analyze(&path, |_samples, _channels| true, |_percent| true)
        .expect("analizar archivo grande");
    assert_eq!(analysis.min_gain, 106);
    assert_eq!(analysis.max_gain, 187);
    assert!((analysis.peak_amplitude - 28_957.867_188).abs() <= 0.01);

    // `apply_gain` modifica la copia de trabajo y escribe la salida optimizada;
    // comprobamos que una edición sobre el archivo grande sigue siendo válida.
    let work = dir.path().join("large_work.m4a");
    fs::copy(&path, &work).expect("copiar copia de trabajo");
    let output = dir.path().join("large_out.m4a");
    apply_gain(
        &work,
        &output,
        1,
        1,
        &AacTagUpdates::default(),
        0,
        |_percent| true,
    )
    .expect("aplicar sobre archivo grande");
    let out_info = probe(&output).expect("probe salida grande");
    assert_eq!(out_info.sample_rate, 44100);
    let out_analysis =
        analyze(&output, |_samples, _channels| true, |_percent| true).expect("analizar salida");
    assert_eq!(out_analysis.min_gain, 107);
    assert_eq!(out_analysis.max_gain, 188);
}

#[test]
fn oversized_non_mp4_is_rejected_without_full_buffering() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("huge.bin");
    let mut file = File::create(&path).expect("crear archivo");
    file.write_all(&0x10u32.to_be_bytes()).expect("ftyp size");
    file.write_all(b"ftypisom").expect("ftyp tipo");
    file.write_all(&[0u8; 4]).expect("ftyp minor");
    file.set_len(8 * 1024 * 1024 + 16)
        .expect("extender archivo");
    drop(file);

    let error = probe(&path).expect_err("debe rechazar contenedor incompleto");
    assert!(
        matches!(error, AacError::Container(_) | AacError::NotMp4),
        "error inesperado: {error}"
    );
    assert!(read_tags(&path).is_err());
}

#[test]
fn long_paths_work_for_probe_apply_and_tags() {
    let dir = tempdir().expect("tempdir");
    let base = fs::canonicalize(dir.path()).expect("canonicalizar tempdir");
    let mut deep = base;
    for index in 0..6u8 {
        deep.push(format!(
            "directorio_de_prueba_con_nombre_extenso_{index:02}_para_superar_el_limite"
        ));
    }
    fs::create_dir_all(&deep).expect("crear directorios largos");
    assert!(
        deep.as_os_str().len() > 260,
        "la ruta debe superar MAX_PATH: {}",
        deep.display()
    );

    let scratch = deep.join("canción ñandú 日本語.m4a");
    fs::copy(fixture("aac_stereo_44100_lc_128k.m4a"), &scratch).expect("copiar a ruta larga");
    let info = probe(&scratch).expect("probe ruta larga");
    assert_eq!(info.sample_rate, 44100);
    assert_eq!(
        read_tags(&scratch).expect("etiquetas ruta larga"),
        Default::default()
    );

    let output = deep.join("salida ñandú 日本語.m4a");
    apply_gain(
        &scratch,
        &output,
        1,
        1,
        &AacTagUpdates::default(),
        0,
        |_percent| true,
    )
    .expect("aplicar en ruta larga");
    let out_info = probe(&output).expect("probe salida ruta larga");
    assert_eq!(out_info.channels, 2);

    fs::remove_dir_all(&deep).expect("limpiar ruta larga");
}

#[test]
fn concurrent_mixed_operations_are_serialized() {
    let dir = tempdir().expect("tempdir");
    let base = fixture("aac_stereo_44100_lc_128k.m4a");
    std::thread::scope(|scope| {
        for worker in 0..3u8 {
            let path = dir.path().join(format!("worker_{worker}.m4a"));
            fs::copy(&base, &path).expect("copiar fixture por hilo");
            scope.spawn(move || {
                let info = probe(&path).expect("probe concurrente");
                assert_eq!(info.sample_rate, 44100);
                let tags = read_tags(&path).expect("etiquetas concurrentes");
                assert_eq!(tags.track_gain, None);
                let analysis = analyze(&path, |_samples, _channels| true, |_percent| true)
                    .expect("análisis concurrente");
                assert_eq!(analysis.min_gain, 106);
                assert_eq!(analysis.max_gain, 187);
                let output = path.with_file_name(format!("worker_{worker}_out.m4a"));
                apply_gain(
                    &path,
                    &output,
                    1,
                    1,
                    &AacTagUpdates::default(),
                    0,
                    |_percent| true,
                )
                .expect("aplicación concurrente");
                assert_eq!(probe(&output).expect("probe salida").sample_rate, 44100);
            });
        }
    });
}

#[test]
fn missing_and_invalid_paths_report_errors_without_side_effects() {
    let dir = tempdir().expect("tempdir");
    let missing = dir.path().join("no_existe.m4a");
    assert!(matches!(probe(&missing), Err(AacError::Io(_))));
    assert!(matches!(read_tags(&missing), Err(AacError::Io(_))));

    let output = dir.path().join("salida.m4a");
    assert!(
        apply_gain(
            &missing,
            &output,
            1,
            1,
            &AacTagUpdates::default(),
            0,
            |_percent| true,
        )
        .is_err()
    );
    assert!(!output.exists());

    // Un directorio no es un MP4 válido y debe rechazarse sin pánico.
    assert!(probe(dir.path()).is_err());
    assert!(read_tags(dir.path()).is_err());
}
