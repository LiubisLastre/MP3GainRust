//! Tabla de archivos redimensionable con encabezados ordenables.

use std::path::Path;

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, progress_bar, row, scrollable, text,
};
use iced::{Alignment, Element, Fill, Length, Padding};
use mp3gain_core::AnalysisMode;
use mp3gain_i18n::{Lang, text as tr};

use super::icons;
use super::{badge, format_signed, horizontal_divider, status_badge, with_tooltip};
use crate::app::{
    AlbumGrouping, AppState, FileRow, Message, SortColumn, SortSpec, column_width_value,
    file_column_width_value,
};
use crate::theme::{self, Tone};

/// Anchos efectivos de todas las columnas de la tabla.
struct TableWidths {
    checkbox: f32,
    file: f32,
    format: f32,
    album_group: f32,
    status: f32,
    track_gain: f32,
    track_peak: f32,
    album_gain: f32,
    album_peak: f32,
    loudness: f32,
    lra: f32,
    true_peak_db: f32,
    range: f32,
    clip: f32,
    progress: f32,
    ebu: bool,
}

const GAP: f32 = 6.0;
const PADDING: f32 = 16.0;

/// Márgenes horizontales de la vista principal (2 × 12) y padding de la
/// tarjeta de la tabla (2 × 8), que la ventana resta al ancho útil.
const WINDOW_CHROME_WIDTH: f32 = 40.0;

/// Margen de seguridad para no activar la barra horizontal por redondeos.
const WIDTH_SAFETY_MARGIN: f32 = 2.0;

impl TableWidths {
    fn for_state(state: &AppState) -> Self {
        let mut widths = Self {
            checkbox: 28.0,
            file: file_column_width_value(state),
            format: column_width_value(state, "format", 60.0),
            album_group: column_width_value(state, "album_group", 96.0),
            status: column_width_value(state, "status", 122.0),
            track_gain: column_width_value(state, "track_gain", 82.0),
            track_peak: column_width_value(state, "track_peak", 74.0),
            album_gain: column_width_value(state, "album_gain", 82.0),
            album_peak: column_width_value(state, "album_peak", 74.0),
            loudness: column_width_value(state, "loudness", 82.0),
            lra: column_width_value(state, "lra", 60.0),
            true_peak_db: column_width_value(state, "true_peak_db", 78.0),
            range: column_width_value(state, "range", 66.0),
            clip: column_width_value(state, "clip", 60.0),
            progress: column_width_value(state, "progress", 64.0),
            ebu: state.analysis_mode() == AnalysisMode::EbuR128,
        };
        let file_overridden = state.settings.column_widths.contains_key("file");
        widths.stretch_file_to_window(state.window_width, file_overridden);
        widths
    }

    /// Amplía la columna de archivo para aprovechar el ancho sobrante de la
    /// ventana, siempre que el usuario no la haya redimensionado a mano.
    ///
    /// Cuando el ancho disponible no supera el ancho base de la tabla no se
    /// modifica nada y la tabla conserva su barra de desplazamiento horizontal.
    fn stretch_file_to_window(&mut self, window_width: f32, file_overridden: bool) {
        if file_overridden || !window_width.is_finite() || window_width <= 0.0 {
            return;
        }
        let available = window_width - WINDOW_CHROME_WIDTH - WIDTH_SAFETY_MARGIN;
        let total = self.total();
        if available > total {
            self.file += available - total;
        }
    }

    fn columns(&self) -> usize {
        if self.ebu { 15 } else { 12 }
    }

    fn total(&self) -> f32 {
        let base = self.checkbox
            + self.file
            + self.format
            + self.album_group
            + self.status
            + self.track_gain
            + self.track_peak
            + self.album_gain
            + self.album_peak
            + self.range
            + self.clip
            + self.progress;
        let extra = if self.ebu {
            self.loudness + self.lra + self.true_peak_db
        } else {
            0.0
        };
        base + extra + GAP * (self.columns() as f32 - 1.0) + PADDING
    }
}

