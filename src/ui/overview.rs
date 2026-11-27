use crate::actions::{
    open_in_explorer, open_recycle_bin, query_recycle_bin, spawn_drill_folder,
    spawn_empty_recycle_bin, spawn_recycle_path, spawn_smart_clean,
};
use crate::models::{
    DriveInfo, FolderSize, JunkRisk, ScanMessage, ScanReport, StorageSnapshot, UsageStatus,
    format_bytes,
};
use crate::safety::classify_path_safety;
use crate::scanner::snapshot::save_storage_snapshot;
use crate::ui::theme::{
    accent, bg_elevated, bg_surface, border, card_frame, kpi_tile, row_even, row_odd, status_crit,
    status_safe, status_warn, table_cell, table_header_frame, text_dim, text_muted, text_primary,
    truncate_middle,
};
use egui::{Color32, CornerRadius, Margin, RichText, ScrollArea, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub fn render_overview(
    ui: &mut egui::Ui,
    drives: &[DriveInfo],
    selected_drive: &mut String,
    report: Option<&ScanReport>,
    prev_snapshot: Option<&StorageSnapshot>,
    folder_deltas: &HashMap<PathBuf, i64>,
    drill_stack: &mut Vec<(PathBuf, Vec<FolderSize>)>,
    pending_folder_recycle: &mut Option<PathBuf>,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
    on_snapshot_saved: &mut Option<(StorageSnapshot, String)>,
) {
    // Aligned responsive drive cards (up to 4 per row, equal Y alignment, zero overlap)
    if !drives.is_empty() {
        let per_row = if ui.available_width() < 680. {
            1
        } else if ui.available_width() < 1060. {
            2
        } else {
            4
        };
        for chunk in drives.chunks(per_row) {
            ui.columns(chunk.len(), |cols| {
                for (i, d) in chunk.iter().enumerate() {
                    let root_str = format!("{}:\\", d.letter);
                    let is_selected = selected_drive.eq_ignore_ascii_case(&root_str);
                    let ratio = d.used_ratio();
                    let bar_color = if ratio >= 0.90 {
                        status_crit()
                    } else if ratio >= 0.75 {
                        status_warn()
                    } else {
                        accent()
                    };

                    let frame = egui::Frame::new()
                        .fill(bg_surface())
                        .stroke(Stroke::new(1.0, if is_selected { accent() } else { border() }))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 8));

                    let resp = frame.show(&mut cols[i], |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&root_str)
                                    .size(13.5)
                                    .strong()
                                    .color(text_primary()),
                            );
                            ui.label(
                                RichText::new(truncate_middle(&d.label, 12))
                                    .size(11.5)
                                    .color(text_muted()),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(format!("{:.0}%", ratio * 100.0))
                                            .size(11.5)
                                            .strong()
                                            .monospace()
                                            .color(bar_color),
                                    );
                                },
                            );
                        });

                        ui.add_space(5.0);
                        let bar_w = ui.available_width().max(40.0);
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::new(bar_w, 4.0), Sense::hover());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(2), bg_elevated());
                        let mut filled = rect;
                        filled.set_width((rect.width() * ratio).max(2.0));
                        ui.painter()
                            .rect_filled(filled, CornerRadius::same(2), bar_color);
                        ui.add_space(5.0);

                        ui.label(
                            RichText::new(format!(
                                "{} free of {}",
                                format_bytes(d.free_bytes),
                                format_bytes(d.total_bytes)
                            ))
                            .size(11.0)
                            .monospace()
                            .color(text_muted()),
                        );
                    });

                    if resp.response.interact(Sense::click()).clicked() {
                        *selected_drive = root_str;
                    }
                }
            });
            ui.add_space(6.0);
        }
    }

    ui.add_space(4.0);

    let Some(report) = report else {
        return;
    };

    // Compact single-strip summary metrics
    let unused_apps = report
        .installed_apps
        .iter()
        .filter(|a| {
            a.protected_reason.is_none()
                && matches!(
                    a.status,
                    UsageStatus::NeverRecorded | UsageStatus::RarelyUsed
                )
        })
        .count();
    let unused_apps_size: u64 = report
        .installed_apps
        .iter()
        .filter(|a| {
            a.protected_reason.is_none()
                && matches!(
                    a.status,
                    UsageStatus::NeverRecorded | UsageStatus::RarelyUsed
                )
        })
        .map(|a| a.estimated_size_bytes)
        .sum();

    let scan_summary = format!(
        "{} across {} files ({:.1}s, {} skipped)",
        format_bytes(report.total_scanned_bytes),
        report.total_scanned_files,
        report.duration_secs,
        report.skipped_entries
    );
    let safe_junk: Vec<(PathBuf, u64)> = report
        .junk_items
        .iter()
        .filter(|j| matches!(j.risk, JunkRisk::Safe) && j.size_bytes > 0)
        .map(|j| (j.path.clone(), j.size_bytes))
        .collect();
    let safe_temp_bytes: u64 = report
        .temporary_files
        .iter()
        .filter(|f| f.protected_reason.is_none())
        .map(|f| f.size_bytes)
        .sum();
    let safe_temp: Vec<PathBuf> = report
        .temporary_files
        .iter()
        .filter(|f| f.protected_reason.is_none())
        .map(|f| f.path.clone())
        .collect();
    let safe_total = safe_junk.iter().map(|(_, s)| *s).sum::<u64>() + safe_temp_bytes;

    // Recycle Bin indicator + Open / Empty (cached 5s to keep UI 0-overhead)
    let rb_cache_id = ui.make_persistent_id("overview_recycle_bin_cache");
    let now = std::time::Instant::now();
    let (rb_bytes, rb_items) = {
        let cached = ui
            .ctx()
            .data_mut(|d| d.get_temp::<(Option<std::time::Instant>, u64, u64)>(rb_cache_id));
        match cached {
            Some((Some(at), b, c)) if now.duration_since(at).as_secs() < 5 => (b, c),
            _ => {
                let (b, c) = query_recycle_bin();
                ui.ctx()
                    .data_mut(|d| d.insert_temp(rb_cache_id, (Some(now), b, c)));
                (b, c)
            }
        }
    };

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(format!("Scan Scope: {}", report.scanned_drive))
                        .size(13.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.label(
                    RichText::new(&scan_summary)
                        .size(11.5)
                        .color(text_muted()),
                );
                if let Some(prev) = prev_snapshot {
                    let delta =
                        (report.total_scanned_bytes as i128) - (prev.total_scanned_bytes as i128);
                    let sign = if delta >= 0 { "+" } else { "-" };
                    let abs = delta.unsigned_abs() as u64;
                    ui.label(
                        RichText::new(format!(
                            "Change since {}: {sign}{}",
                            prev.saved_at.format("%m-%d %H:%M"),
                            format_bytes(abs)
                        ))
                        .size(11.5)
                        .color(if delta > 0 { status_warn() } else { status_safe() }),
                    );
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if report.scanned_drive.len() == 3
                    && report.scanned_drive.ends_with(":\\")
                    && ui
                        .add_enabled(!action_busy, egui::Button::new("Save Snapshot").small())
                        .on_hover_text("Save current folder sizes to compare future disk growth")
                        .clicked()
                {
                    match save_storage_snapshot(report) {
                        Ok(_) => {
                            let new_snap = StorageSnapshot {
                                drive: report.scanned_drive.clone(),
                                saved_at: chrono::Local::now(),
                                total_scanned_bytes: report.total_scanned_bytes,
                                folders: report.top_folders.iter().take(60).cloned().collect(),
                            };
                            *on_snapshot_saved = Some((
                                new_snap,
                                format!("Saved storage snapshot for {}.", report.scanned_drive),
                            ));
                        }
                        Err(e) => {
                            *on_action_started = Some(e);
                        }
                    }
                }
            });
        });
    });

    ui.add_space(6.0);
    let reclaimable_str = format_bytes(safe_total + rb_bytes);
    let unused_str = format!("{unused_apps} (~{})", format_bytes(unused_apps_size));
    let wide_cards = ui.available_width() >= 680.0;
    if wide_cards {
        ui.columns(3, |cols| {
            let _ = kpi_tile(
                &mut cols[0],
                "Safe Reclaimable",
                &reclaimable_str,
                Some("Safe caches + Recycle Bin"),
                Some(if safe_total + rb_bytes > 0 {
                    status_safe()
                } else {
                    text_primary()
                }),
            );
            let _ = kpi_tile(
                &mut cols[1],
                "Unused / Rare Apps",
                &unused_str,
                Some("Installed apps not opened recently"),
                Some(if unused_apps > 0 {
                    status_warn()
                } else {
                    text_primary()
                }),
            );
            let _ = kpi_tile(
                &mut cols[2],
                "Recycle Bin",
                &format_bytes(rb_bytes),
                Some(&format!("{rb_items} items pending permanent erase")),
                Some(if rb_bytes > 0 {
                    status_warn()
                } else {
                    text_primary()
                }),
            );
        });
    }

    let show_clean = safe_total > 0;
    let show_rb = rb_bytes > 0 || rb_items > 0;
    if show_clean || show_rb {
        ui.add_space(6.0);
        let confirm_id = ui.make_persistent_id("overview_smart_clean_confirm");
        let mut confirming = ui.ctx().data_mut(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false));
        let rb_confirm_id = ui.make_persistent_id("overview_empty_rb_confirm");
        let mut rb_confirm = ui
            .ctx()
            .data_mut(|d| d.get_temp::<bool>(rb_confirm_id).unwrap_or(false));

        let render_clean =
            |ui: &mut egui::Ui, confirming: &mut bool, on_started: &mut Option<String>| {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("Smart Clean · {}", format_bytes(safe_total)))
                                    .size(13.0)
                                    .strong()
                                    .color(text_primary()),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} safe caches + {} stale temp files",
                                    safe_junk.len(),
                                    safe_temp.len()
                                ))
                                .size(11.5)
                                .color(text_muted()),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if *confirming {
                                if ui.small_button("Cancel").clicked() {
                                    *confirming = false;
                                }
                                if ui
                                    .add_enabled(
                                        !action_busy,
                                        egui::Button::new(
                                            RichText::new("Confirm")
                                                .size(11.5)
                                                .color(status_safe()),
                                        )
                                        .small(),
                                    )
                                    .clicked()
                                {
                                    *confirming = false;
                                    spawn_smart_clean(
                                        safe_junk.clone(),
                                        safe_temp.clone(),
                                        action_tx.clone(),
                                        ui.ctx().clone(),
                                    );
                                    *on_started = Some(
                                        "Running Smart Clean on safe caches & temp files..."
                                            .to_string(),
                                    );
                                }
                            } else if ui
                                .add_enabled(!action_busy, egui::Button::new("Clean Safe").small())
                                .clicked()
                            {
                                *confirming = true;
                            }
                        });
                    });
                });
            };

        let render_rb =
            |ui: &mut egui::Ui, rb_confirm: &mut bool, on_started: &mut Option<String>| {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("Recycle Bin · {}", format_bytes(rb_bytes)))
                                    .size(13.0)
                                    .strong()
                                    .color(text_primary()),
                            );
                            ui.label(
                                RichText::new(format!("{rb_items} deleted items holding disk space"))
                                    .size(11.5)
                                    .color(text_muted()),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if *rb_confirm {
                                if ui.small_button("Cancel").clicked() {
                                    *rb_confirm = false;
                                }
                                if ui
                                    .add_enabled(
                                        !action_busy,
                                        egui::Button::new(
                                            RichText::new("Confirm Empty")
                                                .size(11.5)
                                                .color(status_crit()),
                                        )
                                        .small(),
                                    )
                                    .clicked()
                                {
                                    *rb_confirm = false;
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(
                                            rb_cache_id,
                                            (Option::<std::time::Instant>::None, 0u64, 0u64),
                                        )
                                    });
                                    spawn_empty_recycle_bin(action_tx.clone(), ui.ctx().clone());
                                    *on_started = Some("Emptying Recycle Bin...".to_string());
                                }
                            } else if ui
                                .add_enabled(!action_busy, egui::Button::new("Empty").small())
                                .clicked()
                            {
                                *rb_confirm = true;
                            }
                            if ui.small_button("Open").clicked() {
                                open_recycle_bin();
                            }
                        });
                    });
                });
            };

        if show_clean && show_rb && wide_cards {
            ui.columns(2, |cols| {
                render_clean(&mut cols[0], &mut confirming, on_action_started);
                render_rb(&mut cols[1], &mut rb_confirm, on_action_started);
            });
        } else {
            if show_clean {
                render_clean(ui, &mut confirming, on_action_started);
            }
            if show_rb {
                if show_clean {
                    ui.add_space(6.0);
                }
                render_rb(ui, &mut rb_confirm, on_action_started);
            }
        }

        ui.ctx().data_mut(|d| d.insert_temp(confirm_id, confirming));
        ui.ctx().data_mut(|d| d.insert_temp(rb_confirm_id, rb_confirm));
    }

    ui.add_space(8.0);

    // Top Folders precision table (supports interactive Drill-Down)
    if !drill_stack.is_empty() {
        let mut go_root = false;
        let mut go_back = false;
        let mut jump_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("<- Back")
                .on_hover_text("Return to the previous folder")
                .clicked()
            {
                go_back = true;
            }
            if drill_stack.len() > 1 && ui.small_button("Root").clicked() {
                go_root = true;
            }
            if ui.link("Root").clicked() {
                go_root = true;
            }
            let total = drill_stack.len();
            for (idx, (path, _)) in drill_stack.iter().enumerate() {
                ui.weak("›");
                let seg = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                if idx + 1 == total {
                    ui.label(
                        RichText::new(seg)
                            .size(11.5)
                            .strong()
                            .color(accent()),
                    );
                } else if ui
                    .link(&seg)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    jump_idx = Some(idx);
                }
            }
        });
        if go_root {
            drill_stack.clear();
        } else if let Some(idx) = jump_idx {
            drill_stack.truncate(idx + 1);
        } else if go_back {
            drill_stack.pop();
        }
        ui.add_space(4.0);
    }

    let (active_folders, max_folder): (&[FolderSize], u64) =
        if let Some((_, drilled)) = drill_stack.last() {
            (
                drilled.as_slice(),
                drilled.first().map(|f| f.size_bytes.max(1)).unwrap_or(1),
            )
        } else {
            (
                report.top_folders.as_slice(),
                report
                    .top_folders
                    .first()
                    .map(|f| f.size_bytes.max(1))
                    .unwrap_or(1),
            )
        };

    if ui.available_width() < 720. {
        ui.strong("Largest folders");
        let mut drill_target = None;
        for folder in active_folders {
            ui.push_id(&folder.path, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .link(&folder.name)
                        .on_hover_text(folder.path.display().to_string())
                        .clicked()
                    {
                        drill_target = Some(folder.path.clone());
                    }
                    ui.weak(format_bytes(folder.size_bytes));
                    if let Some(delta) = folder_deltas.get(&folder.path) {
                        ui.weak(format!(
                            "{}{}",
                            if *delta >= 0 { "+" } else { "-" },
                            format_bytes(delta.unsigned_abs())
                        ));
                    }
                    ui.menu_button("Actions", |ui| {
                        if ui.button("Open location").clicked() {
                            open_in_explorer(&folder.path);
                            ui.close();
                        }
                        if ui.button("Copy path").clicked() {
                            ui.ctx().copy_text(folder.path.display().to_string());
                            ui.close();
                        }
                        if classify_path_safety(&folder.path)
                            .protected_reason()
                            .is_none()
                            && ui
                                .add_enabled(!action_busy, egui::Button::new("Review removal"))
                                .clicked()
                        {
                            *pending_folder_recycle = Some(folder.path.clone());
                            ui.close();
                        }
                    });
                });
                if pending_folder_recycle.as_ref() == Some(&folder.path) {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(!action_busy, egui::Button::new("Confirm removal"))
                            .clicked()
                        {
                            *on_action_started = Some(format!("Removing folder {}…", folder.name));
                            spawn_recycle_path(
                                folder.path.clone(),
                                true,
                                action_tx.clone(),
                                ui.ctx().clone(),
                            );
                            *pending_folder_recycle = None;
                        }
                        if ui.small_button("Cancel").clicked() {
                            *pending_folder_recycle = None;
                        }
                    });
                }
                ui.separator();
            });
        }
        if let Some(target) = drill_target {
            *on_action_started = Some(format!("Inspecting {}…", target.display()));
            spawn_drill_folder(target, action_tx.clone(), ui.ctx().clone());
        }
        return;
    }
    let avail_w = (ui.available_width() - 14.0).max(320.0);
    let spacing = ui.spacing().item_spacing.x;
    let has_deltas = !folder_deltas.is_empty() && drill_stack.is_empty();
    let delta_w = if has_deltas { 86.0 } else { 0.0 };
    let fixed_pad = 16.0 + spacing * if has_deltas { 5.0 } else { 4.0 };
    let files_w = 74.0;
    let size_w = 84.0;
    let act_w = 176.0;
    let bar_w = (avail_w * 0.18).clamp(60.0, 160.0);
    let name_w = (avail_w - files_w - size_w - delta_w - act_w - bar_w - fixed_pad).max(110.0);

    table_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            table_cell(ui, name_w, 16.0, false, |ui| {
                ui.label(
                    RichText::new("Folder (Click to Drill)")
                        .size(11.5)
                        .strong()
                        .color(text_muted()),
                );
            });
            table_cell(ui, bar_w, 16.0, false, |ui| {
                ui.label(RichText::new("Share").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, files_w, 16.0, true, |ui| {
                ui.label(RichText::new("Files").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, size_w, 16.0, true, |ui| {
                ui.label(RichText::new("Size").size(11.5).strong().color(text_muted()));
            });
            if has_deltas {
                table_cell(ui, delta_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Delta").size(11.5).strong().color(text_muted()));
                });
            }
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

    let mut drill_target: Option<PathBuf> = None;

    ScrollArea::vertical()
        .id_salt("overview_folders_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 28.0, active_folders.len(), |ui, range| {
            let max_chars = ((name_w / 7.2) as usize).max(14);

            for idx in range {
                let folder = &active_folders[idx];
                let ratio = folder.size_bytes as f32 / max_folder as f32;
                let protected = classify_path_safety(&folder.path).protected_reason();

                egui::Frame::new()
                    .fill(if idx % 2 == 0 { row_even() } else { row_odd() })
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 20.0, false, |ui| {
                                let label_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_middle(&folder.name, max_chars))
                                            .size(12.5)
                                            .color(text_primary()),
                                    )
                                    .sense(Sense::click()),
                                );
                                if label_resp
                                    .on_hover_text(format!(
                                        "Click to drill into {}",
                                        folder.path.display()
                                    ))
                                    .clicked()
                                {
                                    drill_target = Some(folder.path.clone());
                                }
                            });

                            table_cell(ui, bar_w, 20.0, false, |ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(bar_w - 4.0, 6.0),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(rect, CornerRadius::same(2), bg_elevated());
                                let mut filled = rect;
                                filled.set_width((rect.width() * ratio).max(2.0));
                                ui.painter().rect_filled(
                                    filled,
                                    CornerRadius::same(2),
                                    Color32::from_rgb(76, 125, 210),
                                );
                            });

                            table_cell(ui, files_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(folder.file_count.to_string())
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });

                            table_cell(ui, size_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(folder.size_bytes))
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
                                );
                            });

                            if has_deltas {
                                table_cell(ui, delta_w, 20.0, true, |ui| {
                                    if let Some(&diff) = folder_deltas.get(&folder.path) {
                                        let sign = if diff >= 0 { "+" } else { "-" };
                                        let col = if diff > 0 { status_warn() } else { status_safe() };
                                        ui.label(
                                            RichText::new(format!(
                                                "{sign}{}",
                                                format_bytes(diff.unsigned_abs())
                                            ))
                                            .size(11.0)
                                            .monospace()
                                            .color(col),
                                        );
                                    } else {
                                        ui.label(RichText::new("—").size(11.0).color(text_dim()));
                                    }
                                });
                            }

                            table_cell(ui, act_w, 20.0, true, |ui| {
                                if let Some(reason) = protected {
                                    ui.add_enabled(
                                        false,
                                        egui::Button::new(
                                            RichText::new("Protected").size(11.0).color(text_dim()),
                                        )
                                        .small(),
                                    )
                                    .on_disabled_hover_text(reason);
                                } else if pending_folder_recycle.as_ref() == Some(&folder.path) {
                                    if ui.small_button("No").clicked() {
                                        *pending_folder_recycle = None;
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
                                            Some(format!("Deleting folder {}...", folder.name));
                                        spawn_recycle_path(
                                            folder.path.clone(),
                                            true,
                                            action_tx.clone(),
                                            ui.ctx().clone(),
                                        );
                                        *pending_folder_recycle = None;
                                    }
                                } else if ui
                                    .add_enabled(
                                        !action_busy,
                                        egui::Button::new(RichText::new("Delete").size(11.0))
                                            .small(),
                                    )
                                    .clicked()
                                {
                                    *pending_folder_recycle = Some(folder.path.clone());
                                }
                                if ui.small_button("Open").clicked() {
                                    open_in_explorer(&folder.path);
                                }
                                if ui.small_button("Drill").clicked() {
                                    drill_target = Some(folder.path.clone());
                                }
                            });
                        });
                    });
            }
        });

    if let Some(target) = drill_target {
        *on_action_started = Some(format!("Inspecting {}...", target.display()));
        spawn_drill_folder(target, action_tx.clone(), ui.ctx().clone());
    }
}
