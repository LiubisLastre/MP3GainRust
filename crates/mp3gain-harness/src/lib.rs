//! Harness de desarrollo para corpus, inspección, comparación y golden tests.
//!
//! Migrado desde el script autónomo de la Fase 0 e integrado en el workspace de
//! la Fase 1. Mantiene los subcomandos `generate`, `inspect` y `compare`, y añade
//! `verify-corpus`, `generate-wav`, `capture-golden`, `verify-golden`,
//! `check-golden` y `verify-phase2-golden`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use mp3gain_core::{AnalysisMode, ParseOptions, TargetLoudness};
use mp3gain_engine::{
    AnalysisRequest, BatchControl, FormatRegistry, TargetVolume, analyze_paths_with_formats,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

mod locales;
mod manual;

use locales::{check_locales, migrate_legacy_lang};
use manual::check_manual_links;

const VERSION_2_5: u8 = 0;
const VERSION_2: u8 = 2;
const VERSION_1: u8 = 3;

const MANIFEST_FILE: &str = "manifest.tsv";
const MANIFEST_HEADER: &str = "case_id\tfixture\targs\texit_code\tinput_sha256\toutput_sha256\toutput_len\tstdout_file\tstdout_sha256\tstderr_file\tstderr_sha256";

/// Tabla de bitrates (kbps) por versión MPEG y bitrate index. Índice 0 = libre,
/// índice 15 = inválido. Las filas 0 y 2 son iguales para Layer III MPEG 2/2.5.
const BITRATES: [[u32; 16]; 4] = [
    [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ],
    [0; 16],
    [
        0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
    ],
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
    ],
];

/// Tabla de frecuencias de muestreo (Hz) por versión MPEG y frequency index.
const SAMPLE_RATES: [[u32; 4]; 4] = [
    [11025, 12000, 8000, 0],
    [0; 4],
    [22050, 24000, 16000, 0],
    [44100, 48000, 32000, 0],
];

/// Un fixture del corpus sintético, con su nombre y contenido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixture {
    /// Nombre de archivo del fixture.
    pub name: String,
    /// Contenido binario completo del fixture.
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    version: u8,
    crc_present: bool,
    bitrate_kbps: u32,
    sample_rate: u32,
    padding: bool,
    channel_mode: u8,
}

impl Header {
    fn version_name(&self) -> &'static str {
        match self.version {
            VERSION_1 => "MPEG1",
            VERSION_2 => "MPEG2",
            VERSION_2_5 => "MPEG2.5",
            _ => "MPEG?",
        }
    }

    fn mode_name(&self) -> &'static str {
        match self.channel_mode {
            0 => "stereo",
            1 => "joint-stereo",
            2 => "dual-channel",
            3 => "mono",
            _ => "unknown",
        }
    }
}

fn convert_header(header: &mp3gain_mp3::FrameHeader) -> Header {
    let version = match header.version {
        mp3gain_core::MpegVersion::Mpeg1 => VERSION_1,
        mp3gain_core::MpegVersion::Mpeg2 => VERSION_2,
        mp3gain_core::MpegVersion::Mpeg2_5 => VERSION_2_5,
    };
    let channel_mode = match header.channel_mode {
        mp3gain_core::ChannelMode::Stereo => 0,
        mp3gain_core::ChannelMode::JointStereo => 1,
        mp3gain_core::ChannelMode::DualChannel => 2,
        mp3gain_core::ChannelMode::Mono => 3,
    };
    Header {
        version,
        crc_present: header.crc_present,
        bitrate_kbps: header.bitrate_kbps,
        sample_rate: header.sample_rate,
        padding: header.padding,
        channel_mode,
    }
}

fn side_info_bytes(version: u8, channels: u8) -> usize {
    match (version == VERSION_1, channels == 1) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    }
}

#[derive(Debug)]
struct FrameInfo {
    offset: usize,
    len: usize,
    header: Header,
    gains: Vec<u8>,
    /// Rangos de bytes [inicio, fin) ocupados por campos global_gain.
    gain_byte_spans: Vec<(usize, usize)>,
}

#[derive(Debug)]
struct ApeInfo {
    start: usize,
    end: usize,
    version: u32,
    flags: u32,
    items: Vec<(String, Vec<u8>)>,
}

#[derive(Debug)]
struct TagsInfo {
    leading_id3v2: Option<(usize, usize)>,
    trailing_id3v1: Option<(usize, usize)>,
    ape: Option<ApeInfo>,
    audio_start: usize,
    audio_end: usize,
}

#[derive(Debug)]
struct Layout {
    data_len: usize,
    tags: TagsInfo,
    frames: Vec<FrameInfo>,
    parse_warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// Utilidades binarias y hashing
// ---------------------------------------------------------------------------

/// Calcula el SHA-256 de `data` y lo devuelve en hexadecimal minúscula.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn is_valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn syncsafe_to_usize(bytes: &[u8]) -> Option<usize> {
    if bytes.len() != 4 || bytes.iter().any(|&b| b & 0x80 != 0) {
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
        ((value >> 21) & 0x7F) as u8,
        ((value >> 14) & 0x7F) as u8,
        ((value >> 7) & 0x7F) as u8,
        (value & 0x7F) as u8,
    ]
}

fn read_u32_le(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 4 {
        return None;
    }
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn set_bits(data: &mut [u8], bitpos: usize, value: u32, nbits: usize) -> bool {
    if nbits > 32
        || bitpos
            .checked_add(nbits)
            .is_none_or(|end| end > data.len() * 8)
    {
        return false;
    }
    for i in 0..nbits {
        let p = bitpos + i;
        let bit = ((value >> (nbits - 1 - i)) & 1) as u8;
        let mask = 1u8 << (7 - (p % 8));
        if bit != 0 {
            data[p / 8] |= mask;
        } else {
            data[p / 8] &= !mask;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Cabeceras y frames MPEG Layer III
// ---------------------------------------------------------------------------

/// Posiciones (en bits, relativas al inicio de la side info sin CRC) de los
/// campos global_gain de cada gránulo/canal.
fn gain_bit_positions(version: u8, channels: u8) -> Vec<usize> {
    let mut positions = Vec::new();
    if version == VERSION_1 {
        let base = 9 + if channels == 1 { 5 } else { 3 } + usize::from(channels) * 4;
        for gr in 0..2 {
            for ch in 0..usize::from(channels) {
                positions.push(base + (gr * usize::from(channels) + ch) * 59 + 21);
            }
        }
    } else {
        let base = 8 + if channels == 1 { 1 } else { 2 };
        for ch in 0..usize::from(channels) {
            positions.push(base + ch * 63 + 21);
        }
    }
    positions
}

fn build_frame(
    version: u8,
    bitrate_kbps: u32,
    sample_rate: u32,
    channel_mode: u8,
    padding: bool,
    gains: &[u8],
    xing_frames: Option<u32>,
) -> Result<Vec<u8>, String> {
    build_frame_with_crc(
        version,
        bitrate_kbps,
        sample_rate,
        channel_mode,
        padding,
        gains,
        xing_frames,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_frame_with_crc(
    version: u8,
    bitrate_kbps: u32,
    sample_rate: u32,
    channel_mode: u8,
    padding: bool,
    gains: &[u8],
    xing_frames: Option<u32>,
    crc_present: bool,
) -> Result<Vec<u8>, String> {
    let row = usize::from(version);
    if row >= BITRATES.len() || row == 1 {
        return Err(format!("versión MPEG inválida: {version}"));
    }
    let bitrate_idx = BITRATES[row]
        .iter()
        .position(|&b| b != 0 && b == bitrate_kbps)
        .ok_or_else(|| format!("bitrate {bitrate_kbps} no válido para versión {version}"))?;
    let sr_idx = SAMPLE_RATES[row]
        .iter()
        .position(|&r| r != 0 && r == sample_rate)
        .ok_or_else(|| format!("sample rate {sample_rate} no válido para versión {version}"))?;
    if channel_mode > 3 {
        return Err(format!("modo de canal inválido: {channel_mode}"));
    }
    let channels = if channel_mode == 3 { 1 } else { 2 };
    let positions = gain_bit_positions(version, channels);
    if gains.len() != positions.len() {
        return Err(format!(
            "se esperaban {} campos global_gain y se recibieron {}",
            positions.len(),
            gains.len()
        ));
    }
    let factor: u64 = if version == VERSION_1 { 144 } else { 72 };
    let frame_len_u64 =
        factor * u64::from(bitrate_kbps) * 1000 / u64::from(sample_rate) + u64::from(padding);
    let frame_len =
        usize::try_from(frame_len_u64).map_err(|_| "frame demasiado grande".to_string())?;
    let side_start = 4usize + if crc_present { 2 } else { 0 };
    let side_bytes = side_info_bytes(version, channels);
    if frame_len < side_start + side_bytes {
        return Err("frame demasiado pequeño para la side info".to_string());
    }

    let mut frame = vec![0u8; frame_len];
    frame[0] = 0xFF;
    // sync + version + Layer III (01) + protection bit (0 = CRC presente)
    frame[1] = 0xE0 | (version << 3) | (1 << 1) | u8::from(!crc_present);
    frame[2] = ((bitrate_idx as u8) << 4) | ((sr_idx as u8) << 2) | (u8::from(padding) << 1);
    frame[3] = channel_mode << 6;

    let side = &mut frame[side_start..side_start + side_bytes];
    for (gain, &bitpos) in gains.iter().zip(positions.iter()) {
        if !set_bits(side, bitpos, u32::from(*gain), 8) {
            return Err("posición de global_gain fuera de la side info".to_string());
        }
    }

    if let Some(count) = xing_frames {
        let xing_offset = side_start + side_bytes;
        if xing_offset + 12 > frame_len {
            return Err("la cabecera Xing no cabe en el frame".to_string());
        }
        frame[xing_offset..xing_offset + 4].copy_from_slice(b"Xing");
        // Flag 0x0001 = campo "frames" presente.
        frame[xing_offset + 4..xing_offset + 8].copy_from_slice(&1u32.to_be_bytes());
        frame[xing_offset + 8..xing_offset + 12].copy_from_slice(&count.to_be_bytes());
    }

    if crc_present {
        let header = mp3gain_mp3::FrameHeader::parse(&frame[..4])
            .map_err(|error| format!("cabecera CRC inválida: {error}"))?;
        mp3gain_mp3::recompute_crc(&mut frame, &header)
            .map_err(|error| format!("no se pudo calcular el CRC: {error}"))?;
    }

    Ok(frame)
}

enum GainPattern {
    Constant(u8),
    Cycle(&'static [u8]),
}

impl GainPattern {
    fn at(&self, index: usize) -> u8 {
        match *self {
            GainPattern::Constant(value) => value,
            GainPattern::Cycle(values) => values[index % values.len()],
        }
    }
}

fn cbr_bytes(
    version: u8,
    bitrate_kbps: u32,
    sample_rate: u32,
    channel_mode: u8,
    frame_count: usize,
    pattern: &GainPattern,
) -> Result<Vec<u8>, String> {
    cbr_bytes_with_crc(
        version,
        bitrate_kbps,
        sample_rate,
        channel_mode,
        frame_count,
        pattern,
        false,
    )
}

fn cbr_bytes_with_crc(
    version: u8,
    bitrate_kbps: u32,
    sample_rate: u32,
    channel_mode: u8,
    frame_count: usize,
    pattern: &GainPattern,
    crc_present: bool,
) -> Result<Vec<u8>, String> {
    let channels = if channel_mode == 3 { 1 } else { 2 };
    let field_count = gain_bit_positions(version, channels).len();
    let mut out = Vec::new();
    for i in 0..frame_count {
        let gain = pattern.at(i);
        let gains = vec![gain; field_count];
        let frame = build_frame_with_crc(
            version,
            bitrate_kbps,
            sample_rate,
            channel_mode,
            false,
            &gains,
            None,
            crc_present,
        )?;
        out.extend_from_slice(&frame);
    }
    Ok(out)
}

fn vbr_bytes(
    version: u8,
    bitrates_kbps: &[u32],
    sample_rate: u32,
    channel_mode: u8,
    frame_count: usize,
    pattern: &GainPattern,
) -> Result<Vec<u8>, String> {
    if bitrates_kbps.is_empty() {
        return Err("lista de bitrates vacía".to_string());
    }
    let channels = if channel_mode == 3 { 1 } else { 2 };
    let field_count = gain_bit_positions(version, channels).len();
    let mut out = Vec::new();
    for i in 0..frame_count {
        let gain = pattern.at(i);
        let gains = vec![gain; field_count];
        let xing = if i == 0 {
            Some(u32::try_from(frame_count).map_err(|_| "demasiados frames".to_string())?)
        } else {
            None
        };
        let frame = build_frame(
            version,
            bitrates_kbps[i % bitrates_kbps.len()],
            sample_rate,
            channel_mode,
            false,
            &gains,
            xing,
        )?;
        out.extend_from_slice(&frame);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Etiquetas sintéticas
// ---------------------------------------------------------------------------

fn id3_frame(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.extend_from_slice(id);
    frame.extend_from_slice(&syncsafe_from_usize(payload.len()));
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(payload);
    frame
}

fn id3_text_payload(text: &str) -> Vec<u8> {
    let mut payload = vec![0u8]; // ISO-8859-1
    payload.extend_from_slice(text.as_bytes());
    payload
}

fn id3_txxx_payload(description: &str, value: &str) -> Vec<u8> {
    let mut payload = vec![0u8]; // ISO-8859-1
    payload.extend_from_slice(description.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.as_bytes());
    payload
}

fn build_id3v2_tag() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&id3_frame(
        b"TIT2",
        &id3_text_payload("Synthetic test tone"),
    ));
    for (key, value) in [
        ("replaygain_reference_loudness", "89.0 dB"),
        ("replaygain_track_gain", "-3.456789 dB"),
        ("replaygain_track_peak", "0.987654"),
        ("replaygain_album_gain", "-2.345678 dB"),
        ("replaygain_album_peak", "0.876543"),
        ("MP3GAIN_MINMAX", "090,140"),
        ("MP3GAIN_ALBUM_MINMAX", "088,142"),
        ("MP3GAIN_UNDO", "+003,+003,N"),
    ] {
        let payload = id3_txxx_payload(key, value);
        body.extend_from_slice(&id3_frame(b"TXXX", &payload));
    }
    let mut tag = Vec::with_capacity(10 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[4, 0, 0]);
    tag.extend_from_slice(&syncsafe_from_usize(body.len()));
    tag.extend_from_slice(&body);
    tag
}

fn copy_ascii_field(dst: &mut [u8], text: &str) {
    dst.fill(0);
    let bytes = text.as_bytes();
    let count = bytes.len().min(dst.len());
    dst[..count].copy_from_slice(&bytes[..count]);
}

fn build_id3v1_tag() -> Vec<u8> {
    let mut tag = vec![0u8; 128];
    tag[..3].copy_from_slice(b"TAG");
    copy_ascii_field(&mut tag[3..33], "Synthetic Title");
    copy_ascii_field(&mut tag[33..63], "Synthetic Artist");
    copy_ascii_field(&mut tag[63..93], "Synthetic Album");
    copy_ascii_field(&mut tag[93..97], "2026");
    copy_ascii_field(&mut tag[97..127], "Fase 0 corpus");
    tag[127] = 255;
    tag
}

fn build_ape_tag(items: &[(&str, &[u8])]) -> Vec<u8> {
    let mut fields = Vec::new();
    for (key, value) in items {
        fields.extend_from_slice(&u32::try_from(value.len()).unwrap_or(u32::MAX).to_le_bytes());
        fields.extend_from_slice(&0u32.to_le_bytes());
        fields.extend_from_slice(key.as_bytes());
        fields.push(0);
        fields.extend_from_slice(value);
    }
    let size_without_header = u32::try_from(32 + fields.len()).unwrap_or(u32::MAX);
    let item_count = u32::try_from(items.len()).unwrap_or(u32::MAX);

    let mut out = Vec::new();
    // Header: flags bit31 (contains header) + bit29 (this is header) = 0xA0000000
    out.extend_from_slice(b"APETAGEX");
    out.extend_from_slice(&2000u32.to_le_bytes());
    out.extend_from_slice(&size_without_header.to_le_bytes());
    out.extend_from_slice(&item_count.to_le_bytes());
    out.extend_from_slice(&0xA000_0000u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]);
    out.extend_from_slice(&fields);
    // Footer: flags bit31 (contains header) = 0x80000000
    out.extend_from_slice(b"APETAGEX");
    out.extend_from_slice(&2000u32.to_le_bytes());
    out.extend_from_slice(&size_without_header.to_le_bytes());
    out.extend_from_slice(&item_count.to_le_bytes());
    out.extend_from_slice(&0x8000_0000u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]);
    out
}

fn build_ape_fixture_tag() -> Vec<u8> {
    build_ape_tag(&[
        ("REPLAYGAIN_TRACK_GAIN", b"-3.456789 dB"),
        ("REPLAYGAIN_TRACK_PEAK", b"0.987654"),
        ("REPLAYGAIN_ALBUM_GAIN", b"-2.345678 dB"),
        ("REPLAYGAIN_ALBUM_PEAK", b"0.876543"),
        ("MP3GAIN_MINMAX", b"090,140"),
        ("MP3GAIN_ALBUM_MINMAX", b"088,142"),
        ("MP3GAIN_UNDO", b"+003,+003,N"),
        ("COMMENT", b"unknown field preserved"),
    ])
}

fn id3_frame_22(id: &[u8; 3], payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(6 + payload.len());
    frame.extend_from_slice(id);
    let len = payload.len() as u32;
    frame.push(((len >> 16) & 0xff) as u8);
    frame.push(((len >> 8) & 0xff) as u8);
    frame.push((len & 0xff) as u8);
    frame.extend_from_slice(payload);
    frame
}

fn build_id3v22_tag() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&id3_frame_22(b"TT2", &id3_text_payload("V22 title")));
    for (key, value) in [
        ("replaygain_track_gain", "-2.500000 dB"),
        ("replaygain_track_peak", "0.500000"),
        ("MP3GAIN_MINMAX", "100,120"),
        ("MP3GAIN_UNDO", "+002,+002,N"),
    ] {
        let payload = id3_txxx_payload(key, value);
        body.extend_from_slice(&id3_frame_22(b"TXX", &payload));
    }
    body.extend_from_slice(&id3_frame_22(b"TYE", &id3_text_payload("2024")));
    let mut tag = Vec::with_capacity(10 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[2, 0, 0]);
    tag.extend_from_slice(&syncsafe_from_usize(body.len()));
    tag.extend_from_slice(&body);
    tag
}

fn id3_frame_23(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.extend_from_slice(id);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(payload);
    frame
}

fn build_id3v23_tag() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&id3_frame_23(b"TIT2", &id3_text_payload("V23 title")));
    body.extend_from_slice(&id3_frame_23(b"TYER", &id3_text_payload("2023")));
    for (key, value) in [
        ("replaygain_track_gain", "-2.000000 dB"),
        ("replaygain_album_gain", "-1.250000 dB"),
    ] {
        let payload = id3_txxx_payload(key, value);
        body.extend_from_slice(&id3_frame_23(b"TXXX", &payload));
    }
    let mut tag = Vec::with_capacity(10 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[3, 0, 0]);
    tag.extend_from_slice(&syncsafe_from_usize(body.len()));
    tag.extend_from_slice(&body);
    tag
}

fn build_id3v24_end_tag() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&id3_frame(b"TIT2", &id3_text_payload("V24 end title")));
    body.extend_from_slice(&id3_frame(
        b"TXXX",
        &id3_txxx_payload("replaygain_track_gain", "-4.000000 dB"),
    ));
    let size = syncsafe_from_usize(body.len());
    let mut tag = Vec::with_capacity(20 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.extend_from_slice(&[4, 0, 0x10]);
    tag.extend_from_slice(&size);
    tag.extend_from_slice(&body);
    tag.extend_from_slice(b"3DI");
    tag.extend_from_slice(&[4, 0, 0x10]);
    tag.extend_from_slice(&size);
    tag
}

