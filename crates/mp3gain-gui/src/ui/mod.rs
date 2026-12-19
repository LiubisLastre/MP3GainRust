//! Vistas y componentes visuales de la GUI.
//!
//! La vista principal y los diálogos comparten un conjunto de componentes
//! (tarjetas, insignias, avisos, botones y controles segmentados) para mantener
//! una apariencia coherente y una jerarquía visual clara.

mod dialogs;
mod icons;
mod main;
mod settings;
mod table;

use iced::widget::svg::Handle;
use iced::widget::{
    Space, button, column, container, opaque, row, scrollable, stack, text, toggler, tooltip,
};
use iced::{Alignment, Element, Fill, Font, Length, Padding, Theme};
use mp3gain_i18n::{Lang, text as tr};

use crate::app::{AppState, DialogState, FileRow, Message, RowStatus};
use crate::theme::{self, Tone};

/// Vista principal de la aplicación con la capa modal activa, si existe.
pub fn view(state: &AppState) -> Element<'_, Message> {
    let base = main::view_main(state);
    match state.dialog {
        DialogState::None => base,
        DialogState::Settings => modal_layer(settings::view_settings(state)),
        DialogState::About => modal_layer(dialogs::view_about(state)),
        DialogState::Logs => modal_layer(dialogs::view_logs(state)),
        DialogState::ManualGroups => modal_layer(dialogs::view_manual_groups(state)),
        DialogState::RegistryImport => modal_layer(dialogs::view_registry_import(state)),
        DialogState::ConstantGain => modal_layer(dialogs::view_constant_gain(state)),
        DialogState::Preview => modal_layer(dialogs::view_preview(state)),
        DialogState::Summary => modal_layer(dialogs::view_summary(state)),
        DialogState::ClipChoice => {
            let mut layers = stack![base];
            if state.preview.is_some() {
                layers = layers.push(modal_layer(dialogs::view_preview(state)));
            }
            layers = layers.push(modal_layer(dialogs::view_clip_choice(state)));
            layers.into()
        }
        DialogState::ErrorDetails => {
            let mut layers = stack![base];
            if state.summary.is_some() {
                layers = layers.push(modal_layer(dialogs::view_summary(state)));
            }
            layers = layers.push(modal_layer(dialogs::view_error_details(state)));
            layers.into()
        }
    }
}

/// Envuelve una vista en una capa opaca que bloquea la interacción de fondo.
pub(crate) fn modal_layer<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    opaque(content)
}

/// Descripción de la estructura común de un diálogo modal.
pub(crate) struct ModalSpec {
    title: String,
    subtitle: Option<String>,
    width: f32,
    body_height: f32,
    on_close: Option<Message>,
}

impl ModalSpec {
    /// Crea la especificación con título, ancho máximo y alto preferido del cuerpo.
    pub(crate) fn new(title: impl Into<String>, width: f32, body_height: f32) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            width,
            body_height,
            on_close: None,
        }
    }

    /// Añade un subtítulo al encabezado.
    pub(crate) fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Muestra un botón de cierre en el encabezado con el mensaje indicado.
    pub(crate) fn on_close(mut self, message: Message) -> Self {
        self.on_close = Some(message);
        self
    }
}

/// Altura disponible del cuerpo modal según el tamaño de la ventana.
pub(crate) fn modal_body_height(state: &AppState, preferred: f32) -> f32 {
    (state.settings.window.height - 260.0).clamp(120.0, preferred)
}

