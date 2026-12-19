//! Orquestación del análisis ReplayGain sobre archivos MP3.

use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::Path;

use mp3gain_core::{
    AlbumAnalysis, AnalysisOptions, Error, ProgressStage, Result, TrackAnalysis, WorkControl,
    db_to_gain_steps,
};
use mp3gain_replaygain::GainAnalyzer;
use sori_mp3_dec::{Decoder, DecoderOptions, Event, Trim};

use crate::scanner::{ChunkSink, FrameRef, scan_mp3_with_control};

/// Capacidad del buffer de lectura para alimentar al decodificador.
const READ_BUFFER_SIZE: usize = 64 * 1024;

struct GainLimitSink {
    min: u8,
    max: u8,
    frames: u64,
}

impl GainLimitSink {
    fn new() -> Self {
        Self {
            min: 255,
            max: 0,
            frames: 0,
        }
    }
}

impl ChunkSink for GainLimitSink {
    fn raw(&mut self, _bytes: &[u8]) -> Result<()> {
        Ok(())
    }

    fn frame(&mut self, frame: FrameRef<'_>) -> Result<()> {
        self.frames += 1;
        if frame.index == 0 && frame.is_info_tag {
            return Ok(());
        }
        let (min, max) = frame.header.gain_min_max(frame.bytes)?;
        if min < self.min {
            self.min = min;
        }
        if max > self.max {
            self.max = max;
        }
        Ok(())
    }
}

/// Escanea los campos `global_gain` de un archivo sin decodificar audio.
///
/// Devuelve `(min, max)` observados sobre los frames de audio (excluyendo el
/// frame Xing/Info), igual que `scanFrameGain()` del legado.
///
/// # Errors
/// Propaga errores de apertura, parseo o E/S.
pub fn scan_gain_limits_file(path: &Path) -> Result<(u8, u8)> {
    scan_gain_limits_file_with_options(path, mp3gain_core::ParseOptions::default())
}

/// Variante de [`scan_gain_limits_file()`] con opciones explícitas del parser.
///
/// # Errors
/// Propaga errores de apertura, parseo o E/S.
pub fn scan_gain_limits_file_with_options(
    path: &Path,
    parse_options: mp3gain_core::ParseOptions,
) -> Result<(u8, u8)> {
    scan_gain_limits_file_with_control(path, parse_options, &WorkControl::default())
}

/// Variante de [`scan_gain_limits_file_with_options()`] con control cooperativo
/// de progreso y cancelación.
///
/// # Errors
/// Propaga errores de apertura, parseo, E/S y [`Error::Cancelled`] si el control
/// se cancela.
pub fn scan_gain_limits_file_with_control(
    path: &Path,
    parse_options: mp3gain_core::ParseOptions,
    control: &WorkControl,
) -> Result<(u8, u8)> {
    let total = fs::metadata(path)?.len();
    let control = if control.total_bytes().is_some() {
        control.clone()
    } else {
        control.clone().with_total_bytes(total)
    };
    let file = File::open(path)?;
    let mut sink = GainLimitSink::new();
    scan_mp3_with_control(file, parse_options, &mut sink, &control)?;
    Ok((sink.min, sink.max))
}

/// Receptor de formato y PCM normalizado durante la decodificación MP3.
pub trait PcmStreamSink {
    /// Notifica el inicio del flujo o un cambio de formato.
    ///
    /// # Errors
    /// Propaga el error del sumidero.
    fn on_format(&mut self, sample_rate: u32, channels: u8) -> Result<()>;

    /// Recibe un bloque de muestras PCM normalizadas (`-1.0..=1.0`)
    /// intercaladas según `channels`.
    ///
    /// # Errors
    /// Propaga el error del sumidero.
    fn on_pcm(&mut self, samples: &[f32], channels: u8) -> Result<()>;
}

/// Resultado del escaneo y de la decodificación en streaming de una pista MP3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mp3StreamScan {
    /// Menor `global_gain` observado en los frames de audio.
    pub min_global_gain: u8,
    /// Mayor `global_gain` observado en los frames de audio.
    pub max_global_gain: u8,
}

