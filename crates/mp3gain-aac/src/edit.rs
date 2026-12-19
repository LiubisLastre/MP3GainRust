//! Edición atómica y verificada de archivos AAC/MP4.
//!
//! Orquesta la copia de trabajo, la modificación con `MP4Modify`/`MP4Optimize`
//! del shim, la verificación posterior (estructura, ganancias, etiquetas y
//! metadatos no gestionados), el `fsync`, la preservación de permisos y
//! timestamps y el `rename` atómico final.

use std::fs::{self, File, FileTimes};
use std::io::{Read, Write};
use std::path::Path;
use std::time::SystemTime;

use mp3gain_core::{Error, ProgressStage, Result, WorkControl};
use tempfile::Builder;

use crate::backend::map_aac_error;
use crate::ffi::{AacApplyInfo, apply_with_info, metadata_fingerprint};
use crate::{
    AacAnalysis, AacInfo, AacTagUpdates, AacTags, TAG_ALBUM_GAIN, TAG_ALBUM_MINMAX, TAG_ALBUM_PEAK,
    TAG_TRACK_GAIN, TAG_TRACK_MINMAX, TAG_TRACK_PEAK, TAG_UNDO, analyze, probe, read_tags,
};

/// Resultado de una edición AAC atómica.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AacEditOutcome {
    /// Bytes finales del archivo escrito.
    pub bytes_written: u64,
    /// Campos `global_gain` modificados.
    pub patched_fields: u64,
}

fn io_context(step: &str, error: std::io::Error) -> Error {
    Error::Io(std::io::Error::new(
        error.kind(),
        format!("{step}: {error}"),
    ))
}

fn copy_with_control(source: &Path, dest: &Path, control: &WorkControl) -> Result<()> {
    let mut input = File::open(source).map_err(|error| io_context("abrir original", error))?;
    let mut output = File::create(dest).map_err(|error| io_context("crear copia", error))?;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        control.check_cancelled()?;
        let read = input
            .read(&mut buffer)
            .map_err(|error| io_context("leer original", error))?;
        if read == 0 {
            break;
        }
        output
            .write_all(&buffer[..read])
            .map_err(|error| io_context("escribir copia", error))?;
    }
    output
        .flush()
        .map_err(|error| io_context("volcar copia", error))?;
    Ok(())
}

fn verify_structure(before: &AacInfo, after: &AacInfo) -> Result<()> {
    if before.sample_rate != after.sample_rate
        || before.channels != after.channels
        || before.decode_channels != after.decode_channels
        || before.sample_count != after.sample_count
    {
        return Err(Error::Verification(
            "la estructura o la configuración de códec cambió tras la edición AAC".to_string(),
        ));
    }
    Ok(())
}

fn approx_equal(left: f64, right: f64) -> bool {
    (left - right).abs() <= 0.005_1
}

fn check_float_tag(
    label: &str,
    update: Option<f64>,
    clear: bool,
    before: Option<f64>,
    after: Option<f64>,
) -> Result<()> {
    if let Some(expected) = update {
        match after {
            Some(actual) if approx_equal(actual, expected) => Ok(()),
            _ => Err(Error::Verification(format!(
                "la etiqueta {label} no coincide con el valor escrito"
            ))),
        }
    } else if clear {
        if after.is_none() {
            Ok(())
        } else {
            Err(Error::Verification(format!(
                "la etiqueta {label} no se borró"
            )))
        }
    } else if after == before {
        Ok(())
    } else {
        Err(Error::Verification(format!(
            "la etiqueta {label} cambió sin solicitarse"
        )))
    }
}

fn check_pair_tag(
    label: &str,
    update: Option<(i32, i32)>,
    clear: bool,
    before: Option<(i32, i32)>,
    after: Option<(i32, i32)>,
) -> Result<()> {
    if let Some(expected) = update {
        if after == Some(expected) {
            Ok(())
        } else {
            Err(Error::Verification(format!(
                "la etiqueta {label} no coincide con el valor escrito"
            )))
        }
    } else if clear {
        if after.is_none() {
            Ok(())
        } else {
            Err(Error::Verification(format!(
                "la etiqueta {label} no se borró"
            )))
        }
    } else if after == before {
        Ok(())
    } else {
        Err(Error::Verification(format!(
            "la etiqueta {label} cambió sin solicitarse"
        )))
    }
}

