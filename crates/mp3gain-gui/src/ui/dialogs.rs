//! Diálogos modales de la GUI: vista previa, resumen, clipping, ganancia
//! constante, registros, grupos manuales, importación del registro, detalles
//! de error y acerca de.

use iced::widget::{Space, checkbox, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Fill, Length, Padding};
use mp3gain_core::AudioFormat;
use mp3gain_engine::{
    ConstantGainChannel, FileStatus, LEGACY_REGISTRY_PATH, LogEntry, LogKind, OutcomeWarning,
    RegistryImportStatus, RegistryLanguage, RegistryProposal,
};
use mp3gain_i18n::{Lang, text as tr};

use super::{
    ButtonKind, ModalSpec, badge, callout, hint, horizontal_divider, icons, modal_footer,
    modal_shell, section_caption, segmented, stat_tile, styled_button, with_tooltip,
};
use crate::app::{
    AppState, ClipChoice, FileRow, LogFilter, Message, render_failure, render_warning,
    row_status_from_outcome,
};
use crate::job::{JobKind, UiFailure, UiOutcome};
use crate::settings::TagFormatSetting;
use crate::theme::{self, Tone};

fn action_label(lang: Lang, kind: JobKind) -> &'static str {
    match kind {
        JobKind::ApplyTrack => tr(lang, "gui_apply_track"),
        JobKind::ApplyAlbum => tr(lang, "gui_apply_album"),
        JobKind::ConstantGain => tr(lang, "gui_constant_gain"),
        JobKind::Undo => tr(lang, "gui_undo"),
        JobKind::DeleteTags => tr(lang, "gui_delete_tags"),
        JobKind::AnalyzeTrack => tr(lang, "gui_analyze_track"),
        JobKind::AnalyzeAlbum => tr(lang, "gui_analyze_album"),
        JobKind::AnalyzePeak => tr(lang, "gui_analyze_peak"),
    }
}

fn tag_format_label(lang: Lang, format: TagFormatSetting) -> &'static str {
    match format {
        TagFormatSetting::Auto => tr(lang, "gui_tag_auto"),
        TagFormatSetting::Ape => tr(lang, "gui_tag_ape"),
        TagFormatSetting::Id3v2 => tr(lang, "gui_tag_id3v2"),
        TagFormatSetting::None => tr(lang, "gui_tag_none"),
    }
}

fn yes_no(lang: Lang, value: bool) -> &'static str {
    if value {
        tr(lang, "gui_yes")
    } else {
        tr(lang, "gui_no")
    }
}

fn log_kind_label(lang: Lang, kind: LogKind) -> &'static str {
    match kind {
        LogKind::Error => tr(lang, "gui_log_kind_error"),
        LogKind::Change => tr(lang, "gui_log_kind_change"),
        LogKind::Analysis => tr(lang, "gui_log_kind_analysis"),
    }
}

fn log_kind_tone(kind: LogKind) -> Tone {
    match kind {
        LogKind::Error => Tone::Danger,
        LogKind::Change => Tone::Accent,
        LogKind::Analysis => Tone::Info,
    }
}

fn log_operation_label(lang: Lang, operation: &str) -> String {
    let key = match operation {
        "analyze_track" => Some("gui_analyze_track"),
        "analyze_album" => Some("gui_analyze_album"),
        "analyze_peak" => Some("gui_analyze_peak"),
        "apply_track" => Some("gui_apply_track"),
        "apply_album" => Some("gui_apply_album"),
        "constant_gain" => Some("gui_constant_gain"),
        "undo" => Some("gui_undo"),
        "delete_tags" => Some("gui_delete_tags"),
        "session_save" => Some("gui_save_session"),
        "session_load" => Some("gui_load_session"),
        "settings_save" => Some("gui_settings"),
        "registry_import" => Some("gui_log_op_registry_import"),
        "legacy_analysis_import" => Some("gui_log_op_legacy_import"),
        _ => None,
    };
    key.map_or_else(|| operation.to_string(), |key| tr(lang, key).to_string())
}

fn registry_status_label(lang: Lang, status: RegistryImportStatus) -> &'static str {
    match status {
        RegistryImportStatus::Importable => tr(lang, "gui_registry_status_importable"),
        RegistryImportStatus::Unsupported => tr(lang, "gui_registry_status_unsupported"),
        RegistryImportStatus::Ignored => tr(lang, "gui_registry_status_ignored"),
    }
}

fn registry_status_tone(status: RegistryImportStatus) -> Tone {
    match status {
        RegistryImportStatus::Importable => Tone::Success,
        RegistryImportStatus::Unsupported => Tone::Warning,
        RegistryImportStatus::Ignored => Tone::Muted,
    }
}

