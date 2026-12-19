//! Registro de formatos de la GUI y utilidades de detección por contenido.
//!
//! La GUI es `GPL-2.0-or-later` y puede inyectar el backend AAC de
//! `mp3gain-aac` en el registro del motor LGPL, igual que la CLI. El backend
//! MP3 queda como respaldo al final del registro.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mp3gain_aac::AacBackend;
use mp3gain_core::{AudioCodec, AudioFormat, StreamInfo};
use mp3gain_engine::{FormatRegistry, Mp3Backend, TagFormat};

/// Extensiones de audio aceptadas para diálogos y DnD.
///
/// Incluye `.m4p` para poder reportar el rechazo DRM con un mensaje claro.
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "mp4", "m4v", "m4p"];

/// Extensiones de audio descubiertas al escanear carpetas (sin `.m4p`).
pub const DISCOVERY_EXTENSIONS: &[&str] = &["mp3", "m4a", "mp4", "m4v"];

/// Construye el registro mixto de la GUI: AAC primero y MP3 como respaldo.
#[must_use]
pub fn registry() -> FormatRegistry {
    FormatRegistry::new()
        .with_backend(Arc::new(AacBackend::new()))
        .with_backend(Arc::new(Mp3Backend::new()))
}

/// `true` si la ruta tiene una extensión de audio soportada (sin distinguir
/// mayúsculas).
#[must_use]
pub fn is_supported_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

/// `true` si la ruta tiene una extensión de descubrimiento soportada.
///
/// No incluye `.m4p`, que solo se acepta al añadirlo explícitamente para
/// reportar el rechazo DRM.
#[must_use]
pub fn is_discovery_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            DISCOVERY_EXTENSIONS
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

/// Detecta el formato por contenido con el registro mixto.
#[must_use]
pub fn detect_format(path: &Path) -> Option<AudioFormat> {
    detect_format_with(&registry(), path)
}

/// Variante de [`detect_format()`] que reutiliza un registro ya creado.
#[must_use]
pub fn detect_format_with(registry: &FormatRegistry, path: &Path) -> Option<AudioFormat> {
    registry.detect_format(path).ok()
}

/// `true` si el contenido (o la extensión `.m4p`) corresponde a AAC/MP4.
#[must_use]
pub fn is_aac_file(path: &Path) -> bool {
    is_aac_file_with(&registry(), path)
}

/// Variante de [`is_aac_file()`] con un registro existente.
#[must_use]
pub fn is_aac_file_with(registry: &FormatRegistry, path: &Path) -> bool {
    detect_format_with(registry, path) == Some(AudioFormat::Aac)
}

/// Resuelve el formato de etiqueta efectivo para un lote de rutas.
///
/// Para AAC, `ape`/`id3v2` explícitos se sustituyen por `auto` (que el backend
/// AAC resuelve a `ilst`) y se devuelve `true` para mostrar el aviso. `none` se
/// respeta para no escribir etiquetas.
#[must_use]
pub fn effective_tag_format(requested: TagFormat, paths: &[PathBuf]) -> (TagFormat, bool) {
    if !matches!(requested, TagFormat::Ape | TagFormat::Id3v2) {
        return (requested, false);
    }
    let registry = registry();
    let has_aac = paths.iter().any(|path| is_aac_file_with(&registry, path));
    if has_aac {
        (TagFormat::Auto, true)
    } else {
        (requested, false)
    }
}

/// Etiqueta corta de formato para la tabla.
#[must_use]
pub const fn format_short_label(format: AudioFormat) -> &'static str {
    match format {
        AudioFormat::Mp3 => "MP3",
        AudioFormat::Aac => "AAC",
    }
}

/// Etiqueta técnica de códec para el panel de detalles.
#[must_use]
pub const fn codec_label(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::MpegLayer3 => "MP3",
        AudioCodec::AacLc => "AAC-LC",
    }
}

/// Describe un flujo para el panel de detalles (`CÓDEC · Hz · canales`).
#[must_use]
pub fn stream_description(stream: StreamInfo) -> String {
    format!(
        "{} · {} Hz · {} ch",
        codec_label(stream.codec),
        stream.sample_rate,
        stream.channels
    )
}
