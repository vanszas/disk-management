use crate::actions::{open_in_explorer, spawn_refresh_apps, spawn_uninstall_app};
use crate::models::{format_bytes, InstalledApp, ScanMessage, UsageStatus};
use crate::ui::theme::{
    status_dot, table_cell, table_header_frame, truncate_middle, row_even, row_odd, status_crit,
    status_safe, status_warn, text_dim, text_muted, text_primary,
};
use egui::{Margin, RichText, ScrollArea};
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppFilter {
    All,
    Unused,
    RarelyUsed,
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSort {
    Status,
    Size,
    Name,
}

pub struct AppsViewState {
    pub search: String,
    pub filter: AppFilter,
    pub sort_by: AppSort,
    pub sort_desc: bool,
    pub hide_protected: bool,
    pub pending_uninstall: Option<String>,
}

impl Default for AppsViewState {
    fn default() -> Self {
        Self {
            search: String::new(),
            filter: AppFilter::All,
            sort_by: AppSort::Status,
            sort_desc: false,
            hide_protected: true,
            pending_uninstall: None,
        }
    }
}

pub fn render_apps_view(
    ui: &mut egui::Ui,
    apps: &[InstalledApp],
    state: &mut AppsViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut state.filter, AppFilter::All, "All");
        ui.selectable_value(&mut state.filter, AppFilter::Unused, "Unused");
        ui.selectable_value(&mut state.filter, AppFilter::RarelyUsed, "Rare (>30d)");
        ui.selectable_value(&mut state.filter, AppFilter::Active, "Active");

        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Search app or publisher...")
                .desired_width(200.0),
        );

        ui.checkbox(&mut state.hide_protected, "Hide system runtimes & drivers");

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!action_busy, egui::Button::new("Refresh"))
                .clicked()
            {
                *on_action_started = Some("Refreshing installed applications...".to_string());
                spawn_refresh_apps(action_tx.clone(), ui.ctx().clone());
            }
            for (kind, label) in [
                (AppSort::Name, "Name"),
                (AppSort::Size, "Size"),
                (AppSort::Status, "Status"),
            ] {
                if ui
                    .selectable_label(state.sort_by == kind, label)
                    .clicked()
                {
                    if state.sort_by == kind {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = kind;
                        state.sort_desc = kind == AppSort::Size;
                    }
                }
            }
        });
    });

    ui.add_space(6.0);

    let query = state.search.to_lowercase();
    let mut indices: Vec<usize> = apps
        .iter()
        .enumerate()
        .filter(|(_, app)| {
            if state.hide_protected && app.protected_reason.is_some() {
                return false;
            }
            let matches_filter = match state.filter {
                AppFilter::All => true,
                AppFilter::Unused => app.status == UsageStatus::NeverRecorded,
                AppFilter::RarelyUsed => app.status == UsageStatus::RarelyUsed,
                AppFilter::Active => app.status == UsageStatus::Active,
            };
            if !matches_filter {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            app.name.to_lowercase().contains(&query)
                || app.publisher.to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    indices.sort_by(|&a, &b| {
        let ord = match state.sort_by {
            AppSort::Status => apps[a]
                .status
                .cmp(&apps[b].status)
                .then_with(|| apps[b].estimated_size_bytes.cmp(&apps[a].estimated_size_bytes)),
            AppSort::Size => apps[a]
                .estimated_size_bytes
                .cmp(&apps[b].estimated_size_bytes),
            AppSort::Name => apps[a]
                .name
                .to_lowercase()
                .cmp(&apps[b].name.to_lowercase()),
        };
        if state.sort_desc { ord.reverse() } else { ord }
    });

    let avail_w = (ui.available_width() - 14.0).max(320.0);
    let spacing = ui.spacing().item_spacing.x;
    let fixed_pad = 16.0 + spacing * 4.0;
    let pub_w = (avail_w * 0.17).clamp(90.0, 170.0);
    let usage_w = (avail_w * 0.23).clamp(130.0, 220.0);
    let size_w = 78.0;
    let act_w = 152.0;
    let name_w = (avail_w - pub_w - usage_w - size_w - act_w - fixed_pad).max(140.0);

    table_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            table_cell(ui, name_w, 16.0, false, |ui| {
                ui.label(RichText::new("Application").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, pub_w, 16.0, false, |ui| {
                ui.label(RichText::new("Publisher").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, usage_w, 16.0, false, |ui| {
                ui.label(RichText::new("Activity").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, size_w, 16.0, true, |ui| {
                ui.label(RichText::new("Size").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, act_w, 16.0, true, |ui| {
                ui.label(RichText::new("Actions").size(11.5).strong().color(text_muted()));
            });
        });
    });

    ScrollArea::vertical()
        .id_salt("apps_table_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 30.0, indices.len(), |ui, range| {
            let max_name_chars = ((name_w / 7.2) as usize).max(16);
            let max_pub_chars = ((pub_w / 7.0) as usize).max(12);
            let max_usage_chars = ((usage_w / 6.8) as usize).max(16);

            for row_i in range {
                let app = &apps[indices[row_i]];
                let status_color = match app.status {
                    UsageStatus::NeverRecorded => status_crit(),
                    UsageStatus::RarelyUsed => status_warn(),
                    UsageStatus::Active => status_safe(),
                    UsageStatus::Unknown => text_muted(),
                };
                let app_key = format!("{}|{}", app.name, app.version);

                egui::Frame::new()
                    .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 20.0, false, |ui| {
                                status_dot(ui, status_color);
                                let title = if app.version.is_empty() {
                                    app.name.clone()
                                } else {
                                    format!("{} (v{})", app.name, app.version)
                                };
                                ui.label(
                                    RichText::new(truncate_middle(&title, max_name_chars))
                                        .size(12.0)
                                        .color(text_primary()),
                                )
                                .on_hover_text(title);
                            });

                            let pub_text = if app.publisher.is_empty() {
                                "—"
                            } else {
                                &app.publisher
                            };
                            table_cell(ui, pub_w, 20.0, false, |ui| {
                                ui.label(
                                    RichText::new(truncate_middle(pub_text, max_pub_chars))
                                        .size(11.5)
                                        .color(text_muted()),
                                )
                                .on_hover_text(pub_text);
                            });

                            let mut act_parts = vec![app.status.label().to_string()];
                            if app.run_count > 0 {
                                act_parts.push(format!("{}x", app.run_count));
                            }
                            if let Some(lu) = app.last_used {
                                act_parts.push(lu.format("%Y-%m-%d").to_string());
                            }
                            if let Some(ref reason) = app.protected_reason {
                                act_parts.push(reason.clone());
                            }
                            let act_text = act_parts.join(" · ");
                            table_cell(ui, usage_w, 20.0, false, |ui| {
                                ui.label(
                                    RichText::new(truncate_middle(&act_text, max_usage_chars))
                                        .size(11.5)
                                        .color(if app.protected_reason.is_some() {
                                            status_warn()
                                        } else {
                                            text_muted()
                                        }),
                                )
                                .on_hover_text(format!("{act_text}\nSource: {}", app.usage_source));
                            });

                            let size_text = if app.estimated_size_bytes > 0 {
                                format_bytes(app.estimated_size_bytes)
                            } else {
                                "—".to_string()
                            };
                            table_cell(ui, size_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(size_text)
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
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
                                } else if let Some(ref cmd) = app.uninstall_string {
                                    if state.pending_uninstall.as_ref() == Some(&app_key) {
                                        if ui.small_button("No").clicked() {
                                            state.pending_uninstall = None;
                                        }
                                        if ui
                                            .add_enabled(
                                                !action_busy,
                                                egui::Button::new(
                                                    RichText::new("Confirm")
                                                        .size(11.0)
                                                        .color(status_crit()),
                                                )
                                                .small(),
                                            )
                                            .clicked()
                                        {
                                            *on_action_started = Some(format!(
                                                "Running uninstaller for {}...",
                                                app.name
                                            ));
                                            spawn_uninstall_app(
                                                app.name.clone(),
                                                cmd.clone(),
                                                action_tx.clone(),
                                                ui.ctx().clone(),
                                            );
                                            state.pending_uninstall = None;
                                        }
                                    } else if ui
                                        .add_enabled(
                                            !action_busy,
                                            egui::Button::new(
                                                RichText::new("Uninstall").size(11.0),
                                            )
                                            .small(),
                                        )
                                        .clicked()
                                    {
                                        state.pending_uninstall = Some(app_key);
                                    }
                                }

                                if let Some(ref loc) = app.install_location {
                                    if ui.small_button("Folder").clicked() {
                                        open_in_explorer(loc);
                                    }
                                }
                            });
                        });
                    });
            }
        });
}