fn registry_proposal_label(lang: Lang, proposal: RegistryProposal) -> String {
    match proposal {
        RegistryProposal::TargetVolumeDb(db) => {
            format!(
                "{}: {db:.1} dB",
                tr(lang, "gui_registry_prop_target_volume")
            )
        }
        RegistryProposal::PreserveTimestamps(value) => format!(
            "{}: {}",
            tr(lang, "gui_registry_prop_preserve_timestamps"),
            yes_no(lang, value)
        ),
        RegistryProposal::Reckless(value) => format!(
            "{}: {}",
            tr(lang, "gui_registry_prop_reckless"),
            yes_no(lang, value)
        ),
        RegistryProposal::Language(RegistryLanguage::En) => {
            format!("{}: English", tr(lang, "gui_registry_prop_language"))
        }
        RegistryProposal::Language(RegistryLanguage::Es) => {
            format!("{}: Español", tr(lang, "gui_registry_prop_language"))
        }
        RegistryProposal::LogsEnabled(value) => format!(
            "{}: {}",
            tr(lang, "gui_registry_prop_logs"),
            yes_no(lang, value)
        ),
        RegistryProposal::WindowWidth(width) => format!(
            "{}: {width:.0} px",
            tr(lang, "gui_registry_prop_window_width")
        ),
        RegistryProposal::WindowHeight(height) => format!(
            "{}: {height:.0} px",
            tr(lang, "gui_registry_prop_window_height")
        ),
    }
}

fn format_timestamp(timestamp: u64) -> String {
    i64::try_from(timestamp)
        .ok()
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map_or_else(
            || format!("#{timestamp}"),
            |utc| {
                utc.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            },
        )
}

fn outcome_badge(lang: Lang, outcome: &UiOutcome) -> Element<'static, Message> {
    let status = row_status_from_outcome(outcome);
    badge(
        tr(lang, status.label_key()).to_string(),
        super::status_tone(status),
    )
}

fn outcome_note(lang: Lang, failure: &Option<UiFailure>) -> Option<String> {
    failure
        .as_ref()
        .map(|failure| render_failure(lang, failure))
}