/// Construye la tarjeta de tabla con encabezado fijo y filas agrupadas por carpeta.
pub(crate) fn view_table(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let widths = TableWidths::for_state(state);
    let header = view_header(state, lang, &widths);

    let mut list = column![].spacing(2).width(Fill);
    for group in state.rows_grouped_by_folder() {
        let selected = group
            .rows
            .iter()
            .filter(|&&index| state.selected.contains(&state.rows[index].id))
            .count();
        list = list.push(view_folder_header(
            &group.folder,
            group.rows.len(),
            selected,
            lang,
            &widths,
        ));
        for (position, index) in group.rows.into_iter().enumerate() {
            let row = &state.rows[index];
            list = list.push(view_file_row(
                state,
                row,
                state.selected.contains(&row.id),
                position % 2 == 1,
                lang,
                &widths,
            ));
        }
    }

    let content = column![
        header,
        horizontal_divider(),
        scrollable(list).height(Fill).style(theme::scrollable_style),
    ]
    .spacing(4)
    .width(Length::Fixed(widths.total()));

    container(
        iced::widget::Scrollable::with_direction(
            content,
            scrollable::Direction::Horizontal(scrollable::Scrollbar::new()),
        )
        .height(Fill)
        .style(theme::scrollable_style),
    )
    .padding(8)
    .width(Fill)
    .height(Fill)
    .style(theme::card)
    .into()
}

fn view_header<'a>(state: &'a AppState, lang: Lang, widths: &TableWidths) -> Element<'a, Message> {
    let mut header = row![
        header_select_cell(state, lang),
        header_cell(
            "file",
            widths.file,
            sort_header(lang, "gui_col_file", SortColumn::File, state.sort, false),
        ),
        header_cell(
            "format",
            widths.format,
            plain_header(lang, "gui_col_format", false),
        ),
        header_cell(
            "album_group",
            widths.album_group,
            plain_header(lang, "gui_col_album_group", false),
        ),
        header_cell(
            "status",
            widths.status,
            sort_header(
                lang,
                "gui_col_status",
                SortColumn::Status,
                state.sort,
                false
            ),
        ),
        header_cell(
            "track_gain",
            widths.track_gain,
            sort_header(
                lang,
                "gui_col_track_gain",
                SortColumn::TrackGain,
                state.sort,
                true,
            ),
        ),
        header_cell(
            "track_peak",
            widths.track_peak,
            sort_header(
                lang,
                "gui_col_track_peak",
                SortColumn::TrackPeak,
                state.sort,
                true,
            ),
        ),
        header_cell(
            "album_gain",
            widths.album_gain,
            sort_header(
                lang,
                "gui_col_album_gain",
                SortColumn::AlbumGain,
                state.sort,
                true,
            ),
        ),
        header_cell(
            "album_peak",
            widths.album_peak,
            sort_header(
                lang,
                "gui_col_album_peak",
                SortColumn::AlbumPeak,
                state.sort,
                true,
            ),
        ),
    ];
    if widths.ebu {
        header = header
            .push(header_cell(
                "loudness",
                widths.loudness,
                sort_header(
                    lang,
                    "gui_col_loudness",
                    SortColumn::Loudness,
                    state.sort,
                    true,
                ),
            ))
            .push(header_cell(
                "lra",
                widths.lra,
                sort_header(lang, "gui_col_lra", SortColumn::Lra, state.sort, true),
            ))
            .push(header_cell(
                "true_peak_db",
                widths.true_peak_db,
                sort_header(
                    lang,
                    "gui_col_true_peak",
                    SortColumn::TruePeak,
                    state.sort,
                    true,
                ),
            ));
    }
    header = header
        .push(header_cell(
            "range",
            widths.range,
            plain_header(lang, "gui_col_range", true),
        ))
        .push(header_cell(
            "clip",
            widths.clip,
            sort_header(lang, "gui_col_clip", SortColumn::Clip, state.sort, false),
        ))
        .push(header_cell(
            "progress",
            widths.progress,
            plain_header(lang, "gui_col_progress", true),
        ));

    container(
        header
            .spacing(GAP)
            .align_y(Alignment::Center)
            .padding(Padding::from([5, 8]))
            .width(Length::Fixed(widths.total())),
    )
    .style(theme::table_header)
    .into()
}