/// Construye la tarjeta modal centrada sobre el velo oscuro.
pub(crate) fn modal_shell<'a>(
    state: &AppState,
    spec: ModalSpec,
    body: Element<'a, Message>,
    footer: Element<'a, Message>,
) -> Element<'a, Message> {
    let lang = state.lang();
    let mut heading = column![
        text(spec.title)
            .size(theme::TEXT_TITLE)
            .font(theme::semibold())
            .style(theme::text_primary)
    ]
    .spacing(2);
    if let Some(subtitle) = spec.subtitle {
        heading = heading.push(
            text(subtitle)
                .size(theme::TEXT_LABEL)
                .style(theme::text_muted),
        );
    }
    let mut header_row = row![heading.width(Fill)]
        .spacing(12)
        .align_y(Alignment::Center);
    if let Some(message) = spec.on_close {
        header_row = header_row.push(icon_button(
            icons::x_handle(),
            tr(lang, "gui_tip_close_icon").to_string(),
            message,
        ));
    }

    let body_area: Element<'a, Message> = if spec.body_height > 0.0 {
        let height = modal_body_height(state, spec.body_height);
        container(
            scrollable(container(body).padding(Padding::from([16, 20])))
                .height(Length::Fixed(height))
                .style(theme::scrollable_style),
        )
        .width(Fill)
        .into()
    } else {
        container(body).padding(Padding::from([16, 20])).into()
    };

    let card = container(
        column![
            container(header_row).padding(Padding::from([14, 20])),
            horizontal_divider(),
            body_area,
            horizontal_divider(),
            container(footer).padding(Padding::from([12, 20])),
        ]
        .spacing(0)
        .width(Fill),
    )
    .width(Fill)
    .max_width(spec.width)
    .style(theme::modal_card);

    container(card)
        .width(Fill)
        .height(Fill)
        .center(Fill)
        .padding(24)
        .style(theme::modal_backdrop)
        .into()
}

/// Pie de diálogo con botones alineados a la derecha.
pub(crate) fn modal_footer<'a>(
    buttons: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut controls = row![Space::with_width(Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    for control in buttons {
        controls = controls.push(control);
    }
    controls.into()
}

/// Separador horizontal estándar.
pub(crate) fn horizontal_divider<'a>() -> Element<'a, Message> {
    iced::widget::horizontal_rule(1)
        .style(theme::divider)
        .into()
}

/// Separador vertical estándar.
///
/// Se envuelve en un contenedor de altura fija para que una fila no herede
/// `Length::Fill` (una regla vertical ocupa toda la altura disponible) y la
/// barra que lo contiene se estire hasta comerse el espacio de la tabla.
pub(crate) fn vertical_divider<'a>() -> Element<'a, Message> {
    container(iced::widget::vertical_rule(1).style(theme::divider))
        .height(Length::Fixed(16.0))
        .into()
}

/// Variante visual de un botón de la interfaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ButtonKind {
    /// Acción principal.
    Primary,
    /// Acción secundaria con borde.
    Secondary,
    /// Acción discreta sin fondo.
    Ghost,
    /// Enlace para acciones de datos.
    Link,
    /// Acción destructiva.
    Danger,
}

/// Envuelve un elemento con un tooltip de ayuda estilizado.
///
/// Los textos largos se limitan a un ancho legible y se ajustan en varias
/// líneas; los cortos conservan su tamaño natural.
pub(crate) fn with_tooltip<'a>(
    content: impl Into<Element<'a, Message>>,
    tooltip_text: String,
) -> Element<'a, Message> {
    let is_long = tooltip_text.chars().count() > 64;
    let label = if is_long {
        text(tooltip_text)
            .size(theme::TEXT_SMALL)
            .width(Length::Fixed(360.0))
    } else {
        text(tooltip_text).size(theme::TEXT_SMALL)
    };
    tooltip(content, label, tooltip::Position::Bottom)
        .gap(6)
        .padding(8)
        .style(theme::tooltip_box)
        .into()
}

