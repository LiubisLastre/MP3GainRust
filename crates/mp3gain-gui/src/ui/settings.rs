//! Diálogo modal de ajustes con secciones agrupadas.

use iced::widget::{Space, button, column, container, row, text, text_input};
use iced::{Alignment, Element, Fill, Font, Length, Padding};
use mp3gain_core::AnalysisMode;
use mp3gain_i18n::{Lang, text as tr};

use super::{
    ButtonKind, ModalSpec, callout, field_row, hint, icons, modal_footer, modal_shell, segmented,
    styled_button, toggle_row, with_tooltip,
};
use crate::app::{AppState, JobsWarningLevel, Message, SettingsMessage};
use crate::settings::{
    AnalysisModeSetting, ClipPolicySetting, LanguageChoice, TagFormatSetting, ThemeChoice,
};
use crate::theme::{self, Tone};

/// Construye el diálogo de ajustes.
pub(crate) fn view_settings(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();

    // Apariencia
    let theme_row = field_row(
        tr(lang, "gui_settings_theme"),
        segmented(
            [
                (
                    ThemeChoice::System,
                    tr(lang, "gui_theme_system").to_string(),
                    tr(lang, "gui_tip_theme_system").to_string(),
                ),
                (
                    ThemeChoice::Light,
                    tr(lang, "gui_theme_light").to_string(),
                    tr(lang, "gui_tip_theme_light").to_string(),
                ),
                (
                    ThemeChoice::Dark,
                    tr(lang, "gui_theme_dark").to_string(),
                    tr(lang, "gui_tip_theme_dark").to_string(),
                ),
            ],
            state.settings.theme,
            |choice| Message::Settings(SettingsMessage::Theme(choice)),
        ),
    );
    let appearance = settings_section(
        tr(lang, "gui_settings_appearance").to_string(),
        vec![theme_row, language_choice_row(lang, state)],
    );

    // Análisis
    let jobs_control = row![
        with_tooltip(
            text_input("1–N", &state.jobs_input)
                .on_input(|value| Message::Settings(SettingsMessage::Jobs(value)))
                .width(Length::Fixed(88.0))
                .padding(Padding::from([5, 8]))
                .size(theme::TEXT_LABEL)
                .style(theme::input_style),
            tr(lang, "gui_tip_settings_jobs").to_string(),
        ),
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_settings_jobs_use_recommended").to_string()),
            tr(lang, "gui_tip_settings_jobs_recommended").to_string(),
            Some(Message::Settings(SettingsMessage::UseRecommendedJobs)),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut analysis_children: Vec<Element<'_, Message>> = vec![
        field_row(tr(lang, "gui_settings_jobs"), jobs_control),
        hint(format!(
            "{}: {} · {}: {}",
            tr(lang, "gui_settings_jobs_detected"),
            state.logical_processors,
            tr(lang, "gui_settings_jobs_recommended"),
            state.recommended_jobs
        )),
    ];
    if let Some(error) = &state.jobs_error {
        analysis_children.push(
            text(error)
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger)
                .into(),
        );
    } else if let Some(level) = state.jobs_warning_level() {
        let key = match level {
            JobsWarningLevel::AboveRecommended => "gui_settings_jobs_warning",
            JobsWarningLevel::AllProcessors => "gui_settings_jobs_warning_all",
        };
        analysis_children.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, key)).size(theme::TEXT_SMALL),
        ));
    }
    analysis_children.push(field_row(
        tr(lang, "gui_settings_analysis_mode"),
        segmented(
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
        ),
    ));
    analysis_children.push(hint(
        if state.analysis_mode() == AnalysisMode::EbuR128 {
            tr(lang, "gui_r128_hint")
        } else {
            tr(lang, "gui_mode_classic_hint")
        }
        .to_string(),
    ));
    if state.analysis_mode() == AnalysisMode::EbuR128 {
        analysis_children.push(field_row(
            tr(lang, "gui_target_loudness"),
            row![
                with_tooltip(
                    text_input("-18.0", &state.target_lufs_input)
                        .on_input(Message::TargetLufsChanged)
                        .on_submit(Message::TargetLufsSubmitted)
                        .width(Length::Fixed(88.0))
                        .padding(Padding::from([5, 8]))
                        .size(theme::TEXT_LABEL)
                        .style(theme::input_style),
                    tr(lang, "gui_tip_target_lufs").to_string(),
                ),
                text("LUFS")
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_muted),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ));
        if let Some(error) = &state.target_lufs_error {
            analysis_children.push(
                text(error)
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_danger)
                    .into(),
            );
        }
    }
    let analysis = settings_section(
        tr(lang, "gui_settings_analysis").to_string(),
        analysis_children,
    );

    // Aplicación
    let apply_section = settings_section(
        tr(lang, "gui_settings_apply").to_string(),
        vec![
            field_row(
                tr(lang, "gui_settings_clip_policy"),
                segmented(
                    [
                        (
                            ClipPolicySetting::Ask,
                            tr(lang, "gui_clip_ask").to_string(),
                            tr(lang, "gui_tip_clip_policy_ask").to_string(),
                        ),
                        (
                            ClipPolicySetting::Clamp,
                            tr(lang, "gui_clip_clamp").to_string(),
                            tr(lang, "gui_tip_clip_policy_clamp").to_string(),
                        ),
                        (
                            ClipPolicySetting::Skip,
                            tr(lang, "gui_clip_skip").to_string(),
                            tr(lang, "gui_tip_clip_policy_skip").to_string(),
                        ),
                        (
                            ClipPolicySetting::Allow,
                            tr(lang, "gui_clip_allow").to_string(),
                            tr(lang, "gui_tip_clip_policy_allow").to_string(),
                        ),
                    ],
                    state.settings.clip_policy,
                    |policy| Message::Settings(SettingsMessage::ClipPolicy(policy)),
                ),
            ),
            field_row(
                tr(lang, "gui_settings_tag_format"),
                segmented(
                    [
                        (
                            TagFormatSetting::Auto,
                            tr(lang, "gui_tag_auto").to_string(),
                            tr(lang, "gui_tip_tag_format_auto").to_string(),
                        ),
                        (
                            TagFormatSetting::Ape,
                            tr(lang, "gui_tag_ape").to_string(),
                            tr(lang, "gui_tip_tag_format_ape").to_string(),
                        ),
                        (
                            TagFormatSetting::Id3v2,
                            tr(lang, "gui_tag_id3v2").to_string(),
                            tr(lang, "gui_tip_tag_format_id3v2").to_string(),
                        ),
                        (
                            TagFormatSetting::None,
                            tr(lang, "gui_tag_none").to_string(),
                            tr(lang, "gui_tip_tag_format_none").to_string(),
                        ),
                    ],
                    state.settings.tag_format,
                    |format| Message::Settings(SettingsMessage::TagFormat(format)),
                ),
            ),
            hint(tr(lang, "gui_settings_tag_format_aac_hint").to_string()),
            toggle_row(
                tr(lang, "gui_settings_backup").to_string(),
                Some(tr(lang, "gui_settings_backup_hint").to_string()),
                state.settings.backup,
                |value| Message::Settings(SettingsMessage::Backup(value)),
            ),
            toggle_row(
                tr(lang, "gui_settings_backup_aac").to_string(),
                Some(tr(lang, "gui_settings_backup_aac_hint").to_string()),
                state.settings.backup_aac,
                |value| Message::Settings(SettingsMessage::BackupAac(value)),
            ),
            toggle_row(
                tr(lang, "gui_settings_preserve").to_string(),
                Some(tr(lang, "gui_settings_preserve_hint").to_string()),
                state.settings.preserve_timestamps,
                |value| Message::Settings(SettingsMessage::PreserveTimestamps(value)),
            ),
        ],
    );

    // Avanzado
    let mut advanced_children: Vec<Element<'_, Message>> = vec![
        toggle_row(
            tr(lang, "gui_settings_wrap").to_string(),
            Some(tr(lang, "gui_settings_wrap_hint").to_string()),
            state.settings.wrap,
            |value| Message::Settings(SettingsMessage::Wrap(value)),
        ),
        toggle_row(
            tr(lang, "gui_settings_reckless").to_string(),
            Some(tr(lang, "gui_settings_reckless_hint").to_string()),
            state.settings.reckless,
            |value| Message::Settings(SettingsMessage::Reckless(value)),
        ),
    ];
    if state.settings.reckless {
        advanced_children.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "gui_settings_reckless_warning")).size(theme::TEXT_SMALL),
        ));
    }
    advanced_children.push(toggle_row(
        tr(lang, "gui_settings_logs").to_string(),
        Some(tr(lang, "gui_settings_logs_hint").to_string()),
        state.settings.logs_enabled,
        |value| Message::Settings(SettingsMessage::LogsEnabled(value)),
    ));
    let advanced = settings_section(
        tr(lang, "gui_settings_advanced").to_string(),
        advanced_children,
    );

    let mut body = column![appearance, analysis, apply_section, advanced]
        .spacing(10)
        .width(Fill);
    if let Some(error) = &state.status_error {
        body = body.push(callout(
            Tone::Danger,
            Some(icons::alert_circle_handle()),
            text(error.clone()).size(theme::TEXT_SMALL),
        ));
    }

    let footer = modal_footer(vec![
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_cancel").to_string()),
            tr(lang, "gui_tip_settings_cancel").to_string(),
            Some(Message::CancelSettings),
        ),
        styled_button(
            ButtonKind::Primary,
            None,
            Some(tr(lang, "gui_ok").to_string()),
            tr(lang, "gui_tip_settings_save").to_string(),
            Some(Message::SaveSettings),
        ),
    ]);

    let spec = ModalSpec::new(tr(lang, "gui_settings").to_string(), 740.0, 520.0)
        .on_close(Message::CancelSettings);
    modal_shell(state, spec, body.into(), footer)
}

