use crate::actions::{spawn_background_refresh, spawn_toggle_background};
use crate::models::{BackgroundItem, BackgroundKind, ScanMessage};
use crate::ui::theme::{
    card_frame, status_dot, table_cell, table_header_frame, truncate_middle, row_even, row_odd,
    status_safe, status_warn, text_dim, text_muted, text_primary,
};
use egui::{Margin, RichText, ScrollArea};
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgFilter {
    All,
    Tasks,
    Services,
}

pub struct ServicesViewState {
    pub filter: String,
    pub kind_filter: BgFilter,
    pub hide_protected: bool,
    pub loaded_once: bool,
}

impl Default for ServicesViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            kind_filter: BgFilter::All,
            hide_protected: true,
            loaded_once: false,
        }
    }
}

pub fn render_services_view(
    ui: &mut egui::Ui,
    items: &[BackgroundItem],
    state: &mut ServicesViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    if !state.loaded_once {
        state.loaded_once = true;
        spawn_background_refresh(action_tx.clone(), ui.ctx().clone());
    }

    let enabled_tasks = items
        .iter()
        .filter(|i| i.kind == BackgroundKind::ScheduledTask && i.enabled)
        .count();
    let auto_svcs = items
        .iter()
        .filter(|i| {
            i.kind == BackgroundKind::WindowsService && i.enabled && i.protected_reason.is_none()
        })
        .count();

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, status_safe());
            ui.label(
                RichText::new(format!(
                    "3rd-Party Scheduled Tasks (Enabled): {enabled_tasks}  |  Non-OS Auto Services: {auto_svcs}"
                ))
                .size(12.0)
                .monospace()
                .color(text_primary()),
            );
        });
    });

    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut state.kind_filter, BgFilter::All, "All");
        ui.selectable_value(&mut state.kind_filter, BgFilter::Tasks, "Scheduled Tasks");
        ui.selectable_value(&mut state.kind_filter, BgFilter::Services, "Services");

        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter task, service, or path...")
                .desired_width(210.0),
        );
        ui.checkbox(&mut state.hide_protected, "Hide Windows core services");

        if ui.button("Refresh").clicked() {
            spawn_background_refresh(action_tx.clone(), ui.ctx().clone());
        }
    });

    ui.add_space(6.0);

    let query = state.filter.to_lowercase();
    let indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            if state.hide_protected && item.protected_reason.is_some() {
                return false;
            }
            match state.kind_filter {
                BgFilter::All => {}
                BgFilter::Tasks => {
                    if item.kind != BackgroundKind::ScheduledTask {
                        return false;
                    }
                }
                BgFilter::Services => {
                    if item.kind != BackgroundKind::WindowsService {
                        return false;
                    }
                }
            }
            if query.is_empty() {
                return true;
            }
            item.display_name.to_lowercase().contains(&query)
                || item.id.to_lowercase().contains(&query)
                || item.command_or_path.to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    super::table_viewport(ui, |ui| {
        let avail_w = (ui.available_width() - 14.0).max(320.0);
        let spacing = ui.spacing().item_spacing.x;
        let fixed_pad = 16.0 + spacing * 4.0;
        let name_w = (avail_w * 0.25).clamp(140.0, 240.0);
        let kind_w = 72.0;
        let status_w = 80.0;
        let act_w = 100.0;
        let cmd_w = (avail_w - name_w - kind_w - status_w - act_w - fixed_pad).max(120.0);

        table_header_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                table_cell(ui, name_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Name").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, kind_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Type").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, cmd_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Executable / Task Path").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, status_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Status").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, act_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Action").size(11.5).strong().color(text_muted()));
                });
            });
        });

        ScrollArea::vertical()
            .id_salt("services_table_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 28.0, indices.len(), |ui, range| {
                let max_name_chars = ((name_w / 7.2) as usize).max(16);
                let max_cmd_chars = ((cmd_w / 6.8) as usize).max(16);

                for row_i in range {
                    let item = &items[indices[row_i]];

                    egui::Frame::new()
                        .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                table_cell(ui, name_w, 20.0, false, |ui| {
                                    status_dot(
                                        ui,
                                        if item.protected_reason.is_some() {
                                            status_warn()
                                        } else if item.enabled {
                                            status_safe()
                                        } else {
                                            text_dim()
                                        },
                                    );
                                    ui.label(
                                        RichText::new(truncate_middle(&item.display_name, max_name_chars))
                                            .size(12.0)
                                            .color(text_primary()),
                                    )
                                    .on_hover_text(format!("{}\nID: {}", item.display_name, item.id));
                                });

                                table_cell(ui, kind_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(item.kind.label())
                                            .size(11.5)
                                            .color(text_muted()),
                                    );
                                });

                                table_cell(ui, cmd_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(truncate_middle(&item.command_or_path, max_cmd_chars))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_dim()),
                                    )
                                    .on_hover_text(&item.command_or_path);
                                });

                                table_cell(ui, status_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(&item.status_label)
                                            .size(11.5)
                                            .color(if item.enabled { status_safe() } else { text_dim() }),
                                    );
                                });

                                table_cell(ui, act_w, 20.0, true, |ui| {
                                    if let Some(ref reason) = item.protected_reason {
                                        ui.add_enabled(
                                            false,
                                            egui::Button::new(
                                                RichText::new("Protected").size(11.0).color(text_dim()),
                                            )
                                            .small(),
                                        )
                                        .on_disabled_hover_text(reason);
                                    } else {
                                        let btn_label = if item.enabled {
                                            if item.kind == BackgroundKind::WindowsService {
                                                "Manual"
                                            } else {
                                                "Disable"
                                            }
                                        } else {
                                            "Enable"
                                        };
                                        if ui
                                            .add_enabled(
                                                !action_busy,
                                                egui::Button::new(
                                                    RichText::new(btn_label).size(11.0).color(
                                                        if item.enabled {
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
                                            let next = !item.enabled;
                                            *on_action_started = Some(format!(
                                                "Updating {}...",
                                                item.display_name
                                            ));
                                            spawn_toggle_background(
                                                item.clone(),
                                                next,
                                                action_tx.clone(),
                                                ui.ctx().clone(),
                                            );
                                        }
                                    }
                                });
                            });
                        });
                }
            });
    });
}