fn build_ape_tag_v1_no_header(items: &[(&str, &[u8])]) -> Vec<u8> {
    let mut fields = Vec::new();
    for (key, value) in items {
        fields.extend_from_slice(&u32::try_from(value.len()).unwrap_or(u32::MAX).to_le_bytes());
        fields.extend_from_slice(&0u32.to_le_bytes());
        fields.extend_from_slice(key.as_bytes());
        fields.push(0);
        fields.extend_from_slice(value);
    }
    let mut out = Vec::with_capacity(32 + fields.len());
    out.extend_from_slice(&fields);
    out.extend_from_slice(b"APETAGEX");
    out.extend_from_slice(&1000u32.to_le_bytes());
    out.extend_from_slice(&(32u32 + fields.len() as u32).to_le_bytes());
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 8]);
    out
}

fn build_lyrics3_id3v1_tag() -> Vec<u8> {
    let body = b"LYRICSBEGININD0000012345";
    let mut out = Vec::new();
    out.extend_from_slice(body);
    out.extend_from_slice(format!("{:06}LYRICS200", body.len()).as_bytes());
    out.extend_from_slice(&build_id3v1_tag());
    out
}

// ---------------------------------------------------------------------------
// Corpus sintético
// ---------------------------------------------------------------------------

/// Construye en memoria todos los fixtures sintéticos del corpus de Fase 0.
pub fn build_fixtures() -> Result<Vec<Fixture>, String> {
    let base_pattern = GainPattern::Constant(110);
    let base = cbr_bytes(VERSION_1, 128, 44100, 0, 120, &base_pattern)?;
    let mut fixtures = vec![
        Fixture {
            name: "cbr_128_stereo_44100.mp3".to_string(),
            data: base.clone(),
        },
        Fixture {
            name: "cbr_128_mono_44100.mp3".to_string(),
            data: cbr_bytes(VERSION_1, 128, 44100, 3, 120, &base_pattern)?,
        },
    ];
    fixtures.push(Fixture {
        name: "cbr_192_joint_44100.mp3".to_string(),
        data: cbr_bytes(VERSION_1, 192, 44100, 1, 120, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "cbr_128_stereo_48000.mp3".to_string(),
        data: cbr_bytes(VERSION_1, 128, 48000, 0, 120, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "cbr_128_stereo_32000.mp3".to_string(),
        data: cbr_bytes(VERSION_1, 128, 32000, 0, 120, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "mpeg2_64_stereo_22050.mp3".to_string(),
        data: cbr_bytes(VERSION_2, 64, 22050, 0, 200, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "mpeg25_32_stereo_11025.mp3".to_string(),
        data: cbr_bytes(VERSION_2_5, 32, 11025, 0, 200, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "vbr_mixed_xing_44100.mp3".to_string(),
        data: vbr_bytes(VERSION_1, &[128, 160, 192], 44100, 0, 160, &base_pattern)?,
    });
    fixtures.push(Fixture {
        name: "cbr_128_stereo_44100_gain_bounds.mp3".to_string(),
        data: cbr_bytes(
            VERSION_1,
            128,
            44100,
            0,
            120,
            &GainPattern::Cycle(&[0, 1, 128, 254, 255]),
        )?,
    });

    let mut id3v2_fixture = build_id3v2_tag();
    id3v2_fixture.extend_from_slice(&base);
    fixtures.push(Fixture {
        name: "cbr_128_stereo_44100_id3v2.mp3".to_string(),
        data: id3v2_fixture,
    });

    let mut ape_fixture = base.clone();
    ape_fixture.extend_from_slice(&build_ape_fixture_tag());
    ape_fixture.extend_from_slice(&build_id3v1_tag());
    fixtures.push(Fixture {
        name: "cbr_128_stereo_44100_ape_id3v1.mp3".to_string(),
        data: ape_fixture,
    });

    fixtures.push(Fixture {
        name: "cbr_128_stereo_44100_crc.mp3".to_string(),
        data: cbr_bytes_with_crc(VERSION_1, 128, 44100, 0, 120, &base_pattern, true)?,
    });

    let mut id3v22_fixture = build_id3v22_tag();
    id3v22_fixture.extend_from_slice(&base);
    fixtures.push(Fixture {
        name: "id3v22_stereo_44100.mp3".to_string(),
        data: id3v22_fixture,
    });

    let mut id3v23_fixture = build_id3v23_tag();
    id3v23_fixture.extend_from_slice(&base);
    fixtures.push(Fixture {
        name: "id3v23_stereo_44100.mp3".to_string(),
        data: id3v23_fixture,
    });

    let mut id3v24_end_fixture = base.clone();
    id3v24_end_fixture.extend_from_slice(&build_id3v24_end_tag());
    fixtures.push(Fixture {
        name: "id3v24_end_stereo_44100.mp3".to_string(),
        data: id3v24_end_fixture,
    });

    let mut ape_v1_fixture = base.clone();
    ape_v1_fixture.extend_from_slice(&build_ape_tag_v1_no_header(&[
        ("REPLAYGAIN_TRACK_GAIN", b"-3.456789 dB"),
        ("MP3GAIN_MINMAX", b"090,140"),
        ("COMMENT", b"v1 preserved"),
    ]));
    ape_v1_fixture.extend_from_slice(&build_id3v1_tag());
    fixtures.push(Fixture {
        name: "ape_v1_no_header_stereo_44100.mp3".to_string(),
        data: ape_v1_fixture,
    });

    let mut lyrics3_fixture = base.clone();
    lyrics3_fixture.extend_from_slice(&build_lyrics3_id3v1_tag());
    fixtures.push(Fixture {
        name: "lyrics3_id3v1_stereo_44100.mp3".to_string(),
        data: lyrics3_fixture,
    });

    fixtures.push(Fixture {
        name: "corrupt_truncated_frame.mp3".to_string(),
        data: base[..300.min(base.len())].to_vec(),
    });

    let mut not_mp3 = vec![0u8; 1024];
    let mut state = 0x1234_5678u32;
    for byte in &mut not_mp3 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *byte = (state >> 24) as u8;
    }
    fixtures.push(Fixture {
        name: "not_mp3.bin".to_string(),
        data: not_mp3,
    });

    fixtures.push(Fixture {
        name: "unicode_canción_ñandú_日本語.mp3".to_string(),
        data: base,
    });

    Ok(fixtures)
}

/// Genera los fixtures sintéticos en `outdir`.
pub fn generate_corpus(outdir: &Path) -> Result<(), String> {
    fs::create_dir_all(outdir)
        .map_err(|e| format!("no se pudo crear {}: {e}", outdir.display()))?;
    let fixtures = build_fixtures()?;
    for fixture in &fixtures {
        let path = outdir.join(&fixture.name);
        fs::write(&path, &fixture.data)
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
        println!("{:<48} {:>8} bytes", fixture.name, fixture.data.len());
    }
    println!("Corpus generado en {}", outdir.display());
    Ok(())
}

/// Verifica que `dir` contiene exactamente los fixtures sintéticos esperados,
/// comparándolos byte a byte.
pub fn verify_corpus(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("no es un directorio: {}", dir.display()));
    }
    let fixtures = build_fixtures()?;
    let mut expected_names = BTreeSet::new();
    let mut errors = Vec::new();
    for fixture in &fixtures {
        expected_names.insert(fixture.name.clone());
        let path = dir.join(&fixture.name);
        match fs::read(&path) {
            Ok(actual) => {
                if actual == fixture.data {
                    println!(
                        "OK  {:<48} {:>8} bytes  sha256={}",
                        fixture.name,
                        actual.len(),
                        sha256_hex(&actual)
                    );
                } else {
                    let message = format!(
                        "{}: contenido distinto (esperado {} bytes sha256={}, actual {} bytes sha256={})",
                        fixture.name,
                        fixture.data.len(),
                        sha256_hex(&fixture.data),
                        actual.len(),
                        sha256_hex(&actual)
                    );
                    println!("FAIL {message}");
                    errors.push(message);
                }
            }
            Err(err) => {
                let message = format!("{}: no se pudo leer: {err}", fixture.name);
                println!("FAIL {message}");
                errors.push(message);
            }
        }
    }

    let entries =
        fs::read_dir(dir).map_err(|e| format!("no se pudo leer {}: {e}", dir.display()))?;
    let mut unexpected = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("error al listar {}: {e}", dir.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if !expected_names.contains(&name) {
            unexpected.push(name);
        }
    }
    unexpected.sort();
    for name in &unexpected {
        let message = format!("archivo inesperado en el corpus: {name}");
        println!("FAIL {message}");
        errors.push(message);
    }

    if errors.is_empty() {
        println!(
            "Corpus verificado: {} fixtures coinciden byte a byte",
            fixtures.len()
        );
        Ok(())
    } else {
        Err(format!(
            "la verificación del corpus falló con {} problema(s)",
            errors.len()
        ))
    }
}

// ---------------------------------------------------------------------------
// WAV sintéticos para el corpus real
// ---------------------------------------------------------------------------

enum Waveform {
    Sine(f64),
    Noise,
    Sweep { start: f64, end: f64 },
}

fn next_noise(state: &mut u32) -> f64 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let value = f64::from(*state >> 8) / f64::from(0x00FF_FFFF);
    value * 2.0 - 1.0
}

fn build_wav(
    sample_rate: u32,
    channels: u16,
    seconds: u32,
    waveform: Waveform,
) -> Result<Vec<u8>, String> {
    let total_frames = sample_rate
        .checked_mul(seconds)
        .ok_or_else(|| "duración de WAV demasiado grande".to_string())?;
    let sample_count = usize::try_from(total_frames)
        .ok()
        .and_then(|frames| frames.checked_mul(usize::from(channels)))
        .ok_or_else(|| "WAV demasiado grande".to_string())?;
    let data_len = u32::try_from(sample_count)
        .ok()
        .and_then(|count| count.checked_mul(2))
        .ok_or_else(|| "WAV demasiado grande".to_string())?;
    let riff_chunk_size = data_len
        .checked_add(36)
        .ok_or_else(|| "WAV demasiado grande".to_string())?;
    let byte_rate = sample_rate
        .checked_mul(u32::from(channels))
        .and_then(|value| value.checked_mul(2))
        .ok_or_else(|| "parámetros de WAV inválidos".to_string())?;
    let block_align = channels
        .checked_mul(2)
        .ok_or_else(|| "parámetros de WAV inválidos".to_string())?;

    let mut out = Vec::with_capacity(44 + sample_count * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_chunk_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());

    let duration = f64::from(seconds);
    let mut noise_state = 0x1234_5678u32;
    for frame in 0..total_frames {
        let t = f64::from(frame) / f64::from(sample_rate);
        for channel in 0..channels {
            let amplitude = match waveform {
                Waveform::Sine(frequency) => {
                    let phase = if channel == 0 { 0.0 } else { 0.5 };
                    (2.0 * std::f64::consts::PI * frequency * t + phase).sin() * 0.5
                }
                Waveform::Noise => next_noise(&mut noise_state) * 0.35,
                Waveform::Sweep { start, end } => {
                    let phase = 2.0
                        * std::f64::consts::PI
                        * (start * t + (end - start) * t * t / (2.0 * duration));
                    phase.sin() * 0.5
                }
            };
            let sample = (amplitude * f64::from(i16::MAX))
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
            out.extend_from_slice(&sample.to_le_bytes());
        }
    }
    Ok(out)
}

/// Genera los WAV sintéticos deterministas usados para producir el corpus real
/// (MP3) y el corpus AAC/MP4.
pub fn generate_wav_fixtures(outdir: &Path) -> Result<(), String> {
    fs::create_dir_all(outdir)
        .map_err(|e| format!("no se pudo crear {}: {e}", outdir.display()))?;
    let specs: [(&str, u32, u16, u32, Waveform); 10] = [
        ("tone_44100_stereo.wav", 44100, 2, 2, Waveform::Sine(440.0)),
        ("tone_44100_mono.wav", 44100, 1, 2, Waveform::Sine(330.0)),
        ("tone_48000_stereo.wav", 48000, 2, 2, Waveform::Sine(500.0)),
        ("tone_22050_stereo.wav", 22050, 2, 2, Waveform::Sine(440.0)),
        ("tone_24000_mono.wav", 24000, 1, 2, Waveform::Sine(440.0)),
        ("tone_11025_stereo.wav", 11025, 2, 2, Waveform::Sine(440.0)),
        ("tone_8000_mono.wav", 8000, 1, 2, Waveform::Sine(440.0)),
        ("noise_44100_stereo.wav", 44100, 2, 2, Waveform::Noise),
        (
            "sweep_44100_stereo.wav",
            44100,
            2,
            2,
            Waveform::Sweep {
                start: 200.0,
                end: 4000.0,
            },
        ),
        ("tone_44100_5_1.wav", 44100, 6, 2, Waveform::Sine(440.0)),
    ];
    for (name, sample_rate, channels, seconds, waveform) in specs {
        let wav = build_wav(sample_rate, channels, seconds, waveform)?;
        let path = outdir.join(name);
        fs::write(&path, &wav)
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
        println!("{name:<28} {:>8} bytes", wav.len());
    }
    println!("WAV generados en {}", outdir.display());
    Ok(())
}

// ---------------------------------------------------------------------------
// Parseo de archivos y etiquetas
// ---------------------------------------------------------------------------

struct LayoutSink {
    base_offset: usize,
    frames: Vec<FrameInfo>,
    raw_bytes: usize,
}

impl mp3gain_mp3::ChunkSink for LayoutSink {
    fn raw(&mut self, bytes: &[u8]) -> mp3gain_core::Result<()> {
        self.raw_bytes += bytes.len();
        Ok(())
    }

    fn frame(&mut self, frame: mp3gain_mp3::FrameRef<'_>) -> mp3gain_core::Result<()> {
        let (values, count) = frame.header.gain_values(frame.bytes)?;
        let (spans, span_count) = frame.header.gain_byte_spans();
        let offset = self.base_offset
            + usize::try_from(frame.offset).map_err(|_| {
                mp3gain_core::Error::InvalidInput("offset de frame fuera de rango".to_string())
            })?;
        let gain_byte_spans = spans[..span_count]
            .iter()
            .map(|&(start, end)| (offset + start, offset + end))
            .collect();
        self.frames.push(FrameInfo {
            offset,
            len: frame.header.frame_len,
            header: convert_header(&frame.header),
            gains: values[..count].to_vec(),
            gain_byte_spans,
        });
        Ok(())
    }
}

fn parse_layout(data: &[u8]) -> Result<Layout, String> {
    if data.is_empty() {
        return Err("archivo vacío".to_string());
    }
    let mut warnings = Vec::new();
    let mut audio_start = 0usize;
    let mut leading_id3v2 = None;

    if data.len() >= 10 && &data[..3] == b"ID3" {
        let size = syncsafe_to_usize(&data[6..10])
            .ok_or_else(|| "tamaño de ID3v2 inválido (syncsafe)".to_string())?;
        let mut total = 10 + size;
        if data[3] == 4 && (data[5] & 0x10) != 0 {
            total += 10; // footer ID3v2.4
        }
        if total > data.len() {
            return Err(format!(
                "etiqueta ID3v2 inicial declara {} bytes, pero el archivo tiene {}",
                total,
                data.len()
            ));
        }
        leading_id3v2 = Some((0, total));
        audio_start = total;
    }

    let mut audio_end = data.len();
    let mut trailing_id3v1 = None;
    if audio_end >= audio_start + 128 && &data[audio_end - 128..audio_end - 125] == b"TAG" {
        trailing_id3v1 = Some((audio_end - 128, 128));
        audio_end -= 128;
    }

    let mut ape = None;
    if audio_end >= audio_start + 32 && &data[audio_end - 32..audio_end - 24] == b"APETAGEX" {
        let footer_start = audio_end - 32;
        let version = read_u32_le(&data[footer_start + 8..footer_start + 12])
            .ok_or_else(|| "footer APE truncado".to_string())?;
        let tag_size = read_u32_le(&data[footer_start + 12..footer_start + 16])
            .ok_or_else(|| "footer APE truncado".to_string())? as usize;
        let item_count = read_u32_le(&data[footer_start + 16..footer_start + 20])
            .ok_or_else(|| "footer APE truncado".to_string())?;
        let flags = read_u32_le(&data[footer_start + 20..footer_start + 24])
            .ok_or_else(|| "footer APE truncado".to_string())?;
        if tag_size < 32 || tag_size > audio_end - audio_start {
            return Err(format!(
                "tamaño de etiqueta APE inválido: {tag_size} (región de audio disponible: {})",
                audio_end - audio_start
            ));
        }
        let items_start = footer_start + 32 - tag_size;
        let tag_start = if (flags & (1 << 31)) != 0 {
            if items_start < audio_start + 32 {
                return Err("etiqueta APE con header truncado".to_string());
            }
            items_start - 32
        } else {
            items_start
        };
        let mut items = Vec::new();
        let mut p = items_start;
        for idx in 0..item_count {
            if p + 8 > footer_start {
                return Err(format!("item APE {idx} truncado"));
            }
            let value_len = read_u32_le(&data[p..p + 4])
                .ok_or_else(|| "item APE truncado".to_string())?
                as usize;
            let _item_flags =
                read_u32_le(&data[p + 4..p + 8]).ok_or_else(|| "item APE truncado".to_string())?;
            p += 8;
            let key_end_rel = data[p..footer_start]
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| format!("clave APE sin terminador en item {idx}"))?;
            let key_end = p + key_end_rel;
            let key = String::from_utf8_lossy(&data[p..key_end]).into_owned();
            p = key_end + 1;
            if p.checked_add(value_len)
                .is_none_or(|end| end > footer_start)
            {
                return Err(format!("valor APE truncado en item {idx}"));
            }
            let value = data[p..p + value_len].to_vec();
            p += value_len;
            items.push((key, value));
        }
        ape = Some(ApeInfo {
            start: tag_start,
            end: audio_end,
            version,
            flags,
            items,
        });
        audio_end = tag_start;
    }

    let mut sink = LayoutSink {
        base_offset: audio_start,
        frames: Vec::new(),
        raw_bytes: 0,
    };
    let audio_slice = data.get(audio_start..audio_end).unwrap_or(&[]);
    mp3gain_mp3::scan_mp3(
        std::io::Cursor::new(audio_slice),
        mp3gain_core::ParseOptions::default(),
        &mut sink,
    )
    .map_err(|error| format!("no se encontró ningún frame MP3 válido: {error}"))?;
    if sink.raw_bytes > 0 {
        warnings.push(format!(
            "se omitieron {} bytes fuera de frames en la región de audio",
            sink.raw_bytes
        ));
    }
    let frames = sink.frames;

    Ok(Layout {
        data_len: data.len(),
        tags: TagsInfo {
            leading_id3v2,
            trailing_id3v1,
            ape,
            audio_start,
            audio_end,
        },
        frames,
        parse_warnings: warnings,
    })
}

