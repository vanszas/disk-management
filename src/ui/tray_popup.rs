mod drive_cards;

use crate::models::{DriveInfo, ProcessRamInfo, RamSnapshot, format_bytes};
use crate::scanner::drives::list_drives;
use crate::scanner::growth::{GrowthPoint, GrowthTimeframe, aggregate_series, load_series};
use crate::scanner::ollama::{self, OllamaLoadedModel};
use crate::scanner::performance::{Adapter, Process, Sample, Sampler};
use crate::scanner::ram::{capture_ram_snapshot, classify_process_safety, trim_idle_working_sets};
use crate::storage;
use crate::ui::icons::NavIcon;
use crate::ui::theme::{
    AppTheme, BtnStyle, accent, apply_app_theme, area_trend_chart, bg_elevated, bg_surface, border,
    colors, donut_gauge, icon_circle, mini_sparkline, status_badge, status_crit, status_safe,
    status_warn, styled_btn, text_dim, text_muted, text_primary, toolbar_btn,
};
use chrono::{Days, Local};
use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
};

pub const POPUP_WIDTH: f32 = 410.0;
pub const POPUP_HEIGHT: f32 = 704.0;
const IO_HISTORY_CAP: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupDiskFilter {
    Today,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessPeekKind {
    Cpu,
    Ram,
    Vram,
}

impl ProcessPeekKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Ram => "RAM",
            Self::Vram => "VRAM",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PeekProcess {
    pid: u32,
    name: String,
    metric_label: String,
    can_trim: bool,
    protected_reason: Option<String>,
}

type RamTrimResult = (Result<String, String>, Option<RamSnapshot>);

impl PopupDiskFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Year => "Year",
        }
    }

    pub fn growth_timeframe(self) -> Option<GrowthTimeframe> {
        match self {
            Self::Today => None,
            Self::Week => Some(GrowthTimeframe::Weekly),
            Self::Month => Some(GrowthTimeframe::Monthly),
            Self::Year => Some(GrowthTimeframe::Yearly),
        }
    }
}

pub struct TrayPopupApp {
    sample: Sample,
    health: Option<crate::scanner::hardware_health::HealthReport>,
    drive_rx: Option<Receiver<Result<crate::scanner::hardware_health::HealthReport, String>>>,
    drive_error: Option<String>,
    action_error: Option<String>,
    drive_at: Option<Instant>,
    reduced_monitoring: Arc<AtomicBool>,
    sample_rx: Option<Receiver<Sample>>,
    stop: Arc<AtomicBool>,
    drives: Vec<DriveInfo>,
    selected_drive: String,
    loaded_drive: String,
    disk_filter: PopupDiskFilter,
    growth_series: Vec<GrowthPoint>,
    pinned: bool,
    opened_at: Instant,
    ever_focused: bool,
    theme_applied: bool,
    process_peek: Option<ProcessPeekKind>,
    ram_snapshot: RamSnapshot,
    ram_snap_rx: Option<Receiver<RamSnapshot>>,
    ram_snap_at: Option<Instant>,
    ram_trim_rx: Option<Receiver<RamTrimResult>>,
    ram_trim_busy: bool,
    ram_trim_status: Option<(String, bool, Instant)>,
    focus_ai_confirm: bool,
    ollama_models: Vec<OllamaLoadedModel>,
    ollama_poll_rx: Option<Receiver<Option<Vec<OllamaLoadedModel>>>>,
    ollama_last_poll: Option<Instant>,
    ollama_unload_rx: Option<Receiver<Result<String, String>>>,
    ollama_busy: bool,
    ollama_status: Option<(String, bool, Instant)>,
    io_history: VecDeque<(u64, u64)>,
    screenshot_dir: Option<PathBuf>,
    screenshot_step: usize,
    screenshot_frames: u32,
    screenshot_in_flight: Arc<AtomicBool>,
}

