use crate::actions::{open_in_explorer, pick_file_dialog, pick_folder_dialog};
use crate::models::format_bytes;
use crate::scanner::{
    advanced::{self, StaleArtifact, SystemSpaceItem},
    locksmith::{self, LockingProcess},
    ram::terminate_process_safe,
    wsl::{self, VhdxDisk},
};
use crate::ui::theme::{
    card_frame, section_header, status_crit, status_safe, status_warn, text_dim, text_muted,
    text_primary,
};
use egui::RichText;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

pub struct SystemToolsView {
    lock_input: String,
    locks: Vec<LockingProcess>,
    lock_status: Option<String>,
    lock_busy: bool,
    lock_started: Option<std::time::Instant>,
    pending_end_pid: Option<u32>,
    lock_rx: Option<Receiver<Result<Vec<LockingProcess>, String>>>,
    pick_rx: Option<Receiver<Option<PathBuf>>>,

    vhdx_disks: Vec<VhdxDisk>,
    vhdx_loaded: bool,
    vhdx_busy: bool,
    vhdx_started: Option<std::time::Instant>,
    vhdx_status: Option<String>,
    pending_compact: Option<PathBuf>,
    vhdx_rx: Option<Receiver<Vec<VhdxDisk>>>,
    compact_rx: Option<Receiver<(PathBuf, Result<(u64, u64), String>)>>,

    stale_days: u64,
    stale_busy: bool,
    stale_artifacts: Vec<StaleArtifact>,
    stale_status: Option<String>,
    pending_recycle_artifact: Option<PathBuf>,
    stale_rx: Option<Receiver<Vec<StaleArtifact>>>,

    sys_space: Vec<SystemSpaceItem>,
    sys_space_loaded: bool,
}

impl Default for SystemToolsView {
    fn default() -> Self {
        Self {
            lock_input: String::new(),
            locks: Vec::new(),
            lock_status: None,
            lock_busy: false,
            lock_started: None,
            pending_end_pid: None,
            lock_rx: None,
            pick_rx: None,
            vhdx_disks: Vec::new(),
            vhdx_loaded: false,
            vhdx_busy: false,
            vhdx_started: None,
            vhdx_status: None,
            pending_compact: None,
            vhdx_rx: None,
            compact_rx: None,
            stale_days: 30,
            stale_busy: false,
            stale_artifacts: Vec::new(),
            stale_status: None,
            pending_recycle_artifact: None,
            stale_rx: None,
            sys_space: Vec::new(),
            sys_space_loaded: false,
        }
    }
}

impl SystemToolsView {
    pub fn is_busy(&self) -> bool {
        self.vhdx_busy || !self.vhdx_loaded
    }

