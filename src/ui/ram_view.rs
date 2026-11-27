use crate::actions::{
    open_in_explorer, spawn_end_process, spawn_focus_reclaim, spawn_ram_refresh, spawn_trim_ram,
};
use crate::models::{format_bytes, RamSnapshot, ScanMessage};
use crate::ui::theme::{
    card_frame, status_dot, table_cell, table_header_frame, truncate_middle, accent, bg_elevated,
    row_even, row_odd, status_crit, status_safe, status_warn, text_dim, text_muted, text_primary,
};
use egui::{CornerRadius, Margin, RichText, ScrollArea, Sense, Vec2};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RamSort {
    WorkingSet,
    Private,
    Name,
}

pub struct RamViewState {
    pub filter: String,
    pub group_by_app: bool,
    pub auto_refresh: bool,
    pub sort_by: RamSort,
    pub sort_desc: bool,
    pub pending_kill: Option<u32>,
    pub confirm_focus_mode: bool,
    pub last_refresh: Instant,
}

impl Default for RamViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            group_by_app: true,
            auto_refresh: true,
            sort_by: RamSort::WorkingSet,
            sort_desc: true,
            pending_kill: None,
            confirm_focus_mode: false,
            last_refresh: Instant::now(),
        }
    }
}

fn is_focus_reclaim_candidate(name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(
        n.as_str(),
        "steam.exe"
            | "steamwebhelper.exe"
            | "epicgameslauncher.exe"
            | "epicwebhelper.exe"
            | "riotclientservices.exe"
            | "riotclientux.exe"
            | "discord.exe"
            | "spotify.exe"
            | "whatsapp.root.exe"
            | "whatsapp.exe"
            | "teams.exe"
            | "ms-teams.exe"
            | "robloxplayerbeta.exe"
            | "onedrive.exe"
            | "copilotapp.exe"
    )
}

struct DisplayRow {
    name: String,
    pid_label: String,
    pid_for_kill: Option<u32>,
    proc_count: usize,
    exe_path: String,
    working_set_bytes: u64,
    private_bytes: u64,
    protected_reason: Option<String>,
}

