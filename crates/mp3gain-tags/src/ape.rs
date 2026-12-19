//! Lectura y escritura de etiquetas APEv1/v2 con el formato del legado.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use mp3gain_core::{Error, Result};

use crate::info::{
    ReplayGainInfo, format_ape_gain, format_ape_minmax, format_ape_peak, format_ape_undo,
    parse_leading_f64, parse_leading_i32,
};

/// Tamaño de la cabecera o del footer de una etiqueta APE.
pub const APE_HEADER_SIZE: usize = 32;
/// Tamaño máximo de un valor de campo APE aceptado al leer.
pub const MAX_APE_FIELD_SIZE: usize = 1024 * 1024;

/// Etiqueta APEv1/v2 leída del final de un archivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApeTag {
    footer: [u8; APE_HEADER_SIZE],
    header: Option<[u8; APE_HEADER_SIZE]>,
    other_fields: Vec<u8>,
    other_field_count: u32,
    original_tag_size: u64,
}

impl ApeTag {
    /// Footer original de la etiqueta (32 bytes).
    #[must_use]
    pub fn footer(&self) -> &[u8; APE_HEADER_SIZE] {
        &self.footer
    }

    /// Header original de la etiqueta, si existía.
    #[must_use]
    pub fn header(&self) -> Option<&[u8; APE_HEADER_SIZE]> {
        self.header.as_ref()
    }

    /// Campos desconocidos preservados byte a byte (incluye su cabecera de
    /// campo de 8 bytes).
    #[must_use]
    pub fn other_fields(&self) -> &[u8] {
        &self.other_fields
    }

    /// Número de campos desconocidos preservados.
    #[must_use]
    pub fn other_field_count(&self) -> u32 {
        self.other_field_count
    }

    /// Tamaño original de la etiqueta (footer + campos + header si existía).
    #[must_use]
    pub fn original_tag_size(&self) -> u64 {
        self.original_tag_size
    }
}

fn read_exact_at(file: &mut File, offset: u64, buffer: &mut [u8]) -> Result<bool> {
    file.seek(SeekFrom::Start(offset))?;
    match file.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(Error::Io(error)),
    }
}

fn read_le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn write_le_u32(bytes: &mut [u8], value: u32) {
    bytes[..4].copy_from_slice(&value.to_le_bytes());
}

