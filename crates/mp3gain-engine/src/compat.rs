//! Flujo de compatibilidad histórica de MP3Gain 1.6.2 / AACGain 1.9.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mp3gain_core::{
    AnalysisOptions, AudioFormat, EditOptions, Error, GainChange, ParseOptions, Result,
    WorkControl, db_to_gain_steps, max_album_steps_without_clipping,
    max_track_steps_without_clipping,
};
use mp3gain_mp3::scan_gain_limits_file_with_options;
use mp3gain_tags::{ApeFileContext, ReplayGainInfo, decode_gain_info, read_id3_search};

use crate::format::{
    AlbumAccumulator, BackendEditRequest, FormatBackend, FormatRegistry, Mp3Backend,
    scan_gain_limits_with_backend,
};
use crate::tag_ops::TagWrite;
use crate::workflow::TagFormat;

/// Máscara de recálculo completo (portada de `FULL_RECALC`).
pub const FULL_RECALC: u8 = 1;
/// Máscara de recálculo de amplitud (portada de `AMP_RECALC`).
pub const AMP_RECALC: u8 = 2;
/// Máscara de recálculo de min/max (portada de `MIN_MAX_GAIN_RECALC`).
pub const MIN_MAX_GAIN_RECALC: u8 = 4;

/// Opciones del modo compatibilidad histórico.
#[derive(Debug, Clone)]
pub struct CompatOptions {
    /// `-q`: modo silencioso.
    pub quiet: bool,
    /// `-r`: aplicar ganancia de pista automáticamente.
    pub apply_track: bool,
    /// `-a`: aplicar ganancia de álbum automáticamente.
    pub apply_album: bool,
    /// `-k`: bajar automáticamente la ganancia para evitar clipping.
    pub auto_clip: bool,
    /// `-c`: ignorar aviso de clipping.
    pub ignore_clip_warning: bool,
    /// `-d`: modificar la ganancia sugerida en dB.
    pub db_gain_mod: f64,
    /// `-f`: modo reckless.
    pub reckless: bool,
    /// `-g`: ganancia directa.
    pub direct_gain: bool,
    /// Valor de `-g`.
    pub direct_gain_value: i32,
    /// `-l`: ganancia directa por canal.
    pub direct_single_channel_gain: bool,
    /// Canal de `-l` (`0` izquierdo, otro derecho).
    pub which_channel: usize,
    /// `-m`: modificar la ganancia MP3 sugerida en pasos.
    pub mp3_gain_mod: i32,
    /// `-o`: salida tabulada.
    pub database_format: bool,
    /// `-p`: preservar timestamps.
    pub preserve_timestamps: bool,
    /// `-t`: escribir a temporal (siempre atómico en esta implementación).
    pub using_temp: bool,
    /// `-T`: se solicitó escritura directa; se acepta pero se usa atómica.
    pub direct_write_requested: bool,
    /// `-s c`: solo consultar etiqueta.
    pub check_tag_only: bool,
    /// `-s d`: borrar etiqueta.
    pub delete_tag: bool,
    /// `-s s`: ignorar etiquetas.
    pub skip_tag: bool,
    /// `-s u`: forzar actualización de etiqueta.
    pub force_update_tag: bool,
    /// `-s r`: forzar recálculo.
    pub force_recalculate_tag: bool,
    /// `-s i`: usar ID3v2 para la información de ganancia.
    pub use_id3: bool,
    /// `-u`: deshacer cambios.
    pub undo_changes: bool,
    /// `-w`: envolver `global_gain`.
    pub wrap: bool,
    /// `-x`: solo amplitud máxima.
    pub max_amplitude_only: bool,
    /// `-e`: omitir análisis de álbum.
    pub analysis_track: bool,
}

impl Default for CompatOptions {
    fn default() -> Self {
        Self {
            quiet: false,
            apply_track: false,
            apply_album: false,
            auto_clip: false,
            ignore_clip_warning: false,
            db_gain_mod: 0.0,
            reckless: false,
            direct_gain: false,
            direct_gain_value: 0,
            direct_single_channel_gain: false,
            which_channel: 0,
            mp3_gain_mod: 0,
            database_format: false,
            preserve_timestamps: false,
            using_temp: true,
            direct_write_requested: false,
            check_tag_only: false,
            delete_tag: false,
            skip_tag: false,
            force_update_tag: false,
            force_recalculate_tag: false,
            use_id3: false,
            undo_changes: false,
            wrap: false,
            max_amplitude_only: false,
            analysis_track: false,
        }
    }
}

/// Entrada/salida y prompting del modo compatibilidad.
pub struct CompatIo<'a> {
    /// Salida estándar.
    pub stdout: &'a mut dyn Write,
    /// Salida de error.
    pub stderr: &'a mut dyn Write,
    /// `true` si la entrada estándar es un terminal interactivo.
    pub interactive: bool,
    /// Lector de líneas para el prompt de clipping.
    pub read_line: &'a mut dyn FnMut() -> Option<String>,
}

impl CompatIo<'_> {
    fn confirm_clipping(&mut self, file: &Path, gain: i32) -> Result<bool> {
        let name = file.display();
        write!(
            self.stderr,
            "\nWARNING: {name} may clip with mp3 gain change {gain}\n"
        )
        .map_err(Error::Io)?;
        if !self.interactive {
            writeln!(self.stderr, "stdin is not a terminal; skipping change").map_err(Error::Io)?;
            return Ok(false);
        }
        loop {
            write!(self.stderr, "Make change? [y/n]:").map_err(Error::Io)?;
            self.stderr.flush().map_err(Error::Io)?;
            let Some(line) = (self.read_line)() else {
                return Ok(false);
            };
            for ch in line.chars() {
                if ch.eq_ignore_ascii_case(&'y') {
                    return Ok(true);
                }
                if ch.eq_ignore_ascii_case(&'n') {
                    return Ok(false);
                }
            }
            if line.trim().is_empty() {
                continue;
            }
        }
    }
}

/// Resultado de ejecutar el flujo de compatibilidad.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CompatOutcome {
    /// `true` si la ejecución terminó sin errores (equivalente a `gSuccess`).
    pub success: bool,
}

