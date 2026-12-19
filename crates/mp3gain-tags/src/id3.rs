//! Lectura y escritura de etiquetas ID3v2.2/v2.3/v2.4 e ID3v1 con el formato
//! compatible con MP3Gain 1.6.2.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use mp3gain_core::{Error, Result};

use crate::info::{
    ReplayGainInfo, format_ape_minmax, format_id3_gain, format_id3_peak, format_id3_undo,
    parse_leading_f64,
};

const TAGFL_UNSYNC: u8 = 0x80;
const TAGFL_EXTHDR: u8 = 0x40;
const TAGFL_EXPR: u8 = 0x20;
const TAGFL_FOOTER: u8 = 0x10;

const FRAMEFL_BAD: u32 = 0x00f0;
const FRAMEFL_TAGALTER: u32 = 0x4000;
const FRAMEFL_GROUP: u32 = 0x0040;
const FRAMEFL_COMPR: u32 = 0x0008;
const FRAMEFL_CRYPT: u32 = 0x0004;
const FRAMEFL_UNSYNC: u32 = 0x0002;
const FRAMEFL_DLEN: u32 = 0x0001;

const ID3V22_UPGRADE: &[(&[u8; 3], &[u8; 4])] = &[
    (b"BUF", b"RBUF"),
    (b"CNT", b"PCNT"),
    (b"COM", b"COMM"),
    (b"CRA", b"AENC"),
    (b"ETC", b"ETCO"),
    (b"EQU", b"EQUA"),
    (b"GEO", b"GEOB"),
    (b"IPL", b"IPLS"),
    (b"LNK", b"LINK"),
    (b"MCI", b"MCDI"),
    (b"MLL", b"MLLT"),
    (b"PIC", b"APIC"),
    (b"POP", b"POPM"),
    (b"REV", b"RVRB"),
    (b"RVA", b"RVAD"),
    (b"SLT", b"SYLT"),
    (b"STC", b"SYTC"),
    (b"TAL", b"TALB"),
    (b"TBP", b"TBPM"),
    (b"TCM", b"TCOM"),
    (b"TCO", b"TCON"),
    (b"TCR", b"TCOP"),
    (b"TDA", b"TDAT"),
    (b"TDY", b"TDLY"),
    (b"TEN", b"TENC"),
    (b"TFT", b"TFLT"),
    (b"TIM", b"TIME"),
    (b"TKE", b"TKEY"),
    (b"TLA", b"TLAN"),
    (b"TLE", b"TLEN"),
    (b"TMT", b"TMED"),
    (b"TOA", b"TOPE"),
    (b"TOF", b"TOFN"),
    (b"TOL", b"TOLY"),
    (b"TOR", b"TORY"),
    (b"TOT", b"TOAL"),
    (b"TP1", b"TPE1"),
    (b"TP2", b"TPE2"),
    (b"TP3", b"TPE3"),
    (b"TP4", b"TPE4"),
    (b"TPA", b"TPOS"),
    (b"TPB", b"TPUB"),
    (b"TRC", b"TSRC"),
    (b"TRD", b"TRDA"),
    (b"TRK", b"TRCK"),
    (b"TSI", b"TSIZ"),
    (b"TSS", b"TSSE"),
    (b"TT1", b"TIT1"),
    (b"TT2", b"TIT2"),
    (b"TT3", b"TIT3"),
    (b"TXT", b"TEXT"),
    (b"TXX", b"TXXX"),
    (b"TYE", b"TYER"),
    (b"UFI", b"UFID"),
    (b"ULT", b"USLT"),
    (b"WAF", b"WOAF"),
    (b"WAR", b"WOAR"),
    (b"WAS", b"WOAS"),
    (b"WCM", b"WCOM"),
    (b"WCP", b"WCOP"),
    (b"WPB", b"WPUB"),
    (b"WXX", b"WXXX"),
];

/// Frame ID3v2 conservado en memoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id3Frame {
    /// Identificador de 4 caracteres.
    pub id: [u8; 4],
    /// Flags de frame en formato de 16 bits del legado.
    pub flags: u32,
    /// Bytes de parámetros de flags al inicio de `data`.
    pub hskip: usize,
    /// Datos del frame (sin la cabecera de 10 bytes).
    pub data: Vec<u8>,
}

/// Etiqueta ID3v2 parseada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id3Tag {
    /// Offset de la etiqueta dentro del archivo.
    pub offset: u64,
    /// Longitud total de la etiqueta, incluida cabecera y footer si existe.
    pub length: u64,
    /// Versión en formato `(major << 8) | revision`; 0 para conversiones de ID3v1.
    pub version: u16,
    /// Flags de la cabecera de la etiqueta.
    pub flags: u8,
    /// Frames en el orden original.
    pub frames: Vec<Id3Frame>,
}

fn syncsafe_to_usize(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes[..4].iter().any(|&byte| byte & 0x80 != 0) {
        return None;
    }
    Some(
        ((bytes[0] as usize) << 21)
            | ((bytes[1] as usize) << 14)
            | ((bytes[2] as usize) << 7)
            | bytes[3] as usize,
    )
}

