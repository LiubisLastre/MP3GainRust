//! Soporte AAC-LC en contenedor MP4/M4A/M4V para el rewrite de MP3Gain.
//!
//! Este crate encapsula la capa FFI sobre FAAD2 2.7 y mp4v2 r355 (vendorizados)
//! con una API Rust segura. Permite sondear archivos AAC, decodificar PCM en
//! streaming para el análisis ReplayGain, leer/escribir etiquetas freeform
//! `ilst` y aplicar cambios de `global_gain` sin recodificar audio.
//!
//! Las operaciones están serializadas en el proceso porque las copias
//! modificadas de `decoder.c`/`syntax.c` de AACGain usan el estado global
//! `theGainData`. El `unsafe` queda confinado a [`ffi`] (ver ADR 0006 y
//! `docs/07-auditoria-unsafe-aac.md`).

#![deny(clippy::undocumented_unsafe_blocks)]

mod backend;
mod edit;
mod error;

#[allow(unsafe_code)]
mod ffi;

pub use backend::AacBackend;
pub use error::AacError;

use std::path::Path;

/// Máscara para la etiqueta `replaygain_track_gain`.
pub const TAG_TRACK_GAIN: u32 = 1u32 << 0;
/// Máscara para la etiqueta `replaygain_album_gain`.
pub const TAG_ALBUM_GAIN: u32 = 1u32 << 1;
/// Máscara para la etiqueta `replaygain_track_peak`.
pub const TAG_TRACK_PEAK: u32 = 1u32 << 2;
/// Máscara para la etiqueta `replaygain_album_peak`.
pub const TAG_ALBUM_PEAK: u32 = 1u32 << 3;
/// Máscara para la etiqueta `replaygain_track_minmax`.
pub const TAG_TRACK_MINMAX: u32 = 1u32 << 4;
/// Máscara para la etiqueta `replaygain_album_minmax`.
pub const TAG_ALBUM_MINMAX: u32 = 1u32 << 5;
/// Máscara para la etiqueta `replaygain_undo`.
pub const TAG_UNDO: u32 = 1u32 << 6;
/// Máscara con las siete etiquetas ReplayGain gestionadas en `ilst`.
pub const TAG_ALL: u32 = 0x7f;

/// Información básica de un track AAC en un contenedor MP4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AacInfo {
    /// Frecuencia de muestreo en Hz.
    pub sample_rate: u32,
    /// Canales reales del track según el contenedor (1 mono, 2 estéreo, 6 5.1).
    pub channels: u8,
    /// Canales del PCM que entrega FAAD2. Para mono puede ser 2 por el upmix
    /// implícito de PS, replicando el comportamiento de AACGain.
    pub decode_channels: u8,
    /// Número de muestras AAC (unidades de acceso) del track.
    pub sample_count: u64,
}

/// Resultado del análisis de un archivo AAC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AacAnalysis {
    /// Frecuencia de muestreo en Hz.
    pub sample_rate: u32,
    /// Canales reales del track según el contenedor (1 mono, 2 estéreo, 6 5.1).
    pub channels: u8,
    /// Canales del PCM entregado a `on_pcm` (2 para mono por el upmix de FAAD2).
    pub decode_channels: u8,
    /// Número de muestras AAC del track.
    pub sample_count: u64,
    /// Frames decodificados correctamente.
    pub decoded_frames: u64,
    /// Menor `global_gain` no nulo encontrado (255 si no hay ninguno).
    pub min_gain: u8,
    /// Mayor `global_gain` encontrado (0 si no hay ninguno).
    pub max_gain: u8,
    /// Máxima amplitud absoluta decodificada, escalada a 32768 (como MP3Gain).
    pub peak_amplitude: f64,
}

/// Etiquetas ReplayGain leídas de las freeform `ilst` de iTunes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AacTags {
    /// `replaygain_track_gain` en dB.
    pub track_gain: Option<f64>,
    /// `replaygain_album_gain` en dB.
    pub album_gain: Option<f64>,
    /// `replaygain_track_peak` normalizado (0–1).
    pub track_peak: Option<f64>,
    /// `replaygain_album_peak` normalizado (0–1).
    pub album_peak: Option<f64>,
    /// `replaygain_track_minmax` como `(min, max)` de `global_gain`.
    pub track_minmax: Option<(i32, i32)>,
    /// `replaygain_album_minmax` como `(min, max)` de `global_gain`.
    pub album_minmax: Option<(i32, i32)>,
    /// `replaygain_undo` como `(left, right)` en pasos.
    pub undo: Option<(i32, i32)>,
}