/// Vista previa de un plan pendiente de confirmación.
pub(crate) fn view_preview(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let Some(preview) = &state.preview else {
        let spec = ModalSpec::new(tr(lang, "gui_preview_title").to_string(), 760.0, 0.0)
            .on_close(Message::CancelPreview);
        return modal_shell(
            state,
            spec,
            empty_body(),
            modal_footer(vec![styled_button(
                ButtonKind::Secondary,
                None,
                Some(tr(lang, "gui_close").to_string()),
                tr(lang, "gui_tip_cancel_preview").to_string(),
                Some(Message::CancelPreview),
            )]),
        );
    };
    let kind = preview.operation.kind();
    let action = if preview.max_no_clip {
        match kind {
            JobKind::ApplyTrack => tr(lang, "gui_max_no_clip_track"),
            JobKind::ApplyAlbum => tr(lang, "gui_max_no_clip_album"),
            _ => action_label(lang, kind),
        }
    } else {
        action_label(lang, kind)
    };

    let mut chips = row![
        badge(
            format!(
                "{}: {}",
                tr(lang, "gui_preview_files"),
                preview.result.outcomes.len()
            ),
            Tone::Info
        ),
        badge(
            format!(
                "{}: {}",
                tr(lang, "gui_preview_backup"),
                yes_no(lang, state.settings.backup)
            ),
            if state.settings.backup {
                Tone::Success
            } else {
                Tone::Muted
            }
        ),
        badge(
            format!(
                "{}: {}",
                tr(lang, "gui_preview_tag_format"),
                tag_format_label(lang, state.settings.tag_format)
            ),
            Tone::Neutral
        ),
        badge(
            format!(
                "{}: {}",
                tr(lang, "gui_settings_preserve"),
                yes_no(lang, state.settings.preserve_timestamps)
            ),
            if state.settings.preserve_timestamps {
                Tone::Success
            } else {
                Tone::Muted
            }
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut body = column![].spacing(8).width(Fill);
    if preview.has_aac {
        chips = chips.push(badge(
            format!(
                "{}: {}",
                tr(lang, "gui_preview_backup_aac"),
                yes_no(lang, state.settings.backup || state.settings.backup_aac)
            ),
            Tone::Neutral,
        ));
    }
    body = body.push(chips);

    if preview.r128 && matches!(kind, JobKind::ApplyTrack | JobKind::ApplyAlbum) {
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "gui_r128_reference_warning")).size(theme::TEXT_SMALL),
        ));
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "gui_r128_mode_not_inferred")).size(theme::TEXT_SMALL),
        ));
    }
    if preview.aac_tag_fallback {
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "gui_aac_tag_format_fallback")).size(theme::TEXT_SMALL),
        ));
    }
    if preview.aac_undo_warning {
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "aac_undo_not_bit_exact")).size(theme::TEXT_SMALL),
        ));
    }
    if preview.has_clip {
        body = body.push(callout(
            Tone::Danger,
            Some(icons::alert_circle_handle()),
            text(tr(lang, "gui_preview_clip_warning")).size(theme::TEXT_SMALL),
        ));
    }

    let header = container(
        row![
            text(tr(lang, "gui_col_file"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Fill),
            text(tr(lang, "gui_preview_steps"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(64.0)),
            text(tr(lang, "gui_preview_projected_peak"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(150.0)),
            text(tr(lang, "gui_col_status"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(110.0)),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Fill),
    )
    .padding(Padding::from([5, 8]))
    .width(Fill)
    .style(theme::table_header);

    let mut list = column![].spacing(2).width(Fill);
    if preview.result.outcomes.is_empty() {
        list = list.push(hint(tr(lang, "gui_preview_no_files").to_string()));
    }
    for (index, (row_id, outcome)) in preview.result.outcomes.iter().enumerate() {
        let name = state
            .rows
            .iter()
            .find(|row| row.id == *row_id)
            .map_or_else(|| format!("#{row_id}"), FileRow::display_name);
        let steps = outcome
            .applied_steps
            .map_or_else(|| "—".to_string(), |steps| steps.to_string());
        let projected = if preview.max_no_clip {
            outcome.applied_steps.and_then(|steps| {
                let peak = if kind == JobKind::ApplyAlbum {
                    outcome.album.map(|album| {
                        if preview.r128 {
                            album
                                .loudness
                                .map_or(album.max_peak, |metrics| metrics.true_peak)
                        } else {
                            album.max_peak
                        }
                    })
                } else {
                    outcome.track.map(|track| {
                        if preview.r128 {
                            track
                                .loudness
                                .map_or(track.max_amplitude / 32_768.0, |metrics| metrics.true_peak)
                        } else {
                            track.max_amplitude / 32_768.0
                        }
                    })
                };
                peak.map(|peak| {
                    let projected = peak * 2.0_f64.powf(f64::from(steps) / 4.0);
                    let db = if projected > 0.0 {
                        20.0 * projected.log10()
                    } else {
                        f64::NEG_INFINITY
                    };
                    format!("{projected:.4} ({db:.2} dBFS)")
                })
            })
        } else {
            None
        };
        let projected_text = projected.unwrap_or_else(|| "—".to_string());
        let note = match (&outcome.failure, outcome.status) {
            (Some(failure), _) => Some(render_failure(lang, failure)),
            (None, FileStatus::Skipped) => Some(tr(lang, "gui_status_skipped").to_string()),
            _ => None,
        };
        let line = row![
            container(
                text(name)
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_primary),
            )
            .width(Fill)
            .clip(true),
            container(text(steps).size(theme::TEXT_SMALL).font(theme::monospace()),)
                .width(Length::Fixed(64.0))
                .align_x(Alignment::End),
            container(
                text(projected_text)
                    .size(theme::TEXT_SMALL)
                    .font(theme::monospace())
                    .style(theme::text_muted),
            )
            .width(Length::Fixed(150.0))
            .align_x(Alignment::End)
            .clip(true),
            container(outcome_badge(lang, outcome)).width(Length::Fixed(110.0)),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Fill);
        let mut entry = column![line].spacing(2).width(Fill);
        if let Some(note) = note {
            entry = entry.push(text(note).size(theme::TEXT_TINY).style(theme::text_danger));
        }
        list = list.push(
            container(entry)
                .padding(Padding::from([4, 8]))
                .width(Fill)
                .style(move |theme| theme::table_row(theme, false, index % 2 == 1)),
        );
    }
    body = body.push(
        container(column![header, list].spacing(2).width(Fill))
            .padding(6)
            .width(Fill)
            .style(theme::panel),
    );

    let footer = modal_footer(vec![
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_cancel").to_string()),
            tr(lang, "gui_tip_cancel_preview").to_string(),
            Some(Message::CancelPreview),
        ),
        styled_button(
            ButtonKind::Primary,
            Some(icons::check_circle_handle()),
            Some(tr(lang, "gui_preview_apply").to_string()),
            tr(lang, "gui_tip_confirm_preview").to_string(),
            Some(Message::ConfirmPreview),
        ),
    ]);
    let spec = ModalSpec::new(tr(lang, "gui_preview_title").to_string(), 780.0, 380.0)
        .subtitle(action.to_string())
        .on_close(Message::CancelPreview);
    modal_shell(state, spec, body.into(), footer)
}

/// Elección ante riesgo de clipping.
pub(crate) fn view_clip_choice(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let body = column![callout(
        Tone::Danger,
        Some(icons::alert_triangle_handle()),
        text(tr(lang, "gui_preview_clip_warning")).size(theme::TEXT_BODY),
    )]
    .spacing(8)
    .width(Fill);
    let footer = modal_footer(vec![
        styled_button(
            ButtonKind::Ghost,
            None,
            Some(tr(lang, "gui_cancel").to_string()),
            tr(lang, "gui_tip_clip_cancel").to_string(),
            Some(Message::ClipChoice(ClipChoice::Cancel)),
        ),
        styled_button(
            ButtonKind::Danger,
            None,
            Some(tr(lang, "gui_clip_allow_action").to_string()),
            tr(lang, "gui_tip_clip_allow").to_string(),
            Some(Message::ClipChoice(ClipChoice::Allow)),
        ),
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_clip_skip_action").to_string()),
            tr(lang, "gui_tip_clip_skip").to_string(),
            Some(Message::ClipChoice(ClipChoice::Skip)),
        ),
        styled_button(
            ButtonKind::Primary,
            None,
            Some(tr(lang, "gui_clip_clamp_action").to_string()),
            tr(lang, "gui_tip_clip_clamp").to_string(),
            Some(Message::ClipChoice(ClipChoice::Clamp)),
        ),
    ]);
    let spec = ModalSpec::new(tr(lang, "gui_clip_dialog_title").to_string(), 620.0, 0.0);
    modal_shell(state, spec, body.into(), footer)
}