fn header_select_cell<'a>(state: &AppState, lang: Lang) -> Element<'a, Message> {
    let all_selected = !state.rows.is_empty()
        && state
            .rows
            .iter()
            .all(|row| state.selected.contains(&row.id));
    let (handle, tooltip_text, message) = if all_selected {
        (
            icons::check_square_handle(),
            tr(lang, "gui_tip_select_none").to_string(),
            Message::SelectNone,
        )
    } else {
        (
            icons::square_handle(),
            tr(lang, "gui_tip_select_all").to_string(),
            Message::SelectAll,
        )
    };
    let control = button(icons::icon(
        handle,
        13.0,
        if all_selected {
            Tone::Accent
        } else {
            Tone::Muted
        },
    ))
    .on_press(message)
    .padding(3)
    .style(theme::button_icon);
    container(with_tooltip(control, tooltip_text))
        .width(Length::Fixed(28.0))
        .into()
}

fn header_cell<'a>(
    key: &'static str,
    width: f32,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        row![content.into(), resize_handle(key, width)]
            .spacing(2)
            .align_y(Alignment::Center)
            .width(Fill),
    )
    .width(Length::Fixed(width))
    .into()
}

fn column_tip(lang: Lang, key: &str) -> String {
    let tip_key = format!("{key}_tip");
    tr(lang, &tip_key).to_string()
}

fn plain_header<'a>(lang: Lang, key: &str, align_end: bool) -> Element<'a, Message> {
    let label = with_tooltip(
        text(tr(lang, key))
            .size(theme::TEXT_TINY)
            .font(theme::semibold()),
        column_tip(lang, key),
    );
    let content = container(label).width(Fill);
    let content = if align_end {
        content.align_x(Alignment::End)
    } else {
        content
    };
    content.into()
}

fn sort_header<'a>(
    lang: Lang,
    key: &str,
    column: SortColumn,
    sort: Option<SortSpec>,
    align_end: bool,
) -> Element<'a, Message> {
    let active = sort.is_some_and(|spec| spec.column == column);
    let suffix = match sort {
        Some(spec) if spec.column == column => {
            if spec.ascending {
                " ▲"
            } else {
                " ▼"
            }
        }
        _ => "",
    };
    let inner = container(
        text(format!("{}{suffix}", tr(lang, key)))
            .size(theme::TEXT_TINY)
            .font(theme::semibold()),
    )
    .width(Fill);
    let inner = if align_end {
        inner.align_x(Alignment::End)
    } else {
        inner
    };
    let control = button(inner)
        .on_press(Message::SortBy(column))
        .style(theme::button_sort(active))
        .padding(Padding::from([3, 4]))
        .width(Fill);
    let tip = format!(
        "{}\n{}",
        column_tip(lang, key),
        tr(lang, "gui_tip_sort_column")
    );
    with_tooltip(control, tip)
}

fn resize_handle<'a>(key: &'static str, default_width: f32) -> Element<'a, Message> {
    let content = container(icons::icon(
        icons::grip_vertical_handle(),
        10.0,
        Tone::Muted,
    ))
    .width(Length::Fixed(10.0))
    .height(Length::Fixed(18.0))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center);
    mouse_area(content)
        .on_press(Message::ColumnResizeStarted {
            key: key.to_string(),
            default_width,
        })
        .interaction(iced::mouse::Interaction::ResizingHorizontally)
        .into()
}

/// Estado de selección de las filas de una carpeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderSelection {
    /// Ninguna fila seleccionada.
    None,
    /// Solo algunas filas seleccionadas.
    Partial,
    /// Todas las filas seleccionadas.
    All,
}

impl FolderSelection {
    fn from_counts(selected: usize, total: usize) -> Self {
        if total == 0 || selected == 0 {
            Self::None
        } else if selected >= total {
            Self::All
        } else {
            Self::Partial
        }
    }
}