fn syncsafe_from_usize(value: usize) -> [u8; 4] {
    [
        ((value >> 21) & 0x7f) as u8,
        ((value >> 14) & 0x7f) as u8,
        ((value >> 7) & 0x7f) as u8,
        (value & 0x7f) as u8,
    ]
}

fn get_unsync_data(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut index = 0usize;
    while index < src.len() {
        out.push(src[index]);
        if src[index] == 0xff && index + 1 < src.len() && src[index + 1] == 0x00 {
            index += 1;
        }
        index += 1;
    }
    out
}

fn put_unsync_len(src: &[u8]) -> usize {
    let mut len = 0usize;
    for (index, &byte) in src.iter().enumerate() {
        len += 1;
        if byte == 0xff
            && (index + 1 == src.len() || src[index + 1] == 0x00 || (src[index + 1] & 0xe0) == 0xe0)
        {
            len += 1;
        }
    }
    len
}

fn put_unsync_data(src: &[u8], dest: &mut [u8]) -> usize {
    let mut out_index = 0usize;
    for (index, &byte) in src.iter().enumerate() {
        dest[out_index] = byte;
        out_index += 1;
        if byte == 0xff
            && (index + 1 == src.len() || src[index + 1] == 0x00 || (src[index + 1] & 0xe0) == 0xe0)
        {
            dest[out_index] = 0x00;
            out_index += 1;
        }
    }
    out_index
}

fn read_exact_at(file: &mut File, offset: u64, buffer: &mut [u8]) -> Result<bool> {
    file.seek(SeekFrom::Start(offset))?;
    match file.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(Error::Io(error)),
    }
}

fn read_exact_at_path(path: &Path, offset: u64, buffer: &mut [u8]) -> Result<bool> {
    let mut file = File::open(path)?;
    read_exact_at(&mut file, offset, buffer)
}

fn read_vec_at(file: &mut File, offset: u64, len: usize) -> Result<Option<Vec<u8>>> {
    let mut data = vec![0u8; len];
    if !read_exact_at(file, offset, &mut data)? {
        return Ok(None);
    }
    Ok(Some(data))
}

fn frame_id(bytes: &[u8]) -> [u8; 4] {
    [bytes[0], bytes[1], bytes[2], bytes[3]]
}

fn parse_syncsafe_at(data: &[u8], offset: usize) -> Result<usize> {
    syncsafe_to_usize(&data[offset..offset + 4])
        .ok_or_else(|| Error::InvalidTag("entero syncsafe inválido en ID3v2".to_string()))
}

