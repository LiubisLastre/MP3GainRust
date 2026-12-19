//! Tema visual, tokens de diseño y estilos de widgets de la GUI.
//!
//! La interfaz usa una paleta propia (clara u oscura) y tokens de espaciado,
//! tipografía y radios para mantener una apariencia coherente en todas las
//! vistas. Los estilos de los widgets se derivan de esos tokens en lugar de
//! depender por completo de la paleta por defecto de Iced.

use iced::widget::{
    button, checkbox, container, pick_list, progress_bar, rule, scrollable, svg, text, text_input,
    toggler,
};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector};
use mp3gain_i18n::Lang;

use crate::settings::{LanguageChoice, ThemeChoice};

/// Construye un color opaco a partir de un literal hexadecimal `0xRRGGBB`.
const fn rgb(hex: u32) -> Color {
    Color::from_rgb(
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    )
}

/// Construye un color con transparencia a partir de `0xRRGGBB` y alfa.
const fn rgba(hex: u32, alpha: f32) -> Color {
    Color::from_rgba(
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
        alpha,
    )
}

// ---------------------------------------------------------------------------
// Tokens de diseño
// ---------------------------------------------------------------------------

/// Tamaño de texto para micro-etiquetas y insignias.
pub(crate) const TEXT_TINY: f32 = 10.5;
/// Tamaño de texto secundario (rutas, ayudas y metadatos).
pub(crate) const TEXT_SMALL: f32 = 11.5;
/// Tamaño de texto de etiquetas y celdas.
pub(crate) const TEXT_LABEL: f32 = 12.5;
/// Tamaño de texto base del cuerpo.
pub(crate) const TEXT_BODY: f32 = 13.5;
/// Tamaño de texto para títulos de diálogo.
pub(crate) const TEXT_TITLE: f32 = 20.0;
/// Tamaño de texto para el título de la aplicación.
pub(crate) const TEXT_DISPLAY: f32 = 19.0;

/// Radio de esquina pequeño.
pub(crate) const RADIUS_SM: f32 = 6.0;
/// Radio de esquina medio.
pub(crate) const RADIUS_MD: f32 = 10.0;
/// Radio de esquina grande.
pub(crate) const RADIUS_LG: f32 = 14.0;
/// Radio de cápsula para insignias y barras.
pub(crate) const RADIUS_PILL: f32 = 999.0;

/// Fuente seminegrita para títulos y énfasis.
pub(crate) fn semibold() -> Font {
    Font {
        weight: iced::font::Weight::Semibold,
        ..Font::DEFAULT
    }
}

/// Fuente monoespaciada para valores numéricos y rutas.
pub(crate) fn monospace() -> Font {
    Font::MONOSPACE
}

/// Paleta completa derivada del tema activo.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tokens {
    /// Fondo de la ventana.
    pub background: Color,
    /// Superficie principal de tarjetas y barras.
    pub surface: Color,
    /// Superficie alternativa para encabezados y filas.
    pub surface_alt: Color,
    /// Superficie de énfasis para estados pulsados o pistas.
    pub surface_strong: Color,
    /// Borde estándar.
    pub border: Color,
    /// Borde de mayor contraste.
    pub border_strong: Color,
    /// Texto principal.
    pub text: Color,
    /// Texto secundario o atenuado.
    pub text_muted: Color,
    /// Color de acento de la marca.
    pub accent: Color,
    /// Acento en estado hover.
    pub accent_hover: Color,
    /// Fondo suave del acento.
    pub accent_soft: Color,
    /// Texto sobre el acento.
    pub on_accent: Color,
    /// Color de éxito.
    pub success: Color,
    /// Fondo suave de éxito.
    pub success_soft: Color,
    /// Color de advertencia.
    pub warning: Color,
    /// Fondo suave de advertencia.
    pub warning_soft: Color,
    /// Color de peligro.
    pub danger: Color,
    /// Fondo suave de peligro.
    pub danger_soft: Color,
    /// Texto sobre el peligro sólido.
    pub on_danger: Color,
    /// Color informativo.
    pub info: Color,
    /// Fondo suave informativo.
    pub info_soft: Color,
    /// Fondo de fila seleccionada.
    pub selected: Color,
    /// Velo del fondo de los diálogos modales.
    pub overlay: Color,
    /// Color de sombra.
    pub shadow: Color,
}

