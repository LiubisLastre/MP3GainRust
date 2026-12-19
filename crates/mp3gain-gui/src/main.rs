//! Punto de entrada del binario `mp3gain-gui`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use iced::Task;
use mp3gain_gui::app::{self, AppState};
use mp3gain_gui::settings::Settings;

fn main() -> iced::Result {
    let loaded = Settings::load_default();
    let state = AppState::new(loaded.settings, loaded.warning);
    let window = state.window_settings();
    iced::application(mp3gain_gui::APP_NAME, app::update, app::view)
        .theme(app::theme)
        .subscription(app::subscription)
        .window(window)
        .antialiasing(true)
        .run_with(move || (state, Task::none()))
}