fn decode_id3_text(payload: &[u8]) -> String {
    if payload.is_empty() {
        return String::new();
    }
    let encoding = payload[0];
    let body = &payload[1..];
    let text = match encoding {
        0 => body.iter().map(|&b| b as char).collect(),
        3 => String::from_utf8_lossy(body).into_owned(),
        _ => return format!("<encoding {encoding}>"),
    };
    text.trim_matches('\0').to_string()
}

fn inspect_leading_id3v2(data: &[u8], start: usize, len: usize) -> Vec<(String, String)> {
    let mut result = Vec::new();
    if len < 10 || start + 10 > data.len() {
        return result;
    }
    let version = data[start + 3];
    let body_start = start + 10;
    let body_end = start + len;
    let mut p = body_start;
    while p + 10 <= body_end {
        let id = &data[p..p + 4];
        let frame_size = if version == 4 {
            match syncsafe_to_usize(&data[p + 4..p + 8]) {
                Some(v) => v,
                None => break,
            }
        } else {
            u32::from_be_bytes([data[p + 4], data[p + 5], data[p + 6], data[p + 7]]) as usize
        };
        if frame_size == 0 || p.saturating_add(10).saturating_add(frame_size) > body_end {
            break;
        }
        let payload = &data[p + 10..p + 10 + frame_size];
        let id_str = String::from_utf8_lossy(id).into_owned();
        let preview = if id_str == "TXXX" {
            if payload.len() > 1 {
                let rest = &payload[1..];
                if let Some(nul) = rest.iter().position(|&b| b == 0) {
                    let desc = String::from_utf8_lossy(&rest[..nul]).into_owned();
                    let value = String::from_utf8_lossy(&rest[nul + 1..])
                        .trim_matches('\0')
                        .to_string();
                    format!("{desc} = {value}")
                } else {
                    decode_id3_text(payload)
                }
            } else {
                String::new()
            }
        } else {
            decode_id3_text(payload)
        };
        result.push((id_str, preview));
        p += 10 + frame_size;
    }
    result
}

