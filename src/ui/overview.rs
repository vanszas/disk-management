use crate::actions::{
    open_in_explorer, open_recycle_bin, query_recycle_bin, spawn_drill_folder,
    spawn_empty_recycle_bin, spawn_recycle_path, spawn_smart_clean,
};
use crate::models::{
    DriveInfo, FolderSize, JunkRisk, ScanMessage, ScanReport, StorageSnapshot, format_bytes,
};
use crate::safety::classify_path_safety;
use crate::scanner::growth::{GrowthTimeframe, GrowthPoint, aggregate_series};
use crate::scanner::snapshot::save_storage_snapshot;
use crate::ui::icons::NavIcon;
use crate::ui::performance_view::OverviewTelemetry;
use crate::ui::theme::{
    BtnStyle, accent, animated_focus_row, area_trend_chart, bg_elevated, bg_surface, border,
    capsule_bar_chart, card_frame, donut_kpi_card, focus_bar_enabled, focus_bar_hud,
    focus_bar_toggle, hero_card_frame, hero_pill_btn, icon_circle, is_light_mode, row_btn,
    row_even, row_odd, status_badge, status_crit, status_safe, status_warn, table_cell,
    table_header_frame, text_dim, text_muted, text_primary, toolbar_btn, truncate_middle,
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
    pub growth_series: &'a [GrowthPoint],
    pub growth_timeframe: &'a mut GrowthTimeframe,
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
    pub on_open_cleanup: bool,
    pub preview: Option<(PathBuf, u64)>,
    pub on_photos: bool,
    pub on_receiver: bool,
    pub on_duplicates: bool,
    pub on_open_growth: bool,
}