pub fn render_ram_view(
    ui: &mut egui::Ui,
    snapshot: &RamSnapshot,
    state: &mut RamViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    if state.auto_refresh && state.last_refresh.elapsed().as_secs_f32() >= 2.0 {
        state.last_refresh = Instant::now();
        spawn_ram_refresh(action_tx.clone(), ui.ctx().clone());
    }

    let s = &snapshot.summary;
    let phys_ratio = if s.total_phys_bytes > 0 {
        (s.used_phys_bytes as f64 / s.total_phys_bytes as f64) as f32
    } else {
        0.0
    };
    let page_ratio = if s.total_page_bytes > 0 {
        (s.used_page_bytes as f64 / s.total_page_bytes as f64) as f32
    } else {
        0.0
    };

    let phys_color = if phys_ratio >= 0.85 {
        status_crit()
    } else if phys_ratio >= 0.70 {
        status_warn()
    } else {
        accent()
    };

    // RAM Summary Strip (2 responsive columns)
    ui.columns(2, |cols| {
        card_frame().show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Physical Memory (RAM)")
                        .size(13.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", s.memory_load_pct))
                            .size(13.0)
                            .strong()
                            .monospace()
                            .color(phys_color),
                    );
                });
            });
            ui.add_space(4.0);
            let bar_w = ui.available_width().max(60.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 5.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(2), bg_elevated());
            let mut filled = rect;
            filled.set_width((rect.width() * phys_ratio).max(2.0));
            ui.painter().rect_filled(filled, CornerRadius::same(2), phys_color);
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Used {}  ·  Free {}  ·  Total {}",
                    format_bytes(s.used_phys_bytes),
                    format_bytes(s.avail_phys_bytes),
                    format_bytes(s.total_phys_bytes)
                ))
                .size(11.5)
                .monospace()
                .color(text_muted()),
            );
        });

        card_frame().show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Commit / Pagefile")
                        .size(13.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.0}%", page_ratio * 100.0))
                            .size(13.0)
                            .strong()
                            .monospace()
                            .color(text_muted()),
                    );
                });
            });
            ui.add_space(4.0);
            let bar_w = ui.available_width().max(60.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 5.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(2), bg_elevated());
            let mut filled = rect;
            filled.set_width((rect.width() * page_ratio).max(2.0));
            ui.painter()
                .rect_filled(filled, CornerRadius::same(2), status_safe());
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Committed {}  ·  Total {}  ·  {} processes",
                    format_bytes(s.used_page_bytes),
                    format_bytes(s.total_page_bytes),
                    snapshot.processes.len()
                ))
                .size(11.5)
                .monospace()
                .color(text_muted()),
            );
        });
    });

    ui.add_space(8.0);

    // Toolbar
    let focus_targets: Vec<(u32, String, u64)> = snapshot
        .processes
        .iter()
        .filter(|p| p.protected_reason.is_none() && is_focus_reclaim_candidate(&p.name))
        .map(|p| (p.pid, p.name.clone(), p.working_set_bytes))
        .collect();
    let focus_bytes: u64 = focus_targets.iter().map(|t| t.2).sum();

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter process or path...")
                .desired_width(190.0),
        );
        ui.checkbox(&mut state.group_by_app, "Group by App");
        ui.checkbox(&mut state.auto_refresh, "Auto-refresh (2s)");

        if ui
            .add_enabled(!action_busy, egui::Button::new("Trim RAM"))
            .on_hover_text("Reclaim idle working-set memory from background user processes")
            .clicked()
        {
            *on_action_started = Some("Trimming idle working-set memory...".to_string());
            spawn_trim_ram(action_tx.clone(), ui.ctx().clone());
        }

        if !focus_targets.is_empty() {
            if !state.confirm_focus_mode {
                if ui
                    .add_enabled(
                        !action_busy,
                        egui::Button::new(
                            RichText::new(format!(
                                "Focus Mode (-{})",
                                format_bytes(focus_bytes)
                            ))
                            .color(status_warn()),
                        ),
                    )
                    .on_hover_text(
                        "Close non-critical background apps (Steam, Discord, Spotify, Riot, WhatsApp, etc.) to reclaim RAM.",
                    )
                    .clicked()
                {
                    state.confirm_focus_mode = true;
                }
            } else {
                if ui
                    .add_enabled(
                        !action_busy,
                        egui::Button::new(
                            RichText::new(format!("Confirm Close ({} procs)", focus_targets.len()))
                                .color(status_crit()),
                        ),
                    )
                    .clicked()
                {
                    let targets: Vec<(u32, String)> =
                        focus_targets.into_iter().map(|(pid, n, _)| (pid, n)).collect();
                    *on_action_started = Some("Focus Mode: closing background apps...".to_string());
                    spawn_focus_reclaim(targets, action_tx.clone(), ui.ctx().clone());
                    state.confirm_focus_mode = false;
                }
                if ui.button("Cancel").clicked() {
                    state.confirm_focus_mode = false;
                }
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                state.last_refresh = Instant::now();
                spawn_ram_refresh(action_tx.clone(), ui.ctx().clone());
            }
            for (kind, label) in [
                (RamSort::Name, "Name"),
                (RamSort::Private, "Private"),
                (RamSort::WorkingSet, "RAM"),
            ] {
                if ui.selectable_label(state.sort_by == kind, label).clicked() {
                    if state.sort_by == kind {
                        state.sort_desc = !state.sort_desc;
                    } else {
                        state.sort_by = kind;
                        state.sort_desc = kind != RamSort::Name;
                    }
                }
            }
        });
    });

    ui.add_space(6.0);

    // Build filtered rows (grouped or individual)
    let query = state.filter.to_lowercase();
    let mut rows: Vec<DisplayRow> = if state.group_by_app {
        let mut grouped: HashMap<String, DisplayRow> = HashMap::new();
        for p in &snapshot.processes {
            if !query.is_empty()
                && !p.name.to_lowercase().contains(&query)
                && !p.exe_path.to_lowercase().contains(&query)
            {
                continue;
            }
            let key = p.name.to_lowercase();
            grouped
                .entry(key)
                .and_modify(|g| {
                    g.proc_count += 1;
                    g.working_set_bytes = g.working_set_bytes.saturating_add(p.working_set_bytes);
                    g.private_bytes = g.private_bytes.saturating_add(p.private_bytes);
                    g.pid_for_kill = None;
                    g.pid_label = format!("{} procs", g.proc_count);
                    if g.protected_reason.is_none() {
                        g.protected_reason = p.protected_reason.clone();
                    }
                })
                .or_insert_with(|| DisplayRow {
                    name: p.name.clone(),
                    pid_label: format!("PID {}", p.pid),
                    pid_for_kill: Some(p.pid),
                    proc_count: 1,
                    exe_path: p.exe_path.clone(),
                    working_set_bytes: p.working_set_bytes,
                    private_bytes: p.private_bytes,
                    protected_reason: p.protected_reason.clone(),
                });
        }
        grouped.into_values().collect()
    } else {
        snapshot
            .processes
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_lowercase().contains(&query)
                    || p.exe_path.to_lowercase().contains(&query)
            })
            .map(|p| DisplayRow {
                name: p.name.clone(),
                pid_label: p.pid.to_string(),
                pid_for_kill: Some(p.pid),
                proc_count: 1,
                exe_path: p.exe_path.clone(),
                working_set_bytes: p.working_set_bytes,
                private_bytes: p.private_bytes,
                protected_reason: p.protected_reason.clone(),
            })
            .collect()
    };

    rows.sort_by(|a, b| {
        let ord = match state.sort_by {
            RamSort::WorkingSet => a.working_set_bytes.cmp(&b.working_set_bytes),
            RamSort::Private => a.private_bytes.cmp(&b.private_bytes),
            RamSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        if state.sort_desc { ord.reverse() } else { ord }
    });

    let avail_w = (ui.available_width() - 14.0).max(320.0);
    let spacing = ui.spacing().item_spacing.x;
    let fixed_pad = 16.0 + spacing * 5.0;
    let name_w = (avail_w * 0.24).clamp(140.0, 230.0);
    let pid_w = 78.0;
    let priv_w = 88.0;
    let ws_w = 88.0;
    let act_w = 140.0;
    let path_w = (avail_w - name_w - pid_w - priv_w - ws_w - act_w - fixed_pad).max(100.0);

    table_header_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            table_cell(ui, name_w, 16.0, false, |ui| {
                ui.label(RichText::new("Process").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, pid_w, 16.0, false, |ui| {
                ui.label(RichText::new("PID / Count").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, path_w, 16.0, false, |ui| {
                ui.label(RichText::new("Executable").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, priv_w, 16.0, true, |ui| {
                ui.label(RichText::new("Private").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, ws_w, 16.0, true, |ui| {
                ui.label(RichText::new("RAM (WS)").size(11.5).strong().color(text_muted()));
            });
            table_cell(ui, act_w, 16.0, true, |ui| {
                ui.label(RichText::new("Actions").size(11.5).strong().color(text_muted()));
            });
        });
    });

    ScrollArea::vertical()
        .id_salt("ram_table_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, 28.0, rows.len(), |ui, range| {
            let max_name_chars = ((name_w / 7.2) as usize).max(16);
            let max_path_chars = ((path_w / 6.8) as usize).max(14);

            for row_i in range {
                let row = &rows[row_i];
                let dot_color = if row.working_set_bytes >= 1024 * 1024 * 1024 {
                    status_crit()
                } else if row.working_set_bytes >= 300 * 1024 * 1024 {
                    status_warn()
                } else {
                    status_safe()
                };

                egui::Frame::new()
                    .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            table_cell(ui, name_w, 20.0, false, |ui| {
                                status_dot(ui, dot_color);
                                ui.label(
                                    RichText::new(truncate_middle(&row.name, max_name_chars))
                                        .size(12.0)
                                        .color(text_primary()),
                                )
                                .on_hover_text(&row.name);
                            });

                            table_cell(ui, pid_w, 20.0, false, |ui| {
                                ui.label(
                                    RichText::new(&row.pid_label)
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });

                            let exe_display = if row.exe_path.is_empty() {
                                "—"
                            } else {
                                &row.exe_path
                            };
                            table_cell(ui, path_w, 20.0, false, |ui| {
                                ui.label(
                                    RichText::new(truncate_middle(exe_display, max_path_chars))
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                )
                                .on_hover_text(exe_display);
                            });

                            table_cell(ui, priv_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(row.private_bytes))
                                        .size(11.5)
                                        .monospace()
                                        .color(text_muted()),
                                );
                            });

                            table_cell(ui, ws_w, 20.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(row.working_set_bytes))
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
                                );
                            });

                            table_cell(ui, act_w, 20.0, true, |ui| {
                                if let Some(ref reason) = row.protected_reason {
                                    ui.add_enabled(
                                        false,
                                        egui::Button::new(
                                            RichText::new("Protected").size(11.0).color(text_dim()),
                                        )
                                        .small(),
                                    )
                                    .on_disabled_hover_text(reason);
                                } else if let Some(pid) = row.pid_for_kill {
                                    if state.pending_kill == Some(pid) {
                                        if ui.small_button("No").clicked() {
                                            state.pending_kill = None;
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
                                                "Ending {} (PID {pid})...",
                                                row.name
                                            ));
                                            spawn_end_process(
                                                pid,
                                                row.name.clone(),
                                                action_tx.clone(),
                                                ui.ctx().clone(),
                                            );
                                            state.pending_kill = None;
                                        }
                                    } else if ui
                                        .add_enabled(
                                            !action_busy,
                                            egui::Button::new(RichText::new("End").size(11.0))
                                                .small(),
                                        )
                                        .clicked()
                                    {
                                        state.pending_kill = Some(pid);
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("Grouped")
                                            .size(10.5)
                                            .color(text_dim()),
                                    )
                                    .on_hover_text("Uncheck 'Group by App' to end an individual PID");
                                }

                                if !row.exe_path.is_empty() {
                                    if ui.small_button("Open").clicked() {
                                        open_in_explorer(Path::new(&row.exe_path));
                                    }
                                }
                            });
                        });
                    });
            }
        });
}