impl Drop for TrayPopupApp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl TrayPopupApp {
    pub fn new() -> Self {
        let drives = list_drives();
        let pref_drive = storage::preferences().monitor.drive;
        let selected_drive = drives
            .iter()
            .find(|d| d.letter.eq_ignore_ascii_case(&pref_drive))
            .or_else(|| drives.first())
            .map(|d| d.letter.clone())
            .unwrap_or_else(|| "C".into());
        let growth_series =
            load_series(&PathBuf::from(format!("{selected_drive}:\\")), true).unwrap_or_default();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let reduced_monitoring = Arc::new(AtomicBool::new(false));
        let reduced_bg = Arc::clone(&reduced_monitoring);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut sampler = Sampler::new();
            let _ = tx.send(sampler.collect());
            std::thread::sleep(Duration::from_millis(450));
            while !stop_bg.load(Ordering::Acquire) {
                if tx.send(sampler.collect()).is_err() {
                    break;
                }
                for tick in 0..150 {
                    if stop_bg.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    if !reduced_bg.load(Ordering::Relaxed) && tick >= 14 {
                        break;
                    }
                }
            }
        });

        Self {
            sample: Sample::default(),
            health: None,
            drive_rx: None,
            drive_error: None,
            action_error: None,
            drive_at: None,
            reduced_monitoring,
            sample_rx: Some(rx),
            stop,
            drives,
            loaded_drive: selected_drive.clone(),
            selected_drive,
            disk_filter: PopupDiskFilter::Today,
            growth_series,
            pinned: false,
            opened_at: Instant::now(),
            ever_focused: false,
            theme_applied: false,
            process_peek: None,
            ram_snapshot: RamSnapshot::default(),
            ram_snap_rx: None,
            ram_snap_at: None,
            ram_trim_rx: None,
            ram_trim_busy: false,
            ram_trim_status: None,
            focus_ai_confirm: false,
            ollama_models: Vec::new(),
            ollama_poll_rx: None,
            ollama_last_poll: None,
            ollama_unload_rx: None,
            ollama_busy: false,
            ollama_status: None,
            io_history: VecDeque::with_capacity(IO_HISTORY_CAP),
            screenshot_dir: None,
            screenshot_step: 0,
            screenshot_frames: 0,
            screenshot_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn new_demo(screenshot_dir: Option<PathBuf>) -> Self {
        const GIB: u64 = 1024 * 1024 * 1024;
        const MIB: u64 = 1024 * 1024;
        let today = Local::now().date_naive();
        let d = |ago: u64| today.checked_sub_days(Days::new(ago)).unwrap_or(today);
        let drives = vec![
            DriveInfo {
                root: PathBuf::from("C:\\"),
                letter: "C".into(),
                label: "Local Disk".into(),
                total_bytes: 930 * GIB,
                free_bytes: 318 * GIB,
                used_bytes: 612 * GIB,
            },
            DriveInfo {
                root: PathBuf::from("D:\\"),
                letter: "D".into(),
                label: "Projects".into(),
                total_bytes: 930 * GIB,
                free_bytes: 520 * GIB,
                used_bytes: 410 * GIB,
            },
        ];
        let sample = Sample {
            cpu_name: "AMD Ryzen 7 8700F".into(),
            physical_cores: Some(8),
            logical_cores: 16,
            cpu: Some(34.0),
            ram_used: Some(10 * GIB + 240 * MIB),
            ram_total: Some(16 * GIB),
            disk_read_bps: Some(42 * MIB),
            disk_write_bps: Some(18 * MIB),
            net_rx_bps: Some(3 * MIB + 200 * 1024),
            net_tx_bps: Some(480 * 1024),
            adapters: vec![Adapter {
                id: 1,
                name: "NVIDIA GeForce RTX 5060 Ti".into(),
                dedicated_capacity: Some(16 * GIB),
                shared_capacity: Some(8 * GIB),
                dedicated: Some(2640 * MIB),
                shared: Some(284 * MIB),
                load: Some(22.0),
                temperature_c: Some(52),
                sensors: Default::default(),
                processes: vec![
                    crate::scanner::performance::GpuProcess {
                        pid: 4120,
                        dedicated: Some(2120 * MIB),
                        shared: Some(96 * MIB),
                        load: Some(18.0),
                    },
                    crate::scanner::performance::GpuProcess {
                        pid: 9812,
                        dedicated: Some(340 * MIB),
                        shared: Some(64 * MIB),
                        load: Some(3.0),
                    },
                    crate::scanner::performance::GpuProcess {
                        pid: 1504,
                        dedicated: Some(180 * MIB),
                        shared: Some(48 * MIB),
                        load: Some(1.0),
                    },
                ],
            }],
            processes: vec![
                Process {
                    pid: 4120,
                    name: "ollama.exe".into(),
                    cpu: Some(22.4),
                },
                Process {
                    pid: 6340,
                    name: "Code.exe".into(),
                    cpu: Some(8.6),
                },
                Process {
                    pid: 9812,
                    name: "chrome.exe".into(),
                    cpu: Some(4.3),
                },
                Process {
                    pid: 1504,
                    name: "dwm.exe".into(),
                    cpu: Some(1.1),
                },
            ],
            sampled_at: Some(Local::now()),
            ..Default::default()
        };
        let ram_snapshot = RamSnapshot {
            processes: vec![
                ProcessRamInfo {
                    pid: 9812,
                    name: "chrome.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 2 * GIB + 410 * MIB,
                    private_bytes: 2 * GIB,
                    protected_reason: None,
                },
                ProcessRamInfo {
                    pid: 6340,
                    name: "Code.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: GIB + 620 * MIB,
                    private_bytes: GIB + 300 * MIB,
                    protected_reason: None,
                },
                ProcessRamInfo {
                    pid: 1504,
                    name: "dwm.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 420 * MIB,
                    private_bytes: 260 * MIB,
                    protected_reason: Some("Critical Windows OS / Shell Process".into()),
                },
            ],
            ..Default::default()
        };
        let ollama_models = vec![OllamaLoadedModel {
            name: "qwen2.5:14b".into(),
            size_vram: 2120 * MIB,
            size_total: 9 * GIB,
        }];
        let growth_series = vec![
            GrowthPoint {
                date: d(30),
                used_bytes: 578 * GIB,
                free_bytes: Some(352 * GIB),
            },
            GrowthPoint {
                date: d(24),
                used_bytes: 583 * GIB,
                free_bytes: Some(347 * GIB),
            },
            GrowthPoint {
                date: d(18),
                used_bytes: 590 * GIB,
                free_bytes: Some(340 * GIB),
            },
            GrowthPoint {
                date: d(12),
                used_bytes: 586 * GIB,
                free_bytes: Some(344 * GIB),
            },
            GrowthPoint {
                date: d(6),
                used_bytes: 599 * GIB,
                free_bytes: Some(331 * GIB),
            },
            GrowthPoint {
                date: d(3),
                used_bytes: 604 * GIB,
                free_bytes: Some(326 * GIB),
            },
            GrowthPoint {
                date: d(1),
                used_bytes: 608 * GIB,
                free_bytes: Some(322 * GIB),
            },
            GrowthPoint {
                date: today,
                used_bytes: 612 * GIB,
                free_bytes: Some(318 * GIB),
            },
        ];

        let io_history: VecDeque<(u64, u64)> = (0..24u64)
            .map(|i| {
                let disk = (12 + ((i * 17) % 49)) * MIB;
                let net = (400 + ((i * 530) % 3400)) * 1024;
                (disk, net)
            })
            .collect();

        Self {
            sample,
            health: Some(crate::scanner::hardware_health::demo_health()),
            drive_rx: None,
            drive_error: None,
            action_error: None,
            drive_at: None,
            reduced_monitoring: Arc::new(AtomicBool::new(false)),
            sample_rx: None,
            stop: Arc::new(AtomicBool::new(true)),
            drives,
            selected_drive: "C".into(),
            loaded_drive: "C".into(),
            disk_filter: PopupDiskFilter::Today,
            growth_series,
            pinned: false,
            opened_at: Instant::now(),
            ever_focused: false,
            theme_applied: false,
            process_peek: None,
            ram_snapshot,
            ram_snap_rx: None,
            ram_snap_at: Some(Instant::now()),
            ram_trim_rx: None,
            ram_trim_busy: false,
            ram_trim_status: None,
            focus_ai_confirm: false,
            ollama_models,
            ollama_poll_rx: None,
            ollama_last_poll: Some(Instant::now()),
            ollama_unload_rx: None,
            ollama_busy: false,
            ollama_status: None,
            io_history,
            screenshot_dir,
            screenshot_step: 0,
            screenshot_frames: 0,
            screenshot_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    fn reload_drive_growth(&mut self) {
        if self.loaded_drive != self.selected_drive && self.screenshot_dir.is_none() {
            self.loaded_drive = self.selected_drive.clone();
            self.growth_series =
                load_series(&PathBuf::from(format!("{}:\\", self.selected_drive)), true)
                    .unwrap_or_default();
        }
    }

    fn spawn_ram_snapshot(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.ram_snap_rx = Some(rx);
        self.ram_snap_at = Some(Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(capture_ram_snapshot());
            ctx.request_repaint();
        });
    }

    fn spawn_trim_all_ram(&mut self, ctx: &egui::Context) {
        if self.ram_trim_busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.ram_trim_rx = Some(rx);
        self.ram_trim_busy = true;
        self.ram_trim_status = Some(("Trimming RAM...".into(), false, Instant::now()));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (count, freed) = trim_idle_working_sets();
            let snap = capture_ram_snapshot();
            let msg = if freed > 0 {
                format!("Trimmed {count} · {}", format_bytes(freed))
            } else {
                format!("Trimmed {count} procs")
            };
            let _ = tx.send((Ok(msg), Some(snap)));
            ctx.request_repaint();
        });
    }

    fn spawn_focus_ai(&mut self, ctx: &egui::Context) {
        if self.ram_trim_busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.ram_trim_rx = Some(rx);
        self.ram_trim_busy = true;
        self.focus_ai_confirm = false;
        self.ram_trim_status = Some(("Focus AI optimizing...".into(), false, Instant::now()));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let pre_snap = capture_ram_snapshot();
            let profile = crate::scanner::focus_profiles::FocusProfile::AiLocal;
            let targets: Vec<(u32, String)> =
                crate::scanner::focus_profiles::collect_targets(&pre_snap, profile)
                    .into_iter()
                    .map(|(pid, name, _)| (pid, name))
                    .collect();
            let (stats, snap) = crate::scanner::focus_profiles::run_reclaim(profile, targets);
            let msg = if stats.freed_bytes > 0 {
                format!(
                    "AI: closed {}, trim {} · {}",
                    stats.closed,
                    stats.trimmed,
                    format_bytes(stats.freed_bytes)
                )
            } else {
                format!("AI: closed {}, trim {}", stats.closed, stats.trimmed)
            };
            let _ = tx.send((Ok(msg), Some(snap)));
            ctx.request_repaint();
        });
    }

    fn spawn_trim_process(&mut self, pid: u32, name: String, ctx: &egui::Context) {
        if self.ram_trim_busy {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.ram_trim_rx = Some(rx);
        self.ram_trim_busy = true;
        self.ram_trim_status = Some((format!("Trimming {name}..."), false, Instant::now()));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = trim_single_process(pid, &name);
            let snap = res.is_ok().then(capture_ram_snapshot);
            let _ = tx.send((res, snap));
            ctx.request_repaint();
        });
    }

    fn spawn_ollama_poll(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.ollama_poll_rx = Some(rx);
        self.ollama_last_poll = Some(Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ollama::list_loaded_models());
            ctx.request_repaint();
        });
    }

    fn spawn_unload_ollama(&mut self, ctx: &egui::Context) {
        if self.ollama_busy || self.ollama_models.is_empty() {
            return;
        }
        let names: Vec<String> = self.ollama_models.iter().map(|m| m.name.clone()).collect();
        let (tx, rx) = mpsc::channel();
        self.ollama_unload_rx = Some(rx);
        self.ollama_busy = true;
        self.ollama_status = Some(("Unloading Ollama...".into(), false, Instant::now()));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut unloaded = 0usize;
            let mut last_err = None;
            for name in &names {
                match ollama::unload_model(name) {
                    Ok(()) => unloaded += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            let res = if unloaded > 0 {
                Ok(format!("Unloaded {unloaded} model(s)"))
            } else {
                Err(last_err.unwrap_or_else(|| "Ollama unload failed".into()))
            };
            let _ = tx.send(res);
            ctx.request_repaint();
        });
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        let reduced = self.reduced_monitoring.load(Ordering::Relaxed);
        if self.sample_rx.is_some()
            && self.drive_rx.is_none()
            && self
                .drive_at
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(if reduced { 300 } else { 60 }))
        {
            self.drive_at = Some(Instant::now());
            let (tx, rx) = std::sync::mpsc::channel();
            self.drive_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(crate::scanner::hardware_health::query_health().map_err(|e| e.to_string()));
            });
        }
        if let Some(rx) = &self.drive_rx {
            match rx.try_recv() {
                Ok(Ok(report)) => {
                    self.health = Some(report);
                    self.drive_error = None;
                    self.drive_rx = None;
                }
                Ok(Err(error)) => {
                    self.health = None;
                    self.drive_error = Some(error);
                    self.drive_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.health = None;
                    self.drive_error = Some("Drive sensor worker stopped unexpectedly".into());
                    self.drive_rx = None;
                }
                Err(_) => {}
            }
        }
        if let Some(rx) = &self.sample_rx {
            while let Ok(s) = rx.try_recv() {
                push_io_history(&mut self.io_history, &s);
                self.sample = s;
            }
        }
        if let Some(rx) = &self.ram_snap_rx
            && let Ok(snap) = rx.try_recv()
        {
            self.ram_snapshot = snap;
            self.ram_snap_rx = None;
            self.ram_snap_at = Some(Instant::now());
        }
        if let Some(rx) = &self.ram_trim_rx
            && let Ok((res, maybe_snap)) = rx.try_recv()
        {
            self.ram_trim_rx = None;
            self.ram_trim_busy = false;
            self.ram_trim_status = Some(match res {
                Ok(msg) => (msg, false, Instant::now()),
                Err(err) => (err, true, Instant::now()),
            });
            if let Some(snap) = maybe_snap {
                self.ram_snapshot = snap;
                self.ram_snap_at = Some(Instant::now());
            }
        }
        if let Some(rx) = &self.ollama_poll_rx
            && let Ok(res) = rx.try_recv()
        {
            self.ollama_poll_rx = None;
            self.ollama_models = res.unwrap_or_default();
        }
        if let Some(rx) = &self.ollama_unload_rx
            && let Ok(res) = rx.try_recv()
        {
            self.ollama_unload_rx = None;
            self.ollama_busy = false;
            self.ollama_status = Some(match res {
                Ok(msg) => (msg, false, Instant::now()),
                Err(err) => (err, true, Instant::now()),
            });
            if self.screenshot_dir.is_none() {
                self.spawn_ollama_poll(ctx);
            }
        }

        if self.screenshot_dir.is_none() {
            if let Some((_, _, at)) = &self.ram_trim_status
                && !self.ram_trim_busy
                && at.elapsed() >= Duration::from_secs(7)
            {
                self.ram_trim_status = None;
            }
            if let Some((_, _, at)) = &self.ollama_status
                && !self.ollama_busy
                && at.elapsed() >= Duration::from_secs(7)
            {
                self.ollama_status = None;
            }
            if self.ollama_poll_rx.is_none()
                && self
                    .ollama_last_poll
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(if reduced { 30 } else { 4 }))
            {
                self.spawn_ollama_poll(ctx);
            }
            if self.ram_snap_rx.is_none()
                && (self.ram_snap_at.is_none()
                    || (self.process_peek == Some(ProcessPeekKind::Ram)
                        && self
                            .ram_snap_at
                            .is_some_and(|t| t.elapsed() >= Duration::from_secs(if reduced { 15 } else { 2 }))))
            {
                self.spawn_ram_snapshot(ctx);
            }
        }
    }

    fn handle_border_resize(&self, ctx: &egui::Context, win_rect: egui::Rect) {
        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let Some(dir) = detect_resize_direction(win_rect, pos) else {
            return;
        };
        ctx.set_cursor_icon(cursor_for_resize(dir));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
        }
    }

    fn render_contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.theme_applied {
            apply_app_theme(ctx, &AppTheme::dark());
            self.theme_applied = true;
        }

        self.poll_background(ctx);
        self.reload_drive_growth();

        let instant_anim = self.screenshot_dir.is_some();
        let base_id = ui.scope_id();
        let anim = |id_tag: &str, target: f32| -> f32 {
            if instant_anim {
                target.clamp(0.0, 1.0)
            } else {
                ctx.animate_value_with_time(base_id.with(id_tag), target.clamp(0.0, 1.0), 0.20)
            }
        };

        let c = colors();
        let view_size = ui.available_size();
        let win_w = view_size.x;
        let frame_resp = egui::Frame::new()
            .fill(c.background)
            .stroke(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), 95),
            ))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(
                    (view_size.x - 24.0).max(200.0),
                    (view_size.y - 24.0).max(200.0),
                ));
                ui.set_width(ui.available_width());

                // --- HEADER (FIXED) ---
                let hdr_resp = ui.horizontal(|ui| {
                    icon_circle(ui, 22.0, NavIcon::DiskUsage, accent());
                    ui.add_space(4.0);
                    let title = if win_w >= 390.0 {
                        "DiskManagement"
                    } else {
                        "DiskMgmt"
                    };
                    ui.label(
                        RichText::new(title)
                            .size(13.5)
                            .strong()
                            .color(text_primary()),
                    );
                    if win_w >= 435.0 {
                        status_badge(ui, "Live", status_safe());
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = egui::Button::new(
                            RichText::new("×").size(14.0).strong().color(text_muted()),
                        )
                        .fill(bg_elevated())
                        .stroke(Stroke::new(1.0, border()))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::splat(24.0));
                        if ui
                            .add(close_btn)
                            .on_hover_text("Close flyout (Esc)")
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        if toolbar_btn(ui, "Open App", BtnStyle::Primary, true)
                            .on_hover_text("Launch or focus the full DiskManagement dashboard")
                            .clicked()
                        {
                            let _ = crate::tray::open_app(false);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        let pin_lbl = if self.pinned { "Pinned" } else { "Pin" };
                        let pin_style = if self.pinned {
                            BtnStyle::Accent
                        } else {
                            BtnStyle::Ghost
                        };
                        if toolbar_btn(ui, pin_lbl, pin_style, true)
                            .on_hover_text(
                                "Pin window open so you can resize and keep it on screen",
                            )
                            .clicked()
                        {
                            self.pinned = !self.pinned;
                        }
                    });
                });
                let hdr_drag = hdr_resp.response.interact(Sense::drag());
                if hdr_drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.add_space(8.0);

                // Reserve space for fixed footer so scrolling keeps footer always visible
                let footer_reserve = 26.0;
                let scroll_max_h = (ui.available_height() - footer_reserve).max(160.0);

                egui::ScrollArea::vertical()
                    .id_salt("tray_popup_body")
                    .max_height(scroll_max_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let mut reduced = self.reduced_monitoring.load(Ordering::Relaxed);
                            if ui.checkbox(&mut reduced, "Reduce widget monitoring").on_hover_text("Slows this popup's sampling only. Restored when disabled or closed; background monitor is unchanged.").changed() {
                                self.reduced_monitoring.store(reduced, Ordering::Relaxed);
                            }
                            if toolbar_btn(ui, "Windows Game Mode", BtnStyle::Secondary, true).clicked() {
                                ctx.open_url(egui::OpenUrl::same_tab("ms-settings:gaming-gamemode"));
                            }
                            if toolbar_btn(ui, "Safe Clean", BtnStyle::Secondary, true).on_hover_text("Open cleanup review; nothing is deleted automatically").clicked() {
                                match crate::tray::open_cleanup() {
                                    Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                    Err(e) => self.action_error = Some(format!("Could not open cleanup review: {e}")),
                                }
                            }
                        });
                        if let Some(error) = &self.action_error { ui.colored_label(status_warn(), error); }
                        ui.label(RichText::new("Widget-only setting · Windows Game Mode is managed separately").size(10.5).color(text_muted()));
                        drive_cards::show(ui, self.health.as_ref(), &self.drives, self.drive_rx.is_some(), self.drive_error.as_deref());
                        ui.add_space(8.0);
                        let body_w = ui.available_width();
                        let mini_donut_sz = (body_w * 0.135).clamp(44.0, 68.0);
                        let wide_donut_sz = (body_w * 0.12).clamp(42.0, 58.0);

                        for gpu in &self.sample.adapters {
                            let s=&gpu.sensors;
                            if s.watts.is_some() || s.fan.is_some() || s.graphics_mhz.is_some() || s.thermal_slowdown==Some(true) {
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(w)=s.watts {ui.label(format!("GPU {w:.1} W"));}
                                    if let Some(f)=s.fan {ui.label(format!("Fan {f:.0}%"));}
                                    if let Some(c)=s.graphics_mhz {ui.label(format!("{c:.0} MHz"));}
                                    if s.thermal_slowdown==Some(true) {ui.colored_label(ui.visuals().warn_fg_color,"Thermal slowdown");}
                                });
                            }
                        }
                        // --- TELEMETRY ROW 1: CPU / GPU / TEMP DONUTS ---
                        let cpu_pct = self.sample.cpu.map(|v| v as f32);
                        let cpu_ratio = cpu_pct.map(|v| v / 100.0).unwrap_or(0.0);
                        let cpu_txt = cpu_pct
                            .map(|v| format!("{v:.0}%"))
                            .unwrap_or_else(|| "--".into());
                        let cpu_sub = self
                            .sample
                            .physical_cores
                            .map(|p| format!("{p}C / {}T", self.sample.logical_cores))
                            .unwrap_or_else(|| format!("{} threads", self.sample.logical_cores));
                        let cpu_tip = if self.sample.cpu_name.is_empty() {
                            cpu_sub.clone()
                        } else {
                            format!("{} · {}", self.sample.cpu_name, cpu_sub)
                        };

                        let adapter = self
                            .sample
                            .adapters
                            .iter()
                            .max_by_key(|a| {
                                (a.dedicated.unwrap_or(0), a.dedicated_capacity.unwrap_or(0))
                            })
                            .cloned();
                        let gpu_pct = adapter.as_ref().and_then(|a| a.load).map(|v| v as f32);
                        let gpu_ratio = gpu_pct.map(|v| v / 100.0).unwrap_or(0.0);
                        let gpu_txt = gpu_pct
                            .map(|v| format!("{v:.0}%"))
                            .unwrap_or_else(|| "--".into());
                        let gpu_full = adapter
                            .as_ref()
                            .map(|a| a.name.clone())
                            .unwrap_or_else(|| "No discrete GPU".into());
                        let gpu_sub = adapter
                            .as_ref()
                            .map(|a| short_gpu_name(&a.name))
                            .unwrap_or_else(|| "No GPU".into());

                        let temp_c = adapter.as_ref().and_then(|a| a.temperature_c);
                        let temp_ratio = temp_c
                            .map(|t| (t as f32 / 95.0).clamp(0.0, 1.0))
                            .unwrap_or(0.0);
                        let temp_txt = temp_c
                            .map(|t| format!("{t}°C"))
                            .unwrap_or_else(|| "--".into());
                        let temp_col = match temp_c {
                            Some(t) if t >= 80 => status_crit(),
                            Some(t) if t >= 66 => status_warn(),
                            _ => status_safe(),
                        };

                        let pct_color = |r: f32| -> Color32 {
                            if r >= 0.88 {
                                status_crit()
                            } else if r >= 0.70 {
                                status_warn()
                            } else {
                                accent()
                            }
                        };

                        let mut cpu_clicked = false;
                        ui.columns(3, |cols| {
                            cpu_clicked = mini_donut_tile(
                                &mut cols[0],
                                mini_donut_sz,
                                "CPU",
                                &cpu_sub,
                                &cpu_tip,
                                anim("tray_cpu", cpu_ratio),
                                pct_color(cpu_ratio),
                                &cpu_txt,
                                self.process_peek == Some(ProcessPeekKind::Cpu),
                                Some("Click to peek top 3 CPU processes"),
                            );
                            mini_donut_tile(
                                &mut cols[1],
                                mini_donut_sz,
                                "GPU",
                                &gpu_sub,
                                &gpu_full,
                                anim("tray_gpu", gpu_ratio),
                                pct_color(gpu_ratio),
                                &gpu_txt,
                                false,
                                None,
                            );
                            mini_donut_tile(
                                &mut cols[2],
                                mini_donut_sz,
                                "Temp",
                                "GPU Thermal",
                                "GPU sensor temperature",
                                anim("tray_temp", temp_ratio),
                                temp_col,
                                &temp_txt,
                                false,
                                None,
                            );
                        });
                        if cpu_clicked {
                            self.process_peek = toggle_peek(self.process_peek, ProcessPeekKind::Cpu);
                        }

                        ui.add_space(8.0);

                        // --- TELEMETRY ROW 2: RAM & VRAM DONUT CARDS ---
                        let ram_ratio = match (self.sample.ram_used, self.sample.ram_total) {
                            (Some(u), Some(t)) if t > 0 => (u as f32 / t as f32).clamp(0.0, 1.0),
                            _ => 0.0,
                        };
                        let ram_pct_txt = self
                            .sample
                            .ram_total
                            .filter(|&t| t > 0)
                            .map(|_| format!("{:.0}%", ram_ratio * 100.0))
                            .unwrap_or_else(|| "--".into());
                        let ram_val_txt = match (self.sample.ram_used, self.sample.ram_total) {
                            (Some(u), Some(t)) => format!("{} / {}", compact_gb(u), compact_gb(t)),
                            _ => "Sampling...".into(),
                        };

                        let vram_used = adapter.as_ref().and_then(|a| a.dedicated);
                        let vram_total = adapter.as_ref().and_then(|a| a.dedicated_capacity);
                        let vram_ratio = match (vram_used, vram_total) {
                            (Some(u), Some(t)) if t > 0 => (u as f32 / t as f32).clamp(0.0, 1.0),
                            _ => 0.0,
                        };
                        let vram_pct_txt = vram_total
                            .filter(|&t| t > 0)
                            .map(|_| format!("{:.0}%", vram_ratio * 100.0))
                            .unwrap_or_else(|| "--".into());
                        let vram_val_txt = match (vram_used, vram_total) {
                            (Some(u), Some(t)) if t > 0 => {
                                format!("{} / {}", compact_gb(u), compact_gb(t))
                            }
                            _ => "N/A".into(),
                        };

                        let ram_status_ref = self
                            .ram_trim_status
                            .as_ref()
                            .map(|(m, err, _)| (m.as_str(), *err));
                        let ram_action = WideTileAction {
                            btn_label: if self.ram_trim_busy {
                                "Trimming..."
                            } else {
                                "Trim RAM"
                            },
                            btn_style: BtnStyle::Secondary,
                            btn_enabled: !self.ram_trim_busy,
                            btn_tooltip: "Trim idle working-set pages from non-protected user processes",
                            status: ram_status_ref,
                        };

                        let ollama_tip = if self.ollama_models.is_empty() {
                            "Unload local Ollama models from VRAM".to_string()
                        } else {
                            let list: Vec<String> = self
                                .ollama_models
                                .iter()
                                .map(|m| format!("{} ({})", m.name, format_bytes(m.size_vram)))
                                .collect();
                            format!("Unload Ollama from VRAM: {}", list.join(", "))
                        };
                        let ollama_status_ref = self
                            .ollama_status
                            .as_ref()
                            .map(|(m, err, _)| (m.as_str(), *err));
                        let show_ollama_action = !self.ollama_models.is_empty()
                            || self.ollama_busy
                            || self.ollama_status.is_some();
                        let vram_action = show_ollama_action.then(|| WideTileAction {
                            btn_label: if self.ollama_busy {
                                "Unloading..."
                            } else {
                                "Unload Ollama"
                            },
                            btn_style: BtnStyle::Accent,
                            btn_enabled: !self.ollama_busy && !self.ollama_models.is_empty(),
                            btn_tooltip: &ollama_tip,
                            status: ollama_status_ref,
                        });

                        let (ram_donut_clicked, trim_all_clicked, vram_donut_clicked, unload_ollama_clicked);
                        if body_w >= 365.0 {
                            let mut r = (false, false);
                            let mut v = (false, false);
                            ui.columns(2, |cols| {
                                r = wide_donut_tile(
                                    &mut cols[0],
                                    wide_donut_sz,
                                    NavIcon::Ram,
                                    "RAM",
                                    &ram_val_txt,
                                    "System Memory",
                                    anim("tray_ram", ram_ratio),
                                    pct_color(ram_ratio),
                                    &ram_pct_txt,
                                    self.process_peek == Some(ProcessPeekKind::Ram),
                                    "Click donut to peek top 3 RAM processes",
                                    Some(ram_action),
                                );
                                v = wide_donut_tile(
                                    &mut cols[1],
                                    wide_donut_sz,
                                    NavIcon::GpuVram,
                                    "VRAM",
                                    &vram_val_txt,
                                    "Dedicated GPU",
                                    anim("tray_vram", vram_ratio),
                                    pct_color(vram_ratio),
                                    &vram_pct_txt,
                                    self.process_peek == Some(ProcessPeekKind::Vram),
                                    "Click donut to peek top 3 VRAM processes",
                                    vram_action,
                                );
                            });
                            (ram_donut_clicked, trim_all_clicked) = r;
                            (vram_donut_clicked, unload_ollama_clicked) = v;
                        } else {
                            (ram_donut_clicked, trim_all_clicked) = wide_donut_tile(
                                ui,
                                wide_donut_sz,
                                NavIcon::Ram,
                                "RAM",
                                &ram_val_txt,
                                "System Memory",
                                anim("tray_ram", ram_ratio),
                                pct_color(ram_ratio),
                                &ram_pct_txt,
                                self.process_peek == Some(ProcessPeekKind::Ram),
                                "Click donut to peek top 3 RAM processes",
                                Some(ram_action),
                            );
                            ui.add_space(6.0);
                            (vram_donut_clicked, unload_ollama_clicked) = wide_donut_tile(
                                ui,
                                wide_donut_sz,
                                NavIcon::GpuVram,
                                "VRAM",
                                &vram_val_txt,
                                "Dedicated GPU",
                                anim("tray_vram", vram_ratio),
                                pct_color(vram_ratio),
                                &vram_pct_txt,
                                self.process_peek == Some(ProcessPeekKind::Vram),
                                "Click donut to peek top 3 VRAM processes",
                                vram_action,
                            );
                        }

                        if ram_donut_clicked {
                            self.process_peek = toggle_peek(self.process_peek, ProcessPeekKind::Ram);
                            if self.process_peek == Some(ProcessPeekKind::Ram)
                                && self.screenshot_dir.is_none()
                                && self.ram_snap_rx.is_none()
                            {
                                self.spawn_ram_snapshot(ctx);
                            }
                        }
                        if vram_donut_clicked {
                            self.process_peek = toggle_peek(self.process_peek, ProcessPeekKind::Vram);
                        }
                        if trim_all_clicked {
                            self.spawn_trim_all_ram(ctx);
                        }
                        if unload_ollama_clicked {
                            self.spawn_unload_ollama(ctx);
                        }

                        if let Some(kind) = self.process_peek {
                            ui.add_space(8.0);
                            self.render_process_peek_drawer(ui, ctx, kind, adapter.as_ref());
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let label = if self.ram_trim_busy {
                                "Optimizing..."
                            } else if self.focus_ai_confirm {
                                "Confirm Focus AI?"
                            } else {
                                "Focus for AI"
                            };
                            let style = if self.focus_ai_confirm {
                                BtnStyle::Danger
                            } else {
                                BtnStyle::Accent
                            };
                            let resp = crate::ui::theme::toolbar_btn(
                                ui,
                                label,
                                style,
                                !self.ram_trim_busy,
                            )
                            .on_hover_text(
                                crate::scanner::focus_profiles::FocusProfile::AiLocal.description(),
                            );
                            if resp.clicked() {
                                if self.focus_ai_confirm {
                                    self.spawn_focus_ai(ctx);
                                } else {
                                    self.focus_ai_confirm = true;
                                }
                            }
                            if self.focus_ai_confirm
                                && crate::ui::theme::toolbar_btn(
                                    ui,
                                    "Cancel",
                                    BtnStyle::Ghost,
                                    true,
                                )
                                .clicked()
                            {
                                self.focus_ai_confirm = false;
                            }
                        });

                        ui.add_space(8.0);

                        // --- TELEMETRY ROW 3: DISK I/O & NETWORK SPARKLINES ---
                        let disk_series: Vec<f32> =
                            self.io_history.iter().map(|(d, _)| *d as f32).collect();
                        let net_series: Vec<f32> =
                            self.io_history.iter().map(|(_, n)| *n as f32).collect();
                        let disk_rw = format!(
                            "R {} · W {}",
                            opt_bps(self.sample.disk_read_bps),
                            opt_bps(self.sample.disk_write_bps)
                        );
                        let net_rw = format!(
                            "↓ {} · ↑ {}",
                            opt_bps(self.sample.net_rx_bps),
                            opt_bps(self.sample.net_tx_bps)
                        );
                        let net_col = Color32::from_rgb(56, 189, 248);

                        if body_w >= 365.0 {
                            ui.columns(2, |cols| {
                                io_sparkline_card(
                                    &mut cols[0],
                                    NavIcon::DiskUsage,
                                    "Disk I/O",
                                    &disk_rw,
                                    &disk_series,
                                    accent(),
                                );
                                io_sparkline_card(
                                    &mut cols[1],
                                    NavIcon::Network,
                                    "Network",
                                    &net_rw,
                                    &net_series,
                                    net_col,
                                );
                            });
                        } else {
                            io_sparkline_card(
                                ui,
                                NavIcon::DiskUsage,
                                "Disk I/O",
                                &disk_rw,
                                &disk_series,
                                accent(),
                            );
                            ui.add_space(6.0);
                            io_sparkline_card(
                                ui,
                                NavIcon::Network,
                                "Network",
                                &net_rw,
                                &net_series,
                                net_col,
                            );
                        }

                        ui.add_space(8.0);

                        // --- SECTION 3: DISK USAGE (TODAY / WEEK / MONTH / YEAR) ---
                        egui::Frame::new()
                            .fill(bg_surface())
                            .stroke(Stroke::new(1.0, border()))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    icon_circle(ui, 20.0, NavIcon::Growth, accent());
                                    ui.add_space(4.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("Disk Usage")
                                                .size(13.0)
                                                .strong()
                                                .color(text_primary()),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            egui::ComboBox::from_id_salt("tray_popup_disk_filter")
                                                .selected_text(self.disk_filter.label())
                                                .width(72.0)
                                                .show_ui(ui, |ui| {
                                                    for opt in [
                                                        PopupDiskFilter::Today,
                                                        PopupDiskFilter::Week,
                                                        PopupDiskFilter::Month,
                                                        PopupDiskFilter::Year,
                                                    ] {
                                                        ui.selectable_value(
                                                            &mut self.disk_filter,
                                                            opt,
                                                            opt.label(),
                                                        );
                                                    }
                                                });
                                            if self.drives.len() > 1 {
                                                egui::ComboBox::from_id_salt(
                                                    "tray_popup_drive_pick",
                                                )
                                                .selected_text(format!("{}:\\", self.selected_drive))
                                                .width(52.0)
                                                .show_ui(ui, |ui| {
                                                    for d in &self.drives {
                                                        ui.selectable_value(
                                                            &mut self.selected_drive,
                                                            d.letter.clone(),
                                                            format!("{}:\\", d.letter),
                                                        );
                                                    }
                                                });
                                            }
                                        },
                                    );
                                });

                                ui.add_space(6.0);
                                let today = Local::now().date_naive();
                                let active_drive = self
                                    .drives
                                    .iter()
                                    .find(|d| d.letter.eq_ignore_ascii_case(&self.selected_drive))
                                    .or_else(|| self.drives.first())
                                    .cloned();

                                if let Some(d) = active_drive {
                                    let d_ratio = d.used_ratio();
                                    let d_col = if d_ratio >= 0.90 {
                                        status_crit()
                                    } else if d_ratio >= 0.78 {
                                        status_warn()
                                    } else {
                                        accent()
                                    };

                                    if let Some(tf) = self.disk_filter.growth_timeframe() {
                                        let chart = aggregate_series(
                                            &self.growth_series,
                                            tf,
                                            Some(d.used_bytes),
                                            today,
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            if let Some(delta) = chart.delta_bytes {
                                                let sign = if delta >= 0 { "+" } else { "-" };
                                                let abs = delta.unsigned_abs() as u64;
                                                let col = if delta > 0 {
                                                    status_warn()
                                                } else {
                                                    status_safe()
                                                };
                                                let delta_pct = chart
                                                    .points
                                                    .first()
                                                    .filter(|p| p.1 > 0)
                                                    .map(|p| (delta as f64 / p.1 as f64) * 100.0);
                                                let txt = match delta_pct {
                                                    Some(p) => format!(
                                                        "{sign}{} ({sign}{:.1}%)",
                                                        format_bytes(abs),
                                                        p.abs()
                                                    ),
                                                    None => format!("{sign}{}", format_bytes(abs)),
                                                };
                                                status_badge(ui, &txt, col);
                                                let span_lbl = match tf {
                                                    GrowthTimeframe::Weekly => "7d trend",
                                                    GrowthTimeframe::Monthly => "30d trend",
                                                    GrowthTimeframe::Yearly => "12m trend",
                                                };
                                                ui.label(
                                                    RichText::new(span_lbl)
                                                        .size(10.5)
                                                        .color(text_muted()),
                                                );
                                            } else if !chart.points.is_empty() {
                                                status_badge(
                                                    ui,
                                                    &format!("{} snap", chart.points.len()),
                                                    accent(),
                                                );
                                                ui.label(
                                                    RichText::new("Scan more days for delta")
                                                        .size(10.5)
                                                        .color(text_muted()),
                                                );
                                            } else {
                                                status_badge(ui, "No history", text_muted());
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} free",
                                                            format_bytes(d.free_bytes)
                                                        ))
                                                        .size(10.5)
                                                        .monospace()
                                                        .color(d_col),
                                                    );
                                                },
                                            );
                                        });

                                        ui.add_space(4.0);
                                        let chart_h = (ui.available_height() - 12.0).clamp(116.0, 260.0);
                                        if !chart.points.is_empty() {
                                            let min_b = chart
                                                .points
                                                .iter()
                                                .map(|(_, b, _)| *b)
                                                .min()
                                                .unwrap_or(0);
                                            let max_b = chart
                                                .points
                                                .iter()
                                                .map(|(_, b, _)| *b)
                                                .max()
                                                .unwrap_or(0);
                                            let span = max_b.saturating_sub(min_b);
                                            let pts: Vec<(String, f32, String)> = chart
                                                .points
                                                .iter()
                                                .map(|(lbl, b, callout)| {
                                                    let norm = if span == 0 {
                                                        0.55
                                                    } else {
                                                        0.20 + 0.75
                                                            * ((b.saturating_sub(min_b)) as f32
                                                                / span as f32)
                                                    };
                                                    (lbl.clone(), norm, callout.clone())
                                                })
                                                .collect();
                                            area_trend_chart(
                                                ui,
                                                ui.make_persistent_id("tray_popup_growth_chart"),
                                                &pts,
                                                chart_h,
                                            );
                                        } else {
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(ui.available_width(), chart_h),
                                                egui::Layout::centered_and_justified(
                                                    egui::Direction::TopDown,
                                                ),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(
                                                            "Run a scan in DiskManagement to build growth history",
                                                        )
                                                        .size(11.0)
                                                        .color(text_muted()),
                                                    );
                                                },
                                            );
                                        }
                                    } else {
                                        // Today donut view
                                        let disk_donut_sz = (body_w * 0.165).clamp(54.0, 78.0);
                                        let render_disk_meta = |ui: &mut egui::Ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} / {}",
                                                        format_bytes(d.used_bytes),
                                                        format_bytes(d.total_bytes)
                                                    ))
                                                    .size(13.0)
                                                    .strong()
                                                    .color(text_primary()),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "{} free on {}:\\",
                                                        format_bytes(d.free_bytes),
                                                        d.letter
                                                    ))
                                                    .size(11.0)
                                                    .color(d_col),
                                                )
                                                .truncate(),
                                            );
                                            ui.add_space(2.0);
                                            if let Some(prev) =
                                                self.growth_series.iter().rfind(|p| p.date < today)
                                            {
                                                let delta = (d.used_bytes as i128)
                                                    - (prev.used_bytes as i128);
                                                let sign = if delta >= 0 { "+" } else { "-" };
                                                let col = if delta > 0 {
                                                    status_warn()
                                                } else {
                                                    status_safe()
                                                };
                                                status_badge(
                                                    ui,
                                                    &format!(
                                                        "{}{} vs {}",
                                                        sign,
                                                        format_bytes(delta.unsigned_abs() as u64),
                                                        prev.date.format("%b %d")
                                                    ),
                                                    col,
                                                );
                                            } else {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(
                                                            "Live today · Scan in app for daily delta",
                                                        )
                                                        .size(10.5)
                                                        .color(text_muted()),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        };

                                        if ui.available_width() >= 305.0 {
                                            ui.horizontal(|ui| {
                                                donut_gauge(
                                                    ui,
                                                    disk_donut_sz,
                                                    anim("tray_disk_today", d_ratio),
                                                    d_col,
                                                    &format!("{:.0}%", d_ratio * 100.0),
                                                );
                                                ui.add_space(8.0);
                                                ui.vertical(render_disk_meta);
                                            });
                                        } else {
                                            ui.vertical_centered(|ui| {
                                                donut_gauge(
                                                    ui,
                                                    disk_donut_sz,
                                                    anim("tray_disk_today", d_ratio),
                                                    d_col,
                                                    &format!("{:.0}%", d_ratio * 100.0),
                                                );
                                            });
                                            ui.add_space(4.0);
                                            ui.vertical(render_disk_meta);
                                        }

                                        if self.drives.len() > 1 {
                                            ui.add_space(6.0);
                                            for other in &self.drives {
                                                let ratio = other.used_ratio();
                                                let bcol = if ratio >= 0.90 {
                                                    status_crit()
                                                } else if ratio >= 0.78 {
                                                    status_warn()
                                                } else {
                                                    accent()
                                                };
                                                let is_sel = other
                                                    .letter
                                                    .eq_ignore_ascii_case(&self.selected_drive);
                                                let row_resp = egui::Frame::new()
                                                    .fill(bg_elevated())
                                                    .stroke(Stroke::new(
                                                        1.0,
                                                        if is_sel { accent() } else { border() },
                                                    ))
                                                    .corner_radius(CornerRadius::same(8))
                                                    .inner_margin(Margin::symmetric(8, 5))
                                                    .show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}:\\",
                                                                    other.letter
                                                                ))
                                                                .size(11.0)
                                                                .strong()
                                                                .color(text_primary()),
                                                            );
                                                            ui.with_layout(
                                                                egui::Layout::right_to_left(
                                                                    egui::Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.label(
                                                                        RichText::new(format!(
                                                                            "{:.0}% · {} free",
                                                                            ratio * 100.0,
                                                                            format_bytes(
                                                                                other.free_bytes
                                                                            )
                                                                        ))
                                                                        .size(10.5)
                                                                        .monospace()
                                                                        .color(bcol),
                                                                    );
                                                                    ui.with_layout(
                                                                        egui::Layout::left_to_right(
                                                                            egui::Align::Center,
                                                                        ),
                                                                        |ui| {
                                                                            ui.add(
                                                                                egui::Label::new(
                                                                                    RichText::new(
                                                                                        &other.label,
                                                                                    )
                                                                                    .size(10.5)
                                                                                    .color(
                                                                                        text_muted(),
                                                                                    ),
                                                                                )
                                                                                .truncate(),
                                                                            )
                                                                            .on_hover_text(
                                                                                &other.label,
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        });
                                                        let bw = ui.available_width().max(40.0);
                                                        let (r, _) = ui.allocate_exact_size(
                                                            Vec2::new(bw, 3.0),
                                                            Sense::hover(),
                                                        );
                                                        ui.painter().rect_filled(
                                                            r,
                                                            CornerRadius::same(2),
                                                            bg_surface(),
                                                        );
                                                        let mut fill = r;
                                                        fill.set_width((r.width() * ratio).max(3.0));
                                                        ui.painter().rect_filled(
                                                            fill,
                                                            CornerRadius::same(2),
                                                            bcol,
                                                        );
                                                    });
                                                let click = row_resp.response.interact(Sense::click());
                                                if click.hovered() {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                }
                                                if click.clicked() {
                                                    self.selected_drive = other.letter.clone();
                                                }
                                                ui.add_space(4.0);
                                            }
                                        }
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("No drives detected")
                                            .size(11.5)
                                            .color(text_muted()),
                                    );
                                }
                            });
                    });

                ui.add_space(6.0);

                // --- FOOTER (FIXED) ---
                ui.horizontal(|ui| {
                    let ts_lbl = self
                        .sample
                        .sampled_at
                        .map(|t| format!("Updated {}", t.format("%H:%M:%S")))
                        .unwrap_or_else(|| "Sampling sensors...".into());
                    ui.label(
                        RichText::new(format!("by {}", crate::updater::APP_AUTHOR))
                            .size(10.5)
                            .strong()
                            .color(text_muted()),
                    )
                    .on_hover_text(ts_lbl.clone());
                    let gh_link = ui
                        .add(
                            egui::Label::new(
                                RichText::new("GitHub ↗").size(10.5).color(accent()),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text(format!("{} · {}", crate::updater::GITHUB_REPO_URL, ts_lbl));
                    if gh_link.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if gh_link.clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(crate::updater::GITHUB_REPO_URL));
                    }
                    if win_w >= 365.0 {
                        ui.label(
                            RichText::new(format!("· v{}", crate::updater::CURRENT_VERSION))
                                .size(10.0)
                                .color(text_dim()),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let growth_lbl = if win_w >= 355.0 {
                            "Growth & Alerts ›"
                        } else {
                            "Growth ›"
                        };
                        let link = ui
                            .add(
                                egui::Label::new(
                                    RichText::new(growth_lbl).size(11.0).color(accent()),
                                )
                                .sense(Sense::click()),
                            )
                            .on_hover_text("Open Growth & Alerts in DiskManagement");
                        if link.hovered() {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if link.clicked() {
                            let _ = crate::tray::open_app(true);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });

        // Paint subtle bottom-right diagonal resize grip on outer corner
        let r = frame_resp.response.rect;
        let p = ui.painter();
        let grip_col =
            Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), 140);
        for d in [4.0f32, 8.0, 12.0] {
            p.line_segment(
                [
                    egui::Pos2::new(r.right() - 4.0 - d, r.bottom() - 4.0),
                    egui::Pos2::new(r.right() - 4.0, r.bottom() - 4.0 - d),
                ],
                Stroke::new(1.2, grip_col),
            );
        }
        self.handle_border_resize(ctx, r);
    }

    fn step_screenshot(&mut self, ctx: &egui::Context) {
        let Some(ref dir) = self.screenshot_dir else {
            return;
        };
        if self.screenshot_in_flight.load(Ordering::Acquire) {
            ctx.request_repaint();
            return;
        }
        const SHOTS: [(&str, PopupDiskFilter, Option<ProcessPeekKind>, f32, f32); 4] = [
            (
                "tray-popup-today.png",
                PopupDiskFilter::Today,
                None,
                POPUP_WIDTH,
                POPUP_HEIGHT,
            ),
            (
                "tray-popup-peek.png",
                PopupDiskFilter::Today,
                Some(ProcessPeekKind::Ram),
                POPUP_WIDTH,
                POPUP_HEIGHT,
            ),
            (
                "tray-popup-narrow.png",
                PopupDiskFilter::Today,
                Some(ProcessPeekKind::Cpu),
                340.0,
                480.0,
            ),
            (
                "tray-popup-wide.png",
                PopupDiskFilter::Month,
                Some(ProcessPeekKind::Vram),
                640.0,
                620.0,
            ),
        ];
        if self.screenshot_step >= SHOTS.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let (name, filter, peek, w, h) = SHOTS[self.screenshot_step];
        if self.screenshot_frames == 0 {
            self.disk_filter = filter;
            self.process_peek = peek;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        }
        self.screenshot_frames += 1;
        if self.screenshot_frames >= 10 {
            let out_path = dir.join(name);
            let flag = Arc::clone(&self.screenshot_in_flight);
            flag.store(true, Ordering::Release);
            let ctx_cb = ctx.clone();
            let _ = std::fs::create_dir_all(dir);
            ctx.request_screenshot(move |img| {
                let _ = crate::ui::write_rgba_png(&out_path, &img);
                flag.store(false, Ordering::Release);
                ctx_cb.request_repaint();
            });
            self.screenshot_step += 1;
            self.screenshot_frames = 0;
        }
        ctx.request_repaint();
    }
}

