use crate::actions::{open_in_explorer, spawn_end_process, spawn_flush_dns, spawn_net_refresh};
use crate::models::{NetSnapshot, ScanMessage};
use crate::ui::theme::{
    card_frame, status_dot, table_cell, table_header_frame, truncate_middle, row_even, row_odd,
    status_crit, status_safe, status_warn, text_dim, text_muted, text_primary,
};
use egui::{Margin, RichText, ScrollArea};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::time::Instant;

pub struct NetworkViewState {
    pub filter: String,
    pub established_only: bool,
    pub auto_refresh: bool,
    pub loaded_once: bool,
    pub in_flight: bool,
    pub pending_kill: Option<u32>,
    pub last_refresh: Instant,
}

impl Default for NetworkViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            established_only: false,
            auto_refresh: true,
            loaded_once: false,
            in_flight: false,
            pending_kill: None,
            last_refresh: Instant::now(),
        }
    }
}

pub fn render_network_view(
    ui: &mut egui::Ui,
    snapshot: &NetSnapshot,
    state: &mut NetworkViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    if !state.loaded_once
        || (!state.in_flight
            && state.auto_refresh
            && state.last_refresh.elapsed().as_secs_f32() >= 4.0)
    {
        state.loaded_once = true;
        state.in_flight = true;
        state.last_refresh = Instant::now();
        spawn_net_refresh(action_tx.clone(), ui.ctx().clone());
    }

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, status_safe());
            ui.label(
                RichText::new(format!(
                    "Established: {}  |  Listening Ports: {}  |  Total Sockets: {}",
                    snapshot.established_count,
                    snapshot.listening_count,
                    snapshot.connections.len()
                ))
                .size(12.0)
                .monospace()
                .color(text_primary()),
            );
        });
    });

    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter process, IP, or port...")
                .desired_width(220.0),
        );
        ui.checkbox(&mut state.established_only, "Established only");
        ui.checkbox(&mut state.auto_refresh, "Auto-refresh (4s)");

        if ui.button("Refresh").clicked() && !state.in_flight {
            state.in_flight = true;
            state.last_refresh = Instant::now();
            spawn_net_refresh(action_tx.clone(), ui.ctx().clone());
        }
        if ui
            .add_enabled(!action_busy, egui::Button::new("Flush DNS"))
            .on_hover_text("Clear Windows DNS resolver cache (ipconfig /flushdns)")
            .clicked()
        {
            *on_action_started = Some("Flushing DNS cache...".to_string());
            spawn_flush_dns(action_tx.clone(), ui.ctx().clone());
        }
    });

    ui.add_space(6.0);

    let query = state.filter.to_lowercase();
    let indices: Vec<usize> = snapshot
        .connections
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            if state.established_only && !c.state.eq_ignore_ascii_case("ESTABLISHED") {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            c.process_name.to_lowercase().contains(&query)
                || c.local_addr.to_lowercase().contains(&query)
                || c.remote_addr.to_lowercase().contains(&query)
                || c.state.to_lowercase().contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    super::table_viewport(ui, |ui| {
        let avail_w = (ui.available_width() - 14.0).max(320.0);
        let spacing = ui.spacing().item_spacing.x;
        let fixed_pad = 16.0 + spacing * 5.0;
        let proc_w = (avail_w * 0.21).clamp(120.0, 200.0);
        let proto_w = 50.0;
        let state_w = 96.0;
        let act_w = 124.0;
        let addr_w = ((avail_w - proc_w - proto_w - state_w - act_w - fixed_pad) / 2.0).max(110.0);

        table_header_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                table_cell(ui, proc_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Process").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, proto_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Proto").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, addr_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Local Address").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, addr_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Remote Address").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, state_w, 16.0, false, |ui| {
                    ui.label(RichText::new("State").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, act_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Actions").size(11.5).strong().color(text_muted()));
                });
            });
        });

        ScrollArea::vertical()
            .id_salt("net_table_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 26.0, indices.len(), |ui, range| {
                let max_proc_chars = ((proc_w / 7.2) as usize).max(12);
                let max_addr_chars = ((addr_w / 6.8) as usize).max(14);

                for row_i in range {
                    let c = &snapshot.connections[indices[row_i]];
                    let dot_color = if c.state == "ESTABLISHED" {
                        status_safe()
                    } else if c.state == "LISTENING" {
                        status_warn()
                    } else {
                        text_dim()
                    };

                    egui::Frame::new()
                        .fill(if row_i % 2 == 0 { row_even() } else { row_odd() })
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                table_cell(ui, proc_w, 20.0, false, |ui| {
                                    status_dot(ui, dot_color);
                                    ui.label(
                                        RichText::new(truncate_middle(&c.process_name, max_proc_chars))
                                            .size(12.0)
                                            .color(text_primary()),
                                    )
                                    .on_hover_text(format!("{} (PID {})", c.process_name, c.pid));
                                });

                                table_cell(ui, proto_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(&c.protocol)
                                            .size(11.5)
                                            .monospace()
                                            .color(text_muted()),
                                    );
                                });

                                table_cell(ui, addr_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(truncate_middle(&c.local_addr, max_addr_chars))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_dim()),
                                    )
                                    .on_hover_text(&c.local_addr);
                                });

                                table_cell(ui, addr_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(truncate_middle(&c.remote_addr, max_addr_chars))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_muted()),
                                    )
                                    .on_hover_text(&c.remote_addr);
                                });

                                table_cell(ui, state_w, 20.0, false, |ui| {
                                    ui.label(
                                        RichText::new(&c.state)
                                            .size(11.0)
                                            .monospace()
                                            .color(dot_color),
                                    );
                                });

                                table_cell(ui, act_w, 20.0, true, |ui| {
                                    if let Some(ref reason) = c.protected_reason {
                                        ui.add_enabled(
                                            false,
                                            egui::Button::new(
                                                RichText::new("Protected").size(11.0).color(text_dim()),
                                            )
                                            .small(),
                                        )
                                        .on_disabled_hover_text(reason);
                                    } else if state.pending_kill == Some(c.pid) {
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
                                                "Ending {} (PID {})...",
                                                c.process_name, c.pid
                                            ));
                                            spawn_end_process(
                                                c.pid,
                                                c.process_name.clone(),
                                                action_tx.clone(),
                                                ui.ctx().clone(),
                                            );
                                            state.pending_kill = None;
                                        }
                                    } else if ui
                                        .add_enabled(
                                            !action_busy,
                                            egui::Button::new(RichText::new("End").size(11.0)).small(),
                                        )
                                        .clicked()
                                    {
                                        state.pending_kill = Some(c.pid);
                                    }

                                    if !c.exe_path.is_empty() && ui.small_button("Open").clicked() {
                                        open_in_explorer(Path::new(&c.exe_path));
                                    }
                                });
                            });
                        });
                }
            });
    });
}