/// Resumen posterior a una operación de escritura.
pub(crate) fn view_summary(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let Some(summary) = &state.summary else {
        let spec = ModalSpec::new(tr(lang, "gui_summary_title").to_string(), 760.0, 0.0)
            .on_close(Message::CloseSummary);
        return modal_shell(
            state,
            spec,
            empty_body(),
            modal_footer(vec![styled_button(
                ButtonKind::Secondary,
                None,
                Some(tr(lang, "gui_close").to_string()),
                tr(lang, "gui_tip_close_summary").to_string(),
                Some(Message::CloseSummary),
            )]),
        );
    };
    let result = &summary.result;
    let kind = result.kind;
    let counts = result.summary;

    let stats = row![
        stat_tile(
            counts.processed.to_string(),
            tr(lang, "gui_summary_processed").to_string(),
            Tone::Success,
        ),
        stat_tile(
            counts.skipped.to_string(),
            tr(lang, "gui_status_skipped").to_string(),
            if counts.skipped > 0 {
                Tone::Warning
            } else {
                Tone::Muted
            },
        ),
        stat_tile(
            counts.cancelled.to_string(),
            tr(lang, "gui_cancelled").to_string(),
            if counts.cancelled > 0 {
                Tone::Warning
            } else {
                Tone::Muted
            },
        ),
        stat_tile(
            counts.warnings.to_string(),
            tr(lang, "gui_summary_warnings").to_string(),
            if counts.warnings > 0 {
                Tone::Warning
            } else {
                Tone::Muted
            },
        ),
        stat_tile(
            counts.errors.to_string(),
            tr(lang, "gui_summary_errors").to_string(),
            if counts.errors > 0 {
                Tone::Danger
            } else {
                Tone::Muted
            },
        ),
    ]
    .spacing(8)
    .width(Fill);

    let mut list = column![].spacing(2).width(Fill);
    if result.outcomes.is_empty() {
        list = list.push(hint(tr(lang, "gui_summary_none").to_string()));
    }
    for (index, (row_id, outcome)) in result.outcomes.iter().enumerate() {
        let name = state
            .rows
            .iter()
            .find(|row| row.id == *row_id)
            .map_or_else(|| format!("#{row_id}"), FileRow::display_name);
        let mut entry = column![
            row![
                container(
                    text(name)
                        .size(theme::TEXT_SMALL)
                        .style(theme::text_primary),
                )
                .width(Fill)
                .clip(true),
                outcome_badge(lang, outcome),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Fill)
        ]
        .spacing(2)
        .width(Fill);
        if let Some(note) = outcome_note(lang, &outcome.failure) {
            entry = entry.push(text(note).size(theme::TEXT_TINY).style(theme::text_danger));
        }
        for warning in &outcome.warnings {
            entry = entry.push(
                text(render_warning(lang, warning))
                    .size(theme::TEXT_TINY)
                    .style(theme::text_warning),
            );
        }
        list = list.push(
            container(entry)
                .padding(Padding::from([4, 8]))
                .width(Fill)
                .style(move |theme| theme::table_row(theme, false, index % 2 == 1)),
        );
    }

    let aac_undo_warning = matches!(
        kind,
        JobKind::ApplyTrack | JobKind::ApplyAlbum | JobKind::ConstantGain | JobKind::Undo
    ) && result.outcomes.iter().any(|(_, outcome)| {
        outcome
            .warnings
            .iter()
            .any(|warning| matches!(warning, OutcomeWarning::AacUndoNotBitExact))
            || outcome
                .stream
                .is_some_and(|stream| stream.format == AudioFormat::Aac)
    });

    let mut body = column![
        stats,
        container(column![list].width(Fill))
            .padding(6)
            .width(Fill)
            .style(theme::panel),
    ]
    .spacing(8)
    .width(Fill);
    if aac_undo_warning {
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "aac_undo_not_bit_exact")).size(theme::TEXT_SMALL),
        ));
    }

    let can_undo = matches!(
        kind,
        JobKind::ApplyTrack | JobKind::ApplyAlbum | JobKind::ConstantGain
    ) && result
        .outcomes
        .iter()
        .any(|(_, outcome)| outcome.failure.is_none() && outcome.status == FileStatus::Applied);

    let mut footer_buttons: Vec<Element<'_, Message>> = Vec::new();
    if counts.errors > 0 {
        footer_buttons.push(styled_button(
            ButtonKind::Secondary,
            Some(icons::alert_circle_handle()),
            Some(tr(lang, "gui_error_details_title").to_string()),
            tr(lang, "gui_tip_error_details").to_string(),
            Some(Message::OpenErrorDetails),
        ));
    }
    if can_undo {
        footer_buttons.push(styled_button(
            ButtonKind::Primary,
            Some(icons::undo_handle()),
            Some(tr(lang, "gui_undo_now").to_string()),
            tr(lang, "gui_tip_undo_now").to_string(),
            Some(Message::SummaryUndo),
        ));
    }
    footer_buttons.push(styled_button(
        ButtonKind::Secondary,
        None,
        Some(tr(lang, "gui_close").to_string()),
        tr(lang, "gui_tip_close_summary").to_string(),
        Some(Message::CloseSummary),
    ));

    let spec = ModalSpec::new(tr(lang, "gui_summary_title").to_string(), 780.0, 420.0)
        .subtitle(action_label(lang, kind).to_string())
        .on_close(Message::CloseSummary);
    modal_shell(state, spec, body.into(), modal_footer(footer_buttons))
}

