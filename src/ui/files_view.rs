use crate::actions::{open_in_explorer, spawn_recycle_path};
use crate::models::{HeavyFile, ScanMessage, format_bytes};
use crate::ui::theme::{
    row_even, row_odd, status_crit, status_warn, text_dim, text_muted, text_primary, status_dot,
    table_cell, table_header_frame, truncate_middle,
};
use egui::{Margin, RichText, ScrollArea};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSort {
    Size,
    Name,
    Modified,
}

pub struct FilesViewState {
    pub filter: String,
    pub hide_protected: bool,
    pub sort_by: FileSort,
    pub sort_desc: bool,
    pub pending_recycle: Option<PathBuf>,
}

impl Default for FilesViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            hide_protected: true,
            sort_by: FileSort::Size,
            sort_desc: true,
            pending_recycle: None,
        }
    }
}

pub fn render_files_view(
    ui: &mut egui::Ui,
    files: &[HeavyFile],
    state: &mut FilesViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Heavy Files (> 50 MB)")
                .size(14.0)
                .strong()
                .color(text_primary()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter name, path, or .ext...")
                .desired_width(220.0),
        );
        ui.checkbox(&mut state.hide_protected, "Hide protected system files");

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new("Sort:").size(11.5).color(text_dim()));
            for (kind, label) in [
                (FileSort::Modified, "Date"),
                (FileSort::Name, "Name"),
                (FileSort::Size, "Size"),
            ] {
                if ui.selectable_label(state.sort_by == kind, label).clicked() {
                    if state.sort_by == kind {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = kind;
                        state.sort_desc = kind != FileSort::Name;
                    }
                }
            }
        });
    });

    ui.add_space(6.0);

    let query = state.filter.to_lowercase();
    let mut indices: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| {
            if state.hide_protected && file.protected_reason.is_some() {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            file.name.to_lowercase().contains(&query)
                || file.path.to_string_lossy().to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    indices.sort_by(|&a, &b| {
        let ord = match state.sort_by {
            FileSort::Size => files[a].size_bytes.cmp(&files[b].size_bytes),
            FileSort::Name => files[a]
                .name
                .to_lowercase()
                .cmp(&files[b].name.to_lowercase()),
            FileSort::Modified => files[a].modified.cmp(&files[b].modified),
        };
        if state.sort_desc { ord.reverse() } else { ord }
    });

    if ui.available_width() < 620. {
        if indices.is_empty() {
            ui.weak("No matching files");
        }
        ScrollArea::vertical()
            .id_salt("compact_files")
            .show(ui, |ui| {
                for &index in &indices {
                    let file = &files[index];
                    let path = file.path.display().to_string();
                    ui.push_id(&file.path, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&file.name);
                            ui.weak(format_bytes(file.size_bytes));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(truncate_middle(&path, 52)).on_hover_text(&path);
                            ui.menu_button("Actions", |ui| {
                                if ui.button("Open location").clicked() {
                                    open_in_explorer(&file.path);
                                    ui.close();
                                }
                                if ui.button("Copy path").clicked() {
                                    ui.ctx().copy_text(path.clone());
                                    ui.close();
                                }
                                if file.protected_reason.is_none()
                                    && ui
                                        .add_enabled(
                                            !action_busy,
                                            egui::Button::new("Review removal"),
                                        )
                                        .clicked()
                                {
                                    state.pending_recycle = Some(file.path.clone());
                                    ui.close();
                                }
                            });
                        });
                        if state.pending_recycle.as_ref() == Some(&file.path) {
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(!action_busy, egui::Button::new("Confirm removal"))
                                    .clicked()
                                {
                                    spawn_recycle_path(
                                        file.path.clone(),
                                        false,
                                        action_tx.clone(),
                                        ui.ctx().clone(),
                                    );
                                    *on_action_started = Some(format!("Removing {}…", file.name));
                                    state.pending_recycle = None;
                                }
                                if ui.small_button("Cancel").clicked() {
                                    state.pending_recycle = None;
                                }
                            });
                        }
                        ui.separator();
                    });
                }
            });
        return;
    }
    let avail_w = (ui.available_width() - 14.0).max(320.0);
    let spacing = ui.spacing().item_spacing.x;
    let fixed_pad = 16.0 + spacing * 4.0;
    let name_w = (avail_w * 0.23).clamp(140.0, 240.0);
    let date_w = 82.0;
    let size_w = 84.0;
    let act_w = 140.0;
    let dir_w = (avail_w - name_w - date_w - size_w - act_w - fixed_pad).max(110.0);

    table_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            table_cell(ui, name_w, 16.0, false, |ui| {
                ui.label(
                    RichText::new("File Name")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
            table_cell(ui, dir_w, 16.0, false, |ui| {
                ui.label(
                    RichText::new("Directory")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
            table_cell(ui, date_w, 16.0, true, |ui| {
                ui.label(
                    RichText::new("Modified")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
            table_cell(ui, size_w, 16.0, true, |ui| {
                ui.label(RichText::new("Size").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, act_w, 16.0, true, |ui| {
                ui.label(
                    RichText::new("Actions")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
        });
    });

    ScrollArea::vertical()
        .id_salt("files_table_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 28.0, indices.len(), |ui, range| {
            let max_name_chars = ((name_w / 7.2) as usize).max(16);
            let max_dir_chars = ((dir_w / 6.8) as usize).max(16);

            for row_i in range {
                let file = &files[indices[row_i]];
                let full_path = file.path.display().to_string();
                let dir_str = file
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();

                egui::Frame::new()
                    .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 20.0, false, |ui| {
                                if file.protected_reason.is_some() {
                                    status_dot(ui, status_warn());
                                }
                                ui.label(
                                    RichText::new(truncate_middle(&file.name, max_name_chars))
                                        .size(12.0)
                                        .color(text_primary()),
                                )
                                .on_hover_text(&full_path);
                            });

                            table_cell(ui, dir_w, 20.0, false, |ui| {
                                ui.label(
                                    RichText::new(truncate_middle(&dir_str, max_dir_chars))
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                )
                                .on_hover_text(&full_path);
                            });

                            let date_text = file
                                .modified
                                .map(|dt| dt.format("%Y-%m-%d").to_string())
                                .unwrap_or_else(|| "—".to_string());
                            table_cell(ui, date_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(date_text)
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });

                            table_cell(ui, size_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(file.size_bytes))
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
                                );
                            });

                            table_cell(ui, act_w, 20.0, true, |ui| {
                                if let Some(ref reason) = file.protected_reason {
                                    ui.add_enabled(
                                        false,
                                        egui::Button::new(
                                            RichText::new("Protected").size(11.0).color(text_dim()),
                                        )
                                        .small(),
                                    )
                                    .on_disabled_hover_text(reason);
                                } else if state.pending_recycle.as_ref() == Some(&file.path) {
                                    if ui.small_button("No").clicked() {
                                        state.pending_recycle = None;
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
                                        *on_action_started =
                                            Some(format!("Deleting {}...", file.name));
                                        spawn_recycle_path(
                                            file.path.clone(),
                                            false,
                                            action_tx.clone(),
                                            ui.ctx().clone(),
                                        );
                                        state.pending_recycle = None;
                                    }
                                } else if ui
                                    .add_enabled(
                                        !action_busy,
                                        egui::Button::new(RichText::new("Recycle").size(11.0))
                                            .small(),
                                    )
                                    .clicked()
                                {
                                    state.pending_recycle = Some(file.path.clone());
                                }
                                if ui.small_button("Open").clicked() {
                                    open_in_explorer(&file.path);
                                }
                            });
                        });
                    });
            }
        });
}
