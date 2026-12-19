//! Lectura y escritura combinada de audio y etiquetas con atomicidad y
//! verificación posterior.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use mp3gain_core::{
    AtomicWriteOptions, EditOptions, Error, GainChange, ParseOptions, ProgressStage, Result,
    WorkControl, write_atomic,
};
use mp3gain_mp3::{
    RegionDigests, ScanSummary, apply_gain_file_with_parse_options_and_control,
    edit_mp3_stream_digests_with_control, hash_mp3_frames_with_control,
};
use mp3gain_tags::{
    ApeFileContext, Id3BuildOutcome, Id3Tag, ReplayGainInfo, build_id3_tag, build_trailing_bytes,
    decode_gain_info, leading_id3v2_length, read_ape_context, read_ape_context_from_file,
    read_id3_search, rewrite_trailing_in_place, tag_has_gain_frames,
};

/// Estado de etiquetas leído para un archivo.
#[derive(Debug, Clone)]
pub struct TagState {
    /// Información de ganancia combinada (APE y, si aplica, ID3v2) según el
    /// modo del legado.
    pub info: ReplayGainInfo,
    /// Contexto de etiquetas finales APE/Lyrics3v2/ID3v1.
    pub ape: ApeFileContext,
    /// Etiqueta ID3v2/ID3v1 encontrada cuando se usa ID3v2.
    pub id3: Option<Id3Tag>,
    /// Longitud de la etiqueta ID3v2 al inicio del archivo, si existe.
    pub leading_id3_len: u64,
}

/// Resultado de una reescritura atómica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RewriteReport {
    /// `true` si el archivo se reescribió realmente.
    pub changed: bool,
    /// Bytes finales del archivo escrito.
    pub bytes_written: u64,
    /// Frames de audio modificados por un cambio de ganancia.
    pub patched_frames: u64,
}

/// Operación de etiquetas que acompaña a una edición de ganancia.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TagWrite {
    /// No leer ni escribir etiquetas (`-s s`).
    None,
    /// Escribir/actualizar la etiqueta APE con la información indicada.
    Ape(ReplayGainInfo),
    /// Escribir/actualizar ID3v2 y eliminar los campos de ganancia APE.
    Id3(ReplayGainInfo),
    /// Escribir/actualizar las etiquetas freeform `ilst` de AAC.
    Ilst(ReplayGainInfo),
    /// Eliminar campos de ganancia conservando el resto de la etiqueta.
    Delete {
        /// Si es `true`, también se eliminan los frames de ganancia ID3v2.
        use_id3: bool,
    },
}

/// Lee el estado de etiquetas de un archivo replicando `ReadMP3GainAPETag()` y,
/// si `use_id3` es `true`, `ReadMP3GainID3Tag()`.
///
/// # Errors
/// Propaga errores de E/S y de etiquetas.
pub fn read_tag_state(path: &Path, use_id3: bool) -> Result<TagState> {
    let ape = read_ape_context(path)?;
    let mut info = ape.info;
    let id3 = if use_id3 {
        let tag = read_id3_search(path)?;
        if let Some(tag) = &tag {
            decode_gain_info(tag, &mut info);
        }
        tag
    } else {
        None
    };
    let leading_id3_len = leading_id3v2_length(path)?;
    Ok(TagState {
        info,
        ape,
        id3,
        leading_id3_len,
    })
}

/// Aplica un cambio de ganancia y una operación de etiquetas en una única
/// transacción atómica verificada.
///
/// Si el cambio de ganancia es nulo y la etiqueta resultante es idéntica a la
/// existente, el archivo no se toca.
///
/// # Errors
/// Propaga errores de E/S, parseo, formato y verificación posterior.
pub fn apply_gain_and_tags_file(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    tag_write: &TagWrite,
    preserve_timestamps: bool,
) -> Result<RewriteReport> {
    apply_gain_and_tags_file_with_control(
        path,
        change,
        edit_options,
        tag_write,
        preserve_timestamps,
        &WorkControl::default(),
    )
}

/// Variante de [`apply_gain_and_tags_file()`] con control cooperativo de
/// progreso y cancelación.
///
/// # Errors
/// Propaga errores de E/S, parseo, formato, verificación posterior y
/// [`Error::Cancelled`].
pub fn apply_gain_and_tags_file_with_control(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    tag_write: &TagWrite,
    preserve_timestamps: bool,
    control: &WorkControl,
) -> Result<RewriteReport> {
    apply_gain_and_tags_file_with_parse_options_and_control(
        path,
        change,
        edit_options,
        tag_write,
        preserve_timestamps,
        ParseOptions::default(),
        control,
    )
}

