//! Abstracción de formatos de audio, registro de backends y acumulador de
//! análisis compartido entre formatos.
//!
//! El motor conserva la licencia LGPL y no conoce AAC: los backends concretos
//! (MP3 en este crate, AAC en un crate GPL inyectado por la CLI o la GUI) se
//! registran en un [`FormatRegistry`] y entregan PCM normalizado a un
//! [`PcmSink`]. El mapeo de canales y el escalado heredados se aplican aquí,
//! de forma que pista y álbum mixto MP3+AAC comparten el mismo [`GainAnalyzer`].

use std::path::Path;
use std::sync::Arc;

use mp3gain_core::{
    AlbumAnalysis, AnalysisMode, AnalysisOptions, AudioCodec, AudioFormat, ChannelLayout,
    EditOptions, Error, GainChange, LoudnessMetrics, ParseOptions, Result, StreamInfo,
    TrackAnalysis, WorkControl, db_to_gain_steps,
};
use mp3gain_loudness::{AlbumLoudness, LoudnessAnalysis, LoudnessError, LoudnessMeter};
use mp3gain_mp3::{PcmStreamSink, decode_track_streaming};
use mp3gain_replaygain::{GainAnalyzer, GainHistogram};
use mp3gain_tags::ReplayGainInfo;

use crate::tag_ops::{RewriteReport, TagWrite};
use crate::workflow::{ResolvedTagFormat, TagFormat};

/// Raíz de dos dividida por dos, usada por el downmix 5.1 heredado de AACGain.
const SQRTHALF: f64 = 0.707_106_781_186_547_5;

/// Opciones que el motor pasa a un backend para analizar una pista.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackendTrackOptions {
    /// Si es `true`, solo se calcula la amplitud máxima y los límites de ganancia.
    pub max_amplitude_only: bool,
    /// Opciones del parser MP3; los backends de otros formatos las ignoran.
    pub parse_options: ParseOptions,
}

/// Sumidero de PCM y metadatos que el motor expone a los backends.
///
/// Las muestras llegan normalizadas en `-1.0..=1.0`; el motor aplica el mismo
/// escalado y mapeo de canales que el código legado.
pub trait PcmSink {
    /// Notifica el inicio del flujo o un cambio de formato.
    ///
    /// `decode_channels` es el número de canales del PCM intercalado y `layout`
    /// es el layout real del track. En AAC mono con upmix de FAAD2,
    /// `decode_channels` es 2 y `layout` es [`ChannelLayout::Mono`].
    ///
    /// # Errors
    /// Propaga errores de inicialización o de estado del analizador.
    fn begin_stream(
        &mut self,
        sample_rate: u32,
        decode_channels: u8,
        layout: ChannelLayout,
    ) -> Result<()>;

    /// Recibe muestras PCM normalizadas de precisión simple intercaladas.
    ///
    /// # Errors
    /// Propaga errores de análisis o cancelación.
    fn push_pcm_f32(&mut self, samples: &[f32], channels: u8) -> Result<()>;

    /// Recibe muestras PCM normalizadas de precisión doble intercaladas.
    ///
    /// # Errors
    /// Propaga errores de análisis o cancelación.
    fn push_pcm_f64(&mut self, samples: &[f64], channels: u8) -> Result<()>;

    /// Actualiza la amplitud máxima ya escalada a 32768 notificada por el backend.
    fn set_peak_amplitude(&mut self, peak: f64);
}

/// Resultado del análisis de una pista por un backend de formato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendTrackResult {
    /// Menor `global_gain` observado (o `255` si no hay ninguno).
    pub min_global_gain: u8,
    /// Mayor `global_gain` observado (o `0` si no hay ninguno).
    pub max_global_gain: u8,
    /// Información del flujo detectado.
    pub stream: StreamInfo,
}

/// Parámetros de una edición de ganancia y etiquetas para un backend.
pub struct BackendEditRequest<'a> {
    /// Ruta del archivo a modificar.
    pub path: &'a Path,
    /// Cambio de ganancia en pasos de `global_gain`.
    pub change: GainChange,
    /// Opciones de edición (wrap y timestamps).
    pub edit_options: EditOptions,
    /// Operación de etiquetas que acompaña a la edición.
    pub tag_write: &'a TagWrite,
    /// Si se preservan los timestamps del archivo original.
    pub preserve_timestamps: bool,
    /// Opciones del parser MP3; los backends de otros formatos las ignoran.
    pub parse_options: ParseOptions,
    /// Control cooperativo de progreso y cancelación.
    pub control: &'a WorkControl,
}

/// Backend de análisis de un formato de audio.
///
/// Los backends se registran en orden en un [`FormatRegistry`]. Un backend de
/// respaldo (como [`Mp3Backend`]) puede responder `true` siempre en
/// [`FormatBackend::matches()`] y debe registrarse al final.
pub trait FormatBackend: Send + Sync {
    /// Formato principal que reconoce el backend.
    fn format(&self) -> AudioFormat;

    /// Devuelve `true` si el backend reconoce el contenido de `path`.
    ///
    /// # Errors
    /// Propaga errores de E/S al inspeccionar el archivo.
    fn matches(&self, path: &Path) -> Result<bool>;

    /// Analiza una pista y entrega el PCM normalizado al sumidero.
    ///
    /// # Errors
    /// Propaga errores de formato, contenedor, decodificación, E/S y
    /// cancelación.
    fn analyze_track(
        &self,
        path: &Path,
        options: &BackendTrackOptions,
        sink: &mut dyn PcmSink,
        control: &WorkControl,
    ) -> Result<BackendTrackResult>;

    /// Valida el archivo y devuelve su información de flujo sin decodificar audio.
    ///
    /// # Errors
    /// Propaga errores de E/S, contenedor o formato.
    fn validate(&self, _path: &Path) -> Result<StreamInfo> {
        Err(Error::UnsupportedFormat(
            "el backend no soporta validación".to_string(),
        ))
    }