/// Crea un botón etiquetado con icono opcional y tooltip de ayuda; sin mensaje
/// queda deshabilitado.
pub(crate) fn styled_button<'a>(
    kind: ButtonKind,
    icon: Option<Handle>,
    label: Option<String>,
    tooltip_text: String,
    message: Option<Message>,
) -> Element<'a, Message> {
    let enabled = message.is_some();
    let icon_tone = match (kind, enabled) {
        (_, false) => Tone::Muted,
        (ButtonKind::Primary, true) => Tone::OnAccent,
        (ButtonKind::Danger, true) => Tone::Danger,
        (ButtonKind::Link, true) => Tone::Accent,
        (ButtonKind::Secondary, true) => Tone::Neutral,
        (ButtonKind::Ghost, true) => Tone::Muted,
    };
    let text_size = if kind == ButtonKind::Link {
        theme::TEXT_SMALL
    } else {
        theme::TEXT_LABEL
    };
    let font = if kind == ButtonKind::Primary {
        theme::semibold()
    } else {
        Font::DEFAULT
    };
    let mut content = row![].spacing(5).align_y(Alignment::Center);
    if let Some(handle) = icon {
        let size = if kind == ButtonKind::Link { 13.0 } else { 14.0 };
        content = content.push(icons::icon(handle, size, icon_tone));
    }
    if let Some(label) = label {
        content = content.push(text(label).size(text_size).font(font));
    }
    let padding = match kind {
        ButtonKind::Primary | ButtonKind::Secondary | ButtonKind::Danger => Padding::from([5, 10]),
        ButtonKind::Ghost | ButtonKind::Link => Padding::from([4, 7]),
    };
    let style: fn(&Theme, button::Status) -> button::Style = match kind {
        ButtonKind::Primary => theme::button_primary,
        ButtonKind::Secondary => theme::button_secondary,
        ButtonKind::Ghost => theme::button_ghost,
        ButtonKind::Link => theme::button_link,
        ButtonKind::Danger => theme::button_danger,
    };
    let control = button(content).padding(padding).style(style);
    let control: Element<'a, Message> = match message {
        Some(message) => control.on_press(message).into(),
        None => control.into(),
    };
    with_tooltip(control, tooltip_text)
}

/// Botón de icono con tooltip.
pub(crate) fn icon_button<'a>(
    handle: Handle,
    tooltip_text: String,
    message: Message,
) -> Element<'a, Message> {
    with_tooltip(
        button(icons::icon(handle, 17.0, Tone::Muted))
            .on_press(message)
            .padding(6)
            .style(theme::button_icon),
        tooltip_text,
    )
}

/// Insignia redondeada con tono semántico.
pub(crate) fn badge<'a>(label: impl Into<String>, tone: Tone) -> Element<'a, Message> {
    let label = label.into();
    container(text(label).size(theme::TEXT_TINY).font(theme::semibold()))
        .padding(Padding::from([2, 8]))
        .style(move |theme| theme::badge(theme, tone))
        .into()
}

/// Recuadro de aviso con tono semántico e icono opcional.
pub(crate) fn callout<'a>(
    tone: Tone,
    handle: Option<Handle>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut line = row![].spacing(8).align_y(Alignment::Center);
    if let Some(handle) = handle {
        line = line.push(icons::icon(handle, 16.0, tone));
    }
    line = line.push(container(content.into()).width(Fill));
    container(line)
        .padding(Padding::from([8, 10]))
        .width(Fill)
        .style(move |theme| theme::callout(theme, tone))
        .into()
}

/// Micro-título en mayúsculas visuales para secciones y grupos.
pub(crate) fn section_caption<'a>(label: impl Into<String>) -> Element<'a, Message> {
    let label = label.into();
    text(label)
        .size(theme::TEXT_TINY)
        .font(theme::semibold())
        .style(theme::text_muted)
        .into()
}

/// Control segmentado de opciones excluyentes con ayuda por opción.
pub(crate) fn segmented<'a, T: Copy + PartialEq>(
    options: impl IntoIterator<Item = (T, String, String)>,
    selected: T,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message> {
    let mut controls = row![].spacing(2).align_y(Alignment::Center);
    for (value, label, tooltip_text) in options {
        let is_selected = value == selected;
        let control = button(text(label).size(theme::TEXT_SMALL).font(if is_selected {
            theme::semibold()
        } else {
            Font::DEFAULT
        }))
        .on_press(on_select(value))
        .padding(Padding::from([4, 10]))
        .style(theme::button_segment(is_selected));
        controls = controls.push(with_tooltip(control, tooltip_text));
    }
    container(controls).padding(3).style(theme::panel).into()
}