fn view_folder_header<'a>(
    folder: &Path,
    count: usize,
    selected: usize,
    lang: Lang,
    widths: &TableWidths,
) -> Element<'a, Message> {
    let folder = folder.to_path_buf();
    let folder_text = folder.display().to_string();
    let (handle, tone, tooltip_text) = match FolderSelection::from_counts(selected, count) {
        FolderSelection::All => (
            icons::check_square_handle(),
            Tone::Accent,
            tr(lang, "gui_tip_folder_select_none").to_string(),
        ),
        FolderSelection::Partial => (
            icons::minus_square_handle(),
            Tone::Accent,
            tr(lang, "gui_tip_folder_select_all").to_string(),
        ),
        FolderSelection::None => (
            icons::square_handle(),
            Tone::Muted,
            tr(lang, "gui_tip_folder_select_all").to_string(),
        ),
    };
    let selector = container(with_tooltip(
        button(icons::icon(handle, 13.0, tone))
            .on_press(Message::ToggleFolder(folder.clone()))
            .padding(3)
            .style(theme::button_icon),
        tooltip_text,
    ))
    .width(Length::Fixed(widths.checkbox));

    let label = container(
        text(folder_text.clone())
            .size(theme::TEXT_LABEL)
            .font(theme::semibold())
            .style(theme::text_primary),
    )
    .width(Fill)
    .clip(true);
    let label = container(with_tooltip(label, folder_text))
        .width(Fill)
        .clip(true);

    let content = row![
        selector,
        icons::icon(icons::folder_open_handle(), 14.0, Tone::Muted),
        label,
        badge(
            format!("{}: {count}", tr(lang, "gui_folder_files")),
            Tone::Neutral,
        ),
    ]
    .spacing(GAP)
    .align_y(Alignment::Center)
    .padding(Padding::from([5, 8]))
    .width(Length::Fixed(widths.total()));

    container(content)
        .width(Length::Fixed(widths.total()))
        .style(theme::table_folder_header)
        .into()
}

fn album_group_cell_text(state: &AppState, row: &FileRow) -> String {
    match state.album_grouping {
        AlbumGrouping::PerFolder => {
            let folder = row.folder();
            folder.file_name().map_or_else(
                || folder.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            )
        }
        _ => state.album_group_label(row),
    }
}