    /// Resuelve el formato de etiqueta efectivo para este backend.
    ///
    /// # Errors
    /// Propaga errores de lectura de etiquetas o devuelve
    /// [`Error::UnsupportedFormat`] si el backend no soporta etiquetas.
    fn resolve_tag_format(&self, _path: &Path, _requested: TagFormat) -> Result<ResolvedTagFormat> {
        Err(Error::UnsupportedFormat(
            "el backend no soporta etiquetas".to_string(),
        ))
    }

    /// Lee la información ReplayGain/MP3Gain de un archivo.
    ///
    /// # Errors
    /// Propaga errores de lectura de etiquetas.
    fn read_replaygain(&self, _path: &Path, _format: ResolvedTagFormat) -> Result<ReplayGainInfo> {
        Err(Error::UnsupportedFormat(
            "el backend no soporta etiquetas".to_string(),
        ))
    }

    /// Aplica ganancia y etiquetas con escritura atómica y verificación.
    ///
    /// # Errors
    /// Propaga errores de E/S, formato, rango de ganancia, verificación y
    /// cancelación.
    fn edit_track(&self, _request: &BackendEditRequest<'_>) -> Result<RewriteReport> {
        Err(Error::UnsupportedFormat(
            "el backend no soporta edición".to_string(),
        ))
    }
}

/// Registro ordenado de backends de formato.
///
/// [`FormatRegistry::default()`] contiene solo el backend MP3, reproduciendo el
/// comportamiento anterior a la Fase 5. Para añadir AAC se construye un
/// registro vacío con [`FormatRegistry::new()`], se registra primero el backend
/// AAC y después el de respaldo MP3.
#[derive(Clone)]
pub struct FormatRegistry {
    backends: Vec<Arc<dyn FormatBackend>>,
}

impl FormatRegistry {
    /// Crea un registro vacío.
    #[must_use]
    pub fn new() -> Self {
        Self {
            backends: Vec::new(),
        }
    }

    /// Crea un registro con únicamente el backend MP3 de respaldo.
    #[must_use]
    pub fn mp3_only() -> Self {
        let mut registry = Self::new();
        registry.register(Arc::new(Mp3Backend::new()));
        registry
    }

    /// Registra un backend al final del orden de pruebas.
    pub fn register(&mut self, backend: Arc<dyn FormatBackend>) {
        self.backends.push(backend);
    }

    /// Variante encadenable de [`FormatRegistry::register()`].
    #[must_use]
    pub fn with_backend(mut self, backend: Arc<dyn FormatBackend>) -> Self {
        self.register(backend);
        self
    }

    /// Devuelve el primer backend cuyo detector reconoce el archivo.
    ///
    /// # Errors
    /// Propaga errores de E/S de los detectores y devuelve
    /// [`Error::UnsupportedFormat`] si ningún backend reconoce el archivo.
    pub fn detect(&self, path: &Path) -> Result<Arc<dyn FormatBackend>> {
        for backend in &self.backends {
            if backend.matches(path)? {
                return Ok(Arc::clone(backend));
            }
        }
        Err(Error::UnsupportedFormat(
            "formato de archivo no reconocido".to_string(),
        ))
    }

    /// Detecta el formato de alto nivel de un archivo.
    ///
    /// # Errors
    /// Propaga los mismos errores que [`FormatRegistry::detect()`].
    pub fn detect_format(&self, path: &Path) -> Result<AudioFormat> {
        Ok(self.detect(path)?.format())
    }
}

impl Default for FormatRegistry {
    fn default() -> Self {
        Self::mp3_only()
    }
}

/// Backend MP3 basado en el parser y decodificador puro Rust.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mp3Backend;

impl Mp3Backend {
    /// Crea un backend MP3 sin estado.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

struct Mp3Bridge<'a> {
    sink: &'a mut dyn PcmSink,
    sample_rate: u32,
    channels: u8,
}

impl PcmStreamSink for Mp3Bridge<'_> {
    fn on_format(&mut self, sample_rate: u32, channels: u8) -> Result<()> {
        self.sample_rate = sample_rate;
        self.channels = channels;
        self.sink.begin_stream(
            sample_rate,
            channels,
            ChannelLayout::from_channels(channels),
        )
    }

    fn on_pcm(&mut self, samples: &[f32], channels: u8) -> Result<()> {
        self.channels = channels;
        self.sink.push_pcm_f32(samples, channels)
    }
}

impl FormatBackend for Mp3Backend {
    fn format(&self) -> AudioFormat {
        AudioFormat::Mp3
    }

    fn matches(&self, _path: &Path) -> Result<bool> {
        Ok(true)
    }

    fn analyze_track(
        &self,
        path: &Path,
        options: &BackendTrackOptions,
        sink: &mut dyn PcmSink,
        control: &WorkControl,
    ) -> Result<BackendTrackResult> {
        let mut bridge = Mp3Bridge {
            sink,
            sample_rate: 0,
            channels: 0,
        };
        let scan = decode_track_streaming(path, options.parse_options, control, &mut bridge)?;
        if bridge.sample_rate == 0 {
            return Err(Error::NoValidFrames);
        }
        let channels = bridge.channels.max(1);
        Ok(BackendTrackResult {
            min_global_gain: scan.min_global_gain,
            max_global_gain: scan.max_global_gain,
            stream: StreamInfo {
                format: AudioFormat::Mp3,
                codec: AudioCodec::MpegLayer3,
                sample_rate: bridge.sample_rate,
                channels,
                channel_layout: ChannelLayout::from_channels(channels),
                decode_channels: channels,
                sample_count: None,
            },
        })
    }

    fn resolve_tag_format(&self, path: &Path, requested: TagFormat) -> Result<ResolvedTagFormat> {
        crate::workflow::resolve_tag_format(path, requested)
    }

    fn read_replaygain(&self, path: &Path, format: ResolvedTagFormat) -> Result<ReplayGainInfo> {
        crate::workflow::current_tag_info(path, format)
    }

    fn edit_track(&self, request: &BackendEditRequest<'_>) -> Result<RewriteReport> {
        crate::tag_ops::apply_gain_and_tags_file_with_parse_options_and_control(
            request.path,
            request.change,
            request.edit_options,
            request.tag_write,
            request.preserve_timestamps,
            request.parse_options,
            request.control,
        )
    }
}