fn format_bytes_value(value: &[u8]) -> String {
    if value.iter().all(|&b| (0x20..0x7F).contains(&b)) {
        String::from_utf8_lossy(value).into_owned()
    } else {
        let mut out = String::from("hex:");
        for b in value {
            let _ = write!(out, "{b:02x}");
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Inspección y comparación
// ---------------------------------------------------------------------------

fn print_tags(label: &str, data: &[u8], layout: &Layout) {
    let tags = &layout.tags;
    println!(
        "{label} región de audio: {}..{}",
        tags.audio_start, tags.audio_end
    );
    let mut parts = Vec::new();
    if let Some((start, len)) = tags.leading_id3v2 {
        parts.push(format!("ID3v2@{start}..{}", start + len));
    }
    if let Some(ape) = &tags.ape {
        parts.push(format!(
            "APE@{}..{} (v{}, {} items)",
            ape.start,
            ape.end,
            ape.version,
            ape.items.len()
        ));
    }
    if let Some((start, len)) = tags.trailing_id3v1 {
        parts.push(format!("ID3v1@{start}..{}", start + len));
    }
    if parts.is_empty() {
        println!("{label} etiquetas: ninguna");
    } else {
        println!("{label} etiquetas: {}", parts.join(", "));
    }
    if let Some((start, len)) = tags.leading_id3v2 {
        for (id, preview) in inspect_leading_id3v2(data, start, len) {
            println!("  ID3v2 {id} = {preview}");
        }
    }
    if let Some(ape) = &tags.ape {
        println!("  APE flags = 0x{:08X}", ape.flags);
        for (key, value) in &ape.items {
            println!("  APE {key} = {}", format_bytes_value(value));
        }
    }
    for warning in &layout.parse_warnings {
        println!("  warning: {warning}");
    }
}

fn inspect_file(path: &Path) -> Result<(), String> {
    let data = fs::read(path).map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    let layout = parse_layout(&data)?;
    println!("archivo: {}", path.display());
    println!("tamaño: {} bytes", layout.data_len);
    println!("frames: {}", layout.frames.len());
    if let Some(first) = layout.frames.first() {
        println!(
            "primer frame: {} Layer III, {} kbps, {} Hz, {}, frame_len={}",
            first.header.version_name(),
            first.header.bitrate_kbps,
            first.header.sample_rate,
            first.header.mode_name(),
            first.len
        );
        let mut configs: BTreeMap<String, usize> = BTreeMap::new();
        for frame in &layout.frames {
            let key = format!(
                "{}|{}|{}|{}|{}|{}",
                frame.header.version_name(),
                frame.header.bitrate_kbps,
                frame.header.sample_rate,
                frame.header.channel_mode,
                frame.header.padding,
                frame.header.crc_present
            );
            *configs.entry(key).or_insert(0) += 1;
        }
        println!("configuraciones de frame distintas: {}", configs.len());
        for (config, count) in configs {
            println!("  {config} (x{count})");
        }
    }
    let mut all_gains = BTreeSet::new();
    let mut min_gain = u8::MAX;
    let mut max_gain = 0u8;
    for frame in &layout.frames {
        for &gain in &frame.gains {
            all_gains.insert(gain);
            min_gain = min_gain.min(gain);
            max_gain = max_gain.max(gain);
        }
    }
    if !layout.frames.is_empty() {
        println!(
            "global_gain: min={min_gain}, max={max_gain}, valores distintos ({})={:?}",
            all_gains.len(),
            all_gains
        );
        println!("ganancias por frame (primeros 12):");
        for (idx, frame) in layout.frames.iter().take(12).enumerate() {
            println!("  #{idx} @{}: {:?}", frame.offset, frame.gains);
        }
    }
    print_tags("A", &data, &layout);
    Ok(())
}

fn in_spans(offset: usize, spans: &[(usize, usize)]) -> bool {
    spans
        .iter()
        .any(|&(start, end)| offset >= start && offset < end)
}

fn compress_ranges(offsets: &[usize]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut iter = offsets.iter().copied();
    let Some(first) = iter.next() else {
        return ranges;
    };
    let mut start = first;
    let mut prev = first;
    for value in iter {
        if value == prev + 1 {
            prev = value;
        } else {
            ranges.push((start, prev));
            start = value;
            prev = value;
        }
    }
    ranges.push((start, prev));
    ranges
}

fn compare_paths(path_a: &Path, path_b: &Path, gain_only: bool) -> Result<(), String> {
    let data_a =
        fs::read(path_a).map_err(|e| format!("no se pudo leer {}: {e}", path_a.display()))?;
    let data_b =
        fs::read(path_b).map_err(|e| format!("no se pudo leer {}: {e}", path_b.display()))?;
    println!("A: {} ({} bytes)", path_a.display(), data_a.len());
    println!("B: {} ({} bytes)", path_b.display(), data_b.len());

    let layout_a = parse_layout(&data_a).map_err(|e| format!("A no es un MP3 válido: {e}"))?;
    let layout_b = parse_layout(&data_b).map_err(|e| format!("B no es un MP3 válido: {e}"))?;

    println!(
        "frames: A={} B={}",
        layout_a.frames.len(),
        layout_b.frames.len()
    );
    print_tags("A", &data_a, &layout_a);
    print_tags("B", &data_b, &layout_b);

    let mut header_mismatches = 0usize;
    for (idx, (fa, fb)) in layout_a
        .frames
        .iter()
        .zip(layout_b.frames.iter())
        .enumerate()
    {
        if fa.header != fb.header || fa.offset != fb.offset || fa.len != fb.len {
            header_mismatches += 1;
            if header_mismatches <= 5 {
                println!("frame {idx}: cabecera/offset distinto");
            }
        }
    }
    println!("cabeceras/offsets distintos: {header_mismatches}");

    let common_frames = layout_a.frames.len().min(layout_b.frames.len());
    let mut changed_frames = 0usize;
    let mut changed_fields = 0usize;
    let mut total_fields = 0usize;
    for idx in 0..common_frames {
        let fa = &layout_a.frames[idx];
        let fb = &layout_b.frames[idx];
        total_fields += fa.gains.len();
        let different = fa
            .gains
            .iter()
            .zip(fb.gains.iter())
            .filter(|(a, b)| a != b)
            .count();
        if different > 0 {
            changed_frames += 1;
            changed_fields += different;
            if changed_frames <= 12 {
                println!("frame {idx:>4}: {:?} -> {:?}", fa.gains, fb.gains);
            }
        }
    }
    println!(
        "campos global_gain modificados: {changed_fields} / {total_fields} (frames con cambios: {changed_frames})"
    );

    let max_len = data_a.len().min(data_b.len());
    let mut diff_offsets = Vec::new();
    for offset in 0..max_len {
        if data_a[offset] != data_b[offset] {
            diff_offsets.push(offset);
        }
    }

    let mut allowed_spans: Vec<(usize, usize)> = Vec::new();
    for frame in &layout_a.frames {
        allowed_spans.extend_from_slice(&frame.gain_byte_spans);
    }
    let unexpected: Vec<usize> = diff_offsets
        .iter()
        .copied()
        .filter(|offset| !in_spans(*offset, &allowed_spans))
        .collect();

    println!(
        "bytes distintos: {} en el prefijo común; {} fuera de campos global_gain",
        diff_offsets.len(),
        unexpected.len()
    );
    if data_a.len() != data_b.len() {
        println!(
            "los tamaños difieren en {} bytes",
            data_a.len().abs_diff(data_b.len())
        );
    }
    if !unexpected.is_empty() {
        let ranges = compress_ranges(&unexpected);
        println!("rangos fuera de global_gain (primeros 10):");
        for (start, end) in ranges.iter().take(10) {
            println!("  {start}..{end} ({} bytes)", end - start + 1);
        }
    }
    if !layout_a.parse_warnings.is_empty() || !layout_b.parse_warnings.is_empty() {
        println!("hay advertencias de parseo; revisar salida de etiquetas");
    }

    if gain_only {
        let mut ok = true;
        if data_a.len() != data_b.len() {
            ok = false;
        }
        if layout_a.frames.len() != layout_b.frames.len() {
            ok = false;
        }
        if header_mismatches > 0 {
            ok = false;
        }
        if !unexpected.is_empty() {
            ok = false;
        }
        if !layout_a.parse_warnings.is_empty() || !layout_b.parse_warnings.is_empty() {
            ok = false;
        }
        if ok {
            println!("RESULT: OK (solo diferencias en global_gain)");
            Ok(())
        } else {
            Err("comparación --gain-only fallida".to_string())
        }
    } else if data_a == data_b {
        println!("RESULT: IDENTICOS");
        Ok(())
    } else if header_mismatches > 0 || layout_a.frames.len() != layout_b.frames.len() {
        Err("los archivos difieren estructuralmente".to_string())
    } else {
        Err("los archivos son distintos".to_string())
    }
}

// ---------------------------------------------------------------------------
// Golden baselines
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct GoldenCase {
    case_id: String,
    fixture: String,
    args: String,
}

#[derive(Clone, Debug)]
struct GoldenRow {
    case_id: String,
    fixture: String,
    args: String,
    exit_code: i32,
    input_sha256: String,
    output_sha256: String,
    output_len: u64,
    stdout_file: String,
    stdout_sha256: String,
    stderr_file: String,
    stderr_sha256: String,
}

struct RunResult {
    exit_code: i32,
    input_sha256: String,
    output_sha256: String,
    output_len: u64,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

struct TempWorkDir {
    path: PathBuf,
}

impl TempWorkDir {
    fn new() -> Result<Self, String> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| format!("reloj del sistema inválido: {e}"))?
            .as_nanos();
        let path = env::temp_dir().join(format!(
            "mp3gain-harness-{}-{nanos}-{id}",
            std::process::id()
        ));
        fs::create_dir(&path).map_err(|e| {
            format!(
                "no se pudo crear el directorio temporal {}: {e}",
                path.display()
            )
        })?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

const SYNTHETIC_EDIT_FIXTURES: &[(&str, &str)] = &[
    ("cbr_128_stereo_44100.mp3", "cbr128_stereo_44100"),
    ("cbr_128_mono_44100.mp3", "cbr128_mono_44100"),
    ("cbr_192_joint_44100.mp3", "cbr192_joint_44100"),
    ("cbr_128_stereo_48000.mp3", "cbr128_stereo_48000"),
    ("cbr_128_stereo_32000.mp3", "cbr128_stereo_32000"),
    ("mpeg2_64_stereo_22050.mp3", "mpeg2_64_stereo_22050"),
    ("mpeg25_32_stereo_11025.mp3", "mpeg25_32_stereo_11025"),
    ("vbr_mixed_xing_44100.mp3", "vbr_mixed_xing_44100"),
    (
        "cbr_128_stereo_44100_gain_bounds.mp3",
        "cbr128_stereo_44100_gain_bounds",
    ),
    (
        "cbr_128_stereo_44100_id3v2.mp3",
        "cbr128_stereo_44100_id3v2",
    ),
    (
        "cbr_128_stereo_44100_ape_id3v1.mp3",
        "cbr128_stereo_44100_ape_id3v1",
    ),
    ("unicode_canción_ñandú_日本語.mp3", "unicode_fixture"),
];

const EDIT_CASES: &[(&str, &str)] = &[
    ("edit_plus5", "-q -s s -g 5"),
    ("edit_minus5", "-q -s s -g -5"),
    ("edit_wrap_plus5", "-q -s s -g 5 -w"),
    ("edit_wrap_minus5", "-q -s s -g -5 -w"),
    ("edit_zero", "-q -s s -g 0"),
];

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

fn push_case(cases: &mut Vec<GoldenCase>, case_id: &str, fixture: &str, args: &str) {
    cases.push(GoldenCase {
        case_id: case_id.to_string(),
        fixture: fixture.to_string(),
        args: args.to_string(),
    });
}

fn golden_cases(corpus_root: &Path) -> Result<Vec<GoldenCase>, String> {
    let mut cases = Vec::new();
    for (file, slug) in SYNTHETIC_EDIT_FIXTURES {
        for (prefix, args) in EDIT_CASES {
            let case_id = format!("{prefix}__{slug}");
            let fixture = format!("fixtures/{file}");
            push_case(&mut cases, &case_id, &fixture, args);
        }
    }

    push_case(
        &mut cases,
        "tag_read_id3v2_o",
        "fixtures/cbr_128_stereo_44100_id3v2.mp3",
        "-q -s c -o",
    );
    push_case(
        &mut cases,
        "tag_read_id3v2_i_o",
        "fixtures/cbr_128_stereo_44100_id3v2.mp3",
        "-q -s i -s c -o",
    );
    push_case(
        &mut cases,
        "tag_read_ape_id3v1_o",
        "fixtures/cbr_128_stereo_44100_ape_id3v1.mp3",
        "-q -s c -o",
    );
    push_case(
        &mut cases,
        "tag_delete_ape",
        "fixtures/cbr_128_stereo_44100_ape_id3v1.mp3",
        "-q -s d",
    );
    push_case(
        &mut cases,
        "tag_write_ape",
        "fixtures/cbr_128_stereo_44100.mp3",
        "-q -g 5",
    );
    push_case(
        &mut cases,
        "tag_write_id3v2",
        "fixtures/cbr_128_stereo_44100.mp3",
        "-q -s i -g 5",
    );
    push_case(
        &mut cases,
        "tag_undo",
        "fixtures/cbr_128_stereo_44100_ape_id3v1.mp3",
        "-q -u",
    );
    push_case(
        &mut cases,
        "tag_read_id3v22_o",
        "fixtures/id3v22_stereo_44100.mp3",
        "-q -s i -s c -o",
    );
    push_case(
        &mut cases,
        "tag_read_id3v23_o",
        "fixtures/id3v23_stereo_44100.mp3",
        "-q -s i -s c -o",
    );
    push_case(
        &mut cases,
        "tag_read_id3v24_end_o",
        "fixtures/id3v24_end_stereo_44100.mp3",
        "-q -s i -s c -o",
    );
    push_case(
        &mut cases,
        "tag_read_ape_v1_o",
        "fixtures/ape_v1_no_header_stereo_44100.mp3",
        "-q -s c -o",
    );
    push_case(
        &mut cases,
        "tag_delete_ape_v1",
        "fixtures/ape_v1_no_header_stereo_44100.mp3",
        "-q -s d",
    );
    push_case(
        &mut cases,
        "tag_write_ape_lyrics3",
        "fixtures/lyrics3_id3v1_stereo_44100.mp3",
        "-q -g 5",
    );
    push_case(
        &mut cases,
        "error_truncated_g5",
        "fixtures/corrupt_truncated_frame.mp3",
        "-s s -g 5",
    );
    push_case(
        &mut cases,
        "error_not_mp3_g5",
        "fixtures/not_mp3.bin",
        "-s s -g 5",
    );

    let real_dir = corpus_root.join("real");
    if real_dir.is_dir() {
        let mut files = Vec::new();
        let entries = fs::read_dir(&real_dir)
            .map_err(|e| format!("no se pudo leer {}: {e}", real_dir.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|e| format!("error al listar {}: {e}", real_dir.display()))?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
            {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    files.push(name.to_string());
                }
            }
        }
        files.sort();
        for (index, file) in files.iter().enumerate() {
            let stem = Path::new(file)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or(file.as_str());
            let mut slug = slugify(stem);
            if slug.is_empty() {
                slug = format!("real_{index}");
            }
            let fixture = format!("real/{file}");
            push_case(
                &mut cases,
                &format!("real_analyze_o__{slug}"),
                &fixture,
                "-q -s s -o",
            );
            push_case(
                &mut cases,
                &format!("real_peak_x_o__{slug}"),
                &fixture,
                "-q -x -s s -o",
            );
            push_case(
                &mut cases,
                &format!("real_edit_plus3__{slug}"),
                &fixture,
                "-q -s s -g 3",
            );
        }
    }

    Ok(cases)
}

fn resolve_binary(binary: &Path) -> Result<PathBuf, String> {
    let path = if binary.is_absolute() {
        binary.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|e| format!("no se pudo obtener el directorio actual: {e}"))?
            .join(binary)
    };
    if !path.is_file() {
        return Err(format!(
            "el binario no existe o no es un archivo: {}",
            path.display()
        ));
    }
    Ok(path)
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

/// Pone a cero los tiempos de creación y modificación de `mvhd`, `tkhd` y
/// `mdhd`. mp4v2 actualiza el timestamp de modificación al reescribir el
/// contenedor, por lo que sin esta normalización las salidas AAC no son
/// deterministas byte a byte entre ejecuciones separadas en el tiempo.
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

/// Nombre de entrada en el directorio temporal conservando la extensión del
/// fixture (importante para AAC: `.m4a`, `.mp4`, `.m4p` o `.bin`).
fn golden_input_name(fixture_path: &Path) -> String {
    let extension = fixture_path
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .unwrap_or("mp3");
    format!("input.{extension}")
}

fn run_golden_case(binary: &Path, fixture_path: &Path, args: &str) -> Result<RunResult, String> {
    let fixture_bytes = fs::read(fixture_path)
        .map_err(|e| format!("no se pudo leer el fixture {}: {e}", fixture_path.display()))?;
    let input_sha256 = sha256_hex(&fixture_bytes);
    let work = TempWorkDir::new()?;
    let input_name = golden_input_name(fixture_path);
    let input_path = work.path().join(&input_name);
    fs::write(&input_path, &fixture_bytes)
        .map_err(|e| format!("no se pudo preparar {}: {e}", input_path.display()))?;

    let mut command = Command::new(binary);
    command
        .args(args.split_whitespace())
        .arg(&input_path)
        .current_dir(work.path())
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = command.output().map_err(|e| {
        format!(
            "no se pudo ejecutar {} (args: {args}): {e}",
            binary.display()
        )
    })?;
    let exit_code = output.status.code().unwrap_or(-1);
    let output_bytes = fs::read(&input_path).map_err(|e| {
        format!(
            "el archivo de salida {} no está disponible tras ejecutar el binario: {e}",
            input_path.display()
        )
    })?;
    let output_sha256 = if is_mp4_like_path(fixture_path) {
        sha256_hex(&normalize_mp4_timestamps(&output_bytes))
    } else {
        sha256_hex(&output_bytes)
    };
    let output_len = u64::try_from(output_bytes.len()).unwrap_or(u64::MAX);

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

    Ok(RunResult {
        exit_code,
        input_sha256,
        output_sha256,
        output_len,
        stdout,
        stderr,
    })
}

fn store_golden_output(
    golden_dir: &Path,
    subdir: &str,
    case_id: &str,
    extension: &str,
    data: &[u8],
) -> Result<(String, String), String> {
    if data.is_empty() {
        return Ok(("-".to_string(), "-".to_string()));
    }
    let relative = format!("{subdir}/{case_id}.{extension}");
    let path = golden_dir.join(&relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
    }
    fs::write(&path, data).map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
    Ok((relative, sha256_hex(data)))
}

fn is_safe_relative_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn validate_optional_output(
    golden_dir: &Path,
    label: &str,
    file_field: &str,
    hash_field: &str,
) -> Result<(), String> {
    if file_field == "-" {
        if hash_field != "-" {
            return Err(format!(
                "{label}: archivo ausente pero hash presente ({hash_field})"
            ));
        }
        return Ok(());
    }
    if !is_valid_sha256(hash_field) {
        return Err(format!("{label}: hash inválido: {hash_field}"));
    }
    let relative = Path::new(file_field);
    if !is_safe_relative_path(relative) {
        return Err(format!("{label}: ruta no permitida: {file_field}"));
    }
    let path = golden_dir.join(relative);
    let data =
        fs::read(&path).map_err(|e| format!("{label}: no se pudo leer {}: {e}", path.display()))?;
    let actual = sha256_hex(&data);
    if actual != hash_field {
        return Err(format!(
            "{label}: hash distinto para {} (esperado {hash_field}, actual {actual})",
            path.display()
        ));
    }
    Ok(())
}

fn parse_manifest(golden_dir: &Path) -> Result<Vec<GoldenRow>, String> {
    let path = golden_dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Err(format!("{} está vacío", path.display()));
    };
    if header != MANIFEST_HEADER {
        return Err(format!(
            "cabecera inesperada en {}: {header}",
            path.display()
        ));
    }
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for (index, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 11 {
            return Err(format!(
                "{} línea {}: se esperaban 11 columnas y hay {}",
                path.display(),
                index + 2,
                cols.len()
            ));
        }
        if cols[0].is_empty() || cols[1].is_empty() {
            return Err(format!(
                "{} línea {}: case_id o fixture vacíos",
                path.display(),
                index + 2
            ));
        }
        if !seen.insert(cols[0].to_string()) {
            return Err(format!(
                "{} línea {}: case_id duplicado {}",
                path.display(),
                index + 2,
                cols[0]
            ));
        }
        let exit_code = cols[3].parse::<i32>().map_err(|e| {
            format!(
                "{} línea {}: exit_code inválido: {e}",
                path.display(),
                index + 2
            )
        })?;
        let output_len = cols[6].parse::<u64>().map_err(|e| {
            format!(
                "{} línea {}: output_len inválido: {e}",
                path.display(),
                index + 2
            )
        })?;
        rows.push(GoldenRow {
            case_id: cols[0].to_string(),
            fixture: cols[1].to_string(),
            args: cols[2].to_string(),
            exit_code,
            input_sha256: cols[4].to_string(),
            output_sha256: cols[5].to_string(),
            output_len,
            stdout_file: cols[7].to_string(),
            stdout_sha256: cols[8].to_string(),
            stderr_file: cols[9].to_string(),
            stderr_sha256: cols[10].to_string(),
        });
    }
    Ok(rows)
}

fn read_optional_output(golden_dir: &Path, file_field: &str) -> Result<Vec<u8>, String> {
    if file_field == "-" {
        return Ok(Vec::new());
    }
    let relative = Path::new(file_field);
    if !is_safe_relative_path(relative) {
        return Err(format!("ruta no permitida en manifiesto: {file_field}"));
    }
    fs::read(golden_dir.join(relative)).map_err(|e| format!("no se pudo leer {file_field}: {e}"))
}

fn first_text_diff(expected: &[u8], actual: &[u8]) -> String {
    let expected_text = String::from_utf8_lossy(expected);
    let actual_text = String::from_utf8_lossy(actual);
    let expected_lines: Vec<&str> = expected_text.lines().collect();
    let actual_lines: Vec<&str> = actual_text.lines().collect();
    let max_lines = expected_lines.len().max(actual_lines.len());
    for index in 0..max_lines {
        let expected_line = expected_lines.get(index).copied();
        let actual_line = actual_lines.get(index).copied();
        if expected_line != actual_line {
            return format!(
                "línea {}: esperado {:?}, actual {:?}",
                index + 1,
                expected_line.unwrap_or("<EOF>"),
                actual_line.unwrap_or("<EOF>")
            );
        }
    }
    format!(
        "difiere en bytes: esperado {} bytes, actual {} bytes",
        expected.len(),
        actual.len()
    )
}

const ANALYSIS_FLOAT_TOLERANCE: f64 = 0.01;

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
    let expected_header = expected_lines[0];
    let actual_header = actual_lines[0];
    if expected_header != actual_header {
        return Err(format!(
            "cabecera distinta (esperado {expected_header:?}, actual {actual_header:?})"
        ));
    }
    let headers: Vec<&str> = expected_header.split('\t').collect();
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
            return Err(format!(
                "línea {}: columnas distintas (esperado {expected_line:?}, actual {actual_line:?})",
                index + 1
            ));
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
                        "línea {} columna {header}: valor no numérico esperado {expected_field:?}",
                        index + 1
                    )
                })?;
                let actual_value = actual_field.parse::<f64>().map_err(|_| {
                    format!(
                        "línea {} columna {header}: valor no numérico actual {actual_field:?}",
                        index + 1
                    )
                })?;
                let difference = (expected_value - actual_value).abs();
                if difference <= ANALYSIS_FLOAT_TOLERANCE {
                    continue;
                }
                return Err(format!(
                    "línea {} columna {header}: esperado {expected_field}, actual {actual_field} (diferencia {difference:.6} > {ANALYSIS_FLOAT_TOLERANCE})",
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

fn compare_case_stdout(row: &GoldenRow, golden_dir: &Path, actual: &[u8]) -> Result<(), String> {
    let expected = read_optional_output(golden_dir, &row.stdout_file)?;
    if expected == actual {
        return Ok(());
    }
    if row.case_id.starts_with("real_analyze_o__")
        || row.case_id.starts_with("real_peak_x_o__")
        || row.case_id.starts_with("aac_analyze_o__")
        || row.case_id.starts_with("aac_peak_x_o__")
    {
        compare_tabular_output(&expected, actual).map_err(|err| format!("stdout distinto ({err})"))
    } else {
        Err(format!(
            "stdout distinto ({})",
            first_text_diff(&expected, actual)
        ))
    }
}

/// Captura los golden baselines ejecutando `binary` sobre el corpus indicado.
///
/// `corpus_root` debe contener los directorios `fixtures` y, opcionalmente,
/// `real`. Los resultados se escriben en `golden_dir`.
pub fn capture_golden(binary: &Path, corpus_root: &Path, golden_dir: &Path) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    let binary = resolve_binary(binary)?;
    let cases = golden_cases(corpus_root)?;
    fs::create_dir_all(golden_dir)
        .map_err(|e| format!("no se pudo crear {}: {e}", golden_dir.display()))?;
    let mut manifest_lines = Vec::with_capacity(cases.len());
    for (index, case) in cases.iter().enumerate() {
        let fixture_path = corpus_root.join(&case.fixture);
        let result = run_golden_case(&binary, &fixture_path, &case.args)
            .map_err(|e| format!("caso {}: {e}", case.case_id))?;
        let (stdout_file, stdout_sha256) = store_golden_output(
            golden_dir,
            "stdout",
            &case.case_id,
            "stdout",
            &result.stdout,
        )?;
        let (stderr_file, stderr_sha256) = store_golden_output(
            golden_dir,
            "stderr",
            &case.case_id,
            "stderr",
            &result.stderr,
        )?;
        manifest_lines.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            case.case_id,
            case.fixture,
            case.args,
            result.exit_code,
            result.input_sha256,
            result.output_sha256,
            result.output_len,
            stdout_file,
            stdout_sha256,
            stderr_file,
            stderr_sha256
        ));
        println!(
            "[{}/{}] {} -> exit {}",
            index + 1,
            cases.len(),
            case.case_id,
            result.exit_code
        );
    }
    let mut manifest = String::from(MANIFEST_HEADER);
    manifest.push('\n');
    for line in &manifest_lines {
        manifest.push_str(line);
        manifest.push('\n');
    }
    let manifest_path = golden_dir.join(MANIFEST_FILE);
    fs::write(&manifest_path, manifest)
        .map_err(|e| format!("no se pudo escribir {}: {e}", manifest_path.display()))?;

    let binary_bytes = fs::read(&binary)
        .map_err(|e| format!("no se pudo leer el binario {}: {e}", binary.display()))?;
    let binary_name = binary
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("mp3gain");
    let environment = format!(
        "schema=1\nlegacy_binary_file={binary_name}\nlegacy_binary_sha256={}\ncases={}\n",
        sha256_hex(&binary_bytes),
        cases.len()
    );
    fs::write(golden_dir.join("ENVIRONMENT.txt"), environment)
        .map_err(|e| format!("no se pudo escribir ENVIRONMENT.txt: {e}"))?;

    verify_golden(golden_dir)?;
    println!(
        "Golden baselines capturados: {} casos en {}",
        cases.len(),
        golden_dir.display()
    );
    Ok(())
}