fn verify_tags(
    before: &AacTags,
    after: &AacTags,
    updates: &AacTagUpdates,
    clear_mask: u32,
) -> Result<()> {
    check_float_tag(
        "replaygain_track_gain",
        updates.track_gain,
        clear_mask & TAG_TRACK_GAIN != 0,
        before.track_gain,
        after.track_gain,
    )?;
    check_float_tag(
        "replaygain_album_gain",
        updates.album_gain,
        clear_mask & TAG_ALBUM_GAIN != 0,
        before.album_gain,
        after.album_gain,
    )?;
    check_float_tag(
        "replaygain_track_peak",
        updates.track_peak,
        clear_mask & TAG_TRACK_PEAK != 0,
        before.track_peak,
        after.track_peak,
    )?;
    check_float_tag(
        "replaygain_album_peak",
        updates.album_peak,
        clear_mask & TAG_ALBUM_PEAK != 0,
        before.album_peak,
        after.album_peak,
    )?;
    check_pair_tag(
        "replaygain_track_minmax",
        updates.track_minmax,
        clear_mask & TAG_TRACK_MINMAX != 0,
        before.track_minmax,
        after.track_minmax,
    )?;
    check_pair_tag(
        "replaygain_album_minmax",
        updates.album_minmax,
        clear_mask & TAG_ALBUM_MINMAX != 0,
        before.album_minmax,
        after.album_minmax,
    )?;
    check_pair_tag(
        "replaygain_undo",
        updates.undo,
        clear_mask & TAG_UNDO != 0,
        before.undo,
        after.undo,
    )
}

struct AnalyzeProgress<'a> {
    control: &'a WorkControl,
    stage: ProgressStage,
    last: i32,
}

impl<'a> AnalyzeProgress<'a> {
    fn new(control: &'a WorkControl, stage: ProgressStage) -> Self {
        Self {
            control,
            stage,
            last: -1,
        }
    }

    fn report(&mut self, percent: u32) -> bool {
        if self.control.is_cancelled() {
            return false;
        }
        let Ok(percent_i32) = i32::try_from(percent) else {
            return false;
        };
        if percent_i32 > self.last {
            self.last = percent_i32;
            self.control.report(self.stage, u64::from(percent), 0);
        }
        true
    }
}

fn analyze_verified(path: &Path, control: &WorkControl) -> Result<AacAnalysis> {
    let local = control.clone().with_total_bytes(100);
    let mut progress = AnalyzeProgress::new(&local, ProgressStage::Verify);
    analyze(
        path,
        |_samples, _channels| true,
        |percent| progress.report(percent),
    )
    .map_err(map_aac_error)
}

fn gains_equal(before: &AacAnalysis, after: &AacAnalysis) -> bool {
    before.min_gain == after.min_gain
        && before.max_gain == after.max_gain
        && before.decoded_frames == after.decoded_frames
        && (before.peak_amplitude - after.peak_amplitude).abs() <= 1e-6
}

fn restore_times(
    path: &Path,
    accessed: Option<SystemTime>,
    modified: Option<SystemTime>,
) -> Result<()> {
    if accessed.is_none() && modified.is_none() {
        return Ok(());
    }
    let file = File::options().write(true).open(path)?;
    let mut times = FileTimes::new();
    if let Some(accessed) = accessed {
        times = times.set_accessed(accessed);
    }
    if let Some(modified) = modified {
        times = times.set_modified(modified);
    }
    file.set_times(times)?;
    Ok(())
}