struct GainLimitSink;

impl PcmSink for GainLimitSink {
    fn begin_stream(
        &mut self,
        _sample_rate: u32,
        _decode_channels: u8,
        _layout: ChannelLayout,
    ) -> Result<()> {
        Ok(())
    }

    fn push_pcm_f32(&mut self, _samples: &[f32], _channels: u8) -> Result<()> {
        Ok(())
    }

    fn push_pcm_f64(&mut self, _samples: &[f64], _channels: u8) -> Result<()> {
        Ok(())
    }

    fn set_peak_amplitude(&mut self, _peak: f64) {}
}

fn map_loudness_error(error: LoudnessError) -> Error {
    match error {
        LoudnessError::UnsupportedSampleRate(_)
        | LoudnessError::InvalidChannelCount(_)
        | LoudnessError::InvalidChannelWeights => Error::UnsupportedFormat(error.to_string()),
        LoudnessError::IncompleteFrame { .. } => Error::InvalidInput(error.to_string()),
    }
}

fn to_core_loudness(metrics: mp3gain_loudness::LoudnessMetrics) -> LoudnessMetrics {
    LoudnessMetrics {
        integrated_lufs: metrics.integrated_lufs,
        loudness_range_lu: metrics.loudness_range_lu,
        sample_peak: metrics.sample_peak,
        true_peak: metrics.true_peak,
        true_peak_db: metrics.true_peak_db,
    }
}

/// Sumidero de PCM del modo EBU R128: alimenta el medidor de loudness y true peak.
struct LoudnessSink {
    meter: Option<LoudnessMeter>,
    layout_channels: usize,
    scratch: Vec<f64>,
    backend_peak: f64,
}

impl LoudnessSink {
    fn new() -> Self {
        Self {
            meter: None,
            layout_channels: 0,
            scratch: Vec::new(),
            backend_peak: 0.0,
        }
    }

    fn push_samples<T: Copy + Into<f64>>(&mut self, samples: &[T], channels: u8) -> Result<()> {
        let channels = usize::from(channels);
        if channels == 0 || samples.len() % channels != 0 {
            return Err(Error::InvalidInput(format!(
                "búfer PCM de {} muestras incompatible con {channels} canales",
                samples.len()
            )));
        }
        if self.layout_channels == 0 {
            return Err(Error::InvalidInput(
                "PCM recibido sin begin_stream".to_string(),
            ));
        }
        self.scratch.clear();
        if self.layout_channels == 1 && channels > 1 {
            // En AAC mono con upmix PS de FAAD2 se mide el canal real sin
            // duplicar energía.
            self.scratch.reserve(samples.len() / channels);
            for frame in samples.chunks_exact(channels) {
                self.scratch.push(frame[0].into());
            }
        } else if self.layout_channels == channels {
            self.scratch.reserve(samples.len());
            for &sample in samples {
                self.scratch.push(sample.into());
            }
        } else {
            let reported = u8::try_from(self.layout_channels).unwrap_or(u8::MAX);
            return Err(Error::UnsupportedChannelLayout(reported));
        }
        let Some(meter) = self.meter.as_mut() else {
            return Err(Error::InvalidInput(
                "PCM recibido sin medidor inicializado".to_string(),
            ));
        };
        meter
            .push_interleaved_f64(&self.scratch)
            .map_err(map_loudness_error)?;
        Ok(())
    }

    fn finish(self) -> Result<(LoudnessAnalysis, f64)> {
        let Self {
            meter,
            backend_peak,
            ..
        } = self;
        let meter = meter.ok_or_else(|| {
            Error::InvalidInput("el backend no inició el flujo de audio".to_string())
        })?;
        let analysis = meter.finish();
        let sample_peak_scaled = analysis.metrics.sample_peak * 32_768.0;
        Ok((analysis, sample_peak_scaled.max(backend_peak)))
    }
}

impl PcmSink for LoudnessSink {
    fn begin_stream(
        &mut self,
        sample_rate: u32,
        _decode_channels: u8,
        layout: ChannelLayout,
    ) -> Result<()> {
        let weights = layout
            .bs1770_weights()
            .ok_or(Error::UnsupportedChannelLayout(layout.channels()))?;
        let meter = LoudnessMeter::new(sample_rate, weights).map_err(map_loudness_error)?;
        self.layout_channels = weights.len();
        self.meter = Some(meter);
        self.scratch.clear();
        Ok(())
    }

    fn push_pcm_f32(&mut self, samples: &[f32], channels: u8) -> Result<()> {
        self.push_samples(samples, channels)
    }

    fn push_pcm_f64(&mut self, samples: &[f64], channels: u8) -> Result<()> {
        self.push_samples(samples, channels)
    }

    fn set_peak_amplitude(&mut self, peak: f64) {
        if peak.is_finite() && peak > self.backend_peak {
            self.backend_peak = peak;
        }
    }
}