fn aac_golden_cases() -> Vec<GoldenCase> {
    let mut cases = Vec::new();
    let analyze_fixtures: &[(&str, &str)] = &[
        (
            "aac_stereo_44100_lc_128k",
            "aac/aac_stereo_44100_lc_128k.m4a",
        ),
        (
            "aac_stereo_44100_lc_128k_faststart",
            "aac/aac_stereo_44100_lc_128k_faststart.m4a",
        ),
        ("aac_stereo_44100_vbr_q3", "aac/aac_stereo_44100_vbr_q3.m4a"),
        (
            "aac_stereo_48000_lc_192k",
            "aac/aac_stereo_48000_lc_192k.m4a",
        ),
        ("aac_mono_44100_lc_64k", "aac/aac_mono_44100_lc_64k.m4a"),
        (
            "aac_stereo_44100_noise_128k",
            "aac/aac_stereo_44100_noise_128k.m4a",
        ),
        ("aac_5_1_44100_lc_256k", "aac/aac_5_1_44100_lc_256k.m4a"),
        (
            "aac_stereo_44100_metadata",
            "aac/aac_stereo_44100_metadata.m4a",
        ),
        ("aac_video_with_audio", "aac/video_with_audio.mp4"),
        (
            "aac_unicode_fixture",
            "aac/unicode_canción_ñandú_日本語.m4a",
        ),
    ];
    for (slug, fixture) in analyze_fixtures {
        push_case(
            &mut cases,
            &format!("aac_analyze_o__{slug}"),
            fixture,
            "-q -s s -o",
        );
    }
    let peak_fixtures: &[(&str, &str)] = &[
        (
            "aac_stereo_44100_lc_128k",
            "aac/aac_stereo_44100_lc_128k.m4a",
        ),
        ("aac_5_1_44100_lc_256k", "aac/aac_5_1_44100_lc_256k.m4a"),
    ];
    for (slug, fixture) in peak_fixtures {
        push_case(
            &mut cases,
            &format!("aac_peak_x_o__{slug}"),
            fixture,
            "-q -x -s s -o",
        );
    }

    let base = "aac/aac_stereo_44100_lc_128k.m4a";
    let tagged = "aac/aac_stereo_44100_tagged.m4a";
    push_case(
        &mut cases,
        "aac_edit_plus5__stereo_44100_lc_128k",
        base,
        "-q -s s -g 5",
    );
    push_case(
        &mut cases,
        "aac_edit_minus5__stereo_44100_lc_128k",
        base,
        "-q -s s -g -5",
    );
    push_case(
        &mut cases,
        "aac_edit_wrap_error__stereo_44100_lc_128k",
        base,
        "-q -s s -g 200",
    );
    push_case(
        &mut cases,
        "aac_apply_track_no_tags__stereo_44100_lc_128k",
        base,
        "-q -s s -r",
    );
    push_case(
        &mut cases,
        "aac_apply_track_with_tags__stereo_44100_lc_128k",
        base,
        "-q -r",
    );
    push_case(
        &mut cases,
        "aac_tag_write_direct__stereo_44100_lc_128k",
        base,
        "-q -g 5",
    );
    push_case(&mut cases, "aac_tag_read_o__tagged", tagged, "-q -s c -o");
    push_case(&mut cases, "aac_tag_delete__tagged", tagged, "-q -s d");
    push_case(&mut cases, "aac_undo__tagged", tagged, "-q -u");

    push_case(
        &mut cases,
        "aac_error_alac",
        "aac/alac_stereo_44100.m4a",
        "-q -s s -o",
    );
    push_case(
        &mut cases,
        "aac_error_multi_audio",
        "aac/multi_audio.m4a",
        "-q -s s -o",
    );
    push_case(
        &mut cases,
        "aac_error_not_mp4",
        "aac/not_mp4.bin",
        "-q -s s -o",
    );
    push_case(
        &mut cases,
        "aac_error_drm_m4p",
        "aac/drm_fake.m4p",
        "-q -s s -o",
    );
    cases
}

