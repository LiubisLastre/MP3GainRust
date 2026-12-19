//! Errores tipados de la capa AAC/MP4.

use thiserror::Error;

/// Error de una operación sobre un archivo AAC/MP4.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum AacError {
    /// La ruta no es UTF-8 válida o contiene bytes NUL.
    #[error("ruta inválida: {0}")]
    InvalidPath(String),
    /// Error de E/S al leer o escribir el archivo.
    #[error("error de E/S: {0}")]
    Io(String),
    /// El archivo no es un contenedor MP4 válido (no empieza por `ftyp`).
    #[error("el archivo no es un MP4 válido")]
    NotMp4,
    /// Archivo DRM (extensión `.m4p` o pista `drms`).
    #[error("archivo DRM no soportado")]
    DrmProtected,
    /// Apple Lossless (`alac`), no soportado.
    #[error("Apple Lossless no soportado")]
    AlacUnsupported,
    /// HE-AAC/SBR (`sbr_present_flag`), no soportado.
    #[error("HE-AAC/SBR no soportado")]
    HeAacUnsupported,
    /// El archivo no tiene exactamente un track de audio.
    #[error("el archivo debe contener un único track de audio")]
    MultipleAudioTracks,
    /// El track de audio no contiene muestras.
    #[error("el archivo no contiene muestras de audio")]
    NoSamples,
    /// La configuración de audio no pudo inicializarse en FAAD2.
    #[error("formato de audio no reconocido: {0}")]
    FormatNotRecognized(String),
    /// FAAD2 devolvió un error de decodificación distinto del 4 ignorado por AACGain.
    #[error("error de decodificación AAC: {0}")]
    Decode(String),
    /// La ganancia saldría del rango 0–255 (wrap no permitido en AAC).
    #[error("la ganancia saldría del rango 0–255 (wrap no permitido en AAC)")]
    WrapNotAllowed,
    /// Ajuste de ganancia por canal en un archivo que no es estéreo.
    #[error("el ajuste de ganancia por canal solo está soportado en archivos estéreo")]
    ChannelGainUnsupported,
    /// Error leyendo o escribiendo etiquetas `ilst`.
    #[error("error de etiquetas ilst: {0}")]
    Tags(String),
    /// Contenedor MP4 inválido, truncado, fragmentado o no soportado.
    #[error("contenedor MP4 inválido o no soportado: {0}")]
    Container(String),
    /// La operación se canceló mediante el callback de progreso.
    #[error("operación cancelada")]
    Cancelled,
    /// Error interno inesperado de la capa AAC.
    #[error("error interno de AAC: {0}")]
    Internal(String),
    /// Argumento inválido para la API.
    #[error("argumento inválido: {0}")]
    InvalidArgument(String),
}