/// Escanea los límites de `global_gain` de un archivo mediante su backend.
pub(crate) fn scan_gain_limits_with_backend(
    backend: &dyn FormatBackend,
    path: &Path,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<(u8, u8)> {
    let mut sink = GainLimitSink;
    let options = BackendTrackOptions {
        max_amplitude_only: true,
        parse_options,
    };
    let result = backend.analyze_track(path, &options, &mut sink, control)?;
    Ok((result.min_global_gain, result.max_global_gain))
}

struct EngineSink {
    format: AudioFormat,
    max_amplitude_only: bool,
    gain: Option<Box<GainAnalyzer>>,
    current_rate: Option<u32>,
    max_amplitude: f64,
    left_buffer: Vec<f64>,
    right_buffer: Vec<f64>,
}

impl EngineSink {
    fn push_samples<T: Copy + Into<f64>>(&mut self, samples: &[T], channels: u8) -> Result<()> {
        for &sample in samples {
            let scaled: f64 = sample.into() * 32_768.0;
            let amplitude = scaled.abs();
            if amplitude > self.max_amplitude {
                self.max_amplitude = amplitude;
            }
        }
        if self.max_amplitude_only || channels == 0 {
            return Ok(());
        }
        let Some(analyzer) = self.gain.as_mut() else {
            return Ok(());
        };
        match self.format {
            AudioFormat::Mp3 => {
                if channels == 1 {
                    self.left_buffer.clear();
                    self.left_buffer
                        .extend(samples.iter().map(|&s| -> f64 { s.into() * 32_768.0 }));
                    analyzer.analyze_mono(&self.left_buffer)?;
                } else {
                    self.left_buffer.clear();
                    self.right_buffer.clear();
                    let mut iter = samples.iter();
                    while let (Some(&left), Some(&right)) = (iter.next(), iter.next()) {
                        self.left_buffer.push(left.into() * 32_767.0);
                        self.right_buffer.push(right.into() * 32_767.0);
                    }
                    analyzer.analyze_stereo(&self.left_buffer, &self.right_buffer)?;
                }
            }
            AudioFormat::Aac => match channels {
                1 => {
                    self.left_buffer.clear();
                    self.left_buffer
                        .extend(samples.iter().map(|&s| -> f64 { s.into() * 32_768.0 }));
                    analyzer.analyze_mono(&self.left_buffer)?;
                }
                2 => {
                    self.left_buffer.clear();
                    self.right_buffer.clear();
                    let mut iter = samples.iter();
                    while let (Some(&left), Some(&right)) = (iter.next(), iter.next()) {
                        self.left_buffer.push(left.into() * 32_768.0);
                        self.right_buffer.push(right.into() * 32_768.0);
                    }
                    analyzer.analyze_stereo(&self.left_buffer, &self.right_buffer)?;
                }
                6 => {
                    self.left_buffer.clear();
                    self.right_buffer.clear();
                    for frame in samples.chunks_exact(6) {
                        // FAAD2 entrega 5.1 en orden c, l, r, bl, br, lfe.
                        let c: f64 = frame[0].into() * 32_768.0;
                        let l: f64 = frame[1].into() * 32_768.0;
                        let r: f64 = frame[2].into() * 32_768.0;
                        let bl: f64 = frame[3].into() * 32_768.0;
                        let br: f64 = frame[4].into() * 32_768.0;
                        let lfe: f64 = frame[5].into() * 32_768.0;
                        self.left_buffer
                            .push(l + c * SQRTHALF + bl * SQRTHALF + lfe);
                        self.right_buffer
                            .push(r + c * SQRTHALF + br * SQRTHALF + lfe);
                    }
                    analyzer.analyze_stereo(&self.left_buffer, &self.right_buffer)?;
                }
                other => {
                    let count = usize::from(other);
                    self.left_buffer.clear();
                    for frame in samples.chunks_exact(count) {
                        let mut sum = 0.0f64;
                        for &sample in frame {
                            let scaled: f64 = sample.into() * 32_768.0;
                            sum += scaled;
                        }
                        self.left_buffer.push(sum / f64::from(other));
                    }
                    analyzer.analyze_mono(&self.left_buffer)?;
                }
            },
        }
        Ok(())
    }
}

impl PcmSink for EngineSink {
    fn begin_stream(
        &mut self,
        sample_rate: u32,
        _decode_channels: u8,
        _layout: ChannelLayout,
    ) -> Result<()> {
        if self.max_amplitude_only {
            return Ok(());
        }
        if self.gain.is_none() {
            self.gain = Some(Box::new(GainAnalyzer::new(sample_rate)?));
            self.current_rate = Some(sample_rate);
        } else if self.current_rate != Some(sample_rate) {
            if let Some(analyzer) = self.gain.as_mut() {
                analyzer.reset_sample_frequency(sample_rate)?;
            }
            self.current_rate = Some(sample_rate);
        }
        Ok(())
    }

    fn push_pcm_f32(&mut self, samples: &[f32], channels: u8) -> Result<()> {
        self.push_samples(samples, channels)
    }

    fn push_pcm_f64(&mut self, samples: &[f64], channels: u8) -> Result<()> {
        self.push_samples(samples, channels)
    }

    fn set_peak_amplitude(&mut self, peak: f64) {
        if peak.is_finite() && peak > self.max_amplitude {
            self.max_amplitude = peak;
        }
    }
}

/// Aportación de una pista al análisis de un álbum.
///
/// Permite analizar pistas de forma independiente (en serie o en paralelo) y
/// fusionar después sus aportaciones en el orden original para obtener el
/// mismo resultado que el acumulador secuencial. En modo clásico lleva el
/// histograma de la pista; en modo EBU R128 lleva su [`LoudnessAnalysis`].
#[derive(Debug)]
pub(crate) struct AlbumContribution {
    histogram: Option<GainHistogram>,
    loudness: Option<LoudnessAnalysis>,
    max_peak: f64,
    min_global_gain: u8,
    max_global_gain: u8,
}

/// Resultado del análisis aislado de una pista dentro de un lote de álbum.
#[derive(Debug)]
pub(crate) struct IsolatedTrackAnalysis {
    /// Resultado de la pista.
    pub(crate) track: Result<TrackAnalysis>,
    /// Aportación al álbum, presente si la decodificación terminó aunque la
    /// pista no tuviera muestras suficientes para calcular su ganancia.
    pub(crate) contribution: Option<AlbumContribution>,
}

/// Acumulador de análisis de pista y álbum compartido entre formatos.
///
/// En modo clásico acumula el histograma de álbum fusionando las aportaciones
/// de las pistas; en modo EBU R128 acumula bloques de loudness y true peak. La
/// fusión es determinista y debe respetar el orden de las pistas para conservar
/// la semántica exacta del legado, también en álbumes mixtos MP3+AAC y con
/// cambios de frecuencia de muestreo.
pub struct AlbumAccumulator {
    album_histogram: Option<GainHistogram>,
    loudness_album: Option<AlbumLoudness>,
    max_peak: f64,
    max_global_gain: u8,
    min_global_gain: u8,
    tracks: u64,
    parse_options: ParseOptions,
    analysis_mode: AnalysisMode,
}

impl Default for AlbumAccumulator {
    fn default() -> Self {
        Self::new()
    }
}

impl AlbumAccumulator {
    /// Crea un acumulador vacío con opciones de parser MP3 por defecto.
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_parse_options(ParseOptions::default())
    }

    /// Crea un acumulador vacío con opciones explícitas del parser MP3.
    #[must_use]
    pub fn new_with_parse_options(parse_options: ParseOptions) -> Self {
        Self::new_with_mode(parse_options, AnalysisMode::Classic)
    }

    /// Crea un acumulador vacío con opciones de parser y modo de análisis.
    #[must_use]
    pub fn new_with_mode(parse_options: ParseOptions, analysis_mode: AnalysisMode) -> Self {
        Self {
            album_histogram: None,
            loudness_album: None,
            max_peak: 0.0,
            max_global_gain: 0,
            min_global_gain: 255,
            tracks: 0,
            parse_options,
            analysis_mode,
        }
    }

    /// Devuelve el modo de análisis configurado.
    #[must_use]
    pub const fn analysis_mode(&self) -> AnalysisMode {
        self.analysis_mode
    }

    /// Analiza una pista con el backend indicado y actualiza el estado del álbum.
    ///
    /// # Errors
    /// Propaga errores del backend, de decodificación, muestras insuficientes y
    /// de análisis ReplayGain.
    pub fn analyze_track(
        &mut self,
        backend: &dyn FormatBackend,
        path: &Path,
        options: AnalysisOptions,
    ) -> Result<TrackAnalysis> {
        self.analyze_track_with_control(backend, path, options, &WorkControl::default())
    }

    /// Variante de [`AlbumAccumulator::analyze_track()`] con control
    /// cooperativo de progreso y cancelación.
    ///
    /// # Errors
    /// Propaga errores del backend, de decodificación, muestras insuficientes,
    /// de análisis ReplayGain y [`Error::Cancelled`] si el control se cancela.
    pub fn analyze_track_with_control(
        &mut self,
        backend: &dyn FormatBackend,
        path: &Path,
        options: AnalysisOptions,
        control: &WorkControl,
    ) -> Result<TrackAnalysis> {
        let isolated = analyze_track_isolated(
            self.parse_options,
            self.analysis_mode,
            backend,
            path,
            options,
            control,
        );
        if let Some(contribution) = isolated.contribution {
            self.merge_contribution(&contribution);
        }
        isolated.track
    }

    /// Incorpora la aportación de una pista ya analizada en el estado del álbum.
    ///
    /// La fusión de histogramas clásicos es una suma entera con envoltura y la
    /// de loudness extiende los segmentos en el orden de llamada, por lo que el
    /// orden de fusión debe ser el orden original de las pistas.
    pub(crate) fn merge_contribution(&mut self, contribution: &AlbumContribution) {
        if contribution.max_peak > self.max_peak {
            self.max_peak = contribution.max_peak;
        }
        if contribution.max_global_gain > self.max_global_gain {
            self.max_global_gain = contribution.max_global_gain;
        }
        if contribution.min_global_gain < self.min_global_gain {
            self.min_global_gain = contribution.min_global_gain;
        }
        self.tracks += 1;
        if let Some(histogram) = &contribution.histogram {
            self.album_histogram
                .get_or_insert_with(GainHistogram::empty)
                .merge(histogram);
        }
        if let Some(loudness) = &contribution.loudness {
            self.loudness_album
                .get_or_insert_with(AlbumLoudness::new)
                .add_track(loudness);
        }
    }

    /// Calcula la ganancia acumulada del álbum analizado hasta ahora.
    ///
    /// # Errors
    /// Devuelve [`Error::NotEnoughSamples`] si no hay pistas o si el histograma
    /// de álbum está vacío.
    pub fn album_analysis(&self, max_amplitude_only: bool) -> Result<AlbumAnalysis> {
        if self.tracks == 0 {
            return Err(Error::NotEnoughSamples);
        }
        if self.analysis_mode == AnalysisMode::EbuR128 {
            let album = self
                .loudness_album
                .as_ref()
                .ok_or(Error::NotEnoughSamples)?;
            let metrics = to_core_loudness(album.metrics());
            if max_amplitude_only {
                return Ok(AlbumAnalysis {
                    gain_db: 0.0,
                    gain_steps: 0,
                    max_peak: self.max_peak,
                    max_global_gain: self.max_global_gain,
                    min_global_gain: self.min_global_gain,
                    loudness: Some(metrics),
                });
            }
            let integrated = metrics.integrated_lufs.ok_or(Error::NotEnoughSamples)?;
            let gain_db = AnalysisMode::EbuR128.reference_db() - integrated;
            let gain_steps = db_to_gain_steps(gain_db)?;
            return Ok(AlbumAnalysis {
                gain_db,
                gain_steps,
                max_peak: self.max_peak,
                max_global_gain: self.max_global_gain,
                min_global_gain: self.min_global_gain,
                loudness: Some(metrics),
            });
        }
        if max_amplitude_only {
            return Ok(AlbumAnalysis {
                gain_db: 0.0,
                gain_steps: 0,
                max_peak: self.max_peak,
                max_global_gain: self.max_global_gain,
                min_global_gain: self.min_global_gain,
                loudness: None,
            });
        }
        let histogram = self
            .album_histogram
            .as_ref()
            .ok_or(Error::NotEnoughSamples)?;
        let gain_db = histogram.recommended_gain()?;
        let gain_steps = db_to_gain_steps(gain_db)?;
        Ok(AlbumAnalysis {
            gain_db,
            gain_steps,
            max_peak: self.max_peak,
            max_global_gain: self.max_global_gain,
            min_global_gain: self.min_global_gain,
            loudness: None,
        })
    }
}