impl eframe::App for TrayPopupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.screenshot_dir.is_none() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            let focused = ctx.input(|i| i.viewport().focused);
            if focused == Some(true) {
                self.ever_focused = true;
            } else if focused == Some(false)
                && !self.pinned
                && self.ever_focused
                && self.opened_at.elapsed() > Duration::from_millis(350)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        self.render_contents(ui, &ctx);
        if self.screenshot_dir.is_none() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.step_screenshot(&ctx);
    }
}

fn detect_resize_direction(rect: egui::Rect, pos: egui::Pos2) -> Option<egui::ResizeDirection> {
    if !rect.expand(4.0).contains(pos) {
        return None;
    }
    let edge = 7.0;
    let corner = 14.0;
    let near_left = pos.x <= rect.left() + edge;
    let near_right = pos.x >= rect.right() - edge;
    let near_top = pos.y <= rect.top() + edge;
    let near_bottom = pos.y >= rect.bottom() - edge;

    let c_left = pos.x <= rect.left() + corner;
    let c_right = pos.x >= rect.right() - corner;
    let c_top = pos.y <= rect.top() + corner;
    let c_bottom = pos.y >= rect.bottom() - corner;

    use egui::ResizeDirection as D;
    if c_left && c_top && (near_left || near_top) {
        Some(D::NorthWest)
    } else if c_right && c_top && (near_right || near_top) {
        Some(D::NorthEast)
    } else if c_left && c_bottom && (near_left || near_bottom) {
        Some(D::SouthWest)
    } else if c_right && c_bottom && (near_right || near_bottom) {
        Some(D::SouthEast)
    } else if near_left {
        Some(D::West)
    } else if near_right {
        Some(D::East)
    } else if near_top {
        Some(D::North)
    } else if near_bottom {
        Some(D::South)
    } else {
        None
    }
}

