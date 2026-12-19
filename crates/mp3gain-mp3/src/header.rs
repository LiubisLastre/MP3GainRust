//! Cabeceras de frame MPEG Layer III y operaciones sobre `global_gain` y CRC.

use mp3gain_core::{ChannelMode, Error, MpegVersion, Result};

/// Tabla de bitrates en kbps por versión MPEG e índice de bitrate.
const BITRATES_KBPS: [[u32; 16]; 4] = [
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

/// Tabla de frecuencias de muestreo (Hz) por versión MPEG e índice de frecuencia.
const SAMPLE_RATES: [[u32; 4]; 4] = [
    [11_025, 12_000, 8_000, 0],
    [0; 4],
    [22_050, 24_000, 16_000, 0],
    [44_100, 48_000, 32_000, 0],
];

/// Polinomio CRC-16 usado por el legado.
const CRC16_POLYNOMIAL: u32 = 0x8005;

/// Resultado de intentar interpretar cuatro bytes como cabecera MPEG.
#[derive(Debug, Clone, Copy)]
pub(crate) enum HeaderCandidate {
    Valid(FrameHeader),
    NotSync,
    FreeFormat,
    UnsupportedLayer(u8),
}

/// Cabecera de un frame MPEG Layer III.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    /// Versión MPEG.
    pub version: MpegVersion,
    /// `true` si hay campo CRC de 16 bits tras la cabecera.
    pub crc_present: bool,
    /// Bitrate en kbps.
    pub bitrate_kbps: u32,
    /// Frecuencia de muestreo en Hz.
    pub sample_rate: u32,
    /// `true` si el frame tiene byte de padding.
    pub padding: bool,
    /// Modo de canal.
    pub channel_mode: ChannelMode,
    /// Longitud total del frame en bytes.
    pub frame_len: usize,
}

/// Campo `global_gain` dentro de la side info de un frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GainField {
    /// Posición en bits dentro de la side info (sin contar cabecera ni CRC).
    pub bit_pos: usize,
    /// Canal al que aplica (`0` izquierdo/mono, `1` derecho).
    pub channel: usize,
}

/// Valores de `global_gain` leídos de un frame y su número de campos.
pub type GainValues = ([u8; 4], usize);