/// Analiza una pista de forma aislada para un lote de álbum.
///
/// Usa un [`GainAnalyzer`] o un [`LoudnessSink`] nuevos por pista, de modo que
/// el resultado no depende del estado de otras pistas. La aportación devuelta
/// se fusiona en el orden original con [`AlbumAccumulator::merge_contribution()`].
pub(crate) fn analyze_track_isolated(
    parse_options: ParseOptions,
    analysis_mode: AnalysisMode,
    backend: &dyn FormatBackend,
    path: &Path,
    options: AnalysisOptions,
    control: &WorkControl,
) -> IsolatedTrackAnalysis {
    if let Err(error) = control.check_cancelled() {
        return IsolatedTrackAnalysis {
            track: Err(error),
            contribution: None,
        };
    }
    let format = backend.format();
    let backend_options = BackendTrackOptions {
        max_amplitude_only: options.max_amplitude_only,
        parse_options,
    };
    let max_amplitude;
    let mut loudness_analysis = None;
    let mut classic_gain = None;
    let mut classic_histogram = None;
    let result = match analysis_mode {
        AnalysisMode::Classic => {
            let mut sink = EngineSink {
                format,
                max_amplitude_only: options.max_amplitude_only,
                gain: None,
                current_rate: None,
                max_amplitude: 0.0,
                left_buffer: Vec::with_capacity(1152),
                right_buffer: Vec::with_capacity(1152),
            };
            let result = match backend.analyze_track(path, &backend_options, &mut sink, control) {
                Ok(result) => result,
                Err(error) => {
                    return IsolatedTrackAnalysis {
                        track: Err(error),
                        contribution: None,
                    };
                }
            };
            max_amplitude = sink.max_amplitude;
            if !options.max_amplitude_only {
                match sink.gain.as_mut() {
                    Some(analyzer) => {
                        let (gain, histogram) = analyzer.take_track_gain();
                        classic_gain = Some(gain);
                        classic_histogram = Some(histogram);
                    }
                    None => classic_gain = Some(Err(Error::NotEnoughSamples)),
                }
            }
            result
        }
        AnalysisMode::EbuR128 => {
            let mut sink = LoudnessSink::new();
            let result = match backend.analyze_track(path, &backend_options, &mut sink, control) {
                Ok(result) => result,
                Err(error) => {
                    return IsolatedTrackAnalysis {
                        track: Err(error),
                        contribution: None,
                    };
                }
            };
            match sink.finish() {
                Ok((analysis, peak)) => {
                    max_amplitude = peak;
                    loudness_analysis = Some(analysis);
                }
                Err(error) => {
                    return IsolatedTrackAnalysis {
                        track: Err(error),
                        contribution: None,
                    };
                }
            }
            result
        }
    };
    if result.stream.format != format {
        return IsolatedTrackAnalysis {
            track: Err(Error::InvalidInput(
                "el backend devolvió un formato distinto al declarado".to_string(),
            )),
            contribution: None,
        };
    }

    let loudness_metrics = loudness_analysis
        .as_ref()
        .map(|analysis| to_core_loudness(analysis.metrics));
    let contribution = AlbumContribution {
        histogram: classic_histogram,
        loudness: loudness_analysis,
        max_peak: max_amplitude / 32_768.0,
        min_global_gain: result.min_global_gain,
        max_global_gain: result.max_global_gain,
    };

    let track = if options.max_amplitude_only {
        Ok(TrackAnalysis {
            gain_db: 0.0,
            gain_steps: 0,
            max_amplitude,
            max_global_gain: result.max_global_gain,
            min_global_gain: result.min_global_gain,
            stream: Some(result.stream),
            loudness: loudness_metrics,
        })
    } else {
        match analysis_mode {
            AnalysisMode::Classic => match classic_gain {
                Some(Ok(gain_db)) => match db_to_gain_steps(gain_db) {
                    Ok(gain_steps) => Ok(TrackAnalysis {
                        gain_db,
                        gain_steps,
                        max_amplitude,
                        max_global_gain: result.max_global_gain,
                        min_global_gain: result.min_global_gain,
                        stream: Some(result.stream),
                        loudness: None,
                    }),
                    Err(error) => Err(error),
                },
                Some(Err(error)) => Err(error),
                None => Err(Error::NotEnoughSamples),
            },
            AnalysisMode::EbuR128 => {
                loudness_metrics
                    .ok_or(Error::NotEnoughSamples)
                    .and_then(|metrics| {
                        let integrated = metrics.integrated_lufs.ok_or(Error::NotEnoughSamples)?;
                        let gain_db = AnalysisMode::EbuR128.reference_db() - integrated;
                        let gain_steps = db_to_gain_steps(gain_db)?;
                        Ok(TrackAnalysis {
                            gain_db,
                            gain_steps,
                            max_amplitude,
                            max_global_gain: result.max_global_gain,
                            min_global_gain: result.min_global_gain,
                            stream: Some(result.stream),
                            loudness: Some(metrics),
                        })
                    })
            }
        }
    };

    IsolatedTrackAnalysis {
        track,
        contribution: Some(contribution),
    }
}

