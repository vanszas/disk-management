use crate::actions::{
    open_in_explorer, open_recycle_bin, query_recycle_bin, spawn_drill_folder,
    spawn_empty_recycle_bin, spawn_recycle_path, spawn_smart_clean,
};
use crate::models::{
    DriveInfo, FolderSize, JunkRisk, ScanMessage, ScanReport, StorageSnapshot, format_bytes,
};
use crate::safety::classify_path_safety;
use crate::scanner::snapshot::save_storage_snapshot;
use crate::ui::performance_view::OverviewTelemetry;
use crate::ui::theme::{
    BtnStyle, accent, animated_focus_row, area_trend_chart, bg_elevated, bg_surface, border,
    capsule_bar_chart, card_frame, donut_kpi_card, focus_bar_enabled, focus_bar_hud,
    focus_bar_toggle, hero_card_frame, hero_pill_btn, is_light_mode, row_btn, row_even, row_odd,
    status_badge, status_crit, status_safe, status_warn, table_cell, table_header_frame,
    text_dim, text_muted, text_primary, toolbar_btn, truncate_middle,
};
use egui::{Color32, CornerRadius, Margin, RichText, ScrollArea, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

pub struct OverviewState<'a> {
    pub drives: &'a [DriveInfo],
    pub selected_drive: &'a mut String,
    pub report: Option<&'a ScanReport>,
    pub prev_snapshot: Option<&'a StorageSnapshot>,
    pub folder_deltas: &'a HashMap<PathBuf, i64>,
    pub drill_stack: &'a mut Vec<(PathBuf, Vec<FolderSize>)>,
    pub pending_folder_recycle: &'a mut Option<PathBuf>,
    pub folder_input: &'a mut String,
    pub action_busy: bool,
    pub scanning: bool,
    pub scan_label: &'a str,
    pub telemetry: &'a OverviewTelemetry,
    pub action_tx: &'a Sender<ScanMessage>,
}

#[derive(Default)]
pub struct OverviewOut {
    pub on_action_started: Option<String>,
    pub on_snapshot_saved: Option<(StorageSnapshot, String)>,
    pub on_scan_folder: Option<PathBuf>,
    pub on_trigger_scan: bool,
    pub on_browse_folder: bool,
    pub on_submit_folder_input: bool,
    pub on_open_perf: bool,
    pub on_open_ram: bool,
}