#[derive(Clone)]
struct FileWork {
    path: PathBuf,
    backend: Arc<dyn FormatBackend>,
    info: ReplayGainInfo,
    dirty: bool,
    recalc: u8,
    file_ok: bool,
    tag_read_ok: bool,
}

fn emit(writer: &mut dyn Write, text: &str) -> Result<()> {
    writer.write_all(text.as_bytes()).map_err(Error::Io)
}

fn progress_spaces() -> &'static str {
    "                                                   \r"
}

fn legacy_layer_message(file: &Path, layer: u8) -> String {
    let name = file.display();
    match layer {
        1 => format!("{name} is an MPEG Layer I file, not a layer III file\n"),
        2 => format!("{name} is an MPEG Layer II file, not a layer III file\n"),
        _ => format!("{name} usa una capa MPEG no soportada\n"),
    }
}

fn wrap_for(work: &FileWork, options: &CompatOptions) -> bool {
    work.backend.format() == AudioFormat::Mp3 && options.wrap
}

fn tag_write_for(
    info: &ReplayGainInfo,
    options: &CompatOptions,
    backend: &dyn FormatBackend,
) -> TagWrite {
    if options.skip_tag {
        TagWrite::None
    } else if backend.format() == AudioFormat::Aac {
        TagWrite::Ilst(*info)
    } else if options.use_id3 {
        TagWrite::Id3(*info)
    } else {
        TagWrite::Ape(*info)
    }
}

fn edit_with_backend(
    work: &FileWork,
    change: GainChange,
    tag_write: &TagWrite,
    options: &CompatOptions,
) -> Result<()> {
    let request = BackendEditRequest {
        path: &work.path,
        change,
        edit_options: edit_options(options),
        tag_write,
        preserve_timestamps: options.preserve_timestamps,
        parse_options: parse_options(options),
        control: &WorkControl::default(),
    };
    work.backend.edit_track(&request).map(|_| ())
}

fn report_aac_open_error(io: &mut CompatIo<'_>, file: &Path, error: &Error) -> Result<()> {
    let name = file.display();
    let stderr_message = match error {
        Error::DrmProtected => format!("Error: DRM protected file {name} is not supported.\n"),
        Error::AlacUnsupported => "Error: Apple Lossless files are not supported.\n".to_string(),
        Error::HeAacUnsupported => "Error: HE_AAC/SBR files are not supported.\n".to_string(),
        Error::MultipleAudioTracks => {
            "Error: File must contain a single audio track.\n".to_string()
        }
        Error::NoAudioSamples => {
            "Error: No samples found. Reading from MP4 file failed.\n".to_string()
        }
        Error::UnsupportedFormat(_) => "Error: file format not recognized.\n".to_string(),
        Error::InvalidContainer(_) => format!("Error opening file: {name}\n"),
        Error::Io(_) => format!("Can't open {name} for reading\n"),
        other => format!("Error: {other}\n"),
    };
    emit(io.stderr, &stderr_message)?;
    emit(io.stdout, &format!("{name} is not a valid mp4/m4a file.\n"))?;
    Ok(())
}

fn report_edit_error_for(work: &FileWork, io: &mut CompatIo<'_>, error: &Error) -> Result<()> {
    if work.backend.format() == AudioFormat::Aac {
        match error {
            Error::GainOutOfRange => emit(io.stderr, "Error: Wrap while modifying gain.\n")?,
            Error::InvalidChannelGain => emit(
                io.stderr,
                "Error: individual channel adjustments are only supported on\n2-channel (stereo) files.\n",
            )?,
            other => emit(io.stderr, &format!("Error: {other}\n"))?,
        }
        emit(io.stdout, "failed to modify gain\n")?;
        return Ok(());
    }
    let _ = report_edit_error(io, &work.path, error)?;
    Ok(())
}

fn report_edit_error(io: &mut CompatIo<'_>, file: &Path, error: &Error) -> Result<bool> {
    let name = file.display();
    match error {
        Error::UnsupportedLayer(layer) => {
            emit(io.stdout, &legacy_layer_message(file, *layer))?;
            Ok(true)
        }
        Error::FreeFormatNotSupported => {
            emit(
                io.stdout,
                &format!("{name} is free format (not currently supported)\n"),
            )?;
            Ok(false)
        }
        Error::InvalidChannelGain => {
            emit(
                io.stdout,
                &format!("{name}: Can't adjust single channel for mono or joint stereo\n"),
            )?;
            Ok(false)
        }
        Error::NoValidFrames | Error::TruncatedFrame { .. } => {
            emit(
                io.stdout,
                &format!("Can't find any valid MP3 frames in file {name}\n"),
            )?;
            Ok(false)
        }
        Error::Io(_) => {
            emit(io.stdout, &format!("\nCan't open {name} for modifying\n"))?;
            Ok(false)
        }
        other => {
            emit(io.stdout, &format!("{other}\n"))?;
            Ok(false)
        }
    }
}

fn report_analysis_error_for(
    work: &FileWork,
    io: &mut CompatIo<'_>,
    error: &Error,
) -> Result<bool> {
    let fatal = work.backend.format() == AudioFormat::Aac;
    if fatal {
        emit(
            io.stdout,
            &format!("{} is not a valid mp4/m4a file.\n", work.path.display()),
        )?;
    }
    report_analysis_error(io, &work.path, error)?;
    Ok(fatal)
}

fn report_analysis_error(io: &mut CompatIo<'_>, file: &Path, error: &Error) -> Result<()> {
    let name = file.display();
    match error {
        Error::UnsupportedLayer(layer) => {
            emit(io.stdout, &legacy_layer_message(file, *layer))?;
        }
        Error::FreeFormatNotSupported => {
            emit(
                io.stderr,
                &format!("{name} is free format (not currently supported)\n"),
            )?;
        }
        Error::NoValidFrames | Error::TruncatedFrame { .. } => {
            emit(
                io.stderr,
                &format!("Can't find any valid MP3 frames in file {name}\n"),
            )?;
        }
        Error::Io(_) => {
            emit(io.stderr, &format!("Can't open {name} for reading\n"))?;
        }
        other => {
            emit(io.stderr, &format!("{other}\n"))?;
        }
    }
    Ok(())
}