fn eq_ignore_ascii_case(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn parse_undo_value(value: &[u8], info: &mut ReplayGainInfo) {
    if value.len() < 11 {
        return;
    }
    info.have_undo = true;
    info.undo_left = parse_leading_i32(&value[0..4]);
    info.undo_right = parse_leading_i32(&value[5..9]);
    info.undo_wrap = matches!(value[10], b'w' | b'W');
}

fn parse_minmax_value(value: &[u8]) -> Option<(i32, i32)> {
    if value.len() < 7 {
        return None;
    }
    Some((
        parse_leading_i32(&value[0..3]) & 0xff,
        parse_leading_i32(&value[4..7]) & 0xff,
    ))
}

/// Intenta leer una etiqueta APE al final de `file`, actualizando `tag_offset`
/// e `info` igual que `ReadMP3APETag()` del legado.
///
/// Devuelve `Ok(None)` si no hay una etiqueta APE válida en esa posición.
///
/// # Errors
/// Propaga errores de E/S.
pub fn try_read_ape(
    file: &mut File,
    tag_offset: &mut i64,
    info: &mut ReplayGainInfo,
) -> Result<Option<ApeTag>> {
    if *tag_offset < APE_HEADER_SIZE as i64 {
        return Ok(None);
    }
    let footer_offset = u64::try_from(*tag_offset - APE_HEADER_SIZE as i64)
        .map_err(|_| Error::InvalidTag("offset APE negativo".to_string()))?;
    let mut footer = [0u8; APE_HEADER_SIZE];
    if !read_exact_at(file, footer_offset, &mut footer)? {
        return Ok(None);
    }
    if &footer[0..8] != b"APETAGEX" {
        return Ok(None);
    }
    let version = read_le_u32(&footer[8..12]);
    if version != 1000 && version != 2000 {
        return Ok(None);
    }
    let tag_len = read_le_u32(&footer[12..16]);
    if tag_len < APE_HEADER_SIZE as u32 || *tag_offset < i64::from(tag_len) {
        return Ok(None);
    }

    let items_len = tag_len as usize - APE_HEADER_SIZE;
    let items_offset = *tag_offset - i64::from(tag_len);
    let mut items = vec![0u8; items_len];
    if items_len > 0 {
        let Ok(items_offset_u64) = u64::try_from(items_offset) else {
            return Ok(None);
        };
        if !read_exact_at(file, items_offset_u64, &mut items)? {
            return Ok(None);
        }
    }

    let mut local_info = *info;
    let mut other_fields = Vec::new();
    let mut other_field_count = 0u32;
    let mut tag_count = read_le_u32(&footer[16..20]);
    let mut p = 0usize;
    while p < items.len() && tag_count > 0 {
        tag_count -= 1;
        if items.len() - p < 8 {
            break;
        }
        let vsize = read_le_u32(&items[p..p + 4]) as usize;
        p += 8; // se saltan vsize y flags
        let remaining = items.len() - p;
        let key_len = items[p..]
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(remaining);
        if key_len >= remaining || vsize > MAX_APE_FIELD_SIZE || key_len + 1 + vsize > remaining {
            break;
        }
        let key = &items[p..p + key_len];
        let value = &items[p + key_len + 1..p + key_len + 1 + vsize];
        let item_start = p - 8;
        let item_end = p + key_len + 1 + vsize;

        if eq_ignore_ascii_case(key, b"REPLAYGAIN_TRACK_GAIN") {
            local_info.have_track_gain = true;
            local_info.track_gain = parse_leading_f64(value);
        } else if eq_ignore_ascii_case(key, b"REPLAYGAIN_TRACK_PEAK") {
            local_info.have_track_peak = true;
            local_info.track_peak = parse_leading_f64(value);
        } else if eq_ignore_ascii_case(key, b"REPLAYGAIN_ALBUM_GAIN") {
            local_info.have_album_gain = true;
            local_info.album_gain = parse_leading_f64(value);
        } else if eq_ignore_ascii_case(key, b"REPLAYGAIN_ALBUM_PEAK") {
            local_info.have_album_peak = true;
            local_info.album_peak = parse_leading_f64(value);
        } else if eq_ignore_ascii_case(key, b"MP3GAIN_UNDO") {
            if vsize >= 11 {
                parse_undo_value(value, &mut local_info);
            } else {
                p = item_end;
                continue;
            }
        } else if eq_ignore_ascii_case(key, b"MP3GAIN_MINMAX") {
            if let Some((min, max)) = parse_minmax_value(value) {
                local_info.have_min_max = true;
                local_info.min_gain = min;
                local_info.max_gain = max;
            } else {
                p = item_end;
                continue;
            }
        } else if eq_ignore_ascii_case(key, b"MP3GAIN_ALBUM_MINMAX") {
            if let Some((min, max)) = parse_minmax_value(value) {
                local_info.have_album_min_max = true;
                local_info.album_min_gain = min;
                local_info.album_max_gain = max;
            }
        } else {
            other_fields.extend_from_slice(&items[item_start..item_end]);
            other_field_count = other_field_count.saturating_add(1);
        }
        p = item_end;
    }

    let mut new_offset = items_offset;
    let mut header = None;
    let footer_flags = read_le_u32(&footer[20..24]);
    let mut original_tag_size = u64::from(tag_len);
    if footer_flags & (1 << 31) != 0 && new_offset >= APE_HEADER_SIZE as i64 {
        let header_offset = u64::try_from(new_offset - APE_HEADER_SIZE as i64)
            .map_err(|_| Error::InvalidTag("offset de header APE negativo".to_string()))?;
        let mut header_bytes = [0u8; APE_HEADER_SIZE];
        if read_exact_at(file, header_offset, &mut header_bytes)? {
            new_offset -= APE_HEADER_SIZE as i64;
            header = Some(header_bytes);
            original_tag_size += APE_HEADER_SIZE as u64;
        }
    }

    *tag_offset = new_offset;
    *info = local_info;
    Ok(Some(ApeTag {
        footer,
        header,
        other_fields,
        other_field_count,
        original_tag_size,
    }))
}

fn push_item(fields: &mut Vec<u8>, key: &str, value: &str) -> bool {
    let key_bytes = key.as_bytes();
    let value_bytes = value.as_bytes();
    let Ok(vsize) = u32::try_from(value_bytes.len()) else {
        return false;
    };
    fields.extend_from_slice(&vsize.to_le_bytes());
    fields.extend_from_slice(&0u32.to_le_bytes());
    fields.extend_from_slice(key_bytes);
    fields.push(0);
    fields.extend_from_slice(value_bytes);
    true
}

/// Construye la etiqueta APE completa (header + campos + footer) que
/// escribiría `WriteMP3GainAPETag()` con la información indicada.
///
/// Devuelve un `Vec` vacío cuando no hay ningún campo que escribir (el legado
/// no emite etiqueta en ese caso).
#[must_use]
pub fn build_ape_tag(info: &ReplayGainInfo, existing: Option<&ApeTag>) -> Vec<u8> {
    let mut fields = Vec::new();
    let mut field_count = 0u32;
    if let Some(existing) = existing {
        fields.extend_from_slice(&existing.other_fields);
        field_count = field_count.saturating_add(existing.other_field_count);
    }

    let mut push_gain = |key: &str, value: String| {
        if push_item(&mut fields, key, &value) {
            field_count = field_count.saturating_add(1);
        }
    };

    if info.have_min_max {
        push_gain(
            "MP3GAIN_MINMAX",
            format_ape_minmax(info.min_gain, info.max_gain),
        );
    }
    if info.have_album_min_max {
        push_gain(
            "MP3GAIN_ALBUM_MINMAX",
            format_ape_minmax(info.album_min_gain, info.album_max_gain),
        );
    }
    if info.have_undo {
        push_gain(
            "MP3GAIN_UNDO",
            format_ape_undo(info.undo_left, info.undo_right, info.undo_wrap),
        );
    }
    if info.have_track_gain {
        push_gain(
            "REPLAYGAIN_TRACK_GAIN",
            format!("{} dB", format_ape_gain(info.track_gain)),
        );
    }
    if info.have_track_peak {
        push_gain("REPLAYGAIN_TRACK_PEAK", format_ape_peak(info.track_peak));
    }
    if info.have_album_gain {
        push_gain(
            "REPLAYGAIN_ALBUM_GAIN",
            format!("{} dB", format_ape_gain(info.album_gain)),
        );
    }
    if info.have_album_peak {
        push_gain("REPLAYGAIN_ALBUM_PEAK", format_ape_peak(info.album_peak));
    }

    if field_count == 0 {
        return Vec::new();
    }

    let new_tag_length = (APE_HEADER_SIZE * 2 + fields.len()) as u32;
    let length_field = new_tag_length - APE_HEADER_SIZE as u32;

    let header = if let Some(existing) = existing {
        if let Some(existing_header) = existing.header {
            let mut header = existing_header;
            write_le_u32(&mut header[12..16], length_field);
            write_le_u32(&mut header[16..20], field_count);
            header
        } else {
            let mut header = [0u8; APE_HEADER_SIZE];
            header[0..8].copy_from_slice(b"APETAGEX");
            write_le_u32(&mut header[8..12], 2000);
            write_le_u32(&mut header[12..16], length_field);
            write_le_u32(&mut header[16..20], field_count);
            write_le_u32(&mut header[20..24], (1 << 31) | (1 << 29));
            header
        }
    } else {
        let mut header = [0u8; APE_HEADER_SIZE];
        header[0..8].copy_from_slice(b"APETAGEX");
        write_le_u32(&mut header[8..12], 2000);
        write_le_u32(&mut header[12..16], length_field);
        write_le_u32(&mut header[16..20], field_count);
        write_le_u32(&mut header[20..24], (1 << 31) | (1 << 29));
        header
    };

    let footer = if let Some(existing) = existing {
        let mut footer = existing.footer;
        write_le_u32(&mut footer[12..16], length_field);
        write_le_u32(&mut footer[16..20], field_count);
        if existing.header.is_none() {
            let flags = read_le_u32(&footer[20..24]) | (1 << 31);
            write_le_u32(&mut footer[20..24], flags);
        }
        footer
    } else {
        let mut footer = [0u8; APE_HEADER_SIZE];
        footer[0..8].copy_from_slice(b"APETAGEX");
        write_le_u32(&mut footer[8..12], 2000);
        write_le_u32(&mut footer[12..16], length_field);
        write_le_u32(&mut footer[16..20], field_count);
        write_le_u32(&mut footer[20..24], 1 << 31);
        footer
    };

    let mut out = Vec::with_capacity(new_tag_length as usize);
    out.extend_from_slice(&header);
    out.extend_from_slice(&fields);
    out.extend_from_slice(&footer);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, value: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        out.extend_from_slice(value);
        out
    }

    fn build_tag(items: &[(&str, &[u8])], with_header: bool) -> Vec<u8> {
        let mut fields = Vec::new();
        for (key, value) in items {
            fields.extend_from_slice(&item(key, value));
        }
        let length = (APE_HEADER_SIZE + fields.len()) as u32;
        let mut out = Vec::new();
        if with_header {
            let mut header = [0u8; APE_HEADER_SIZE];
            header[0..8].copy_from_slice(b"APETAGEX");
            write_le_u32(&mut header[8..12], 2000);
            write_le_u32(&mut header[12..16], length);
            write_le_u32(&mut header[16..20], items.len() as u32);
            write_le_u32(&mut header[20..24], (1 << 31) | (1 << 29));
            out.extend_from_slice(&header);
        }
        out.extend_from_slice(&fields);
        let mut footer = [0u8; APE_HEADER_SIZE];
        footer[0..8].copy_from_slice(b"APETAGEX");
        write_le_u32(&mut footer[8..12], 2000);
        write_le_u32(&mut footer[12..16], length);
        write_le_u32(&mut footer[16..20], items.len() as u32);
        write_le_u32(&mut footer[20..24], 1 << 31);
        out.extend_from_slice(&footer);
        out
    }

    #[test]
    fn writes_expected_undo_tag_for_plus5() {
        let info = ReplayGainInfo {
            have_undo: true,
            undo_left: -5,
            undo_right: -5,
            undo_wrap: false,
            ..ReplayGainInfo::default()
        };
        let tag = build_ape_tag(&info, None);
        assert_eq!(tag.len(), 96);
        assert_eq!(&tag[0..8], b"APETAGEX");
        let length = read_le_u32(&tag[12..16]);
        assert_eq!(length, 64);
        assert_eq!(read_le_u32(&tag[16..20]), 1);
        let value = b"-005,-005,N";
        let expected = build_tag(&[("MP3GAIN_UNDO", value)], true);
        // El header/footer del helper tienen flags equivalentes al writer.
        assert_eq!(&tag[32..32 + 32], &expected[32..64]);
    }

    #[test]
    fn round_trips_other_fields_and_gain_fields() {
        let raw = build_tag(
            &[
                ("COMMENT", b"preserved"),
                ("REPLAYGAIN_TRACK_GAIN", b"-3.456789 dB"),
                ("MP3GAIN_MINMAX", b"090,140"),
                ("MP3GAIN_UNDO", b"+003,+003,N"),
            ],
            true,
        );
        let mut content = b"audio".to_vec();
        content.extend_from_slice(&raw);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("test.bin");
        std::fs::write(&path, &content).expect("write");
        let mut file = File::open(&path).expect("open");
        let mut offset = content.len() as i64;
        let mut info = ReplayGainInfo::default();
        let parsed = try_read_ape(&mut file, &mut offset, &mut info)
            .expect("read")
            .expect("tag");
        assert_eq!(offset, 5);
        assert_eq!(info.track_gain, -3.456789);
        assert_eq!(info.min_gain, 90);
        assert_eq!(info.max_gain, 140);
        assert_eq!(info.undo_left, 3);
        assert_eq!(parsed.other_field_count(), 1);
        assert_eq!(parsed.other_fields(), &item("COMMENT", b"preserved")[..]);

        let rebuilt = build_ape_tag(&info, Some(&parsed));
        let mut rebuilt_file = b"audio".to_vec();
        rebuilt_file.extend_from_slice(&rebuilt);
        let mut file2 = File::open(dir.path().join("test2.bin"))
            .ok()
            .unwrap_or_else(|| {
                std::fs::write(dir.path().join("test2.bin"), &rebuilt_file).expect("write2");
                File::open(dir.path().join("test2.bin")).expect("open2")
            });
        let mut offset2 = rebuilt_file.len() as i64;
        let mut info2 = ReplayGainInfo::default();
        try_read_ape(&mut file2, &mut offset2, &mut info2)
            .expect("read2")
            .expect("tag2");
        assert_eq!(info2, info);
    }
}