impl FrameHeader {
    /// Interpreta una cabecera MPEG Layer III.
    ///
    /// # Errors
    /// Devuelve [`Error::UnsupportedLayer`] para Layer I/II,
    /// [`Error::FreeFormatNotSupported`] para bitrate libre y
    /// [`Error::InvalidInput`] si los bytes no forman una cabecera válida.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        match parse_candidate(bytes) {
            HeaderCandidate::Valid(header) => Ok(header),
            HeaderCandidate::NotSync => {
                Err(Error::InvalidInput("cabecera MPEG inválida".to_string()))
            }
            HeaderCandidate::FreeFormat => Err(Error::FreeFormatNotSupported),
            HeaderCandidate::UnsupportedLayer(layer) => Err(Error::UnsupportedLayer(layer)),
        }
    }

    /// Número de canales del frame.
    #[must_use]
    pub const fn channels(&self) -> u8 {
        self.channel_mode.channels()
    }

    /// Número de muestras por canal que produce un frame Layer III.
    #[must_use]
    pub const fn samples_per_frame(&self) -> usize {
        self.version.samples_per_frame()
    }

    /// Offset en bytes donde comienza la side info (incluye el CRC si existe).
    #[must_use]
    pub const fn side_info_start(&self) -> usize {
        4 + if self.crc_present { 2 } else { 0 }
    }

    /// Longitud de la side info en bytes, sin contar CRC.
    #[must_use]
    pub const fn side_info_len(&self) -> usize {
        match (self.version.is_mpeg1(), self.channels() == 1) {
            (true, true) => 17,
            (true, false) => 32,
            (false, true) => 9,
            (false, false) => 17,
        }
    }

    /// Offset en bytes donde comienzan los datos principales del frame.
    #[must_use]
    pub const fn main_data_offset(&self) -> usize {
        self.side_info_start() + self.side_info_len()
    }

    /// Campos `global_gain` del frame, en el orden gránulo/canal del legado.
    #[must_use]
    pub fn gain_fields(&self) -> ([GainField; 4], usize) {
        let mut fields = [GainField::default(); 4];
        let channels = usize::from(self.channels());
        let mut count = 0usize;
        if self.version.is_mpeg1() {
            let base = 9 + if channels == 1 { 5 } else { 3 } + channels * 4;
            for granule in 0..2 {
                for channel in 0..channels {
                    fields[count] = GainField {
                        bit_pos: base + (granule * channels + channel) * 59 + 21,
                        channel,
                    };
                    count += 1;
                }
            }
        } else {
            let base = 8 + if channels == 1 { 1 } else { 2 };
            for channel in 0..channels {
                fields[count] = GainField {
                    bit_pos: base + channel * 63 + 21,
                    channel,
                };
                count += 1;
            }
        }
        (fields, count)
    }

    /// Rangos de bytes `[inicio, fin)` del frame ocupados por campos de ganancia.
    ///
    /// Los rangos están ordenados y no se solapan entre sí.
    #[must_use]
    pub fn gain_byte_spans(&self) -> ([(usize, usize); 4], usize) {
        let mut spans = [(0, 0); 4];
        let (fields, count) = self.gain_fields();
        let side_start_bits = self.side_info_start() * 8;
        for (index, field) in fields[..count].iter().enumerate() {
            let absolute_bit = side_start_bits + field.bit_pos;
            let first = absolute_bit / 8;
            let last = absolute_bit.div_ceil(8);
            spans[index] = (first, last + 1);
        }
        (spans, count)
    }

    /// `true` si el frame contiene una cabecera Xing/Info en el offset de datos.
    #[must_use]
    pub fn is_info_tag(&self, frame: &[u8]) -> bool {
        let offset = self.main_data_offset();
        if frame.len() < offset.saturating_add(4) {
            return false;
        }
        matches!(&frame[offset..offset + 4], b"Xing" | b"Info")
    }

    /// Lee los valores de `global_gain` del frame.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el frame es demasiado corto para su
    /// side info.
    pub fn gain_values(&self, frame: &[u8]) -> Result<GainValues> {
        let (fields, count) = self.gain_fields();
        let mut values = [0u8; 4];
        let side_start_bits = self.side_info_start() * 8;
        for (index, field) in fields[..count].iter().enumerate() {
            let absolute_bit = side_start_bits + field.bit_pos;
            let value = get_bits(frame, absolute_bit, 8).ok_or_else(|| {
                Error::InvalidInput("frame demasiado corto para su side info".into())
            })?;
            values[index] = value as u8;
        }
        Ok((values, count))
    }

    /// Calcula el mínimo y máximo `global_gain` de un frame.
    ///
    /// # Errors
    /// Devuelve [`Error::InvalidInput`] si el frame es demasiado corto.
    pub fn gain_min_max(&self, frame: &[u8]) -> Result<(u8, u8)> {
        let (values, count) = self.gain_values(frame)?;
        let mut min = 255u8;
        let mut max = 0u8;
        for &value in &values[..count] {
            if value < min {
                min = value;
            }
            if value > max {
                max = value;
            }
        }
        Ok((min, max))
    }
}

/// Interpreta cuatro bytes como candidato a cabecera MPEG Layer III.
pub(crate) fn parse_candidate(bytes: &[u8]) -> HeaderCandidate {
    if bytes.len() < 4 {
        return HeaderCandidate::NotSync;
    }
    if bytes[0] != 0xFF || (bytes[1] & 0xE0) != 0xE0 {
        return HeaderCandidate::NotSync;
    }
    let version_bits = (bytes[1] >> 3) & 0x03;
    let version = match version_bits {
        0x03 => MpegVersion::Mpeg1,
        0x02 => MpegVersion::Mpeg2,
        0x00 => MpegVersion::Mpeg2_5,
        _ => return HeaderCandidate::NotSync,
    };
    let bitrate_index = ((bytes[2] >> 4) & 0x0F) as usize;
    if bitrate_index == 0 {
        return HeaderCandidate::FreeFormat;
    }
    if bitrate_index == 15 {
        return HeaderCandidate::NotSync;
    }
    let sample_rate_index = ((bytes[2] >> 2) & 0x03) as usize;
    if sample_rate_index == 3 {
        return HeaderCandidate::NotSync;
    }
    let layer_bits = (bytes[1] >> 1) & 0x03;
    if layer_bits != 1 {
        return match layer_bits {
            0x03 => HeaderCandidate::UnsupportedLayer(1),
            0x02 => HeaderCandidate::UnsupportedLayer(2),
            _ => HeaderCandidate::NotSync,
        };
    }
    let row = match version {
        MpegVersion::Mpeg2_5 => 0,
        MpegVersion::Mpeg2 => 2,
        MpegVersion::Mpeg1 => 3,
    };
    let bitrate_kbps = BITRATES_KBPS[row][bitrate_index];
    let sample_rate = SAMPLE_RATES[row][sample_rate_index];
    if bitrate_kbps == 0 || sample_rate == 0 {
        return HeaderCandidate::NotSync;
    }
    let padding = ((bytes[2] >> 1) & 0x01) != 0;
    let channel_mode = match (bytes[3] >> 6) & 0x03 {
        0 => ChannelMode::Stereo,
        1 => ChannelMode::JointStereo,
        2 => ChannelMode::DualChannel,
        _ => ChannelMode::Mono,
    };
    let crc_present = (bytes[1] & 0x01) == 0;
    let factor: u64 = if version.is_mpeg1() { 144 } else { 72 };
    let frame_len_u64 =
        factor * u64::from(bitrate_kbps) * 1000 / u64::from(sample_rate) + u64::from(padding);
    let Ok(frame_len) = usize::try_from(frame_len_u64) else {
        return HeaderCandidate::NotSync;
    };
    if frame_len < 4 {
        return HeaderCandidate::NotSync;
    }
    HeaderCandidate::Valid(FrameHeader {
        version,
        crc_present,
        bitrate_kbps,
        sample_rate,
        padding,
        channel_mode,
        frame_len,
    })
}

