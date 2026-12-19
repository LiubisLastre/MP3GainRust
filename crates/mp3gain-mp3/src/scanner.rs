//! Escaneo streaming de frames MP3 con emisión de bytes crudos y frames.

use std::io::Read;

use mp3gain_core::{Error, ParseOptions, ProgressStage, Result, WorkControl};

use crate::header::{FrameHeader, HeaderCandidate, parse_candidate};

/// Capacidad del buffer de lectura del escáner.
const BUFFER_CAPACITY: usize = 64 * 1024;

/// Referencia a un frame emitido por el escáner.
#[derive(Debug, Clone, Copy)]
pub struct FrameRef<'a> {
    /// Offset del frame dentro del archivo.
    pub offset: u64,
    /// Índice ordinal del frame (el primero aceptado es 0).
    pub index: u64,
    /// Cabecera interpretada del frame.
    pub header: FrameHeader,
    /// Bytes completos del frame, incluida la cabecera.
    pub bytes: &'a [u8],
    /// `true` si el primer frame contiene una cabecera Xing/Info.
    pub is_info_tag: bool,
}

/// Sumidero que recibe los bytes crudos y los frames de un MP3.
pub trait ChunkSink {
    /// Recibe bytes que no pertenecen a ningún frame (etiquetas iniciales,
    /// huecos entre frames y cola final).
    ///
    /// # Errors
    /// Propaga el error del sumidero.
    fn raw(&mut self, bytes: &[u8]) -> Result<()>;

    /// Recibe un frame completo.
    ///
    /// # Errors
    /// Propaga el error del sumidero.
    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()>;
}

/// Resumen del escaneo de un MP3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScanSummary {
    /// Total de frames aceptados (incluido el frame Xing/Info si existe).
    pub frames: u64,
    /// Frames de audio (excluye el frame Xing/Info).
    pub audio_frames: u64,
    /// Frames Xing/Info detectados (como máximo uno).
    pub info_tag_frames: u64,
    /// Total de bytes emitidos entre bytes crudos y frames.
    pub total_bytes: u64,
}

struct ByteBuffer<R: Read> {
    inner: R,
    buffer: Vec<u8>,
    position: usize,
    length: usize,
    eof: bool,
}

impl<R: Read> ByteBuffer<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            buffer: vec![0; BUFFER_CAPACITY],
            position: 0,
            length: 0,
            eof: false,
        }
    }

    fn available(&self) -> usize {
        self.length - self.position
    }

    fn data(&self) -> &[u8] {
        &self.buffer[self.position..self.length]
    }

    fn compact(&mut self) {
        if self.position > 0 {
            let remaining = self.length - self.position;
            self.buffer.copy_within(self.position..self.length, 0);
            self.position = 0;
            self.length = remaining;
        }
    }

    fn refill(&mut self) -> Result<usize> {
        if self.eof {
            return Ok(0);
        }
        self.compact();
        if self.length == self.buffer.len() {
            return Ok(0);
        }
        let read = self.inner.read(&mut self.buffer[self.length..])?;
        if read == 0 {
            self.eof = true;
        } else {
            self.length += read;
        }
        Ok(read)
    }

    fn ensure(&mut self, needed: usize) -> Result<()> {
        while self.available() < needed && !self.eof {
            let read = self.refill()?;
            if read == 0 {
                break;
            }
        }
        Ok(())
    }

    fn consume(&mut self, count: usize) {
        self.position += count;
    }
}

/// Escanea un MP3 en streaming y entrega cada byte exactamente una vez.
///
/// Reproduce la búsqueda de frames del legado: salta una etiqueta ID3v2 inicial,
/// busca sincronización con validación de versión/frecuencia/layer, exige la
/// misma versión y frecuencia para los frames posteriores y deja los bytes
/// ajenos a frames como bytes crudos. Un frame Xing/Info inicial se marca con
/// [`FrameRef::is_info_tag`] y no se considera frame de audio.
///
/// # Errors
/// Devuelve [`Error::NoValidFrames`] si no hay ningún frame Layer III válido,
/// [`Error::FreeFormatNotSupported`] si el archivo solo contiene formato libre,
/// [`Error::UnsupportedLayer`] para Layer I/II en la búsqueda inicial (salvo
/// `reckless`), [`Error::TruncatedFrame`] si el primer frame está incompleto y
/// cualquier error de E/S o del sumidero.
pub fn scan_mp3<R: Read, S: ChunkSink>(
    reader: R,
    options: ParseOptions,
    sink: &mut S,
) -> Result<ScanSummary> {
    scan_mp3_with_control(reader, options, sink, &WorkControl::default())
}