fn view_file_row<'a>(
    state: &'a AppState,
    row: &'a FileRow,
    selected: bool,
    striped: bool,
    lang: Lang,
    widths: &TableWidths,
) -> Element<'a, Message> {
    let id = row.id;
    let track_gain = row
        .effective_track
        .map_or_else(|| "—".to_string(), |gain| format_signed(gain.gain_db, 3));
    let track_peak = row.track.map_or_else(
        || "—".to_string(),
        |track| format!("{:.4}", track.max_amplitude / 32_768.0),
    );
    let album_gain = row
        .effective_album
        .map_or_else(|| "—".to_string(), |gain| format_signed(gain.gain_db, 3));
    let album_peak = row
        .album
        .map_or_else(|| "—".to_string(), |album| format!("{:.4}", album.max_peak));
    let range = row.track.map_or_else(
        || "—".to_string(),
        |track| format!("{}-{}", track.min_global_gain, track.max_global_gain),
    );

    let row_tip = if selected {
        tr(lang, "gui_tip_deselect_row")
    } else {
        tr(lang, "gui_tip_select_row")
    };
    let checkbox = with_tooltip(
        checkbox("", selected)
            .on_toggle(move |_| Message::ToggleRow(id))
            .width(Length::Fixed(widths.checkbox))
            .style(theme::checkbox_style),
        row_tip.to_string(),
    );

    let file_label = container(
        text(row.display_name())
            .size(theme::TEXT_LABEL)
            .style(theme::text_primary),
    )
    .width(Fill)
    .clip(true);
    let file_cell = container(with_tooltip(file_label, row.path.display().to_string()))
        .width(Length::Fixed(widths.file))
        .clip(true);

    let format_cell: Element<'a, Message> = container(match row.format_label() {
        Some(label) => badge(label.to_string(), Tone::Neutral),
        None => text("—")
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted)
            .into(),
    })
    .width(Length::Fixed(widths.format))
    .align_x(Alignment::Start)
    .into();

    let album_cell = container(
        text(album_group_cell_text(state, row))
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted),
    )
    .width(Length::Fixed(widths.album_group))
    .clip(true);

    let status_cell = container(with_tooltip(
        status_badge(lang, row),
        column_tip(lang, "gui_col_status"),
    ))
    .width(Length::Fixed(widths.status))
    .align_x(Alignment::Start);

    let mut line = row![
        checkbox,
        file_cell,
        format_cell,
        album_cell,
        status_cell,
        numeric_cell(&track_gain, widths.track_gain, Tone::Neutral),
        numeric_cell(&track_peak, widths.track_peak, Tone::Muted),
        numeric_cell(&album_gain, widths.album_gain, Tone::Neutral),
        numeric_cell(&album_peak, widths.album_peak, Tone::Muted),
    ];
    if widths.ebu {
        let metrics = row.track.and_then(|track| track.loudness);
        let loudness = metrics
            .and_then(|metrics| metrics.integrated_lufs)
            .map_or_else(|| "—".to_string(), |value| format!("{value:.2}"));
        let lra = metrics
            .and_then(|metrics| metrics.loudness_range_lu)
            .map_or_else(|| "—".to_string(), |value| format!("{value:.2}"));
        let true_peak = metrics
            .and_then(|metrics| metrics.true_peak_db)
            .map_or_else(|| "—".to_string(), |value| format!("{value:.2}"));
        line = line
            .push(numeric_cell(&loudness, widths.loudness, Tone::Neutral))
            .push(numeric_cell(&lra, widths.lra, Tone::Muted))
            .push(numeric_cell(&true_peak, widths.true_peak_db, Tone::Neutral));
    }
    line = line
        .push(numeric_cell(&range, widths.range, Tone::Muted))
        .push(clip_cell(row, lang, widths.clip))
        .push(progress_cell(row, lang, widths.progress));

    let content = line
        .spacing(GAP)
        .align_y(Alignment::Center)
        .padding(Padding::from([4, 8]))
        .width(Length::Fixed(widths.total()));

    container(content)
        .style(move |theme| theme::table_row(theme, selected, striped))
        .into()
}

fn numeric_cell<'a>(value: &str, width: f32, tone: Tone) -> Element<'a, Message> {
    container(
        text(value.to_string())
            .size(theme::TEXT_SMALL)
            .font(theme::monospace())
            .style(theme::tone_text(tone)),
    )
    .width(Length::Fixed(width))
    .align_x(Alignment::End)
    .clip(true)
    .into()
}

fn clip_cell<'a>(row: &FileRow, lang: Lang, width: f32) -> Element<'a, Message> {
    let content: Element<'a, Message> = if row.would_clip() {
        with_tooltip(
            badge(tr(lang, "gui_col_clip").to_string(), Tone::Danger),
            tr(lang, "gui_tip_clip_badge").to_string(),
        )
    } else {
        text("—")
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted)
            .into()
    };
    container(content)
        .width(Length::Fixed(width))
        .align_x(Alignment::Start)
        .into()
}

fn progress_cell<'a>(row: &FileRow, lang: Lang, width: f32) -> Element<'a, Message> {
    let content: Element<'a, Message> = if let Some(fraction) = row.progress_fraction() {
        row![
            progress_bar(0.0..=1.0, fraction)
                .width(Length::Fixed(32.0))
                .height(Length::Fixed(5.0))
                .style(theme::progress_style),
            text(format!("{:.0}%", fraction * 100.0))
                .size(theme::TEXT_TINY)
                .style(theme::text_muted),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .into()
    } else if let Some(steps) = row.applied_steps {
        text(format!("{steps} {}", tr(lang, "gui_gain_steps")))
            .size(theme::TEXT_TINY)
            .style(theme::text_muted)
            .into()
    } else {
        Space::with_width(Length::Fixed(0.0)).into()
    };
    container(content)
        .width(Length::Fixed(width))
        .align_x(Alignment::End)
        .into()
}