/// Valores a escribir en las etiquetas `ilst`; `None` deja la etiqueta intacta.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AacTagUpdates {
    /// Nuevo `replaygain_track_gain` en dB.
    pub track_gain: Option<f64>,
    /// Nuevo `replaygain_album_gain` en dB.
    pub album_gain: Option<f64>,
    /// Nuevo `replaygain_track_peak` normalizado.
    pub track_peak: Option<f64>,
    /// Nuevo `replaygain_album_peak` normalizado.
    pub album_peak: Option<f64>,
    /// Nuevo `replaygain_track_minmax` como `(min, max)`.
    pub track_minmax: Option<(i32, i32)>,
    /// Nuevo `replaygain_album_minmax` como `(min, max)`.
    pub album_minmax: Option<(i32, i32)>,
    /// Nuevo `replaygain_undo` como `(left, right)`.
    pub undo: Option<(i32, i32)>,
}

/// Sondea un archivo AAC/MP4 y devuelve su información básica.
///
/// Rechaza DRM, Apple Lossless, HE-AAC/SBR, contenedores truncados o
/// fragmentados, archivos sin `ftyp` y archivos con más de un track de audio.
pub fn probe(path: &Path) -> Result<AacInfo, AacError> {
    ffi::probe(path)
}

/// Decodifica un archivo AAC en streaming, calcula `min/max` de `global_gain`
/// y la máxima amplitud, y entrega los samples PCM a `on_pcm`.
///
/// `on_pcm` recibe el búfer intercalado de un frame y el número de canales,
/// con muestras `double` normalizadas como `FAAD_FMT_DOUBLE`. Tanto `on_pcm`
/// como `on_progress` devuelven `true` para continuar y `false` para cancelar
/// (la operación termina con [`AacError::Cancelled`]).
pub fn analyze<F, P>(path: &Path, on_pcm: F, on_progress: P) -> Result<AacAnalysis, AacError>
where
    F: FnMut(&[f64], u8) -> bool,
    P: FnMut(u32) -> bool,
{
    ffi::analyze(path, on_pcm, on_progress)
}

/// Lee las etiquetas ReplayGain `ilst` de un archivo AAC/MP4.
pub fn read_tags(path: &Path) -> Result<AacTags, AacError> {
    ffi::read_tags(path)
}

/// Aplica pasos de `global_gain` y actualizaciones de etiquetas a `input` y
/// escribe el contenedor optimizado en `output`.
///
/// `input` debe ser una copia de trabajo editable (el shim la modifica con
/// `MP4Modify`); `output` es el temporal final producido por `MP4Optimize`.
/// El llamador es responsable de validar `output`, sincronizarlo y renombrarlo
/// atómicamente sobre el original. `progress` devuelve `true` para continuar y
/// `false` para cancelar.
pub fn apply_gain<P>(
    input: &Path,
    output: &Path,
    left_steps: i32,
    right_steps: i32,
    updates: &AacTagUpdates,
    clear_mask: u32,
    progress: P,
) -> Result<(), AacError>
where
    P: FnMut(u32) -> bool,
{
    ffi::apply(
        input,
        output,
        left_steps,
        right_steps,
        updates,
        clear_mask,
        progress,
    )
}

/// Escribe etiquetas `ilst` sin modificar `global_gain`.
pub fn write_tags<P>(
    input: &Path,
    output: &Path,
    updates: &AacTagUpdates,
    progress: P,
) -> Result<(), AacError>
where
    P: FnMut(u32) -> bool,
{
    ffi::apply(input, output, 0, 0, updates, 0, progress)
}

/// Borra las etiquetas indicadas por `clear_mask` sin modificar `global_gain`.
pub fn clear_tags<P>(
    input: &Path,
    output: &Path,
    clear_mask: u32,
    progress: P,
) -> Result<(), AacError>
where
    P: FnMut(u32) -> bool,
{
    ffi::apply(
        input,
        output,
        0,
        0,
        &AacTagUpdates::default(),
        clear_mask,
        progress,
    )
}
