use crate::actions::{open_in_explorer, spawn_junk_cleanup};
use crate::models::{JunkItem, JunkRisk, ScanMessage, format_bytes};
use crate::ui::theme::{
    BtnStyle, animated_focus_row, row_btn, row_even, row_odd, status_dot, status_warn, table_cell,
    table_header_frame, text_dim, text_muted, text_primary, toolbar_btn, truncate_middle,
};
use egui::{RichText, ScrollArea};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JunkSort {
    Size,
    Name,
    Category,
}

pub struct JunkViewState {
    pub filter: String,
    pub sort_by: JunkSort,
    pub sort_desc: bool,
    pub confirm_clean: bool,
    pub pending_row_clean: Option<PathBuf>,
}

impl Default for JunkViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            sort_by: JunkSort::Size,
            sort_desc: true,
            confirm_clean: false,
            pending_row_clean: None,
        }
    }
}

pub fn render_junk_view(
    ui: &mut egui::Ui,
    items: &mut [JunkItem],
    state: &mut JunkViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    let selected_count = items.iter().filter(|i| i.selected).count();

    let query = state.filter.to_lowercase();
    let mut indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            if state.filter == crate::scanner::build_cache::CATEGORY {
                return item.category == state.filter;
            }
            query.is_empty()
                || item.name.to_lowercase().contains(&query)
                || item.category.to_lowercase().contains(&query)
                || item.path.to_string_lossy().to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    let hidden = selected_count - indices.iter().filter(|&&i| items[i].selected).count();
    if hidden > 0 {
        ui.colored_label(egui::Color32::LIGHT_RED, format!("{hidden} selected outside this filter. Clear or review all before cleaning."));
        state.confirm_clean = false;
    }
    // Compact toolbar
    ui.horizontal_wrapped(|ui| {
        if toolbar_btn(ui, "Select Safe", BtnStyle::Safe, true).clicked() {
            for item in items.iter_mut() { item.selected = false; }
            for &idx in &indices {
                items[idx].selected = items[idx].risk == JunkRisk::Safe;
            }
            state.confirm_clean = false;
        }
        if toolbar_btn(ui, "Clear", BtnStyle::Ghost, true).clicked() {
            for item in items.iter_mut() {
                item.selected = false;
            }
            state.confirm_clean = false;
        }

        if ui.selectable_label(state.filter == "Dev Bloat", "Developer folders").clicked() {
            state.filter = if state.filter == "Dev Bloat" { String::new() } else { "Dev Bloat".into() };
        }
        if ui.selectable_label(state.filter == crate::scanner::build_cache::CATEGORY, "Build caches").clicked() {
            state.filter = if state.filter == crate::scanner::build_cache::CATEGORY { String::new() } else { crate::scanner::build_cache::CATEGORY.into() };
        }
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter name, path, category...")
                .desired_width(210.0),
        );

        ui.label(
            RichText::new("Select Safe selects matching safe items. Build caches require over 7 days without changes.")
                .size(11.0)
                .color(text_dim()),
        );

        if toolbar_btn(
            ui,
            &format!("Review cleanup ({selected_count})"),
            BtnStyle::Primary,
            hidden == 0 && selected_count > 0 && !action_busy,
        )
        .clicked()
        {
            state.confirm_clean = true;
        }
    });

    if state.confirm_clean {
        let dialog = egui::Modal::new(egui::Id::unique("junk_cleanup_review"))
            .show(ui.ctx(), |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(260.0, 520.0));
                ui.heading("Review cleanup");
                ui.label("Build cache files are permanently deleted. Other items are skipped if recycling fails.");
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for item in items.iter_mut().filter(|item| item.selected) {
                        ui.checkbox(&mut item.selected, format!("{} · {}", item.name, format_bytes(item.size_bytes)));
                        ui.label(item.path.display().to_string());
                        ui.label(&item.description);
                        ui.separator();
                    }
                });
                let selected_bytes = items.iter().filter(|item| item.selected).map(|item| item.size_bytes).sum();
                let count = items.iter().filter(|item| item.selected).count();
                ui.label(format!("{count} targets · {} estimated", format_bytes(selected_bytes)));
                ui.horizontal(|ui| {
                    if toolbar_btn(ui, "Confirm Cleanup", BtnStyle::Safe, count > 0 && !action_busy)
                        .clicked()
                    {
                        let targets: Vec<(PathBuf, bool, u64)> = items
                            .iter()
                            .filter(|i| i.selected)
                            .map(|i| (i.path.clone(), i.category == "Dev Bloat", i.size_bytes))
                            .collect();
                        for item in items.iter_mut() {
                            item.selected = false;
                        }
                        *on_action_started =
                            Some(format!("Cleaning {} cache/bloat targets...", targets.len()));
                        spawn_junk_cleanup(targets, action_tx.clone(), ui.ctx().clone());
                        state.confirm_clean = false;
                    }
                    if toolbar_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                        state.confirm_clean = false;
                    }
                });
            });
        state.confirm_clean &= !dialog.should_close();
    }

    ui.add_space(6.0);

    // Sort matching items
    indices.sort_by(|&a, &b| {
        let ord = match state.sort_by {
            JunkSort::Size => items[a].size_bytes.cmp(&items[b].size_bytes),
            JunkSort::Name => items[a]
                .name
                .to_lowercase()
                .cmp(&items[b].name.to_lowercase()),
            JunkSort::Category => items[a]
                .category
                .to_lowercase()
                .cmp(&items[b].category.to_lowercase()),
        };
        if state.sort_desc { ord.reverse() } else { ord }
    });

    if ui.available_width() < 760. {
        if indices.is_empty() {
            ui.weak("No matching cache items");
        }
        ScrollArea::vertical()
            .id_salt("compact_cache")
            .show(ui, |ui| {
                for &index in &indices {
                    let item = &mut items[index];
                    let path = item.path.display().to_string();
                    ui.push_id(&item.path, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut item.selected, &item.name);
                            ui.weak(format_bytes(item.size_bytes));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.weak(&item.category).on_hover_text(&item.description);
                            ui.weak(truncate_middle(&path, 50)).on_hover_text(&path);
                            ui.menu_button("Actions", |ui| {
                                if ui.button("Open location").clicked() {
                                    open_in_explorer(&item.path);
                                    ui.close();
                                }
                                if ui.button("Copy path").clicked() {
                                    ui.ctx().copy_text(path.clone());
                                    ui.close();
                                }
                            });
                        });
                        ui.separator();
                    });
                }
            });
        return;
    }
    let avail_w = (ui.available_width() - 14.0).max(320.0);
    let spacing = ui.spacing().item_spacing.x;
    let fixed_pad = 16.0 + spacing * 5.0;
    let check_w = 24.0;
    let cat_w = 110.0;
    let files_w = 72.0;
    let size_w = 88.0;
    let act_w = 148.0;
    let name_w = (avail_w - check_w - cat_w - files_w - size_w - act_w - fixed_pad).max(140.0);

    // Sortable Header
    table_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            table_cell(ui, check_w, 20.0, false, |_| {});
            table_cell(ui, name_w, 20.0, false, |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Name & Path")
                                .size(11.5)
                                .strong()
                                .color(text_muted()),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    if state.sort_by == JunkSort::Name {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = JunkSort::Name;
                        state.sort_desc = false;
                    }
                }
            });
            table_cell(ui, cat_w, 20.0, false, |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Category")
                                .size(11.5)
                                .strong()
                                .color(text_muted()),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    if state.sort_by == JunkSort::Category {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = JunkSort::Category;
                        state.sort_desc = false;
                    }
                }
            });
            table_cell(ui, files_w, 20.0, true, |ui| {
                ui.label(RichText::new("Files").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, size_w, 20.0, true, |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Size").size(11.5).strong().color(text_muted()),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    if state.sort_by == JunkSort::Size {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = JunkSort::Size;
                        state.sort_desc = true;
                    }
                }
            });
            table_cell(ui, act_w, 20.0, true, |ui| {
                ui.label(
                    RichText::new("Actions")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
        });
    });

    // Virtualized Table Rows
    ScrollArea::vertical()
        .id_salt("junk_table_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 36.0, indices.len(), |ui, range| {
            let max_chars = ((name_w / 7.2) as usize).max(18);
            for row_i in range {
                let idx = indices[row_i];
                let path_clone = items[idx].path.clone();
                let is_dev_bloat = items[idx].category == "Dev Bloat";
                let size_bytes = items[idx].size_bytes;
                let file_count = items[idx].file_count;
                let risk = items[idx].risk;
                let name = items[idx].name.clone();
                let category = items[idx].category.clone();
                let desc = items[idx].description.clone();
                let full_path = path_clone.display().to_string();
                let base_fill = if row_i % 2 == 0 { row_even() } else { row_odd() };
                let row_id = ui.make_persistent_id(("junk_focus_row", &path_clone));

                animated_focus_row(ui, row_id, base_fill, false, |ui, _t| {
                    ui.horizontal(|ui| {
                        table_cell(ui, check_w, 24.0, false, |ui| {
                            ui.checkbox(&mut items[idx].selected, "");
                        });

                        table_cell(ui, name_w, 24.0, false, |ui| {
                            status_dot(
                                ui,
                                match risk {
                                    JunkRisk::Safe => crate::ui::theme::status_safe(),
                                    JunkRisk::Review => status_warn(),
                                },
                            );
                            let combined = format!("{name} — {full_path}");
                            ui.label(
                                RichText::new(truncate_middle(&combined, max_chars))
                                    .size(12.0)
                                    .color(text_primary()),
                            )
                            .on_hover_text(format!("{name}\n{desc}\n{full_path}"));
                        });

                        table_cell(ui, cat_w, 24.0, false, |ui| {
                            ui.label(RichText::new(&category).size(11.5).color(text_muted()));
                        });

                        table_cell(ui, files_w, 24.0, true, |ui| {
                            ui.label(
                                RichText::new(file_count.to_string())
                                    .size(11.5)
                                    .monospace()
                                    .color(text_dim()),
                            );
                        });

                        table_cell(ui, size_w, 24.0, true, |ui| {
                            ui.label(
                                RichText::new(format_bytes(size_bytes))
                                    .size(12.0)
                                    .monospace()
                                    .color(text_primary()),
                            );
                        });

                        table_cell(ui, act_w, 24.0, true, |ui| {
                            if state.pending_row_clean.as_ref() == Some(&path_clone) {
                                if row_btn(ui, "No", BtnStyle::Ghost, true).clicked() {
                                    state.pending_row_clean = None;
                                }
                                if row_btn(ui, "Confirm", BtnStyle::Safe, !action_busy).clicked()
                                {
                                    *on_action_started = Some(format!("Cleaning {name}..."));
                                    spawn_junk_cleanup(
                                        vec![(path_clone.clone(), is_dev_bloat, size_bytes)],
                                        action_tx.clone(),
                                        ui.ctx().clone(),
                                    );
                                    state.pending_row_clean = None;
                                }
                            } else {
                                let clean_style = if risk == JunkRisk::Safe {
                                    BtnStyle::Safe
                                } else {
                                    BtnStyle::Danger
                                };
                                if row_btn(ui, "Clean", clean_style, !action_busy).clicked() {
                                    state.pending_row_clean = Some(path_clone.clone());
                                }
                            }
                            if row_btn(ui, "Open", BtnStyle::Secondary, true).clicked() {
                                open_in_explorer(&path_clone);
                            }
                        });
                    });
                });
                ui.add_space(2.0);
            }
        });
}