/// Aplica ganancia y etiquetas a `path` de forma atómica y verificada.
pub(crate) fn edit_file_atomic(
    path: &Path,
    left: i32,
    right: i32,
    updates: &AacTagUpdates,
    clear_mask: u32,
    preserve_timestamps: bool,
    control: &WorkControl,
) -> Result<AacEditOutcome> {
    control.check_cancelled()?;
    let original_metadata = fs::metadata(path).map_err(|error| io_context("metadata", error))?;
    let original_permissions = original_metadata.permissions();
    let original_accessed = original_metadata.accessed().ok();
    let original_modified = original_metadata.modified().ok();

    let before_info = probe(path).map_err(map_aac_error)?;
    let before_tags = read_tags(path).map_err(map_aac_error)?;
    let before_metadata_hash = metadata_fingerprint(path).map_err(map_aac_error)?;

    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let work_temp = Builder::new()
        .prefix(".mp3gain-")
        .suffix(".aacwork.tmp")
        .tempfile_in(parent)
        .map_err(|error| io_context("crear temporal de trabajo", error))?;
    let work_path = work_temp.into_temp_path();
    copy_with_control(path, &work_path, control)?;

    let output_temp = Builder::new()
        .prefix(".mp3gain-")
        .suffix(".aacout.tmp")
        .tempfile_in(parent)
        .map_err(|error| io_context("crear temporal de salida", error))?;
    let output_path = output_temp.into_temp_path();

    let edit_control = control.clone().with_total_bytes(100);
    let mut edit_progress = AnalyzeProgress::new(&edit_control, ProgressStage::Edit);
    let mut apply_info = AacApplyInfo::default();
    apply_with_info(
        &work_path,
        &output_path,
        left,
        right,
        updates,
        clear_mask,
        |percent| edit_progress.report(percent),
        &mut apply_info,
    )
    .map_err(map_aac_error)?;

    control.check_cancelled()?;
    let after_info = probe(&output_path).map_err(map_aac_error)?;
    verify_structure(&before_info, &after_info)?;

    if apply_info.modified_fields > 0 {
        let analysis = analyze_verified(&output_path, control)?;
        if analysis.min_gain != apply_info.min_gain || analysis.max_gain != apply_info.max_gain {
            return Err(Error::Verification(format!(
                "ganancias AAC inesperadas tras la edición: min {}/{} max {}/{}",
                analysis.min_gain, apply_info.min_gain, analysis.max_gain, apply_info.max_gain
            )));
        }
    } else {
        let before_analysis = analyze_verified(path, control)?;
        let after_analysis = analyze_verified(&output_path, control)?;
        if !gains_equal(&before_analysis, &after_analysis) {
            return Err(Error::Verification(
                "las muestras de audio AAC cambiaron en una operación sin cambio de ganancia"
                    .to_string(),
            ));
        }
    }

    let after_tags = read_tags(&output_path).map_err(map_aac_error)?;
    verify_tags(&before_tags, &after_tags, updates, clear_mask)?;

    let after_metadata_hash = metadata_fingerprint(&output_path).map_err(map_aac_error)?;
    if before_metadata_hash != after_metadata_hash {
        return Err(Error::Verification(
            "los metadatos no gestionados cambiaron tras la edición AAC".to_string(),
        ));
    }

    control.check_cancelled()?;
    let output_file = File::options()
        .write(true)
        .open(&output_path)
        .map_err(|error| io_context("abrir salida", error))?;
    output_file
        .sync_all()
        .map_err(|error| io_context("sincronizar salida", error))?;
    drop(output_file);
    fs::set_permissions(&output_path, original_permissions)
        .map_err(|error| io_context("permisos de salida", error))?;
    let bytes_written = fs::metadata(&output_path)
        .map_err(|error| io_context("metadata de salida", error))?
        .len();
    if let Err(error) = output_path.persist(path) {
        // En Windows el temporal hereda el atributo de solo lectura del
        // original; si el reemplazo falla hay que quitarlo para que TempPath
        // pueda eliminarlo al salir del error y no queden temporales huérfanos.
        #[cfg(windows)]
        {
            let temp_path: &Path = &error.path;
            if let Ok(metadata) = fs::metadata(temp_path) {
                let mut permissions = metadata.permissions();
                if permissions.readonly() {
                    // Solo se ejecuta en Windows, donde `set_readonly(false)`
                    // limpia el atributo FILE_ATTRIBUTE_READONLY.
                    #[allow(clippy::permissions_set_readonly_false)]
                    permissions.set_readonly(false);
                    let _ = fs::set_permissions(temp_path, permissions);
                }
            }
        }
        return Err(io_context("reemplazar original", error.error));
    }
    if preserve_timestamps {
        restore_times(path, original_accessed, original_modified)?;
    }
    #[cfg(unix)]
    {
        if let Ok(directory) = File::open(parent) {
            let _ = directory.sync_all();
        }
    }
    Ok(AacEditOutcome {
        bytes_written,
        patched_fields: u64::from(apply_info.modified_fields),
    })
}