pub fn render_overview(
    ui: &mut egui::Ui,
    state: OverviewState<'_>,
    render_types: impl FnOnce(&mut egui::Ui, &str),
) -> OverviewOut {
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

    // --- ROW 1: Bento Hero Storage Card + Area Distribution Curve + Drives Deck ---
    let render_hero = |ui: &mut egui::Ui, min_h: f32, out: &mut OverviewOut| {
        hero_card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);

            let c = super::theme::colors();
            let (hero_fg, hero_muted, hero_track) = (c.foreground, c.muted_foreground, c.elevated);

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
                ui.label(RichText::new("Storage used").size(14.0).strong().color(hero_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(report) = state.report
                        && report.scanned_drive.len() == 3
                        && report.scanned_drive.ends_with(":\\")
                    {
                        let snap_btn = egui::Button::new(
                            RichText::new("+").size(14.0).strong().color(hero_fg),
                        )
                        .fill(if !light {
                            Color32::from_rgb(30, 36, 42)
                        } else {
                            Color32::from_rgb(240, 244, 242)
                        })
                        .stroke(Stroke::new(
                            1.0,
                            if !light {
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

    let selected_used_bytes: Option<u64> = state
        .drives
        .iter()
        .find(|d| state.selected_drive.get(..1) == Some(d.letter.as_str()))
        .map(|d| d.used_bytes)
        .or_else(|| state.report.map(|r| r.total_scanned_bytes));
    let growth_series = state.growth_series;

    let render_trend_card = |ui: &mut egui::Ui, min_h: f32, tf: &mut GrowthTimeframe, out: &mut OverviewOut| {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);
            let chart = aggregate_series(
                growth_series,
                *tf,
                selected_used_bytes,
                chrono::Local::now().date_naive(),
            );
            ui.horizontal(|ui| {
                icon_circle(ui, 22.0, NavIcon::Growth, accent());
                ui.add_space(5.0);
                let title_resp = ui
                    .add(
                        egui::Label::new(
                            RichText::new("Usage Growth")
                                .size(14.0)
                                .strong()
                                .color(text_primary()),
                        )
                        .sense(Sense::click()),
                    )
                    .on_hover_text("Open Growth & Alerts");
                if title_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if title_resp.clicked() {
                    out.on_open_growth = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("overview_growth_tf")
                        .selected_text(tf.label())
                        .width(74.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(tf, GrowthTimeframe::Weekly, GrowthTimeframe::Weekly.label());
                            ui.selectable_value(tf, GrowthTimeframe::Monthly, GrowthTimeframe::Monthly.label());
                            ui.selectable_value(tf, GrowthTimeframe::Yearly, GrowthTimeframe::Yearly.label());
                        });
                });
            });

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if let Some(delta) = chart.delta_bytes {
                    let sign = if delta >= 0 { "+" } else { "-" };
                    let abs = delta.unsigned_abs() as u64;
                    let col = if delta > 0 { status_warn() } else { status_safe() };
                    let delta_pct = chart
                        .points
                        .first()
                        .filter(|p| p.1 > 0)
                        .map(|p| (delta as f64 / p.1 as f64) * 100.0);
                    let badge_txt = match delta_pct {
                        Some(pct) => format!("{sign}{} ({sign}{:.1}%)", format_bytes(abs), pct.abs()),
                        None => format!("{sign}{}", format_bytes(abs)),
                    };
                    status_badge(ui, &badge_txt, col);
                    let period_lbl = match *tf {
                        GrowthTimeframe::Weekly => "7d trend",
                        GrowthTimeframe::Monthly => "30d trend",
                        GrowthTimeframe::Yearly => "12m trend",
                    };
                    ui.label(
                        RichText::new(format!("{period_lbl} · {} pts", chart.snapshot_count))
                            .size(10.5)
                            .color(text_muted()),
                    );
                } else if !chart.points.is_empty() {
                    status_badge(
                        ui,
                        &format!("{} snap", chart.snapshot_count.max(chart.points.len())),
                        accent(),
                    );
                    ui.label(
                        RichText::new("Scan across days for delta")
                            .size(10.5)
                            .color(text_muted()),
                    );
                } else {
                    status_badge(ui, "No history", text_muted());
                }
            });

            ui.add_space(4.0);
            let chart_h = (min_h - 62.0).max(82.0);
            if !chart.points.is_empty() {
                let min_b = chart.points.iter().map(|(_, b, _)| *b).min().unwrap_or(0);
                let max_b = chart.points.iter().map(|(_, b, _)| *b).max().unwrap_or(0);
                let span = max_b.saturating_sub(min_b);
                let pts: Vec<(String, f32, String)> = chart
                    .points
                    .iter()
                    .map(|(lbl, b, callout)| {
                        let norm = if span == 0 {
                            0.55
                        } else {
                            0.20 + 0.75 * ((b.saturating_sub(min_b)) as f32 / span as f32)
                        };
                        (lbl.clone(), norm, callout.clone())
                    })
                    .collect();
                area_trend_chart(
                    ui,
                    ui.make_persistent_id("overview_usage_growth_chart"),
                    &pts,
                    chart_h,
                );
            } else {
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), chart_h),
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        ui.label(
                            RichText::new("Run a scan to capture today's usage baseline")
                                .size(11.5)
                                .color(text_muted()),
                        );
                    },
                );
            }
        });
    };

    let render_drives_card = |ui: &mut egui::Ui, min_h: f32, selected: &mut String| {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_h);
            ui.horizontal(|ui| {
                icon_circle(ui, 22.0, NavIcon::DiskUsage, accent());
                ui.add_space(5.0);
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
                let tile_id = ui.make_persistent_id(("overview_drive_tile", &d.letter));
                let was_hovered = ui.ctx().data(|data| data.get_temp::<bool>(tile_id).unwrap_or(false));
                let hover_t = ui.ctx().animate_bool_with_time(tile_id, was_hovered, 0.14);
                let base_fill = if is_sel {
                    if light {
                        Color32::from_rgb(236, 253, 245)
                    } else {
                        Color32::from_rgb(17, 36, 25)
                    }
                } else {
                    bg_elevated()
                };
                let target_border = accent();
                let base_border = if is_sel { accent() } else { border() };
                let lerp_u8 = |a: u8, b: u8, t: f32| -> u8 {
                    ((a as f32) + ((b as f32) - (a as f32)) * t).round().clamp(0.0, 255.0) as u8
                };
                let stroke_col = Color32::from_rgb(
                    lerp_u8(base_border.r(), target_border.r(), hover_t * 0.65),
                    lerp_u8(base_border.g(), target_border.g(), hover_t * 0.65),
                    lerp_u8(base_border.b(), target_border.b(), hover_t * 0.65),
                );
                let tile = egui::Frame::new()
                    .fill(base_fill)
                    .stroke(Stroke::new(if is_sel || hover_t > 0.25 { 1.25 } else { 1.0 }, stroke_col))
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
                ui.ctx().data_mut(|data| data.insert_temp(tile_id, clicked.hovered()));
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
                    render_trend_card(ui, hero_h, state.growth_timeframe, &mut out);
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
                render_trend_card(&mut cols[0], 172.0, state.growth_timeframe, &mut out);
                render_drives_card(&mut cols[1], 172.0, state.selected_drive);
            });
        } else {
            render_trend_card(ui, 160.0, state.growth_timeframe, &mut out);
            ui.add_space(8.0);
            render_drives_card(ui, 140.0, state.selected_drive);
        }
    }

    ui.add_space(8.0);

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Space recovery").size(17.).strong());
            if state.report.is_some() {
                ui.colored_label(accent(), format!("{} to review", format_bytes(safe_total)));
                out.on_open_cleanup |= ui.button("Review cleanup").clicked();
                out.on_duplicates |= ui.button("Compare duplicates").clicked();
                out.on_photos |= ui.button("Compare photos").clicked();
            } else {
                ui.weak("Scan a drive to see recovery estimates.");
            }
        });
        if let (Some(rep), Some(prev)) = (state.report, state.prev_snapshot)
            && prev.drive.eq_ignore_ascii_case(&rep.scanned_drive)
        {
            let mut growth: Vec<_> = rep.top_folders.iter().filter_map(|folder| {
                let old = prev.folders.iter().find(|old| old.path == folder.path)?;
                let delta = folder.size_bytes.checked_sub(old.size_bytes)?;
                (delta > 0).then_some((delta, &folder.name))
            }).collect();
            growth.sort_unstable_by_key(|item| std::cmp::Reverse(item.0));
            if growth.is_empty() {
                ui.weak("No growth in folders common to both scans.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Since previous scan");
                    for (delta, name) in growth.iter().take(3) {
                        ui.colored_label(status_warn(), format!("{} +{}", truncate_middle(name, 26), format_bytes(*delta)));
                    }
                });
            }
        }
        ui.add_space(8.0);
        if let Some(report) = state.report {
            if let Some(prev) = state.prev_snapshot.filter(|p| p.drive.eq_ignore_ascii_case(&report.scanned_drive)) {
                let elapsed = report.scanned_at.unwrap_or_else(chrono::Local::now) - prev.saved_at;
                let delta = report.total_scanned_bytes as i128 - prev.total_scanned_bytes as i128;
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Scanned size change  {}{}", if delta < 0 { "-" } else { "+" }, format_bytes(delta.unsigned_abs() as u64)));
                    if elapsed.num_hours() >= 24 && delta > 0 && let Some(d) = selected_drive_info.filter(|d| report.scanned_drive.eq_ignore_ascii_case(&format!("{}:\\", d.letter))) {
                        let days = d.free_bytes as f64 * elapsed.num_hours() as f64 / (24. * delta as f64);
                        ui.weak(format!("At this growth rate: ~{days:.0} days of free space"));
                    }
                    out.on_open_growth |= ui.button("Compare scans").clicked();
                });
            }
        }
    });
    ui.add_space(8.0);
    render_types(ui, state.selected_drive);
    if let Some(report) = state.report.filter(|r| !r.heavy_files.is_empty()) {
        ui.add_space(8.);
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let key = ui.scope_id().with("old_files");
            let mut old = ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
            ui.horizontal_wrapped(|ui| {
                ui.strong("Largest files");
                if ui.checkbox(&mut old, "Unmodified for 90+ days").changed() {
                    ui.data_mut(|d| d.insert_temp(key, old));
                }
                out.on_receiver = ui.button("Wi-Fi transfer").clicked();
            });
            let cutoff = chrono::Local::now() - chrono::Duration::days(90);
            let mut shown = 0;
            for file in report.heavy_files.iter().filter(|f| !old || f.modified.is_some_and(|t| t <= cutoff)).take(5) {
                shown += 1;
                ui.horizontal(|ui| {
                    ui.colored_label(accent(), format_bytes(file.size_bytes));
                    if ui.add(egui::Label::new(&file.name).truncate().sense(Sense::click())).on_hover_text(file.path.display().to_string()).clicked() {
                        out.preview = Some((file.path.clone(), file.size_bytes));
                    }
                });
            }
            if shown == 0 { ui.weak("No matches in the heavy file sample."); }
        });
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
                icon_circle(ui, 22.0, NavIcon::Cleanup, status_safe());
                ui.add_space(5.0);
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
            let bar_items: Vec<(&str, f32, String)> = bars
                .iter()
                .map(|(lbl, sz)| {
                    (
                        lbl.as_str(),
                        (*sz as f32 / max_bar).clamp(0.08, 1.0),
                        format!("{} · {}", lbl, format_bytes(*sz)),
                    )
                })
                .collect();
            if capsule_bar_chart(
                ui,
                ui.make_persistent_id("overview_reclaim_bars"),
                &bar_items,
                66.0,
            )
            .is_some()
            {
                out.on_open_cleanup = true;
            }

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
                NavIcon::GpuVram,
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
                NavIcon::Ram,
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
                NavIcon::GpuVram,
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
                NavIcon::Ram,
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
            NavIcon::GpuVram,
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
            NavIcon::Ram,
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
            icon_circle(ui, 22.0, NavIcon::DiskUsage, accent());
            ui.add_space(4.0);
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
        });
        ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(state.folder_input)
                        .hint_text(r"Paste a folder path")
                        .desired_width(ui.available_width().min(240.0)),
                );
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
                focus_bar_toggle(ui);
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

        let has_deltas = !state.folder_deltas.is_empty() && state.drill_stack.is_empty();
        let minimum_table_width = if has_deltas { 780.0 } else { 690.0 };
        if ui.available_width() < minimum_table_width {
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
        let mut key_pop_drill = false;
        let focus_state_id = ui.make_persistent_id("overview_focused_row_state");
        let current_scope = state
            .drill_stack
            .last()
            .map(|(p, _)| p.display().to_string())
            .unwrap_or_else(|| report.scanned_drive.clone());
        let (prev_scope, mut focused_row) = ui.ctx().data_mut(|d| {
            d.get_temp::<(String, Option<usize>)>(focus_state_id)
                .unwrap_or_default()
        });
        if prev_scope != current_scope {
            focused_row = None;
        }
        focused_row = super::usage_view::clamp_focus_index(focused_row, active_folders.len());

        let smart_confirm = ui.ctx().data_mut(|d| {
            d.get_temp::<bool>(ui.make_persistent_id("overview_smart_clean_confirm"))
                .unwrap_or(false)
        });
        let rb_confirm = ui.ctx().data_mut(|d| {
            d.get_temp::<bool>(ui.make_persistent_id("overview_empty_rb_confirm"))
                .unwrap_or(false)
        });
        let modal_or_prompt_active =
            state.pending_folder_recycle.is_some() || smart_confirm || rb_confirm;
        let allow_keys = !ui.ctx().egui_wants_keyboard_input() && !modal_or_prompt_active;
        let mut key_nav_used = false;
        let mut scroll_to_focused = false;
        if allow_keys {
            let (down, up, enter, back, del) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Backspace),
                    i.key_pressed(egui::Key::Delete),
                )
            });
            if down {
                focused_row =
                    super::usage_view::step_focus_index(focused_row, active_folders.len(), 1);
                key_nav_used = true;
                scroll_to_focused = true;
            } else if up {
                focused_row =
                    super::usage_view::step_focus_index(focused_row, active_folders.len(), -1);
                key_nav_used = true;
                scroll_to_focused = true;
            } else if enter {
                if let Some(idx) = focused_row
                    && let Some(folder) = active_folders.get(idx)
                {
                    drill_target = Some(folder.path.clone());
                }
            } else if back {
                if !state.drill_stack.is_empty() {
                    key_pop_drill = true;
                    focused_row = None;
                }
            } else if del
                && !state.action_busy
                && let Some(idx) = focused_row
                && let Some(folder) = active_folders.get(idx)
                && classify_path_safety(&folder.path)
                    .protected_reason()
                    .is_none()
            {
                *state.pending_folder_recycle = Some(folder.path.clone());
            }
        }
        let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.1);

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

        let mut render_rows = |ui: &mut egui::Ui, range: std::ops::Range<usize>| {
                if scroll_to_focused
                    && let Some(index) = focused_row
                    && !range.contains(&index)
                {
                    let offset = index as f32 * (38.0 + ui.spacing().item_spacing.y);
                    let rect = egui::Rect::from_min_size(
                        ui.min_rect().left_top() + Vec2::new(0.0, offset),
                        Vec2::new(10.0, 38.0),
                    );
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                }
                let max_chars = ((name_w / 7.2) as usize).max(14);
                for idx in range {
                    let folder = &active_folders[idx];
                    let ratio = folder.size_bytes as f32 / max_folder as f32;
                    let protected = classify_path_safety(&folder.path).protected_reason();
                    let base_fill = if idx % 2 == 0 { row_even() } else { row_odd() };
                    let row_id = ui.make_persistent_id(("overview_focus_row", &folder.path));

                    let (row_resp, row_hovered) = animated_focus_row(
                        ui,
                        row_id,
                        base_fill,
                        focused_row == Some(idx),
                        |ui, t| {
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
                        if !key_nav_used && (pointer_moved || focused_row.is_none()) {
                            focused_row = Some(idx);
                        }
                        next_hover = Some((
                            folder.name.clone(),
                            format_bytes(folder.size_bytes),
                            folder.path.display().to_string(),
                        ));
                    }
                    if scroll_to_focused && focused_row == Some(idx) {
                        row_resp.scroll_to_me(Some(egui::Align::Center));
                    }
                    ui.add_space(2.0);
                }
        };
        if active_folders.len() > 100 {
            ScrollArea::vertical()
                .id_salt("overview_folders_scroll")
                .min_scrolled_height(320.0)
                .max_height(420.0)
                .show_rows(ui, 38.0, active_folders.len(), render_rows);
        } else {
            render_rows(ui, 0..active_folders.len());
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(hover_id, next_hover);
            d.insert_temp(focus_state_id, (current_scope, focused_row));
        });

        if key_pop_drill {
            state.drill_stack.pop();
        } else if let Some(target) = drill_target {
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