#[cfg(test)]
mod tests {
    use super::{FolderSelection, TableWidths, WIDTH_SAFETY_MARGIN, WINDOW_CHROME_WIDTH};

    fn sample_widths() -> TableWidths {
        TableWidths {
            checkbox: 28.0,
            file: 240.0,
            format: 60.0,
            album_group: 96.0,
            status: 122.0,
            track_gain: 82.0,
            track_peak: 74.0,
            album_gain: 82.0,
            album_peak: 74.0,
            loudness: 82.0,
            lra: 60.0,
            true_peak_db: 78.0,
            range: 66.0,
            clip: 60.0,
            progress: 64.0,
            ebu: false,
        }
    }

    #[test]
    fn folder_selection_classifies_selected_counts() {
        assert_eq!(FolderSelection::from_counts(0, 0), FolderSelection::None);
        assert_eq!(FolderSelection::from_counts(0, 3), FolderSelection::None);
        assert_eq!(FolderSelection::from_counts(1, 3), FolderSelection::Partial);
        assert_eq!(FolderSelection::from_counts(2, 3), FolderSelection::Partial);
        assert_eq!(FolderSelection::from_counts(3, 3), FolderSelection::All);
    }

    #[test]
    fn wide_window_stretches_the_file_column_only() {
        let mut widths = sample_widths();
        let base_total = widths.total();
        widths.stretch_file_to_window(1920.0, false);
        let expected_total = 1920.0 - WINDOW_CHROME_WIDTH - WIDTH_SAFETY_MARGIN;
        assert!((widths.total() - expected_total).abs() < 0.01);
        assert!((widths.file - (240.0 + expected_total - base_total)).abs() < 0.01);
        assert_eq!(widths.checkbox, 28.0);
        assert_eq!(widths.format, 60.0);
        assert_eq!(widths.status, 122.0);
        assert_eq!(widths.progress, 64.0);
    }

    #[test]
    fn narrow_window_or_custom_file_width_keeps_base_widths() {
        let mut narrow = sample_widths();
        let base_total = narrow.total();
        narrow.stretch_file_to_window(640.0, false);
        assert!((narrow.total() - base_total).abs() < 0.01);
        assert_eq!(narrow.file, 240.0);

        let mut custom = sample_widths();
        custom.file = 320.0;
        let custom_total = custom.total();
        custom.stretch_file_to_window(2560.0, true);
        assert!((custom.total() - custom_total).abs() < 0.01);
        assert_eq!(custom.file, 320.0);

        let mut invalid = sample_widths();
        let invalid_total = invalid.total();
        invalid.stretch_file_to_window(f32::NAN, false);
        invalid.stretch_file_to_window(0.0, false);
        assert!((invalid.total() - invalid_total).abs() < 0.01);
    }

    #[test]
    fn ebu_r128_columns_are_considered_when_stretching() {
        let mut widths = sample_widths();
        widths.ebu = true;
        let base_total = widths.total();
        widths.stretch_file_to_window(1920.0, false);
        let expected_total = 1920.0 - WINDOW_CHROME_WIDTH - WIDTH_SAFETY_MARGIN;
        assert!((widths.total() - expected_total).abs() < 0.01);
        assert!((widths.file - (240.0 + expected_total - base_total)).abs() < 0.01);
    }

    #[test]
    fn for_state_wires_window_width_and_manual_file_override() {
        use crate::app::AppState;
        use crate::settings::Settings;

        let mut state = AppState::new(Settings::default(), None);
        state.window_width = 1920.0;
        let stretched = TableWidths::for_state(&state);
        let expected_total = 1920.0 - WINDOW_CHROME_WIDTH - WIDTH_SAFETY_MARGIN;
        assert!((stretched.total() - expected_total).abs() < 0.01);
        assert!(stretched.file > 240.0);

        state
            .settings
            .column_widths
            .insert("file".to_string(), 320.0);
        let pinned = TableWidths::for_state(&state);
        assert!((pinned.file - 320.0).abs() < 0.01);
    }
}
