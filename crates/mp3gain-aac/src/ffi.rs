//! Frontera FFI con el shim C++.
//!
//! Todo el código `unsafe` del crate está confinado a este módulo (ver
//! ADR 0006). Las llamadas se serializan con un mutex de proceso porque las
//! copias modificadas de `decoder.c`/`syntax.c` de AACGain usan el estado
//! global `theGainData`.

use std::ffi::{CString, c_char, c_void};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use crate::{
    AacAnalysis, AacError, AacInfo, AacTagUpdates, AacTags, TAG_ALBUM_GAIN, TAG_ALBUM_MINMAX,
    TAG_ALBUM_PEAK, TAG_TRACK_GAIN, TAG_TRACK_MINMAX, TAG_TRACK_PEAK, TAG_UNDO,
};

const ERR_BUF_LEN: usize = 512;

static AAC_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    AAC_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct ProbeInfoC {
    sample_rate: u32,
    channels: u32,
    decode_channels: u32,
    sample_count: u64,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct ScanInfoC {
    sample_rate: u32,
    channels: u32,
    decode_channels: u32,
    sample_count: u64,
    decoded_frames: u64,
    min_gain: u8,
    max_gain: u8,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct TagsC {
    has_track_gain: i32,
    track_gain: f64,
    has_album_gain: i32,
    album_gain: f64,
    has_track_peak: i32,
    track_peak: f64,
    has_album_peak: i32,
    album_peak: f64,
    has_track_minmax: i32,
    track_minmax_min: i32,
    track_minmax_max: i32,
    has_album_minmax: i32,
    album_minmax_min: i32,
    album_minmax_max: i32,
    has_undo: i32,
    undo_left: i32,
    undo_right: i32,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct TagUpdatesC {
    set_mask: u32,
    track_gain: f64,
    album_gain: f64,
    track_peak: f64,
    album_peak: f64,
    track_minmax_min: i32,
    track_minmax_max: i32,
    album_minmax_min: i32,
    album_minmax_max: i32,
    undo_left: i32,
    undo_right: i32,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
struct ApplyInfoC {
    modified_fields: u32,
    min_gain: u8,
    max_gain: u8,
}

/// Información devuelta por una edición AAC sobre los campos modificados.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct AacApplyInfo {
    /// Campos `global_gain` modificados (0 si solo se tocaron etiquetas).
    pub modified_fields: u32,
    /// Menor `global_gain` no nulo resultante si se modificó alguno.
    pub min_gain: u8,
    /// Mayor `global_gain` resultante si se modificó alguno.
    pub max_gain: u8,
}

type ProgressCb = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type PcmCb = unsafe extern "C" fn(*mut c_void, *const f64, u32, u32) -> i32;

// SAFETY: las firmas coinciden con el ABI C de `shim/mp3gain_aac_ffi.h`
// (`#[repr(C)]` en los structs, mismos tipos y orden). Todas las llamadas se
// hacen bajo `AAC_LOCK` con punteros válidos durante la llamada y el shim no
// los retiene tras volver.
unsafe extern "C" {
    fn mp3gain_aac_probe(
        path: *const c_char,
        out_info: *mut ProbeInfoC,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn mp3gain_aac_analyze(
        path: *const c_char,
        progress: Option<ProgressCb>,
        progress_user: *mut c_void,
        pcm: Option<PcmCb>,
        pcm_user: *mut c_void,
        out_scan: *mut ScanInfoC,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn mp3gain_aac_read_tags(
        path: *const c_char,
        out_tags: *mut TagsC,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;

    fn mp3gain_aac_metadata_fingerprint(
        path: *const c_char,
        out_hash: *mut u64,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;

    #[allow(clippy::too_many_arguments)]
    fn mp3gain_aac_apply(
        input_path: *const c_char,
        output_path: *const c_char,
        left_gain: i32,
        right_gain: i32,
        updates: *const TagUpdatesC,
        clear_mask: u32,
        out_info: *mut ApplyInfoC,
        progress: Option<ProgressCb>,
        progress_user: *mut c_void,
        err: *mut c_char,
        err_len: usize,
    ) -> i32;
}

fn path_to_cstring(path: &Path) -> Result<CString, AacError> {
    let text = path
        .to_str()
        .ok_or_else(|| AacError::InvalidPath(path.display().to_string()))?;
    CString::new(text).map_err(|_| AacError::InvalidPath(path.display().to_string()))
}

fn error_string(buf: &[u8]) -> String {
    let end = buf.iter().position(|&byte| byte == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

fn status_error(code: i32, message: String) -> AacError {
    match code {
        1 => AacError::InvalidArgument(message),
        2 => AacError::Io(message),
        3 => AacError::NotMp4,
        4 => AacError::DrmProtected,
        5 => AacError::AlacUnsupported,
        6 => AacError::HeAacUnsupported,
        7 => AacError::MultipleAudioTracks,
        8 => AacError::NoSamples,
        9 => AacError::FormatNotRecognized(message),
        10 => AacError::Decode(message),
        11 => AacError::WrapNotAllowed,
        12 => AacError::ChannelGainUnsupported,
        13 => AacError::Tags(message),
        14 => AacError::Container(message),
        15 => AacError::Cancelled,
        _ => AacError::Internal(message),
    }
}

impl From<&AacTagUpdates> for TagUpdatesC {
    fn from(updates: &AacTagUpdates) -> Self {
        let mut out = Self::default();
        if let Some(value) = updates.track_gain {
            out.set_mask |= TAG_TRACK_GAIN;
            out.track_gain = value;
        }
        if let Some(value) = updates.album_gain {
            out.set_mask |= TAG_ALBUM_GAIN;
            out.album_gain = value;
        }
        if let Some(value) = updates.track_peak {
            out.set_mask |= TAG_TRACK_PEAK;
            out.track_peak = value;
        }
        if let Some(value) = updates.album_peak {
            out.set_mask |= TAG_ALBUM_PEAK;
            out.album_peak = value;
        }
        if let Some((min, max)) = updates.track_minmax {
            out.set_mask |= TAG_TRACK_MINMAX;
            out.track_minmax_min = min;
            out.track_minmax_max = max;
        }
        if let Some((min, max)) = updates.album_minmax {
            out.set_mask |= TAG_ALBUM_MINMAX;
            out.album_minmax_min = min;
            out.album_minmax_max = max;
        }
        if let Some((left, right)) = updates.undo {
            out.set_mask |= TAG_UNDO;
            out.undo_left = left;
            out.undo_right = right;
        }
        out
    }
}

impl From<&TagsC> for AacTags {
    fn from(tags: &TagsC) -> Self {
        Self {
            track_gain: (tags.has_track_gain != 0).then_some(tags.track_gain),
            album_gain: (tags.has_album_gain != 0).then_some(tags.album_gain),
            track_peak: (tags.has_track_peak != 0).then_some(tags.track_peak),
            album_peak: (tags.has_album_peak != 0).then_some(tags.album_peak),
            track_minmax: (tags.has_track_minmax != 0)
                .then_some((tags.track_minmax_min, tags.track_minmax_max)),
            album_minmax: (tags.has_album_minmax != 0)
                .then_some((tags.album_minmax_min, tags.album_minmax_max)),
            undo: (tags.has_undo != 0).then_some((tags.undo_left, tags.undo_right)),
        }
    }
}

struct PcmState<F> {
    callback: F,
    peak: f64,
}

// SAFETY: `progress_trampoline` solo se invoca desde el shim con un `user`
// que apunta a un closure `P` vivo durante la llamada FFI; captura cualquier
// pánico para no desenrollar a través de la frontera C.
unsafe extern "C" fn progress_trampoline<P: FnMut(u32) -> bool>(
    user: *mut c_void,
    percent: u32,
) -> i32 {
    if user.is_null() {
        return 1;
    }
    // SAFETY: `user` apunta a un closure `P` vivo durante la llamada FFI; las
    // llamadas están serializadas por `AAC_LOCK`.
    let callback = unsafe { &mut *user.cast::<P>() };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(percent)));
    match result {
        Ok(true) => 0,
        Ok(false) | Err(_) => 1,
    }
}

// SAFETY: `pcm_trampoline` valida el puntero y la longitud antes de crear el
// slice, que solo vive durante la llamada; captura pánicos para no desenrollar
// a través de la frontera C.
unsafe extern "C" fn pcm_trampoline<F: FnMut(&[f64], u8) -> bool>(
    user: *mut c_void,
    samples: *const f64,
    sample_count: u32,
    channels: u32,
) -> i32 {
    if user.is_null() {
        return 1;
    }
    let count = sample_count as usize;
    if samples.is_null() && count > 0 {
        return 1;
    }
    // SAFETY: `user` apunta a `PcmState<F>` vivo; `samples` apunta a
    // `sample_count` doubles válidos mientras dura la llamada FFI.
    let state = unsafe { &mut *user.cast::<PcmState<F>>() };
    let slice: &[f64] = if count == 0 {
        &[]
    } else {
        // SAFETY: `samples` no es nulo (se comprobó arriba) y apunta a `count`
        // doubles válidos durante la llamada FFI.
        unsafe { std::slice::from_raw_parts(samples, count) }
    };
    let channel_count = u8::try_from(channels).unwrap_or(0);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for &sample in slice {
            let amplitude = sample.abs();
            if amplitude > state.peak {
                state.peak = amplitude;
            }
        }
        (state.callback)(slice, channel_count)
    }));
    match result {
        Ok(true) => 0,
        Ok(false) | Err(_) => 1,
    }
}

pub(crate) fn probe(path: &Path) -> Result<AacInfo, AacError> {
    let _guard = lock();
    let c_path = path_to_cstring(path)?;
    let mut err_buf = [0u8; ERR_BUF_LEN];
    let mut info = ProbeInfoC::default();
    // SAFETY: los punteros son válidos durante la llamada y el búfer de error
    // tiene `ERR_BUF_LEN` bytes.
    let code = unsafe {
        mp3gain_aac_probe(
            c_path.as_ptr(),
            &mut info,
            err_buf.as_mut_ptr().cast::<c_char>(),
            err_buf.len(),
        )
    };
    if code != 0 {
        return Err(status_error(code, error_string(&err_buf)));
    }
    let channels = u8::try_from(info.channels)
        .map_err(|_| AacError::Internal("canales fuera de rango".to_string()))?;
    let decode_channels = u8::try_from(info.decode_channels)
        .map_err(|_| AacError::Internal("canales de decodificación fuera de rango".to_string()))?;
    Ok(AacInfo {
        sample_rate: info.sample_rate,
        channels,
        decode_channels,
        sample_count: info.sample_count,
    })
}

pub(crate) fn analyze<F, P>(
    path: &Path,
    on_pcm: F,
    mut on_progress: P,
) -> Result<AacAnalysis, AacError>
where
    F: FnMut(&[f64], u8) -> bool,
    P: FnMut(u32) -> bool,
{
    let _guard = lock();
    let c_path = path_to_cstring(path)?;
    let mut err_buf = [0u8; ERR_BUF_LEN];
    let mut scan = ScanInfoC::default();
    let mut pcm_state = PcmState {
        callback: on_pcm,
        peak: 0.0,
    };
    let progress_ptr = (&mut on_progress as *mut P).cast::<c_void>();
    let pcm_ptr = (&mut pcm_state as *mut PcmState<F>).cast::<c_void>();
    // SAFETY: los punteros a estado y los callbacks son válidos durante la
    // llamada; el shim no los retiene tras volver.
    let code = unsafe {
        mp3gain_aac_analyze(
            c_path.as_ptr(),
            Some(progress_trampoline::<P>),
            progress_ptr,
            Some(pcm_trampoline::<F>),
            pcm_ptr,
            &mut scan,
            err_buf.as_mut_ptr().cast::<c_char>(),
            err_buf.len(),
        )
    };
    if code != 0 {
        return Err(status_error(code, error_string(&err_buf)));
    }
    let channels = u8::try_from(scan.channels)
        .map_err(|_| AacError::Internal("canales fuera de rango".to_string()))?;
    let decode_channels = u8::try_from(scan.decode_channels)
        .map_err(|_| AacError::Internal("canales de decodificación fuera de rango".to_string()))?;
    Ok(AacAnalysis {
        sample_rate: scan.sample_rate,
        channels,
        decode_channels,
        sample_count: scan.sample_count,
        decoded_frames: scan.decoded_frames,
        min_gain: scan.min_gain,
        max_gain: scan.max_gain,
        peak_amplitude: pcm_state.peak * 32768.0,
    })
}

pub(crate) fn read_tags(path: &Path) -> Result<AacTags, AacError> {
    let _guard = lock();
    let c_path = path_to_cstring(path)?;
    let mut err_buf = [0u8; ERR_BUF_LEN];
    let mut tags = TagsC::default();
    // SAFETY: los punteros son válidos durante la llamada.
    let code = unsafe {
        mp3gain_aac_read_tags(
            c_path.as_ptr(),
            &mut tags,
            err_buf.as_mut_ptr().cast::<c_char>(),
            err_buf.len(),
        )
    };
    if code != 0 {
        return Err(status_error(code, error_string(&err_buf)));
    }
    Ok(AacTags::from(&tags))
}

/// Huella de los metadatos `ilst` no gestionados por MP3Gain.
pub(crate) fn metadata_fingerprint(path: &Path) -> Result<u64, AacError> {
    let _guard = lock();
    let c_path = path_to_cstring(path)?;
    let mut err_buf = [0u8; ERR_BUF_LEN];
    let mut hash = 0u64;
    // SAFETY: los punteros son válidos durante la llamada y el búfer de error
    // tiene `ERR_BUF_LEN` bytes.
    let code = unsafe {
        mp3gain_aac_metadata_fingerprint(
            c_path.as_ptr(),
            &mut hash,
            err_buf.as_mut_ptr().cast::<c_char>(),
            err_buf.len(),
        )
    };
    if code != 0 {
        return Err(status_error(code, error_string(&err_buf)));
    }
    Ok(hash)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_with_info<P>(
    input: &Path,
    output: &Path,
    left_gain: i32,
    right_gain: i32,
    updates: &AacTagUpdates,
    clear_mask: u32,
    mut progress: P,
    apply_info: &mut AacApplyInfo,
) -> Result<(), AacError>
where
    P: FnMut(u32) -> bool,
{
    let _guard = lock();
    let c_input = path_to_cstring(input)?;
    let c_output = path_to_cstring(output)?;
    let c_updates = TagUpdatesC::from(updates);
    let mut err_buf = [0u8; ERR_BUF_LEN];
    let progress_ptr = (&mut progress as *mut P).cast::<c_void>();
    let mut info_c = ApplyInfoC::default();
    // SAFETY: los punteros son válidos durante la llamada y el shim no los
    // retiene tras volver.
    let code = unsafe {
        mp3gain_aac_apply(
            c_input.as_ptr(),
            c_output.as_ptr(),
            left_gain,
            right_gain,
            &c_updates,
            clear_mask,
            &mut info_c,
            Some(progress_trampoline::<P>),
            progress_ptr,
            err_buf.as_mut_ptr().cast::<c_char>(),
            err_buf.len(),
        )
    };
    if code != 0 {
        return Err(status_error(code, error_string(&err_buf)));
    }
    apply_info.modified_fields = info_c.modified_fields;
    apply_info.min_gain = info_c.min_gain;
    apply_info.max_gain = info_c.max_gain;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply<P>(
    input: &Path,
    output: &Path,
    left_gain: i32,
    right_gain: i32,
    updates: &AacTagUpdates,
    clear_mask: u32,
    progress: P,
) -> Result<(), AacError>
where
    P: FnMut(u32) -> bool,
{
    let mut info = AacApplyInfo::default();
    apply_with_info(
        input, output, left_gain, right_gain, updates, clear_mask, progress, &mut info,
    )
}