/// Tokens del tema claro.
const LIGHT: Tokens = Tokens {
    background: rgb(0xEEF1F5),
    surface: rgb(0xFFFFFF),
    surface_alt: rgb(0xF5F7FA),
    surface_strong: rgb(0xE6EBF1),
    border: rgb(0xDCE3EB),
    border_strong: rgb(0xC2CCD8),
    text: rgb(0x17212C),
    text_muted: rgb(0x5C6B7C),
    accent: rgb(0x0B7A52),
    accent_hover: rgb(0x08623F),
    accent_soft: rgb(0xDFF2EA),
    on_accent: rgb(0xFFFFFF),
    success: rgb(0x157F4D),
    success_soft: rgb(0xDFF2EA),
    warning: rgb(0xA15C07),
    warning_soft: rgb(0xFBEEDB),
    danger: rgb(0xB3261E),
    danger_soft: rgb(0xFCE8E6),
    on_danger: rgb(0xFFFFFF),
    info: rgb(0x1D5FBF),
    info_soft: rgb(0xE3ECFA),
    selected: rgb(0xDDEFE8),
    overlay: rgba(0x0C1420, 0.55),
    shadow: rgba(0x0C1420, 0.18),
};

/// Tokens del tema oscuro.
const DARK: Tokens = Tokens {
    background: rgb(0x0F141A),
    surface: rgb(0x171E27),
    surface_alt: rgb(0x1C252F),
    surface_strong: rgb(0x293441),
    border: rgb(0x2B3645),
    border_strong: rgb(0x3C4A5C),
    text: rgb(0xE8EEF5),
    text_muted: rgb(0x9AA8BA),
    accent: rgb(0x34C48F),
    accent_hover: rgb(0x4BD4A2),
    accent_soft: rgb(0x16362A),
    on_accent: rgb(0x05231A),
    success: rgb(0x4CD69C),
    success_soft: rgb(0x153428),
    warning: rgb(0xF0B357),
    warning_soft: rgb(0x3A2D17),
    danger: rgb(0xF27C74),
    danger_soft: rgb(0x3C1E20),
    on_danger: rgb(0x2A0B0B),
    info: rgb(0x7DB0F5),
    info_soft: rgb(0x1B2B45),
    selected: rgb(0x183A2C),
    overlay: rgba(0x000000, 0.62),
    shadow: rgba(0x000000, 0.50),
};

/// Devuelve los tokens del tema indicado.
pub(crate) fn tokens(theme: &Theme) -> &'static Tokens {
    if theme.extended_palette().is_dark {
        &DARK
    } else {
        &LIGHT
    }
}

/// Tema claro propio de MP3Gain.
pub(crate) fn light_theme() -> Theme {
    Theme::custom(
        "MP3Gain Light".to_string(),
        iced::theme::Palette {
            background: LIGHT.background,
            text: LIGHT.text,
            primary: LIGHT.accent,
            success: LIGHT.success,
            danger: LIGHT.danger,
        },
    )
}

/// Tema oscuro propio de MP3Gain.
pub(crate) fn dark_theme() -> Theme {
    Theme::custom(
        "MP3Gain Dark".to_string(),
        iced::theme::Palette {
            background: DARK.background,
            text: DARK.text,
            primary: DARK.accent,
            success: DARK.success,
            danger: DARK.danger,
        },
    )
}

/// Convierte la preferencia de tema en un tema de Iced.
#[must_use]
pub fn resolve_theme(choice: ThemeChoice) -> Theme {
    match choice {
        ThemeChoice::System => {
            if Theme::default().extended_palette().is_dark {
                dark_theme()
            } else {
                light_theme()
            }
        }
        ThemeChoice::Light => light_theme(),
        ThemeChoice::Dark => dark_theme(),
    }
}

/// Convierte la preferencia de idioma en un idioma del catálogo.
#[must_use]
pub fn resolve_lang(choice: &LanguageChoice) -> Lang {
    match choice {
        LanguageChoice::System => Lang::detect_with_system_locale(None),
        LanguageChoice::En => Lang::En,
        LanguageChoice::Es => Lang::Es,
        LanguageChoice::Other(code) => Lang::parse(code).unwrap_or(Lang::En),
    }
}