fn settings_section<'a>(
    title: String,
    children: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut content = column![].spacing(8).width(Fill);
    for child in children {
        content = content.push(child);
    }
    container(
        column![super::section_caption(title), content]
            .spacing(6)
            .width(Fill),
    )
    .padding(10)
    .width(Fill)
    .style(theme::panel)
    .into()
}

fn option_button<'a>(
    label: String,
    selected: bool,
    tooltip_text: String,
    message: Message,
) -> Element<'a, Message> {
    let control = button(text(label).size(theme::TEXT_SMALL).font(if selected {
        theme::semibold()
    } else {
        Font::DEFAULT
    }))
    .on_press(message)
    .padding(Padding::from([4, 10]))
    .style(theme::button_segment(selected));
    with_tooltip(control, tooltip_text)
}

fn language_choice_row<'a>(lang: Lang, state: &'a AppState) -> Element<'a, Message> {
    let mut controls = row![].spacing(2).align_y(Alignment::Center);
    controls = controls.push(option_button(
        tr(lang, "gui_lang_system").to_string(),
        state.settings.language == LanguageChoice::System,
        tr(lang, "gui_tip_lang_system").to_string(),
        Message::Settings(SettingsMessage::Language(LanguageChoice::System)),
    ));
    for info in mp3gain_i18n::available_languages() {
        let choice = LanguageChoice::from_code(&info.code);
        let selected = state.settings.language == choice;
        let tip = format!("{}: {}", tr(lang, "gui_tip_lang_option"), info.name);
        controls = controls.push(option_button(
            info.name,
            selected,
            tip,
            Message::Settings(SettingsMessage::Language(choice)),
        ));
    }
    row![
        text(tr(lang, "gui_settings_language"))
            .size(theme::TEXT_LABEL)
            .style(theme::text_primary),
        Space::with_width(Fill),
        container(controls).padding(3).style(theme::panel),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .width(Fill)
    .into()
}
