//! Iconos SVG embebidos y utilidades para dibujarlos.

use std::sync::LazyLock;

use iced::widget::svg::{Handle, Svg};
use iced::{Element, Length};

use crate::app::Message;
use crate::theme::{self, Tone};

macro_rules! icon_handle {
    ($name:ident, $file:literal) => {
        /// Identificador compartido del icono embebido.
        pub(crate) fn $name() -> Handle {
            static HANDLE: LazyLock<Handle> = LazyLock::new(|| {
                Handle::from_memory(&include_bytes!(concat!("../../assets/icons/", $file))[..])
            });
            HANDLE.clone()
        }
    };
}

icon_handle!(logo_handle, "logo.svg");
icon_handle!(file_plus_handle, "file-plus.svg");
icon_handle!(folder_plus_handle, "folder-plus.svg");
icon_handle!(playlist_handle, "playlist.svg");
icon_handle!(trash_handle, "trash.svg");
icon_handle!(wave_handle, "wave.svg");
icon_handle!(disc_handle, "disc.svg");
icon_handle!(activity_handle, "activity.svg");
icon_handle!(rotate_ccw_handle, "rotate-ccw.svg");
icon_handle!(check_circle_handle, "check-circle.svg");
icon_handle!(layers_handle, "layers.svg");
icon_handle!(gauge_handle, "gauge.svg");
icon_handle!(sliders_handle, "sliders.svg");
icon_handle!(undo_handle, "undo.svg");
icon_handle!(tag_handle, "tag.svg");
icon_handle!(upload_handle, "upload.svg");
icon_handle!(download_handle, "download.svg");
icon_handle!(save_handle, "save.svg");
icon_handle!(folder_open_handle, "folder-open.svg");
icon_handle!(columns_handle, "columns.svg");
icon_handle!(list_handle, "list.svg");
icon_handle!(cog_handle, "cog.svg");
icon_handle!(info_handle, "info.svg");
icon_handle!(x_handle, "x.svg");
icon_handle!(alert_triangle_handle, "alert-triangle.svg");
icon_handle!(alert_circle_handle, "alert-circle.svg");
icon_handle!(square_handle, "square.svg");
icon_handle!(minus_square_handle, "minus-square.svg");
icon_handle!(check_square_handle, "check-square.svg");
icon_handle!(grip_vertical_handle, "grip-vertical.svg");

/// Dibuja un icono tintado con un tono semántico.
pub(crate) fn icon<'a>(handle: Handle, size: f32, tone: Tone) -> Element<'a, Message> {
    Svg::new(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(theme::svg_tone(tone))
        .into()
}

/// Dibuja el logotipo de la aplicación conservando sus colores.
pub(crate) fn logo<'a>(size: f32) -> Element<'a, Message> {
    Svg::new(logo_handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}