fn cursor_for_resize(dir: egui::ResizeDirection) -> egui::CursorIcon {
    use egui::CursorIcon as C;
    use egui::ResizeDirection as D;
    match dir {
        D::North | D::South => C::ResizeVertical,
        D::East | D::West => C::ResizeHorizontal,
        D::NorthWest | D::SouthEast => C::ResizeNwSe,
        D::NorthEast | D::SouthWest => C::ResizeNeSw,
    }
}

fn short_gpu_name(name: &str) -> String {
    let trimmed = name.trim();
    for prefix in [
        "NVIDIA GeForce ",
        "NVIDIA ",
        "AMD Radeon(TM) ",
        "AMD Radeon ",
        "Intel(R) Arc(TM) ",
        "Intel(R) UHD ",
        "Intel(R) Iris(R) Xe ",
        "Intel(R) ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return rest.trim().to_string();
        }
    }
    trimmed.to_string()
}

impl TrayPopupApp {
    fn render_process_peek_drawer(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        kind: ProcessPeekKind,
        adapter: Option<&Adapter>,
    ) {
        let rows = match kind {
            ProcessPeekKind::Cpu => top_cpu_processes(&self.sample, 3),
            ProcessPeekKind::Ram => top_ram_processes(&self.ram_snapshot, 3),
            ProcessPeekKind::Vram => top_vram_processes(&self.sample, adapter, 3),
        };
        let drawer_icon = match kind {
            ProcessPeekKind::Cpu => NavIcon::Tasks,
            ProcessPeekKind::Ram => NavIcon::Ram,
            ProcessPeekKind::Vram => NavIcon::GpuVram,
        };

        egui::Frame::new()
            .fill(bg_surface())
            .stroke(Stroke::new(1.0, accent()))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icon_circle(ui, 18.0, drawer_icon, accent());
                    ui.add_space(4.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = egui::Button::new(
                            RichText::new("×").size(12.5).strong().color(text_muted()),
                        )
                        .fill(bg_elevated())
                        .stroke(Stroke::new(1.0, border()))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::splat(20.0));
                        if ui.add(close_btn).on_hover_text("Collapse drawer").clicked() {
                            self.process_peek = None;
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "Top 3 Heavy Processes · {}",
                                        kind.title()
                                    ))
                                    .size(12.0)
                                    .strong()
                                    .color(text_primary()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });

                ui.add_space(6.0);
                if rows.is_empty() {
                    let msg = if kind == ProcessPeekKind::Ram && self.ram_snap_rx.is_some() {
                        "Sampling RAM processes..."
                    } else {
                        "No active process telemetry yet"
                    };
                    ui.label(RichText::new(msg).size(11.0).color(text_muted()));
                    return;
                }

                let mut trim_target: Option<(u32, String)> = None;
                for proc_row in rows {
                    egui::Frame::new()
                        .fill(bg_elevated())
                        .stroke(Stroke::new(1.0, border()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if kind == ProcessPeekKind::Ram {
                                            let enabled = !self.ram_trim_busy && proc_row.can_trim;
                                            let tip = proc_row
                                                .protected_reason
                                                .as_deref()
                                                .map(|r| format!("Protected: {r}"))
                                                .unwrap_or_else(|| {
                                                    format!(
                                                        "Trim working set of {} (PID {})",
                                                        proc_row.name, proc_row.pid
                                                    )
                                                });
                                            if styled_btn(
                                                ui,
                                                "Trim",
                                                BtnStyle::Secondary,
                                                enabled,
                                                20.0,
                                                10.5,
                                                6,
                                            )
                                            .on_hover_text(tip)
                                            .clicked()
                                            {
                                                trim_target =
                                                    Some((proc_row.pid, proc_row.name.clone()));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(&proc_row.metric_label)
                                                .size(11.0)
                                                .strong()
                                                .monospace()
                                                .color(accent()),
                                        );
                                        ui.with_layout(
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                let hover = match &proc_row.protected_reason {
                                                    Some(r) => format!(
                                                        "{} (PID {}) · {r}",
                                                        proc_row.name, proc_row.pid
                                                    ),
                                                    None => format!(
                                                        "{} (PID {})",
                                                        proc_row.name, proc_row.pid
                                                    ),
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&proc_row.name)
                                                            .size(11.5)
                                                            .color(text_primary()),
                                                    )
                                                    .truncate(),
                                                )
                                                .on_hover_text(hover);
                                            },
                                        );
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }

                if let Some((pid, name)) = trim_target {
                    self.spawn_trim_process(pid, name, ctx);
                }
            });
    }
}