/// Captura los golden baselines de AAC/MP4 ejecutando el oráculo `binary` sobre
/// `tests/corpus/aac` (bajo `corpus_root`) y los escribe en `golden_dir`.
pub fn capture_aac_golden(
    binary: &Path,
    corpus_root: &Path,
    golden_dir: &Path,
) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    let binary = resolve_binary(binary)?;
    let cases = aac_golden_cases();
    fs::create_dir_all(golden_dir)
        .map_err(|e| format!("no se pudo crear {}: {e}", golden_dir.display()))?;
    let mut manifest_lines = Vec::with_capacity(cases.len());
    for (index, case) in cases.iter().enumerate() {
        let fixture_path = corpus_root.join(&case.fixture);
        let result = run_golden_case(&binary, &fixture_path, &case.args)
            .map_err(|e| format!("caso {}: {e}", case.case_id))?;
        let (stdout_file, stdout_sha256) = store_golden_output(
            golden_dir,
            "stdout",
            &case.case_id,
            "stdout",
            &result.stdout,
        )?;
        let (stderr_file, stderr_sha256) = store_golden_output(
            golden_dir,
            "stderr",
            &case.case_id,
            "stderr",
            &result.stderr,
        )?;
        manifest_lines.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            case.case_id,
            case.fixture,
            case.args,
            result.exit_code,
            result.input_sha256,
            result.output_sha256,
            result.output_len,
            stdout_file,
            stdout_sha256,
            stderr_file,
            stderr_sha256
        ));
        println!(
            "[{}/{}] {} -> exit {}",
            index + 1,
            cases.len(),
            case.case_id,
            result.exit_code
        );
    }
    let mut manifest = String::from(MANIFEST_HEADER);
    manifest.push('\n');
    for line in &manifest_lines {
        manifest.push_str(line);
        manifest.push('\n');
    }
    let manifest_path = golden_dir.join(MANIFEST_FILE);
    fs::write(&manifest_path, manifest)
        .map_err(|e| format!("no se pudo escribir {}: {e}", manifest_path.display()))?;

    let binary_bytes = fs::read(&binary)
        .map_err(|e| format!("no se pudo leer el binario {}: {e}", binary.display()))?;
    let binary_name = binary
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("aacgain");
    let environment = format!(
        "schema=1\nkind=aac\nlegacy_binary_file={binary_name}\nlegacy_binary_sha256={}\ncases={}\noracle=scripts/build_aac_oracle.sh\noutput_hash_note=sha256 con creation_time y modification_time de mvhd/tkhd/mdhd puestos a cero para .m4a/.mp4/.m4p\n",
        sha256_hex(&binary_bytes),
        cases.len()
    );
    fs::write(golden_dir.join("ENVIRONMENT.txt"), environment)
        .map_err(|e| format!("no se pudo escribir ENVIRONMENT.txt: {e}"))?;

    verify_golden(golden_dir)?;
    println!(
        "Golden AAC capturados: {} casos en {}",
        cases.len(),
        golden_dir.display()
    );
    Ok(())
}

/// Verifica la coherencia interna de los golden AAC de `golden_dir`.
pub fn verify_aac_golden(golden_dir: &Path) -> Result<(), String> {
    verify_golden(golden_dir)
}

/// Ejecuta `binary` sobre el corpus AAC y compara con los golden de `golden_dir`.
pub fn check_aac_golden(
    binary: &Path,
    corpus_root: &Path,
    golden_dir: &Path,
) -> Result<(), String> {
    check_golden(binary, corpus_root, golden_dir)
}

/// Verifica la coherencia interna de los golden baselines de `golden_dir`.
pub fn verify_golden(golden_dir: &Path) -> Result<(), String> {
    let rows = parse_manifest(golden_dir)?;
    if rows.is_empty() {
        return Err(format!(
            "el manifiesto de {} no contiene casos",
            golden_dir.display()
        ));
    }
    for row in &rows {
        if !is_valid_sha256(&row.input_sha256) {
            return Err(format!(
                "{}: input_sha256 inválido: {}",
                row.case_id, row.input_sha256
            ));
        }
        if !is_valid_sha256(&row.output_sha256) {
            return Err(format!(
                "{}: output_sha256 inválido: {}",
                row.case_id, row.output_sha256
            ));
        }
        validate_optional_output(
            golden_dir,
            &format!("{} stdout", row.case_id),
            &row.stdout_file,
            &row.stdout_sha256,
        )?;
        validate_optional_output(
            golden_dir,
            &format!("{} stderr", row.case_id),
            &row.stderr_file,
            &row.stderr_sha256,
        )?;
    }
    println!(
        "Golden baselines verificados: {} casos en {}",
        rows.len(),
        golden_dir.display()
    );
    Ok(())
}

/// Ejecuta el binario de la CLI sobre todo el manifiesto golden y compara
/// códigos de salida, hashes de archivo, stdout (con tolerancia tabular) y
/// stderr normalizado.
///
/// # Errors
/// Devuelve un resumen de los casos fallidos.
pub fn verify_cli_golden(
    binary: &Path,
    corpus_root: &Path,
    golden_dir: &Path,
) -> Result<(), String> {
    check_golden(binary, corpus_root, golden_dir)
}

/// Ejecuta `binary` sobre el corpus y compara los resultados con los golden
/// baselines almacenados en `golden_dir`.
pub fn check_golden(binary: &Path, corpus_root: &Path, golden_dir: &Path) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    let binary = resolve_binary(binary)?;
    verify_golden(golden_dir)?;
    let rows = parse_manifest(golden_dir)?;
    let mut failures = Vec::new();

    for row in &rows {
        let fixture_path = corpus_root.join(&row.fixture);
        let result = match run_golden_case(&binary, &fixture_path, &row.args) {
            Ok(result) => result,
            Err(err) => {
                println!("FAIL {}: {err}", row.case_id);
                failures.push(format!("{}: {err}", row.case_id));
                continue;
            }
        };
        let mut reasons = Vec::new();
        if result.input_sha256 != row.input_sha256 {
            reasons.push(format!(
                "fixture distinto (esperado {}, actual {})",
                row.input_sha256, result.input_sha256
            ));
        }
        if result.exit_code != row.exit_code {
            reasons.push(format!(
                "exit_code esperado {}, actual {}",
                row.exit_code, result.exit_code
            ));
        }
        if result.output_sha256 != row.output_sha256 {
            reasons.push(format!(
                "output_sha256 esperado {}, actual {}",
                row.output_sha256, result.output_sha256
            ));
        }
        if result.output_len != row.output_len {
            reasons.push(format!(
                "output_len esperado {}, actual {}",
                row.output_len, result.output_len
            ));
        }
        match compare_case_stdout(row, golden_dir, &result.stdout) {
            Ok(()) => {}
            Err(err) => reasons.push(err),
        }
        let expected_stderr = match read_optional_output(golden_dir, &row.stderr_file) {
            Ok(data) => data,
            Err(err) => {
                reasons.push(format!("stderr esperado: {err}"));
                Vec::new()
            }
        };
        if result.stderr != expected_stderr {
            reasons.push(format!(
                "stderr distinto ({})",
                first_text_diff(&expected_stderr, &result.stderr)
            ));
        }

        if reasons.is_empty() {
            println!("OK   {}", row.case_id);
        } else {
            let summary = reasons.join("; ");
            println!("FAIL {}: {summary}", row.case_id);
            failures.push(format!("{}: {summary}", row.case_id));
        }
    }

    if failures.is_empty() {
        println!(
            "Golden baselines comprobados: {} casos coinciden",
            rows.len()
        );
        Ok(())
    } else {
        Err(format!(
            "{} de {} casos golden fallaron",
            failures.len(),
            rows.len()
        ))
    }
}

const PHASE2_TOLERANCE: f64 = 0.01;

struct ExpectedAnalysisRow {
    gain_steps: i32,
    gain_db: f64,
    max_amplitude: f64,
    max_global_gain: u8,
    min_global_gain: u8,
}

fn parse_gain_args(args: &str) -> Result<(i32, bool), String> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let mut change = None;
    let mut wrap = false;
    let mut index = 0usize;
    while index < tokens.len() {
        match tokens[index] {
            "-g" => {
                index += 1;
                let value = tokens
                    .get(index)
                    .ok_or_else(|| "falta el valor de -g".to_string())?;
                change = Some(
                    value
                        .parse::<i32>()
                        .map_err(|e| format!("valor de -g inválido ({value}): {e}"))?,
                );
            }
            "-w" => wrap = true,
            _ => {}
        }
        index += 1;
    }
    Ok((
        change.ok_or_else(|| format!("los argumentos no contienen -g: {args}"))?,
        wrap,
    ))
}

fn parse_expected_analysis_row(line: &str) -> Result<ExpectedAnalysisRow, String> {
    let columns: Vec<&str> = line.split('\t').collect();
    if columns.len() != 6 {
        return Err(format!(
            "fila de análisis con {} columnas (se esperaban 6): {line:?}",
            columns.len()
        ));
    }
    Ok(ExpectedAnalysisRow {
        gain_steps: columns[1]
            .parse()
            .map_err(|e| format!("MP3 gain inválido ({:?}): {e}", columns[1]))?,
        gain_db: columns[2]
            .parse()
            .map_err(|e| format!("dB gain inválido ({:?}): {e}", columns[2]))?,
        max_amplitude: columns[3]
            .parse()
            .map_err(|e| format!("Max Amplitude inválido ({:?}): {e}", columns[3]))?,
        max_global_gain: columns[4]
            .parse()
            .map_err(|e| format!("Max global_gain inválido ({:?}): {e}", columns[4]))?,
        min_global_gain: columns[5]
            .parse()
            .map_err(|e| format!("Min global_gain inválido ({:?}): {e}", columns[5]))?,
    })
}

fn compare_analysis_values(
    label: &str,
    expected: &ExpectedAnalysisRow,
    gain_steps: i32,
    gain_db: f64,
    max_amplitude: f64,
    max_global_gain: u8,
    min_global_gain: u8,
) -> Vec<String> {
    let mut reasons = Vec::new();
    if gain_steps != expected.gain_steps {
        reasons.push(format!(
            "{label} MP3 gain esperado {}, actual {gain_steps}",
            expected.gain_steps
        ));
    }
    if (gain_db - expected.gain_db).abs() > PHASE2_TOLERANCE {
        reasons.push(format!(
            "{label} dB gain esperado {}, actual {gain_db}",
            expected.gain_db
        ));
    }
    if (max_amplitude - expected.max_amplitude).abs() > PHASE2_TOLERANCE {
        reasons.push(format!(
            "{label} Max Amplitude esperado {}, actual {max_amplitude}",
            expected.max_amplitude
        ));
    }
    if max_global_gain != expected.max_global_gain {
        reasons.push(format!(
            "{label} Max global_gain esperado {}, actual {max_global_gain}",
            expected.max_global_gain
        ));
    }
    if min_global_gain != expected.min_global_gain {
        reasons.push(format!(
            "{label} Min global_gain esperado {}, actual {min_global_gain}",
            expected.min_global_gain
        ));
    }
    reasons
}

fn verify_phase2_case(
    row: &GoldenRow,
    corpus_root: &Path,
    golden_dir: &Path,
) -> Result<(), String> {
    let fixture_path = corpus_root.join(&row.fixture);
    let is_edit = row.case_id.starts_with("edit_") || row.case_id.starts_with("real_edit_plus3__");
    let is_error = row.case_id.starts_with("error_");
    let is_analysis = row.case_id.starts_with("real_analyze_o__");
    let is_peak = row.case_id.starts_with("real_peak_x_o__");

    if is_edit || is_error {
        let work = TempWorkDir::new()?;
        let input_path = work.path().join("input.mp3");
        let original = fs::read(&fixture_path)
            .map_err(|e| format!("no se pudo leer {}: {e}", fixture_path.display()))?;
        fs::write(&input_path, &original)
            .map_err(|e| format!("no se pudo preparar {}: {e}", input_path.display()))?;
        if is_error {
            let result = mp3gain_mp3::apply_gain_file(
                &input_path,
                mp3gain_core::GainChange::uniform(5),
                mp3gain_core::EditOptions::default(),
            );
            if result.is_ok() {
                return Err("se esperaba un error de edición".to_string());
            }
            let after = fs::read(&input_path).map_err(|e| {
                format!(
                    "no se pudo leer {} tras el error: {e}",
                    input_path.display()
                )
            })?;
            if after != original {
                return Err("el archivo de entrada cambió tras un error".to_string());
            }
            if row.exit_code == 0 {
                return Err("el golden de error tiene exit_code 0".to_string());
            }
            return Ok(());
        }
        let (change, wrap) = parse_gain_args(&row.args)?;
        mp3gain_mp3::apply_gain_file(
            &input_path,
            mp3gain_core::GainChange::uniform(change),
            mp3gain_core::EditOptions {
                wrap,
                preserve_timestamps: false,
            },
        )
        .map_err(|e| format!("fallo de edición: {e}"))?;
        let output = fs::read(&input_path)
            .map_err(|e| format!("no se pudo leer {} tras editar: {e}", input_path.display()))?;
        let output_sha = sha256_hex(&output);
        if output_sha != row.output_sha256 {
            return Err(format!(
                "output_sha256 esperado {}, actual {output_sha}",
                row.output_sha256
            ));
        }
        if output.len() as u64 != row.output_len {
            return Err(format!(
                "output_len esperado {}, actual {}",
                row.output_len,
                output.len()
            ));
        }
        return Ok(());
    }

    if is_analysis || is_peak {
        let expected_bytes = read_optional_output(golden_dir, &row.stdout_file)?;
        let text = String::from_utf8_lossy(&expected_bytes).replace("\r\n", "\n");
        let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
        if lines.len() < 3 {
            return Err(format!(
                "stdout golden con {} líneas (se esperaban al menos 3)",
                lines.len()
            ));
        }
        let file_expected = parse_expected_analysis_row(lines[1])?;
        let album_expected = parse_expected_analysis_row(lines[2])?;
        let mut analyzer = mp3gain_mp3::AlbumAnalyzer::new();
        let options = mp3gain_core::AnalysisOptions {
            max_amplitude_only: is_peak,
        };
        let track = analyzer
            .analyze_track_file(&fixture_path, options)
            .map_err(|e| format!("fallo de análisis de pista: {e}"))?;
        let album = analyzer
            .album_analysis(is_peak)
            .map_err(|e| format!("fallo de análisis de álbum: {e}"))?;
        let mut reasons = compare_analysis_values(
            "pista",
            &file_expected,
            track.gain_steps,
            track.gain_db,
            track.max_amplitude,
            track.max_global_gain,
            track.min_global_gain,
        );
        reasons.extend(compare_analysis_values(
            "álbum",
            &album_expected,
            album.gain_steps,
            album.gain_db,
            album.max_peak * 32_768.0,
            album.max_global_gain,
            album.min_global_gain,
        ));
        if !reasons.is_empty() {
            return Err(reasons.join("; "));
        }
        return Ok(());
    }

    Err("caso no clasificado para Fase 2".to_string())
}

