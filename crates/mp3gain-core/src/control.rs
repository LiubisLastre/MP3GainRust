//! Control cooperativo de progreso y cancelación compartido por el workspace.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Error, Result};

/// Etapa de una operación de E/S o análisis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressStage {
    /// Escaneo de la estructura MP3.
    Scan,
    /// Decodificación para análisis ReplayGain o de amplitud.
    Decode,
    /// Edición o reescritura del audio.
    Edit,
    /// Verificación posterior a la escritura.
    Verify,
    /// Lectura o escritura de etiquetas.
    Tag,
}

/// Instantánea del progreso de una operación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Etapa activa.
    pub stage: ProgressStage,
    /// Unidades completadas (normalmente bytes procesados).
    pub done: u64,
    /// Total esperado si se conoce.
    pub total: Option<u64>,
    /// Frames MP3 procesados cuando la etapa lo permite.
    pub frames: u64,
}

impl Progress {
    /// Fracción completada en el rango `0.0..=1.0` si se conoce el total.
    #[must_use]
    pub fn fraction(&self) -> Option<f64> {
        self.total
            .filter(|&total| total > 0)
            .map(|total| (self.done as f64 / total as f64).clamp(0.0, 1.0))
    }
}

/// Token de cancelación cooperativa clonable y seguro entre hilos.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Crea un token nuevo sin cancelar.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Marca la operación como cancelada.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Devuelve `true` si la operación fue cancelada.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Vuelve a poner el token en estado no cancelado.
    pub fn reset(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }
}

/// Callback de progreso compartido y seguro entre hilos.
pub type ProgressCallback = Arc<dyn Fn(Progress) + Send + Sync>;

/// Control cooperativo de una operación: cancelación, progreso y total esperado.
#[derive(Clone, Default)]
pub struct WorkControl {
    cancel: CancelToken,
    progress: Option<ProgressCallback>,
    total_bytes: Option<u64>,
}

impl WorkControl {
    /// Crea un control con un token de cancelación y un callback opcional.
    #[must_use]
    pub fn new(cancel: CancelToken, progress: Option<ProgressCallback>) -> Self {
        Self {
            cancel,
            progress,
            total_bytes: None,
        }
    }

    /// Crea un control que solo comprueba cancelación.
    #[must_use]
    pub fn cancellation_only(cancel: CancelToken) -> Self {
        Self::new(cancel, None)
    }

    /// Crea un control con un callback de progreso y un token nuevo.
    #[must_use]
    pub fn with_progress(progress: ProgressCallback) -> Self {
        Self::new(CancelToken::new(), Some(progress))
    }

    /// Devuelve el token de cancelación asociado.
    #[must_use]
    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    /// Fija el total esperado en bytes usado en los eventos de progreso.
    #[must_use]
    pub fn with_total_bytes(mut self, total: u64) -> Self {
        self.total_bytes = Some(total);
        self
    }

    /// Devuelve el total esperado en bytes, si está fijado.
    #[must_use]
    pub fn total_bytes(&self) -> Option<u64> {
        self.total_bytes
    }

    /// Devuelve `true` si el token fue cancelado.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Devuelve [`Error::Cancelled`] si la operación fue cancelada.
    ///
    /// # Errors
    /// Devuelve [`Error::Cancelled`] cuando el token está cancelado.
    pub fn check_cancelled(&self) -> Result<()> {
        if self.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Emite un evento de progreso si hay callback configurado.
    pub fn report(&self, stage: ProgressStage, done: u64, frames: u64) {
        self.report_with_total(stage, done, self.total_bytes, frames);
    }

    /// Emite un evento de progreso con un total explícito, útil cuando el
    /// total se conoce dentro de la operación y no se fijó en el control.
    pub fn report_with_total(
        &self,
        stage: ProgressStage,
        done: u64,
        total: Option<u64>,
        frames: u64,
    ) {
        if let Some(callback) = &self.progress {
            callback(Progress {
                stage,
                done,
                total,
                frames,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn cancel_token_is_shared_between_clones() {
        let token = CancelToken::new();
        let clone = token.clone();
        assert!(!clone.is_cancelled());
        token.cancel();
        assert!(clone.is_cancelled());
        clone.reset();
        assert!(!token.is_cancelled());
    }

    #[test]
    fn work_control_reports_progress_and_checks_cancellation() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let callback: ProgressCallback = Arc::new(move |progress| {
            sink.lock().expect("lock").push(progress);
        });
        let control = WorkControl::new(CancelToken::new(), Some(callback)).with_total_bytes(200);
        control.report(ProgressStage::Scan, 50, 2);
        assert!(control.check_cancelled().is_ok());
        control.cancel_token().cancel();
        assert!(matches!(control.check_cancelled(), Err(Error::Cancelled)));
        let recorded = events.lock().expect("lock");
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].total, Some(200));
        assert_eq!(recorded[0].fraction(), Some(0.25));
    }
}