fn parse_v2_tag_at(file: &mut File, offset: u64) -> Result<Option<Id3Tag>> {
    let mut header = [0u8; 10];
    if !read_exact_at(file, offset, &mut header)? {
        return Ok(None);
    }
    if &header[0..3] != b"ID3" {
        return Ok(None);
    }
    let major = header[3];
    let revision = header[4];
    let flags = header[5];
    match major {
        2 => {
            if flags & !TAGFL_UNSYNC != 0 {
                return Err(Error::InvalidTag("flags ID3v2.2 no soportados".to_string()));
            }
        }
        3 => {
            if flags & !(TAGFL_UNSYNC | TAGFL_EXTHDR | TAGFL_EXPR) != 0 {
                return Err(Error::InvalidTag("flags ID3v2.3 no soportados".to_string()));
            }
        }
        4 => {
            if flags & !(TAGFL_UNSYNC | TAGFL_EXTHDR | TAGFL_EXPR | TAGFL_FOOTER) != 0 {
                return Err(Error::InvalidTag("flags ID3v2.4 no soportados".to_string()));
            }
        }
        _ => return Err(Error::InvalidTag("versión ID3v2 no soportada".to_string())),
    }
    let declared_len = syncsafe_to_usize(&header[6..10])
        .ok_or_else(|| Error::InvalidTag("tamaño ID3v2 syncsafe inválido".to_string()))?;
    let total_length = 10u64
        + declared_len as u64
        + if major == 4 && flags & TAGFL_FOOTER != 0 {
            10
        } else {
            0
        };
    let Some(mut body) = read_vec_at(file, offset + 10, declared_len)? else {
        return Err(Error::InvalidTag("etiqueta ID3v2 truncada".to_string()));
    };

    if major != 4 && flags & TAGFL_UNSYNC != 0 {
        body = get_unsync_data(&body);
    }
    let dlen = body.len();
    let mut p = 0usize;
    if flags & TAGFL_EXTHDR != 0 {
        if p + 6 > dlen {
            return Err(Error::InvalidTag(
                "extended header ID3v2 truncado".to_string(),
            ));
        }
        if major == 4 {
            let k = parse_syncsafe_at(&body, p)?;
            if k > dlen {
                return Err(Error::InvalidTag(
                    "extended header ID3v2 inválido".to_string(),
                ));
            }
            p += k;
        } else if major == 3 {
            let k = u32::from_be_bytes([body[p], body[p + 1], body[p + 2], body[p + 3]]) as usize;
            if k > dlen {
                return Err(Error::InvalidTag(
                    "extended header ID3v2 inválido".to_string(),
                ));
            }
            p += 4 + k;
        }
    }

    let mut frames = Vec::new();
    while p < dlen && body[p] != 0 {
        let (id, flen, fflags, header_len) = match major {
            2 => {
                if p + 6 > dlen {
                    return Err(Error::InvalidTag("frame ID3v2.2 truncado".to_string()));
                }
                let raw_id = [body[p], body[p + 1], body[p + 2]];
                let mut upgraded = [0u8; 4];
                for (old, new) in ID3V22_UPGRADE {
                    if &raw_id == *old {
                        upgraded = **new;
                        break;
                    }
                }
                let flen = ((body[p + 3] as usize) << 16)
                    | ((body[p + 4] as usize) << 8)
                    | body[p + 5] as usize;
                (upgraded, flen, 0u32, 6usize)
            }
            3 => {
                if p + 10 > dlen {
                    return Err(Error::InvalidTag("frame ID3v2.3 truncado".to_string()));
                }
                let id = frame_id(&body[p..p + 4]);
                let flen = u32::from_be_bytes([body[p + 4], body[p + 5], body[p + 6], body[p + 7]])
                    as usize;
                let mut fflags = ((body[p + 8] as u32) << 7) & 0xff00;
                if body[p + 9] & 0x80 != 0 {
                    fflags |= FRAMEFL_COMPR | FRAMEFL_DLEN;
                }
                if body[p + 9] & 0x40 != 0 {
                    fflags |= FRAMEFL_CRYPT;
                }
                if body[p + 9] & 0x20 != 0 {
                    fflags |= FRAMEFL_GROUP;
                }
                if body[p + 9] & 0x1f != 0 {
                    fflags |= FRAMEFL_BAD;
                }
                (id, flen, fflags, 10usize)
            }
            _ => {
                if p + 10 > dlen {
                    return Err(Error::InvalidTag("frame ID3v2.4 truncado".to_string()));
                }
                let id = frame_id(&body[p..p + 4]);
                let flen = parse_syncsafe_at(&body, p + 4)?;
                let fflags = ((body[p + 8] as u32) << 8) | body[p + 9] as u32;
                (id, flen, fflags, 10usize)
            }
        };
        p += header_len;
        if flen > dlen || p + flen > dlen {
            return Err(Error::InvalidTag("frame ID3v2 fuera de rango".to_string()));
        }

        if id[0] == 0 || &id == b"RVAD" || &id == b"RGAD" || &id == b"XRVA" {
            p += flen;
            continue;
        }
        if major == 3 && (fflags & (FRAMEFL_CRYPT | FRAMEFL_BAD)) != 0 {
            p += flen;
            continue;
        }
        let mut fhskip = 0usize;
        if fflags & FRAMEFL_GROUP != 0 {
            fhskip += 1;
        }
        if fflags & FRAMEFL_CRYPT != 0 {
            fhskip += 1;
        }
        if fflags & FRAMEFL_DLEN != 0 {
            fhskip += 4;
        }
        if fhskip > flen {
            p += flen;
            continue;
        }
        if major == 2 && &id == b"APIC" && flen < 6 {
            p += flen;
            continue;
        }
        let mut id = id;
        if &id == b"TYER" {
            id = *b"TDRC";
        }
        if fflags & FRAMEFL_TAGALTER != 0 {
            p += flen;
            continue;
        }

        let frame_data = if major == 4 && fflags & FRAMEFL_UNSYNC != 0 {
            get_unsync_data(&body[p..p + flen])
        } else if major == 2 && &id == b"APIC" {
            let mut data = Vec::with_capacity(flen + 12);
            data.push(body[p]);
            if &body[p + 1..p + 4] == b"PNG" {
                data.extend_from_slice(b"image/png\0");
            } else if &body[p + 1..p + 4] == b"JPG" {
                data.extend_from_slice(b"image/jpeg\0");
            } else if body[p + 1] == 0 {
                data.extend_from_slice(&body[p + 1..p + 4]);
                data.push(0);
            }
            data.extend_from_slice(&body[p + 4..p + flen]);
            data
        } else {
            body[p..p + flen].to_vec()
        };
        p += flen;

        let mut frame_data = frame_data;
        if major == 3 && (fflags & FRAMEFL_DLEN != 0) && frame_data.len() >= 4 {
            let k = u32::from_be_bytes([frame_data[0], frame_data[1], frame_data[2], frame_data[3]])
                as usize;
            if fflags & FRAMEFL_GROUP != 0 && frame_data.len() >= 5 {
                frame_data[0] = frame_data[4];
                let bytes = syncsafe_from_usize(k);
                frame_data[1..5].copy_from_slice(&bytes);
            } else {
                let bytes = syncsafe_from_usize(k);
                frame_data[0..4].copy_from_slice(&bytes);
            }
        }

        frames.push(Id3Frame {
            id,
            flags: fflags,
            hskip: fhskip,
            data: frame_data,
        });
    }

    if p > dlen {
        return Err(Error::InvalidTag("frames ID3v2 inconsistentes".to_string()));
    }

    Ok(Some(Id3Tag {
        offset,
        length: total_length,
        version: (u16::from(major) << 8) | u16::from(revision),
        flags,
        frames,
    }))
}