fn toggle_peek(
    current: Option<ProcessPeekKind>,
    clicked: ProcessPeekKind,
) -> Option<ProcessPeekKind> {
    if current == Some(clicked) {
        None
    } else {
        Some(clicked)
    }
}

fn top_cpu_processes(sample: &Sample, limit: usize) -> Vec<PeekProcess> {
    let mut list: Vec<&Process> = sample
        .processes
        .iter()
        .filter(|p| p.pid > 0 && !p.name.is_empty())
        .collect();
    list.sort_by(|a, b| {
        b.cpu
            .unwrap_or(-1.0)
            .total_cmp(&a.cpu.unwrap_or(-1.0))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    list.into_iter()
        .take(limit)
        .map(|p| PeekProcess {
            pid: p.pid,
            name: p.name.clone(),
            metric_label: p
                .cpu
                .map(|v| format!("{v:.1}%"))
                .unwrap_or_else(|| "--".into()),
            can_trim: false,
            protected_reason: None,
        })
        .collect()
}

fn top_ram_processes(ram_snap: &RamSnapshot, limit: usize) -> Vec<PeekProcess> {
    let mut list: Vec<&ProcessRamInfo> = ram_snap
        .processes
        .iter()
        .filter(|p| p.pid > 0 && !p.name.is_empty())
        .collect();
    list.sort_by(|a, b| {
        b.working_set_bytes
            .cmp(&a.working_set_bytes)
            .then_with(|| a.pid.cmp(&b.pid))
    });
    list.into_iter()
        .take(limit)
        .map(|p| PeekProcess {
            pid: p.pid,
            name: p.name.clone(),
            metric_label: format_bytes(p.working_set_bytes),
            can_trim: p.protected_reason.is_none(),
            protected_reason: p.protected_reason.clone(),
        })
        .collect()
}

fn top_vram_processes(
    sample: &Sample,
    adapter: Option<&Adapter>,
    limit: usize,
) -> Vec<PeekProcess> {
    let Some(gpu) = adapter else {
        return Vec::new();
    };
    let names: HashMap<u32, &str> = sample
        .processes
        .iter()
        .map(|p| (p.pid, p.name.as_str()))
        .collect();
    let mut list: Vec<_> = gpu.processes.iter().collect();
    list.sort_by(|a, b| {
        b.dedicated
            .unwrap_or(0)
            .cmp(&a.dedicated.unwrap_or(0))
            .then_with(|| b.shared.unwrap_or(0).cmp(&a.shared.unwrap_or(0)))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    list.into_iter()
        .take(limit)
        .map(|g| {
            let name = names
                .get(&g.pid)
                .map(|s| (*s).to_string())
                .unwrap_or_else(|| format!("PID {}", g.pid));
            let metric_label = match g.dedicated.filter(|&d| d > 0) {
                Some(d) => format_bytes(d),
                None => match g.shared.filter(|&s| s > 0) {
                    Some(s) => format!("{} sh", format_bytes(s)),
                    None => g
                        .load
                        .map(|l| format!("{l:.0}%"))
                        .unwrap_or_else(|| "0 B".into()),
                },
            };
            PeekProcess {
                pid: g.pid,
                name,
                metric_label,
                can_trim: false,
                protected_reason: None,
            }
        })
        .collect()
}

fn trim_single_process(pid: u32, name: &str) -> Result<String, String> {
    if let Some(reason) = classify_process_safety(pid, name) {
        return Err(format!("Blocked: {reason}"));
    }
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
            0,
            pid,
        )
    };
    if handle.is_null() {
        return Err(format!("Access denied ({name})"));
    }
    let ok = unsafe { EmptyWorkingSet(handle) };
    unsafe { CloseHandle(handle) };
    if ok != 0 {
        Ok(format!("Trimmed {name}"))
    } else {
        Err(format!("Trim failed ({name})"))
    }
}

fn mini_donut_tile(
    ui: &mut egui::Ui,
    donut_sz: f32,
    title: &str,
    sub: &str,
    tooltip: &str,
    ratio: f32,
    ring_col: Color32,
    center_txt: &str,
    selected: bool,
    click_tooltip: Option<&str>,
) -> bool {
    let pad_x = if ui.available_width() < 96.0 { 4 } else { 8 };
    let stroke_col = if selected { accent() } else { border() };
    let frame_resp = egui::Frame::new()
        .fill(bg_surface())
        .stroke(Stroke::new(if selected { 1.3 } else { 1.0 }, stroke_col))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(pad_x, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                donut_gauge(ui, donut_sz, ratio, ring_col, center_txt);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(title)
                        .size(12.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.add(
                    egui::Label::new(RichText::new(sub).size(10.0).color(text_muted())).truncate(),
                )
                .on_hover_text(tooltip);
            });
        });
    if let Some(tip) = click_tooltip {
        let click = frame_resp
            .response
            .interact(Sense::click())
            .on_hover_text(tip);
        if click.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        click.clicked()
    } else {
        false
    }
}