fn edit_options(options: &CompatOptions) -> EditOptions {
    EditOptions {
        wrap: options.wrap,
        preserve_timestamps: options.preserve_timestamps,
    }
}

fn read_work_state(
    path: &Path,
    options: &CompatOptions,
    io: &mut CompatIo<'_>,
    success: &mut bool,
    formats: &FormatRegistry,
) -> Result<Option<FileWork>> {
    let backend: Arc<dyn FormatBackend> = match formats.detect(path) {
        Ok(backend) => backend,
        Err(Error::Io(_)) => Arc::new(Mp3Backend::new()),
        Err(error) => return Err(error),
    };
    if backend.format() == AudioFormat::Aac {
        if let Err(error) = backend.validate(path) {
            report_aac_open_error(io, path, &error)?;
            *success = false;
            return Ok(None);
        }
        let mut info = ReplayGainInfo::default();
        let mut dirty = options.force_update_tag;
        let mut tag_read_ok = true;
        if !options.skip_tag && !options.delete_tag {
            let format = backend.resolve_tag_format(path, TagFormat::Auto)?;
            match backend.read_replaygain(path, format) {
                Ok(tags) => info = tags,
                Err(error) => {
                    emit(io.stderr, &format!("Error: {error}\n"))?;
                    *success = false;
                    tag_read_ok = false;
                }
            }
            if options.force_recalculate_tag && info.clear_analysis_fields() {
                dirty = true;
            }
        }
        return Ok(Some(FileWork {
            path: path.to_path_buf(),
            backend,
            info,
            dirty,
            recalc: 0,
            file_ok: false,
            tag_read_ok,
        }));
    }

    let mut info = ReplayGainInfo::default();
    let mut tag_read_ok = true;
    if !options.skip_tag && !options.delete_tag {
        let ape_context = match mp3gain_tags::read_ape_context(path) {
            Ok(context) => context,
            Err(_) => {
                // El legado ignora errores de apertura al leer APE.
                tag_read_ok = false;
                ApeFileContext::default()
            }
        };
        let ape_info = ape_context.info;
        info = ape_info;
        let mut dirty = options.force_update_tag;
        if options.use_id3 {
            let ape_has_gain = ape_info.have_track_gain
                || ape_info.have_album_gain
                || ape_info.have_min_max
                || ape_info.have_album_min_max
                || ape_info.have_undo;
            if ape_has_gain {
                dirty = true;
            }
            match read_id3_search(path) {
                Ok(Some(tag)) => decode_gain_info(&tag, &mut info),
                Ok(None) => {}
                Err(Error::InvalidTag(_)) => {
                    emit(
                        io.stdout,
                        &format!("Unsupported ID3v2 tag in {}\n", path.display()),
                    )?;
                    *success = false;
                    tag_read_ok = false;
                }
                Err(Error::Io(_)) => {
                    emit(io.stdout, &format!("Could not open {}\n", path.display()))?;
                    *success = false;
                    tag_read_ok = false;
                }
                Err(other) => {
                    emit(io.stdout, &format!("Error reading {}\n", path.display()))?;
                    let _ = other;
                    *success = false;
                    tag_read_ok = false;
                }
            }
        }
        if options.force_recalculate_tag && info.clear_analysis_fields() {
            dirty = true;
        }
        return Ok(Some(FileWork {
            path: path.to_path_buf(),
            backend,
            info,
            dirty,
            recalc: 0,
            file_ok: false,
            tag_read_ok,
        }));
    }
    Ok(Some(FileWork {
        path: path.to_path_buf(),
        backend,
        info,
        dirty: options.force_update_tag,
        recalc: 0,
        file_ok: false,
        tag_read_ok,
    }))
}

fn format_f6(value: f64) -> String {
    format!("{value:.6}")
}

fn check_tag_output(file: &FileWork, options: &CompatOptions, io: &mut CompatIo<'_>) -> Result<()> {
    let info = &file.info;
    let int_gain_change = if info.have_track_gain {
        db_to_gain_steps(info.track_gain).unwrap_or(0)
    } else {
        0
    };
    let int_album_gain_change = if info.have_album_gain {
        db_to_gain_steps(info.album_gain).unwrap_or(0)
    } else {
        0
    };
    let name = file.path.display();
    if !options.database_format {
        writeln!(io.stdout, "{name}").map_err(Error::Io)?;
        if info.have_track_gain {
            writeln!(
                io.stdout,
                "Recommended \"Track\" dB change: {}",
                format_f6(info.track_gain)
            )
            .map_err(Error::Io)?;
            writeln!(
                io.stdout,
                "Recommended \"Track\" mp3 gain change: {int_gain_change}"
            )
            .map_err(Error::Io)?;
            if info.have_track_peak
                && info.track_peak * 2.0_f64.powf(f64::from(int_gain_change) / 4.0) > 1.0
            {
                writeln!(
                    io.stdout,
                    "WARNING: some clipping may occur with this gain change!"
                )
                .map_err(Error::Io)?;
            }
        }
        if info.have_track_peak {
            writeln!(
                io.stdout,
                "Max PCM sample at current gain: {}",
                format_f6(info.track_peak * 32_768.0)
            )
            .map_err(Error::Io)?;
        }
        if info.have_min_max {
            writeln!(io.stdout, "Max mp3 global gain field: {}", info.max_gain)
                .map_err(Error::Io)?;
            writeln!(io.stdout, "Min mp3 global gain field: {}", info.min_gain)
                .map_err(Error::Io)?;
        }
        if info.have_album_gain {
            writeln!(
                io.stdout,
                "Recommended \"Album\" dB change: {}",
                format_f6(info.album_gain)
            )
            .map_err(Error::Io)?;
            writeln!(
                io.stdout,
                "Recommended \"Album\" mp3 gain change: {int_album_gain_change}"
            )
            .map_err(Error::Io)?;
            if info.have_track_peak
                && info.track_peak * 2.0_f64.powf(f64::from(int_album_gain_change) / 4.0) > 1.0
            {
                writeln!(
                    io.stdout,
                    "WARNING: some clipping may occur with this gain change!"
                )
                .map_err(Error::Io)?;
            }
        }
        if info.have_album_peak {
            writeln!(
                io.stdout,
                "Max Album PCM sample at current gain: {}",
                format_f6(info.album_peak * 32_768.0)
            )
            .map_err(Error::Io)?;
        }
        if info.have_album_min_max {
            writeln!(
                io.stdout,
                "Max Album mp3 global gain field: {}",
                info.album_max_gain
            )
            .map_err(Error::Io)?;
            writeln!(
                io.stdout,
                "Min Album mp3 global gain field: {}",
                info.album_min_gain
            )
            .map_err(Error::Io)?;
        }
        writeln!(io.stdout).map_err(Error::Io)?;
        return Ok(());
    }

    write!(io.stdout, "{name}\t").map_err(Error::Io)?;
    if info.have_track_gain {
        write!(
            io.stdout,
            "{int_gain_change}\t{}\t",
            format_f6(info.track_gain)
        )
        .map_err(Error::Io)?;
    } else {
        write!(io.stdout, "NA\tNA\t").map_err(Error::Io)?;
    }
    if info.have_track_peak {
        write!(io.stdout, "{}\t", format_f6(info.track_peak * 32_768.0)).map_err(Error::Io)?;
    } else {
        write!(io.stdout, "NA\t").map_err(Error::Io)?;
    }
    if info.have_min_max {
        write!(io.stdout, "{}\t{}\t", info.max_gain, info.min_gain).map_err(Error::Io)?;
    } else {
        write!(io.stdout, "NA\tNA\t").map_err(Error::Io)?;
    }
    if info.have_album_gain {
        write!(
            io.stdout,
            "{int_album_gain_change}\t{}\t",
            format_f6(info.album_gain)
        )
        .map_err(Error::Io)?;
    } else {
        write!(io.stdout, "NA\tNA\t").map_err(Error::Io)?;
    }
    if info.have_album_peak {
        write!(io.stdout, "{}\t", format_f6(info.album_peak * 32_768.0)).map_err(Error::Io)?;
    } else {
        write!(io.stdout, "NA\t").map_err(Error::Io)?;
    }
    if info.have_album_min_max {
        writeln!(
            io.stdout,
            "{}\t{}",
            info.album_max_gain, info.album_min_gain
        )
        .map_err(Error::Io)?;
    } else {
        writeln!(io.stdout, "NA\tNA").map_err(Error::Io)?;
    }
    Ok(())
}