/// Tono semántico para insignias, avisos y textos coloreados.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// Texto principal.
    Neutral,
    /// Texto atenuado.
    Muted,
    /// Acento de marca.
    Accent,
    /// Texto sobre el acento.
    OnAccent,
    /// Éxito.
    Success,
    /// Advertencia.
    Warning,
    /// Peligro o error.
    Danger,
    /// Información.
    Info,
}

/// Color de primer plano para un tono.
pub(crate) fn tone_color(theme: &Theme, tone: Tone) -> Color {
    let tokens = tokens(theme);
    match tone {
        Tone::Neutral => tokens.text,
        Tone::Muted => tokens.text_muted,
        Tone::Accent => tokens.accent,
        Tone::OnAccent => tokens.on_accent,
        Tone::Success => tokens.success,
        Tone::Warning => tokens.warning,
        Tone::Danger => tokens.danger,
        Tone::Info => tokens.info,
    }
}

/// Color de fondo suave para un tono.
pub(crate) fn tone_soft(theme: &Theme, tone: Tone) -> Color {
    let tokens = tokens(theme);
    match tone {
        Tone::Neutral | Tone::Muted => tokens.surface_alt,
        Tone::Accent | Tone::OnAccent => tokens.accent_soft,
        Tone::Success => tokens.success_soft,
        Tone::Warning => tokens.warning_soft,
        Tone::Danger => tokens.danger_soft,
        Tone::Info => tokens.info_soft,
    }
}

/// Color de borde suave para un tono.
fn tone_edge(theme: &Theme, tone: Tone) -> Color {
    tone_color(theme, tone).scale_alpha(0.35)
}

// ---------------------------------------------------------------------------
// Estilos de contenedores
// ---------------------------------------------------------------------------

/// Fondo general de la ventana.
pub(crate) fn app_background(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.background.into()),
        ..container::Style::default()
    }
}

/// Tarjeta principal con superficie, borde y sombra sutil.
pub(crate) fn card(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface.into()),
        border: Border {
            color: tokens.border,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        shadow: Shadow {
            color: tokens.shadow,
            offset: Vector::new(0.0, 1.0),
            blur_radius: 4.0,
        },
    }
}

/// Panel interior con fondo alternativo y borde suave.
pub(crate) fn panel(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface_alt.into()),
        border: Border {
            color: tokens.border,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Contenedor hundido sin borde para agrupar entradas o listas.
pub(crate) fn inset(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface_alt.into()),
        ..container::Style::default()
    }
}

/// Barra superior de la aplicación, pegada a los bordes de la ventana.
pub(crate) fn app_bar(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface.into()),
        ..container::Style::default()
    }
}

