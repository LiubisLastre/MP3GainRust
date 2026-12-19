//! Vista principal: barra superior, comandos, opciones, espacio de trabajo y
//! barra de estado.

use std::fmt;

use iced::widget::svg::Handle;
use iced::widget::{
    Space, button, column, container, pick_list, progress_bar, row, text, text_input,
};
use iced::{Alignment, Element, Fill, Length, Padding};
use mp3gain_core::AnalysisMode;
use mp3gain_engine::PresetId;
use mp3gain_i18n::{Lang, text as tr};

use super::icons;
use super::table::view_table;
use super::{
    ButtonKind, badge, hint, horizontal_divider, icon_button, segmented, styled_button,
    vertical_divider, with_tooltip,
};
use crate::app::{AlbumGrouping, AppState, Message};
use crate::job::ImportProgress;
use crate::settings::AnalysisModeSetting;
use crate::theme::{self, Tone};

/// Opción localizada de la lista de presets.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PresetOption {
    id: PresetId,
    label: String,
}

impl fmt::Display for PresetOption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label)
    }
}

/// Opción localizada de la lista de agrupación de álbumes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct GroupingOption {
    value: AlbumGrouping,
    label: String,
}

impl fmt::Display for GroupingOption {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label)
    }
}

fn preset_key(id: PresetId) -> &'static str {
    match id {
        PresetId::Classic => "gui_preset_classic",
        PresetId::ReplayGain2 => "gui_preset_replaygain2",
        PresetId::Broadcast => "gui_preset_broadcast",
        PresetId::Streaming => "gui_preset_streaming",
        PresetId::Podcast => "gui_preset_podcast",
    }
}

/// Construye la vista principal completa.
pub(crate) fn view_main(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let workspace: Element<'_, Message> = if state.rows.is_empty() {
        view_empty_state(state, lang)
    } else {
        view_workspace(state, lang)
    };
    container(
        column![
            view_app_bar(state, lang),
            horizontal_divider(),
            container(
                column![view_command_bar(state, lang), view_options_bar(state, lang)]
                    .spacing(6)
                    .width(Fill),
            )
            .padding(Padding::from([8, 12]))
            .width(Fill),
            container(workspace)
                .padding(Padding::from([0, 12]))
                .width(Fill)
                .height(Fill),
            container(view_status_bar(state, lang))
                .padding(Padding::from([4, 12]))
                .width(Fill),
        ]
        .spacing(0)
        .width(Fill)
        .height(Fill),
    )
    .width(Fill)
    .height(Fill)
    .style(theme::app_background)
    .into()
}

fn view_app_bar(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let mode = state.analysis_mode();
    let (mode_label, mode_tip) = if mode == AnalysisMode::EbuR128 {
        (tr(lang, "gui_mode_r128"), tr(lang, "gui_tip_mode_r128"))
    } else {
        (
            tr(lang, "gui_mode_classic"),
            tr(lang, "gui_tip_mode_classic"),
        )
    };
    let mut bar = row![
        icons::logo(28.0),
        column![
            text(crate::APP_NAME)
                .size(theme::TEXT_DISPLAY)
                .font(theme::semibold())
                .style(theme::text_primary),
            text(tr(lang, "gui_subtitle"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
        ]
        .spacing(0),
        Space::with_width(Fill),
        with_tooltip(
            badge(mode_label.to_string(), Tone::Accent),
            mode_tip.to_string(),
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    bar = bar
        .push(icon_button(
            icons::list_handle(),
            tr(lang, "gui_tip_logs").to_string(),
            Message::OpenLogs,
        ))
        .push(icon_button(
            icons::cog_handle(),
            tr(lang, "gui_tip_settings").to_string(),
            Message::OpenSettings,
        ))
        .push(icon_button(
            icons::info_handle(),
            tr(lang, "gui_tip_about").to_string(),
            Message::OpenAbout,
        ));

    container(bar)
        .padding(Padding::from([8, 12]))
        .width(Fill)
        .style(theme::app_bar)
        .into()
}

/// Botón de icono sin etiqueta con tooltip y estado deshabilitado opcional.
fn toolbar_icon_button<'a>(
    handle: Handle,
    tooltip_text: String,
    message: Option<Message>,
) -> Element<'a, Message> {
    let control = button(icons::icon(handle, 16.0, Tone::Muted))
        .padding(Padding::from([5, 7]))
        .style(theme::button_ghost);
    let control = match message {
        Some(message) => control.on_press(message),
        None => control,
    };
    with_tooltip(control, tooltip_text)
}

/// Distribuye controles en filas de como máximo `per_row` elementos.
fn chunked_rows<'a>(controls: Vec<Element<'a, Message>>, per_row: usize) -> Element<'a, Message> {
    let per_row = per_row.max(1);
    let mut lines = column![].spacing(4).width(Fill);
    let mut iterator = controls.into_iter();
    loop {
        let mut line = row![].spacing(4).align_y(Alignment::Center);
        let mut pushed = 0;
        for control in iterator.by_ref().take(per_row) {
            line = line.push(control);
            pushed += 1;
        }
        if pushed == 0 {
            break;
        }
        lines = lines.push(line);
    }
    lines.into()
}