struct WideTileAction<'a> {
    btn_label: &'a str,
    btn_style: BtnStyle,
    btn_enabled: bool,
    btn_tooltip: &'a str,
    status: Option<(&'a str, bool)>,
}

fn wide_donut_tile(
    ui: &mut egui::Ui,
    donut_sz: f32,
    icon: NavIcon,
    title: &str,
    value: &str,
    detail: &str,
    ratio: f32,
    ring_col: Color32,
    center_txt: &str,
    selected: bool,
    donut_tooltip: &str,
    action: Option<WideTileAction<'_>>,
) -> (bool, bool) {
    let mut donut_clicked = false;
    let mut action_clicked = false;
    let stroke_col = if selected { accent() } else { border() };
    egui::Frame::new()
        .fill(bg_surface())
        .stroke(Stroke::new(if selected { 1.3 } else { 1.0 }, stroke_col))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let d_resp = ui
                    .scope(|ui| {
                        donut_gauge(ui, donut_sz, ratio, ring_col, center_txt);
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_text(donut_tooltip);
                if d_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                donut_clicked = d_resp.clicked();

                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        icon_circle(ui, 16.0, icon, ring_col);
                        ui.label(
                            RichText::new(title)
                                .size(11.5)
                                .strong()
                                .color(text_primary()),
                        );
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(value)
                                .size(11.5)
                                .strong()
                                .color(text_primary()),
                        )
                        .truncate(),
                    )
                    .on_hover_text(value);
                    ui.add(
                        egui::Label::new(RichText::new(detail).size(10.0).color(text_muted()))
                            .truncate(),
                    );
                });
            });
            if let Some(act) = action {
                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    if styled_btn(
                        ui,
                        act.btn_label,
                        act.btn_style,
                        act.btn_enabled,
                        20.0,
                        10.5,
                        6,
                    )
                    .on_hover_text(act.btn_tooltip)
                    .clicked()
                    {
                        action_clicked = true;
                    }
                    if let Some((msg, is_err)) = act.status {
                        let col = if is_err { status_crit() } else { status_safe() };
                        ui.add(
                            egui::Label::new(RichText::new(msg).size(10.0).color(col)).truncate(),
                        )
                        .on_hover_text(msg);
                    }
                });
            }
        });
    (donut_clicked, action_clicked)
}

