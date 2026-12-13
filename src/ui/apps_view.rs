use crate::actions::{open_in_explorer, spawn_refresh_apps, spawn_uninstall_app};
use crate::models::{format_bytes, InstalledApp, ScanMessage, UsageStatus};
use crate::ui::theme::{
    BtnStyle, animated_focus_row, row_btn, row_even, row_odd, status_badge, status_crit,
    status_dot, status_safe, status_warn, table_cell, table_header_frame, text_dim, text_muted,
    text_primary, truncate_middle,
};
use egui::{RichText, ScrollArea};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};

type IconResult = (PathBuf, Option<egui::ColorImage>);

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
    icons: HashMap<PathBuf, Option<egui::TextureHandle>>,
    icon_request: SyncSender<(PathBuf, egui::Context)>,
    icon_results: Receiver<IconResult>,
}

impl Default for AppsViewState {
    fn default() -> Self {
        let (icon_request, requests) = mpsc::sync_channel::<(PathBuf, egui::Context)>(32);
        let (results, icon_results) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((path, ctx)) = requests.recv() {
                let image = super::preview::load_shell_icon(&path);
                if results.send((path, image)).is_err() { break; }
                ctx.request_repaint();
            }
        });
        Self {
            search: String::new(),
            filter: AppFilter::All,
            sort_by: AppSort::Status,
            sort_desc: false,
            hide_protected: true,
            pending_uninstall: None,
            icons: HashMap::new(),
            icon_request,
            icon_results,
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
    for (path, image) in state.icon_results.try_iter() {
        let texture = image.map(|img| ui.ctx().load_texture(path.display().to_string(), img, egui::TextureOptions::LINEAR));
        state.icons.insert(path, texture);
    }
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

    super::table_viewport(ui, |ui| {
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
            .show_rows(ui, 36.0, indices.len(), |ui, range| {
                let max_name_chars = (((name_w - 24.0) / 7.2) as usize).max(12);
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

                    let base_fill = if row_i % 2 == 0 { row_even() } else { row_odd() };
                    let row_id = ui.make_persistent_id(("apps_focus_row", &app_key));
                    animated_focus_row(ui, row_id, base_fill, false, |ui, _t| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 24.0, false, |ui| {
                                status_dot(ui, status_color);
                                if let Some(path) = &app.icon_path {
                                    if !state.icons.contains_key(path)
                                        && state.icon_request.try_send((path.clone(), ui.ctx().clone())).is_ok()
                                    {
                                        state.icons.insert(path.clone(), None);
                                    }
                                    if let Some(Some(icon)) = state.icons.get(path) {
                                        ui.image((icon.id(), egui::vec2(16.0, 16.0)));
                                    } else {
                                        ui.add_space(16.0 + ui.spacing().item_spacing.x);
                                    }
                                } else {
                                    ui.add_space(16.0 + ui.spacing().item_spacing.x);
                                }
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
                            table_cell(ui, pub_w, 24.0, false, |ui| {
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
                            table_cell(ui, usage_w, 24.0, false, |ui| {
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
                            table_cell(ui, size_w, 24.0, true, |ui| {
                                ui.label(
                                    RichText::new(size_text)
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
                                );
                            });

                            table_cell(ui, act_w, 24.0, true, |ui| {
                                if let Some(ref reason) = app.protected_reason {
                                    status_badge(ui, "Protected", text_dim()).on_hover_text(reason);
                                } else if let Some(ref cmd) = app.uninstall_string {
                                    if state.pending_uninstall.as_ref() == Some(&app_key) {
                                        if row_btn(ui, "No", BtnStyle::Ghost, true).clicked() {
                                            state.pending_uninstall = None;
                                        }
                                        if row_btn(ui, "Confirm", BtnStyle::Danger, !action_busy)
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
                                    } else if row_btn(
                                        ui,
                                        "Uninstall",
                                        BtnStyle::Danger,
                                        !action_busy,
                                    )
                                    .clicked()
                                    {
                                        state.pending_uninstall = Some(app_key);
                                    }
                                }

                                if let Some(ref loc) = app.install_location
                                    && row_btn(ui, "Folder", BtnStyle::Secondary, true).clicked()
                                {
                                    open_in_explorer(loc);
                                }
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
    });
}