/// Analiza una pista individual detectando su formato en `formats`.
///
/// Usa el modo clásico de ReplayGain.
///
/// # Errors
/// Propaga errores de detección, del backend, de decodificación y de análisis.
pub fn analyze_track_file_with_formats(
    formats: &FormatRegistry,
    path: &Path,
    options: AnalysisOptions,
    parse_options: ParseOptions,
    control: &WorkControl,
) -> Result<TrackAnalysis> {
    analyze_track_file_with_formats_mode(
        formats,
        path,
        options,
        parse_options,
        AnalysisMode::Classic,
        control,
    )
}

/// Analiza una pista individual con el modo de análisis indicado.
///
/// # Errors
/// Propaga errores de detección, del backend, de decodificación y de análisis.
pub fn analyze_track_file_with_formats_mode(
    formats: &FormatRegistry,
    path: &Path,
    options: AnalysisOptions,
    parse_options: ParseOptions,
    analysis_mode: AnalysisMode,
    control: &WorkControl,
) -> Result<TrackAnalysis> {
    let backend = formats.detect(path)?;
    let mut accumulator = AlbumAccumulator::new_with_mode(parse_options, analysis_mode);
    accumulator.analyze_track_with_control(backend.as_ref(), path, options, control)
}

/// Comprueba que el motor puede recibir un backend de prueba en un registro.
#[cfg(test)]
mod tests {
    use super::*;
    use mp3gain_core::{CancelToken, Progress, ProgressCallback, ProgressStage};
    use std::sync::{Arc as StdArc, Mutex};

