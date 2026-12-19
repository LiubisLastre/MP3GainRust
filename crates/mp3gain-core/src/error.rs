//! Taxonomía de errores compartida por los crates del workspace.

use thiserror::Error;

/// Errores compartidos por los crates del workspace.
#[derive(Debug, Error)]
pub enum Error {
    /// La entrada o la configuración recibida no es válida.
    #[error("entrada inválida: {0}")]
    InvalidInput(String),
    /// Una operación de E/S falló.
    #[error("error de E/S: {0}")]
    Io(#[from] std::io::Error),
    /// El formato o una variante del mismo no está soportado.
    #[error("formato no soportado: {0}")]
    UnsupportedFormat(String),
    /// La capa MPEG encontrada no es Layer III.
    #[error("capa MPEG no soportada: {0}")]
    UnsupportedLayer(u8),
    /// El bitrate es de formato libre, que no está soportado.
    #[error("formato libre no soportado")]
    FreeFormatNotSupported,
    /// No se encontró ningún frame MP3 válido en la entrada.
    #[error("no se encontraron frames MP3 válidos")]
    NoValidFrames,
    /// Un frame MP3 está truncado o incompleto.
    #[error("frame MP3 truncado en el byte {offset}")]
    TruncatedFrame {
        /// Desplazamiento en bytes donde comienza el frame incompleto.
        offset: u64,
    },
    /// Se solicitó ganancia por canal en un modo que no la permite.
    #[error("ganancia por canal no permitida para este modo de canal")]
    InvalidChannelGain,
    /// No hay muestras suficientes para completar una ventana de análisis.
    #[error("muestras insuficientes para el análisis")]
    NotEnoughSamples,
    /// La etiqueta encontrada está corrupta o no se puede procesar.
    #[error("etiqueta inválida: {0}")]
    InvalidTag(String),
    /// La verificación posterior a la escritura detectó una inconsistencia.
    #[error("verificación posterior a la escritura falló: {0}")]
    Verification(String),
    /// El archivo está protegido con DRM y no se puede analizar ni modificar.
    #[error("archivo protegido con DRM no soportado")]
    DrmProtected,
    /// El archivo usa Apple Lossless (ALAC), que no está soportado.
    #[error("Apple Lossless (ALAC) no soportado")]
    AlacUnsupported,
    /// El archivo usa HE-AAC/SBR, que no está soportado.
    #[error("HE-AAC/SBR no soportado")]
    HeAacUnsupported,
    /// El contenedor contiene más de un track de audio.
    #[error("el archivo debe contener un único track de audio")]
    MultipleAudioTracks,
    /// El contenedor está corrupto, truncado o no está soportado.
    #[error("contenedor inválido o no soportado: {0}")]
    InvalidContainer(String),
    /// El archivo no contiene muestras de audio.
    #[error("el archivo no contiene muestras de audio")]
    NoAudioSamples,
    /// El layout de canales no está soportado por el modo de análisis solicitado.
    #[error("layout de canales no soportado para el análisis: {0} canales")]
    UnsupportedChannelLayout(u8),
    /// Error al decodificar el audio de un formato soportado.
    #[error("error de decodificación: {0}")]
    Decode(String),
    /// La ganancia resultante saldría del rango 0–255 sin permitir wrap.
    #[error("la ganancia saldría del rango 0–255")]
    GainOutOfRange,
    /// La operación fue cancelada por el usuario.
    #[error("operación cancelada")]
    Cancelled,
}

/// Alias de resultado usado por los crates del workspace.
pub type Result<T> = std::result::Result<T, Error>;