pub fn render_overview(ui: &mut egui::Ui, state: OverviewState<'_>) -> OverviewOut {
    let mut out = OverviewOut::default();
    let light = is_light_mode();
    let selected_drive_info = state
        .drives
        .iter()
        .find(|d| {
            let root = format!("{}:\\", d.letter);
            state.selected_drive.eq_ignore_ascii_case(&root)
        })
        .or_else(|| state.drives.first());

    // Recycle Bin stats (cached 5s)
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

    let avail_w = ui.available_width();
    let spacing = ui.spacing().item_spacing.x;

    // --- ROW 1: Bento Hero Storage Card + Area Distribution Curve + Drives Deck ---
    let render_hero = |ui: &mut egui::Ui, min_h: f32, out: &mut OverviewOut| {
        hero_card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);

            let (hero_fg, hero_muted, hero_track) = if light {
                (
                    Color32::from_rgb(243, 246, 249),
                    Color32::from_rgb(154, 166, 178),
                    Color32::from_rgb(35, 42, 48),
                )
            } else {
                (
                    Color32::from_rgb(15, 23, 26),
                    Color32::from_rgb(86, 98, 108),
                    Color32::from_rgb(230, 236, 233),
                )
            };

            let (drive_title, used_bytes, free_bytes, total_bytes, ratio) =
                if let Some(d) = selected_drive_info {
                    (
                        format!("{}:\\ {}", d.letter, truncate_middle(&d.label, 14)),
                        d.used_bytes,
                        d.free_bytes,
                        d.total_bytes,
                        d.used_ratio(),
                    )
                } else {
                    ("Local Storage".to_string(), 0, 0, 0, 0.0)
                };

            let bar_col = if ratio >= 0.90 {
                status_crit()
            } else if ratio >= 0.78 {
                status_warn()
            } else {
                Color32::from_rgb(30, 215, 96)
            };

            ui.horizontal(|ui| {
                ui.label(RichText::new("Storage Capacity").size(12.5).color(hero_muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(report) = state.report
                        && report.scanned_drive.len() == 3
                        && report.scanned_drive.ends_with(":\\")
                    {
                        let snap_btn = egui::Button::new(
                            RichText::new("+").size(14.0).strong().color(hero_fg),
                        )
                        .fill(if light {
                            Color32::from_rgb(30, 36, 42)
                        } else {
                            Color32::from_rgb(240, 244, 242)
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if light {
                                Color32::from_rgb(52, 62, 70)
                            } else {
                                Color32::from_rgb(212, 222, 217)
                            },
                        ))
                        .corner_radius(CornerRadius::same(14))
                        .min_size(Vec2::splat(28.0));
                        if ui
                            .add_enabled(!state.action_busy, snap_btn)
                            .on_hover_text("Save current folder snapshot for growth tracking")
                            .clicked()
                        {
                            match save_storage_snapshot(report) {
                                Ok(_) => {
                                    let new_snap = StorageSnapshot {
                                        drive: report.scanned_drive.clone(),
                                        saved_at: chrono::Local::now(),
                                        total_scanned_bytes: report.total_scanned_bytes,
                                        folders: report
                                            .top_folders
                                            .iter()
                                            .take(60)
                                            .cloned()
                                            .collect(),
                                    };
                                    out.on_snapshot_saved = Some((
                                        new_snap,
                                        format!(
                                            "Saved storage snapshot for {}.",
                                            report.scanned_drive
                                        ),
                                    ));
                                }
                                Err(e) => out.on_action_started = Some(e),
                            }
                        }
                    }
                    ui.label(
                        RichText::new(&drive_title)
                            .size(11.5)
                            .strong()
                            .color(hero_muted),
                    );
                });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format_bytes(used_bytes))
                        .size(28.0)
                        .strong()
                        .color(hero_fg),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!("{:.0}% USED", ratio * 100.0))
                        .size(11.5)
                        .strong()
                        .color(hero_muted),
                );
            });

            let sub = if let Some(rep) = state.report {
                format!(
                    "{} free of {} · {} files ({:.1}s)",
                    format_bytes(free_bytes),
                    format_bytes(total_bytes),
                    rep.total_scanned_files,
                    rep.duration_secs
                )
            } else {
                format!(
                    "{} free of {} · Run Scan to inspect folders",
                    format_bytes(free_bytes),
                    format_bytes(total_bytes)
                )
            };
            ui.add(egui::Label::new(RichText::new(&sub).size(11.5).color(hero_muted)).truncate())
                .on_hover_text(&sub);

            ui.add_space(8.0);
            let tw = ui.available_width().max(60.0);
            let (tr, _) = ui.allocate_exact_size(Vec2::new(tw, 6.0), Sense::hover());
            ui.painter().rect_filled(tr, CornerRadius::same(3), hero_track);
            let mut filled = tr;
            filled.set_width((tr.width() * ratio).max(4.0));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(3), bar_col);

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let half_w = ((ui.available_width() - 10.0) * 0.5).max(96.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(half_w, 34.0),
                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        if hero_pill_btn(
                            ui,
                            "Browse Folder",
                            false,
                            !state.scanning && !state.action_busy,
                        )
                        .on_hover_text("Pick a folder with Windows Explorer to scan")
                        .clicked()
                        {
                            out.on_browse_folder = true;
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(half_w, 34.0),
                    egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                    |ui| {
                        if hero_pill_btn(
                            ui,
                            state.scan_label,
                            true,
                            !state.scanning && !state.action_busy,
                        )
                        .clicked()
                        {
                            out.on_trigger_scan = true;
                        }
                    },
                );
            });
        });
    };

    let render_trend_card = |ui: &mut egui::Ui, min_h: f32| {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Folder Distribution")
                        .size(14.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(rep) = state.report {
                        status_badge(
                            ui,
                            &format!("{} folders", rep.top_folders.len()),
                            status_safe(),
                        );
                    } else {
                        status_badge(ui, "Ready", text_muted());
                    }
                });
            });

            if let Some(rep) = state.report
                && !rep.top_folders.is_empty()
            {
                let top = &rep.top_folders[..rep.top_folders.len().min(6)];
                let max_b = top.first().map(|f| f.size_bytes.max(1)).unwrap_or(1) as f32;
                // Wave-arrange folder ratios so the largest folder peaks naturally near the middle
                let wave_order = [3usize, 1, 0, 2, 4, 5];
                let mut vals = Vec::new();
                let mut lbls = Vec::new();
                for &idx in &wave_order {
                    if let Some(f) = top.get(idx) {
                        vals.push((f.size_bytes as f32 / max_b).clamp(0.10, 1.0));
                        lbls.push(short_label(&f.name, 5));
                    }
                }
                if vals.len() < 2 {
                    vals = vec![0.35, vals.first().copied().unwrap_or(0.9), 0.25];
                }
                let ref_lbls: Vec<&str> = lbls.iter().map(String::as_str).collect();
                let peak_str = format_bytes(top[0].size_bytes);
                ui.add_space(4.0);
                area_trend_chart(ui, &vals, &ref_lbls, &peak_str, (min_h - 38.0).max(96.0));
            } else {
                let vals = if state.telemetry.ram_history.len() >= 2 {
                    state.telemetry.ram_history.clone()
                } else {
                    vec![0.35, 0.48, 0.62, 0.56, 0.72, 0.64]
                };
                let peak = state
                    .telemetry
                    .ram_used
                    .map(format_bytes)
                    .unwrap_or_else(|| "Live".into());
                ui.add_space(4.0);
                area_trend_chart(
                    ui,
                    &vals,
                    &["-50s", "-30s", "Peak", "-10s", "Now"],
                    &peak,
                    (min_h - 38.0).max(96.0),
                );
            }
        });
    };

    let render_drives_card = |ui: &mut egui::Ui, min_h: f32, selected: &mut String| {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Your Drives")
                        .size(14.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_badge(
                        ui,
                        &format!("{} active", state.drives.len()),
                        accent(),
                    );
                });
            });
            ui.add_space(6.0);

            for d in state.drives.iter().take(3) {
                let root_str = format!("{}:\\", d.letter);
                let is_sel = selected.eq_ignore_ascii_case(&root_str);
                let ratio = d.used_ratio();
                let bar_col = if ratio >= 0.90 {
                    status_crit()
                } else if ratio >= 0.78 {
                    status_warn()
                } else {
                    accent()
                };
                let tile = egui::Frame::new()
                    .fill(if is_sel {
                        if light {
                            Color32::from_rgb(236, 253, 245)
                        } else {
                            Color32::from_rgb(17, 36, 25)
                        }
                    } else {
                        bg_elevated()
                    })
                    .stroke(Stroke::new(1.0, if is_sel { accent() } else { border() }))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(10, 7));

                let resp = tile.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&root_str)
                                .size(12.5)
                                .strong()
                                .color(text_primary()),
                        );
                        ui.label(
                            RichText::new(truncate_middle(&d.label, 12))
                                .size(11.0)
                                .color(text_muted()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{:.0}% · {} free",
                                    ratio * 100.0,
                                    format_bytes(d.free_bytes)
                                ))
                                .size(10.5)
                                .monospace()
                                .color(bar_col),
                            );
                        });
                    });
                    ui.add_space(3.0);
                    let bw = ui.available_width().max(40.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(bw, 4.0), Sense::hover());
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(2), bg_surface());
                    let mut fl = r;
                    fl.set_width((r.width() * ratio).max(3.0));
                    ui.painter().rect_filled(fl, CornerRadius::same(2), bar_col);
                });
                let clicked = resp.response.interact(Sense::click());
                if clicked.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if clicked.clicked() {
                    *selected = root_str;
                }
                ui.add_space(4.0);
            }
        });
    };

    if avail_w >= 920.0 {
        let hero_h = 186.0;
        let w_rem = (avail_w - spacing * 2.0).max(600.0);
        let w0 = (w_rem * 0.37).round();
        let w1 = (w_rem * 0.34).round();
        let w2 = (w_rem - w0 - w1).max(180.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(w0, hero_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(w0);
                    ui.set_max_width(w0);
                    render_hero(ui, hero_h, &mut out);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(w1, hero_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(w1);
                    ui.set_max_width(w1);
                    render_trend_card(ui, hero_h);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(w2, hero_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(w2);
                    ui.set_max_width(w2);
                    render_drives_card(ui, hero_h, state.selected_drive);
                },
            );
        });
    } else {
        render_hero(ui, 168.0, &mut out);
        ui.add_space(8.0);
        if avail_w >= 580.0 {
            ui.columns(2, |cols| {
                render_trend_card(&mut cols[0], 172.0);
                render_drives_card(&mut cols[1], 172.0, state.selected_drive);
            });
        } else {
            render_trend_card(ui, 160.0);
            ui.add_space(8.0);
            render_drives_card(ui, 140.0, state.selected_drive);
        }
    }

    ui.add_space(8.0);

    // --- ROW 2: Compute Donut + Memory/VRAM Donut + Reclaimable Capsule Bars ---
    let gpu_or_cpu_ratio = state
        .telemetry
        .gpu_pct
        .or(state.telemetry.cpu_pct)
        .unwrap_or(0.0)
        / 100.0;
    let gpu_or_cpu_val = if let Some(g) = state.telemetry.gpu_pct {
        format!("{g:.0}% GPU")
    } else if let Some(c) = state.telemetry.cpu_pct {
        format!("{c:.0}% CPU")
    } else {
        "Sampling...".to_string()
    };
    let cpu_gpu_detail = match (
        state.telemetry.gpu_name.is_empty(),
        state.telemetry.cpu_pct,
    ) {
        (false, Some(c)) => format!("{} · CPU {c:.0}%", state.telemetry.gpu_name),
        (false, None) => state.telemetry.gpu_name.clone(),
        (true, _) if !state.telemetry.cpu_name.is_empty() => state.telemetry.cpu_name.clone(),
        _ => "Live adapter & CPU load".to_string(),
    };
    let compute_ring_col = if gpu_or_cpu_ratio >= 0.85 {
        status_crit()
    } else if gpu_or_cpu_ratio >= 0.65 {
        status_warn()
    } else {
        status_safe()
    };

    let ram_ratio = match (state.telemetry.ram_used, state.telemetry.ram_total) {
        (Some(u), Some(t)) if t > 0 => u as f32 / t as f32,
        _ => 0.0,
    };
    let vram_str = match (state.telemetry.vram_used, state.telemetry.vram_total) {
        (Some(u), Some(t)) if t > 0 => format!("VRAM {} / {}", format_bytes(u), format_bytes(t)),
        _ => "VRAM telemetry active".to_string(),
    };
    let ram_val = match (state.telemetry.ram_used, state.telemetry.ram_total) {
        (Some(u), Some(t)) if t > 0 => {
            format!("{} / {}", format_bytes(u), format_bytes(t))
        }
        _ => "Sampling...".to_string(),
    };
    let mem_ring_col = if ram_ratio >= 0.80 {
        status_crit()
    } else if ram_ratio >= 0.58 {
        Color32::from_rgb(255, 118, 108)
    } else {
        status_safe()
    };

    let safe_junk: Vec<(PathBuf, u64)> = state
        .report
        .map(|r| {
            r.junk_items
                .iter()
                .filter(|j| matches!(j.risk, JunkRisk::Safe) && j.size_bytes > 0)
                .map(|j| (j.path.clone(), j.size_bytes))
                .collect()
        })
        .unwrap_or_default();
    let safe_temp_bytes: u64 = state
        .report
        .map(|r| {
            r.temporary_files
                .iter()
                .filter(|f| f.protected_reason.is_none())
                .map(|f| f.size_bytes)
                .sum()
        })
        .unwrap_or(0);
    let safe_temp: Vec<PathBuf> = state
        .report
        .map(|r| {
            r.temporary_files
                .iter()
                .filter(|f| f.protected_reason.is_none())
                .map(|f| f.path.clone())
                .collect()
        })
        .unwrap_or_default();
    let safe_total = safe_junk.iter().map(|(_, s)| *s).sum::<u64>() + safe_temp_bytes;
    let total_reclaimable = safe_total + rb_bytes;

    let render_reclaim_card = |ui: &mut egui::Ui, out: &mut OverviewOut| {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let confirm_id = ui.make_persistent_id("overview_smart_clean_confirm");
            let mut confirming = ui
                .ctx()
                .data_mut(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false));
            let rb_confirm_id = ui.make_persistent_id("overview_empty_rb_confirm");
            let mut rb_confirm = ui
                .ctx()
                .data_mut(|d| d.get_temp::<bool>(rb_confirm_id).unwrap_or(false));

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Reclaimable")
                        .size(13.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format_bytes(total_reclaimable))
                            .size(15.0)
                            .strong()
                            .color(if total_reclaimable > 0 {
                                status_safe()
                            } else {
                                text_muted()
                            }),
                    );
                });
            });

            // Capsule bars for top caches + Recycle Bin
            let mut bars: Vec<(String, u64)> = state
                .report
                .map(|r| {
                    r.junk_items
                        .iter()
                        .filter(|j| j.size_bytes > 0)
                        .take(5)
                        .map(|j| (short_cache_name(&j.name), j.size_bytes))
                        .collect()
                })
                .unwrap_or_default();
            if rb_bytes > 0 || bars.is_empty() {
                bars.push(("Bin".to_string(), rb_bytes.max(1)));
            }
            let max_bar = bars.iter().map(|(_, s)| *s).max().unwrap_or(1).max(1) as f32;
            let bar_pairs: Vec<(&str, f32)> = bars
                .iter()
                .map(|(lbl, sz)| (lbl.as_str(), *sz as f32 / max_bar))
                .collect();
            let peak_lbl = bars
                .iter()
                .max_by_key(|(_, s)| *s)
                .map(|(_, s)| format_bytes(*s))
                .unwrap_or_default();
            capsule_bar_chart(ui, &bar_pairs, &peak_lbl, 66.0);

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if safe_total > 0 {
                    if confirming {
                        if row_btn(ui, "Confirm", BtnStyle::Safe, !state.action_busy).clicked() {
                            confirming = false;
                            spawn_smart_clean(
                                safe_junk.clone(),
                                safe_temp.clone(),
                                state.action_tx.clone(),
                                ui.ctx().clone(),
                            );
                            out.on_action_started = Some(
                                "Running Smart Clean on safe caches & temp files...".to_string(),
                            );
                        }
                        if row_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                            confirming = false;
                        }
                    } else if row_btn(ui, "Clean Safe", BtnStyle::Safe, !state.action_busy)
                        .clicked()
                    {
                        confirming = true;
                    }
                }
                if rb_bytes > 0 || rb_items > 0 {
                    if row_btn(ui, "Open Bin", BtnStyle::Secondary, true).clicked() {
                        open_recycle_bin();
                    }
                    if rb_confirm {
                        if row_btn(ui, "Confirm Empty", BtnStyle::Danger, !state.action_busy)
                            .clicked()
                        {
                            rb_confirm = false;
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    rb_cache_id,
                                    (Option::<std::time::Instant>::None, 0u64, 0u64),
                                )
                            });
                            spawn_empty_recycle_bin(state.action_tx.clone(), ui.ctx().clone());
                            out.on_action_started = Some("Emptying Recycle Bin...".to_string());
                        }
                        if row_btn(ui, "No", BtnStyle::Ghost, true).clicked() {
                            rb_confirm = false;
                        }
                    } else if row_btn(ui, "Empty", BtnStyle::Danger, !state.action_busy).clicked()
                    {
                        rb_confirm = true;
                    }
                }
            });

            ui.ctx().data_mut(|d| d.insert_temp(confirm_id, confirming));
            ui.ctx()
                .data_mut(|d| d.insert_temp(rb_confirm_id, rb_confirm));
        });
    };

    if avail_w >= 860.0 {
        ui.columns(3, |cols| {
            if donut_kpi_card(
                &mut cols[0],
                "GPU",
                "GPU & CPU Compute",
                &gpu_or_cpu_val,
                &cpu_gpu_detail,
                gpu_or_cpu_ratio,
                compute_ring_col,
            )
            .clicked()
            {
                out.on_open_perf = true;
            }
            if donut_kpi_card(
                &mut cols[1],
                "MEM",
                "Memory & VRAM",
                &ram_val,
                &vram_str,
                ram_ratio,
                mem_ring_col,
            )
            .clicked()
            {
                out.on_open_ram = true;
            }
            render_reclaim_card(&mut cols[2], &mut out);
        });
    } else if avail_w >= 540.0 {
        ui.columns(2, |cols| {
            if donut_kpi_card(
                &mut cols[0],
                "GPU",
                "GPU & CPU Compute",
                &gpu_or_cpu_val,
                &cpu_gpu_detail,
                gpu_or_cpu_ratio,
                compute_ring_col,
            )
            .clicked()
            {
                out.on_open_perf = true;
            }
            if donut_kpi_card(
                &mut cols[1],
                "MEM",
                "Memory & VRAM",
                &ram_val,
                &vram_str,
                ram_ratio,
                mem_ring_col,
            )
            .clicked()
            {
                out.on_open_ram = true;
            }
        });
        ui.add_space(8.0);
        render_reclaim_card(ui, &mut out);
    } else {
        if donut_kpi_card(
            ui,
            "GPU",
            "GPU & CPU Compute",
            &gpu_or_cpu_val,
            &cpu_gpu_detail,
            gpu_or_cpu_ratio,
            compute_ring_col,
        )
        .clicked()
        {
            out.on_open_perf = true;
        }
        ui.add_space(6.0);
        if donut_kpi_card(
            ui,
            "MEM",
            "Memory & VRAM",
            &ram_val,
            &vram_str,
            ram_ratio,
            mem_ring_col,
        )
        .clicked()
        {
            out.on_open_ram = true;
        }
        ui.add_space(6.0);
        render_reclaim_card(ui, &mut out);
    }

    ui.add_space(8.0);

    // --- ROW 3: Bento Top Folders Table Card ---
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Top Folders")
                    .size(15.0)
                    .strong()
                    .color(text_primary()),
            );
            if let Some(rep) = state.report {
                ui.label(
                    RichText::new(format!("· Scope: {}", rep.scanned_drive))
                        .size(12.0)
                        .color(text_muted()),
                );
                if let Some(prev) = state.prev_snapshot {
                    let delta = (rep.total_scanned_bytes as i128) - (prev.total_scanned_bytes as i128);
                    let sign = if delta >= 0 { "+" } else { "-" };
                    let abs = delta.unsigned_abs() as u64;
                    ui.label(
                        RichText::new(format!(
                            "· {sign}{} since {}",
                            format_bytes(abs),
                            prev.saved_at.format("%m-%d %H:%M")
                        ))
                        .size(11.5)
                        .color(if delta > 0 { status_warn() } else { status_safe() }),
                    );
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                focus_bar_toggle(ui);
                if toolbar_btn(
                    ui,
                    "Scan Folder",
                    BtnStyle::Accent,
                    !state.scanning && !state.action_busy,
                )
                .clicked()
                {
                    out.on_submit_folder_input = true;
                }
                ui.add(
                    egui::TextEdit::singleline(state.folder_input)
                        .hint_text(r"Paste folder path, e.g. C:\Users\Name\Downloads")
                        .desired_width((ui.available_width() - 220.0).clamp(110.0, 240.0)),
                );
            });
        });

        let Some(report) = state.report else {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Click Scan Drive above or paste any folder path to inspect top space consumers.")
                    .size(12.0)
                    .color(text_muted()),
            );
            return;
        };

        ui.add_space(6.0);
        if !state.drill_stack.is_empty() {
            let mut go_root = false;
            let mut go_back = false;
            let mut jump_idx: Option<usize> = None;
            let current_drill = state.drill_stack.last().map(|(p, _)| p.clone());
            ui.horizontal_wrapped(|ui| {
                if row_btn(ui, "<- Back", BtnStyle::Secondary, true)
                    .on_hover_text("Return to the previous folder")
                    .clicked()
                {
                    go_back = true;
                }
                if state.drill_stack.len() > 1 && row_btn(ui, "Root", BtnStyle::Ghost, true).clicked() {
                    go_root = true;
                }
                if let Some(ref cur) = current_drill
                    && row_btn(ui, "Scan this folder", BtnStyle::Accent, !state.action_busy)
                        .on_hover_text(format!("Run a live scan scoped to {}", cur.display()))
                        .clicked()
                {
                    out.on_scan_folder = Some(cur.clone());
                }
                if ui.link("Root").clicked() {
                    go_root = true;
                }
                let total = state.drill_stack.len();
                for (idx, (path, _)) in state.drill_stack.iter().enumerate() {
                    ui.weak("›");
                    let seg = path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    if idx + 1 == total {
                        ui.label(RichText::new(seg).size(11.5).strong().color(accent()));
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
                state.drill_stack.clear();
            } else if let Some(idx) = jump_idx {
                state.drill_stack.truncate(idx + 1);
            } else if go_back {
                state.drill_stack.pop();
            }
            ui.add_space(6.0);
        }

        let (active_folders, max_folder): (&[FolderSize], u64) =
            if let Some((_, drilled)) = state.drill_stack.last() {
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

        if ui.available_width() < 680.0 {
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
                        ui.menu_button("Actions", |ui| {
                            if ui
                                .add_enabled(!state.action_busy, egui::Button::new("Scan this folder"))
                                .clicked()
                            {
                                out.on_scan_folder = Some(folder.path.clone());
                                ui.close();
                            }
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
                                    .add_enabled(
                                        !state.action_busy,
                                        egui::Button::new("Review removal"),
                                    )
                                    .clicked()
                            {
                                *state.pending_folder_recycle = Some(folder.path.clone());
                                ui.close();
                            }
                        });
                    });
                    if state.pending_folder_recycle.as_ref() == Some(&folder.path) {
                        ui.horizontal_wrapped(|ui| {
                            if row_btn(
                                ui,
                                "Confirm removal",
                                BtnStyle::Danger,
                                !state.action_busy,
                            )
                            .clicked()
                            {
                                out.on_action_started =
                                    Some(format!("Removing folder {}…", folder.name));
                                spawn_recycle_path(
                                    folder.path.clone(),
                                    true,
                                    state.action_tx.clone(),
                                    ui.ctx().clone(),
                                );
                                *state.pending_folder_recycle = None;
                            }
                            if row_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                                *state.pending_folder_recycle = None;
                            }
                        });
                    }
                    ui.separator();
                });
            }
            if let Some(target) = drill_target {
                out.on_action_started = Some(format!("Inspecting {}…", target.display()));
                spawn_drill_folder(target, state.action_tx.clone(), ui.ctx().clone());
            }
            return;
        }

        let tbl_w = (ui.available_width() - 8.0).max(320.0);
        let tbl_sp = ui.spacing().item_spacing.x;
        let has_deltas = !state.folder_deltas.is_empty() && state.drill_stack.is_empty();
        let delta_w = if has_deltas { 86.0 } else { 0.0 };
        let fixed_pad = 20.0 + tbl_sp * if has_deltas { 5.0 } else { 4.0 };
        let files_w = 72.0;
        let size_w = 84.0;
        let act_w = 248.0;
        let bar_w = (tbl_w * 0.16).clamp(56.0, 145.0);
        let name_w = (tbl_w - files_w - size_w - delta_w - act_w - bar_w - fixed_pad).max(110.0);

        table_header_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                table_cell(ui, name_w, 20.0, false, |ui| {
                    ui.label(
                        RichText::new("Folder (Click to Drill)")
                            .size(11.5)
                            .strong()
                            .color(text_muted()),
                    );
                });
                table_cell(ui, bar_w, 20.0, false, |ui| {
                    ui.label(
                        RichText::new("Share")
                            .size(11.5)
                            .strong()
                            .color(text_muted()),
                    );
                });
                table_cell(ui, files_w, 20.0, true, |ui| {
                    ui.label(
                        RichText::new("Files")
                            .size(11.5)
                            .strong()
                            .color(text_muted()),
                    );
                });
                table_cell(ui, size_w, 20.0, true, |ui| {
                    ui.label(
                        RichText::new("Size")
                            .size(11.5)
                            .strong()
                            .color(text_muted()),
                    );
                });
                if has_deltas {
                    table_cell(ui, delta_w, 20.0, true, |ui| {
                        ui.label(
                            RichText::new("Delta")
                                .size(11.5)
                                .strong()
                                .color(text_muted()),
                        );
                    });
                }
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

        let mut drill_target: Option<PathBuf> = None;
        let focus_on = focus_bar_enabled();
        let hover_id = ui.make_persistent_id("overview_hovered_folder");
        if focus_on {
            let prev_hover = ui
                .ctx()
                .data_mut(|d| d.get_temp::<(String, String, String)>(hover_id));
            if let Some((ref nm, ref sz, ref fp)) = prev_hover {
                focus_bar_hud(ui, Some((nm, sz, fp, true)));
            } else {
                focus_bar_hud(ui, None);
            }
            ui.add_space(6.0);
        }

        let mut next_hover: Option<(String, String, String)> = None;

        ScrollArea::vertical()
            .id_salt("overview_folders_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 38.0, active_folders.len(), |ui, range| {
                let max_chars = ((name_w / 7.2) as usize).max(14);
                for idx in range {
                    let folder = &active_folders[idx];
                    let ratio = folder.size_bytes as f32 / max_folder as f32;
                    let protected = classify_path_safety(&folder.path).protected_reason();
                    let base_fill = if idx % 2 == 0 { row_even() } else { row_odd() };
                    let row_id = ui.make_persistent_id(("overview_focus_row", &folder.path));

                    let (_, row_hovered) = animated_focus_row(ui, row_id, base_fill, false, |ui, t| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 24.0, false, |ui| {
                                if focus_on && t > 0.01 {
                                    ui.add_space(6.0 * t);
                                }
                                let label_col = if focus_on && t > 0.35 {
                                    accent()
                                } else {
                                    text_primary()
                                };
                                let label_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(truncate_middle(&folder.name, max_chars))
                                            .size(12.5)
                                            .strong()
                                            .color(label_col),
                                    )
                                    .sense(Sense::click()),
                                );
                                if label_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if label_resp
                                    .on_hover_text(format!(
                                        "Click to drill into {}",
                                        folder.path.display()
                                    ))
                                    .clicked()
                                {
                                    drill_target = Some(folder.path.clone());
                                }
                                if focus_on && t > 0.05 {
                                    let ls = ui.cursor().min.x + 8.0;
                                    let le = ui.max_rect().right() - 8.0;
                                    if le - ls > 16.0 {
                                        let acc = accent();
                                        let y = ui.max_rect().center().y;
                                        ui.painter().line_segment(
                                            [egui::Pos2::new(ls, y), egui::Pos2::new(le, y)],
                                            Stroke::new(
                                                1.0,
                                                Color32::from_rgba_unmultiplied(
                                                    acc.r(),
                                                    acc.g(),
                                                    acc.b(),
                                                    (90.0 * t).round() as u8,
                                                ),
                                            ),
                                        );
                                    }
                                }
                            });

                            table_cell(ui, bar_w, 24.0, false, |ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(bar_w - 6.0, 6.0),
                                    Sense::hover(),
                                );
                                ui.painter()
                                    .rect_filled(rect, CornerRadius::same(3), bg_elevated());
                                let mut filled = rect;
                                filled.set_width((rect.width() * ratio).max(4.0));
                                ui.painter()
                                    .rect_filled(filled, CornerRadius::same(3), accent());
                            });

                            table_cell(ui, files_w, 24.0, true, |ui| {
                                ui.label(
                                    RichText::new(folder.file_count.to_string())
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });

                            table_cell(ui, size_w, 24.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(folder.size_bytes))
                                        .size(12.0)
                                        .strong()
                                        .monospace()
                                        .color(if focus_on && t > 0.35 {
                                            accent()
                                        } else {
                                            text_primary()
                                        }),
                                );
                            });

                            if has_deltas {
                                table_cell(ui, delta_w, 24.0, true, |ui| {
                                    if let Some(&diff) = state.folder_deltas.get(&folder.path) {
                                        let sign = if diff >= 0 { "+" } else { "-" };
                                        let col = if diff > 0 {
                                            status_warn()
                                        } else {
                                            status_safe()
                                        };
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
                                        ui.label(
                                            RichText::new("—").size(11.0).color(text_dim()),
                                        );
                                    }
                                });
                            }

                            table_cell(ui, act_w, 24.0, true, |ui| {
                                if let Some(reason) = protected {
                                    status_badge(ui, "Protected", text_muted())
                                        .on_hover_text(reason);
                                } else if state.pending_folder_recycle.as_ref()
                                    == Some(&folder.path)
                                {
                                    if row_btn(ui, "No", BtnStyle::Ghost, true).clicked() {
                                        *state.pending_folder_recycle = None;
                                    }
                                    if row_btn(
                                        ui,
                                        "Confirm",
                                        BtnStyle::Danger,
                                        !state.action_busy,
                                    )
                                    .clicked()
                                    {
                                        out.on_action_started = Some(format!(
                                            "Deleting folder {}...",
                                            folder.name
                                        ));
                                        spawn_recycle_path(
                                            folder.path.clone(),
                                            true,
                                            state.action_tx.clone(),
                                            ui.ctx().clone(),
                                        );
                                        *state.pending_folder_recycle = None;
                                    }
                                } else if row_btn(
                                    ui,
                                    "Delete",
                                    BtnStyle::Danger,
                                    !state.action_busy,
                                )
                                .clicked()
                                {
                                    *state.pending_folder_recycle = Some(folder.path.clone());
                                }
                                if row_btn(ui, "Open", BtnStyle::Secondary, true).clicked() {
                                    open_in_explorer(&folder.path);
                                }
                                if row_btn(ui, "Scan", BtnStyle::Accent, !state.action_busy)
                                    .on_hover_text("Run a live scan scoped to this folder")
                                    .clicked()
                                {
                                    out.on_scan_folder = Some(folder.path.clone());
                                }
                                if row_btn(ui, "Drill", BtnStyle::Secondary, true)
                                    .on_hover_text("Browse subfolders inside this directory")
                                    .clicked()
                                {
                                    drill_target = Some(folder.path.clone());
                                }
                            });
                        });
                    });
                    if row_hovered {
                        next_hover = Some((
                            folder.name.clone(),
                            format_bytes(folder.size_bytes),
                            folder.path.display().to_string(),
                        ));
                    }
                    ui.add_space(2.0);
                }
            });
        ui.ctx().data_mut(|d| d.insert_temp(hover_id, next_hover));

        if let Some(target) = drill_target {
            out.on_action_started = Some(format!("Inspecting {}...", target.display()));
            spawn_drill_folder(target, state.action_tx.clone(), ui.ctx().clone());
        }
    });

    out
}

fn short_label(name: &str, max_len: usize) -> String {
    let trimmed = name.trim();
    if trimmed.chars().count() <= max_len {
        trimmed.to_string()
    } else {
        trimmed.chars().take(max_len).collect()
    }
}

fn short_cache_name(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or(name);
    short_label(first, 6)
}