fn parse_v1_tag_at(file: &mut File, offset: u64) -> Result<Option<Id3Tag>> {
    let mut buffer = [0u8; 128];
    if !read_exact_at(file, offset, &mut buffer)? {
        return Ok(None);
    }
    if &buffer[0..3] != b"TAG" {
        return Ok(None);
    }
    let mut frames = Vec::new();
    let push_text = |frames: &mut Vec<Id3Frame>, id: &[u8; 4], text: &[u8]| {
        let mut data = vec![0u8];
        data.extend_from_slice(text);
        frames.push(Id3Frame {
            id: *id,
            flags: 0,
            hskip: 0,
            data,
        });
    };
    let trimmed = |slice: &[u8]| -> Vec<u8> {
        let end = slice
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(slice.len());
        let mut bytes = slice[..end].to_vec();
        while bytes.last() == Some(&b' ') {
            bytes.pop();
        }
        bytes
    };
    if buffer[3] != 0 {
        let text = trimmed(&buffer[3..33]);
        push_text(&mut frames, b"TIT2", &text);
    }
    if buffer[33] != 0 {
        let text = trimmed(&buffer[33..63]);
        push_text(&mut frames, b"TPE1", &text);
    }
    if buffer[63] != 0 {
        let text = trimmed(&buffer[63..93]);
        push_text(&mut frames, b"TALB", &text);
    }
    if buffer[93..97].iter().all(|byte| byte.is_ascii_digit()) {
        push_text(&mut frames, b"TDRC", &buffer[93..97]);
    }
    if buffer[97] != 0 {
        let text = trimmed(&buffer[97..127]);
        let mut data = vec![0u8];
        data.extend_from_slice(b"XXX");
        data.push(0);
        data.extend_from_slice(&text);
        frames.push(Id3Frame {
            id: *b"COMM",
            flags: 0,
            hskip: 0,
            data,
        });
    }
    if buffer[125] == 0 && buffer[126] != 0 {
        let text = buffer[126].to_string();
        push_text(&mut frames, b"TRCK", text.as_bytes());
    }
    Ok(Some(Id3Tag {
        offset,
        length: 128,
        version: 0,
        flags: 0,
        frames,
    }))
}

/// Busca una etiqueta ID3v2 (al inicio o al final) o, en su defecto, ID3v1,
/// igual que `id3_search_tag()` del legado.
///
/// # Errors
/// Devuelve [`Error::InvalidTag`] si la etiqueta encontrada tiene un formato no
/// soportado o está corrupta, y [`Error::Io`] ante fallos de E/S.
pub fn read_id3_search(path: &Path) -> Result<Option<Id3Tag>> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    if let Some(tag) = parse_v2_tag_at(&mut file, 0)? {
        return Ok(Some(tag));
    }

    let mut pos = file_len as i64;
    let mut id3v1_pos: Option<u64> = None;
    while pos > 128 {
        // Posible footer de ID3v2.4 al final.
        let footer_offset = u64::try_from(pos - 10)
            .map_err(|_| Error::InvalidTag("offset ID3v2 negativo".to_string()))?;
        let mut footer = [0u8; 10];
        if read_exact_at(&mut file, footer_offset, &mut footer)?
            && &footer[0..3] == b"3DI"
            && footer[3] == 4
            && (footer[6] | footer[7] | footer[8] | footer[9]) & 0x80 == 0
        {
            let k = syncsafe_to_usize(&footer[6..10]).unwrap_or(0) as i64;
            if 20 + k < pos {
                pos -= 20 + k;
                if let Ok(offset) = u64::try_from(pos) {
                    if let Some(tag) = parse_v2_tag_at(&mut file, offset)? {
                        return Ok(Some(tag));
                    }
                }
                break;
            }
        }

        // ID3v1 y, opcionalmente, Lyrics3v2.
        let id3v1_offset = u64::try_from(pos - 128)
            .map_err(|_| Error::InvalidTag("offset ID3v1 negativo".to_string()))?;
        let mut magic = [0u8; 3];
        if !read_exact_at(&mut file, id3v1_offset, &mut magic)? {
            return Err(Error::InvalidTag("lectura ID3v1 falló".to_string()));
        }
        if &magic == b"TAG" {
            pos -= 128;
            id3v1_pos = u64::try_from(pos).ok();
            if pos > 26 {
                let lyrics_offset = u64::try_from(pos - 15)
                    .map_err(|_| Error::InvalidTag("offset Lyrics3 negativo".to_string()))?;
                let mut lyrics = [0u8; 15];
                if read_exact_at(&mut file, lyrics_offset, &mut lyrics)?
                    && &lyrics[6..15] == b"LYRICS200"
                {
                    let mut k: i64 = 0;
                    let mut valid = true;
                    for &byte in &lyrics[0..6] {
                        if !byte.is_ascii_digit() {
                            valid = false;
                            break;
                        }
                        k = 10 * k + i64::from(byte - b'0');
                    }
                    if valid && k >= 11 && k + 15 < pos {
                        pos -= k + 15;
                        continue;
                    }
                }
            }
            continue;
        }

        // Posible etiqueta APE antes de la etiqueta ID3v1.
        if pos >= 32 {
            let ape_offset = u64::try_from(pos - 32)
                .map_err(|_| Error::InvalidTag("offset APE negativo".to_string()))?;
            let mut ape = [0u8; 32];
            if read_exact_at(&mut file, ape_offset, &mut ape)? && &ape[0..8] == b"APETAGEX" {
                let mut k = u32::from_le_bytes([ape[12], ape[13], ape[14], ape[15]]) as i64;
                if ape[23] & 0x80 != 0 {
                    k += 32;
                }
                if k >= 32 && k < pos {
                    pos -= k;
                    continue;
                }
            }
        }
        break;
    }

    if let Some(offset) = id3v1_pos {
        if let Some(tag) = parse_v1_tag_at(&mut file, offset)? {
            return Ok(Some(tag));
        }
    }
    Ok(None)
}