fn view_command_bar(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let idle = !state.is_busy();
    let has_rows = !state.rows.is_empty();
    let can_operate = idle && has_rows;
    let width = state.settings.window.width;
    let per_row = if width >= 1080.0 {
        8
    } else if width >= 860.0 {
        5
    } else {
        3
    };

    let files = vec![
        styled_button(
            ButtonKind::Primary,
            Some(icons::file_plus_handle()),
            Some(tr(lang, "gui_add_files").to_string()),
            tr(lang, "gui_tip_add_files").to_string(),
            idle.then_some(Message::AddFilesPressed),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::folder_plus_handle()),
            Some(tr(lang, "gui_add_folder").to_string()),
            tr(lang, "gui_tip_add_folder").to_string(),
            idle.then_some(Message::AddFolderPressed),
        ),
        toolbar_icon_button(
            icons::playlist_handle(),
            tr(lang, "gui_tip_import_playlist").to_string(),
            idle.then_some(Message::ImportPlaylist),
        ),
        toolbar_icon_button(
            icons::x_handle(),
            tr(lang, "gui_tip_remove_selected").to_string(),
            (idle && !state.selected.is_empty()).then_some(Message::RemoveSelected),
        ),
        toolbar_icon_button(
            icons::trash_handle(),
            tr(lang, "gui_tip_clear_all").to_string(),
            (idle && has_rows).then_some(Message::ClearAll),
        ),
    ];
    let analyze = vec![
        styled_button(
            ButtonKind::Primary,
            Some(icons::wave_handle()),
            Some(tr(lang, "gui_analyze_track").to_string()),
            tr(lang, "gui_tip_analyze_track").to_string(),
            can_operate.then_some(Message::AnalyzeTrack),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::disc_handle()),
            Some(tr(lang, "gui_analyze_album").to_string()),
            tr(lang, "gui_tip_analyze_album").to_string(),
            can_operate.then_some(Message::AnalyzeAlbum),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::activity_handle()),
            Some(tr(lang, "gui_analyze_peak").to_string()),
            tr(lang, "gui_tip_analyze_peak").to_string(),
            can_operate.then_some(Message::AnalyzePeak),
        ),
        toolbar_icon_button(
            icons::rotate_ccw_handle(),
            tr(lang, "gui_tip_clear_analysis").to_string(),
            can_operate.then_some(Message::ClearAnalysis),
        ),
    ];
    let gain = vec![
        styled_button(
            ButtonKind::Primary,
            Some(icons::check_circle_handle()),
            Some(tr(lang, "gui_apply_track").to_string()),
            tr(lang, "gui_tip_apply_track").to_string(),
            can_operate.then_some(Message::ApplyTrack),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::layers_handle()),
            Some(tr(lang, "gui_apply_album").to_string()),
            tr(lang, "gui_tip_apply_album").to_string(),
            can_operate.then_some(Message::ApplyAlbum),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::gauge_handle()),
            Some(tr(lang, "gui_max_track").to_string()),
            tr(lang, "gui_tip_max_track").to_string(),
            can_operate.then_some(Message::MaxNoClipTrack),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::gauge_handle()),
            Some(tr(lang, "gui_max_album").to_string()),
            tr(lang, "gui_tip_max_album").to_string(),
            can_operate.then_some(Message::MaxNoClipAlbum),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::sliders_handle()),
            Some(tr(lang, "gui_constant_gain").to_string()),
            tr(lang, "gui_tip_constant_gain").to_string(),
            can_operate.then_some(Message::OpenConstantGain),
        ),
        styled_button(
            ButtonKind::Secondary,
            Some(icons::undo_handle()),
            Some(tr(lang, "gui_undo").to_string()),
            tr(lang, "gui_tip_undo").to_string(),
            can_operate.then_some(Message::Undo),
        ),
        styled_button(
            ButtonKind::Danger,
            Some(icons::tag_handle()),
            Some(tr(lang, "gui_delete_tags").to_string()),
            tr(lang, "gui_tip_delete_tags").to_string(),
            can_operate.then_some(Message::DeleteTags),
        ),
    ];
    let data = vec![
        styled_button(
            ButtonKind::Link,
            Some(icons::upload_handle()),
            Some(tr(lang, "gui_import_legacy_analysis").to_string()),
            tr(lang, "gui_tip_import_legacy_analysis").to_string(),
            idle.then_some(Message::ImportLegacyAnalysis),
        ),
        styled_button(
            ButtonKind::Link,
            Some(icons::download_handle()),
            Some(tr(lang, "gui_export_json").to_string()),
            tr(lang, "gui_tip_export_json").to_string(),
            has_rows.then_some(Message::ExportJson),
        ),
        styled_button(
            ButtonKind::Link,
            Some(icons::download_handle()),
            Some(tr(lang, "gui_export_csv").to_string()),
            tr(lang, "gui_tip_export_csv").to_string(),
            has_rows.then_some(Message::ExportCsv),
        ),
        styled_button(
            ButtonKind::Link,
            Some(icons::save_handle()),
            Some(tr(lang, "gui_save_session").to_string()),
            tr(lang, "gui_tip_save_session").to_string(),
            has_rows.then_some(Message::SaveSession),
        ),
        styled_button(
            ButtonKind::Link,
            Some(icons::folder_open_handle()),
            Some(tr(lang, "gui_load_session").to_string()),
            tr(lang, "gui_tip_load_session").to_string(),
            idle.then_some(Message::LoadSession),
        ),
        styled_button(
            ButtonKind::Link,
            Some(icons::columns_handle()),
            Some(tr(lang, "gui_reset_columns").to_string()),
            tr(lang, "gui_tip_reset_columns").to_string(),
            Some(Message::ResetColumns),
        ),
    ];

    let top: Element<'_, Message> = if width >= 1080.0 {
        row![
            chunked_rows(files, per_row),
            vertical_divider(),
            chunked_rows(analyze, per_row),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill)
        .into()
    } else {
        column![chunked_rows(files, per_row), chunked_rows(analyze, per_row)]
            .spacing(4)
            .width(Fill)
            .into()
    };

    let links_per_row = if width >= 860.0 { 6 } else { 3 };
    container(
        column![
            top,
            horizontal_divider(),
            chunked_rows(gain, per_row),
            horizontal_divider(),
            chunked_rows(data, links_per_row),
        ]
        .spacing(5)
        .width(Fill),
    )
    .padding(8)
    .width(Fill)
    .style(theme::card)
    .into()
}