/// Escanea los límites de ganancia y decodifica una pista MP3 entregando
/// formato y PCM en streaming al sumidero.
///
/// # Errors
/// Propaga errores de lectura, parseo, decodificación, E/S y
/// [`Error::Cancelled`] si el control se cancela.
pub fn decode_track_streaming<S: PcmStreamSink>(
    path: &Path,
    parse_options: mp3gain_core::ParseOptions,
    control: &WorkControl,
    sink: &mut S,
) -> Result<Mp3StreamScan> {
    let total_bytes = fs::metadata(path)?.len();
    let control = if control.total_bytes().is_some() {
        control.clone()
    } else {
        control.clone().with_total_bytes(total_bytes)
    };
    control.check_cancelled()?;
    let (min_global_gain, max_global_gain) =
        scan_gain_limits_file_with_control(path, parse_options, &control)?;
    control.check_cancelled()?;
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut decoder = Decoder::new(DecoderOptions {
        trim: Trim::Raw,
        output_channels: None,
    });
    let mut buffer = [0u8; READ_BUFFER_SIZE];
    let mut bytes_read = 0u64;
    loop {
        control.check_cancelled()?;
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        bytes_read = bytes_read.saturating_add(read as u64);
        decoder
            .push(&buffer[..read])
            .map_err(|error| Error::InvalidInput(format!("decodificador: {error}")))?;
        while let Some(event) = decoder.next_event() {
            control.check_cancelled()?;
            match event {
                Event::Format(format) => {
                    sink.on_format(format.sample_rate, format.channels)?;
                }
                Event::Pcm(audio) => {
                    sink.on_pcm(audio.pcm, audio.channels)?;
                }
                Event::Tag(_) | Event::End { .. } => {}
            }
        }
        control.report(ProgressStage::Decode, bytes_read, 0);
    }
    control.check_cancelled()?;
    decoder.finish();
    while let Some(event) = decoder.next_event() {
        control.check_cancelled()?;
        match event {
            Event::Format(format) => sink.on_format(format.sample_rate, format.channels)?,
            Event::Pcm(audio) => sink.on_pcm(audio.pcm, audio.channels)?,
            Event::Tag(_) | Event::End { .. } => {}
        }
    }
    control.report(ProgressStage::Decode, total_bytes.max(bytes_read), 0);
    Ok(Mp3StreamScan {
        min_global_gain,
        max_global_gain,
    })
}

struct LegacyGainSink<'a> {
    max_amplitude_only: bool,
    gain: &'a mut Option<GainAnalyzer>,
    current_rate: &'a mut Option<u32>,
    left_buffer: &'a mut Vec<f64>,
    right_buffer: &'a mut Vec<f64>,
    max_amplitude: &'a mut f64,
}

impl PcmStreamSink for LegacyGainSink<'_> {
    fn on_format(&mut self, sample_rate: u32, _channels: u8) -> Result<()> {
        if !self.max_amplitude_only {
            let rate = sample_rate;
            if self.gain.is_none() {
                *self.gain = Some(GainAnalyzer::new(rate)?);
                *self.current_rate = Some(rate);
            } else if *self.current_rate != Some(rate) {
                if let Some(analyzer) = self.gain.as_mut() {
                    analyzer.reset_sample_frequency(rate)?;
                }
                *self.current_rate = Some(rate);
            }
        }
        Ok(())
    }

    fn on_pcm(&mut self, samples: &[f32], channels: u8) -> Result<()> {
        for &sample in samples {
            let scaled = f64::from(sample) * 32_768.0;
            let amplitude = scaled.abs();
            if amplitude > *self.max_amplitude {
                *self.max_amplitude = amplitude;
            }
        }
        if self.max_amplitude_only {
            return Ok(());
        }
        let Some(analyzer) = self.gain.as_mut() else {
            return Ok(());
        };
        if channels == 1 {
            self.left_buffer.clear();
            self.left_buffer
                .extend(samples.iter().map(|&s| f64::from(s) * 32_768.0));
            analyzer.analyze_mono(self.left_buffer)?;
        } else {
            self.left_buffer.clear();
            self.right_buffer.clear();
            for pair in samples.chunks_exact(2) {
                self.left_buffer.push(f64::from(pair[0]) * 32_767.0);
                self.right_buffer.push(f64::from(pair[1]) * 32_767.0);
            }
            analyzer.analyze_stereo(self.left_buffer, self.right_buffer)?;
        }
        Ok(())
    }
}

/// Analizador acumulativo de pistas para obtener también la ganancia de álbum.
///
/// Reutiliza un único [`GainAnalyzer`] entre pistas, replicando el
/// comportamiento del legado: la primera pista inicializa el analizador, un
/// cambio de frecuencia de muestreo reinicia el estado de pista y el
/// histograma de álbum se conserva.
pub struct AlbumAnalyzer {
    gain: Option<GainAnalyzer>,
    current_rate: Option<u32>,
    max_peak: f64,
    max_global_gain: u8,
    min_global_gain: u8,
    tracks: u64,
    parse_options: mp3gain_core::ParseOptions,
}