fn parse_strict_i32(bytes: &[u8]) -> Option<i32> {
    let mut start = 0usize;
    while start < bytes.len() && bytes[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= bytes.len() {
        return None;
    }
    let rest = &bytes[start..];
    let mut index = 0usize;
    if rest[index] == b'+' || rest[index] == b'-' {
        index += 1;
    }
    let digit_start = index;
    while index < rest.len() && rest[index].is_ascii_digit() {
        index += 1;
    }
    if index == digit_start {
        return None;
    }
    let text = std::str::from_utf8(&rest[..index]).ok()?;
    text.parse::<i32>().ok()
}

fn txxx_strings(frame: &Id3Frame) -> Option<(String, String)> {
    if &frame.id != b"TXXX" {
        return None;
    }
    let mut p = frame.hskip;
    if p >= frame.data.len() {
        return None;
    }
    let encoding = frame.data[p];
    if encoding != 0 && encoding != 3 {
        return None;
    }
    p += 1;
    let remaining = frame.data.len() - p;
    let copy_len = remaining.min(62);
    let mut buffer = vec![0u8; copy_len + 2];
    buffer[..copy_len].copy_from_slice(&frame.data[p..p + copy_len]);
    let desc_end = buffer.iter().position(|&byte| byte == 0)?;
    let value_start = desc_end + 1;
    let value_end = buffer[value_start..]
        .iter()
        .position(|&byte| byte == 0)
        .map_or(buffer.len(), |pos| value_start + pos);
    let desc = String::from_utf8_lossy(&buffer[..desc_end]).into_owned();
    let value = String::from_utf8_lossy(&buffer[value_start..value_end]).into_owned();
    Some((desc, value))
}

#[allow(clippy::needless_option_as_deref)]
fn decode_rva2(frame: &Id3Frame, info: Option<&mut ReplayGainInfo>) -> bool {
    if &frame.id != b"RVA2" {
        return false;
    }
    let p = frame.hskip;
    let len = frame.data.len();
    let (is_album, mut p) = if p + 6 <= len
        && (&frame.data[p..p + 6] == b"track\0" || &frame.data[p..p + 6] == b"TRACK\0")
    {
        (false, p + 6)
    } else if p + 6 <= len
        && (&frame.data[p..p + 6] == b"album\0" || &frame.data[p..p + 6] == b"ALBUM\0")
    {
        (true, p + 6)
    } else {
        return false;
    };
    let mut info = info;
    while p + 4 <= len {
        let channel = frame.data[p];
        let raw_gain = i16::from_be_bytes([frame.data[p + 1], frame.data[p + 2]]);
        let gain = f64::from(raw_gain) / 512.0;
        let peakbits = frame.data[p + 3];
        if p + 4 + usize::from(peakbits).div_ceil(8) > len {
            break;
        }
        let mut peak = 0.0_f64;
        if peakbits > 0 {
            peak += f64::from(frame.data[p + 4]);
        }
        if peakbits > 8 {
            peak += f64::from(frame.data[p + 5]) / 256.0;
        }
        if peakbits > 16 {
            peak += f64::from(frame.data[p + 6]) / 65536.0;
        }
        if peakbits > 0 {
            let shift = (peakbits - 1) & 7;
            peak /= f64::from(1u32 << shift);
        }
        p += 4 + usize::from(peakbits).div_ceil(8);
        if channel == 1 {
            if let Some(info) = info.as_deref_mut() {
                if is_album {
                    info.have_album_gain = true;
                    info.album_gain = gain;
                    info.have_album_peak = peakbits > 0;
                    info.album_peak = peak;
                } else {
                    info.have_track_gain = true;
                    info.track_gain = gain;
                    info.have_track_peak = peakbits > 0;
                    info.track_peak = peak;
                }
            }
        }
    }
    true
}

#[allow(clippy::needless_option_as_deref)]
fn decode_txxx(frame: &Id3Frame, mut info: Option<&mut ReplayGainInfo>) -> bool {
    let Some((desc, value)) = txxx_strings(frame) else {
        return false;
    };
    let key = desc.to_ascii_uppercase();
    match key.as_str() {
        "REPLAYGAIN_ALBUM_GAIN" => {
            if let Some(info) = info.as_deref_mut() {
                info.have_album_gain = true;
                info.album_gain = parse_leading_f64(value.as_bytes());
            }
            true
        }
        "REPLAYGAIN_TRACK_GAIN" => {
            if let Some(info) = info.as_deref_mut() {
                info.have_track_gain = true;
                info.track_gain = parse_leading_f64(value.as_bytes());
            }
            true
        }
        "REPLAYGAIN_ALBUM_PEAK" => {
            if let Some(info) = info.as_deref_mut() {
                info.have_album_peak = true;
                info.album_peak = parse_leading_f64(value.as_bytes());
            }
            true
        }
        "REPLAYGAIN_TRACK_PEAK" => {
            if let Some(info) = info.as_deref_mut() {
                info.have_track_peak = true;
                info.track_peak = parse_leading_f64(value.as_bytes());
            }
            true
        }
        "REPLAYGAIN_REFERENCE_LOUDNESS" => true,
        _ => false,
    }
}

#[allow(clippy::needless_option_as_deref)]
fn decode_mp3gain_txxx(frame: &Id3Frame, mut info: Option<&mut ReplayGainInfo>) -> bool {
    let Some((desc, value)) = txxx_strings(frame) else {
        return false;
    };
    let key = desc.to_ascii_uppercase();
    match key.as_str() {
        "MP3GAIN_UNDO" => {
            let parts: Vec<&str> = value.split(',').collect();
            if parts.len() >= 3 {
                if let (Some(left), Some(right)) = (
                    parse_strict_i32(parts[0].as_bytes()),
                    parse_strict_i32(parts[1].as_bytes()),
                ) {
                    let wrap = parts[2]
                        .as_bytes()
                        .first()
                        .is_some_and(|&byte| byte == b'w' || byte == b'W');
                    if let Some(info) = info.as_deref_mut() {
                        info.have_undo = true;
                        info.undo_left = left;
                        info.undo_right = right;
                        info.undo_wrap = wrap;
                    }
                }
            }
            true
        }
        "MP3GAIN_MINMAX" | "MP3GAIN_ALBUM_MINMAX" => {
            let parts: Vec<&str> = value.split(',').collect();
            if parts.len() >= 2 {
                if let (Some(min), Some(max)) = (
                    parse_strict_i32(parts[0].as_bytes()),
                    parse_strict_i32(parts[1].as_bytes()),
                ) {
                    if let Some(info) = info.as_deref_mut() {
                        if key == "MP3GAIN_MINMAX" {
                            info.have_min_max = true;
                            info.min_gain = min & 0xff;
                            info.max_gain = max & 0xff;
                        } else {
                            info.have_album_min_max = true;
                            info.album_min_gain = min & 0xff;
                            info.album_max_gain = max & 0xff;
                        }
                    }
                }
            }
            true
        }
        _ => false,
    }
}

fn frame_is_gain(frame: &Id3Frame) -> bool {
    decode_rva2(frame, None) || decode_txxx(frame, None) || decode_mp3gain_txxx(frame, None)
}

/// Extrae la información ReplayGain/MP3Gain de una etiqueta ID3v2.
pub fn decode_gain_info(tag: &Id3Tag, info: &mut ReplayGainInfo) {
    for frame in &tag.frames {
        let _ = decode_rva2(frame, Some(info));
        let _ = decode_txxx(frame, Some(info));
        let _ = decode_mp3gain_txxx(frame, Some(info));
    }
}

/// `true` si la etiqueta contiene algún frame de ganancia reconocido.
#[must_use]
pub fn tag_has_gain_frames(tag: &Id3Tag) -> bool {
    tag.frames.iter().any(frame_is_gain)
}

fn make_frame(id: &[u8; 4], data: Vec<u8>) -> Id3Frame {
    Id3Frame {
        id: *id,
        flags: 0,
        hskip: 0,
        data,
    }
}

fn make_txxx(description: &str, value: &str) -> Id3Frame {
    let mut data = vec![0u8];
    data.extend_from_slice(description.as_bytes());
    data.push(0);
    data.extend_from_slice(value.as_bytes());
    make_frame(b"TXXX", data)
}

fn make_rva2(album: bool, gain: f64, have_peak: bool, peak: f64) -> Id3Frame {
    let ident: &[u8] = if album { b"album" } else { b"track" };
    let g: i32 = if gain <= -64.0 {
        -32768
    } else if gain >= 64.0 {
        32767
    } else {
        (gain * 512.0) as i32
    }
    .clamp(-32768, 32767);
    let g_bytes = (g as i16).to_be_bytes();
    let mut data = Vec::new();
    data.extend_from_slice(ident);
    data.push(0);
    data.push(1); // canal master
    data.extend_from_slice(&g_bytes);
    if have_peak {
        let p: u32 = if peak <= 0.0 {
            0
        } else if peak >= 2.0 {
            65535
        } else {
            (peak * 32768.0) as u32
        }
        .min(65535);
        data.push(16);
        data.extend_from_slice(&(p as u16).to_be_bytes());
    } else {
        data.push(0);
    }
    make_frame(b"RVA2", data)
}

/// Resultado de construir la nueva etiqueta ID3v2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id3BuildOutcome {
    /// No hay cambios que escribir; el legado no reescribe el archivo.
    NoChange,
    /// Se debe reescribir la etiqueta; un vector vacío significa eliminar la
    /// etiqueta existente sin escribir una nueva.
    Rewrite(Vec<u8>),
}

