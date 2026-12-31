use crate::actions::{open_in_explorer, pick_file_dialog, pick_folder_dialog};
use crate::models::format_bytes;
use crate::scanner::{
    advanced::{self, DiskHealthInfo, RecycleBinEntry, StaleArtifact, SystemSpaceItem},
    lan_offload::{self, OffloadServerHandle},
    locksmith::{self, LockingProcess},
    pro_tools::{self, CorpseItem, HygieneItem, HygieneKind},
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

struct RecyclePreview {
    item: RecycleBinEntry,
    pending: Option<Receiver<Option<egui::ColorImage>>>,
    texture: Option<egui::TextureHandle>,
}

pub struct SystemToolsView {
    pub focus_receiver: bool,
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

    disk_health: Vec<DiskHealthInfo>,
    disk_health_loaded: bool,
    disk_health_busy: bool,
    disk_health_rx: Option<Receiver<Vec<DiskHealthInfo>>>,

    recycle_entries: Vec<RecycleBinEntry>,
    recycle_loaded: bool,
    recycle_busy: bool,
    recycle_filter: String,
    recycle_page: usize,
    recycle_preview: Option<RecyclePreview>,
    recycle_status: Option<String>,
    recycle_rx: Option<Receiver<Result<Vec<RecycleBinEntry>, String>>>,
    restore_rx: Option<Receiver<(String, Result<(), String>)>>,

    corpse_items: Vec<CorpseItem>,
    corpse_busy: bool,
    corpse_status: Option<String>,
    pending_corpse_recycle: Option<PathBuf>,
    corpse_rx: Option<Receiver<Vec<CorpseItem>>>,

    lzx_input: String,
    lzx_busy: bool,
    lzx_status: Option<String>,
    lzx_rx: Option<Receiver<Result<String, String>>>,
    lzx_pick_rx: Option<Receiver<Option<PathBuf>>>,

    hygiene_input: String,
    hygiene_busy: bool,
    hygiene_items: Vec<HygieneItem>,
    hygiene_filter: Option<HygieneKind>,
    hygiene_status: Option<String>,
    hygiene_rx: Option<Receiver<Vec<HygieneItem>>>,
    hygiene_pick_rx: Option<Receiver<Option<PathBuf>>>,

    docker_wsl_rx: Option<Receiver<Result<String, String>>>,

    offload_server: Option<OffloadServerHandle>,
    offload_status: Option<String>,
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
            disk_health: Vec::new(),
            disk_health_loaded: false,
            disk_health_busy: false,
            disk_health_rx: None,
            recycle_entries: Vec::new(),
            recycle_loaded: false,
            recycle_busy: false,
            recycle_filter: String::new(),
            recycle_page: 0,
            recycle_preview: None,
            recycle_status: None,
            recycle_rx: None,
            restore_rx: None,
            corpse_items: Vec::new(),
            corpse_busy: false,
            corpse_status: None,
            pending_corpse_recycle: None,
            corpse_rx: None,
            lzx_input: String::new(),
            lzx_busy: false,
            lzx_status: None,
            lzx_rx: None,
            lzx_pick_rx: None,
            hygiene_input: String::new(),
            hygiene_busy: false,
            hygiene_items: Vec::new(),
            hygiene_filter: None,
            hygiene_status: None,
            hygiene_rx: None,
            hygiene_pick_rx: None,
            docker_wsl_rx: None,
            focus_receiver: false,
            offload_server: None,
            offload_status: None,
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
        if let Some(ref rx) = self.disk_health_rx
            && let Ok(list) = rx.try_recv()
        {
            self.disk_health_rx = None;
            self.disk_health_busy = false;
            self.disk_health_loaded = true;
            self.disk_health = list;
        }
        if let Some(ref rx) = self.recycle_rx
            && let Ok(res) = rx.try_recv()
        {
            self.recycle_rx = None;
            self.recycle_busy = false;
            self.recycle_loaded = true;
            match res {
                Ok(list) => {
                    self.recycle_status = Some(format!("Loaded {} item(s) from Recycle Bin.", list.len()));
                    self.recycle_entries = list;
                }
                Err(e) => self.recycle_status = Some(e),
            }
        }
        if let Some(ref rx) = self.restore_rx
            && let Ok((restored_id, res)) = rx.try_recv()
        {
            self.restore_rx = None;
            self.recycle_busy = false;
            match res {
                Ok(()) => {
                    self.recycle_entries.retain(|e| e.id != restored_id);
                    self.recycle_status = Some("Restored item back to its original folder.".to_string());
                }
                Err(e) => self.recycle_status = Some(e),
            }
        }
        if let Some(ref rx) = self.corpse_rx
            && let Ok(list) = rx.try_recv()
        {
            self.corpse_rx = None;
            self.corpse_busy = false;
            let total: u64 = list.iter().map(|c| c.size_bytes).sum();
            self.corpse_status = Some(format!(
                "Found {} orphaned app folder(s) ({}). Review carefully before recycling.",
                list.len(),
                format_bytes(total)
            ));
            self.corpse_items = list;
        }
        if let Some(ref rx) = self.lzx_pick_rx
            && let Ok(picked) = rx.try_recv()
        {
            self.lzx_pick_rx = None;
            if let Some(p) = picked {
                self.lzx_input = p.display().to_string();
            }
        }
        if let Some(ref rx) = self.lzx_rx
            && let Ok(res) = rx.try_recv()
        {
            self.lzx_rx = None;
            self.lzx_busy = false;
            self.lzx_status = Some(match res {
                Ok(msg) | Err(msg) => msg,
            });
        }
        if let Some(ref rx) = self.hygiene_pick_rx
            && let Ok(picked) = rx.try_recv()
        {
            self.hygiene_pick_rx = None;
            if let Some(p) = picked {
                self.hygiene_input = p.display().to_string();
            }
        }
        if let Some(ref rx) = self.hygiene_rx
            && let Ok(list) = rx.try_recv()
        {
            self.hygiene_rx = None;
            self.hygiene_busy = false;
            self.hygiene_status = Some(format!("Found {} hygiene item(s).", list.len()));
            self.hygiene_items = list;
        }
        if let Some(ref rx) = self.docker_wsl_rx
            && let Ok(res) = rx.try_recv()
        {
            self.docker_wsl_rx = None;
            self.vhdx_busy = false;
            self.vhdx_status = Some(match res {
                Ok(msg) | Err(msg) => msg,
            });
            self.start_vhdx_scan(ctx);
        }
    }

    fn start_disk_health_scan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.disk_health_rx = Some(rx);
        self.disk_health_busy = true;
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(advanced::query_disk_health());
            ctx_c.request_repaint();
        });
    }

    fn start_recycle_scan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.recycle_rx = Some(rx);
        self.recycle_busy = true;
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(advanced::list_recycle_bin());
            ctx_c.request_repaint();
        });
    }

    fn render_recycle_bin(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.strong("Recycle Bin");
                let label = if self.recycle_busy { "Working…" } else if self.recycle_loaded { "Refresh" } else { "Load items" };
                if ui.add_enabled(!self.recycle_busy, egui::Button::new(label)).clicked() {
                    self.start_recycle_scan(ctx);
                }
                if ui.button("Open in Explorer").clicked() {
                    crate::actions::open_recycle_bin();
                }
            });
            if let Some(status) = &self.recycle_status {
                ui.label(status);
            }
            if !self.recycle_loaded {
                ui.weak("Preview and restore files still in the Windows Recycle Bin.");
                return;
            }
            if ui.add(egui::TextEdit::singleline(&mut self.recycle_filter)
                .hint_text("Find recycled files")
                .desired_width(ui.available_width().min(260.0))).changed()
            {
                self.recycle_page = 0;
            }
            let query = self.recycle_filter.trim().to_lowercase();
            let matches: Vec<_> = self.recycle_entries.iter().filter(|item| {
                query.is_empty() || item.name.to_lowercase().contains(&query)
                    || item.original_parent.to_string_lossy().to_lowercase().contains(&query)
            }).collect();
            let pages = matches.len().div_ceil(15).max(1);
            self.recycle_page = self.recycle_page.min(pages - 1);
            if matches.is_empty() {
                ui.weak("No matching items in the Recycle Bin.");
            }
            if pages > 1 {
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(self.recycle_page > 0, egui::Button::new("Previous")).clicked() {
                        self.recycle_page -= 1;
                    }
                    ui.label(format!("Page {} of {pages}", self.recycle_page + 1));
                    if ui.add_enabled(self.recycle_page + 1 < pages, egui::Button::new("Next")).clicked() {
                        self.recycle_page += 1;
                    }
                });
            }
            for item in matches.into_iter().skip(self.recycle_page * 15).take(15) {
                ui.push_id(&item.id, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(&item.name).clicked() {
                            let (tx, rx) = mpsc::channel();
                            let path = PathBuf::from(&item.raw.id);
                            let ctx = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(super::preview::load_shell_thumbnail(&path, 420, 240));
                                ctx.request_repaint();
                            });
                            self.recycle_preview = Some(RecyclePreview { item: item.clone(), pending: Some(rx), texture: None });
                        }
                        ui.weak(&item.deleted_label);
                    });
                });
            }
        });

        if let Some(preview) = &mut self.recycle_preview {
            if let Some(receiver) = &preview.pending {
                match receiver.try_recv() {
                    Ok(image) => {
                        preview.texture = image.map(|image| ctx.load_texture("recycle_thumbnail", image, egui::TextureOptions::LINEAR));
                        preview.pending = None;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => preview.pending = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            let dialog = egui::Modal::new(egui::Id::unique("recycle_preview")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 40.0).clamp(160.0, 440.0));
                ui.heading(&preview.item.name);
                ui.label(format!("Original location: {}", preview.item.raw.original_path().display()));
                ui.weak(format!("Deleted {}", preview.item.deleted_label));
                if let Some(texture) = &preview.texture {
                    let size = texture.size_vec2();
                    let scale = 1.0_f32.min(ui.available_width() / size.x).min(ctx.content_rect().height() * 0.32 / size.y);
                    ui.image((texture.id(), size * scale));
                } else if preview.pending.is_some() {
                    ui.spinner();
                } else {
                    ui.weak("Preview unavailable for this item.");
                }
                ui.horizontal_wrapped(|ui| (
                    ui.button("Close").clicked(),
                    ui.add_enabled(!self.recycle_busy, egui::Button::new("Restore to original location")).clicked(),
                )).inner
            });
            let (close, restore) = dialog.inner;
            if restore {
                let id = preview.item.id.clone();
                let raw = preview.item.raw.clone();
                let (tx, rx) = mpsc::channel();
                self.restore_rx = Some(rx);
                self.recycle_busy = true;
                let ctx = ctx.clone();
                thread::spawn(move || {
                    let _ = tx.send((id, advanced::restore_recycle_item(raw)));
                    ctx.request_repaint();
                });
            }
            if close || restore || dialog.should_close() {
                self.recycle_preview = None;
            }
        }
    }

    pub fn render(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);

        if !self.vhdx_loaded && self.vhdx_rx.is_none() {
            self.start_vhdx_scan(&ctx);
        }
        if !self.disk_health_loaded && self.disk_health_rx.is_none() {
            self.start_disk_health_scan(&ctx);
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

                self.render_recycle_bin(ui, &ctx);
                ui.add_space(10.0);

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
                            if ui
                                .add_enabled(!self.vhdx_busy, egui::Button::new("WSL fstrim").small())
                                .on_hover_text("Run `fstrim -av` inside default WSL distro before compacting .vhdx")
                                .clicked()
                            {
                                let (tx, rx) = mpsc::channel();
                                self.docker_wsl_rx = Some(rx);
                                self.vhdx_busy = true;
                                self.vhdx_status = Some("Running fstrim inside WSL2...".to_string());
                                let ctx_c = ctx.clone();
                                thread::spawn(move || {
                                    let _ = tx.send(pro_tools::run_wsl_fstrim());
                                    ctx_c.request_repaint();
                                });
                            }
                            if ui
                                .add_enabled(!self.vhdx_busy, egui::Button::new("Docker Prune").small())
                                .on_hover_text("Run `docker system prune -f` to reclaim unused images & containers")
                                .clicked()
                            {
                                let (tx, rx) = mpsc::channel();
                                self.docker_wsl_rx = Some(rx);
                                self.vhdx_busy = true;
                                self.vhdx_status = Some("Pruning unused Docker images & build cache...".to_string());
                                let ctx_c = ctx.clone();
                                thread::spawn(move || {
                                    let _ = tx.send(pro_tools::run_docker_prune());
                                    ctx_c.request_repaint();
                                });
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

                ui.add_space(10.0);

                // Section 5: SSD / NVMe Health (S.M.A.R.T.)
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Physical Disk & NVMe Health (S.M.A.R.T.)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                        let lbl = if self.disk_health_busy { "Checking..." } else { "Refresh Health" };
                        if ui.add_enabled(!self.disk_health_busy, egui::Button::new(lbl).small()).clicked() {
                            self.start_disk_health_scan(&ctx);
                        }
                    });
                    ui.label(
                        RichText::new("Live storage health, wear level, temperature, and error counters from Windows Storage Reliability.")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    if self.disk_health.is_empty() {
                        ui.label(
                            RichText::new(if self.disk_health_busy {
                                "Querying physical drives..."
                            } else {
                                "No physical disk counters returned."
                            })
                            .size(11.5)
                            .color(text_dim()),
                        );
                    } else {
                        for d in &self.disk_health {
                            let h_col = if d.health_status.eq_ignore_ascii_case("Healthy") {
                                status_safe()
                            } else if d.health_status.eq_ignore_ascii_case("Warning") {
                                status_warn()
                            } else {
                                status_crit()
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&d.friendly_name).strong().color(text_primary()));
                                ui.label(RichText::new(format!("[{}]", d.health_status)).size(11.5).strong().color(h_col));
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} · {}",
                                        d.media_type,
                                        d.bus_type,
                                        format_bytes(d.size_bytes)
                                    ))
                                    .size(11.5)
                                    .color(text_muted()),
                                );
                                if let Some(t) = d.temperature_c {
                                    let t_col = if t >= 65 { status_crit() } else if t >= 52 { status_warn() } else { status_safe() };
                                    ui.label(RichText::new(format!("{t}°C")).monospace().size(11.5).color(t_col));
                                }
                                if let Some(w) = d.wear_percent {
                                    ui.label(RichText::new(format!("Wear {w}%")).monospace().size(11.5).color(text_muted()));
                                }
                                if let Some(hrs) = d.power_on_hours {
                                    ui.label(RichText::new(format!("{hrs}h on")).monospace().size(11.0).color(text_dim()));
                                }
                                if d.read_errors > 0 || d.write_errors > 0 {
                                    ui.label(
                                        RichText::new(format!("Err R:{} W:{}", d.read_errors, d.write_errors))
                                            .size(11.0)
                                            .color(status_crit()),
                                    );
                                }
                            });
                        }
                    }
                });

                ui.add_space(10.0);

                // Section 7: CorpseFinder (Uninstalled App Leftovers)
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("CorpseFinder (Uninstalled App Leftovers)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                        let lbl = if self.corpse_busy { "Scanning..." } else { "Scan Leftovers" };
                        if ui.add_enabled(!self.corpse_busy, egui::Button::new(lbl).small()).clicked() {
                            let (tx, rx) = mpsc::channel();
                            self.corpse_rx = Some(rx);
                            self.corpse_busy = true;
                            self.pending_corpse_recycle = None;
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pro_tools::scan_corpse_folders(5 * 1024 * 1024));
                                ctx_c.request_repaint();
                            });
                        }
                    });
                    ui.label(
                        RichText::new("Compares LocalAppData & Roaming folders against installed Windows programs to detect orphaned leftovers.")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    if let Some(ref s) = self.corpse_status {
                        ui.label(RichText::new(s).size(11.5).color(status_safe()));
                    }
                    let mut rec_corpse: Option<PathBuf> = None;
                    for item in self.corpse_items.clone() {
                        ui.push_id(&item.path, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&item.name).strong().color(text_primary()));
                                ui.label(RichText::new(item.root_label).size(11.0).color(status_warn()));
                                ui.label(RichText::new(format!("{} · {} files", format_bytes(item.size_bytes), item.file_count)).monospace().size(11.5).color(text_muted()));
                                if self.pending_corpse_recycle.as_ref() == Some(&item.path) {
                                    if ui.small_button("Confirm Recycle").clicked() {
                                        if trash::delete(&item.path).is_ok() {
                                            rec_corpse = Some(item.path.clone());
                                        }
                                        self.pending_corpse_recycle = None;
                                    }
                                    if ui.small_button("Cancel").clicked() {
                                        self.pending_corpse_recycle = None;
                                    }
                                } else if ui.small_button("Recycle").clicked() {
                                    self.pending_corpse_recycle = Some(item.path.clone());
                                }
                                if ui.small_button("Open").clicked() {
                                    open_in_explorer(&item.path);
                                }
                            });
                        });
                    }
                    if let Some(rp) = rec_corpse {
                        self.corpse_items.retain(|i| i.path != rp);
                    }
                });

                ui.add_space(10.0);

                // Section 8: NTFS LZX Transparent Compression
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("NTFS LZX Folder Compression (Zero-Loss)")
                            .size(13.5)
                            .strong()
                            .color(text_primary()),
                    );
                    ui.label(
                        RichText::new("Transparently compress rarely-modified game or asset folders with Windows LZX (saves 20-50% space without unpacking).")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.lzx_input)
                                .hint_text("Select folder to LZX-compress...")
                                .desired_width((ui.available_width() - 260.0).max(160.0)),
                        );
                        if ui.small_button("Browse...").clicked() {
                            let (tx, rx) = mpsc::channel();
                            self.lzx_pick_rx = Some(rx);
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pick_folder_dialog());
                                ctx_c.request_repaint();
                            });
                        }
                        if ui.add_enabled(!self.lzx_busy && !self.lzx_input.trim().is_empty(), egui::Button::new("Compress LZX").small()).clicked() {
                            let target = PathBuf::from(self.lzx_input.trim());
                            let (tx, rx) = mpsc::channel();
                            self.lzx_rx = Some(rx);
                            self.lzx_busy = true;
                            self.lzx_status = Some(format!("Compressing {} (LZX)...", target.display()));
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pro_tools::compress_folder_lzx(&target, false));
                                ctx_c.request_repaint();
                            });
                        }
                        if ui.add_enabled(!self.lzx_busy && !self.lzx_input.trim().is_empty(), egui::Button::new("Uncompress").small()).clicked() {
                            let target = PathBuf::from(self.lzx_input.trim());
                            let (tx, rx) = mpsc::channel();
                            self.lzx_rx = Some(rx);
                            self.lzx_busy = true;
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pro_tools::compress_folder_lzx(&target, true));
                                ctx_c.request_repaint();
                            });
                        }
                    });
                    if let Some(ref s) = self.lzx_status {
                        ui.label(RichText::new(s).size(11.5).color(status_safe()));
                    }
                });

                ui.add_space(10.0);

                // Section 9: Folder Hygiene Scanner
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Hygiene Scanner (Empty Folders, 0-Byte Files, Corrupt Media & Dead Links)")
                            .size(13.5)
                            .strong()
                            .color(text_primary()),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.hygiene_input)
                                .hint_text("Folder to scan for hygiene issues...")
                                .desired_width((ui.available_width() - 210.0).max(160.0)),
                        );
                        if ui.small_button("Browse...").clicked() {
                            let (tx, rx) = mpsc::channel();
                            self.hygiene_pick_rx = Some(rx);
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pick_folder_dialog());
                                ctx_c.request_repaint();
                            });
                        }
                        let btn_lbl = if self.hygiene_busy { "Scanning..." } else { "Scan Hygiene" };
                        if ui.add_enabled(!self.hygiene_busy && !self.hygiene_input.trim().is_empty(), egui::Button::new(btn_lbl).small()).clicked() {
                            let target = PathBuf::from(self.hygiene_input.trim());
                            let (tx, rx) = mpsc::channel();
                            self.hygiene_rx = Some(rx);
                            self.hygiene_busy = true;
                            let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let _ = tx.send(pro_tools::scan_hygiene(&target, 200));
                                ctx_c.request_repaint();
                            });
                        }
                    });
                    if !self.hygiene_items.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.hygiene_filter, None, "All");
                            for k in [HygieneKind::EmptyDir, HygieneKind::ZeroByteFile, HygieneKind::CorruptMedia, HygieneKind::DeadLink] {
                                ui.selectable_value(&mut self.hygiene_filter, Some(k), k.label());
                            }
                        });
                    }
                    if let Some(ref s) = self.hygiene_status {
                        ui.label(RichText::new(s).size(11.5).color(status_safe()));
                    }
                    let mut remove_hyg: Option<PathBuf> = None;
                    for item in self
                        .hygiene_items
                        .iter()
                        .filter(|i| self.hygiene_filter.is_none() || self.hygiene_filter == Some(i.kind))
                        .take(40)
                        .cloned()
                    {
                        ui.push_id(&item.path, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(item.kind.label()).size(11.0).color(status_warn()));
                                ui.label(RichText::new(&item.name).strong().color(text_primary()));
                                if item.size_bytes > 0 {
                                    ui.label(RichText::new(format_bytes(item.size_bytes)).monospace().size(11.0).color(text_muted()));
                                }
                                if ui.small_button("Recycle").clicked() && trash::delete(&item.path).is_ok() {
                                    remove_hyg = Some(item.path.clone());
                                }
                                if ui.small_button("Open").clicked() {
                                    open_in_explorer(&item.path);
                                }
                            });
                        });
                    }
                    if let Some(rp) = remove_hyg {
                        self.hygiene_items.retain(|i| i.path != rp);
                    }
                });

                ui.add_space(10.0);

                if std::mem::take(&mut self.focus_receiver) {
                    ui.scroll_to_cursor(Some(egui::Align::Min));
                }
                // Section 10: Wi-Fi LAN Offload Receiver (Android -> PC)
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Wi-Fi LAN Offload Receiver (Android -> PC)")
                                .size(13.5)
                                .strong()
                                .color(text_primary()),
                        );
                        if self.offload_server.is_some() {
                            if ui.small_button("Stop Receiver").clicked() {
                                if let Some(srv) = self.offload_server.take() {
                                    srv.stop();
                                }
                                self.offload_status = Some("LAN receiver stopped.".to_string());
                            }
                        } else if ui.small_button("Start Receiver").clicked() {
                            match lan_offload::start_offload_server() {
                                Ok(srv) => {
                                    self.offload_status = Some("Listening for Android DiskManagement uploads on LAN.".to_string());
                                    self.offload_server = Some(srv);
                                }
                                Err(e) => self.offload_status = Some(e),
                            }
                        }
                        if ui.small_button("Open Offload Folder").clicked() {
                            let dir = self
                                .offload_server
                                .as_ref()
                                .map(|s| s.offload_dir.clone())
                                .unwrap_or_else(lan_offload::default_offload_dir);
                            open_in_explorer(&dir);
                        }
                    });
                    ui.label(
                        RichText::new("Transfer heavy phone photos/videos directly to this PC over local Wi-Fi with automatic SHA-256 verification.")
                            .size(11.5)
                            .color(text_muted()),
                    );
                    if let Some(ref srv) = self.offload_server {
                        let url = srv.url();
                        ui.collapsing("Pair by QR code", |ui| {
                            use qrcodegen::{QrCode,QrCodeEcc};
                            if let Ok(qr) = QrCode::encode_text(&format!("DM1 {} {}", url, srv.pin), QrCodeEcc::Medium) {
                                let step = (ui.available_width().min(216.) / (qr.size()+8) as f32).floor().max(1.);
                                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(step * (qr.size()+8) as f32),egui::Sense::hover());
                                ui.painter().rect_filled(rect,0.,egui::Color32::WHITE);
                                for y in 0..qr.size() {
                                    for x in 0..qr.size() {
                                        if qr.get_module(x,y) {
                                            ui.painter().rect_filled(egui::Rect::from_min_size(rect.min+egui::vec2((x+4) as f32,(y+4) as f32)*step,egui::Vec2::splat(step)),0.,egui::Color32::BLACK);
                                        }
                                    }
                                }
                            }
                        });
                        ui.label("Trusted LAN only. Anyone with this PIN can receive the offered file once. Restart after 10 failed PIN attempts.");
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Offer file to phone…").clicked()
                                && let Some(path) = pick_file_dialog() {
                                match std::fs::File::open(&path) {
                                    Ok(file) if path.is_file() => {
                                        *srv.offer.lock().unwrap() = Some((path.file_name().unwrap().to_string_lossy().into_owned(),file));
                                    }
                                    _ => self.offload_status = Some("Could not open file".into()),
                                }
                            }
                            let mut pending = srv.offer.lock().unwrap();
                            if let Some((name,_)) = pending.as_ref() {
                                ui.label(name);
                                if ui.button("Withdraw").clicked() { pending.take(); }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("PC URL:").strong().color(text_primary()));
                            ui.label(RichText::new(&url).monospace().color(status_safe()));
                            if ui.small_button("Copy URL").clicked() {
                                ui.ctx().copy_text(url);
                            }
                            ui.label(RichText::new("Pairing PIN:").strong().color(text_primary()));
                            ui.label(RichText::new(&srv.pin).monospace().size(13.0).color(status_warn()));
                            if ui.small_button("Copy PIN").clicked() {
                                ui.ctx().copy_text(srv.pin.clone());
                            }
                        });
                        let rec = srv.received_snapshot();
                        if !rec.is_empty() {
                            ui.strong(format!("Recent transfers · {} files · {}", rec.len(), format_bytes(rec.iter().map(|f| f.bytes).sum())));
                        }
                        for rf in rec.iter().take(10) {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(&rf.received_at).size(11.0).monospace().color(text_dim()));
                                ui.label(RichText::new(&rf.name).strong().color(text_primary()));
                                ui.label(RichText::new(format_bytes(rf.bytes)).monospace().size(11.5).color(status_safe()));
                                ui.label(RichText::new(format!("sha:{}..", &rf.sha256[..rf.sha256.len().min(8)])).monospace().size(10.5).color(text_dim()));
                                if ui.small_button("Show").clicked() {
                                    open_in_explorer(&rf.path);
                                }
                            });
                        }
                    } else if let Some(ref s) = self.offload_status {
                        ui.label(RichText::new(s).size(11.5).color(text_muted()));
                    }
                });
            });
    }
}