/// Barra de herramientas o de estado.
pub(crate) fn bar(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface.into()),
        border: Border {
            color: tokens.border,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Encabezado de tabla con superficie ligeramente teñida.
pub(crate) fn table_header(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text_muted),
        background: Some(tokens.surface_alt.into()),
        border: Border {
            color: tokens.border,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Cabecera de grupo de carpeta dentro de la tabla.
pub(crate) fn table_folder_header(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface_strong.into()),
        border: Border {
            color: tokens.border_strong,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Fila de tabla con selección y rayado alterno.
pub(crate) fn table_row(theme: &Theme, selected: bool, striped: bool) -> container::Style {
    let tokens = tokens(theme);
    let background = if selected {
        Some(tokens.selected.into())
    } else if striped {
        Some(tokens.surface_alt.into())
    } else {
        None
    };
    container::Style {
        text_color: Some(tokens.text),
        background,
        border: Border {
            color: if selected {
                tokens.accent.scale_alpha(0.45)
            } else {
                Color::TRANSPARENT
            },
            width: if selected { 1.0 } else { 0.0 },
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Zona de arrastre vacía; resalta cuando hay archivos encima.
pub(crate) fn drop_zone(theme: &Theme, active: bool) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(if active {
            tokens.accent_soft.into()
        } else {
            tokens.surface_alt.into()
        }),
        border: Border {
            color: if active { tokens.accent } else { tokens.border },
            width: if active { 2.0 } else { 1.0 },
            radius: RADIUS_LG.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Velo oscuro detrás de un diálogo modal.
pub(crate) fn modal_backdrop(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.overlay.into()),
        ..container::Style::default()
    }
}

/// Tarjeta de diálogo modal con sombra profunda.
pub(crate) fn modal_card(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface.into()),
        border: Border {
            color: tokens.border_strong,
            width: 1.0,
            radius: RADIUS_LG.into(),
        },
        shadow: Shadow {
            color: tokens.shadow,
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
    }
}

/// Insignia en forma de cápsula con fondo suave y texto coloreado.
pub(crate) fn badge(theme: &Theme, tone: Tone) -> container::Style {
    container::Style {
        text_color: Some(tone_color(theme, tone)),
        background: Some(tone_soft(theme, tone).into()),
        border: Border {
            color: tone_edge(theme, tone),
            width: 1.0,
            radius: RADIUS_PILL.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Recuadro de aviso con tono semántico.
pub(crate) fn callout(theme: &Theme, tone: Tone) -> container::Style {
    container::Style {
        text_color: Some(tone_color(theme, tone)),
        background: Some(tone_soft(theme, tone).into()),
        border: Border {
            color: tone_edge(theme, tone),
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

/// Contenedor de tooltip.
pub(crate) fn tooltip_box(theme: &Theme) -> container::Style {
    let tokens = tokens(theme);
    container::Style {
        text_color: Some(tokens.text),
        background: Some(tokens.surface_strong.into()),
        border: Border {
            color: tokens.border_strong,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow {
            color: tokens.shadow,
            offset: Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
    }
}

/// Separador horizontal o vertical estándar.
pub(crate) fn divider(theme: &Theme) -> rule::Style {
    let tokens = tokens(theme);
    rule::Style {
        color: tokens.border,
        width: 1,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
    }
}

// ---------------------------------------------------------------------------
// Estilos de texto
// ---------------------------------------------------------------------------

/// Texto principal con el color del tema.
pub(crate) fn text_primary(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).text),
    }
}

/// Texto secundario atenuado.
pub(crate) fn text_muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).text_muted),
    }
}

/// Texto de advertencia.
pub(crate) fn text_warning(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).warning),
    }
}

/// Texto de error.
pub(crate) fn text_danger(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(tokens(theme).danger),
    }
}

/// Texto coloreado con un tono semántico.
pub(crate) fn tone_text(tone: Tone) -> impl Fn(&Theme) -> text::Style + 'static {
    move |theme| text::Style {
        color: Some(tone_color(theme, tone)),
    }
}

// ---------------------------------------------------------------------------
// Estilos de botones
// ---------------------------------------------------------------------------

fn flat_button(
    text_color: Color,
    background: Option<Color>,
    border_color: Color,
    border_width: f32,
) -> button::Style {
    button::Style {
        background: background.map(Background::from),
        text_color,
        border: Border {
            color: border_color,
            width: border_width,
            radius: RADIUS_SM.into(),
        },
        shadow: Shadow::default(),
    }
}

fn muted_text_color(theme: &Theme) -> Color {
    tokens(theme).text_muted.scale_alpha(0.65)
}

/// Botón primario sólido con el color de acento.
pub(crate) fn button_primary(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => flat_button(
            tokens.on_accent,
            Some(tokens.accent),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Hovered | button::Status::Pressed => flat_button(
            tokens.on_accent,
            Some(tokens.accent_hover),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Disabled => flat_button(
            muted_text_color(theme),
            Some(tokens.surface_strong),
            Color::TRANSPARENT,
            0.0,
        ),
    }
}

/// Botón secundario con borde y superficie.
pub(crate) fn button_secondary(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => {
            flat_button(tokens.text, Some(tokens.surface), tokens.border, 1.0)
        }
        button::Status::Hovered => flat_button(
            tokens.text,
            Some(tokens.surface_alt),
            tokens.border_strong,
            1.0,
        ),
        button::Status::Pressed => flat_button(
            tokens.text,
            Some(tokens.surface_strong),
            tokens.border_strong,
            1.0,
        ),
        button::Status::Disabled => flat_button(
            muted_text_color(theme),
            Some(tokens.surface_alt),
            tokens.border,
            1.0,
        ),
    }
}