/// Construye la etiqueta ID3v2.4 que escribiría `WriteMP3GainID3Tag()`.
///
/// Devuelve [`Id3BuildOutcome::NoChange`] cuando no hay cambios que escribir
/// (el legado no reescribe el archivo en ese caso), o
/// [`Id3BuildOutcome::Rewrite`] con los bytes de la nueva etiqueta (vacío si
/// solo había frames de ganancia y deben eliminarse).
///
/// # Errors
/// Devuelve [`Error::InvalidTag`] si los datos existentes no se pueden
/// representar de forma segura.
pub fn build_id3_tag(info: &ReplayGainInfo, existing: Option<&Id3Tag>) -> Result<Id3BuildOutcome> {
    let mut frames: Vec<Id3Frame> = existing.map(|tag| tag.frames.clone()).unwrap_or_default();
    let tag_flags = existing.map_or(0, |tag| tag.flags);
    let mut need_update = false;

    let before = frames.len();
    frames.retain(|frame| !frame_is_gain(frame));
    if frames.len() != before {
        need_update = true;
    }

    let mut appended = Vec::new();
    if info.have_track_gain || info.have_track_peak || info.have_album_gain || info.have_album_peak
    {
        appended.push(make_txxx("replaygain_reference_loudness", "89.0 dB"));
    }
    if info.have_track_gain {
        appended.push(make_rva2(
            false,
            info.track_gain,
            info.have_track_peak,
            info.track_peak,
        ));
        appended.push(make_txxx(
            "replaygain_track_gain",
            &format_id3_gain(info.track_gain),
        ));
    }
    if info.have_track_peak {
        appended.push(make_txxx(
            "replaygain_track_peak",
            &format_id3_peak(info.track_peak),
        ));
    }
    if info.have_album_gain {
        appended.push(make_rva2(
            true,
            info.album_gain,
            info.have_album_peak,
            info.album_peak,
        ));
        appended.push(make_txxx(
            "replaygain_album_gain",
            &format_id3_gain(info.album_gain),
        ));
    }
    if info.have_album_peak {
        appended.push(make_txxx(
            "replaygain_album_peak",
            &format_id3_peak(info.album_peak),
        ));
    }
    if info.have_min_max {
        appended.push(make_txxx(
            "MP3GAIN_MINMAX",
            &format_ape_minmax(info.min_gain, info.max_gain),
        ));
    }
    if info.have_album_min_max {
        appended.push(make_txxx(
            "MP3GAIN_ALBUM_MINMAX",
            &format_ape_minmax(info.album_min_gain, info.album_max_gain),
        ));
    }
    if info.have_undo {
        appended.push(make_txxx(
            "MP3GAIN_UNDO",
            &format_id3_undo(info.undo_left, info.undo_right, info.undo_wrap),
        ));
    }
    if !appended.is_empty() {
        need_update = true;
        frames.extend(appended);
    }

    if !need_update {
        return Ok(Id3BuildOutcome::NoChange);
    }
    if frames.is_empty() {
        return Ok(Id3BuildOutcome::Rewrite(Vec::new()));
    }

    let mut dlen = 10usize;
    for frame in &frames {
        dlen = dlen
            .checked_add(10)
            .and_then(|value| value.checked_add(put_unsync_len(&frame.data)))
            .ok_or_else(|| Error::InvalidTag("etiqueta ID3v2 demasiado grande".to_string()))?;
    }
    dlen = (dlen + 2047) & !2047;
    let mut out = vec![0u8; dlen];
    out[0..3].copy_from_slice(b"ID3");
    out[3] = 4;
    out[4] = 0;
    out[5] = TAGFL_UNSYNC | (tag_flags & TAGFL_EXPR);
    out[6..10].copy_from_slice(&syncsafe_from_usize(dlen - 10));
    let mut p = 10usize;
    for frame in &frames {
        let mut fflags = frame.flags & !FRAMEFL_UNSYNC;
        let k = put_unsync_data(
            &frame.data,
            &mut out[p + 10..p + 10 + put_unsync_len(&frame.data)],
        );
        out[p..p + 4].copy_from_slice(&frame.id);
        out[p + 4..p + 8].copy_from_slice(&syncsafe_from_usize(k));
        if k != frame.data.len() {
            fflags |= FRAMEFL_UNSYNC;
        }
        out[p + 8] = ((fflags >> 8) & 0xff) as u8;
        out[p + 9] = (fflags & 0xff) as u8;
        p += 10 + k;
    }
    Ok(Id3BuildOutcome::Rewrite(out))
}

