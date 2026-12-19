//! Biblioteca y estado de la GUI de MP3Gain.
//!
//! La lógica de estado, preferencias y trabajos se mantiene separada de las
//! vistas de Iced para poder probarla sin abrir una ventana.

#![forbid(unsafe_code)]

pub mod app;
pub mod formats;
pub mod job;
pub mod registry;
pub mod settings;
pub mod theme;
pub mod ui;
pub mod workers;

/// Nombre visible de la aplicación (`MP3Gain Rust`, fork de MP3Gain/AACGain).
pub const APP_NAME: &str = "MP3Gain Rust";
