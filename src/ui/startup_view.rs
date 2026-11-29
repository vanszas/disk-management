use crate::actions::{open_in_explorer, spawn_startup_refresh, spawn_toggle_startup};
use crate::models::{ScanMessage, StartupApp};
use crate::ui::theme::{
    card_frame, status_dot, table_cell, table_header_frame, truncate_middle, row_even, row_odd,
    status_safe, status_warn, text_dim, text_muted, text_primary,
};
use egui::{Margin, RichText, ScrollArea};
use std::path::Path;
use std::sync::mpsc::Sender;

pub struct StartupViewState {
    pub filter: String,
    pub only_enabled: bool,
}

impl Default for StartupViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            only_enabled: false,
        }
    }
}

fn extract_exe_path(command: &str) -> Option<String> {
    let trimmed = command.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    let lower = trimmed.to_lowercase();
    if let Some(idx) = lower.find(".exe") {
        return Some(trimmed[..idx + 4].to_string());
    }
    if Path::new(trimmed).exists() {
        return Some(trimmed.to_string());
    }
    None
}

pub fn render_startup_view(
    ui: &mut egui::Ui,
    startup_apps: &[StartupApp],
    state: &mut StartupViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    let enabled_count = startup_apps.iter().filter(|a| a.enabled).count();
    let disabled_count = startup_apps.len().saturating_sub(enabled_count);

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, status_safe());
            ui.label(
                RichText::new(format!("Enabled at Boot: {enabled_count}"))
                    .size(12.0)
                    .monospace()
                    .color(text_primary()),
            );
            ui.label(RichText::new("  |  ").color(text_dim()));
            status_dot(ui, text_dim());
            ui.label(
                RichText::new(format!("Disabled: {disabled_count}"))
                    .size(12.0)
                    .monospace()
                    .color(text_muted()),
            );
            ui.label(RichText::new("  |  ").color(text_dim()));
            ui.label(
                RichText::new("Changes sync with Windows Task Manager StartupApproved.")
                    .size(11.5)
                    .color(text_dim()),
            );
        });
    });

    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter startup app or command...")
                .desired_width(230.0),
        );
        ui.checkbox(&mut state.only_enabled, "Enabled only");

        if ui.button("Refresh").clicked() {
            spawn_startup_refresh(action_tx.clone(), ui.ctx().clone());
        }
    });

    ui.add_space(6.0);

    let query = state.filter.to_lowercase();
    let indices: Vec<usize> = startup_apps
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            if state.only_enabled && !a.enabled {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            a.name.to_lowercase().contains(&query)
                || a.command.to_lowercase().contains(&query)
                || a.scope.label().to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    super::table_viewport(ui, |ui| {
        let avail_w = (ui.available_width() - 14.0).max(320.0);
        let spacing = ui.spacing().item_spacing.x;
        let fixed_pad = 16.0 + spacing * 4.0;
        let name_w = (avail_w * 0.24).clamp(140.0, 230.0);
        let scope_w = 112.0;
        let status_w = 80.0;
        let act_w = 140.0;
        let cmd_w = (avail_w - name_w - scope_w - status_w - act_w - fixed_pad).max(120.0);

        table_header_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                table_cell(ui, name_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Startup App").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, scope_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Scope").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, cmd_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Command / Target").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, status_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Status").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, act_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Actions").size(11.5).strong().color(text_muted()));
                });
            });
        });

        ScrollArea::vertical()
            .id_salt("startup_table_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 28.0, indices.len(), |ui, range| {
                let max_name_chars = ((name_w / 7.2) as usize).max(16);
                let max_cmd_chars = ((cmd_w / 6.8) as usize).max(16);

                for row_i in range {
                    let app = &startup_apps[indices[row_i]];

                    egui::Frame::new()
                        .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                table_cell(ui, name_w, 20.0, false, |ui| {
                                    status_dot(
                                        ui,
                                        if app.protected_reason.is_some() {
                                            status_warn()
                                        } else if app.enabled {
                                            status_safe()
                                        } else {
                                            text_dim()
                                        },
                                    );
                                    ui.label(
                                        RichText::new(truncate_middle(&app.name, max_name_chars))
                                            .size(12.0)
                                            .color(if app.enabled {
                                                text_primary()
                                            } else {
                                                text_muted()
                                            }),
                                    )
                                    .on_hover_text(&app.name);
                                });

                                table_cell(ui, scope_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(app.scope.label())
                                            .size(11.5)
                                            .color(text_muted()),
                                    );
                                });

                                table_cell(ui, cmd_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(truncate_middle(&app.command, max_cmd_chars))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_dim()),
                                    )
                                    .on_hover_text(&app.command);
                                });

                                table_cell(ui, status_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(if app.enabled { "Enabled" } else { "Disabled" })
                                            .size(11.5)
                                            .color(if app.enabled { status_safe() } else { text_dim() }),
                                    );
                                });

                                table_cell(ui, act_w, 20.0, true, |ui| {
                                    if let Some(ref reason) = app.protected_reason {
                                        ui.add_enabled(
                                            false,
                                            egui::Button::new(
                                                RichText::new("Protected").size(11.0).color(text_dim()),
                                            )
                                            .small(),
                                        )
                                        .on_disabled_hover_text(reason);
                                    } else {
                                        let btn_label = if app.enabled { "Disable" } else { "Enable" };
                                        if ui
                                            .add_enabled(
                                                !action_busy,
                                                egui::Button::new(
                                                    RichText::new(btn_label).size(11.0).color(
                                                        if app.enabled {
                                                            status_warn()
                                                        } else {
                                                            status_safe()
                                                        },
                                                    ),
                                                )
                                                .small(),
                                            )
                                            .clicked()
                                        {
                                            let next = !app.enabled;
                                            *on_action_started = Some(format!(
                                                "{} startup for {}...",
                                                if next { "Enabling" } else { "Disabling" },
                                                app.name
                                            ));
                                            spawn_toggle_startup(
                                                app.clone(),
                                                next,
                                                action_tx.clone(),
                                                ui.ctx().clone(),
                                            );
                                        }
                                    }

                                    if let Some(exe) = extract_exe_path(&app.command) {
                                        let p = Path::new(&exe);
                                        if p.exists() && ui.small_button("Open").clicked() {
                                            open_in_explorer(p);
                                        }
                                    }
                                });
                            });
                        });
                }
            });
    });
}