/// Devuelve la longitud total de una etiqueta ID3v2 al inicio de un archivo, si
/// existe. No valida los frames internos.
///
/// # Errors
/// Propaga errores de E/S.
pub fn leading_id3v2_length(path: &Path) -> Result<u64> {
    let mut header = [0u8; 10];
    if !read_exact_at_path(path, 0, &mut header)? {
        return Ok(0);
    }
    if &header[0..3] != b"ID3" {
        return Ok(0);
    }
    if header[3] == 0xff || header[4] == 0xff {
        return Ok(0);
    }
    let Some(size) = syncsafe_to_usize(&header[6..10]) else {
        return Ok(0);
    };
    let footer = if header[3] == 4 && header[5] & TAGFL_FOOTER != 0 {
        10
    } else {
        0
    };
    Ok((10 + size + footer) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::format_ape_minmax;

    #[test]
    fn unsync_round_trip_is_reversible() {
        let src = [0xff, 0x00, 0x01, 0xff, 0xe0, 0xff, 0x02];
        let expected_len = put_unsync_len(&src);
        let mut buffer = vec![0u8; expected_len];
        let written = put_unsync_data(&src, &mut buffer);
        assert_eq!(written, expected_len);
        let decoded = get_unsync_data(&buffer[..written]);
        assert_eq!(decoded, src);
    }

    #[test]
    fn builds_id3v2_padded_tag_with_undo_from_base() {
        let info = ReplayGainInfo {
            have_undo: true,
            undo_left: -5,
            undo_right: -5,
            undo_wrap: false,
            ..ReplayGainInfo::default()
        };
        let Id3BuildOutcome::Rewrite(tag) = build_id3_tag(&info, None).expect("build") else {
            panic!("se esperaba una etiqueta nueva");
        };
        assert_eq!(tag.len(), 2048);
        assert_eq!(&tag[0..3], b"ID3");
        assert_eq!(tag[3], 4);
        assert_eq!(tag[5], TAGFL_UNSYNC);
        assert_eq!(&tag[10..14], b"TXXX");
        let syncsafe = syncsafe_to_usize(&tag[14..18]).expect("syncsafe");
        assert_eq!(syncsafe, 25);
        let payload = &tag[20..20 + syncsafe];
        assert_eq!(payload[0], 0);
        assert_eq!(&payload[1..13], b"MP3GAIN_UNDO");
        assert_eq!(&payload[14..], b"-005,-005,N");
        // El resto es relleno a cero.
        assert!(tag[20 + syncsafe..].iter().all(|&byte| byte == 0));
    }

    #[test]
    fn rounds_trip_txxx_and_rva2_decoding() {
        let info = ReplayGainInfo {
            have_track_gain: true,
            track_gain: -3.456789,
            have_track_peak: true,
            track_peak: 0.987654,
            have_album_gain: true,
            album_gain: -2.345678,
            have_album_peak: true,
            album_peak: 0.876543,
            have_min_max: true,
            min_gain: 90,
            max_gain: 140,
            have_album_min_max: true,
            album_min_gain: 88,
            album_max_gain: 142,
            have_undo: true,
            undo_left: 3,
            undo_right: 3,
            undo_wrap: false,
        };
        let Id3BuildOutcome::Rewrite(tag) = build_id3_tag(&info, None).expect("build") else {
            panic!("se esperaba una etiqueta nueva");
        };
        let frame_count = {
            // Parseamos el tag generado como si estuviera en un archivo.
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("tag.mp3");
            std::fs::write(&path, &tag).expect("write");
            let parsed = read_id3_search(&path).expect("search").expect("parsed");
            assert_eq!(parsed.version, 0x0400);
            let mut decoded = ReplayGainInfo::default();
            decode_gain_info(&parsed, &mut decoded);
            assert!((decoded.track_gain + 3.456789).abs() < 0.002);
            assert!((decoded.album_gain + 2.345678).abs() < 0.002);
            assert!((decoded.track_peak - 0.987654).abs() < 0.0001);
            assert_eq!(decoded.min_gain, 90);
            assert_eq!(decoded.max_gain, 140);
            assert_eq!(decoded.undo_left, 3);
            parsed.frames.len()
        };
        // 1 reference + RVA2 + TXXX track + TXXX peak + RVA2 album + TXXX album +
        // TXXX album peak + minmax + album minmax + undo = 10 frames.
        assert_eq!(frame_count, 10);
    }

    #[test]
    fn preserves_unknown_frames_when_rewriting() {
        let mut info = ReplayGainInfo::default();
        let existing = Id3Tag {
            offset: 0,
            length: 0,
            version: 0x0400,
            flags: 0,
            frames: vec![
                make_frame(b"TIT2", {
                    let mut data = vec![0u8];
                    data.extend_from_slice(b"title");
                    data
                }),
                make_txxx("replaygain_track_gain", "-1.000000 dB"),
            ],
        };
        info.have_undo = true;
        info.undo_left = 1;
        info.undo_right = 1;
        let Id3BuildOutcome::Rewrite(bytes) = build_id3_tag(&info, Some(&existing)).expect("build")
        else {
            panic!("se esperaba una reescritura");
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("tag.mp3");
        std::fs::write(&path, &bytes).expect("write");
        let parsed = read_id3_search(&path).expect("search").expect("parsed");
        let ids: Vec<[u8; 4]> = parsed.frames.iter().map(|frame| frame.id).collect();
        assert!(ids.contains(b"TIT2"));
        assert!(ids.contains(b"TXXX"));
        assert!(!parsed.frames.iter().any(|frame| {
            txxx_strings(frame)
                .is_some_and(|(desc, _)| desc.eq_ignore_ascii_case("replaygain_track_gain"))
        }));
        assert_eq!(format_ape_minmax(90, 140), "090,140");
    }
}