/// Variante de [`apply_gain_and_tags_file()`] con opciones explícitas del
/// parser MP3 (por ejemplo, modo *reckless*).
///
/// # Errors
/// Propaga errores de E/S, parseo, formato y verificación posterior.
pub fn apply_gain_and_tags_file_with_parse_options(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    tag_write: &TagWrite,
    preserve_timestamps: bool,
    parse_options: ParseOptions,
) -> Result<RewriteReport> {
    apply_gain_and_tags_file_with_parse_options_and_control(
        path,
        change,
        edit_options,
        tag_write,
        preserve_timestamps,
        parse_options,
        &WorkControl::default(),
    )
}

/// Variante de [`apply_gain_and_tags_file_with_parse_options()`] con control
/// cooperativo de progreso y cancelación.
///
/// Si la operación se cancela o falla la verificación, el archivo original no
/// se modifica y el temporal se elimina.
///
/// # Errors
/// Propaga errores de E/S, parseo, formato, verificación posterior y
/// [`Error::Cancelled`].
pub fn apply_gain_and_tags_file_with_parse_options_and_control(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    tag_write: &TagWrite,
    preserve_timestamps: bool,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<RewriteReport> {
    control.check_cancelled()?;
    match tag_write {
        TagWrite::None => {
            if change.is_noop() {
                return Ok(RewriteReport::default());
            }
            let report = apply_gain_file_with_parse_options_and_control(
                path,
                change,
                edit_options,
                parse_options,
                control,
            )?;
            Ok(RewriteReport {
                changed: true,
                bytes_written: report.bytes_written,
                patched_frames: report.patched_frames,
            })
        }
        TagWrite::Ape(info) => rewrite_ape_file(
            path,
            change,
            edit_options,
            info,
            preserve_timestamps,
            parse_options,
            control,
        ),
        TagWrite::Id3(info) => rewrite_id3_file(
            path,
            change,
            edit_options,
            info,
            preserve_timestamps,
            parse_options,
            control,
        ),
        TagWrite::Ilst(_) => Err(Error::UnsupportedFormat(
            "las etiquetas ilst requieren el backend AAC".to_string(),
        )),
        TagWrite::Delete { use_id3 } => {
            let empty = ReplayGainInfo::default();
            if *use_id3 {
                rewrite_id3_file(
                    path,
                    change,
                    edit_options,
                    &empty,
                    preserve_timestamps,
                    parse_options,
                    control,
                )
            } else {
                rewrite_ape_file(
                    path,
                    change,
                    edit_options,
                    &empty,
                    preserve_timestamps,
                    parse_options,
                    control,
                )
            }
        }
    }
}

fn read_file_range(path: &Path, start: u64, len: u64) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(start))?;
    let len = usize::try_from(len)
        .map_err(|_| Error::InvalidInput("rango de archivo demasiado grande".to_string()))?;
    let mut buffer = vec![0u8; len];
    file.read_exact(&mut buffer)?;
    Ok(buffer)
}

#[derive(Clone)]
struct FrameSnapshot {
    summary: ScanSummary,
    digests: RegionDigests,
}

fn copy_with_control<R: Read, W: Write>(
    reader: R,
    writer: &mut W,
    control: &WorkControl,
    stage: ProgressStage,
) -> Result<()> {
    let mut reader = reader;
    let mut buffer = [0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        control.check_cancelled()?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read])?;
        done = done.saturating_add(read as u64);
        control.report(stage, done, 0);
    }
    Ok(())
}