fn io_sparkline_card(
    ui: &mut egui::Ui,
    icon: NavIcon,
    title: &str,
    rates: &str,
    series: &[f32],
    color: Color32,
) {
    egui::Frame::new()
        .fill(bg_surface())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_circle(ui, 16.0, icon, color);
                ui.label(
                    RichText::new(title)
                        .size(11.5)
                        .strong()
                        .color(text_primary()),
                );
            });
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(
                    RichText::new(rates)
                        .size(10.5)
                        .monospace()
                        .color(text_muted()),
                )
                .truncate(),
            )
            .on_hover_text(rates);
            ui.add_space(4.0);
            mini_sparkline(ui, series, color, 24.0);
        });
}

fn push_io_history(history: &mut VecDeque<(u64, u64)>, sample: &Sample) {
    if sample.disk_read_bps.is_none()
        && sample.disk_write_bps.is_none()
        && sample.net_rx_bps.is_none()
        && sample.net_tx_bps.is_none()
    {
        return;
    }
    while history.len() >= IO_HISTORY_CAP {
        history.pop_front();
    }
    let disk_total = sample
        .disk_read_bps
        .unwrap_or(0)
        .saturating_add(sample.disk_write_bps.unwrap_or(0));
    let net_total = sample
        .net_rx_bps
        .unwrap_or(0)
        .saturating_add(sample.net_tx_bps.unwrap_or(0));
    history.push_back((disk_total, net_total));
}