    struct MockBackend {
        format: AudioFormat,
        matches: bool,
    }

    impl FormatBackend for MockBackend {
        fn format(&self) -> AudioFormat {
            self.format
        }

        fn matches(&self, _path: &Path) -> Result<bool> {
            Ok(self.matches)
        }

        fn analyze_track(
            &self,
            _path: &Path,
            _options: &BackendTrackOptions,
            sink: &mut dyn PcmSink,
            control: &WorkControl,
        ) -> Result<BackendTrackResult> {
            control.check_cancelled()?;
            control.report(ProgressStage::Decode, 50, 0);
            sink.begin_stream(44_100, 1, ChannelLayout::Mono)?;
            let samples = vec![0.5f64; 44_100];
            sink.push_pcm_f64(&samples, 1)?;
            Ok(BackendTrackResult {
                min_global_gain: 100,
                max_global_gain: 120,
                stream: StreamInfo {
                    format: self.format,
                    codec: AudioCodec::AacLc,
                    sample_rate: 44_100,
                    channels: 1,
                    channel_layout: ChannelLayout::Mono,
                    decode_channels: 1,
                    sample_count: Some(1),
                },
            })
        }
    }

    #[test]
    fn registry_prefers_first_matching_backend() {
        let mut registry = FormatRegistry::new();
        registry.register(StdArc::new(MockBackend {
            format: AudioFormat::Aac,
            matches: false,
        }));
        registry.register(StdArc::new(MockBackend {
            format: AudioFormat::Aac,
            matches: true,
        }));
        registry.register(StdArc::new(Mp3Backend::new()));
        let backend = registry.detect(Path::new("x")).expect("detect");
        assert_eq!(backend.format(), AudioFormat::Aac);
        let empty = FormatRegistry::new();
        assert!(matches!(
            empty.detect(Path::new("x")),
            Err(Error::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn accumulator_reports_progress_and_cancels() {
        let events = StdArc::new(Mutex::new(Vec::<Progress>::new()));
        let sink_events = StdArc::clone(&events);
        let callback: ProgressCallback = StdArc::new(move |progress| {
            sink_events.lock().expect("lock").push(progress);
        });
        let control = WorkControl::with_progress(callback);
        let backend = MockBackend {
            format: AudioFormat::Aac,
            matches: true,
        };
        let mut accumulator = AlbumAccumulator::new();
        let track = accumulator
            .analyze_track_with_control(
                &backend,
                Path::new("x"),
                AnalysisOptions::default(),
                &control,
            )
            .expect("track");
        assert!(track.gain_db.is_finite());
        assert_eq!(track.min_global_gain, 100);
        assert_eq!(track.max_global_gain, 120);
        assert_eq!(track.stream.expect("stream").format, AudioFormat::Aac);
        assert!(
            events
                .lock()
                .expect("lock")
                .iter()
                .any(|progress| progress.stage == ProgressStage::Decode)
        );

        let cancel = CancelToken::new();
        cancel.cancel();
        let control = WorkControl::cancellation_only(cancel);
        let mut accumulator = AlbumAccumulator::new();
        assert!(matches!(
            accumulator.analyze_track_with_control(
                &backend,
                Path::new("x"),
                AnalysisOptions::default(),
                &control
            ),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn aac_five_one_downmix_updates_peak_and_gain() {
        let mut sink = EngineSink {
            format: AudioFormat::Aac,
            max_amplitude_only: false,
            gain: None,
            current_rate: None,
            max_amplitude: 0.0,
            left_buffer: Vec::new(),
            right_buffer: Vec::new(),
        };
        sink.begin_stream(44_100, 6, ChannelLayout::FivePointOne)
            .expect("begin");
        let samples: Vec<f64> = vec![0.1; 6 * 44_100];
        sink.push_pcm_f64(&samples, 6).expect("push");
        assert!((sink.max_amplitude - 3_276.8).abs() < 1e-6);
        let gain = sink
            .gain
            .as_mut()
            .expect("gain")
            .title_gain()
            .expect("title");
        assert!(gain.is_finite());
    }

    #[test]
    fn mp3_streaming_matches_album_analyzer() {
        let path = Path::new("../..").join("tests/corpus/real/mpeg1_44100_stereo_cbr_128.mp3");
        let options = AnalysisOptions::default();
        let expected = mp3gain_mp3::AlbumAnalyzer::new()
            .analyze_track_file(&path, options)
            .expect("AlbumAnalyzer");
        let actual = analyze_track_file_with_formats(
            &FormatRegistry::mp3_only(),
            &path,
            options,
            ParseOptions::default(),
            &WorkControl::default(),
        )
        .expect("backend MP3");
        assert_eq!(actual.gain_db, expected.gain_db);
        assert_eq!(actual.gain_steps, expected.gain_steps);
        assert_eq!(actual.max_amplitude, expected.max_amplitude);
        assert_eq!(actual.min_global_gain, expected.min_global_gain);
        assert_eq!(actual.max_global_gain, expected.max_global_gain);
        let stream = actual.stream.expect("stream");
        assert_eq!(stream.format, AudioFormat::Mp3);
        assert_eq!(stream.sample_rate, 44_100);
        assert_eq!(stream.channels, 2);
        assert_eq!(stream.channel_layout, ChannelLayout::Stereo);
        assert_eq!(stream.decode_channels, 2);
    }

    struct SineBackend {
        sample_rate: u32,
        layout: ChannelLayout,
        decode_channels: u8,
        frames: usize,
        amplitude: f64,
    }

    impl FormatBackend for SineBackend {
        fn format(&self) -> AudioFormat {
            AudioFormat::Aac
        }

        fn matches(&self, _path: &Path) -> Result<bool> {
            Ok(true)
        }

        fn analyze_track(
            &self,
            _path: &Path,
            _options: &BackendTrackOptions,
            sink: &mut dyn PcmSink,
            control: &WorkControl,
        ) -> Result<BackendTrackResult> {
            control.check_cancelled()?;
            sink.begin_stream(self.sample_rate, self.decode_channels, self.layout)?;
            let channels = usize::from(self.decode_channels);
            let mut samples = Vec::with_capacity(self.frames * channels);
            for frame in 0..self.frames {
                let time = frame as f64 / f64::from(self.sample_rate);
                let value = self.amplitude * (2.0 * std::f64::consts::PI * 1_000.0 * time).sin();
                for _ in 0..channels {
                    samples.push(value);
                }
            }
            sink.push_pcm_f64(&samples, self.decode_channels)?;
            sink.set_peak_amplitude(self.amplitude * 32_768.0);
            Ok(BackendTrackResult {
                min_global_gain: 100,
                max_global_gain: 200,
                stream: StreamInfo {
                    format: AudioFormat::Aac,
                    codec: AudioCodec::AacLc,
                    sample_rate: self.sample_rate,
                    channels: self.layout.channels(),
                    channel_layout: self.layout,
                    decode_channels: self.decode_channels,
                    sample_count: Some(self.frames as u64),
                },
            })
        }
    }

    fn sine_backend(layout: ChannelLayout, amplitude: f64) -> SineBackend {
        SineBackend {
            sample_rate: 48_000,
            layout,
            decode_channels: layout.channels(),
            frames: 48_000,
            amplitude,
        }
    }

    #[test]
    fn accumulator_defaults_to_classic_mode() {
        assert_eq!(
            AlbumAccumulator::new().analysis_mode(),
            AnalysisMode::Classic
        );
    }

    #[test]
    fn r128_track_uses_r128_reference_and_true_peak() {
        let backend = sine_backend(ChannelLayout::Stereo, 0.1);
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        let track = accumulator
            .analyze_track(&backend, Path::new("sine"), AnalysisOptions::default())
            .expect("track");
        let metrics = track.loudness.expect("loudness");
        let lufs = metrics.integrated_lufs.expect("integrated");
        assert!((lufs - (-20.0)).abs() < 0.2, "lufs={lufs}");
        assert!((track.gain_db - (-18.0 - lufs)).abs() < 1e-12);
        assert_eq!(
            track.gain_steps,
            db_to_gain_steps(track.gain_db).expect("steps")
        );
        assert!(metrics.true_peak >= metrics.sample_peak);
        assert!(metrics.true_peak_db.is_some());
        assert_eq!(
            track.stream.expect("stream").channel_layout,
            ChannelLayout::Stereo
        );
    }

    #[test]
    fn r128_aac_mono_upmix_uses_real_channel() {
        let backend = SineBackend {
            sample_rate: 48_000,
            layout: ChannelLayout::Mono,
            decode_channels: 2,
            frames: 48_000,
            amplitude: 0.1,
        };
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        let track = accumulator
            .analyze_track(&backend, Path::new("mono"), AnalysisOptions::default())
            .expect("track");
        let metrics = track.loudness.expect("loudness");
        let lufs = metrics.integrated_lufs.expect("integrated");
        assert!(
            (lufs - (-23.0)).abs() < 0.2,
            "el upmix mono no debe duplicar energía: lufs={lufs}"
        );
        let stream = track.stream.expect("stream");
        assert_eq!(stream.channel_layout, ChannelLayout::Mono);
        assert_eq!(stream.channels, 1);
        assert_eq!(stream.decode_channels, 2);
    }

    #[test]
    fn r128_album_gating_combines_tracks() {
        let first = sine_backend(ChannelLayout::Stereo, 0.1);
        let second = sine_backend(ChannelLayout::Stereo, 0.05);
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        let first_track = accumulator
            .analyze_track(&first, Path::new("first"), AnalysisOptions::default())
            .expect("first");
        let second_track = accumulator
            .analyze_track(&second, Path::new("second"), AnalysisOptions::default())
            .expect("second");
        let album = accumulator.album_analysis(false).expect("album");
        let album_loudness = album.loudness.expect("album loudness");
        let album_lufs = album_loudness.integrated_lufs.expect("album lufs");
        let first_lufs = first_track
            .loudness
            .expect("first loudness")
            .integrated_lufs
            .expect("first lufs");
        let second_lufs = second_track
            .loudness
            .expect("second loudness")
            .integrated_lufs
            .expect("second lufs");
        assert!(album_lufs < first_lufs);
        assert!(album_lufs > second_lufs);
        assert!((album.gain_db - (-18.0 - album_lufs)).abs() < 1e-12);
        assert_eq!(
            album.gain_steps,
            db_to_gain_steps(album.gain_db).expect("steps")
        );
    }

    #[test]
    fn r128_rejects_unsupported_channel_layout() {
        let backend = sine_backend(ChannelLayout::Other(4), 0.1);
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        assert!(matches!(
            accumulator.analyze_track(&backend, Path::new("four"), AnalysisOptions::default()),
            Err(Error::UnsupportedChannelLayout(4))
        ));
    }

    #[test]
    fn r128_peak_only_keeps_true_peak_without_gain() {
        let backend = sine_backend(ChannelLayout::Stereo, 0.1);
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        let track = accumulator
            .analyze_track(
                &backend,
                Path::new("peak"),
                AnalysisOptions {
                    max_amplitude_only: true,
                },
            )
            .expect("peak");
        assert_eq!(track.gain_db, 0.0);
        assert_eq!(track.gain_steps, 0);
        let metrics = track.loudness.expect("loudness");
        assert!(metrics.true_peak > 0.09);
    }

    #[test]
    fn r128_short_signal_requires_enough_samples() {
        let backend = SineBackend {
            sample_rate: 48_000,
            layout: ChannelLayout::Stereo,
            decode_channels: 2,
            frames: 4_800,
            amplitude: 0.1,
        };
        let mut accumulator =
            AlbumAccumulator::new_with_mode(ParseOptions::default(), AnalysisMode::EbuR128);
        assert!(matches!(
            accumulator.analyze_track(&backend, Path::new("short"), AnalysisOptions::default()),
            Err(Error::NotEnoughSamples)
        ));
    }
}