/// Lee `nbits` bits (máximo 32) desde `bit_pos` con orden MSB primero.
pub(crate) fn get_bits(data: &[u8], bit_pos: usize, nbits: usize) -> Option<u32> {
    if nbits > 32 {
        return None;
    }
    let end = bit_pos.checked_add(nbits)?;
    if end > data.len().checked_mul(8)? {
        return None;
    }
    let mut value = 0u32;
    for index in 0..nbits {
        let position = bit_pos + index;
        let bit = (data[position / 8] >> (7 - (position % 8))) & 1;
        value = (value << 1) | u32::from(bit);
    }
    Some(value)
}

/// Escribe `nbits` bits (máximo 32) en `bit_pos` preservando el resto.
pub(crate) fn set_bits(data: &mut [u8], bit_pos: usize, value: u32, nbits: usize) -> bool {
    if nbits > 32 {
        return false;
    }
    let Some(end) = bit_pos.checked_add(nbits) else {
        return false;
    };
    if end > data.len() * 8 {
        return false;
    }
    for index in 0..nbits {
        let position = bit_pos + index;
        let bit = ((value >> (nbits - 1 - index)) & 1) as u8;
        let mask = 1u8 << (7 - (position % 8));
        if bit != 0 {
            data[position / 8] |= mask;
        } else {
            data[position / 8] &= !mask;
        }
    }
    true
}

/// Actualiza el CRC con un byte, igual que `crcUpdate` del legado.
fn crc_update(value: u8, crc: u32) -> u32 {
    let mut value = u32::from(value) << 8;
    let mut crc = crc;
    for _ in 0..8 {
        value <<= 1;
        crc <<= 1;
        if ((crc ^ value) & 0x10000) != 0 {
            crc ^= CRC16_POLYNOMIAL;
        }
    }
    crc
}

/// Recalcula el CRC de protección del frame si está presente.
///
/// # Errors
/// Devuelve [`Error::InvalidInput`] si el frame es demasiado corto.
pub fn recompute_crc(frame: &mut [u8], header: &FrameHeader) -> Result<()> {
    if !header.crc_present {
        return Ok(());
    }
    let header_len = match (header.version.is_mpeg1(), header.channels() == 1) {
        (true, true) => 23,
        (true, false) => 38,
        (false, true) => 15,
        (false, false) => 23,
    };
    if frame.len() < header_len {
        return Err(Error::InvalidInput(
            "frame demasiado corto para recalcular el CRC".to_string(),
        ));
    }
    let mut crc = 0xFFFFu32;
    crc = crc_update(frame[2], crc);
    crc = crc_update(frame[3], crc);
    for &byte in &frame[6..header_len] {
        crc = crc_update(byte, crc);
    }
    frame[4] = (crc >> 8) as u8;
    frame[5] = (crc & 0xFF) as u8;
    Ok(())
}

/// Aplica un cambio de ganancia a un byte `global_gain` con la semántica legada.
#[must_use]
pub fn apply_gain_value(old: u8, change: i32, wrap: bool) -> u8 {
    if wrap {
        old.wrapping_add(change as u8)
    } else if old != 0 {
        let value = i32::from(old) + change;
        value.clamp(0, 255) as u8
    } else {
        0
    }
}