/// Botón fantasma sin fondo para acciones poco frecuentes.
pub(crate) fn button_ghost(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => flat_button(tokens.text_muted, None, Color::TRANSPARENT, 0.0),
        button::Status::Hovered => flat_button(
            tokens.text,
            Some(tokens.surface_alt),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Pressed => flat_button(
            tokens.text,
            Some(tokens.surface_strong),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Disabled => {
            flat_button(muted_text_color(theme), None, Color::TRANSPARENT, 0.0)
        }
    }
}

/// Botón de enlace para acciones secundarias de datos.
pub(crate) fn button_link(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => flat_button(tokens.accent, None, Color::TRANSPARENT, 0.0),
        button::Status::Hovered | button::Status::Pressed => flat_button(
            tokens.accent,
            Some(tokens.accent_soft),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Disabled => {
            flat_button(muted_text_color(theme), None, Color::TRANSPARENT, 0.0)
        }
    }
}

/// Botón destructivo con fondo suave de peligro.
pub(crate) fn button_danger(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => flat_button(
            tokens.danger,
            Some(tokens.danger_soft),
            tone_edge(theme, Tone::Danger),
            1.0,
        ),
        button::Status::Hovered | button::Status::Pressed => {
            flat_button(tokens.on_danger, Some(tokens.danger), tokens.danger, 1.0)
        }
        button::Status::Disabled => flat_button(
            muted_text_color(theme),
            Some(tokens.surface_alt),
            tokens.border,
            1.0,
        ),
    }
}

/// Botón de icono para la barra superior y cabeceras de diálogo.
pub(crate) fn button_icon(theme: &Theme, status: button::Status) -> button::Style {
    let tokens = tokens(theme);
    match status {
        button::Status::Active => flat_button(tokens.text_muted, None, Color::TRANSPARENT, 0.0),
        button::Status::Hovered => flat_button(
            tokens.text,
            Some(tokens.surface_strong),
            Color::TRANSPARENT,
            0.0,
        ),
        button::Status::Pressed => {
            flat_button(tokens.text, Some(tokens.border), Color::TRANSPARENT, 0.0)
        }
        button::Status::Disabled => {
            flat_button(muted_text_color(theme), None, Color::TRANSPARENT, 0.0)
        }
    }
}

/// Botón de opción dentro de un control segmentado.
pub(crate) fn button_segment(
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let tokens = tokens(theme);
        if selected {
            match status {
                button::Status::Active | button::Status::Pressed => flat_button(
                    tokens.on_accent,
                    Some(tokens.accent),
                    Color::TRANSPARENT,
                    0.0,
                ),
                button::Status::Hovered => flat_button(
                    tokens.on_accent,
                    Some(tokens.accent_hover),
                    Color::TRANSPARENT,
                    0.0,
                ),
                button::Status::Disabled => flat_button(
                    muted_text_color(theme),
                    Some(tokens.surface_strong),
                    Color::TRANSPARENT,
                    0.0,
                ),
            }
        } else {
            match status {
                button::Status::Active => {
                    flat_button(tokens.text_muted, None, Color::TRANSPARENT, 0.0)
                }
                button::Status::Hovered | button::Status::Pressed => flat_button(
                    tokens.text,
                    Some(tokens.surface_strong),
                    Color::TRANSPARENT,
                    0.0,
                ),
                button::Status::Disabled => {
                    flat_button(muted_text_color(theme), None, Color::TRANSPARENT, 0.0)
                }
            }
        }
    }
}

/// Botón de encabezado de columna ordenable.
pub(crate) fn button_sort(
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |theme, status| {
        let tokens = tokens(theme);
        let color = if active {
            match status {
                button::Status::Hovered | button::Status::Pressed => tokens.accent_hover,
                _ => tokens.accent,
            }
        } else {
            match status {
                button::Status::Active => tokens.text_muted,
                button::Status::Hovered | button::Status::Pressed => tokens.text,
                button::Status::Disabled => muted_text_color(theme),
            }
        };
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => Some(tokens.surface_strong),
            _ => None,
        };
        flat_button(color, background, Color::TRANSPARENT, 0.0)
    }
}

// ---------------------------------------------------------------------------
// Estilos de controles de entrada
// ---------------------------------------------------------------------------