/// Verifica los casos golden de la Fase 2 (edición, errores, análisis y peak)
/// ejecutando directamente las librerías del workspace.
pub fn verify_phase2_golden(corpus_root: &Path, golden_dir: &Path) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    verify_golden(golden_dir)?;
    let rows = parse_manifest(golden_dir)?;
    let mut failures = Vec::new();
    let mut tested = 0usize;
    for row in &rows {
        let is_phase2 = row.case_id.starts_with("edit_")
            || row.case_id.starts_with("real_edit_plus3__")
            || row.case_id.starts_with("error_")
            || row.case_id.starts_with("real_analyze_o__")
            || row.case_id.starts_with("real_peak_x_o__");
        if !is_phase2 {
            continue;
        }
        tested += 1;
        match verify_phase2_case(row, corpus_root, golden_dir) {
            Ok(()) => println!("OK   {}", row.case_id),
            Err(reason) => {
                println!("FAIL {}: {reason}", row.case_id);
                failures.push(format!("{}: {reason}", row.case_id));
            }
        }
    }
    if failures.is_empty() {
        println!("Golden Fase 2 verificados: {tested} casos coinciden");
        Ok(())
    } else {
        Err(format!(
            "{} de {tested} casos golden de Fase 2 fallaron",
            failures.len()
        ))
    }
}

// ---------------------------------------------------------------------------
// Golden R128 (EBU R128 / ReplayGain 2.0)
// ---------------------------------------------------------------------------

const R128_MANIFEST_HEADER: &str = "case_id\tkind\tfixtures\ttrack_lufs\ttrack_lra\ttrack_true_peak_db\tmin_gain\tmax_gain\talbum_lufs\talbum_lra\talbum_true_peak_db\talbum_min_gain\talbum_max_gain";
const R128_LOUDNESS_TOLERANCE_LU: f64 = 0.1;
const R128_TRUE_PEAK_TOLERANCE_DB: f64 = 0.2;
const R128_LRA_TOLERANCE_LU: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum R128CaseKind {
    Track,
    Album,
    Peak,
}

#[derive(Debug, Clone)]
struct R128GoldenRow {
    case_id: String,
    kind: R128CaseKind,
    fixtures: Vec<String>,
    track_lufs: Option<f64>,
    track_lra: Option<f64>,
    track_true_peak_db: Option<f64>,
    track_min_gain: Option<u8>,
    track_max_gain: Option<u8>,
    album_lufs: Option<f64>,
    album_lra: Option<f64>,
    album_true_peak_db: Option<f64>,
    album_min_gain: Option<u8>,
    album_max_gain: Option<u8>,
}

fn parse_r128_f64(value: &str, case_id: &str, field: &str) -> Result<Option<f64>, String> {
    if value == "-" {
        return Ok(None);
    }
    let parsed = value
        .parse::<f64>()
        .map_err(|_| format!("{case_id}: {field} inválido: {value}"))?;
    if !parsed.is_finite() {
        return Err(format!("{case_id}: {field} no es finito: {value}"));
    }
    Ok(Some(parsed))
}

fn parse_r128_u8(value: &str, case_id: &str, field: &str) -> Result<Option<u8>, String> {
    if value == "-" {
        return Ok(None);
    }
    value
        .parse::<u8>()
        .map(Some)
        .map_err(|_| format!("{case_id}: {field} inválido: {value}"))
}

fn parse_r128_manifest(golden_dir: &Path) -> Result<Vec<R128GoldenRow>, String> {
    let path = golden_dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("no se pudo leer {}: {error}", path.display()))?;
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| format!("{} está vacío", path.display()))?;
    if header.trim_end_matches('\r') != R128_MANIFEST_HEADER {
        return Err(format!("cabecera inesperada en {}", path.display()));
    }
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for (line_number, raw) in lines.enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let label = format!("línea {}", line_number + 2);
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 13 {
            return Err(format!(
                "{label}: se esperaban 13 columnas y hay {}",
                cols.len()
            ));
        }
        let case_id = cols[0].trim().to_string();
        if case_id.is_empty() {
            return Err(format!("{label}: case_id vacío"));
        }
        if !seen.insert(case_id.clone()) {
            return Err(format!("{label}: case_id duplicado {case_id}"));
        }
        let kind = match cols[1].trim() {
            "track" => R128CaseKind::Track,
            "album" => R128CaseKind::Album,
            "peak" => R128CaseKind::Peak,
            other => return Err(format!("{case_id}: kind desconocido {other}")),
        };
        let fixtures: Vec<String> = cols[2]
            .split(',')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect();
        if fixtures.is_empty() {
            return Err(format!("{case_id}: sin fixtures"));
        }
        if kind != R128CaseKind::Album && fixtures.len() != 1 {
            return Err(format!(
                "{case_id}: el tipo {kind:?} requiere exactamente un fixture"
            ));
        }
        let row = R128GoldenRow {
            case_id: case_id.clone(),
            kind,
            fixtures,
            track_lufs: parse_r128_f64(cols[3], &case_id, "track_lufs")?,
            track_lra: parse_r128_f64(cols[4], &case_id, "track_lra")?,
            track_true_peak_db: parse_r128_f64(cols[5], &case_id, "track_true_peak_db")?,
            track_min_gain: parse_r128_u8(cols[6], &case_id, "min_gain")?,
            track_max_gain: parse_r128_u8(cols[7], &case_id, "max_gain")?,
            album_lufs: parse_r128_f64(cols[8], &case_id, "album_lufs")?,
            album_lra: parse_r128_f64(cols[9], &case_id, "album_lra")?,
            album_true_peak_db: parse_r128_f64(cols[10], &case_id, "album_true_peak_db")?,
            album_min_gain: parse_r128_u8(cols[11], &case_id, "album_min_gain")?,
            album_max_gain: parse_r128_u8(cols[12], &case_id, "album_max_gain")?,
        };
        let has_track = row.track_lufs.is_some()
            || row.track_true_peak_db.is_some()
            || row.track_min_gain.is_some()
            || row.track_max_gain.is_some()
            || row.track_lra.is_some();
        let has_album = row.album_lufs.is_some()
            || row.album_true_peak_db.is_some()
            || row.album_min_gain.is_some()
            || row.album_max_gain.is_some()
            || row.album_lra.is_some();
        match row.kind {
            R128CaseKind::Track | R128CaseKind::Peak => {
                if row.track_lufs.is_none()
                    || row.track_true_peak_db.is_none()
                    || row.track_min_gain.is_none()
                    || row.track_max_gain.is_none()
                {
                    return Err(format!("{}: faltan campos de pista", row.case_id));
                }
                if has_album {
                    return Err(format!(
                        "{}: un caso de pista no debe definir campos de álbum",
                        row.case_id
                    ));
                }
            }
            R128CaseKind::Album => {
                if row.album_lufs.is_none()
                    || row.album_true_peak_db.is_none()
                    || row.album_min_gain.is_none()
                    || row.album_max_gain.is_none()
                {
                    return Err(format!("{}: faltan campos de álbum", row.case_id));
                }
                if has_track {
                    return Err(format!(
                        "{}: un caso de álbum no debe definir campos de pista",
                        row.case_id
                    ));
                }
            }
        }
        if let (Some(min), Some(max)) = (row.track_min_gain, row.track_max_gain) {
            if min > max {
                return Err(format!("{}: min_gain > max_gain", row.case_id));
            }
        }
        if let (Some(min), Some(max)) = (row.album_min_gain, row.album_max_gain) {
            if min > max {
                return Err(format!("{}: album_min_gain > album_max_gain", row.case_id));
            }
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(format!(
            "el manifiesto R128 de {} no contiene casos",
            golden_dir.display()
        ));
    }
    Ok(rows)
}

fn check_r128_f64(
    expected: Option<f64>,
    actual: Option<f64>,
    tolerance: f64,
    label: &str,
    failures: &mut Vec<String>,
) {
    let Some(expected) = expected else {
        return;
    };
    match actual {
        Some(actual) if actual.is_finite() && (actual - expected).abs() <= tolerance => {}
        Some(actual) => failures.push(format!(
            "{label}: esperado {expected:.3} (±{tolerance}), actual {actual:.3}"
        )),
        None => failures.push(format!("{label}: esperado {expected:.3}, actual ausente")),
    }
}

fn check_r128_u8(
    expected: Option<u8>,
    actual: Option<i64>,
    label: &str,
    failures: &mut Vec<String>,
) {
    if let Some(expected) = expected {
        if actual != Some(i64::from(expected)) {
            failures.push(format!("{label}: esperado {expected}, actual {actual:?}"));
        }
    }
}

fn r128_engine_failures(row: &R128GoldenRow, corpus_root: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    let paths: Vec<PathBuf> = row
        .fixtures
        .iter()
        .map(|fixture| corpus_root.join(fixture))
        .collect();
    let request = AnalysisRequest {
        paths,
        album_mode: row.kind == R128CaseKind::Album,
        peak_only: row.kind == R128CaseKind::Peak,
        jobs: 1,
        parse_options: ParseOptions::default(),
        target_volume: TargetVolume::default(),
        analysis_mode: AnalysisMode::EbuR128,
        target_loudness: TargetLoudness::default(),
    };
    let batch =
        analyze_paths_with_formats(&request, &BatchControl::new(), &FormatRegistry::mp3_only());
    match row.kind {
        R128CaseKind::Track | R128CaseKind::Peak => {
            match batch.tracks.first().and_then(|result| result.as_ref().ok()) {
                Some(track) => {
                    let metrics = track.loudness;
                    check_r128_f64(
                        row.track_lufs,
                        metrics.and_then(|metrics| metrics.integrated_lufs),
                        R128_LOUDNESS_TOLERANCE_LU,
                        "track_lufs",
                        &mut failures,
                    );
                    check_r128_f64(
                        row.track_lra,
                        metrics.and_then(|metrics| metrics.loudness_range_lu),
                        R128_LRA_TOLERANCE_LU,
                        "track_lra",
                        &mut failures,
                    );
                    check_r128_f64(
                        row.track_true_peak_db,
                        metrics.and_then(|metrics| metrics.true_peak_db),
                        R128_TRUE_PEAK_TOLERANCE_DB,
                        "track_true_peak_db",
                        &mut failures,
                    );
                    check_r128_u8(
                        row.track_min_gain,
                        Some(i64::from(track.min_global_gain)),
                        "min_gain",
                        &mut failures,
                    );
                    check_r128_u8(
                        row.track_max_gain,
                        Some(i64::from(track.max_global_gain)),
                        "max_gain",
                        &mut failures,
                    );
                }
                None => failures.push("sin resultado de pista".to_string()),
            }
        }
        R128CaseKind::Album => match batch.album {
            Some(album) => {
                let metrics = album.loudness;
                check_r128_f64(
                    row.album_lufs,
                    metrics.and_then(|metrics| metrics.integrated_lufs),
                    R128_LOUDNESS_TOLERANCE_LU,
                    "album_lufs",
                    &mut failures,
                );
                check_r128_f64(
                    row.album_lra,
                    metrics.and_then(|metrics| metrics.loudness_range_lu),
                    R128_LRA_TOLERANCE_LU,
                    "album_lra",
                    &mut failures,
                );
                check_r128_f64(
                    row.album_true_peak_db,
                    metrics.and_then(|metrics| metrics.true_peak_db),
                    R128_TRUE_PEAK_TOLERANCE_DB,
                    "album_true_peak_db",
                    &mut failures,
                );
                check_r128_u8(
                    row.album_min_gain,
                    Some(i64::from(album.min_global_gain)),
                    "album_min_gain",
                    &mut failures,
                );
                check_r128_u8(
                    row.album_max_gain,
                    Some(i64::from(album.max_global_gain)),
                    "album_max_gain",
                    &mut failures,
                );
            }
            None => failures.push("sin resultado de álbum".to_string()),
        },
    }
    failures
}

