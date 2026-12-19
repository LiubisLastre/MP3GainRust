//! Análisis de las etiquetas situadas al final de un archivo MP3.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use mp3gain_core::{Error, Result};

use crate::ape::{ApeTag, build_ape_tag, try_read_ape};
use crate::info::ReplayGainInfo;

/// Contexto de etiquetas al final del archivo, equivalente a
/// `struct FileTagsStruct` más la información leída.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ApeFileContext {
    /// Información de ganancia leída de la etiqueta APE.
    pub info: ReplayGainInfo,
    /// Offset donde comienzan las etiquetas finales (fin del audio).
    pub tag_offset: u64,
    /// Etiqueta APE encontrada, si existe.
    pub ape: Option<ApeTag>,
    /// Etiqueta Lyrics3v2 completa (incluye ID3v1 si lo había), tal como la
    /// conserva el legado.
    pub lyrics3: Option<Vec<u8>>,
    /// Etiqueta ID3v1 cruda de 128 bytes, si existe.
    pub id3v1: Option<Vec<u8>>,
}

fn read_exact_at(file: &mut File, offset: u64, buffer: &mut [u8]) -> Result<bool> {
    file.seek(SeekFrom::Start(offset))?;
    match file.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(Error::Io(error)),
    }
}

fn read_id3v1(file: &mut File, tag_offset: &mut i64, id3v1: &mut Option<Vec<u8>>) -> Result<bool> {
    if *tag_offset < 128 {
        return Ok(false);
    }
    let offset = u64::try_from(*tag_offset - 128)
        .map_err(|_| Error::InvalidTag("offset ID3v1 negativo".to_string()))?;
    let mut buffer = [0u8; 128];
    if !read_exact_at(file, offset, &mut buffer)? {
        return Ok(false);
    }
    if &buffer[0..3] != b"TAG" {
        return Ok(false);
    }
    *id3v1 = Some(buffer.to_vec());
    *tag_offset -= 128;
    Ok(true)
}

fn lyrics3_number(bytes: &[u8]) -> Option<usize> {
    let mut value = 0usize;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + usize::from(byte - b'0');
    }
    Some(value)
}

fn read_lyrics3(
    file: &mut File,
    tag_offset: &mut i64,
    id3v1: &mut Option<Vec<u8>>,
    lyrics3: &mut Option<Vec<u8>>,
) -> Result<bool> {
    if *tag_offset < 128 {
        return Ok(false);
    }
    let id3_offset = u64::try_from(*tag_offset - 128)
        .map_err(|_| Error::InvalidTag("offset ID3v1 negativo".to_string()))?;
    let mut id3_buffer = [0u8; 128];
    if !read_exact_at(file, id3_offset, &mut id3_buffer)? || &id3_buffer[0..3] != b"TAG" {
        return Ok(false);
    }
    // El legado guarda el ID3v1 antes de validar Lyrics3.
    *id3v1 = Some(id3_buffer.to_vec());
    if *tag_offset < 128 + 15 {
        return Ok(false);
    }
    let footer_offset = u64::try_from(*tag_offset - 128 - 15)
        .map_err(|_| Error::InvalidTag("offset Lyrics3 negativo".to_string()))?;
    let mut footer = [0u8; 15];
    if !read_exact_at(file, footer_offset, &mut footer)? || &footer[6..15] != b"LYRICS200" {
        return Ok(false);
    }
    let len = lyrics3_number(&footer[0..6]).unwrap_or(0);
    let total = 128i64 + 15 + len as i64;
    if *tag_offset < total {
        return Ok(false);
    }
    let begin_offset = u64::try_from(*tag_offset - total)
        .map_err(|_| Error::InvalidTag("offset Lyrics3 negativo".to_string()))?;
    let mut begin = [0u8; 11];
    if !read_exact_at(file, begin_offset, &mut begin)? || &begin != b"LYRICSBEGIN" {
        return Ok(false);
    }
    let tag_len = usize::try_from(total)
        .map_err(|_| Error::InvalidTag("tamaño Lyrics3 inválido".to_string()))?;
    let mut tag = vec![0u8; tag_len];
    if !read_exact_at(file, begin_offset, &mut tag)? {
        return Ok(false);
    }
    *tag_offset -= total;
    *lyrics3 = Some(tag);
    Ok(true)
}

/// Lee las etiquetas finales (APE, Lyrics3v2, ID3v1) y la información de
/// ganancia APE, replicando `ReadMP3GainAPETag()` del legado.
///
/// # Errors
/// Propaga errores de E/S.
pub fn read_ape_context(path: &Path) -> Result<ApeFileContext> {
    let mut file = File::open(path)?;
    read_ape_context_from_file(&mut file)
}

/// Variante de [`read_ape_context()`] que reutiliza un archivo ya abierto.
///
/// # Errors
/// Propaga errores de E/S.
pub fn read_ape_context_from_file(file: &mut File) -> Result<ApeFileContext> {
    let len = file.metadata()?.len();
    let mut tag_offset = len as i64;
    let mut info = ReplayGainInfo::default();
    let mut ape = None;
    let mut lyrics3 = None;
    let mut id3v1 = None;

    loop {
        let before = tag_offset;
        if let Some(found) = try_read_ape(&mut *file, &mut tag_offset, &mut info)? {
            ape = Some(found);
        }
        read_lyrics3(&mut *file, &mut tag_offset, &mut id3v1, &mut lyrics3)?;
        read_id3v1(&mut *file, &mut tag_offset, &mut id3v1)?;
        if tag_offset == before {
            break;
        }
    }

    let tag_offset = if tag_offset >= 0 && (tag_offset as u64) <= len {
        tag_offset as u64
    } else {
        len
    };
    Ok(ApeFileContext {
        info,
        tag_offset,
        ape,
        lyrics3,
        id3v1,
    })
}

/// Reescribe las etiquetas finales de un archivo ya abierto, conservando el
/// audio y la etiqueta ID3v2 inicial, igual que `WriteMP3GainAPETag()`.
///
/// Se usa únicamente sobre archivos temporales durante las escrituras atómicas.
///
/// # Errors
/// Propaga errores de E/S.
pub fn rewrite_trailing_in_place(file: &mut File, info: &ReplayGainInfo) -> Result<()> {
    use std::io::Write;

    let context = read_ape_context_from_file(file)?;
    let trailing = build_trailing_bytes(info, &context);
    file.seek(SeekFrom::Start(context.tag_offset))?;
    file.write_all(&trailing)?;
    file.set_len(context.tag_offset + trailing.len() as u64)?;
    file.flush()?;
    Ok(())
}

/// Devuelve los bytes que deben escribirse tras la zona de audio cuando se
/// reescribe una etiqueta APE: la nueva etiqueta APE (si tiene campos) seguida
/// de Lyrics3v2 o, en su defecto, ID3v1, igual que el legado.
#[must_use]
pub fn build_trailing_bytes(info: &ReplayGainInfo, context: &ApeFileContext) -> Vec<u8> {
    let mut out = build_ape_tag(info, context.ape.as_ref());
    if let Some(lyrics3) = &context.lyrics3 {
        out.extend_from_slice(lyrics3);
    } else if let Some(id3v1) = &context.id3v1 {
        out.extend_from_slice(id3v1);
    }
    out
}
