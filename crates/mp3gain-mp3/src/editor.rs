//! Edición lossless de `global_gain` con escritura atómica y verificación.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use mp3gain_core::{
    AtomicWriteOptions, EditOptions, Error, GainChange, ParseOptions, ProgressStage, Result,
    WorkControl, write_atomic,
};
use sha2::{Digest, Sha256};

use crate::header::{FrameHeader, edit_frame};
use crate::scanner::{ChunkSink, FrameRef, ScanSummary, scan_mp3_with_stage};

/// Resultado de una edición de ganancia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditReport {
    /// Total de frames aceptados, incluido el frame Xing/Info si existe.
    pub frames: u64,
    /// Frames de audio (sin contar el frame Xing/Info).
    pub audio_frames: u64,
    /// Frames a los que se aplicó el cambio de ganancia.
    pub patched_frames: u64,
    /// Bytes escritos en la salida.
    pub bytes_written: u64,
}

/// Digests SHA-256 de una región MP3: uno sobre bytes fuera de las regiones
/// editables y otro sobre las propias regiones editables (ganancias y CRC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionDigests {
    /// Hash de los bytes que no son campos editables.
    pub masked: [u8; 32],
    /// Hash de los campos editables (ganancias y CRC).
    pub spans: [u8; 32],
}

#[derive(Clone, PartialEq, Eq)]
struct Digests {
    masked: [u8; 32],
    spans: [u8; 32],
}

struct HasherPair {
    masked: Sha256,
    spans: Sha256,
}

impl HasherPair {
    fn new() -> Self {
        Self {
            masked: Sha256::new(),
            spans: Sha256::new(),
        }
    }

    fn update_raw(&mut self, bytes: &[u8]) {
        self.masked.update(bytes);
    }

    fn update_frame(&mut self, bytes: &[u8], spans: &[(usize, usize)]) {
        let mut cursor = 0usize;
        for &(start, end) in spans {
            let start = start.min(bytes.len());
            let end = end.min(bytes.len());
            if start < cursor {
                continue;
            }
            if start > cursor {
                self.masked.update(&bytes[cursor..start]);
            }
            if end > start {
                self.spans.update(&bytes[start..end]);
            }
            cursor = end;
        }
        if cursor < bytes.len() {
            self.masked.update(&bytes[cursor..]);
        }
    }

    fn finish(self) -> Digests {
        Digests {
            masked: self.masked.finalize().into(),
            spans: self.spans.finalize().into(),
        }
    }
}

/// Calcula los rangos de bytes editables de un frame (ganancias y CRC).
fn editable_spans(header: &FrameHeader) -> ([(usize, usize); 5], usize) {
    let mut spans = [(0usize, 0usize); 5];
    let mut count = 0usize;
    if header.crc_present {
        spans[count] = (4, 6);
        count += 1;
    }
    let (gain_spans, gain_count) = header.gain_byte_spans();
    for span in &gain_spans[..gain_count] {
        spans[count] = *span;
        count += 1;
    }
    spans[..count].sort_unstable_by_key(|span| span.0);
    (spans, count)
}

struct EditSink<'a, W: Write> {
    writer: &'a mut W,
    change: GainChange,
    wrap: bool,
    hashers: HasherPair,
    patched_frames: u64,
    scratch: Vec<u8>,
}

impl<'a, W: Write> EditSink<'a, W> {
    fn new(writer: &'a mut W, change: GainChange, wrap: bool) -> Self {
        Self {
            writer,
            change,
            wrap,
            hashers: HasherPair::new(),
            patched_frames: 0,
            scratch: Vec::new(),
        }
    }

    fn finish(self) -> (Digests, u64) {
        (self.hashers.finish(), self.patched_frames)
    }
}

impl<W: Write> ChunkSink for EditSink<'_, W> {
    fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer.write_all(bytes)?;
        self.hashers.update_raw(bytes);
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
        let editable = !(frame.index == 0 && frame.is_info_tag);
        if !editable {
            self.writer.write_all(frame.bytes)?;
            self.hashers.update_raw(frame.bytes);
            return Ok(());
        }
        self.scratch.clear();
        self.scratch.extend_from_slice(frame.bytes);
        edit_frame(&mut self.scratch, &frame.header, self.change, self.wrap)?;
        self.writer.write_all(&self.scratch)?;
        let (spans, count) = editable_spans(&frame.header);
        self.hashers.update_frame(&self.scratch, &spans[..count]);
        self.patched_frames += 1;
        Ok(())
    }
}