/// Aplica `change` a todos los campos `global_gain` y recalcula el CRC si aplica.
///
/// # Errors
/// Devuelve [`Error::InvalidChannelGain`] si se pide ganancia por canal en un
/// modo que no la admite, o [`Error::InvalidInput`] si el frame está truncado.
pub fn edit_frame(
    frame: &mut [u8],
    header: &FrameHeader,
    change: mp3gain_core::GainChange,
    wrap: bool,
) -> Result<()> {
    if change.is_single_channel() && !header.channel_mode.allows_single_channel_gain() {
        return Err(Error::InvalidChannelGain);
    }
    if frame.len() < header.frame_len {
        return Err(Error::InvalidInput(
            "frame más corto que su longitud declarada".to_string(),
        ));
    }
    let (fields, count) = header.gain_fields();
    let side_start_bits = header.side_info_start() * 8;
    for field in &fields[..count] {
        let absolute_bit = side_start_bits + field.bit_pos;
        let old = get_bits(frame, absolute_bit, 8)
            .ok_or_else(|| Error::InvalidInput("frame demasiado corto para su side info".into()))?
            as u8;
        let channel_change = if field.channel == 0 {
            change.left
        } else {
            change.right
        };
        let new_value = apply_gain_value(old, channel_change, wrap);
        if !set_bits(frame, absolute_bit, u32::from(new_value), 8) {
            return Err(Error::InvalidInput(
                "no se pudo escribir global_gain en el frame".to_string(),
            ));
        }
    }
    recompute_crc(frame, header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mpeg1_stereo_header() {
        // 0xFF 0xFB 0x90 0x00: MPEG1 Layer III, 128 kbps, 44.1 kHz, estéreo.
        let header = FrameHeader::parse(&[0xFF, 0xFB, 0x90, 0x00]).expect("header");
        assert_eq!(header.version, MpegVersion::Mpeg1);
        assert_eq!(header.bitrate_kbps, 128);
        assert_eq!(header.sample_rate, 44_100);
        assert_eq!(header.channel_mode, ChannelMode::Stereo);
        assert!(!header.crc_present);
        assert_eq!(header.frame_len, 417);
        assert_eq!(header.side_info_len(), 32);
        assert_eq!(header.main_data_offset(), 36);
    }

    #[test]
    fn rejects_layer_and_free_format() {
        // Layer II: bits de layer = 10 -> 0xFD.
        let layer2 = FrameHeader::parse(&[0xFF, 0xFD, 0x90, 0x00]);
        assert!(matches!(layer2, Err(Error::UnsupportedLayer(2))));
        // Bitrate index 0 (libre).
        let free = FrameHeader::parse(&[0xFF, 0xFB, 0x00, 0x00]);
        assert!(matches!(free, Err(Error::FreeFormatNotSupported)));
    }

    #[test]
    fn gain_positions_match_corpus_layout() {
        let header = FrameHeader::parse(&[0xFF, 0xFB, 0x90, 0x00]).expect("header");
        let (fields, count) = header.gain_fields();
        assert_eq!(count, 4);
        assert_eq!(fields[0].bit_pos, 9 + 3 + 8 + 21);
        assert_eq!(fields[1].bit_pos, 9 + 3 + 8 + 59 + 21);
        assert_eq!(fields[0].channel, 0);
        assert_eq!(fields[1].channel, 1);
    }

    #[test]
    fn gain_value_semantics_match_legacy() {
        assert_eq!(apply_gain_value(100, 5, false), 105);
        assert_eq!(apply_gain_value(254, 5, false), 255);
        assert_eq!(apply_gain_value(2, -5, false), 0);
        assert_eq!(apply_gain_value(0, 5, false), 0);
        assert_eq!(apply_gain_value(0, -5, false), 0);
        assert_eq!(apply_gain_value(254, 5, true), 3);
        assert_eq!(apply_gain_value(2, -5, true), 253);
        assert_eq!(apply_gain_value(0, 5, true), 5);
    }

    #[test]
    fn crc_round_trip_is_stable() {
        let header = FrameHeader::parse(&[0xFF, 0xFA, 0x90, 0x00]).expect("header");
        assert!(header.crc_present);
        let mut frame = vec![0u8; header.frame_len];
        frame[..4].copy_from_slice(&[0xFF, 0xFA, 0x90, 0x00]);
        recompute_crc(&mut frame, &header).expect("crc");
        let before = [frame[4], frame[5]];
        recompute_crc(&mut frame, &header).expect("crc");
        assert_eq!(before, [frame[4], frame[5]]);
    }
}