fn snapshot_frames(
    path: &Path,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<FrameSnapshot> {
    control.check_cancelled()?;
    let (summary, digests) =
        hash_mp3_frames_with_control(File::open(path)?, parse_options, control)?;
    Ok(FrameSnapshot { summary, digests })
}

fn validate_frames(
    temp: &Path,
    snapshot: &FrameSnapshot,
    expected_spans: Option<&[u8; 32]>,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<()> {
    control.check_cancelled()?;
    let (summary, digests) =
        hash_mp3_frames_with_control(File::open(temp)?, parse_options, control)?;
    if summary.frames != snapshot.summary.frames
        || summary.audio_frames != snapshot.summary.audio_frames
        || summary.info_tag_frames != snapshot.summary.info_tag_frames
    {
        return Err(Error::Verification(
            "la estructura de frames cambió tras la reescritura".to_string(),
        ));
    }
    if digests.masked != snapshot.digests.masked {
        return Err(Error::Verification(
            "bytes de audio fuera de las regiones editables cambiaron".to_string(),
        ));
    }
    let want = expected_spans.unwrap_or(&snapshot.digests.spans);
    if &digests.spans != want {
        return Err(Error::Verification(
            "los campos de ganancia no coinciden con el resultado esperado".to_string(),
        ));
    }
    Ok(())
}

fn approx(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-3
}

fn info_equivalent(expected: &ReplayGainInfo, actual: &ReplayGainInfo, ape: bool) -> bool {
    let clamp_gain = |value: f64| {
        if ape {
            if !value.is_finite() {
                -99.99999
            } else {
                value.clamp(-99.99999, 99.99999)
            }
        } else if value.is_finite() {
            value
        } else {
            0.0
        }
    };
    let clamp_peak = |value: f64| {
        if ape {
            if !value.is_finite() {
                0.0
            } else {
                value.clamp(0.0, 9.999999)
            }
        } else if value.is_finite() {
            value
        } else {
            0.0
        }
    };
    let clamp_minmax = |value: i32| value.clamp(0, 255);
    let clamp_undo = |value: i32| value.clamp(-999, 999);

    expected.have_track_gain == actual.have_track_gain
        && (!expected.have_track_gain || approx(clamp_gain(expected.track_gain), actual.track_gain))
        && expected.have_track_peak == actual.have_track_peak
        && (!expected.have_track_peak || approx(clamp_peak(expected.track_peak), actual.track_peak))
        && expected.have_album_gain == actual.have_album_gain
        && (!expected.have_album_gain || approx(clamp_gain(expected.album_gain), actual.album_gain))
        && expected.have_album_peak == actual.have_album_peak
        && (!expected.have_album_peak || approx(clamp_peak(expected.album_peak), actual.album_peak))
        && expected.have_min_max == actual.have_min_max
        && (!expected.have_min_max
            || (clamp_minmax(expected.min_gain) == actual.min_gain
                && clamp_minmax(expected.max_gain) == actual.max_gain))
        && expected.have_album_min_max == actual.have_album_min_max
        && (!expected.have_album_min_max
            || (clamp_minmax(expected.album_min_gain) == actual.album_min_gain
                && clamp_minmax(expected.album_max_gain) == actual.album_max_gain))
        && expected.have_undo == actual.have_undo
        && (!expected.have_undo
            || (clamp_undo(expected.undo_left) == actual.undo_left
                && clamp_undo(expected.undo_right) == actual.undo_right
                && expected.undo_wrap == actual.undo_wrap))
}

struct ExpectedApe {
    region_len: u64,
    suffix: Vec<u8>,
    new_len: u64,
    expected_spans: Option<[u8; 32]>,
    snapshot: FrameSnapshot,
    expected_info: ReplayGainInfo,
    expected_other: Option<Vec<u8>>,
    expected_lyrics: Option<Vec<u8>>,
    expected_id3v1: Option<Vec<u8>>,
    patched_frames: u64,
    changed: bool,
    parse_options: ParseOptions,
}

fn validate_ape(temp: &Path, expected: &ExpectedApe, control: &WorkControl) -> Result<()> {
    control.check_cancelled()?;
    let metadata = fs::metadata(temp)?;
    if metadata.len() != expected.new_len {
        return Err(Error::Verification(format!(
            "tamaño final inesperado: esperado {}, actual {}",
            expected.new_len,
            metadata.len()
        )));
    }
    validate_frames(
        temp,
        &expected.snapshot,
        expected.expected_spans.as_ref(),
        expected.parse_options,
        control,
    )?;
    control.check_cancelled()?;
    if !expected.suffix.is_empty() {
        let tail = read_file_range(temp, expected.region_len, expected.suffix.len() as u64)?;
        if tail != expected.suffix {
            return Err(Error::Verification(
                "los bytes de la etiqueta APE escrita no coinciden con lo esperado".to_string(),
            ));
        }
    }
    let mut file = File::open(temp)?;
    let context = read_ape_context_from_file(&mut file)?;
    if !info_equivalent(&expected.expected_info, &context.info, true) {
        return Err(Error::Verification(
            "la información ReplayGain leída tras escribir APE no coincide".to_string(),
        ));
    }
    match &expected.expected_other {
        Some(other) => match &context.ape {
            Some(ape) if ape.other_fields() == other.as_slice() => {}
            _ => {
                return Err(Error::Verification(
                    "los campos desconocidos de APE no se preservaron".to_string(),
                ));
            }
        },
        None => {
            if let Some(ape) = &context.ape {
                if !ape.other_fields().is_empty() {
                    return Err(Error::Verification(
                        "aparecieron campos desconocidos APE inesperados".to_string(),
                    ));
                }
            }
        }
    }
    if context.lyrics3 != expected.expected_lyrics || context.id3v1 != expected.expected_id3v1 {
        return Err(Error::Verification(
            "las etiquetas Lyrics3v2/ID3v1 no se preservaron".to_string(),
        ));
    }
    Ok(())
}

fn rewrite_ape_file(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    info: &ReplayGainInfo,
    preserve_timestamps: bool,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<RewriteReport> {
    control.check_cancelled()?;
    let context = read_ape_context(path)?;
    let original_len = fs::metadata(path)?.len();
    let region_len = context.tag_offset.min(original_len);
    let suffix = build_trailing_bytes(info, &context);
    let new_len = region_len + suffix.len() as u64;

    if change.is_noop() {
        let tail_len = original_len.saturating_sub(region_len);
        let tail = read_file_range(path, region_len, tail_len)?;
        if tail == suffix {
            return Ok(RewriteReport::default());
        }
    }

    let snapshot = snapshot_frames(path, parse_options, control)?;
    let expected_other = context
        .ape
        .as_ref()
        .map(|ape| ape.other_fields().to_vec())
        .filter(|other| !other.is_empty());
    let expected_lyrics = context.lyrics3.clone();
    let expected_id3v1 = context.id3v1.clone();
    let write_control = control.clone().with_total_bytes(original_len);
    let verify_control = control.clone().with_total_bytes(new_len);

    let state = write_atomic(
        path,
        move |out| {
            write_control.check_cancelled()?;
            let mut input = File::open(path)?;
            let (expected_spans, patched_frames) = if change.is_noop() {
                input.seek(SeekFrom::Start(0))?;
                let limited = (&mut input).take(region_len);
                copy_with_control(limited, out, &write_control, ProgressStage::Tag)?;
                (None, 0)
            } else {
                input.seek(SeekFrom::Start(0))?;
                let reader = (&mut input).take(region_len);
                let (report, digests) = edit_mp3_stream_digests_with_control(
                    reader,
                    &mut *out,
                    change,
                    edit_options,
                    parse_options,
                    &write_control,
                )?;
                if report.bytes_written != region_len {
                    return Err(Error::Verification(format!(
                        "la edición consumió {} bytes de un audio de {region_len}",
                        report.bytes_written
                    )));
                }
                (Some(digests.spans), report.patched_frames)
            };
            write_control.check_cancelled()?;
            out.write_all(&suffix)?;
            write_control.report(ProgressStage::Tag, new_len, 0);
            Ok(ExpectedApe {
                region_len,
                suffix: suffix.clone(),
                new_len,
                expected_spans,
                snapshot: snapshot.clone(),
                expected_info: *info,
                expected_other: expected_other.clone(),
                expected_lyrics: expected_lyrics.clone(),
                expected_id3v1: expected_id3v1.clone(),
                patched_frames,
                changed: true,
                parse_options,
            })
        },
        move |temp_path, state| validate_ape(temp_path, state, &verify_control),
        AtomicWriteOptions {
            preserve_permissions: true,
            preserve_timestamps,
        },
    )?;

    Ok(RewriteReport {
        changed: state.changed,
        bytes_written: state.new_len,
        patched_frames: state.patched_frames,
    })
}

struct ExpectedId3 {
    new_tag: Vec<u8>,
    expect_old_removed: bool,
    expected_spans: Option<[u8; 32]>,
    snapshot: FrameSnapshot,
    expected_info: ReplayGainInfo,
    check_trailing_preserved: bool,
    expected_other: Option<Vec<u8>>,
    expected_lyrics: Option<Vec<u8>>,
    expected_id3v1: Option<Vec<u8>>,
    patched_frames: u64,
    parse_options: ParseOptions,
}

fn validate_id3(temp: &Path, expected: &ExpectedId3, control: &WorkControl) -> Result<()> {
    control.check_cancelled()?;
    validate_frames(
        temp,
        &expected.snapshot,
        expected.expected_spans.as_ref(),
        expected.parse_options,
        control,
    )?;
    control.check_cancelled()?;

    if !expected.new_tag.is_empty() {
        let prefix = read_file_range(temp, 0, expected.new_tag.len() as u64)?;
        if prefix != expected.new_tag {
            return Err(Error::Verification(
                "la etiqueta ID3v2 inicial escrita no coincide con lo esperado".to_string(),
            ));
        }
    } else if expected.expect_old_removed {
        let head = read_file_range(temp, 0, 3)?;
        if head == b"ID3" {
            return Err(Error::Verification(
                "la etiqueta ID3v2 antigua no se eliminó".to_string(),
            ));
        }
    }

    let mut file = File::open(temp)?;
    let context = read_ape_context_from_file(&mut file)?;
    if context.info.has_any_gain() {
        return Err(Error::Verification(
            "quedaron campos de ganancia APE tras escribir ID3v2".to_string(),
        ));
    }
    if expected.check_trailing_preserved {
        match &expected.expected_other {
            Some(other) => match &context.ape {
                Some(ape) if ape.other_fields() == other.as_slice() => {}
                _ => {
                    return Err(Error::Verification(
                        "los campos desconocidos de APE no se preservaron".to_string(),
                    ));
                }
            },
            None => {
                if let Some(ape) = &context.ape {
                    if !ape.other_fields().is_empty() {
                        return Err(Error::Verification(
                            "aparecieron campos desconocidos APE inesperados".to_string(),
                        ));
                    }
                }
            }
        }
        if context.lyrics3 != expected.expected_lyrics || context.id3v1 != expected.expected_id3v1 {
            return Err(Error::Verification(
                "las etiquetas Lyrics3v2/ID3v1 no se preservaron".to_string(),
            ));
        }
    }

    if !expected.new_tag.is_empty() {
        let tag = read_id3_search(temp)?
            .ok_or_else(|| Error::Verification("no se encontró la nueva ID3v2".to_string()))?;
        if tag.version >> 8 != 4 {
            return Err(Error::Verification(
                "la etiqueta ID3v2 escrita no es v2.4".to_string(),
            ));
        }
        let mut decoded = ReplayGainInfo::default();
        decode_gain_info(&tag, &mut decoded);
        if !info_equivalent(&expected.expected_info, &decoded, false) {
            return Err(Error::Verification(
                "la información ReplayGain leída tras escribir ID3v2 no coincide".to_string(),
            ));
        }
    } else if let Some(tag) = read_id3_search(temp)? {
        if tag.version != 0 && tag_has_gain_frames(&tag) {
            return Err(Error::Verification(
                "quedaron frames de ganancia ID3v2 tras eliminarlos".to_string(),
            ));
        }
    }
    Ok(())
}

fn rewrite_id3_file(
    path: &Path,
    change: GainChange,
    edit_options: EditOptions,
    info: &ReplayGainInfo,
    preserve_timestamps: bool,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<RewriteReport> {
    control.check_cancelled()?;
    let existing_id3 = read_id3_search(path)?;
    let outcome = build_id3_tag(info, existing_id3.as_ref())?;
    let Id3BuildOutcome::Rewrite(new_tag) = outcome else {
        // Sin cambios de ID3v2, el legado aún elimina los campos de ganancia APE.
        return rewrite_ape_file(
            path,
            change,
            edit_options,
            &ReplayGainInfo::default(),
            preserve_timestamps,
            parse_options,
            control,
        );
    };

    let file_len = fs::metadata(path)?.len();
    let leading_len = leading_id3v2_length(path)?;
    let ape_context = read_ape_context(path)?;
    let snapshot = snapshot_frames(path, parse_options, control)?;
    let old_span = existing_id3
        .as_ref()
        .filter(|tag| tag.version != 0)
        .map(|tag| (tag.offset, tag.length));
    let old_span_trailing = old_span.is_some_and(|(offset, _)| offset > 0);

    let (first_start, first_end, second) = match old_span {
        Some((0, length)) => (length.min(file_len), file_len, None),
        Some((offset, length)) => (
            leading_len.min(offset),
            offset.min(file_len),
            Some((offset.saturating_add(length).min(file_len), file_len)),
        ),
        None => (leading_len.min(file_len), file_len, None),
    };

    let check_trailing_preserved = !old_span_trailing;
    let expected_other = ape_context
        .ape
        .as_ref()
        .map(|ape| ape.other_fields().to_vec())
        .filter(|other| !other.is_empty());
    let expected_lyrics = ape_context.lyrics3.clone();
    let expected_id3v1 = ape_context.id3v1.clone();
    let expect_old_removed = new_tag.is_empty() && old_span.is_some();
    let write_control = control.clone().with_total_bytes(file_len);
    let verify_control = control.clone().with_total_bytes(file_len);

    let state = write_atomic(
        path,
        move |out| {
            write_control.check_cancelled()?;
            out.write_all(&new_tag)?;
            let mut input = File::open(path)?;
            let mut expected_spans = None;
            let mut patched_frames = 0u64;

            let first_len = first_end.saturating_sub(first_start);
            if first_len > 0 {
                input.seek(SeekFrom::Start(first_start))?;
                if change.is_noop() {
                    let limited = (&mut input).take(first_len);
                    copy_with_control(limited, &mut *out, &write_control, ProgressStage::Tag)?;
                } else {
                    let reader = (&mut input).take(first_len);
                    let (report, digests) = edit_mp3_stream_digests_with_control(
                        reader,
                        &mut *out,
                        change,
                        edit_options,
                        parse_options,
                        &write_control,
                    )?;
                    if report.bytes_written != first_len {
                        return Err(Error::Verification(format!(
                            "la edición consumió {} bytes de un tramo de {first_len}",
                            report.bytes_written
                        )));
                    }
                    expected_spans = Some(digests.spans);
                    patched_frames = report.patched_frames;
                }
            }
            if let Some((second_start, second_end)) = second {
                let second_len = second_end.saturating_sub(second_start);
                if second_len > 0 {
                    input.seek(SeekFrom::Start(second_start))?;
                    let limited = (&mut input).take(second_len);
                    copy_with_control(limited, &mut *out, &write_control, ProgressStage::Tag)?;
                }
            }
            write_control.check_cancelled()?;
            out.flush()?;
            rewrite_trailing_in_place(out, &ReplayGainInfo::default())?;
            write_control.report(ProgressStage::Tag, file_len, 0);
            Ok(ExpectedId3 {
                new_tag: new_tag.clone(),
                expect_old_removed,
                expected_spans,
                snapshot: snapshot.clone(),
                expected_info: *info,
                check_trailing_preserved,
                expected_other: expected_other.clone(),
                expected_lyrics: expected_lyrics.clone(),
                expected_id3v1: expected_id3v1.clone(),
                patched_frames,
                parse_options,
            })
        },
        move |temp_path, state| validate_id3(temp_path, state, &verify_control),
        AtomicWriteOptions {
            preserve_permissions: true,
            preserve_timestamps,
        },
    )?;

    let final_len = fs::metadata(path)?.len();
    Ok(RewriteReport {
        changed: true,
        bytes_written: final_len,
        patched_frames: state.patched_frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new("../..").join("tests/corpus/fixtures").join(name)
    }

    fn copy_fixture(dir: &Path, name: &str) -> PathBuf {
        let source = fixture(name);
        let target = dir.join(name);
        fs::copy(source, &target).expect("copy fixture");
        target
    }

    fn sha256_hex(data: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(data);
        let mut out = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    #[test]
    fn tag_write_ape_matches_golden_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_fixture(dir.path(), "cbr_128_stereo_44100.mp3");
        let mut info = ReplayGainInfo::default();
        info.apply_gain_change(5, 5, false);
        let report = apply_gain_and_tags_file(
            &path,
            GainChange::uniform(5),
            EditOptions::default(),
            &TagWrite::Ape(info),
            false,
        )
        .expect("write ape");
        assert!(report.changed);
        let output = fs::read(&path).expect("read output");
        assert_eq!(output.len(), 50_136);
        assert_eq!(
            sha256_hex(&output),
            "4e0475f9d6c4dea5f24140de2912883e8e6f45c5e5c4e0b0711b372a12b35920"
        );
    }

    #[test]
    fn tag_write_id3v2_matches_golden_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_fixture(dir.path(), "cbr_128_stereo_44100.mp3");
        let mut info = ReplayGainInfo::default();
        info.apply_gain_change(5, 5, false);
        apply_gain_and_tags_file(
            &path,
            GainChange::uniform(5),
            EditOptions::default(),
            &TagWrite::Id3(info),
            false,
        )
        .expect("write id3");
        let output = fs::read(&path).expect("read output");
        assert_eq!(output.len(), 52_088);
        assert_eq!(
            sha256_hex(&output),
            "1149fb252758201a2dd1b84d35fa23850e3f8687dff6938159cfbd44b16f68de"
        );
    }

    #[test]
    fn tag_delete_ape_matches_golden_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_fixture(dir.path(), "cbr_128_stereo_44100_ape_id3v1.mp3");
        apply_gain_and_tags_file(
            &path,
            GainChange::uniform(0),
            EditOptions::default(),
            &TagWrite::Delete { use_id3: false },
            false,
        )
        .expect("delete ape");
        let output = fs::read(&path).expect("read output");
        assert_eq!(output.len(), 50_271);
        assert_eq!(
            sha256_hex(&output),
            "912db2e78d7818ac3852dbc595d6baf2c2eaef94168622c5df2891e863cd3a6c"
        );
    }

    #[test]
    fn tag_undo_matches_golden_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_fixture(dir.path(), "cbr_128_stereo_44100_ape_id3v1.mp3");
        let state = read_tag_state(&path, false).expect("state");
        assert_eq!(state.info.undo_left, 3);
        assert_eq!(state.info.undo_right, 3);
        let mut info = state.info;
        info.apply_gain_change(state.info.undo_left, state.info.undo_right, false);
        apply_gain_and_tags_file(
            &path,
            GainChange::new(state.info.undo_left, state.info.undo_right),
            EditOptions::default(),
            &TagWrite::Ape(info),
            false,
        )
        .expect("undo");
        let output = fs::read(&path).expect("read output");
        assert_eq!(output.len(), 50_529);
        assert_eq!(
            sha256_hex(&output),
            "e64e4dc634c92767e089e4730e317e397ee0f3428528f50327aca9de232b218e"
        );
    }

    #[test]
    fn reads_tag_info_from_fixtures() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ape_path = copy_fixture(dir.path(), "cbr_128_stereo_44100_ape_id3v1.mp3");
        let state = read_tag_state(&ape_path, false).expect("ape state");
        assert!((state.info.track_gain + 3.456789).abs() < 1e-9);
        assert_eq!(state.info.min_gain, 90);
        assert_eq!(state.info.max_gain, 140);

        let id3_path = copy_fixture(dir.path(), "cbr_128_stereo_44100_id3v2.mp3");
        let state = read_tag_state(&id3_path, true).expect("id3 state");
        assert!((state.info.track_gain + 3.456789).abs() < 1e-9);
        assert_eq!(state.info.album_min_gain, 88);
    }

    #[test]
    fn cancellation_during_combined_rewrite_leaves_original_intact() {
        use std::sync::Arc;

        use mp3gain_core::{CancelToken, ProgressCallback, WorkControl};

        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy_fixture(dir.path(), "cbr_128_stereo_44100.mp3");
        let original = fs::read(&path).expect("read original");
        let token = CancelToken::new();
        let token_from_callback = token.clone();
        let callback: ProgressCallback = Arc::new(move |progress| {
            if progress.stage == ProgressStage::Tag || progress.stage == ProgressStage::Edit {
                token_from_callback.cancel();
            }
        });
        let control = WorkControl::new(token, Some(callback));
        let mut info = ReplayGainInfo::default();
        info.apply_gain_change(5, 5, false);
        let result = apply_gain_and_tags_file_with_control(
            &path,
            GainChange::uniform(5),
            EditOptions::default(),
            &TagWrite::Ape(info),
            false,
            &control,
        );
        assert!(matches!(result, Err(Error::Cancelled)));
        assert_eq!(fs::read(&path).expect("read original"), original);
        let entries = fs::read_dir(dir.path())
            .expect("read dir")
            .collect::<std::io::Result<Vec<_>>>()
            .expect("entries");
        assert_eq!(entries.len(), 1, "no debe quedar un temporal huérfano");
    }
}