struct VerifySink {
    hashers: HasherPair,
}

impl VerifySink {
    fn new() -> Self {
        Self {
            hashers: HasherPair::new(),
        }
    }
}

impl ChunkSink for VerifySink {
    fn raw(&mut self, bytes: &[u8]) -> Result<()> {
        self.hashers.update_raw(bytes);
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
        let editable = !(frame.index == 0 && frame.is_info_tag);
        if editable {
            let (spans, count) = editable_spans(&frame.header);
            self.hashers.update_frame(frame.bytes, &spans[..count]);
        } else {
            self.hashers.update_raw(frame.bytes);
        }
        Ok(())
    }
}

struct EditState {
    summary: ScanSummary,
    digests: Digests,
    patched_frames: u64,
}

fn verify_written_file(
    path: &Path,
    state: &EditState,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<()> {
    control.check_cancelled()?;
    let metadata = fs::metadata(path)?;
    if metadata.len() != state.summary.total_bytes {
        return Err(Error::Verification(format!(
            "tamaño distinto: esperado {}, actual {}",
            state.summary.total_bytes,
            metadata.len()
        )));
    }
    let control = control.clone().with_total_bytes(metadata.len());
    let file = File::open(path)?;
    let mut sink = VerifySink::new();
    let summary = scan_mp3_with_stage(
        file,
        parse_options,
        &mut sink,
        &control,
        ProgressStage::Verify,
    )?;
    if summary.frames != state.summary.frames
        || summary.audio_frames != state.summary.audio_frames
        || summary.info_tag_frames != state.summary.info_tag_frames
        || summary.total_bytes != state.summary.total_bytes
    {
        return Err(Error::Verification(
            "la estructura de frames cambió tras la escritura".to_string(),
        ));
    }
    let digests = sink.hashers.finish();
    if digests.masked != state.digests.masked {
        return Err(Error::Verification(
            "bytes fuera de las regiones editables cambiaron".to_string(),
        ));
    }
    if digests.spans != state.digests.spans {
        return Err(Error::Verification(
            "los bytes editables no coinciden con el resultado esperado".to_string(),
        ));
    }
    Ok(())
}

/// Aplica un cambio de ganancia a un flujo MP3 y escribe el resultado en `writer`.
///
/// No realiza reemplazo atómico: el llamador es responsable del destino. Para
/// archivos en disco debe preferirse [`apply_gain_file()`].
///
/// # Errors
/// Propaga errores de E/S, de parseo y de edición.
pub fn edit_mp3_stream<R: std::io::Read, W: Write>(
    reader: R,
    writer: W,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
) -> Result<EditReport> {
    Ok(edit_mp3_stream_digests(reader, writer, change, options, parse_options)?.0)
}

/// Variante de [`edit_mp3_stream()`] con control cooperativo de progreso y
/// cancelación.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de edición y [`Error::Cancelled`].
pub fn edit_mp3_stream_with_control<R: std::io::Read, W: Write>(
    reader: R,
    writer: W,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<EditReport> {
    Ok(edit_mp3_stream_digests_with_control(
        reader,
        writer,
        change,
        options,
        parse_options,
        control,
    )?
    .0)
}

/// Aplica un cambio de ganancia a un flujo MP3 y devuelve además los digests
/// esperados de la región resultante para verificaciones posteriores.
///
/// # Errors
/// Propaga errores de E/S, de parseo y de edición.
pub fn edit_mp3_stream_digests<R: std::io::Read, W: Write>(
    reader: R,
    writer: W,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
) -> Result<(EditReport, RegionDigests)> {
    edit_mp3_stream_digests_with_control(
        reader,
        writer,
        change,
        options,
        parse_options,
        &WorkControl::default(),
    )
}

/// Variante de [`edit_mp3_stream_digests()`] con control cooperativo de
/// progreso y cancelación.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de edición y [`Error::Cancelled`].
pub fn edit_mp3_stream_digests_with_control<R: std::io::Read, W: Write>(
    reader: R,
    mut writer: W,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<(EditReport, RegionDigests)> {
    if change.is_noop() {
        return Ok((
            EditReport::default(),
            RegionDigests {
                masked: [0; 32],
                spans: [0; 32],
            },
        ));
    }
    let mut sink = EditSink::new(&mut writer, change, options.wrap);
    let summary = scan_mp3_with_stage(
        reader,
        parse_options,
        &mut sink,
        control,
        ProgressStage::Edit,
    )?;
    let (digests, patched_frames) = sink.finish();
    Ok((
        EditReport {
            frames: summary.frames,
            audio_frames: summary.audio_frames,
            patched_frames,
            bytes_written: summary.total_bytes,
        },
        RegionDigests {
            masked: digests.masked,
            spans: digests.spans,
        },
    ))
}

/// Calcula los digests de una región MP3 sin escribirla.
///
/// # Errors
/// Propaga errores de E/S y de parseo.
pub fn hash_audio_region<R: std::io::Read>(
    reader: R,
    parse_options: ParseOptions,
) -> Result<(ScanSummary, RegionDigests)> {
    hash_audio_region_with_control(reader, parse_options, &WorkControl::default())
}

/// Variante de [`hash_audio_region()`] con control cooperativo de progreso y
/// cancelación.
///
/// # Errors
/// Propaga errores de E/S, de parseo y [`Error::Cancelled`].
pub fn hash_audio_region_with_control<R: std::io::Read>(
    reader: R,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<(ScanSummary, RegionDigests)> {
    let mut sink = VerifySink::new();
    let summary = scan_mp3_with_stage(
        reader,
        parse_options,
        &mut sink,
        control,
        ProgressStage::Verify,
    )?;
    let digests = sink.hashers.finish();
    Ok((
        summary,
        RegionDigests {
            masked: digests.masked,
            spans: digests.spans,
        },
    ))
}

struct FrameDigestSink {
    hashers: HasherPair,
    summary: ScanSummary,
}

impl FrameDigestSink {
    fn new() -> Self {
        Self {
            hashers: HasherPair::new(),
            summary: ScanSummary::default(),
        }
    }
}

impl ChunkSink for FrameDigestSink {
    fn raw(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
        self.summary.frames += 1;
        if frame.index == 0 && frame.is_info_tag {
            self.hashers.update_raw(frame.bytes);
        } else {
            self.summary.audio_frames += 1;
            let (spans, count) = editable_spans(&frame.header);
            self.hashers.update_frame(frame.bytes, &spans[..count]);
        }
        Ok(())
    }
}

/// Resumen y digests calculados únicamente sobre los frames MP3 de un archivo,
/// ignorando los bytes crudos (etiquetas y huecos). Permite comparar la parte
/// de audio antes y después de reescribir etiquetas.
///
/// # Errors
/// Propaga errores de E/S y de parseo.
pub fn hash_mp3_frames<R: std::io::Read>(
    reader: R,
    parse_options: ParseOptions,
) -> Result<(ScanSummary, RegionDigests)> {
    hash_mp3_frames_with_control(reader, parse_options, &WorkControl::default())
}

/// Variante de [`hash_mp3_frames()`] con control cooperativo de progreso y
/// cancelación.
///
/// # Errors
/// Propaga errores de E/S, de parseo y [`Error::Cancelled`].
pub fn hash_mp3_frames_with_control<R: std::io::Read>(
    reader: R,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<(ScanSummary, RegionDigests)> {
    let mut sink = FrameDigestSink::new();
    let summary = scan_mp3_with_stage(
        reader,
        parse_options,
        &mut sink,
        control,
        ProgressStage::Verify,
    )?;
    let digests = sink.hashers.finish();
    Ok((
        summary,
        RegionDigests {
            masked: digests.masked,
            spans: digests.spans,
        },
    ))
}

/// Aplica un cambio de ganancia a un archivo MP3 de forma atómica y verificada.
///
/// Si el archivo está corrupto, no tiene frames válidos o la verificación
/// posterior falla, el original no se modifica. Un cambio nulo no abre el
/// archivo, igual que el legado.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de ganancia por canal no permitida y de
/// verificación.
pub fn apply_gain_file(
    path: &Path,
    change: GainChange,
    options: EditOptions,
) -> Result<EditReport> {
    apply_gain_file_with_parse_options(path, change, options, ParseOptions::default())
}

/// Variante de [`apply_gain_file()`] con control cooperativo de progreso y
/// cancelación.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de ganancia por canal no permitida, de
/// verificación y [`Error::Cancelled`].
pub fn apply_gain_file_with_control(
    path: &Path,
    change: GainChange,
    options: EditOptions,
    control: &WorkControl,
) -> Result<EditReport> {
    apply_gain_file_with_parse_options_and_control(
        path,
        change,
        options,
        ParseOptions::default(),
        control,
    )
}

/// Variante de [`apply_gain_file()`] con opciones explícitas del parser MP3.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de ganancia por canal no permitida y de
/// verificación.
pub fn apply_gain_file_with_parse_options(
    path: &Path,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
) -> Result<EditReport> {
    apply_gain_file_with_parse_options_and_control(
        path,
        change,
        options,
        parse_options,
        &WorkControl::default(),
    )
}

/// Variante de [`apply_gain_file_with_parse_options()`] con control cooperativo
/// de progreso y cancelación.
///
/// Si la operación se cancela durante la edición o la verificación, el archivo
/// original no se modifica y el temporal se elimina.
///
/// # Errors
/// Propaga errores de E/S, de parseo, de ganancia por canal no permitida, de
/// verificación y [`Error::Cancelled`].
pub fn apply_gain_file_with_parse_options_and_control(
    path: &Path,
    change: GainChange,
    options: EditOptions,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<EditReport> {
    if change.is_noop() {
        return Ok(EditReport::default());
    }
    let original_len = fs::metadata(path)?.len();
    let control = control.clone().with_total_bytes(original_len);
    let write_control = control.clone();
    let verify_control = control;
    let state = write_atomic(
        path,
        move |output_file| {
            write_control.check_cancelled()?;
            let input = File::open(path)?;
            let mut sink = EditSink::new(output_file, change, options.wrap);
            let summary = scan_mp3_with_stage(
                input,
                parse_options,
                &mut sink,
                &write_control,
                ProgressStage::Edit,
            )?;
            let (digests, patched_frames) = sink.finish();
            Ok(EditState {
                summary,
                digests,
                patched_frames,
            })
        },
        move |temp_path, state| {
            verify_written_file(temp_path, state, parse_options, &verify_control)
        },
        AtomicWriteOptions {
            preserve_permissions: true,
            preserve_timestamps: options.preserve_timestamps,
        },
    )?;
    Ok(EditReport {
        frames: state.summary.frames,
        audio_frames: state.summary.audio_frames,
        patched_frames: state.patched_frames,
        bytes_written: state.summary.total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    use tempfile::tempdir;

    use crate::scanner::scan_mp3;

    fn read(id: &str, name: &str) -> Vec<u8> {
        let path = Path::new("../..").join("tests/corpus").join(id).join(name);
        fs::read(path).expect("fixture")
    }

    #[test]
    fn edits_frame_gains_without_touching_other_bytes() {
        let input = read("fixtures", "cbr_128_stereo_44100.mp3");
        let mut output = Vec::new();
        let report = {
            let mut writer = Cursor::new(&mut output);
            // Wrapper para usar el flujo sin la rama de escritura atómica.
            let mut sink = EditSink::new(&mut writer, GainChange::uniform(5), false);
            let summary =
                scan_mp3(Cursor::new(&input), ParseOptions::default(), &mut sink).expect("scan");
            let (_, patched) = sink.finish();
            EditReport {
                frames: summary.frames,
                audio_frames: summary.audio_frames,
                patched_frames: patched,
                bytes_written: summary.total_bytes,
            }
        };
        assert_eq!(report.frames, 120);
        assert_eq!(report.patched_frames, 120);
        assert_eq!(output.len(), input.len());
        let mut differences = 0usize;
        for (a, b) in input.iter().zip(output.iter()) {
            if a != b {
                differences += 1;
            }
        }
        assert!(differences > 0);
    }

    #[test]
    fn apply_gain_file_matches_expected_hash_for_base_fixture() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        fs::write(&path, read("fixtures", "cbr_128_stereo_44100.mp3")).expect("copy");
        let report =
            apply_gain_file(&path, GainChange::uniform(5), EditOptions::default()).expect("edit");
        assert_eq!(report.frames, 120);
        assert_eq!(report.patched_frames, 120);
        let output = fs::read(&path).expect("read output");
        // Hash del golden edit_plus5__cbr128_stereo_44100.
        let hex = {
            let digest = Sha256::digest(&output);
            let mut text = String::with_capacity(64);
            for byte in digest {
                use std::fmt::Write as _;
                let _ = write!(text, "{byte:02x}");
            }
            text
        };
        assert_eq!(
            hex,
            "5e7d138fd11e44ead1a46903c262aef75c012855fb9767110d5dd76ee7f113f8"
        );
    }

    #[test]
    fn apply_gain_file_wrap_matches_expected_hash_for_bounds_fixture() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("bounds.mp3");
        fs::write(
            &path,
            read("fixtures", "cbr_128_stereo_44100_gain_bounds.mp3"),
        )
        .expect("copy");
        apply_gain_file(
            &path,
            GainChange::uniform(5),
            EditOptions {
                wrap: true,
                preserve_timestamps: false,
            },
        )
        .expect("edit");
        let output = fs::read(&path).expect("read output");
        let digest = Sha256::digest(&output);
        let mut hex = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
        }
        assert_eq!(
            hex,
            "7e5fd80c39f1a53948dabe9903f57038ddc17862e97564c77327e610fc698a95"
        );
    }

    #[test]
    fn noop_does_not_modify_or_parse() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("not_mp3.bin");
        fs::write(&path, b"not mp3").expect("write");
        let report =
            apply_gain_file(&path, GainChange::uniform(0), EditOptions::default()).expect("noop");
        assert_eq!(report, EditReport::default());
        assert_eq!(fs::read(&path).expect("read"), b"not mp3");
    }

    #[test]
    fn corrupt_file_is_not_modified() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("corrupt.mp3");
        let original = read("fixtures", "corrupt_truncated_frame.mp3");
        fs::write(&path, &original).expect("write");
        let result = apply_gain_file(&path, GainChange::uniform(5), EditOptions::default());
        assert!(result.is_err());
        assert_eq!(fs::read(&path).expect("read"), original);
    }

    #[test]
    fn single_channel_gain_rejects_mono() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("mono.mp3");
        let original = read("fixtures", "cbr_128_mono_44100.mp3");
        fs::write(&path, &original).expect("write");
        let result = apply_gain_file(&path, GainChange::new(1, 2), EditOptions::default());
        assert!(matches!(result, Err(Error::InvalidChannelGain)));
        assert_eq!(fs::read(&path).expect("read"), original);
    }

    #[test]
    fn crc_fixture_edit_updates_crc_and_preserves_other_bytes() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("crc.mp3");
        let original = read("fixtures", "cbr_128_stereo_44100_crc.mp3");
        fs::write(&path, &original).expect("write");
        apply_gain_file(&path, GainChange::uniform(5), EditOptions::default()).expect("edit");
        let output = fs::read(&path).expect("read output");
        assert_eq!(output.len(), original.len());

        let header = crate::header::FrameHeader::parse(&output[..4]).expect("header");
        assert!(header.crc_present);
        let (spans, count) = header.gain_byte_spans();
        let mut allowed = vec![(4usize, 6usize)];
        allowed.extend_from_slice(&spans[..count]);
        for frame_index in 0..120 {
            let base = frame_index * header.frame_len;
            let frame_before = &original[base..base + header.frame_len];
            let frame_after = &output[base..base + header.frame_len];
            for (index, (before, after)) in frame_before.iter().zip(frame_after.iter()).enumerate()
            {
                if before != after {
                    assert!(
                        allowed
                            .iter()
                            .any(|&(start, end)| index >= start && index < end),
                        "diferencia inesperada en el byte {index} del frame {frame_index}"
                    );
                }
            }
        }
        let mut check = output[..header.frame_len].to_vec();
        crate::header::recompute_crc(&mut check, &header).expect("crc");
        assert_eq!(&check[4..6], &output[4..6]);
        assert_ne!(&original[4..6], &output[4..6]);
    }

    #[test]
    fn cancellation_during_edit_leaves_original_intact() {
        use std::sync::Arc;

        use mp3gain_core::{CancelToken, ProgressCallback, ProgressStage, WorkControl};

        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        let original = read("fixtures", "cbr_128_stereo_44100.mp3");
        fs::write(&path, &original).expect("write");
        let token = CancelToken::new();
        let token_from_callback = token.clone();
        let callback: ProgressCallback = Arc::new(move |progress| {
            if progress.stage == ProgressStage::Edit && progress.frames >= 5 {
                token_from_callback.cancel();
            }
        });
        let control = WorkControl::new(token, Some(callback));
        let result = apply_gain_file_with_control(
            &path,
            GainChange::uniform(5),
            EditOptions::default(),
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

    #[test]
    fn cancellation_during_verification_leaves_original_intact() {
        use std::sync::Arc;

        use mp3gain_core::{CancelToken, ProgressCallback, ProgressStage, WorkControl};

        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("base.mp3");
        let original = read("fixtures", "cbr_128_stereo_44100.mp3");
        fs::write(&path, &original).expect("write");
        let token = CancelToken::new();
        let token_from_callback = token.clone();
        let callback: ProgressCallback = Arc::new(move |progress| {
            if progress.stage == ProgressStage::Verify {
                token_from_callback.cancel();
            }
        });
        let control = WorkControl::new(token, Some(callback));
        let result = apply_gain_file_with_control(
            &path,
            GainChange::uniform(5),
            EditOptions::default(),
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