fn parse_options(options: &CompatOptions) -> ParseOptions {
    ParseOptions {
        reckless: options.reckless,
    }
}

fn write_tag_only(
    work: &mut FileWork,
    options: &CompatOptions,
    io: &mut CompatIo<'_>,
    success: &mut bool,
) -> Result<()> {
    if options.skip_tag || !work.tag_read_ok {
        return Ok(());
    }
    let tag_write = tag_write_for(&work.info, options, work.backend.as_ref());
    let result = edit_with_backend(work, GainChange::uniform(0), &tag_write, options);
    if let Err(error) = result {
        report_edit_error_for(work, io, &error)?;
        *success = false;
    } else {
        work.dirty = false;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_change_and_tag(
    work: &mut FileWork,
    options: &CompatOptions,
    left: i32,
    right: i32,
    new_info: Option<ReplayGainInfo>,
    io: &mut CompatIo<'_>,
    success: &mut bool,
) -> Result<()> {
    let change = GainChange::new(left, right);
    let tag_write = if options.skip_tag {
        TagWrite::None
    } else {
        let info = new_info.unwrap_or(work.info);
        tag_write_for(&info, options, work.backend.as_ref())
    };
    let result = edit_with_backend(work, change, &tag_write, options);
    match result {
        Ok(_) => {
            if let Some(info) = new_info {
                if !options.skip_tag {
                    work.info = info;
                    work.dirty = true;
                }
            }
        }
        Err(error) => {
            report_edit_error_for(work, io, &error)?;
            if !options.quiet {
                emit(io.stderr, progress_spaces())?;
            }
            *success = false;
        }
    }
    Ok(())
}

/// Ejecuta el flujo de compatibilidad sobre `files` usando solo el backend MP3.
///
/// # Errors
/// Devuelve error solo ante fallos de E/S de la propia salida; los errores por
/// archivo se reflejan en [`CompatOutcome::success`] y en stdout/stderr, como
/// en el legado.
pub fn run_compat(
    options: &CompatOptions,
    files: &[PathBuf],
    io: &mut CompatIo<'_>,
) -> Result<CompatOutcome> {
    let formats = FormatRegistry::mp3_only();
    run_compat_with_formats(options, files, io, &formats)
}

/// Variante de [`run_compat()`] con un registro de formatos inyectado.
///
/// # Errors
/// Devuelve error solo ante fallos de E/S de la propia salida; los errores por
/// archivo se reflejan en [`CompatOutcome::success`] y en stdout/stderr, como
/// en el legado.
pub fn run_compat_with_formats(
    options: &CompatOptions,
    files: &[PathBuf],
    io: &mut CompatIo<'_>,
    formats: &FormatRegistry,
) -> Result<CompatOutcome> {
    let mut success = true;

    if options.database_format {
        if options.check_tag_only {
            writeln!(
                io.stdout,
                "File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain\tAlbum gain\tAlbum dB gain\tAlbum Max Amplitude\tAlbum Max global_gain\tAlbum Min global_gain"
            )
            .map_err(Error::Io)?;
        } else if options.undo_changes {
            writeln!(
                io.stdout,
                "File\tleft global_gain change\tright global_gain change"
            )
            .map_err(Error::Io)?;
        } else {
            writeln!(
                io.stdout,
                "File\tMP3 gain\tdB gain\tMax Amplitude\tMax global_gain\tMin global_gain"
            )
            .map_err(Error::Io)?;
        }
        io.stdout.flush().map_err(Error::Io)?;
    }

    let mut works = Vec::with_capacity(files.len());
    for path in files {
        match read_work_state(path, options, io, &mut success, formats)? {
            Some(work) => works.push(work),
            None => return Ok(CompatOutcome { success: false }),
        }
    }

    let mut album_recalc: u8 = if options.force_recalculate_tag || options.skip_tag {
        FULL_RECALC
    } else {
        0
    };
    if !options.skip_tag && !options.delete_tag && !options.force_recalculate_tag {
        let multi = works.len() > 1;
        let cur_album_gain = works.first().map_or(0.0, |work| work.info.album_gain);
        let cur_album_peak = works.first().map_or(0.0, |work| work.info.album_peak);
        let cur_album_min = works.first().map_or(0, |work| work.info.album_min_gain);
        let cur_album_max = works.first().map_or(0, |work| work.info.album_max_gain);
        for work in &mut works {
            if !options.max_amplitude_only {
                if multi
                    && !options.apply_track
                    && !options.analysis_track
                    && (!work.info.have_album_gain || work.info.album_gain != cur_album_gain)
                {
                    album_recalc |= FULL_RECALC;
                }
                if !work.info.have_track_gain {
                    work.recalc |= FULL_RECALC;
                }
            }
            if multi && !options.apply_track && !options.analysis_track {
                if !work.info.have_album_peak || work.info.album_peak != cur_album_peak {
                    album_recalc |= AMP_RECALC;
                }
                if !work.info.have_album_min_max
                    || work.info.album_max_gain != cur_album_max
                    || work.info.album_min_gain != cur_album_min
                {
                    album_recalc |= MIN_MAX_GAIN_RECALC;
                }
            }
            if !work.info.have_track_peak {
                work.recalc |= AMP_RECALC;
            }
            if !work.info.have_min_max {
                work.recalc |= MIN_MAX_GAIN_RECALC;
            }
        }
    }

    let mut album_analyzer: Option<AlbumAccumulator> = None;
    let mut num_files_ok: i64 = 0;
    let final_update = !(options.apply_track
        || options.apply_album
        || options.direct_gain
        || options.direct_single_channel_gain
        || options.delete_tag
        || options.skip_tag
        || options.check_tag_only
        || options.undo_changes);

    for work in &mut works {
        work.recalc |= album_recalc;
        work.file_ok = false;

        if options.check_tag_only {
            check_tag_output(work, options, io)?;
            continue;
        }

        if options.undo_changes {
            if work.info.have_undo && (work.info.undo_left != 0 || work.info.undo_right != 0) {
                let left = work.info.undo_left;
                let right = work.info.undo_right;
                if !options.quiet && !options.database_format {
                    writeln!(
                        io.stderr,
                        "Undoing mp3gain changes ({left},{right}) to {}...",
                        work.path.display()
                    )
                    .map_err(Error::Io)?;
                }
                if options.database_format {
                    writeln!(io.stdout, "{}\t{left}\t{right}", work.path.display())
                        .map_err(Error::Io)?;
                }
                let mut new_info = work.info;
                new_info.apply_gain_change(left, right, wrap_for(work, options));
                let tag_write = if options.skip_tag {
                    TagWrite::None
                } else {
                    tag_write_for(&new_info, options, work.backend.as_ref())
                };
                match edit_with_backend(work, GainChange::new(left, right), &tag_write, options) {
                    Ok(()) => {
                        if !options.skip_tag {
                            work.info = new_info;
                            work.dirty = true;
                        }
                    }
                    Err(error) => {
                        report_edit_error_for(work, io, &error)?;
                        if !options.quiet {
                            emit(io.stderr, progress_spaces())?;
                        }
                        success = false;
                    }
                }
            } else {
                if options.database_format {
                    writeln!(io.stdout, "{}\t0\t0", work.path.display()).map_err(Error::Io)?;
                } else if !options.quiet {
                    if work.info.have_undo {
                        writeln!(io.stderr, "No changes to undo in {}", work.path.display())
                            .map_err(Error::Io)?;
                    } else {
                        writeln!(io.stderr, "No undo information in {}", work.path.display())
                            .map_err(Error::Io)?;
                    }
                    success = false;
                }
            }
            continue;
        }

        if options.direct_single_channel_gain {
            let val = options.direct_gain_value;
            let channel = options.which_channel;
            if !options.quiet {
                writeln!(
                    io.stderr,
                    "Applying gain change of {val} to CHANNEL {channel} of {}...",
                    work.path.display()
                )
                .map_err(Error::Io)?;
            }
            let (left, right) = if channel != 0 { (0, val) } else { (val, 0) };
            if left != 0 || right != 0 {
                let new_info = if options.skip_tag {
                    None
                } else {
                    let mut info = work.info;
                    info.apply_gain_change(left, right, wrap_for(work, options));
                    Some(info)
                };
                apply_change_and_tag(work, options, left, right, new_info, io, &mut success)?;
            }
            if !options.quiet && success {
                writeln!(io.stderr, "\ndone").map_err(Error::Io)?;
            }
            continue;
        }

        if options.direct_gain {
            let val = options.direct_gain_value;
            if !options.quiet {
                writeln!(
                    io.stderr,
                    "Applying gain change of {val} to {}...",
                    work.path.display()
                )
                .map_err(Error::Io)?;
            }
            if val != 0 {
                let new_info = if options.skip_tag {
                    None
                } else {
                    let mut info = work.info;
                    info.apply_gain_change(val, val, wrap_for(work, options));
                    Some(info)
                };
                apply_change_and_tag(work, options, val, val, new_info, io, &mut success)?;
            }
            if !options.quiet && success {
                writeln!(io.stderr, "\ndone").map_err(Error::Io)?;
            }
            continue;
        }

        if options.delete_tag {
            let tag_write = if work.backend.format() == AudioFormat::Aac {
                TagWrite::Delete { use_id3: false }
            } else {
                TagWrite::Delete {
                    use_id3: options.use_id3,
                }
            };
            match edit_with_backend(work, GainChange::uniform(0), &tag_write, options) {
                Ok(()) => {
                    if !options.quiet && !options.database_format {
                        writeln!(io.stderr, "Deleting tag info of {}...", work.path.display())
                            .map_err(Error::Io)?;
                    }
                    if options.database_format {
                        writeln!(io.stdout, "{}\tNA\tNA\tNA\tNA\tNA", work.path.display())
                            .map_err(Error::Io)?;
                    }
                }
                Err(error) => {
                    report_edit_error_for(work, io, &error)?;
                    success = false;
                }
            }
            continue;
        }

        // Flujo normal de análisis y aplicación.
        if !options.database_format {
            writeln!(io.stdout, "{}", work.path.display()).map_err(Error::Io)?;
        }

        let open_ok = if work.recalc > 0 {
            match std::fs::File::open(&work.path) {
                Ok(_) => true,
                Err(_) => {
                    writeln!(io.stderr, "Can't open {} for reading", work.path.display())
                        .map_err(Error::Io)?;
                    success = false;
                    false
                }
            }
        } else {
            true
        };
        if !open_ok {
            continue;
        }

        let maxsample: f64;
        let maxgain: u8;
        let mingain: u8;
        let mut db_change: f64;
        let mut insufficient = false;

        if work.recalc == 0 {
            let peak_scale = if work.backend.format() == AudioFormat::Aac {
                32_768.0
            } else {
                32_767.0
            };
            maxsample = work.info.track_peak * peak_scale;
            maxgain = work.info.max_gain.clamp(0, 255) as u8;
            mingain = work.info.min_gain.clamp(0, 255) as u8;
            db_change = work.info.track_gain;
            work.file_ok = true;
            num_files_ok += 1;
        } else {
            let needs_decode = work.recalc & (FULL_RECALC | AMP_RECALC) != 0;
            if needs_decode {
                if work.recalc & FULL_RECALC != 0 && !options.max_amplitude_only {
                    let analyzer = album_analyzer.get_or_insert_with(|| {
                        AlbumAccumulator::new_with_parse_options(parse_options(options))
                    });
                    match analyzer.analyze_track_with_control(
                        work.backend.as_ref(),
                        &work.path,
                        AnalysisOptions {
                            max_amplitude_only: false,
                        },
                        &WorkControl::default(),
                    ) {
                        Ok(analysis) => {
                            maxsample = analysis.max_amplitude;
                            maxgain = analysis.max_global_gain;
                            mingain = analysis.min_global_gain;
                            db_change = analysis.gain_db;
                            work.file_ok = true;
                            num_files_ok += 1;
                        }
                        Err(Error::NotEnoughSamples) => {
                            writeln!(
                                io.stderr,
                                "Not enough samples in {} to do analysis",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            success = false;
                            insufficient = true;
                            maxsample = 0.0;
                            maxgain = 0;
                            mingain = 255;
                            db_change = 0.0;
                            work.file_ok = true;
                            num_files_ok += 1;
                            num_files_ok -= 1;
                        }
                        Err(error) => {
                            if report_analysis_error_for(work, io, &error)? {
                                return Ok(CompatOutcome { success: false });
                            }
                            success = false;
                            continue;
                        }
                    }
                } else {
                    let mut local =
                        AlbumAccumulator::new_with_parse_options(parse_options(options));
                    match local.analyze_track_with_control(
                        work.backend.as_ref(),
                        &work.path,
                        AnalysisOptions {
                            max_amplitude_only: true,
                        },
                        &WorkControl::default(),
                    ) {
                        Ok(analysis) => {
                            maxsample = analysis.max_amplitude;
                            maxgain = analysis.max_global_gain;
                            mingain = analysis.min_global_gain;
                            db_change =
                                if work.recalc & FULL_RECALC != 0 && options.max_amplitude_only {
                                    0.0
                                } else {
                                    work.info.track_gain
                                };
                            work.file_ok = true;
                            num_files_ok += 1;
                        }
                        Err(Error::NotEnoughSamples) => {
                            writeln!(
                                io.stderr,
                                "Not enough samples in {} to do analysis",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            success = false;
                            insufficient = true;
                            maxsample = 0.0;
                            maxgain = 0;
                            mingain = 255;
                            db_change = 0.0;
                            work.file_ok = true;
                            num_files_ok += 1;
                            num_files_ok -= 1;
                        }
                        Err(error) => {
                            if report_analysis_error_for(work, io, &error)? {
                                return Ok(CompatOutcome { success: false });
                            }
                            success = false;
                            continue;
                        }
                    }
                }
            } else {
                // Solo reescaneo de min/max.
                let limits = if work.backend.format() == AudioFormat::Aac {
                    scan_gain_limits_with_backend(
                        work.backend.as_ref(),
                        &work.path,
                        parse_options(options),
                        &WorkControl::default(),
                    )
                } else {
                    scan_gain_limits_file_with_options(&work.path, parse_options(options))
                };
                match limits {
                    Ok((min, max)) => {
                        maxsample = work.info.track_peak * 32_768.0;
                        maxgain = max;
                        mingain = min;
                        db_change = work.info.track_gain;
                        work.file_ok = true;
                        num_files_ok += 1;
                    }
                    Err(error) => {
                        if report_analysis_error_for(work, io, &error)? {
                            return Ok(CompatOutcome { success: false });
                        }
                        success = false;
                        continue;
                    }
                }
            }
        }

        if insufficient {
            continue;
        }

        if !options.quiet {
            emit(io.stderr, progress_spaces())?;
        }

        // Actualización de campos en memoria (aunque skipTag esté activo).
        if !options.max_amplitude_only
            && (!work.info.have_track_gain || (work.info.track_gain - db_change).abs() >= 0.01)
        {
            work.dirty = true;
            work.info.have_track_gain = true;
            work.info.track_gain = db_change;
        }
        if !work.info.have_min_max
            || work.info.min_gain != i32::from(mingain)
            || work.info.max_gain != i32::from(maxgain)
        {
            work.dirty = true;
            work.info.have_min_max = true;
            work.info.min_gain = i32::from(mingain);
            work.info.max_gain = i32::from(maxgain);
        }
        if !work.info.have_track_peak || (maxsample - work.info.track_peak * 32_768.0).abs() >= 3.3
        {
            work.dirty = true;
            work.info.have_track_peak = true;
            work.info.track_peak = maxsample / 32_768.0;
        }

        db_change += options.db_gain_mod;
        let mut int_gain_change = db_to_gain_steps(db_change).unwrap_or(0);
        int_gain_change += options.mp3_gain_mod;

        if options.database_format {
            writeln!(
                io.stdout,
                "{}\t{int_gain_change}\t{}\t{}\t{maxgain}\t{mingain}",
                work.path.display(),
                format_f6(db_change),
                format_f6(maxsample)
            )
            .map_err(Error::Io)?;
            io.stdout.flush().map_err(Error::Io)?;
        }

        if !options.apply_track && !options.apply_album {
            if !options.database_format {
                writeln!(
                    io.stdout,
                    "Recommended \"Track\" dB change: {}",
                    format_f6(db_change)
                )
                .map_err(Error::Io)?;
                writeln!(
                    io.stdout,
                    "Recommended \"Track\" mp3 gain change: {int_gain_change}"
                )
                .map_err(Error::Io)?;
                if maxsample * 2.0_f64.powf(f64::from(int_gain_change) / 4.0) > 32_767.0 {
                    writeln!(
                        io.stdout,
                        "WARNING: some clipping may occur with this gain change!"
                    )
                    .map_err(Error::Io)?;
                }
                writeln!(
                    io.stdout,
                    "Max PCM sample at current gain: {}",
                    format_f6(maxsample)
                )
                .map_err(Error::Io)?;
                writeln!(io.stdout, "Max mp3 global gain field: {maxgain}").map_err(Error::Io)?;
                writeln!(io.stdout, "Min mp3 global gain field: {mingain}").map_err(Error::Io)?;
                writeln!(io.stdout).map_err(Error::Io)?;
            }
        } else if options.apply_track {
            if int_gain_change == 0 {
                writeln!(
                    io.stdout,
                    "No changes to {} are necessary",
                    work.path.display()
                )
                .map_err(Error::Io)?;
                if !options.skip_tag && work.dirty {
                    writeln!(
                        io.stdout,
                        "...but tag needs update: Writing tag information for {}",
                        work.path.display()
                    )
                    .map_err(Error::Io)?;
                    write_tag_only(work, options, io, &mut success)?;
                }
            } else {
                let mut go_ahead = true;
                if options.auto_clip_enabled() {
                    if let Some(max_no_clip) = max_track_steps_without_clipping(maxsample) {
                        if int_gain_change > max_no_clip {
                            writeln!(
                                io.stdout,
                                "Applying auto-clipped mp3 gain change of {max_no_clip} to {}\n(Original suggested gain was {int_gain_change})",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            int_gain_change = max_no_clip;
                        }
                    }
                } else if !options.ignore_clip_warning
                    && maxsample * 2.0_f64.powf(f64::from(int_gain_change) / 4.0) > 32_767.0
                {
                    if io.confirm_clipping(&work.path, int_gain_change)? {
                        writeln!(
                            io.stdout,
                            "Applying mp3 gain change of {int_gain_change} to {}...",
                            work.path.display()
                        )
                        .map_err(Error::Io)?;
                    } else {
                        go_ahead = false;
                    }
                }
                if go_ahead {
                    writeln!(
                        io.stdout,
                        "Applying mp3 gain change of {int_gain_change} to {}...",
                        work.path.display()
                    )
                    .map_err(Error::Io)?;
                    let new_info = if options.skip_tag {
                        None
                    } else {
                        let mut info = work.info;
                        info.apply_gain_change(
                            int_gain_change,
                            int_gain_change,
                            wrap_for(work, options),
                        );
                        Some(info)
                    };
                    apply_change_and_tag(
                        work,
                        options,
                        int_gain_change,
                        int_gain_change,
                        new_info,
                        io,
                        &mut success,
                    )?;
                } else if !options.skip_tag && work.dirty {
                    writeln!(
                        io.stdout,
                        "Writing tag information for {}",
                        work.path.display()
                    )
                    .map_err(Error::Io)?;
                    write_tag_only(work, options, io, &mut success)?;
                }
            }
        }
    }

    // Sección de álbum.
    if num_files_ok > 0 && !options.apply_track && !options.analysis_track {
        let album_db_opt: Option<f64> = if album_recalc & FULL_RECALC != 0 {
            if options.max_amplitude_only {
                Some(0.0)
            } else {
                match album_analyzer
                    .as_ref()
                    .and_then(|analyzer| analyzer.album_analysis(false).ok())
                {
                    Some(analysis) => Some(analysis.gain_db),
                    None => {
                        writeln!(io.stderr, "Not enough samples in mp3 files to do analysis")
                            .map_err(Error::Io)?;
                        None
                    }
                }
            }
        } else {
            let first = works.first();
            Some(match first {
                Some(work) if work.info.have_album_gain => work.info.album_gain,
                Some(work) => work.info.track_gain,
                None => 0.0,
            })
        };

        if let Some(mut album_db_change) = album_db_opt {
            let mut maxmaxsample = 0.0_f64;
            let mut maxmaxgain = 0u8;
            let mut minmingain = 255u8;
            for work in &works {
                if work.file_ok {
                    if work.info.track_peak > maxmaxsample {
                        maxmaxsample = work.info.track_peak;
                    }
                    if work.info.max_gain > i32::from(maxmaxgain) {
                        maxmaxgain = work.info.max_gain.clamp(0, 255) as u8;
                    }
                    if work.info.min_gain < i32::from(minmingain) {
                        minmingain = work.info.min_gain.clamp(0, 255) as u8;
                    }
                }
            }

            if !options.skip_tag && (num_files_ok > 1 || options.apply_album) {
                for work in &mut works {
                    if !options.max_amplitude_only
                        && (!work.info.have_album_gain
                            || (album_db_change - work.info.album_gain).abs() >= 0.01)
                    {
                        work.dirty = true;
                        work.info.have_album_gain = true;
                        work.info.album_gain = album_db_change;
                    }
                    if !work.info.have_album_min_max
                        || work.info.album_min_gain != i32::from(minmingain)
                        || work.info.album_max_gain != i32::from(maxmaxgain)
                    {
                        work.dirty = true;
                        work.info.have_album_min_max = true;
                        work.info.album_min_gain = i32::from(minmingain);
                        work.info.album_max_gain = i32::from(maxmaxgain);
                    }
                    if !work.info.have_album_peak
                        || (maxmaxsample - work.info.album_peak).abs() >= 0.0001
                    {
                        work.dirty = true;
                        work.info.have_album_peak = true;
                        work.info.album_peak = maxmaxsample;
                    }
                }
            }

            album_db_change += options.db_gain_mod;
            let mut int_gain_change = db_to_gain_steps(album_db_change).unwrap_or(0);
            int_gain_change += options.mp3_gain_mod;

            if options.database_format {
                writeln!(
                    io.stdout,
                    "\"Album\"\t{int_gain_change}\t{}\t{}\t{maxmaxgain}\t{minmingain}",
                    format_f6(album_db_change),
                    format_f6(maxmaxsample * 32_768.0)
                )
                .map_err(Error::Io)?;
                io.stdout.flush().map_err(Error::Io)?;
            }

            if !options.apply_album {
                if !options.database_format {
                    writeln!(
                        io.stdout,
                        "\nRecommended \"Album\" dB change for all files: {}",
                        format_f6(album_db_change)
                    )
                    .map_err(Error::Io)?;
                    writeln!(
                        io.stdout,
                        "Recommended \"Album\" mp3 gain change for all files: {int_gain_change}"
                    )
                    .map_err(Error::Io)?;
                    for work in &works {
                        if work.file_ok
                            && work.info.track_peak * 2.0_f64.powf(f64::from(int_gain_change) / 4.0)
                                > 1.0
                        {
                            writeln!(
                            io.stdout,
                            "WARNING: with this global gain change, some clipping may occur in file {}",
                            work.path.display()
                        )
                        .map_err(Error::Io)?;
                        }
                    }
                }
            } else {
                if options.auto_clip_enabled() {
                    if let Some(max_no_clip) = max_album_steps_without_clipping(maxmaxsample) {
                        if int_gain_change > max_no_clip {
                            writeln!(
                            io.stdout,
                            "Applying auto-clipped mp3 gain change of {max_no_clip} to album\n(Original suggested gain was {int_gain_change})"
                        )
                        .map_err(Error::Io)?;
                            int_gain_change = max_no_clip;
                        }
                    }
                }
                for work in &mut works {
                    if !work.file_ok {
                        continue;
                    }
                    if int_gain_change == 0 {
                        writeln!(
                            io.stdout,
                            "\nNo changes to {} are necessary",
                            work.path.display()
                        )
                        .map_err(Error::Io)?;
                        if !options.skip_tag && work.dirty {
                            writeln!(
                                io.stdout,
                                "...but tag needs update: Writing tag information for {}",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            write_tag_only(work, options, io, &mut success)?;
                        }
                    } else {
                        let mut go_ahead = true;
                        if !options.ignore_clip_warning
                            && work.info.track_peak * 2.0_f64.powf(f64::from(int_gain_change) / 4.0)
                                > 1.0
                        {
                            go_ahead = io.confirm_clipping(&work.path, int_gain_change)?;
                        }
                        if go_ahead {
                            writeln!(
                                io.stdout,
                                "Applying mp3 gain change of {int_gain_change} to {}...",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            let new_info = if options.skip_tag {
                                None
                            } else {
                                let mut info = work.info;
                                info.apply_gain_change(
                                    int_gain_change,
                                    int_gain_change,
                                    wrap_for(work, options),
                                );
                                Some(info)
                            };
                            apply_change_and_tag(
                                work,
                                options,
                                int_gain_change,
                                int_gain_change,
                                new_info,
                                io,
                                &mut success,
                            )?;
                        } else if !options.skip_tag && work.dirty {
                            writeln!(
                                io.stdout,
                                "Writing tag information for {}",
                                work.path.display()
                            )
                            .map_err(Error::Io)?;
                            write_tag_only(work, options, io, &mut success)?;
                        }
                    }
                }
            }
        }
    }

    if final_update {
        for work in &mut works {
            if work.file_ok && work.dirty {
                write_tag_only(work, options, io, &mut success)?;
            }
        }
    }

    Ok(CompatOutcome { success })
}

// `-k` se modela como campo para no alterar la firma histórica de opciones.
impl CompatOptions {
    fn auto_clip_enabled(&self) -> bool {
        self.auto_clip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new("../..").join("tests/corpus/fixtures").join(name)
    }

    struct TestIo {
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    }

    fn run(
        options: &CompatOptions,
        files: &[PathBuf],
        interactive: bool,
    ) -> (CompatOutcome, Vec<u8>, Vec<u8>) {
        let mut io_data = TestIo {
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        let mut read_line = || None;
        let outcome = {
            let mut io = CompatIo {
                stdout: &mut io_data.stdout,
                stderr: &mut io_data.stderr,
                interactive,
                read_line: &mut read_line,
            };
            run_compat(options, files, &mut io).expect("run")
        };
        (outcome, io_data.stdout, io_data.stderr)
    }

    #[test]
    fn check_tag_reads_ape_and_id3_fixtures() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ape = dir.path().join("ape.mp3");
        std::fs::copy(fixture("cbr_128_stereo_44100_ape_id3v1.mp3"), &ape).expect("copy");
        let options = CompatOptions {
            quiet: true,
            check_tag_only: true,
            database_format: true,
            ..CompatOptions::default()
        };
        let (outcome, stdout, _stderr) = run(&options, &[ape], false);
        assert!(outcome.success);
        let text = String::from_utf8(stdout).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[1],
            format!(
                "{}\t-2\t-3.456789\t32363.446272\t140\t90\t-2\t-2.345678\t28722.561024\t142\t88",
                dir.path().join("ape.mp3").display()
            )
        );
    }

    #[test]
    fn direct_gain_error_matches_legacy_messages() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("input.mp3");
        std::fs::copy(fixture("corrupt_truncated_frame.mp3"), &path).expect("copy");
        let options = CompatOptions {
            skip_tag: true,
            direct_gain: true,
            direct_gain_value: 5,
            ..CompatOptions::default()
        };
        let (outcome, stdout, stderr) = run(&options, std::slice::from_ref(&path), false);
        assert!(!outcome.success);
        assert_eq!(
            String::from_utf8(stdout).expect("utf8"),
            format!(
                "Can't find any valid MP3 frames in file {}\n",
                path.display()
            )
        );
        assert_eq!(
            String::from_utf8(stderr).expect("utf8"),
            format!(
                "Applying gain change of 5 to {}...\n{}",
                path.display(),
                progress_spaces()
            )
        );
    }

    #[test]
    fn auto_clip_flag_is_read_from_options() {
        let mut options = CompatOptions::default();
        assert!(!options.auto_clip_enabled());
        options.auto_clip = true;
        assert!(options.auto_clip_enabled());
    }
}