/// Fila de etiqueta y control alineado a la derecha.
pub(crate) fn field_row<'a>(
    label: impl Into<String>,
    control: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let label = label.into();
    row![
        text(label)
            .size(theme::TEXT_LABEL)
            .style(theme::text_primary),
        Space::with_width(Fill),
        control.into(),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Fill)
    .into()
}

/// Fila de preferencia booleana con interruptor y ayuda contextual.
pub(crate) fn toggle_row<'a>(
    label: String,
    description: Option<String>,
    is_toggled: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let toggle_tip = description.clone();
    let mut labels = column![
        text(label)
            .size(theme::TEXT_LABEL)
            .style(theme::text_primary)
    ]
    .spacing(2);
    if let Some(description) = description {
        labels = labels.push(
            text(description)
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
        );
    }
    let control = toggler(is_toggled)
        .on_toggle(on_toggle)
        .style(theme::toggler_style);
    let control: Element<'a, Message> = match toggle_tip {
        Some(tip) => with_tooltip(control, tip),
        None => control.into(),
    };
    row![labels.width(Fill), control]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Fill)
        .into()
}

/// Tarjeta numérica para resúmenes.
pub(crate) fn stat_tile<'a>(value: String, label: String, tone: Tone) -> Element<'a, Message> {
    container(
        column![
            text(value)
                .size(theme::TEXT_TITLE)
                .font(theme::semibold())
                .style(theme::tone_text(tone)),
            text(label).size(theme::TEXT_SMALL).style(theme::text_muted),
        ]
        .spacing(2)
        .align_x(Alignment::Center)
        .width(Fill),
    )
    .padding(Padding::from([10, 12]))
    .width(Fill)
    .style(theme::panel)
    .into()
}

/// Tono semántico asociado al estado de una fila.
pub(crate) fn status_tone(status: RowStatus) -> Tone {
    match status {
        RowStatus::Queued => Tone::Muted,
        RowStatus::Analyzing => Tone::Info,
        RowStatus::Analyzed | RowStatus::Planned => Tone::Accent,
        RowStatus::Applied | RowStatus::Updated => Tone::Success,
        RowStatus::Skipped | RowStatus::Cancelled => Tone::Warning,
        RowStatus::Deleted | RowStatus::Undone => Tone::Muted,
        RowStatus::Error => Tone::Danger,
    }
}

/// Insignia de estado de una fila, con marca de análisis legado si aplica.
pub(crate) fn status_badge<'a>(lang: Lang, row: &FileRow) -> Element<'a, Message> {
    let key = if row.legacy_imported && row.status == RowStatus::Analyzed {
        "gui_status_analyzed_legacy"
    } else {
        row.status.label_key()
    };
    badge(tr(lang, key).to_string(), status_tone(row.status))
}

/// Formatea un número con signo explícito cuando es positivo.
pub(crate) fn format_signed(value: f64, precision: usize) -> String {
    if value > 0.0 {
        format!("+{value:.precision$}")
    } else {
        format!("{value:.precision$}")
    }
}

/// Texto de ayuda atenuado que se ajusta al ancho disponible.
pub(crate) fn hint<'a>(value: String) -> Element<'a, Message> {
    text(value)
        .size(theme::TEXT_SMALL)
        .style(theme::text_muted)
        .into()
}

#[cfg(test)]
mod tests {
    use super::{Length, vertical_divider};

    #[test]
    fn vertical_divider_does_not_request_fill_height() {
        let divider = vertical_divider();

        assert_eq!(divider.as_widget().size().height, Length::Fixed(16.0));
    }
}