fn view_options_bar(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let r128 = state.analysis_mode() == AnalysisMode::EbuR128;

    let mode_control = segmented(
        [
            (
                AnalysisModeSetting::Classic,
                tr(lang, "gui_mode_classic").to_string(),
                tr(lang, "gui_tip_mode_classic").to_string(),
            ),
            (
                AnalysisModeSetting::EbuR128,
                tr(lang, "gui_mode_r128").to_string(),
                tr(lang, "gui_tip_mode_r128").to_string(),
            ),
        ],
        state.settings.analysis_mode,
        Message::AnalysisModeChanged,
    );

    let preset_options: Vec<PresetOption> = PresetId::ALL
        .into_iter()
        .map(|id| PresetOption {
            id,
            label: tr(lang, preset_key(id)).to_string(),
        })
        .collect();
    let selected_preset = state.active_preset().and_then(|active| {
        preset_options
            .iter()
            .find(|option| option.id == active)
            .cloned()
    });
    let preset = with_tooltip(
        pick_list(preset_options, selected_preset, |option: PresetOption| {
            Message::PresetChosen(option.id)
        })
        .placeholder(tr(lang, "gui_preset_custom"))
        .width(Length::Fixed(200.0))
        .padding(Padding::from([5, 9]))
        .text_size(theme::TEXT_SMALL)
        .style(theme::pick_list_style)
        .menu_style(theme::pick_list_menu_style),
        tr(lang, "gui_tip_preset").to_string(),
    );

    let target: Element<'_, Message> = if r128 {
        row![
            text(tr(lang, "gui_target_loudness"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            with_tooltip(
                text_input("-18.0", &state.target_lufs_input)
                    .on_input(Message::TargetLufsChanged)
                    .on_submit(Message::TargetLufsSubmitted)
                    .width(Length::Fixed(72.0))
                    .padding(Padding::from([5, 8]))
                    .size(theme::TEXT_LABEL)
                    .style(theme::input_style),
                tr(lang, "gui_tip_target_lufs").to_string(),
            ),
            text("LUFS")
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            icon_button(
                icons::rotate_ccw_handle(),
                tr(lang, "gui_tip_reset_target_lufs").to_string(),
                Message::ResetTargetLufs,
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![
            text(tr(lang, "gui_target_volume"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            with_tooltip(
                text_input("89.0", &state.target_volume_input)
                    .on_input(Message::TargetVolumeChanged)
                    .on_submit(Message::TargetVolumeSubmitted)
                    .width(Length::Fixed(72.0))
                    .padding(Padding::from([5, 8]))
                    .size(theme::TEXT_LABEL)
                    .style(theme::input_style),
                tr(lang, "gui_tip_target_volume").to_string(),
            ),
            text("dB").size(theme::TEXT_SMALL).style(theme::text_muted),
            icon_button(
                icons::rotate_ccw_handle(),
                tr(lang, "gui_tip_reset_target").to_string(),
                Message::ResetTargetVolume,
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    };

    let first_row = row![
        with_tooltip(
            text(tr(lang, "gui_settings_analysis_mode"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            tr(lang, "gui_tip_analysis_mode").to_string(),
        ),
        mode_control,
        vertical_divider(),
        text(tr(lang, "gui_preset"))
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted),
        preset,
        vertical_divider(),
        target,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Fill);

    let grouping_options: Vec<GroupingOption> = [
        (AlbumGrouping::PerFolder, "gui_group_by_folder"),
        (AlbumGrouping::SingleAlbum, "gui_group_single"),
        (AlbumGrouping::Manual, "gui_group_manual"),
    ]
    .into_iter()
    .map(|(value, key)| GroupingOption {
        value,
        label: tr(lang, key).to_string(),
    })
    .collect();
    let selected_grouping = grouping_options
        .iter()
        .find(|option| option.value == state.album_grouping)
        .cloned();
    let grouping = with_tooltip(
        pick_list(
            grouping_options,
            selected_grouping,
            |option: GroupingOption| Message::AlbumGroupingChanged(option.value),
        )
        .width(Length::Fixed(260.0))
        .padding(Padding::from([5, 9]))
        .text_size(theme::TEXT_SMALL)
        .style(theme::pick_list_style)
        .menu_style(theme::pick_list_menu_style),
        tr(lang, "gui_tip_album_grouping").to_string(),
    );

    let mut second_row = row![
        text(tr(lang, "gui_album_grouping"))
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted),
        grouping,
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if state.album_grouping == AlbumGrouping::Manual {
        second_row = second_row.push(styled_button(
            ButtonKind::Secondary,
            Some(icons::list_handle()),
            Some(tr(lang, "gui_manual_groups").to_string()),
            tr(lang, "gui_tip_manual_groups").to_string(),
            Some(Message::OpenManualGroups),
        ));
    }

    let mut hints = column![].spacing(3).width(Fill);
    if let Some(error) = &state.target_volume_error {
        hints = hints.push(
            text(error)
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger),
        );
    }
    if let Some(error) = &state.target_lufs_error {
        hints = hints.push(
            text(error)
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger),
        );
    }
    if let Some(error) = &state.manual_group_error {
        hints = hints.push(
            text(error)
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger),
        );
    }
    if let Some(warning) = &state.settings_warning {
        hints = hints.push(
            text(warning)
                .size(theme::TEXT_SMALL)
                .style(theme::text_warning),
        );
    }
    hints = hints.push(hint(tr(lang, "gui_analysis_mode_hint").to_string()));
    if state.album_grouping == AlbumGrouping::Manual {
        hints = hints.push(hint(tr(lang, "gui_manual_group_hint").to_string()));
    }
    hints = hints.push(hint(tr(lang, "gui_selection_hint").to_string()));

    container(column![first_row, second_row, hints].spacing(6).width(Fill))
        .padding(8)
        .width(Fill)
        .style(theme::card)
        .into()
}

fn view_workspace(state: &AppState, lang: Lang) -> Element<'_, Message> {
    view_table(state, lang)
}

fn view_empty_state(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let active = state.drag_hover;
    let title = if active {
        tr(lang, "gui_drop_active")
    } else {
        tr(lang, "gui_empty_title")
    };
    let mut content = column![
        icons::icon(icons::wave_handle(), 42.0, Tone::Accent),
        text(title)
            .size(18.0)
            .font(theme::semibold())
            .style(theme::text_primary),
        text(tr(lang, "gui_empty_hint"))
            .size(theme::TEXT_LABEL)
            .style(theme::text_muted),
    ]
    .spacing(8)
    .align_x(Alignment::Center);
    if !active {
        let idle = !state.is_busy();
        content = content.push(
            row![
                styled_button(
                    ButtonKind::Primary,
                    Some(icons::file_plus_handle()),
                    Some(tr(lang, "gui_add_files").to_string()),
                    tr(lang, "gui_tip_add_files").to_string(),
                    idle.then_some(Message::AddFilesPressed),
                ),
                styled_button(
                    ButtonKind::Secondary,
                    Some(icons::folder_plus_handle()),
                    Some(tr(lang, "gui_add_folder").to_string()),
                    tr(lang, "gui_tip_add_folder").to_string(),
                    idle.then_some(Message::AddFolderPressed),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    container(
        container(content)
            .padding(32)
            .width(Fill)
            .max_width(520.0)
            .style(move |theme| theme::drop_zone(theme, active)),
    )
    .width(Fill)
    .height(Fill)
    .center(Fill)
    .padding(24)
    .into()
}

fn view_status_bar(state: &AppState, lang: Lang) -> Element<'_, Message> {
    let counts = format!(
        "{}: {} · {}: {}",
        tr(lang, "gui_col_file"),
        state.rows.len(),
        tr(lang, "gui_selected_count"),
        state.selected.len()
    );
    let (status_text, status_tone) = if let Some(error) = &state.status_error {
        (error.clone(), Tone::Danger)
    } else if let Some(message) = &state.status_message {
        (message.clone(), Tone::Muted)
    } else {
        (tr(lang, "gui_ready").to_string(), Tone::Muted)
    };
    let mut line = row![
        text(counts)
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted),
        vertical_divider(),
        text(status_text)
            .size(theme::TEXT_SMALL)
            .style(theme::tone_text(status_tone)),
        Space::with_width(Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(progress) = state.import_progress() {
        let (label, fraction) = import_progress_label(lang, progress);
        let tick = state.import.as_ref().map_or(0, |import| import.tick);
        let bar_fraction = fraction.unwrap_or_else(|| indeterminate_fraction(tick));
        line = line.push(text(label).size(theme::TEXT_SMALL).style(theme::text_muted));
        line = line.push(
            progress_bar(0.0..=1.0, bar_fraction)
                .width(Length::Fixed(160.0))
                .height(Length::Fixed(6.0))
                .style(theme::progress_style),
        );
        if let Some(fraction) = fraction {
            line = line.push(
                text(format!("{:.0}%", fraction * 100.0))
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_primary),
            );
        }
        line = line.push(styled_button(
            ButtonKind::Danger,
            None,
            Some(tr(lang, "gui_stop").to_string()),
            tr(lang, "gui_tip_stop").to_string(),
            Some(Message::CancelJob),
        ));
    } else if let Some(fraction) = state.global_progress() {
        line = line
            .push(
                text(tr(lang, "gui_progress_global"))
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_muted),
            )
            .push(
                progress_bar(0.0..=1.0, fraction)
                    .width(Length::Fixed(160.0))
                    .height(Length::Fixed(6.0))
                    .style(theme::progress_style),
            )
            .push(
                text(format!("{:.0}%", fraction * 100.0))
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_primary),
            )
            .push(styled_button(
                ButtonKind::Danger,
                None,
                Some(tr(lang, "gui_stop").to_string()),
                tr(lang, "gui_tip_stop").to_string(),
                Some(Message::CancelJob),
            ));
    }

    container(line)
        .padding(Padding::from([4, 10]))
        .width(Fill)
        .style(theme::bar)
        .into()
}

/// Texto y fracción conocida de la barra para una importación en curso.
///
/// Sin fracción significa fase indeterminada (descubrimiento).
fn import_progress_label(lang: Lang, progress: ImportProgress) -> (String, Option<f32>) {
    match progress {
        ImportProgress::Scanning { found } => (
            format!(
                "{} {} {}",
                tr(lang, "gui_import_scanning"),
                found,
                tr(lang, "gui_import_found_count")
            ),
            None,
        ),
        ImportProgress::Adding { done, total } => (
            format!("{}: {done}/{total}", tr(lang, "gui_import_adding")),
            progress.fraction(),
        ),
        ImportProgress::ReadingTags { done, total } => (
            format!("{}: {done}/{total}", tr(lang, "gui_import_reading_tags")),
            progress.fraction(),
        ),
        ImportProgress::Legacy { done, total } => (
            total.map_or_else(
                || tr(lang, "gui_import_legacy").to_string(),
                |total| format!("{}: {done}/{total}", tr(lang, "gui_import_legacy")),
            ),
            progress.fraction(),
        ),
    }
}

/// Fracción animada de la barra indeterminada a partir del contador de ticks.
fn indeterminate_fraction(tick: u64) -> f32 {
    let phase = (tick % 20) as f32 / 20.0;
    if phase < 0.5 {
        phase * 2.0
    } else {
        (1.0 - phase) * 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_progress_labels_show_phase_and_counts() {
        let lang = Lang::Es;
        let (label, fraction) = import_progress_label(lang, ImportProgress::Scanning { found: 12 });
        assert!(label.contains("Buscando archivos"));
        assert!(label.contains("12"));
        assert!(label.contains("encontrados"));
        assert!(fraction.is_none());

        let (label, fraction) =
            import_progress_label(lang, ImportProgress::Adding { done: 2, total: 4 });
        assert!(label.contains("Añadiendo archivos"));
        assert!(label.contains("2/4"));
        assert_eq!(fraction, Some(0.5));

        let (label, fraction) =
            import_progress_label(lang, ImportProgress::ReadingTags { done: 1, total: 4 });
        assert!(label.contains("Leyendo etiquetas"));
        assert_eq!(fraction, Some(0.25));

        let (label, fraction) = import_progress_label(
            lang,
            ImportProgress::Legacy {
                done: 0,
                total: None,
            },
        );
        assert!(label.contains("Importando análisis clásico"));
        assert!(fraction.is_none());
    }

    #[test]
    fn indeterminate_fraction_stays_in_range_and_animates() {
        for tick in 0..40 {
            let fraction = indeterminate_fraction(tick);
            assert!((0.0..=1.0).contains(&fraction));
        }
        assert_ne!(indeterminate_fraction(0), indeterminate_fraction(5));
    }
}