/// Detalles de error de la última operación.
pub(crate) fn view_error_details(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let body_text = state
        .error_details
        .clone()
        .unwrap_or_else(|| tr(lang, "gui_error_details_title").to_string());
    let body = container(
        scrollable(
            container(
                text(body_text)
                    .size(theme::TEXT_SMALL)
                    .font(theme::monospace()),
            )
            .padding(10),
        )
        .height(Length::Fixed(260.0))
        .style(theme::scrollable_style),
    )
    .width(Fill)
    .style(theme::inset)
    .into();
    let footer = modal_footer(vec![
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_copy").to_string()),
            tr(lang, "gui_tip_copy_error_details").to_string(),
            Some(Message::CopyErrorDetails),
        ),
        styled_button(
            ButtonKind::Primary,
            None,
            Some(tr(lang, "gui_close").to_string()),
            tr(lang, "gui_tip_close_error_details").to_string(),
            Some(Message::CloseDialog),
        ),
    ]);
    let spec = ModalSpec::new(tr(lang, "gui_error_details_title").to_string(), 760.0, 0.0)
        .on_close(Message::CloseDialog);
    modal_shell(state, spec, body, footer)
}

/// Diálogo de ganancia constante con sincronización de dB y pasos.
pub(crate) fn view_constant_gain(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let input = &state.constant_gain;
    let channels = segmented(
        [
            (
                ConstantGainChannel::Both,
                tr(lang, "gui_channel_both").to_string(),
                tr(lang, "gui_tip_channel_both").to_string(),
            ),
            (
                ConstantGainChannel::Left,
                tr(lang, "gui_channel_left").to_string(),
                tr(lang, "gui_tip_channel_left").to_string(),
            ),
            (
                ConstantGainChannel::Right,
                tr(lang, "gui_channel_right").to_string(),
                tr(lang, "gui_tip_channel_right").to_string(),
            ),
        ],
        input.channel,
        Message::ConstantGainChannelChanged,
    );

    let inputs = row![
        column![
            section_caption(tr(lang, "gui_gain_db").to_string()),
            with_tooltip(
                text_input("0.0", &input.db_input)
                    .on_input(Message::ConstantGainDbChanged)
                    .width(Length::Fixed(150.0))
                    .padding(Padding::from([6, 9]))
                    .size(theme::TEXT_LABEL)
                    .style(theme::input_style),
                tr(lang, "gui_tip_gain_db").to_string(),
            ),
        ]
        .spacing(4)
        .width(Fill),
        column![
            section_caption(tr(lang, "gui_gain_steps").to_string()),
            with_tooltip(
                text_input("0", &input.steps_input)
                    .on_input(Message::ConstantGainStepsChanged)
                    .width(Length::Fixed(150.0))
                    .padding(Padding::from([6, 9]))
                    .size(theme::TEXT_LABEL)
                    .style(theme::input_style),
                tr(lang, "gui_tip_gain_steps").to_string(),
            ),
        ]
        .spacing(4)
        .width(Fill),
    ]
    .spacing(16)
    .width(Fill);

    // El control segmentado de canales es autoexplicativo y no necesita
    // etiqueta adicional en el catálogo.
    let mut body = column![inputs, channels].spacing(10).width(Fill);
    if state.settings.wrap {
        body = body.push(callout(
            Tone::Warning,
            Some(icons::alert_triangle_handle()),
            text(tr(lang, "gui_constant_gain_wrap_warning")).size(theme::TEXT_SMALL),
        ));
    }
    if let Some(error) = &input.error {
        body = body.push(
            text(error.clone())
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger),
        );
    }

    let footer = modal_footer(vec![
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_cancel").to_string()),
            tr(lang, "gui_tip_constant_gain_cancel").to_string(),
            Some(Message::CloseDialog),
        ),
        styled_button(
            ButtonKind::Primary,
            None,
            Some(tr(lang, "gui_confirm").to_string()),
            tr(lang, "gui_tip_constant_gain_confirm").to_string(),
            Some(Message::ConstantGainConfirm),
        ),
    ]);
    let spec = ModalSpec::new(tr(lang, "gui_constant_gain_title").to_string(), 520.0, 0.0)
        .on_close(Message::CloseDialog);
    modal_shell(state, spec, body.into(), footer)
}