fn opt_bps(bps: Option<u64>) -> String {
    bps.map(compact_bps).unwrap_or_else(|| "--".into())
}

fn compact_bps(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GB/s", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB/s", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB/s", b / KIB)
    } else {
        format!("{bytes} B/s")
    }
}

fn compact_gb(bytes: u64) -> String {
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{gb:.1} GB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_popup_renders_all_disk_filters_cleanly() {
        let mut app = TrayPopupApp::new_demo(None);
        let ctx = egui::Context::default();
        for (w, h) in [(330.0, 440.0), (POPUP_WIDTH, POPUP_HEIGHT), (680.0, 680.0)] {
            for filter in [
                PopupDiskFilter::Today,
                PopupDiskFilter::Week,
                PopupDiskFilter::Month,
                PopupDiskFilter::Year,
            ] {
                app.disk_filter = filter;
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(1.0);
                let mut out = ctx.run_ui(input, |ui| {
                    let ui_ctx = ui.ctx().clone();
                    app.render_contents(ui, &ui_ctx);
                });
                out.textures_delta.clear();
                assert!(
                    !out.shapes.is_empty(),
                    "empty render for {filter:?} at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn tray_popup_renders_all_process_peek_drawers_cleanly() {
        let mut app = TrayPopupApp::new_demo(None);
        let ctx = egui::Context::default();
        for (w, h) in [(330.0, 440.0), (POPUP_WIDTH, POPUP_HEIGHT)] {
            for peek in [
                ProcessPeekKind::Cpu,
                ProcessPeekKind::Ram,
                ProcessPeekKind::Vram,
            ] {
                app.process_peek = Some(peek);
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(w, h),
                    )),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(1.0);
                let mut out = ctx.run_ui(input, |ui| {
                    let ui_ctx = ui.ctx().clone();
                    app.render_contents(ui, &ui_ctx);
                });
                out.textures_delta.clear();
                assert!(
                    !out.shapes.is_empty(),
                    "empty render for {peek:?} at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn toggle_peek_toggles_and_switches_kind() {
        assert_eq!(
            toggle_peek(None, ProcessPeekKind::Cpu),
            Some(ProcessPeekKind::Cpu)
        );
        assert_eq!(
            toggle_peek(Some(ProcessPeekKind::Cpu), ProcessPeekKind::Cpu),
            None
        );
        assert_eq!(
            toggle_peek(Some(ProcessPeekKind::Cpu), ProcessPeekKind::Ram),
            Some(ProcessPeekKind::Ram)
        );
        assert_eq!(
            toggle_peek(Some(ProcessPeekKind::Ram), ProcessPeekKind::Vram),
            Some(ProcessPeekKind::Vram)
        );
        assert_eq!(
            toggle_peek(Some(ProcessPeekKind::Vram), ProcessPeekKind::Vram),
            None
        );
    }

    #[test]
    fn top_cpu_processes_sorts_and_limits_to_three() {
        let sample = Sample {
            processes: vec![
                Process {
                    pid: 10,
                    name: "low.exe".into(),
                    cpu: Some(1.2),
                },
                Process {
                    pid: 20,
                    name: "high.exe".into(),
                    cpu: Some(45.6),
                },
                Process {
                    pid: 30,
                    name: "none.exe".into(),
                    cpu: None,
                },
                Process {
                    pid: 40,
                    name: "mid.exe".into(),
                    cpu: Some(12.3),
                },
                Process {
                    pid: 50,
                    name: "top2.exe".into(),
                    cpu: Some(25.0),
                },
            ],
            ..Default::default()
        };
        let top = top_cpu_processes(&sample, 3);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].name, "high.exe");
        assert_eq!(top[0].metric_label, "45.6%");
        assert_eq!(top[1].name, "top2.exe");
        assert_eq!(top[2].name, "mid.exe");
    }

    #[test]
    fn top_vram_processes_resolves_names_and_sorts() {
        use crate::scanner::performance::GpuProcess;
        const MIB: u64 = 1024 * 1024;
        let sample = Sample {
            processes: vec![
                Process {
                    pid: 101,
                    name: "alpha.exe".into(),
                    cpu: None,
                },
                Process {
                    pid: 202,
                    name: "beta.exe".into(),
                    cpu: None,
                },
            ],
            adapters: vec![Adapter {
                id: 1,
                processes: vec![
                    GpuProcess {
                        pid: 101,
                        dedicated: Some(256 * MIB),
                        shared: None,
                        load: None,
                    },
                    GpuProcess {
                        pid: 303,
                        dedicated: Some(1024 * MIB),
                        shared: None,
                        load: None,
                    },
                    GpuProcess {
                        pid: 202,
                        dedicated: Some(512 * MIB),
                        shared: None,
                        load: None,
                    },
                    GpuProcess {
                        pid: 404,
                        dedicated: Some(64 * MIB),
                        shared: None,
                        load: None,
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let top = top_vram_processes(&sample, sample.adapters.first(), 3);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].pid, 303);
        assert_eq!(top[0].name, "PID 303");
        assert_eq!(top[1].name, "beta.exe");
        assert_eq!(top[2].name, "alpha.exe");
    }

    #[test]
    fn top_ram_processes_sorts_and_respects_safety() {
        const MIB: u64 = 1024 * 1024;
        let snap = RamSnapshot {
            processes: vec![
                ProcessRamInfo {
                    pid: 100,
                    name: "small.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 50 * MIB,
                    private_bytes: 0,
                    protected_reason: None,
                },
                ProcessRamInfo {
                    pid: 200,
                    name: "dwm.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 900 * MIB,
                    private_bytes: 0,
                    protected_reason: Some("Critical".into()),
                },
                ProcessRamInfo {
                    pid: 300,
                    name: "big.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 2048 * MIB,
                    private_bytes: 0,
                    protected_reason: None,
                },
                ProcessRamInfo {
                    pid: 400,
                    name: "med.exe".into(),
                    exe_path: String::new(),
                    working_set_bytes: 500 * MIB,
                    private_bytes: 0,
                    protected_reason: None,
                },
            ],
            ..Default::default()
        };
        let top = top_ram_processes(&snap, 3);
        assert_eq!(top.len(), 3);
        assert_eq!(top[0].name, "big.exe");
        assert!(top[0].can_trim);
        assert_eq!(top[1].name, "dwm.exe");
        assert!(!top[1].can_trim);
        assert_eq!(top[2].name, "med.exe");
        assert!(top[2].can_trim);
    }

    #[test]
    fn trim_single_process_blocks_protected_processes() {
        assert!(trim_single_process(4, "System").is_err());
        assert!(trim_single_process(999999, "csrss.exe").is_err());
        assert!(trim_single_process(std::process::id(), "self.exe").is_err());
    }

    #[test]
    fn io_history_caps_at_thirty_six_and_skips_empty_samples() {
        let mut history = VecDeque::new();
        push_io_history(&mut history, &Sample::default());
        assert!(history.is_empty());

        for i in 1..=45u64 {
            let sample = Sample {
                disk_read_bps: Some(i * 100),
                disk_write_bps: Some(i * 50),
                net_rx_bps: Some(i * 10),
                net_tx_bps: Some(i * 5),
                ..Default::default()
            };
            push_io_history(&mut history, &sample);
        }

        assert_eq!(history.len(), IO_HISTORY_CAP);
        assert_eq!(history.front(), Some(&(10 * 150, 10 * 15)));
        assert_eq!(history.back(), Some(&(45 * 150, 45 * 15)));
    }

    #[test]
    fn gpu_name_shortens_vendor_prefix_cleanly() {
        assert_eq!(short_gpu_name("NVIDIA GeForce RTX 5060 Ti"), "RTX 5060 Ti");
        assert_eq!(short_gpu_name("AMD Radeon RX 7900 XTX"), "RX 7900 XTX");
        assert_eq!(short_gpu_name("Custom GPU"), "Custom GPU");
    }
}