impl Default for AlbumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl AlbumAnalyzer {
    /// Crea un analizador de álbum vacío.
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_parse_options(mp3gain_core::ParseOptions::default())
    }

    /// Crea un analizador de álbum con opciones explícitas del parser MP3.
    #[must_use]
    pub fn new_with_parse_options(parse_options: mp3gain_core::ParseOptions) -> Self {
        Self {
            gain: None,
            current_rate: None,
            max_peak: 0.0,
            max_global_gain: 0,
            min_global_gain: 255,
            tracks: 0,
            parse_options,
        }
    }

    /// Analiza una pista y actualiza el estado acumulado del álbum.
    ///
    /// En modo [`AnalysisOptions::max_amplitude_only`] no se ejecuta ReplayGain:
    /// `gain_db` y `gain_steps` valen cero, como en la salida tabulada legada.
    ///
    /// # Errors
    /// Propaga errores de lectura, parseo, decodificación y muestras
    /// insuficientes.
    pub fn analyze_track_file(
        &mut self,
        path: &Path,
        options: AnalysisOptions,
    ) -> Result<TrackAnalysis> {
        self.analyze_track_file_with_control(path, options, &WorkControl::default())
    }

    /// Variante de [`AlbumAnalyzer::analyze_track_file()`] con control
    /// cooperativo de progreso y cancelación.
    ///
    /// Emite eventos [`ProgressStage::Scan`] y [`ProgressStage::Decode`]. Si la
    /// operación se cancela a mitad de una pista, el estado acumulado del
    /// analizador puede contener datos parciales y no debe reutilizarse.
    ///
    /// # Errors
    /// Propaga errores de lectura, parseo, decodificación, muestras
    /// insuficientes y [`Error::Cancelled`] si el control se cancela.
    pub fn analyze_track_file_with_control(
        &mut self,
        path: &Path,
        options: AnalysisOptions,
        control: &WorkControl,
    ) -> Result<TrackAnalysis> {
        let mut max_amplitude = 0.0f64;
        let mut left_buffer = Vec::with_capacity(1152);
        let mut right_buffer = Vec::with_capacity(1152);
        let scan = {
            let mut sink = LegacyGainSink {
                max_amplitude_only: options.max_amplitude_only,
                gain: &mut self.gain,
                current_rate: &mut self.current_rate,
                left_buffer: &mut left_buffer,
                right_buffer: &mut right_buffer,
                max_amplitude: &mut max_amplitude,
            };
            decode_track_streaming(path, self.parse_options, control, &mut sink)?
        };
        let min_global_gain = scan.min_global_gain;
        let max_global_gain = scan.max_global_gain;

        let track_peak = max_amplitude / 32_768.0;
        if track_peak > self.max_peak {
            self.max_peak = track_peak;
        }
        if max_global_gain > self.max_global_gain {
            self.max_global_gain = max_global_gain;
        }
        if min_global_gain < self.min_global_gain {
            self.min_global_gain = min_global_gain;
        }
        self.tracks += 1;

        if options.max_amplitude_only {
            Ok(TrackAnalysis {
                gain_db: 0.0,
                gain_steps: 0,
                max_amplitude,
                max_global_gain,
                min_global_gain,
                stream: None,
                loudness: None,
            })
        } else {
            let gain_analyzer = self.gain.as_mut().ok_or(Error::NotEnoughSamples)?;
            let gain_db = gain_analyzer.title_gain()?;
            let gain_steps = db_to_gain_steps(gain_db)?;
            Ok(TrackAnalysis {
                gain_db,
                gain_steps,
                max_amplitude,
                max_global_gain,
                min_global_gain,
                stream: None,
                loudness: None,
            })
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
        let analyzer = self.gain.as_ref().ok_or(Error::NotEnoughSamples)?;
        let gain_db = analyzer.album_gain()?;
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

/// Analiza una pista individual con un analizador nuevo.
///
/// # Errors
/// Propaga errores de lectura, parseo, decodificación y muestras insuficientes.
pub fn analyze_track_file(path: &Path, options: AnalysisOptions) -> Result<TrackAnalysis> {
    let mut analyzer = AlbumAnalyzer::new();
    analyzer.analyze_track_file(path, options)
}

/// Variante de [`analyze_track_file()`] con control cooperativo de progreso y
/// cancelación.
///
/// # Errors
/// Propaga los mismos errores que [`analyze_track_file()`] y
/// [`Error::Cancelled`] si el control se cancela.
pub fn analyze_track_file_with_control(
    path: &Path,
    options: AnalysisOptions,
    control: &WorkControl,
) -> Result<TrackAnalysis> {
    let mut analyzer = AlbumAnalyzer::new();
    analyzer.analyze_track_file_with_control(path, options, control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(relative: &str) -> std::path::PathBuf {
        std::path::Path::new("../..")
            .join("tests/corpus")
            .join(relative)
    }

    #[test]
    fn analyzes_real_file_with_finite_values() {
        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let mut analyzer = AlbumAnalyzer::new();
        let track = analyzer
            .analyze_track_file(&path, AnalysisOptions::default())
            .expect("track");
        assert!(track.gain_db.is_finite());
        assert!(track.gain_db > -30.0 && track.gain_db < 30.0);
        assert!(track.max_amplitude > 0.0);
        assert!(track.min_global_gain <= track.max_global_gain);
        let album = analyzer.album_analysis(false).expect("album");
        assert!((album.gain_db - track.gain_db).abs() < 0.001);
    }

    #[test]
    fn peak_only_mode_reports_zero_gain_and_amplitude() {
        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let options = AnalysisOptions {
            max_amplitude_only: true,
        };
        let mut analyzer = AlbumAnalyzer::new();
        let track = analyzer.analyze_track_file(&path, options).expect("track");
        assert_eq!(track.gain_db, 0.0);
        assert_eq!(track.gain_steps, 0);
        assert!(track.max_amplitude > 0.0);
        let album = analyzer.album_analysis(true).expect("album");
        assert_eq!(album.gain_db, 0.0);
        assert_eq!(album.gain_steps, 0);
        assert!((album.max_peak * 32_768.0 - track.max_amplitude).abs() < 1e-6);
    }

    #[test]
    fn progress_events_are_monotonic_and_cover_scan_and_decode() {
        use std::sync::{Arc, Mutex};

        use mp3gain_core::{Progress, ProgressCallback, ProgressStage, WorkControl};

        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let events = Arc::new(Mutex::new(Vec::<Progress>::new()));
        let sink = Arc::clone(&events);
        let callback: ProgressCallback = Arc::new(move |progress| {
            sink.lock().expect("lock").push(progress);
        });
        let control = WorkControl::with_progress(callback);
        analyze_track_file_with_control(&path, AnalysisOptions::default(), &control)
            .expect("analyze");
        let recorded = events.lock().expect("lock");
        assert!(
            recorded
                .iter()
                .any(|event| event.stage == ProgressStage::Scan)
        );
        assert!(
            recorded
                .iter()
                .any(|event| event.stage == ProgressStage::Decode)
        );
        for stage in [ProgressStage::Scan, ProgressStage::Decode] {
            let done: Vec<u64> = recorded
                .iter()
                .filter(|event| event.stage == stage)
                .map(|event| event.done)
                .collect();
            assert!(!done.is_empty(), "faltan eventos para {stage:?}");
            assert!(done.windows(2).all(|pair| pair[0] <= pair[1]));
            for event in recorded.iter().filter(|event| event.stage == stage) {
                assert!(event.total.is_some());
                let fraction = event.fraction().expect("fracción");
                assert!((0.0..=1.0).contains(&fraction));
            }
        }
    }

    #[test]
    fn cancellation_stops_analysis_mid_file() {
        use std::sync::Arc;

        use mp3gain_core::{CancelToken, ProgressCallback, WorkControl};

        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let token = CancelToken::new();
        let token_from_callback = token.clone();
        let callback: ProgressCallback = Arc::new(move |progress| {
            if progress.done > 0 {
                token_from_callback.cancel();
            }
        });
        let control = WorkControl::new(token, Some(callback));
        let mut analyzer = AlbumAnalyzer::new();
        let error = analyzer
            .analyze_track_file_with_control(&path, AnalysisOptions::default(), &control)
            .expect_err("debe cancelarse");
        assert!(matches!(error, Error::Cancelled));
    }

    #[test]
    fn already_cancelled_control_stops_before_reading() {
        use mp3gain_core::{CancelToken, WorkControl};

        let path = fixture("real/mpeg1_44100_stereo_cbr_128.mp3");
        let token = CancelToken::new();
        token.cancel();
        let control = WorkControl::cancellation_only(token);
        let error = analyze_track_file_with_control(&path, AnalysisOptions::default(), &control)
            .expect_err("debe cancelarse");
        assert!(matches!(error, Error::Cancelled));
    }
}