fn json_f64_field(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn json_i64_field(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn r128_cli_failures(row: &R128GoldenRow, json: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    match row.kind {
        R128CaseKind::Track | R128CaseKind::Peak => {
            let Some(file) = json
                .get("files")
                .and_then(Value::as_array)
                .and_then(|files| files.first())
            else {
                return vec!["JSON sin files[0]".to_string()];
            };
            if file.get("status").and_then(Value::as_str) != Some("ok") {
                failures.push(format!("estado inesperado: {:?}", file.get("status")));
            }
            check_r128_f64(
                row.track_lufs,
                json_f64_field(file, "loudness_lufs"),
                R128_LOUDNESS_TOLERANCE_LU,
                "track_lufs",
                &mut failures,
            );
            check_r128_f64(
                row.track_lra,
                json_f64_field(file, "loudness_range_lu"),
                R128_LRA_TOLERANCE_LU,
                "track_lra",
                &mut failures,
            );
            check_r128_f64(
                row.track_true_peak_db,
                json_f64_field(file, "true_peak_db"),
                R128_TRUE_PEAK_TOLERANCE_DB,
                "track_true_peak_db",
                &mut failures,
            );
            check_r128_u8(
                row.track_min_gain,
                json_i64_field(file, "min_gain"),
                "min_gain",
                &mut failures,
            );
            check_r128_u8(
                row.track_max_gain,
                json_i64_field(file, "max_gain"),
                "max_gain",
                &mut failures,
            );
        }
        R128CaseKind::Album => {
            let Some(album) = json.get("album").filter(|value| !value.is_null()) else {
                return vec!["JSON sin album".to_string()];
            };
            check_r128_f64(
                row.album_lufs,
                json_f64_field(album, "loudness_lufs"),
                R128_LOUDNESS_TOLERANCE_LU,
                "album_lufs",
                &mut failures,
            );
            check_r128_f64(
                row.album_lra,
                json_f64_field(album, "loudness_range_lu"),
                R128_LRA_TOLERANCE_LU,
                "album_lra",
                &mut failures,
            );
            check_r128_f64(
                row.album_true_peak_db,
                json_f64_field(album, "true_peak_db"),
                R128_TRUE_PEAK_TOLERANCE_DB,
                "album_true_peak_db",
                &mut failures,
            );
            check_r128_u8(
                row.album_min_gain,
                json_i64_field(album, "min_gain"),
                "album_min_gain",
                &mut failures,
            );
            check_r128_u8(
                row.album_max_gain,
                json_i64_field(album, "max_gain"),
                "album_max_gain",
                &mut failures,
            );
            match json.get("files").and_then(Value::as_array) {
                Some(files) if files.len() == row.fixtures.len() => {
                    for (index, file) in files.iter().enumerate() {
                        if file.get("status").and_then(Value::as_str) != Some("ok") {
                            failures.push(format!(
                                "archivo {} con estado {:?}",
                                index + 1,
                                file.get("status")
                            ));
                        }
                    }
                }
                Some(files) => failures.push(format!(
                    "se esperaban {} archivos y hay {}",
                    row.fixtures.len(),
                    files.len()
                )),
                None => failures.push("JSON sin files".to_string()),
            }
        }
    }
    failures
}

/// Verifica el manifiesto R128 y los casos MP3 con las librerías del workspace.
///
/// Los casos con fixtures AAC o álbumes mixtos se omiten con aviso porque el
/// harness es LGPL y no enlaza `mp3gain-aac`; para verificarlos se usa
/// [`check_r128_golden()`] con el binario de la CLI.
///
/// # Errors
/// Devuelve un resumen de manifiesto inválido o casos que no cumplen tolerancias.
pub fn verify_r128_golden(corpus_root: &Path, golden_dir: &Path) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    let rows = parse_r128_manifest(golden_dir)?;
    let mut failures = Vec::new();
    let mut checked = 0usize;
    let mut skipped = 0usize;
    for row in &rows {
        let missing: Vec<&str> = row
            .fixtures
            .iter()
            .filter(|fixture| !corpus_root.join(fixture).is_file())
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            failures.push(format!(
                "{}: faltan fixtures: {}",
                row.case_id,
                missing.join(", ")
            ));
            continue;
        }
        let all_mp3 = row
            .fixtures
            .iter()
            .all(|fixture| fixture.to_ascii_lowercase().ends_with(".mp3"));
        if !all_mp3 {
            println!(
                "SKIP {} (fixtures no MP3; usar check-r128-golden con la CLI)",
                row.case_id
            );
            skipped += 1;
            continue;
        }
        checked += 1;
        let row_failures = r128_engine_failures(row, corpus_root);
        if row_failures.is_empty() {
            println!("OK   {}", row.case_id);
        } else {
            for failure in &row_failures {
                println!("FAIL {}: {failure}", row.case_id);
            }
            failures.extend(
                row_failures
                    .into_iter()
                    .map(|failure| format!("{}: {failure}", row.case_id)),
            );
        }
    }
    if failures.is_empty() {
        println!("Golden R128 (motor) verificados: {checked} casos, {skipped} omitidos");
        Ok(())
    } else {
        Err(format!("{} fallos en golden R128", failures.len()))
    }
}

/// Ejecuta la CLI moderna en modo R128 sobre todo el manifiesto y compara
/// loudness (±0,1 LU), true peak (±0,2 dBTP), LRA (±1,0 LU) y min/max exactos.
///
/// # Errors
/// Devuelve un resumen de los casos fallidos.
pub fn check_r128_golden(
    binary: &Path,
    corpus_root: &Path,
    golden_dir: &Path,
) -> Result<(), String> {
    if !corpus_root.is_dir() {
        return Err(format!(
            "el corpus no es un directorio: {}",
            corpus_root.display()
        ));
    }
    let binary = resolve_binary(binary)?;
    let rows = parse_r128_manifest(golden_dir)?;
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for row in &rows {
        let fixture_paths: Vec<PathBuf> = row
            .fixtures
            .iter()
            .map(|fixture| corpus_root.join(fixture))
            .collect();
        if let Some(missing) = fixture_paths.iter().find(|path| !path.is_file()) {
            failures.push(format!(
                "{}: falta fixture {}",
                row.case_id,
                missing.display()
            ));
            continue;
        }
        let mut args: Vec<String> = vec![
            "analyze".to_string(),
            "--analysis-mode=r128".to_string(),
            "--json".to_string(),
        ];
        match row.kind {
            R128CaseKind::Track => args.push("--track".to_string()),
            R128CaseKind::Album => args.push("--album".to_string()),
            R128CaseKind::Peak => {
                args.push("--track".to_string());
                args.push("--peak".to_string());
            }
        }
        args.extend(
            fixture_paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
        let output = Command::new(&binary)
            .args(&args)
            .output()
            .map_err(|error| format!("no se pudo ejecutar {}: {error}", binary.display()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            println!(
                "FAIL {}: la CLI terminó con {}: {}",
                row.case_id,
                output.status,
                stderr.trim()
            );
            failures.push(format!("{}: la CLI falló", row.case_id));
            continue;
        }
        let json: Value = match serde_json::from_slice(&output.stdout) {
            Ok(json) => json,
            Err(error) => {
                println!("FAIL {}: JSON inválido: {error}", row.case_id);
                failures.push(format!("{}: JSON inválido", row.case_id));
                continue;
            }
        };
        let row_failures = r128_cli_failures(row, &json);
        checked += 1;
        if row_failures.is_empty() {
            println!("OK   {}", row.case_id);
        } else {
            for failure in &row_failures {
                println!("FAIL {}: {failure}", row.case_id);
            }
            failures.extend(
                row_failures
                    .into_iter()
                    .map(|failure| format!("{}: {failure}", row.case_id)),
            );
        }
    }
    if failures.is_empty() {
        println!("Golden R128 (CLI) verificados: {checked} casos");
        Ok(())
    } else {
        Err(format!("{} fallos en golden R128 CLI", failures.len()))
    }
}

// ---------------------------------------------------------------------------
// Interfaz de línea de comandos
// ---------------------------------------------------------------------------

fn print_usage() {
    println!(
        "Uso:\n  mp3gain-harness generate <directorio_salida>\n  mp3gain-harness verify-corpus <directorio_corpus>\n  mp3gain-harness generate-wav <directorio_salida>\n  mp3gain-harness inspect <archivo.mp3>\n  mp3gain-harness compare <archivo_a> <archivo_b> [--gain-only]\n  mp3gain-harness capture-golden <binario> <corpus_root> <golden_dir>\n  mp3gain-harness verify-golden <golden_dir>\n  mp3gain-harness check-golden <binario> <corpus_root> <golden_dir>\n  mp3gain-harness capture-aac-golden <binario> <corpus_root> <golden_dir>\n  mp3gain-harness verify-aac-golden <golden_dir>\n  mp3gain-harness check-aac-golden <binario> <corpus_root> <golden_dir>\n  mp3gain-harness verify-phase2-golden <corpus_root> <golden_dir>\n  mp3gain-harness verify-phase3-golden <binario_cli> <corpus_root> <golden_dir>\n  mp3gain-harness verify-r128-golden <corpus_root> <golden_dir>\n  mp3gain-harness check-r128-golden <binario_cli> <corpus_root> <golden_dir>\n  mp3gain-harness check-locales [locales_dir]\n  mp3gain-harness migrate-legacy-lang <entrada_ini_o_directorio> <directorio_borradores>\n  mp3gain-harness check-manual-links [manual_dir]\n  mp3gain-harness help"
    );
}

/// Ejecuta el harness con los argumentos indicados (sin incluir el nombre del
/// programa) y devuelve un error legible si la operación falla.
pub fn run_with_args(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first() else {
        print_usage();
        return Err("falta el subcomando".to_string());
    };
    match command.as_str() {
        "generate" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness generate <directorio_salida>".to_string())
            } else {
                generate_corpus(Path::new(&args[1]))
            }
        }
        "verify-corpus" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness verify-corpus <directorio_corpus>".to_string())
            } else {
                verify_corpus(Path::new(&args[1]))
            }
        }
        "generate-wav" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness generate-wav <directorio_salida>".to_string())
            } else {
                generate_wav_fixtures(Path::new(&args[1]))
            }
        }
        "inspect" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness inspect <archivo.mp3>".to_string())
            } else {
                inspect_file(Path::new(&args[1]))
            }
        }
        "compare" => {
            if args.len() < 3 {
                Err(
                    "uso: mp3gain-harness compare <archivo_a> <archivo_b> [--gain-only]"
                        .to_string(),
                )
            } else {
                let gain_only = args[3..].iter().any(|arg| arg == "--gain-only");
                compare_paths(Path::new(&args[1]), Path::new(&args[2]), gain_only)
            }
        }
        "capture-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness capture-golden <binario> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                capture_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "verify-golden" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness verify-golden <golden_dir>".to_string())
            } else {
                verify_golden(Path::new(&args[1]))
            }
        }
        "check-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness check-golden <binario> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                check_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "capture-aac-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness capture-aac-golden <binario> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                capture_aac_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "verify-aac-golden" => {
            if args.len() != 2 {
                Err("uso: mp3gain-harness verify-aac-golden <golden_dir>".to_string())
            } else {
                verify_aac_golden(Path::new(&args[1]))
            }
        }
        "check-aac-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness check-aac-golden <binario> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                check_aac_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "verify-phase2-golden" => {
            if args.len() != 3 {
                Err(
                    "uso: mp3gain-harness verify-phase2-golden <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                verify_phase2_golden(Path::new(&args[1]), Path::new(&args[2]))
            }
        }
        "verify-phase3-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness verify-phase3-golden <binario_cli> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                verify_cli_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "verify-r128-golden" => {
            if args.len() != 3 {
                Err(
                    "uso: mp3gain-harness verify-r128-golden <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                verify_r128_golden(Path::new(&args[1]), Path::new(&args[2]))
            }
        }
        "check-r128-golden" => {
            if args.len() != 4 {
                Err(
                    "uso: mp3gain-harness check-r128-golden <binario_cli> <corpus_root> <golden_dir>"
                        .to_string(),
                )
            } else {
                check_r128_golden(
                    Path::new(&args[1]),
                    Path::new(&args[2]),
                    Path::new(&args[3]),
                )
            }
        }
        "check-locales" => {
            let dir = match args.len() {
                1 => PathBuf::from("locales"),
                2 => PathBuf::from(&args[1]),
                _ => {
                    return Err("uso: mp3gain-harness check-locales [locales_dir]".to_string());
                }
            };
            check_locales(&dir)
        }
        "migrate-legacy-lang" => {
            if args.len() != 3 {
                Err(
                    "uso: mp3gain-harness migrate-legacy-lang <entrada_ini_o_directorio> <directorio_borradores>"
                        .to_string(),
                )
            } else {
                migrate_legacy_lang(Path::new(&args[1]), Path::new(&args[2]))
            }
        }
        "check-manual-links" => {
            let dir = match args.len() {
                1 => PathBuf::from("docs/manual"),
                2 => PathBuf::from(&args[1]),
                _ => {
                    return Err("uso: mp3gain-harness check-manual-links [manual_dir]".to_string());
                }
            };
            check_manual_links(&dir)
        }
        "help" | "--help" | "-h" => {
            print_usage();
            Ok(())
        }
        other => Err(format!("subcomando desconocido: {other}")),
    }
}

/// Punto de entrada del binario: interpreta `std::env::args` y traduce el
/// resultado a un `ExitCode`.
pub fn run_cli() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return ExitCode::from(2);
    }
    match run_with_args(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_are_deterministic_and_have_expected_count() {
        let first = build_fixtures().expect("fixtures");
        let second = build_fixtures().expect("fixtures");
        assert_eq!(first.len(), 20);
        assert_eq!(first.len(), second.len());
        for (left, right) in first.iter().zip(second.iter()) {
            assert_eq!(left.name, right.name);
            assert_eq!(left.data, right.data);
        }
    }

    #[test]
    fn parses_base_fixture_frames_and_gains() {
        let fixtures = build_fixtures().expect("fixtures");
        let base = fixtures
            .iter()
            .find(|fixture| fixture.name == "cbr_128_stereo_44100.mp3")
            .expect("base fixture");
        let layout = parse_layout(&base.data).expect("layout");
        assert_eq!(layout.frames.len(), 120);
        assert_eq!(layout.frames[0].gains, vec![110, 110, 110, 110]);
        assert_eq!(layout.frames[0].header.version_name(), "MPEG1");
    }

    #[test]
    fn wav_header_is_valid() {
        let wav = build_wav(44100, 2, 1, Waveform::Sine(440.0)).expect("wav");
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 44100 * 2 * 2);
    }

    #[test]
    fn slugify_normalizes_names() {
        assert_eq!(slugify("A B.mp3"), "a_b_mp3");
        assert_eq!(
            slugify("mpeg1_44100_stereo_cbr_128"),
            "mpeg1_44100_stereo_cbr_128"
        );
    }

    #[test]
    fn tabular_tolerance_allows_small_float_differences() {
        let expected = b"File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\n<FILE>\t-6\t-8.340000\t16722.539062\t210\t132\n";
        let within = b"File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\n<FILE>\t-6\t-8.335000\t16722.540000\t210\t132\n";
        compare_tabular_output(expected, within).expect("dentro de tolerancia");
        let outside = b"File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\n<FILE>\t-6\t-8.360000\t16722.539062\t210\t132\n";
        assert!(compare_tabular_output(expected, outside).is_err());
    }

    #[test]
    fn tabular_comparison_rejects_integer_differences() {
        let expected = b"File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\n<FILE>\t-6\t-8.340000\t16722.539062\t210\t132\n";
        let changed = b"File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\n<FILE>\t-5\t-8.340000\t16722.539062\t210\t132\n";
        assert!(compare_tabular_output(expected, changed).is_err());
    }

    #[test]
    fn r128_golden_manifest_is_valid_and_matches_engine() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let golden = root.join("tests/golden-r128");
        let corpus = root.join("tests/corpus");
        let rows = parse_r128_manifest(&golden).expect("manifiesto R128");
        assert_eq!(rows.len(), 14);
        assert_eq!(
            rows.iter()
                .filter(|row| row.kind == R128CaseKind::Track)
                .count(),
            10
        );
        assert_eq!(
            rows.iter()
                .filter(|row| row.kind == R128CaseKind::Album)
                .count(),
            2
        );
        assert_eq!(
            rows.iter()
                .filter(|row| row.kind == R128CaseKind::Peak)
                .count(),
            2
        );
        verify_r128_golden(&corpus, &golden).expect("golden R128 del motor");
    }
}