    fn start_lock_check(&mut self, ctx: &egui::Context) {
        let trimmed = self.lock_input.trim();
        if trimmed.is_empty() {
            self.lock_status = Some("Enter or browse a file/folder path first.".to_string());
            return;
        }
        let target = PathBuf::from(trimmed);
        let (tx, rx) = mpsc::channel();
        self.lock_rx = Some(rx);
        self.lock_busy = true;
        self.lock_started = Some(std::time::Instant::now());
        self.pending_end_pid = None;
        self.lock_status = Some(format!("Checking locks on {}...", target.display()));
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(locksmith::find_locking_processes(&target));
            ctx.request_repaint();
        });
    }

    fn start_vhdx_scan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.vhdx_rx = Some(rx);
        self.vhdx_busy = true;
        self.vhdx_started = Some(std::time::Instant::now());
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(wsl::scan_wsl_vhdx());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.pick_rx {
            if let Ok(picked) = rx.try_recv() {
                self.pick_rx = None;
                if let Some(p) = picked {
                    self.lock_input = p.display().to_string();
                    self.start_lock_check(ctx);
                }
            }
        }
        if let Some(rx) = &self.lock_rx {
            if let Ok(res) = rx.try_recv() {
                self.lock_rx = None;
                self.lock_busy = false;
                match res {
                    Ok(list) => {
                        self.lock_status = Some(if list.is_empty() {
                            "No active Windows Restart Manager locks detected on this path."
                                .to_string()
                        } else {
                            format!("Found {} locking process(es).", list.len())
                        });
                        self.locks = list;
                    }
                    Err(e) => {
                        self.locks.clear();
                        self.lock_status = Some(e);
                    }
                }
            }
        }
        if let Some(rx) = &self.vhdx_rx {
            if let Ok(disks) = rx.try_recv() {
                self.vhdx_rx = None;
                self.vhdx_busy = false;
                self.vhdx_loaded = true;
                self.vhdx_disks = disks;
            }
        }
        if let Some(rx) = &self.compact_rx {
            if let Ok((_path, res)) = rx.try_recv() {
                self.compact_rx = None;
                self.vhdx_busy = false;
                match res {
                    Ok((before, after)) => {
                        let saved = before.saturating_sub(after);
                        self.vhdx_status = Some(format!(
                            "Compacted VHDX: {} -> {} (reclaimed {}).",
                            format_bytes(before),
                            format_bytes(after),
                            format_bytes(saved)
                        ));
                    }
                    Err(e) => self.vhdx_status = Some(e),
                }
                self.start_vhdx_scan(ctx);
            }
        }
        if let Some(ref rx) = self.stale_rx
            && let Ok(list) = rx.try_recv()
        {
            self.stale_rx = None;
            self.stale_busy = false;
            let total: u64 = list.iter().map(|a| a.size_bytes).sum();
            self.stale_status = Some(format!(
                "Found {} stale dev folders ({})",
                list.len(),
                format_bytes(total)
            ));
            self.stale_artifacts = list;
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);

        if !self.vhdx_loaded && self.vhdx_rx.is_none() {
            self.start_vhdx_scan(&ctx);
        }

        egui::ScrollArea::vertical()
            .id_salt("system_tools_scroll")
            .show(ui, |ui| {
                section_header(
                    ui,
                    "Locksmith & Virtual Disks",
                    Some("Unlock files in use & compact WSL2 / Docker virtual disks"),
                );
                ui.add_space(8.0);

                // Section 1: File Locksmith
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("File Locksmith (Win32 Restart Manager)")
                            .size(13.5)
                            .strong()
                            .color(text_primary()),
                    );
                    ui.label(
                        RichText::new(
                            "Inspect which running apps or services are locking a file or folder before deleting/moving it.",
                        )
                        .size(11.5)
                        .color(text_muted()),
                    );
                    ui.add_space(6.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.lock_input)
                                .hint_text(r"Path to locked file or folder, e.g. C:\Users\...\app.log")
                                .desired_width((ui.available_width() - 290.0).clamp(180.0, 440.0)),
                        );
                        if ui
                            .add_enabled(self.pick_rx.is_none(), egui::Button::new("Browse File"))
                            .clicked()
                        {
                            let (tx, rx) = mpsc::channel();
                            self.pick_rx = Some(rx);
                            let ctx_p = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pick_file_dialog());
                                ctx_p.request_repaint();
                            });
                        }
                        if ui
                            .add_enabled(self.pick_rx.is_none(), egui::Button::new("Browse Folder"))
                            .clicked()
                        {
                            let (tx, rx) = mpsc::channel();
                            self.pick_rx = Some(rx);
                            let ctx_p = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pick_folder_dialog());
                                ctx_p.request_repaint();
                            });
                        }
                        if ui
                            .add_enabled(!self.lock_busy, egui::Button::new("Check Locks"))
                            .clicked()
                        {
                            self.start_lock_check(&ctx);
                        }
                    });

                    if self.lock_busy {
                        ui.add_space(6.0);
                        let started = *self.lock_started.get_or_insert_with(std::time::Instant::now);
                        let pct = crate::ui::theme::estimated_loading_pct(started, 700.0);
                        crate::ui::theme::loading_bar(
                            ui,
                            pct,
                            "Checking File Locks",
                            self.lock_status.as_deref(),
                        );
                        ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    } else if let Some(ref s) = self.lock_status {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(s).size(11.5).color(if self.locks.is_empty() {
                                status_safe()
                            } else {
                                status_warn()
                            }),
                        );
                    }

                    if !self.locks.is_empty() {
                        ui.add_space(6.0);
                        for proc_info in self.locks.clone() {
                            ui.push_id(proc_info.pid, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&proc_info.name).strong().color(text_primary()));
                                    ui.label(
                                        RichText::new(format!("#{}", proc_info.pid))
                                            .size(11.5)
                                            .monospace()
                                            .color(text_dim()),
                                    );
                                    if !proc_info.service_name.is_empty() {
                                        ui.label(
                                            RichText::new(format!("service: {}", proc_info.service_name))
                                                .size(11.0)
                                                .color(text_muted()),
                                        );
                                    }
                                    if let Some(ref reason) = proc_info.protected_reason {
                                        ui.label(
                                            RichText::new("Protected").size(11.0).color(text_dim()),
                                        )
                                        .on_hover_text(reason);
                                    } else if self.pending_end_pid == Some(proc_info.pid) {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new("Confirm End")
                                                        .size(11.5)
                                                        .color(status_crit()),
                                                )
                                                .small(),
                                            )
                                            .clicked()
                                        {
                                            self.pending_end_pid = None;
                                            match terminate_process_safe(proc_info.pid, &proc_info.name) {
                                                Ok(()) => {
                                                    self.lock_status = Some(format!(
                                                        "Ended {} (#{}). Re-checking locks...",
                                                        proc_info.name, proc_info.pid
                                                    ));
                                                    self.start_lock_check(&ctx);
                                                }
                                                Err(e) => {
                                                    self.lock_status = Some(e);
                                                }
                                            }
                                        }
                                        if ui.small_button("Cancel").clicked() {
                                            self.pending_end_pid = None;
                                        }
                                    } else if ui
                                        .small_button("End Process")
                                        .on_hover_text("Terminate this process to release the file lock")
                                        .clicked()
                                    {
                                        self.pending_end_pid = Some(proc_info.pid);
                                    }
                                });
                            });
                        }
                    }
                });

                ui.add_space(10.0);

                // Section 2: WSL2 & Docker VHDX Compactor
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("WSL2 & Docker Virtual Disks (.vhdx)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!self.vhdx_busy, egui::Button::new("Rescan").small())
                                .clicked()
                            {
                                self.start_vhdx_scan(&ctx);
                            }
                        });
                    });
                    ui.label(
                        RichText::new(
                            "WSL2 and Docker Desktop virtual disks keep allocated space even after deleting files inside Linux. Compacting shuts down WSL and shrinks unused blocks via diskpart.",
                        )
                        .size(11.5)
                        .color(text_muted()),
                    );

                    if self.vhdx_busy {
                        ui.add_space(6.0);
                        let started = *self.vhdx_started.get_or_insert_with(std::time::Instant::now);
                        let (title, expected) = if self.compact_rx.is_some() {
                            ("Compacting Virtual Disk", 4500.0)
                        } else {
                            ("Scanning Virtual Disks", 900.0)
                        };
                        let pct = crate::ui::theme::estimated_loading_pct(started, expected);
                        crate::ui::theme::loading_bar(ui, pct, title, self.vhdx_status.as_deref());
                        ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    }
                    if let Some(ref msg) = self.vhdx_status {
                        ui.add_space(4.0);
                        ui.label(RichText::new(msg).size(11.5).color(status_safe()));
                    }

                    ui.add_space(6.0);
                    if self.vhdx_disks.is_empty() && self.vhdx_loaded {
                        ui.label(
                            RichText::new("No WSL2 or Docker .vhdx virtual disks found in standard locations.")
                                .size(11.5)
                                .color(text_dim()),
                        );
                    } else {
                        for disk in self.vhdx_disks.clone() {
                            ui.push_id(&disk.path, |ui| {
                                ui.separator();
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&disk.label).strong().color(text_primary()));
                                    ui.label(
                                        RichText::new(format_bytes(disk.size_bytes))
                                            .strong()
                                            .monospace()
                                            .color(status_warn()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if self.pending_compact.as_ref() == Some(&disk.path) {
                                                if ui.small_button("Cancel").clicked() {
                                                    self.pending_compact = None;
                                                }
                                                if ui
                                                    .add_enabled(
                                                        !self.vhdx_busy,
                                                        egui::Button::new(
                                                            RichText::new("Confirm Compact")
                                                                .size(11.5)
                                                                .color(status_crit()),
                                                        )
                                                        .small(),
                                                    )
                                                    .clicked()
                                                {
                                                    self.pending_compact = None;
                                                    let path = disk.path.clone();
                                                    let (tx, rx) = mpsc::channel();
                                                    self.compact_rx = Some(rx);
                                                    self.vhdx_busy = true;
                                                    self.vhdx_started = Some(std::time::Instant::now());
                                                    self.vhdx_status = Some(
                                                        "Shutting down WSL and running elevated diskpart compact..."
                                                            .to_string(),
                                                    );
                                                    let ctx_c = ctx.clone();
                                                    thread::spawn(move || {
                                                        let res = wsl::compact_vhdx_elevated(&path);
                                                        let _ = tx.send((path, res));
                                                        ctx_c.request_repaint();
                                                    });
                                                }
                                            } else if ui
                                                .add_enabled(
                                                    !self.vhdx_busy,
                                                    egui::Button::new("Compact (Admin)").small(),
                                                )
                                                .on_hover_text(
                                                    "Runs `wsl --shutdown` then elevated `diskpart COMPACT VDISK`",
                                                )
                                                .clicked()
                                            {
                                                self.pending_compact = Some(disk.path.clone());
                                            }

                                            if ui.small_button("Copy Cmd").clicked() {
                                                ui.ctx().copy_text(wsl::compact_command_text(&disk.path));
                                                self.vhdx_status = Some(
                                                    "Copied PowerShell/diskpart compact commands to clipboard."
                                                        .to_string(),
                                                );
                                            }
                                            if ui.small_button("Open").clicked() {
                                                open_in_explorer(&disk.path);
                                            }
                                        },
                                    );
                                });
                                ui.label(
                                    RichText::new(disk.path.display().to_string())
                                        .size(11.0)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });
                        }
                    }
                });

                ui.add_space(10.0);

                // Section 3: Stale Dev Project Artifacts
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Stale Dev Project Artifacts (node_modules, target, .venv, UE Intermediate)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                    });
                    ui.label(
                        RichText::new("Find heavy build/dependency folders in inactive projects that can be rebuilt cleanly anytime.")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Inactive:").size(11.5).color(text_dim()));
                        for d in [14u64, 30, 60, 90] {
                            ui.selectable_value(&mut self.stale_days, d, format!("{d}d+"));
                        }
                        let btn_lbl = if self.stale_busy { "Scanning Workspace..." } else { "Scan User Profile" };
                        if ui.add_enabled(!self.stale_busy, egui::Button::new(btn_lbl).small()).clicked() {
                            let mut roots = Vec::new();
                            if let Some(up) = std::env::var_os("USERPROFILE") {
                                roots.push(PathBuf::from(up));
                            }
                            let ai_root = PathBuf::from(r"C:\AI");
                            if ai_root.exists() {
                                roots.push(ai_root);
                            }
                            let min_days = self.stale_days;
                            let (tx, rx) = mpsc::channel();
                            self.stale_rx = Some(rx);
                            self.stale_busy = true;
                            self.pending_recycle_artifact = None;
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(advanced::scan_stale_dev_artifacts(&roots, min_days));
                                ctx_c.request_repaint();
                            });
                        }
                    });
                    if let Some(ref s) = self.stale_status {
                        ui.label(RichText::new(s).size(11.5).color(status_safe()));
                    }
                    let mut removed_path: Option<PathBuf> = None;
                    for art in self.stale_artifacts.clone() {
                        ui.push_id(&art.path, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&art.project).strong().color(text_primary()));
                                ui.label(RichText::new(art.kind).size(11.0).color(status_warn()));
                                ui.label(RichText::new(format!("{} · {}d old", format_bytes(art.size_bytes), art.days_stale)).monospace().size(11.5).color(text_muted()));
                                if self.pending_recycle_artifact.as_ref() == Some(&art.path) {
                                    if ui.small_button("Confirm Recycle").clicked() {
                                        if trash::delete(&art.path).is_ok() {
                                            removed_path = Some(art.path.clone());
                                            self.stale_status = Some(format!("Moved {} to Recycle Bin.", art.path.display()));
                                        }
                                        self.pending_recycle_artifact = None;
                                    }
                                    if ui.small_button("Cancel").clicked() {
                                        self.pending_recycle_artifact = None;
                                    }
                                } else if ui.small_button("Recycle").clicked() {
                                    self.pending_recycle_artifact = Some(art.path.clone());
                                }
                                if ui.small_button("Open").clicked() {
                                    open_in_explorer(&art.path);
                                }
                            });
                            ui.label(RichText::new(art.path.display().to_string()).size(10.5).monospace().color(text_dim()));
                        });
                    }
                    if let Some(rp) = removed_path {
                        self.stale_artifacts.retain(|a| a.path != rp);
                    }
                });

                ui.add_space(10.0);

                // Section 4: Hidden System Space Breakdown
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Hidden Windows System Space (C:\\)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                        if ui.small_button(if self.sys_space_loaded { "Refresh" } else { "Inspect C:\\" }).clicked() {
                            self.sys_space = advanced::inspect_hidden_system_space("C");
                            self.sys_space_loaded = true;
                        }
                    });
                    ui.label(
                        RichText::new("Explains missing disk space used by hiberfil.sys, pagefile.sys, WinSxS, and Shadow Copies.")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    for item in &self.sys_space {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(item.name).strong().color(text_primary()));
                            match item.bytes {
                                Some(b) => {
                                    ui.label(RichText::new(format_bytes(b)).monospace().color(status_safe()));
                                }
                                None => {
                                    ui.label(RichText::new("Requires Admin / N/A").size(11.0).color(status_warn()));
                                }
                            }
                            ui.label(RichText::new(item.note).size(11.0).color(text_dim()))
                                .on_hover_text(item.path.display().to_string());
                        });
                    }
                });
            });
    }
}