/// Visor de registros persistentes con filtros y borrado confirmado.
pub(crate) fn view_logs(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let filters = segmented(
        [
            (
                LogFilter::All,
                tr(lang, "gui_logs_filter_all").to_string(),
                tr(lang, "gui_tip_logs_filter_all").to_string(),
            ),
            (
                LogFilter::Error,
                tr(lang, "gui_log_kind_error").to_string(),
                tr(lang, "gui_tip_logs_filter_error").to_string(),
            ),
            (
                LogFilter::Change,
                tr(lang, "gui_log_kind_change").to_string(),
                tr(lang, "gui_tip_logs_filter_change").to_string(),
            ),
            (
                LogFilter::Analysis,
                tr(lang, "gui_log_kind_analysis").to_string(),
                tr(lang, "gui_tip_logs_filter_analysis").to_string(),
            ),
        ],
        state.log_filter,
        Message::LogFilterChanged,
    );

    let mut body = column![
        row![
            text(tr(lang, "gui_logs_filter"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            filters,
            Space::with_width(Fill),
            styled_button(
                ButtonKind::Secondary,
                None,
                Some(tr(lang, "gui_logs_refresh").to_string()),
                tr(lang, "gui_tip_logs_refresh").to_string(),
                Some(Message::RefreshLogs),
            ),
            styled_button(
                ButtonKind::Danger,
                Some(icons::trash_handle()),
                Some(tr(lang, "gui_logs_clear").to_string()),
                tr(lang, "gui_tip_logs_clear").to_string(),
                Some(Message::RequestClearLogs),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill)
    ]
    .spacing(8)
    .width(Fill);

    if let Some(path) = &state.log_path {
        body = body.push(
            text(format!("{}: {}", tr(lang, "gui_logs_path"), path.display()))
                .size(theme::TEXT_TINY)
                .font(theme::monospace())
                .style(theme::text_muted),
        );
    }
    if !state.settings.logs_enabled {
        body = body.push(callout(
            Tone::Info,
            Some(icons::info_handle()),
            text(tr(lang, "gui_logs_disabled_hint")).size(theme::TEXT_SMALL),
        ));
    }
    if let Some(error) = &state.log_error {
        body = body.push(callout(
            Tone::Danger,
            Some(icons::alert_circle_handle()),
            text(format!("{}: {error}", tr(lang, "gui_logs_error"))).size(theme::TEXT_SMALL),
        ));
    }
    if state.log_clear_confirm {
        let confirm = row![
            text(tr(lang, "gui_logs_clear_confirm")).size(theme::TEXT_SMALL),
            Space::with_width(Fill),
            styled_button(
                ButtonKind::Ghost,
                None,
                Some(tr(lang, "gui_cancel").to_string()),
                tr(lang, "gui_tip_logs_cancel_clear").to_string(),
                Some(Message::CancelClearLogs),
            ),
            styled_button(
                ButtonKind::Danger,
                None,
                Some(tr(lang, "gui_logs_confirm_clear").to_string()),
                tr(lang, "gui_tip_logs_confirm_clear").to_string(),
                Some(Message::ConfirmClearLogs),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill);
        body = body.push(callout(
            Tone::Danger,
            Some(icons::alert_triangle_handle()),
            confirm,
        ));
    }

    let entries: Vec<&LogEntry> = state
        .log_entries
        .iter()
        .filter(|entry| state.log_filter.matches(entry.kind))
        .collect();
    if entries.is_empty() {
        body = body.push(
            container(
                text(tr(lang, "gui_logs_empty"))
                    .size(theme::TEXT_LABEL)
                    .style(theme::text_muted),
            )
            .padding(16)
            .width(Fill)
            .center_x(Fill)
            .style(theme::panel),
        );
    } else {
        let mut list = column![].spacing(2).width(Fill);
        for (index, entry) in entries.iter().enumerate() {
            let tone = log_kind_tone(entry.kind);
            let mut detail_parts: Vec<String> = Vec::new();
            if let Some(code) = &entry.code {
                detail_parts.push(code.clone());
            }
            if let Some(detail) = &entry.detail {
                detail_parts.push(detail.clone());
            }
            let detail = detail_parts.join(" · ");
            let mut line = column![
                row![
                    text(format_timestamp(entry.timestamp_unix))
                        .size(theme::TEXT_TINY)
                        .font(theme::monospace())
                        .style(theme::text_muted),
                    badge(log_kind_label(lang, entry.kind).to_string(), tone),
                    text(log_operation_label(lang, &entry.operation))
                        .size(theme::TEXT_SMALL)
                        .style(theme::text_primary),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
            ]
            .spacing(2)
            .width(Fill);
            if let Some(path) = &entry.path {
                line = line.push(
                    text(path.clone())
                        .size(theme::TEXT_TINY)
                        .style(theme::text_muted),
                );
            }
            if !detail.is_empty() {
                line = line.push(text(detail).size(theme::TEXT_TINY).style(theme::text_muted));
            }
            list = list.push(
                container(line)
                    .padding(Padding::from([5, 8]))
                    .width(Fill)
                    .style(move |theme| theme::table_row(theme, false, index % 2 == 1)),
            );
        }
        body = body.push(container(list).padding(6).width(Fill).style(theme::panel));
    }

    let footer = modal_footer(vec![styled_button(
        ButtonKind::Secondary,
        None,
        Some(tr(lang, "gui_close").to_string()),
        tr(lang, "gui_tip_close_logs").to_string(),
        Some(Message::CloseDialog),
    )]);
    let spec = ModalSpec::new(tr(lang, "gui_logs_title").to_string(), 880.0, 460.0)
        .on_close(Message::CloseDialog);
    modal_shell(state, spec, body.into(), footer)
}

/// Gestión de grupos manuales de álbumes.
pub(crate) fn view_manual_groups(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let mut body = column![
        hint(tr(lang, "gui_manual_group_hint").to_string()),
        row![
            text(tr(lang, "gui_manual_group_selected"))
                .size(theme::TEXT_SMALL)
                .style(theme::text_muted),
            badge(
                state.selected.len().to_string(),
                if state.selected.is_empty() {
                    Tone::Muted
                } else {
                    Tone::Accent
                }
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text_input(tr(lang, "gui_manual_group_name"), &state.manual_group_input)
                .on_input(Message::ManualGroupNameChanged)
                .width(Length::Fixed(220.0))
                .padding(Padding::from([5, 8]))
                .size(theme::TEXT_LABEL)
                .style(theme::input_style),
            styled_button(
                ButtonKind::Primary,
                None,
                Some(tr(lang, "gui_manual_group_create").to_string()),
                tr(lang, "gui_tip_manual_group_create").to_string(),
                Some(Message::ManualGroupCreate),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .width(Fill);

    if let Some(error) = &state.manual_group_error {
        body = body.push(
            text(error.clone())
                .size(theme::TEXT_SMALL)
                .style(theme::text_danger),
        );
    }
    if state.manual_groups.is_empty() {
        body = body.push(
            container(
                text(tr(lang, "gui_manual_group_none"))
                    .size(theme::TEXT_LABEL)
                    .style(theme::text_muted),
            )
            .padding(16)
            .width(Fill)
            .center_x(Fill)
            .style(theme::panel),
        );
    } else {
        let mut list = column![].spacing(6).width(Fill);
        for group in &state.manual_groups {
            let edit_value = state
                .manual_group_edits
                .get(&group.id)
                .map_or(group.name.as_str(), String::as_str);
            let group_id = group.id;
            let count = group.row_ids.len();
            let card = column![
                row![
                    text_input(tr(lang, "gui_manual_group_name"), edit_value)
                        .on_input(move |value| Message::ManualGroupNameEdited { group_id, value })
                        .width(Length::Fixed(220.0))
                        .padding(Padding::from([5, 8]))
                        .size(theme::TEXT_LABEL)
                        .style(theme::input_style),
                    badge(
                        format!("{}: {count}", tr(lang, "gui_manual_group_files")),
                        Tone::Neutral
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    styled_button(
                        ButtonKind::Secondary,
                        None,
                        Some(tr(lang, "gui_manual_group_rename").to_string()),
                        tr(lang, "gui_tip_manual_group_rename").to_string(),
                        Some(Message::ManualGroupRename(group_id)),
                    ),
                    styled_button(
                        ButtonKind::Secondary,
                        None,
                        Some(tr(lang, "gui_manual_group_assign").to_string()),
                        tr(lang, "gui_tip_manual_group_assign").to_string(),
                        Some(Message::ManualGroupAssign(group_id)),
                    ),
                    styled_button(
                        ButtonKind::Ghost,
                        None,
                        Some(tr(lang, "gui_manual_group_unassign").to_string()),
                        tr(lang, "gui_tip_manual_group_unassign").to_string(),
                        Some(Message::ManualGroupUnassign(group_id)),
                    ),
                    Space::with_width(Fill),
                    styled_button(
                        ButtonKind::Danger,
                        Some(icons::trash_handle()),
                        Some(tr(lang, "gui_manual_group_delete").to_string()),
                        tr(lang, "gui_tip_manual_group_delete").to_string(),
                        Some(Message::ManualGroupDelete(group_id)),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Fill),
            ]
            .spacing(6)
            .width(Fill);
            list = list.push(container(card).padding(8).width(Fill).style(theme::panel));
        }
        body = body.push(list);
    }

    let footer = modal_footer(vec![styled_button(
        ButtonKind::Secondary,
        None,
        Some(tr(lang, "gui_close").to_string()),
        tr(lang, "gui_tip_close_manual_groups").to_string(),
        Some(Message::CloseDialog),
    )]);
    let spec = ModalSpec::new(
        tr(lang, "gui_manual_groups_title").to_string(),
        740.0,
        420.0,
    )
    .on_close(Message::CloseDialog);
    modal_shell(state, spec, body.into(), footer)
}

/// Asistente de importación de ajustes clásicos del registro (solo Windows).
pub(crate) fn view_registry_import(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let mut body = column![
        hint(tr(lang, "gui_registry_hint").to_string()),
        text(format!(
            "{}: {LEGACY_REGISTRY_PATH}",
            tr(lang, "gui_registry_path")
        ))
        .size(theme::TEXT_TINY)
        .font(theme::monospace())
        .style(theme::text_muted),
    ]
    .spacing(6)
    .width(Fill);

    if let Some(error) = &state.registry_error {
        body = body.push(callout(
            Tone::Danger,
            Some(icons::alert_circle_handle()),
            text(error.clone()).size(theme::TEXT_SMALL),
        ));
    }

    let header = container(
        row![
            Space::with_width(Length::Fixed(24.0)),
            text(tr(lang, "gui_registry_col_key"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(150.0)),
            text(tr(lang, "gui_registry_col_value"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Fill),
            text(tr(lang, "gui_registry_col_proposal"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(230.0)),
            text(tr(lang, "gui_registry_col_status"))
                .size(theme::TEXT_TINY)
                .font(theme::semibold())
                .width(Length::Fixed(110.0)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Fill),
    )
    .padding(Padding::from([5, 8]))
    .width(Fill)
    .style(theme::table_header);

    let mut list = column![header].spacing(2).width(Fill);
    if state.registry_rows.is_empty() {
        list = list.push(hint(tr(lang, "gui_registry_empty").to_string()));
    } else {
        for (index, entry) in state.registry_rows.iter().enumerate() {
            let key = entry.key.clone();
            let selector: Element<'_, Message> = if entry.status == RegistryImportStatus::Importable
            {
                with_tooltip(
                    checkbox("", state.registry_selected.contains(&entry.key))
                        .on_toggle(move |_| Message::RegistryToggleRow(key.clone()))
                        .style(theme::checkbox_style),
                    tr(lang, "gui_tip_registry_select_row").to_string(),
                )
            } else {
                Space::with_width(Length::Fixed(24.0)).into()
            };
            let proposal = entry.proposal.map_or_else(
                || "—".to_string(),
                |proposal| registry_proposal_label(lang, proposal),
            );
            let line = row![
                container(selector).width(Length::Fixed(24.0)),
                container(
                    text(entry.key.clone())
                        .size(theme::TEXT_SMALL)
                        .font(theme::monospace()),
                )
                .width(Length::Fixed(150.0))
                .clip(true),
                container(
                    text(entry.legacy_value.clone())
                        .size(theme::TEXT_SMALL)
                        .style(theme::text_muted),
                )
                .width(Fill)
                .clip(true),
                container(text(proposal).size(theme::TEXT_SMALL))
                    .width(Length::Fixed(230.0))
                    .clip(true),
                container(badge(
                    registry_status_label(lang, entry.status).to_string(),
                    registry_status_tone(entry.status),
                ))
                .width(Length::Fixed(110.0)),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Fill)
            .padding(Padding::from([4, 8]));
            list = list.push(
                container(line)
                    .width(Fill)
                    .style(move |theme| theme::table_row(theme, false, index % 2 == 1)),
            );
        }
    }
    body = body.push(
        container(
            scrollable(list)
                .height(Length::Fixed(220.0))
                .style(theme::scrollable_style),
        )
        .padding(4)
        .width(Fill)
        .style(theme::panel),
    );

    let footer = row![
        styled_button(
            ButtonKind::Ghost,
            None,
            Some(tr(lang, "gui_select_all").to_string()),
            tr(lang, "gui_tip_registry_select_all").to_string(),
            Some(Message::RegistrySelectAll),
        ),
        styled_button(
            ButtonKind::Ghost,
            None,
            Some(tr(lang, "gui_select_none").to_string()),
            tr(lang, "gui_tip_registry_select_none").to_string(),
            Some(Message::RegistrySelectNone),
        ),
        Space::with_width(Fill),
        styled_button(
            ButtonKind::Secondary,
            None,
            Some(tr(lang, "gui_cancel").to_string()),
            tr(lang, "gui_tip_registry_cancel").to_string(),
            Some(Message::CloseDialog),
        ),
        styled_button(
            ButtonKind::Primary,
            Some(icons::check_circle_handle()),
            Some(tr(lang, "gui_registry_apply").to_string()),
            tr(lang, "gui_tip_registry_apply").to_string(),
            Some(Message::RegistryApply),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Fill)
    .into();

    let spec = ModalSpec::new(tr(lang, "gui_registry_title").to_string(), 900.0, 440.0)
        .on_close(Message::CloseDialog);
    modal_shell(state, spec, body.into(), footer)
}

/// Diálogo Acerca de con atribución y atajos de teclado.
pub(crate) fn view_about(state: &AppState) -> Element<'_, Message> {
    let lang = state.lang();
    let shortcut_keys = [
        "gui_shortcut_add",
        "gui_shortcut_folder",
        "gui_shortcut_track",
        "gui_shortcut_album",
        "gui_shortcut_apply_track",
        "gui_shortcut_apply_album",
        "gui_shortcut_max_track",
        "gui_shortcut_max_album",
        "gui_shortcut_undo",
        "gui_shortcut_settings",
        "gui_shortcut_remove",
        "gui_shortcut_close",
    ];
    let mut shortcuts = column![].spacing(4).width(Fill);
    for key in shortcut_keys {
        let raw = tr(lang, key);
        let (combo, description) = raw.split_once(": ").unwrap_or((raw, ""));
        let combo = container(
            text(combo.to_string())
                .size(theme::TEXT_TINY)
                .font(theme::monospace()),
        )
        .padding(Padding::from([2, 8]))
        .style(theme::panel);
        shortcuts = shortcuts.push(
            row![
                container(combo)
                    .width(Length::Fixed(110.0))
                    .align_x(Alignment::Start),
                text(description.to_string())
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_muted)
                    .width(Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Fill),
        );
    }

    let body = column![
        row![
            icons::logo(48.0),
            column![
                text(crate::APP_NAME)
                    .size(theme::TEXT_TITLE)
                    .font(theme::semibold())
                    .style(theme::text_primary),
                text(tr(lang, "gui_version"))
                    .size(theme::TEXT_SMALL)
                    .style(theme::text_muted),
            ]
            .spacing(2),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        text(tr(lang, "gui_about_text"))
            .size(theme::TEXT_BODY)
            .style(theme::text_primary),
        text(tr(lang, "gui_about_credits"))
            .size(theme::TEXT_SMALL)
            .style(theme::text_muted),
        horizontal_divider(),
        section_caption(tr(lang, "gui_shortcuts").to_string()),
        shortcuts,
    ]
    .spacing(10)
    .width(Fill);

    let footer = modal_footer(vec![styled_button(
        ButtonKind::Primary,
        None,
        Some(tr(lang, "gui_close").to_string()),
        tr(lang, "gui_tip_close_about").to_string(),
        Some(Message::CloseDialog),
    )]);
    let spec = ModalSpec::new(tr(lang, "gui_about").to_string(), 580.0, 380.0)
        .on_close(Message::CloseDialog);
    modal_shell(state, spec, body.into(), footer)
}

fn empty_body<'a>() -> Element<'a, Message> {
    column![].width(Fill).into()
}