/// Campo de texto con foco visible.
pub(crate) fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let tokens = tokens(theme);
    let (border_color, border_width) = match status {
        text_input::Status::Active => (tokens.border_strong, 1.0),
        text_input::Status::Hovered => (tokens.text_muted, 1.0),
        text_input::Status::Focused => (tokens.accent, 1.5),
        text_input::Status::Disabled => (tokens.border, 1.0),
    };
    text_input::Style {
        background: Background::Color(tokens.surface),
        border: Border {
            color: border_color,
            width: border_width,
            radius: RADIUS_SM.into(),
        },
        icon: tokens.text_muted,
        placeholder: tokens.text_muted,
        value: if matches!(status, text_input::Status::Disabled) {
            tokens.text_muted
        } else {
            tokens.text
        },
        selection: tokens.accent_soft,
    }
}

/// Casilla de verificación con acento.
pub(crate) fn checkbox_style(theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let tokens = tokens(theme);
    let (is_checked, hovered, disabled) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let border_color = if is_checked || hovered {
        tokens.accent
    } else {
        tokens.border_strong
    };
    checkbox::Style {
        background: if is_checked {
            tokens.accent.into()
        } else {
            tokens.surface.into()
        },
        icon_color: tokens.on_accent,
        border: Border {
            color: border_color,
            width: if is_checked { 0.0 } else { 1.5 },
            radius: 5.0.into(),
        },
        text_color: Some(if disabled {
            tokens.text_muted
        } else {
            tokens.text
        }),
    }
}

/// Interruptor moderno para preferencias booleanas.
pub(crate) fn toggler_style(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let tokens = tokens(theme);
    let (is_toggled, hovered, disabled) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true, false),
        toggler::Status::Disabled => (false, false, true),
    };
    let background = if disabled {
        tokens.surface_strong
    } else if is_toggled {
        if hovered {
            tokens.accent_hover
        } else {
            tokens.accent
        }
    } else if hovered {
        tokens.border_strong
    } else {
        tokens.surface_strong
    };
    toggler::Style {
        background,
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        foreground: if disabled {
            tokens.surface_alt
        } else {
            tokens.surface
        },
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
    }
}

/// Barra de progreso redondeada.
pub(crate) fn progress_style(theme: &Theme) -> progress_bar::Style {
    let tokens = tokens(theme);
    progress_bar::Style {
        background: Background::Color(tokens.surface_strong),
        bar: Background::Color(tokens.accent),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: RADIUS_PILL.into(),
        },
    }
}

/// Barra de desplazamiento fina y discreta.
pub(crate) fn scrollable_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let tokens = tokens(theme);
    let active = matches!(status, scrollable::Status::Dragged { .. });
    let hovered = matches!(status, scrollable::Status::Hovered { .. });
    let scroller_color = if active {
        tokens.text_muted
    } else if hovered {
        tokens.border_strong
    } else {
        tokens.border_strong.scale_alpha(0.85)
    };
    let rail = scrollable::Rail {
        background: None,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: RADIUS_PILL.into(),
        },
        scroller: scrollable::Scroller {
            color: scroller_color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: RADIUS_PILL.into(),
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
    }
}

/// Lista desplegable con el mismo lenguaje visual que los campos de texto.
pub(crate) fn pick_list_style(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let tokens = tokens(theme);
    let border_color = match status {
        pick_list::Status::Active => tokens.border_strong,
        pick_list::Status::Hovered | pick_list::Status::Opened => tokens.accent,
    };
    pick_list::Style {
        text_color: tokens.text,
        placeholder_color: tokens.text_muted,
        handle_color: tokens.text_muted,
        background: Background::Color(tokens.surface),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
    }
}

/// Menú desplegable de la lista.
pub(crate) fn pick_list_menu_style(theme: &Theme) -> iced::overlay::menu::Style {
    let tokens = tokens(theme);
    iced::overlay::menu::Style {
        background: Background::Color(tokens.surface),
        border: Border {
            color: tokens.border_strong,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        text_color: tokens.text,
        selected_text_color: tokens.on_accent,
        selected_background: Background::Color(tokens.accent),
    }
}

/// Icono SVG tintado con un tono semántico.
pub(crate) fn svg_tone(tone: Tone) -> impl Fn(&Theme, svg::Status) -> svg::Style + 'static {
    move |theme, _status| svg::Style {
        color: Some(tone_color(theme, tone)),
    }
}