/// Variante de [`scan_mp3()`] con control cooperativo de progreso y cancelación.
///
/// Emite eventos con [`ProgressStage::Scan`] y comprueba la cancelación en cada
/// iteración del escáner. El total de bytes se toma de
/// [`WorkControl::total_bytes()`] si el llamador lo fijó.
///
/// # Errors
/// Propaga los errores de [`scan_mp3()`] y [`Error::Cancelled`] si el control se
/// cancela.
pub fn scan_mp3_with_control<R: Read, S: ChunkSink>(
    reader: R,
    options: ParseOptions,
    sink: &mut S,
    control: &WorkControl,
) -> Result<ScanSummary> {
    scan_mp3_with_stage(reader, options, sink, control, ProgressStage::Scan)
}

pub(crate) fn scan_mp3_with_stage<R: Read, S: ChunkSink>(
    reader: R,
    options: ParseOptions,
    sink: &mut S,
    control: &WorkControl,
    stage: ProgressStage,
) -> Result<ScanSummary> {
    let mut input = ByteBuffer::new(reader);
    let mut summary = ScanSummary::default();
    let mut first_stream_format: Option<(mp3gain_core::MpegVersion, u32)> = None;
    let mut saw_free_format = false;

    control.check_cancelled()?;

    // Saltar una etiqueta ID3v2 al inicio, emitiendo sus bytes como crudos.
    input.ensure(10)?;
    let id3_tag_size = {
        let data = input.data();
        if data.len() >= 10 && &data[0..3] == b"ID3" && data[3] != 0xFF && data[4] != 0xFF {
            Some(
                (((data[6] as usize) << 21)
                    | ((data[7] as usize) << 14)
                    | ((data[8] as usize) << 7)
                    | data[9] as usize)
                    .saturating_add(10),
            )
        } else {
            None
        }
    };
    if let Some(size) = id3_tag_size {
        let mut remaining = size;
        while remaining > 0 {
            control.check_cancelled()?;
            if input.available() == 0 {
                input.ensure(1)?;
                if input.available() == 0 {
                    break;
                }
            }
            let chunk = remaining.min(input.available());
            let start = input.position;
            let end = start + chunk;
            sink.raw(&input.buffer[start..end])?;
            input.consume(chunk);
            summary.total_bytes += chunk as u64;
            remaining -= chunk;
            control.report(stage, summary.total_bytes, summary.frames);
        }
    }

    loop {
        control.check_cancelled()?;
        input.ensure(4)?;
        let available = input.available();
        if available == 0 {
            break;
        }
        if available < 4 {
            let start = input.position;
            sink.raw(&input.buffer[start..input.length])?;
            input.consume(available);
            summary.total_bytes += available as u64;
            control.report(stage, summary.total_bytes, summary.frames);
            break;
        }

        let mut found: Option<(usize, FrameHeader)> = None;
        let mut unsupported_layer: Option<u8> = None;
        let mut free_format_here = false;
        {
            let data = input.data();
            let limit = data.len().saturating_sub(3);
            let mut index = 0usize;
            while index < limit {
                if index % 4096 == 0 {
                    control.check_cancelled()?;
                }
                match parse_candidate(&data[index..index + 4]) {
                    HeaderCandidate::Valid(header) => {
                        if let Some((version, sample_rate)) = first_stream_format {
                            if header.version != version || header.sample_rate != sample_rate {
                                index += 1;
                                continue;
                            }
                        }
                        found = Some((index, header));
                        break;
                    }
                    HeaderCandidate::FreeFormat => {
                        free_format_here = true;
                        index += 1;
                    }
                    HeaderCandidate::UnsupportedLayer(layer) => {
                        if first_stream_format.is_none() && !options.reckless {
                            unsupported_layer = Some(layer);
                            break;
                        }
                        index += 1;
                    }
                    HeaderCandidate::NotSync => index += 1,
                }
            }
        }
        if let Some(layer) = unsupported_layer {
            return Err(Error::UnsupportedLayer(layer));
        }
        if free_format_here {
            saw_free_format = true;
        }

        if let Some((offset_in_buffer, header)) = found {
            if offset_in_buffer > 0 {
                let start = input.position;
                let end = start + offset_in_buffer;
                let raw = input.buffer[start..end].to_vec();
                sink.raw(&raw)?;
                input.consume(offset_in_buffer);
                summary.total_bytes += offset_in_buffer as u64;
                control.report(stage, summary.total_bytes, summary.frames);
            }
            control.check_cancelled()?;
            input.ensure(header.frame_len)?;
            if input.available() < header.frame_len {
                if first_stream_format.is_none() {
                    return Err(Error::TruncatedFrame {
                        offset: summary.total_bytes,
                    });
                }
                let remaining = input.available();
                let start = input.position;
                sink.raw(&input.buffer[start..start + remaining])?;
                input.consume(remaining);
                summary.total_bytes += remaining as u64;
                control.report(stage, summary.total_bytes, summary.frames);
                break;
            }
            control.check_cancelled()?;
            let frame_index = summary.frames;
            let frame_offset = summary.total_bytes;
            let frame_bytes = &input.buffer[input.position..input.position + header.frame_len];
            let is_info_tag = frame_index == 0 && header.is_info_tag(frame_bytes);
            let frame = FrameRef {
                offset: frame_offset,
                index: frame_index,
                header,
                bytes: frame_bytes,
                is_info_tag,
            };
            sink.frame(frame)?;
            input.consume(header.frame_len);
            summary.total_bytes += header.frame_len as u64;
            summary.frames += 1;
            if is_info_tag {
                summary.info_tag_frames += 1;
            } else {
                summary.audio_frames += 1;
            }
            control.report(stage, summary.total_bytes, summary.frames);
            if first_stream_format.is_none() {
                first_stream_format = Some((header.version, header.sample_rate));
            }
            continue;
        }

        // No hay cabecera completa en la parte explorada: conservar los últimos
        // tres bytes por si una cabecera cruza el límite del buffer.
        let emit = input.available().saturating_sub(3);
        if emit == 0 {
            // Con available >= 4 este caso no se alcanza; evitamos un bucle
            // infinito si algo cambia emitiendo todo.
            let remaining = input.available();
            let start = input.position;
            sink.raw(&input.buffer[start..start + remaining])?;
            input.consume(remaining);
            summary.total_bytes += remaining as u64;
            control.report(stage, summary.total_bytes, summary.frames);
            break;
        }
        let start = input.position;
        sink.raw(&input.buffer[start..start + emit])?;
        input.consume(emit);
        summary.total_bytes += emit as u64;
        control.report(stage, summary.total_bytes, summary.frames);
    }

    if summary.frames == 0 {
        if saw_free_format {
            return Err(Error::FreeFormatNotSupported);
        }
        return Err(Error::NoValidFrames);
    }
    control.report(stage, summary.total_bytes, summary.frames);
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    use crate::header::FrameHeader;

    #[derive(Default)]
    struct CollectSink {
        raw: Vec<u8>,
        frames: Vec<(u64, u64, bool)>,
    }

    impl ChunkSink for CollectSink {
        fn raw(&mut self, bytes: &[u8]) -> Result<()> {
            self.raw.extend_from_slice(bytes);
            Ok(())
        }

        fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
            self.frames
                .push((frame.offset, frame.index, frame.is_info_tag));
            Ok(())
        }
    }

    #[test]
    fn scans_synthetic_fixture_and_emits_every_byte() {
        let data =
            std::fs::read("../../tests/corpus/fixtures/cbr_128_stereo_44100.mp3").expect("fixture");
        let mut sink = CollectSink::default();
        let summary =
            scan_mp3(Cursor::new(&data), ParseOptions::default(), &mut sink).expect("scan");
        assert_eq!(summary.frames, 120);
        assert_eq!(summary.audio_frames, 120);
        assert_eq!(summary.info_tag_frames, 0);
        assert_eq!(summary.total_bytes, data.len() as u64);
        let frame_bytes = summary.frames * 417;
        assert_eq!(sink.raw.len() as u64 + frame_bytes, data.len() as u64);
    }

    #[test]
    fn rejects_non_mp3_without_frames() {
        let mut sink = CollectSink::default();
        let result = scan_mp3(
            Cursor::new(b"not an mp3 file at all".as_slice()),
            ParseOptions::default(),
            &mut sink,
        );
        assert!(matches!(result, Err(Error::NoValidFrames)));
    }

    #[test]
    fn detects_info_tag_frame_in_real_lame_file() {
        let data = std::fs::read("../../tests/corpus/real/mpeg1_44100_stereo_cbr_128.mp3")
            .expect("real fixture");
        let mut sink = CollectSink::default();
        let summary =
            scan_mp3(Cursor::new(&data), ParseOptions::default(), &mut sink).expect("scan");
        assert_eq!(summary.info_tag_frames, 1);
        assert_eq!(summary.frames, summary.audio_frames + 1);
        assert!(sink.frames[0].2);
        assert_eq!(summary.total_bytes, data.len() as u64);
    }

    #[test]
    fn header_parse_matches_scanner_first_frame() {
        let header = FrameHeader::parse(&[0xFF, 0xFB, 0x90, 0x00]).expect("header");
        assert_eq!(header.frame_len, 417);
        let data =
            std::fs::read("../../tests/corpus/fixtures/cbr_128_stereo_44100.mp3").expect("fixture");
        let first = FrameHeader::parse(&data[..4]).expect("first header");
        assert_eq!(first, header);
    }
}
