pub mod apps_view;
pub mod duplicates_view;
pub mod files_view;
mod growth_view;
pub mod icons;
pub mod junk_view;
pub mod network_view;
pub mod overview;
mod performance_view;
pub mod preview;
pub mod ram_view;
pub mod services_view;
pub mod startup_view;
mod storage_view;
mod system_tools_view;
pub mod theme;
pub mod tray_popup;
mod usage_view;
mod zip_tools;
pub(crate) use zip_tools::open_password_popup;

use crate::models::{
    BackgroundItem, DriveInfo, DuplicateGroup, FolderSize, NetSnapshot, RamSnapshot, ScanMessage,
    ScanReport, StartupApp, StorageSnapshot, format_bytes,
};
use crate::scanner;
use crate::scanner::drives::list_drives;
use crate::scanner::ram::capture_ram_snapshot;
use crate::scanner::snapshot::{compute_folder_deltas, load_storage_snapshot};
use crate::scanner::startup::list_startup_apps;
use crate::ui::apps_view::{AppsViewState, render_apps_view};
use crate::ui::duplicates_view::{DuplicatesViewState, render_duplicates_view};
use crate::ui::files_view::{FilesViewState, render_files_view};
use crate::ui::junk_view::{JunkViewState, render_junk_view};
use crate::ui::network_view::{NetworkViewState, render_network_view};
use crate::ui::overview::render_overview;
use crate::ui::ram_view::{RamViewState, render_ram_view};
use crate::ui::services_view::{ServicesViewState, render_services_view};
use crate::ui::startup_view::{StartupViewState, render_startup_view};
use crate::ui::theme::{
    AppTheme, status_crit, status_safe, status_warn, text_dim,
    text_primary, ThemeMode, apply_app_theme, truncate_middle,
};
use egui::{RichText, Stroke};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Junk,
    Growth,
    Usage,
    SpaceGoal,
    Files,
    Duplicates,
    Apps,
    Ram,
    Performance,
    StorageSettings,
    StorageHistory,
    Net,
    Startup,
    Services,
    SystemTools,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Usage => "Disk Usage",
            Self::Junk => "Cleanup & Cache",
            Self::Files => "Heavy Files",
            Self::Duplicates => "Duplicates",
            Self::Growth => "Growth & Alerts",
            Self::SpaceGoal => "Space Goal",
            Self::Performance => "Hardware Monitor",
            Self::Ram => "RAM & Focus",
            Self::Apps => "Installed Apps",
            Self::Startup => "Startup Apps",
            Self::Services => "Background Tasks",
            Self::Net => "Network",
            Self::SystemTools => "Locksmith & WSL2",
            Self::StorageHistory => "Action History",
            Self::StorageSettings => "Settings",
        }
    }

    fn is_storage(self) -> bool {
        matches!(
            self,
            Self::Junk
                | Self::Growth
                | Self::Usage
                | Self::SpaceGoal
                | Self::Files
                | Self::Duplicates
                | Self::StorageSettings
                | Self::StorageHistory
        )
    }
}

pub struct DiskApp {
    drives: Vec<DriveInfo>,
    selected_drive: String,
    fast_mode: bool,
    folder_input: String,
    folder_scope: Option<PathBuf>,
    daily_scan: bool,
    daily_checked: Option<(PathBuf, bool, chrono::NaiveDate)>,
    growth_view: growth_view::GrowthView,
    usage_view: usage_view::UsageView,
    report: Option<ScanReport>,
    active_tab: Tab,
    scanning: bool,
    scan_phase: String,
    scan_percent: Option<u8>,
    scan_detail: String,
    scan_files_seen: u64,
    scan_bytes_seen: u64,
    scan_files_per_sec: u64,
    scan_started: Option<std::time::Instant>,
    storage_view: storage_view::StorageView,
    storage_refresh: Option<std::time::Instant>,
    audit_scope: Option<(PathBuf, bool)>,
    audit_loading: bool,
    audit_loading_started: Option<std::time::Instant>,
    showing_saved_scan: bool,
    scan_cancel: Option<Arc<AtomicBool>>,
    rx: Option<Receiver<ScanMessage>>,
    action_tx: Sender<ScanMessage>,
    action_rx: Receiver<ScanMessage>,
    action_busy: bool,
    action_percent: Option<u8>,
    action_started: Option<std::time::Instant>,
    action_status: Option<String>,
    cleaned_junk_paths: HashSet<PathBuf>,
    pending_folder_recycle: Option<PathBuf>,
    drill_stack: Vec<(PathBuf, Vec<FolderSize>)>,
    prev_snapshot: Option<StorageSnapshot>,
    folder_deltas: HashMap<PathBuf, i64>,
    alerts_dismissed: bool,
    junk_state: JunkViewState,
    files_state: FilesViewState,
    duplicates_groups: Vec<DuplicateGroup>,
    duplicates_state: DuplicatesViewState,
    apps_state: AppsViewState,
    ram_snapshot: RamSnapshot,
    ram_state: RamViewState,
    performance: performance_view::PerformanceView,
    net_snapshot: NetSnapshot,
    net_state: NetworkViewState,
    startup_apps: Vec<StartupApp>,
    startup_state: StartupViewState,
    background_items: Vec<BackgroundItem>,
    services_state: ServicesViewState,
    system_tools: system_tools_view::SystemToolsView,
    picked_scan_pending: bool,
    sidebar_compact: bool,
    app_theme: AppTheme,
    theme_applied: bool,
    overview_growth_tf: crate::scanner::growth::GrowthTimeframe,
    update_rx: Option<Receiver<crate::updater::UpdateEvent>>,
    update_checking: bool,
    update_checked_startup: bool,
    update_info: Option<crate::updater::ReleaseInfo>,
    show_changelog: bool,
    changelog_version: usize,
    update_downloading: bool,
    update_progress: Option<(u64, u64)>,
    update_staged: Option<PathBuf>,
    update_error: Option<String>,
    visual_audit: Option<VisualAudit>,
    spotlight: Option<preview::SpotlightTarget>,
    spotlight_status: Option<String>,
}

struct VisualAudit {
    dir: PathBuf,
    demo_mode: bool,
    step: usize,
    frames_on_step: u32,
    started_step: Option<std::time::Instant>,
    in_flight: Arc<AtomicBool>,
    done: bool,
}

impl DiskApp {
    pub(crate) fn open_cleanup_review(&mut self) {
        self.active_tab = Tab::Junk;
    }

    pub(crate) fn open_monitor_report(&mut self) {
        self.selected_drive = format!("{}:\\", crate::storage::preferences().monitor.drive);
        self.folder_scope = None;
        self.active_tab = Tab::Growth;
    }

    pub(crate) fn open_scan_path(&mut self, ctx: &egui::Context, dir: PathBuf) {
        if !dir.is_dir() {
            self.action_status = Some(format!("Scan target unavailable: {}", dir.display()));
            return;
        }
        if let Some(letter) = crate::storage::drive_letter(&dir) {
            self.selected_drive = format!("{letter}:\\");
        }
        self.active_tab = Tab::Usage;
        self.usage_view.invalidate();
        if self.scanning || self.action_busy {
            self.action_status =
                Some("A scan or cleanup is already running; stop it before starting a new scan.".into());
            return;
        }
        self.scan_specific_folder(ctx, dir);
    }
}

impl Default for DiskApp {
    fn default() -> Self {
        let drives = list_drives();
        let selected_drive = drives
            .first()
            .map(|d| format!("{}:\\", d.letter))
            .unwrap_or_else(|| r"C:\".to_string());
        let (action_tx, action_rx) = mpsc::channel();
        let ram_snapshot = capture_ram_snapshot();
        let startup_apps = list_startup_apps();

        Self {
            drives,
            selected_drive,
            folder_input: String::new(),
            folder_scope: None,
            daily_scan: false,
            daily_checked: None,
            growth_view: Default::default(),
            usage_view: Default::default(),
            fast_mode: true,
            report: None,
            active_tab: Tab::Overview,
            scanning: false,
            scan_phase: String::new(),
            scan_percent: None,
            scan_detail: String::new(),
            scan_files_seen: 0,
            scan_bytes_seen: 0,
            scan_files_per_sec: 0,
            scan_started: None,
            storage_view: Default::default(),
            storage_refresh: None,
            audit_scope: None,
            audit_loading: false,
            audit_loading_started: None,
            showing_saved_scan: false,
            scan_cancel: None,
            rx: None,
            action_tx,
            action_rx,
            action_busy: false,
            action_percent: None,
            action_started: None,
            action_status: None,
            cleaned_junk_paths: HashSet::new(),
            pending_folder_recycle: None,
            drill_stack: Vec::new(),
            prev_snapshot: None,
            folder_deltas: HashMap::new(),
            alerts_dismissed: false,
            junk_state: JunkViewState::default(),
            files_state: FilesViewState::default(),
            duplicates_groups: Vec::new(),
            duplicates_state: DuplicatesViewState::default(),
            apps_state: AppsViewState::default(),
            ram_snapshot,
            ram_state: RamViewState::default(),
            performance: Default::default(),
            net_snapshot: NetSnapshot::default(),
            net_state: NetworkViewState::default(),
            startup_apps,
            startup_state: StartupViewState::default(),
            background_items: Vec::new(),
            services_state: ServicesViewState::default(),
            system_tools: Default::default(),
            picked_scan_pending: false,
            sidebar_compact: false,
            app_theme: AppTheme::dark(),
            theme_applied: false,
            overview_growth_tf: crate::scanner::growth::GrowthTimeframe::Monthly,
            update_rx: None,
            update_checking: false,
            update_checked_startup: false,
            update_info: None,
            show_changelog: false,
            changelog_version: 0,
            update_downloading: false,
            update_progress: None,
            update_staged: None,
            update_error: None,
            visual_audit: None,
            spotlight: None,
            spotlight_status: None,
        }
    }
}

impl DiskApp {
    pub fn enable_visual_audit(&mut self, dir: PathBuf) {
        let _ = std::fs::create_dir_all(&dir);
        self.visual_audit = Some(VisualAudit {
            dir,
            demo_mode: false,
            step: 0,
            frames_on_step: 0,
            started_step: None,
            in_flight: Arc::new(AtomicBool::new(false)),
            done: false,
        });
    }

    pub fn enable_demo_screenshots(&mut self, dir: PathBuf) {
        use crate::models::{FolderSize, JunkItem, JunkRisk};
        let _ = std::fs::create_dir_all(&dir);

        const GIB: u64 = 1024 * 1024 * 1024;
        const MIB: u64 = 1024 * 1024;
        let drives = vec![
            DriveInfo {
                letter: "C".into(),
                root: PathBuf::from(r"C:\"),
                label: "Local Disk".into(),
                total_bytes: 930 * GIB,
                free_bytes: 318 * GIB,
                used_bytes: 612 * GIB,
            },
            DriveInfo {
                letter: "D".into(),
                root: PathBuf::from(r"D:\"),
                label: "Projects".into(),
                total_bytes: 930 * GIB,
                free_bytes: 520 * GIB,
                used_bytes: 410 * GIB,
            },
        ];

        let top_folders = vec![
            FolderSize {
                name: "Users".into(),
                path: PathBuf::from(r"C:\Users"),
                size_bytes: 248 * GIB,
                file_count: 1_420_310,
            },
            FolderSize {
                name: "Program Files".into(),
                path: PathBuf::from(r"C:\Program Files"),
                size_bytes: 118 * GIB,
                file_count: 384_200,
            },
            FolderSize {
                name: "Projects".into(),
                path: PathBuf::from(r"C:\Projects"),
                size_bytes: 96 * GIB,
                file_count: 412_850,
            },
            FolderSize {
                name: "Games".into(),
                path: PathBuf::from(r"C:\Games"),
                size_bytes: 84 * GIB,
                file_count: 92_410,
            },
            FolderSize {
                name: "ProgramData".into(),
                path: PathBuf::from(r"C:\ProgramData"),
                size_bytes: 34 * GIB,
                file_count: 145_600,
            },
            FolderSize {
                name: "Windows".into(),
                path: PathBuf::from(r"C:\Windows"),
                size_bytes: 32 * GIB,
                file_count: 189_240,
            },
        ];

        let junk_items = vec![
            JunkItem {
                name: "uv Python Cache".into(),
                category: "Dev Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\AppData\Local\uv\cache"),
                size_bytes: 18 * GIB + 410 * MIB,
                file_count: 142_310,
                risk: JunkRisk::Safe,
                description: "Cached Python wheels and archives".into(),
                selected: true,
            },
            JunkItem {
                name: "Ollama Local Models".into(),
                category: "AI Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\.ollama\models"),
                size_bytes: 14 * GIB + 205 * MIB,
                file_count: 12,
                risk: JunkRisk::Review,
                description: "Local LLM model weights".into(),
                selected: false,
            },
            JunkItem {
                name: "npm Cache".into(),
                category: "Dev Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\AppData\Local\npm-cache"),
                size_bytes: 9 * GIB + 820 * MIB,
                file_count: 54_120,
                risk: JunkRisk::Safe,
                description: "Node package tarball cache".into(),
                selected: true,
            },
            JunkItem {
                name: "Cargo Target Cache".into(),
                category: "Dev Bloat".into(),
                path: PathBuf::from(r"C:\Users\Developer\Projects\workspace\target"),
                size_bytes: 7 * GIB + 615 * MIB,
                file_count: 9_420,
                risk: JunkRisk::Review,
                description: "Compiled Rust build artifacts".into(),
                selected: false,
            },
            JunkItem {
                name: "User Temp Files".into(),
                category: "System Temp".into(),
                path: PathBuf::from(r"C:\Users\Developer\AppData\Local\Temp"),
                size_bytes: 6 * GIB + 410 * MIB,
                file_count: 18_940,
                risk: JunkRisk::Safe,
                description: "Temporary files safe to clean".into(),
                selected: true,
            },
            JunkItem {
                name: "HuggingFace Hub Cache".into(),
                category: "AI Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\.cache\huggingface"),
                size_bytes: 5 * GIB + 205 * MIB,
                file_count: 64,
                risk: JunkRisk::Review,
                description: "Downloaded model checkpoints".into(),
                selected: false,
            },
            JunkItem {
                name: "NVIDIA DXCache".into(),
                category: "GPU Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\AppData\Local\NVIDIA\DXCache"),
                size_bytes: 4 * GIB + 102 * MIB,
                file_count: 285,
                risk: JunkRisk::Safe,
                description: "Rebuilt automatically by GPU driver".into(),
                selected: true,
            },
            JunkItem {
                name: "Gradle Cache".into(),
                category: "Dev Cache".into(),
                path: PathBuf::from(r"C:\Users\Developer\.gradle\caches"),
                size_bytes: 3 * GIB + 920 * MIB,
                file_count: 31_400,
                risk: JunkRisk::Safe,
                description: "Cached JVM and Android dependencies".into(),
                selected: true,
            },
        ];

        self.drives = drives.clone();
        self.selected_drive = r"C:\".into();
        self.fast_mode = true;
        self.folder_scope = None;
        self.alerts_dismissed = true;
        self.audit_scope = Some((PathBuf::from(r"C:\"), true));
        self.audit_loading = false;
        self.showing_saved_scan = false;
        self.performance.set_demo_sample();
        self.growth_view.set_demo_series();
        self.report = Some(ScanReport {
            drives,
            scanned_drive: r"C:\".into(),
            junk_items,
            top_folders,
            total_scanned_files: 2_644_610,
            total_scanned_bytes: 612 * GIB,
            skipped_entries: 42,
            duration_secs: 4.8,
            scanned_at: Some(chrono::Local::now()),
            fast_scan: Some(true),
            ..Default::default()
        });

        self.usage_view.load_demo_data(
            PathBuf::from(r"C:\"),
            PathBuf::from(r"C:\Users\Developer\Projects"),
            vec![
                PathBuf::from(r"C:\"),
                PathBuf::from(r"C:\Users\Developer"),
            ],
            vec![
                (PathBuf::from(r"C:\Users\Developer\Projects\rust-workspace"), 34 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\ai-models"), 22 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\web-dashboard"), 14 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\docker-volumes"), 11 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\android-sdk"), 8 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\media-assets"), 5 * GIB, true),
                (PathBuf::from(r"C:\Users\Developer\Projects\game-builds"), 2 * GIB, true),
            ],
            vec![
                ("rlib".into(), 18 * GIB, 2_431),
                ("safetensors".into(), 16 * GIB, 24),
                ("pack".into(), 9 * GIB, 116),
                ("pdb".into(), 6 * GIB, 312),
                ("wasm".into(), 3 * GIB, 870),
            ],
            96 * GIB,
            412_850,
        );

        self.visual_audit = Some(VisualAudit {
            dir,
            demo_mode: true,
            step: 0,
            frames_on_step: 0,
            started_step: None,
            in_flight: Arc::new(AtomicBool::new(false)),
            done: false,
        });
    }

    fn step_visual_audit(&mut self, ctx: &egui::Context) {
        const SHOTS: [(&str, Tab, f32, f32, ThemeMode); 28] = [
            ("01_overview_wide_dark.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Dark),
            ("02_usage_wide_dark.png", Tab::Usage, 1280.0, 740.0, ThemeMode::Dark),
            ("03_junk_wide_dark.png", Tab::Junk, 1280.0, 740.0, ThemeMode::Dark),
            ("04_performance_wide_dark.png", Tab::Performance, 1280.0, 740.0, ThemeMode::Dark),
            ("05_ram_wide_dark.png", Tab::Ram, 1280.0, 740.0, ThemeMode::Dark),
            ("06_tools_wide_dark.png", Tab::SystemTools, 1280.0, 740.0, ThemeMode::Dark),
            ("07_growth_wide_dark.png", Tab::Growth, 1280.0, 740.0, ThemeMode::Dark),
            ("08_files_wide_dark.png", Tab::Files, 1280.0, 740.0, ThemeMode::Dark),
            ("09_overview_narrow_dark.png", Tab::Overview, 760.0, 620.0, ThemeMode::Dark),
            ("10_usage_narrow_dark.png", Tab::Usage, 760.0, 620.0, ThemeMode::Dark),
            ("11_overview_wide_light.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Light),
            ("12_progress_wide_dark.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Dark),
            ("13_settings_wide_dark.png", Tab::StorageSettings, 1280.0, 740.0, ThemeMode::Dark),
            ("14_usage_wide_light.png", Tab::Usage, 1280.0, 740.0, ThemeMode::Light),
            ("15_junk_wide_light.png", Tab::Junk, 1280.0, 740.0, ThemeMode::Light),
            ("16_performance_wide_light.png", Tab::Performance, 1280.0, 740.0, ThemeMode::Light),
            ("17_growth_wide_light.png", Tab::Growth, 1280.0, 740.0, ThemeMode::Light),
            ("18_settings_wide_light.png", Tab::StorageSettings, 1280.0, 740.0, ThemeMode::Light),
            ("19_overview_folders_wide.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Dark),
            ("20_overview_folders_medium.png", Tab::Overview, 960.0, 740.0, ThemeMode::Light),
            ("21_overview_folders_compact.png", Tab::Overview, 420.0, 620.0, ThemeMode::Dark),
            ("22_usage_compact.png", Tab::Usage, 420.0, 620.0, ThemeMode::Dark),
            ("23_files_compact.png", Tab::Files, 420.0, 620.0, ThemeMode::Dark),
            ("24_cleanup_compact.png", Tab::Junk, 420.0, 620.0, ThemeMode::Light),
            ("25_ram_compact.png", Tab::Ram, 420.0, 620.0, ThemeMode::Dark),
            ("26_settings_compact.png", Tab::StorageSettings, 420.0, 620.0, ThemeMode::Dark),
            ("27_performance_compact.png", Tab::Performance, 420.0, 620.0, ThemeMode::Dark),
            ("28_tools_compact.png", Tab::SystemTools, 420.0, 620.0, ThemeMode::Light),
        ];
        const DEMO_SHOTS: [(&str, Tab, f32, f32, ThemeMode); 5] = [
            ("overview-dark.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Dark),
            ("overview-light.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Light),
            ("overview-progress.png", Tab::Overview, 1280.0, 740.0, ThemeMode::Dark),
            ("disk-usage.png", Tab::Usage, 1280.0, 740.0, ThemeMode::Dark),
            ("cleanup-cache.png", Tab::Junk, 1280.0, 740.0, ThemeMode::Dark),
        ];

        let Some(ref mut audit) = self.visual_audit else {
            return;
        };
        if audit.done {
            return;
        }
        if audit.in_flight.load(Ordering::Acquire) {
            ctx.request_repaint();
            return;
        }
        let shots: &[(&str, Tab, f32, f32, ThemeMode)] = if audit.demo_mode {
            &DEMO_SHOTS
        } else {
            &SHOTS
        };
        if audit.step >= shots.len() {
            self.scanning = false;
            self.scan_percent = None;
            self.scan_detail.clear();
            self.scan_started = None;
            self.action_busy = false;
            self.action_percent = None;
            self.action_status = None;
            audit.done = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let (filename, tab, w, h, mode) = shots[audit.step];
        let is_progress_shot = if audit.demo_mode {
            audit.step == 2
        } else {
            audit.step == 11
        };
        if audit.frames_on_step == 0 {
            audit.started_step = Some(std::time::Instant::now());
            self.active_tab = tab;
            if self.app_theme.mode != mode {
                self.app_theme = match mode {
                    ThemeMode::Dark => AppTheme::dark(),
                    ThemeMode::Light => AppTheme::light(),
                };
                apply_app_theme(ctx, &self.app_theme);
            }
            if is_progress_shot {
                self.scanning = true;
                self.scan_phase = "Fast Scan".into();
                self.scan_percent = Some(47);
                self.scan_bytes_seen = 356 * (1 << 30);
                self.scan_files_seen = 1_842_100;
                self.scan_files_per_sec = 92_105;
                self.scan_detail = r"C:\Users\Developer\AppData\Local\uv\cache".into();
                self.scan_started = Some(
                    std::time::Instant::now() - std::time::Duration::from_secs(19),
                );
                self.action_busy = true;
                self.action_percent = Some(64);
                self.action_status = Some("Cleaning [2/4] npm-cache: 46/72...".into());
            } else {
                self.scanning = false;
                self.scan_percent = None;
                self.scan_detail.clear();
                self.scan_started = None;
                self.action_busy = false;
                self.action_percent = None;
                self.action_status = None;
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
        }

        audit.frames_on_step += 1;
        let elapsed_ms = audit.started_step.map_or(0, |t| t.elapsed().as_millis());
        let data_pending = if is_progress_shot {
            false
        } else if audit.demo_mode {
            tab == Tab::Overview && self.performance.sample.sampled_at.is_none() && elapsed_ms < 2500
        } else {
            match tab {
                Tab::Usage => self.usage_view.is_busy(),
                Tab::Growth => self.growth_view.is_busy(),
                Tab::SystemTools => self.system_tools.is_busy(),
                Tab::Performance => self.performance.sample.sampled_at.is_none() || elapsed_ms < 1200,
                _ => self.audit_loading,
            }
        };
        let ready = audit.frames_on_step >= 12 && (!data_pending || elapsed_ms >= 5000);
        if ready {
            let out_path = audit.dir.join(filename);
            let flag = Arc::clone(&audit.in_flight);
            flag.store(true, Ordering::Release);
            let ctx_cb = ctx.clone();
            ctx.request_screenshot(move |img| {
                let _ = write_rgba_png(&out_path, &img);
                flag.store(false, Ordering::Release);
                ctx_cb.request_repaint();
            });
            audit.step += 1;
            audit.frames_on_step = 0;
        }
        ctx.request_repaint();
    }
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

pub(crate) fn write_rgba_png(path: &std::path::Path, image: &egui::ColorImage) -> std::io::Result<()> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;

    let [w, h] = image.size;
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for y in 0..h {
        raw.push(0);
        let row = &image.pixels[y * w..(y + 1) * w];
        for p in row {
            raw.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
        }
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw)?;
    let idat = enc.finish()?;

    let mut png = Vec::with_capacity(idat.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &idat);
    png_chunk(&mut png, b"IEND", &[]);
    std::fs::write(path, png)
}

impl DiskApp {
    fn scan_specific_folder(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.folder_input = folder.display().to_string();
        self.folder_scope = Some(folder);
        self.drill_stack.clear();
        self.trigger_scan(ctx);
    }

    fn resolve_usage_preview(&mut self, path: PathBuf, bytes: u64, folder: bool) -> (PathBuf, u64, bool, bool) {
        if let Some(vault) = zip_tools::existing_locked_replacement(&path) {
            let size = std::fs::metadata(&vault).map_or(0, |meta| meta.len());
            self.usage_view.replace_locked_path(&path, vault.clone(), size);
            (vault, size, false, true)
        } else {
            (path, bytes, folder, false)
        }
    }

    fn scan_target(&self) -> PathBuf {
        self.folder_scope
            .clone()
            .unwrap_or_else(|| PathBuf::from(&self.selected_drive))
    }

    fn scan_label(&self) -> &'static str {
        if self.folder_scope.is_some() {
            "Scan Folder"
        } else {
            "Scan Drive"
        }
    }

    fn prompt_scan(&mut self, ui: &mut egui::Ui, reason: &str) {
        if !self.audit_loading
            && !self.scanning
            && scan_prompt(ui, reason, self.scan_label(), !self.action_busy)
        {
            self.trigger_scan(ui.ctx());
        }
    }

    fn trigger_scan(&mut self, ctx: &egui::Context) {
        if self.scanning || self.action_busy {
            return;
        }
        let root = self.scan_target();
        if !root.is_dir() {
            self.action_status = Some(format!("Location unavailable: {}", root.display()));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let scope = (root.clone(), self.fast_mode);
        self.showing_saved_scan = self.audit_scope.as_ref() == Some(&scope)
            && self
                .report
                .as_ref()
                .is_some_and(|report| report.scanned_at.is_some());
        self.audit_scope = Some(scope);
        self.audit_loading = false;
        self.rx = Some(rx);
        self.scan_cancel = Some(Arc::clone(&cancel));
        self.scanning = true;
        self.scan_phase = "Initializing".to_string();
        self.scan_percent = Some(0);
        self.scan_detail = format!("Preparing scan on {}", root.display());
        self.scan_files_seen = 0;
        self.scan_bytes_seen = 0;
        self.scan_files_per_sec = 0;
        self.scan_started = Some(std::time::Instant::now());
        self.action_status = None;
        self.junk_state.confirm_clean = false;
        self.cleaned_junk_paths.clear();
        self.drill_stack.clear();
        self.prev_snapshot = if self.folder_scope.is_none() {
            load_storage_snapshot(&self.selected_drive)
        } else {
            None
        };
        self.folder_deltas.clear();

        if !self.showing_saved_scan {
            self.report = Some(ScanReport {
                drives: self.drives.clone(),
                scanned_drive: root.display().to_string(),
                ..Default::default()
            });
        }

        let previous_bytes = self
            .report
            .as_ref()
            .filter(|_| self.showing_saved_scan)
            .filter(|report| report.fast_scan == Some(self.fast_mode))
            .map(|report| report.total_scanned_bytes);
        scanner::start_scan(
            root,
            self.fast_mode,
            previous_bytes,
            cancel,
            tx,
            ctx.clone(),
        );
    }

    fn handle_message(&mut self, msg: ScanMessage) -> bool {
        match msg {
            ScanMessage::Progress {
                phase,
                detail,
                files_seen,
                bytes_seen,
                files_per_sec,
                percent,
            } => {
                self.scan_percent = Some(self.scan_percent.unwrap_or(0).max(percent.min(99)));
                self.scan_phase = phase;
                self.scan_detail = detail;
                self.scan_files_seen = files_seen;
                self.scan_bytes_seen = bytes_seen;
                self.scan_files_per_sec = files_per_sec;

                false
            }
            ScanMessage::AppsReady(apps) => {
                if self.showing_saved_scan {
                    return false;
                }
                if let Some(ref mut rep) = self.report {
                    rep.installed_apps = apps;
                }
                false
            }
            ScanMessage::JunkReady(known_junk) => {
                if self.showing_saved_scan {
                    return false;
                }
                if let Some(ref mut rep) = self.report {
                    let mut dev: Vec<_> = rep
                        .junk_items
                        .iter()
                        .filter(|j| j.category == "Dev Bloat")
                        .cloned()
                        .collect();
                    let mut combined = known_junk;
                    combined.append(&mut dev);
                    combined.retain(|j| !self.cleaned_junk_paths.contains(&j.path));
                    combined.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    rep.junk_items = combined;
                }
                false
            }
            ScanMessage::DriveSnapshot {
                heavy_files,
                top_folders,
                dev_bloat,
                total_files,
                total_bytes,
                skipped_entries,
            } => {
                if self.showing_saved_scan {
                    return false;
                }
                if let Some(ref mut rep) = self.report {
                    rep.heavy_files = heavy_files;
                    rep.top_folders = top_folders;
                    rep.total_scanned_files = total_files;
                    rep.total_scanned_bytes = total_bytes;
                    rep.skipped_entries = skipped_entries;

                    let mut known: Vec<_> = rep
                        .junk_items
                        .iter()
                        .filter(|j| j.category != "Dev Bloat")
                        .cloned()
                        .collect();
                    known.extend(dev_bloat);
                    known.retain(|j| !self.cleaned_junk_paths.contains(&j.path));
                    known.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    rep.junk_items = known;
                }
                false
            }
            ScanMessage::Completed(mut report, history_error) => {
                self.growth_view.invalidate();
                self.usage_view.invalidate();
                let completed = report.scanned_at.is_some();
                let kept = self.showing_saved_scan && !completed;
                if completed {
                    self.scan_percent = Some(100);
                    self.scan_phase = "Scan complete".into();
                } else {
                    self.scan_phase = "Scan stopped".into();
                    self.action_status = Some("Scan stopped · partial results".into());
                }
                self.showing_saved_scan = false;
                if history_error.is_some() {
                    self.action_status = history_error;
                }
                self.drives = report.drives.clone();
                report
                    .junk_items
                    .retain(|j| !self.cleaned_junk_paths.contains(&j.path));
                if let Some(ref prev) = self.prev_snapshot {
                    self.folder_deltas = compute_folder_deltas(&report, prev);
                }
                if kept {
                    self.action_status = Some("Scan stopped · showing the saved report".into());
                } else {
                    self.report = Some(report);
                }
                self.scan_started = None;
                self.storage_view.changed();
                if let Some(at) = self.report.as_ref().and_then(|report| report.scanned_at) {
                    self.action_status
                        .get_or_insert_with(|| format!("History saved · {}", at.format("%H:%M")));
                }
                self.scanning = false;
                self.scan_cancel = None;
                true
            }
            ScanMessage::RamUpdated(snap) => {
                self.ram_snapshot = snap;
                false
            }
            ScanMessage::NetUpdated(snap) => {
                self.net_snapshot = snap;
                self.net_state.in_flight = false;
                false
            }
            ScanMessage::StartupUpdated(list) => {
                self.startup_apps = list;
                false
            }
            ScanMessage::DrillReady { path, folders } => {
                self.action_busy = false;
                self.action_percent = None;
                self.action_started = None;
                self.action_status = None;
                self.drill_stack.push((path, folders));
                false
            }
            ScanMessage::DuplicatesProgress { progress, detail } => {
                self.duplicates_state.progress = progress.clamp(0.0, 1.0);
                self.duplicates_state.progress_text = detail;
                false
            }
            ScanMessage::DuplicatesReady(groups) => {
                self.duplicates_state.scanning = false;
                self.duplicates_state.progress = 1.0;
                self.duplicates_state.progress_text.clear();
                self.duplicates_state.cancel_flag = None;
                self.duplicates_groups = groups;
                false
            }
            ScanMessage::BackgroundReady(items) => {
                self.background_items = items;
                false
            }
            ScanMessage::ActionProgress { percent, detail } => {
                self.action_busy = true;
                if self.action_started.is_none() {
                    self.action_started = Some(std::time::Instant::now());
                }
                self.action_percent = Some(percent.min(99));
                self.action_status = Some(detail);
                false
            }
            ScanMessage::StorageProgress(message) => {
                self.action_busy = true;
                if self.action_started.is_none() {
                    self.action_started = Some(std::time::Instant::now());
                }
                self.action_status = Some(message);
                false
            }
            ScanMessage::StorageSavedReport(root, fast, result) => {
                if !self.scanning && self.audit_scope.as_ref() == Some(&(root, fast)) {
                    self.audit_loading = false;
                    self.audit_loading_started = None;
                    match result {
                        Ok(report) => {
                            self.report = report;
                            self.drill_stack.clear();
                        }
                        Err(err) => {
                            self.action_status = Some(format!("Saved scan unavailable: {err}"))
                        }
                    }
                }
                false
            }
            ScanMessage::StorageDrives(drives) => {
                self.drives = drives;
                false
            }
            ScanMessage::FolderPicked(path) => {
                self.folder_input = path.display().to_string();
                self.folder_scope = Some(path);
                self.picked_scan_pending = true;
                false
            }
            ScanMessage::ActionFinished {
                message,
                freed_bytes,
                updated_drives,
                updated_junk,
                removed_file,
                removed_folder,
                updated_apps,
            } => {
                self.storage_view.changed();
                self.action_busy = false;
                self.action_percent = None;
                self.action_started = None;
                self.action_status = Some(message);
                self.drives = updated_drives.clone();

                if let Some(ref mut rep) = self.report {
                    rep.drives = updated_drives;
                    rep.total_scanned_bytes = rep.total_scanned_bytes.saturating_sub(freed_bytes);

                    if let Some(junk_updates) = updated_junk {
                        for (path, rem_bytes, rem_files) in junk_updates {
                            if rem_bytes == 0 && rem_files == 0 {
                                self.cleaned_junk_paths.insert(path.clone());
                                rep.junk_items.retain(|j| j.path != path);
                            } else if let Some(item) =
                                rep.junk_items.iter_mut().find(|j| j.path == path)
                            {
                                item.size_bytes = rem_bytes;
                                item.file_count = rem_files;
                                item.selected = false;
                            }
                        }
                        rep.junk_items
                            .retain(|j| j.size_bytes > 0 || j.file_count > 0);
                        rep.junk_items
                            .sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    }

                    if let Some(ref fpath) = removed_file {
                        self.usage_view.prune_deleted_path(fpath);
                        for grp in &mut self.duplicates_groups {
                            grp.files.retain(|f| f.path != *fpath);
                            grp.wasted_bytes = grp
                                .size_bytes
                                .saturating_mul((grp.files.len() as u64).saturating_sub(1));
                        }
                        self.duplicates_groups.retain(|g| g.files.len() >= 2);
                        rep.heavy_files.retain(|f| f.path != *fpath);
                        for (_, drilled) in &mut self.drill_stack {
                            for folder in drilled.iter_mut() {
                                if fpath.starts_with(&folder.path) {
                                    folder.size_bytes =
                                        folder.size_bytes.saturating_sub(freed_bytes);
                                    folder.file_count = folder.file_count.saturating_sub(1);
                                }
                            }
                        }
                        for folder in &mut rep.top_folders {
                            if fpath.starts_with(&folder.path) {
                                folder.size_bytes = folder.size_bytes.saturating_sub(freed_bytes);
                                folder.file_count = folder.file_count.saturating_sub(1);
                            }
                        }
                        rep.top_folders
                            .sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
                    }

                    if let Some(ref dpath) = removed_folder {
                        self.usage_view.prune_deleted_path(dpath);
                        for (_, drilled) in &mut self.drill_stack {
                            drilled.retain(|f| f.path != *dpath);
                        }
                        rep.top_folders.retain(|f| f.path != *dpath);
                        rep.heavy_files.retain(|f| !f.path.starts_with(dpath));
                        rep.junk_items.retain(|j| !j.path.starts_with(dpath));
                    }

                    if let Some(apps) = updated_apps {
                        rep.installed_apps = apps;
                    }
                }
                false
            }
            ScanMessage::Error(err) => {
                self.scan_phase = "Scan failed".to_string();
                self.action_status = Some(err.clone());
                self.scan_detail = err;
                self.scanning = false;
                self.scan_cancel = None;
                true
            }
        }
    }

    fn poll_channels(&mut self) {
        let mut scan_msgs = Vec::new();
        if let Some(ref rx) = self.rx {
            while let Ok(msg) = rx.try_recv() {
                scan_msgs.push(msg);
            }
        }
        let mut finished = false;
        for msg in scan_msgs {
            if self.handle_message(msg) {
                finished = true;
            }
        }
        if finished {
            self.rx = None;
        }

        let mut action_msgs = Vec::new();
        while let Ok(msg) = self.action_rx.try_recv() {
            action_msgs.push(msg);
        }
        for msg in action_msgs {
            self.handle_message(msg);
        }

        let mut upd_msgs = Vec::new();
        if let Some(ref rx) = self.update_rx {
            while let Ok(ev) = rx.try_recv() {
                upd_msgs.push(ev);
            }
        }
        for ev in upd_msgs {
            match ev {
                crate::updater::UpdateEvent::CheckDone(res) => {
                    self.update_checking = false;
                    self.update_rx = None;
                    match res {
                        Ok(info) => {
                            self.update_error = None;
                            self.update_info = Some(info);
                        }
                        Err(e) => self.update_error = Some(e),
                    }
                }
                crate::updater::UpdateEvent::DownloadProgress { downloaded, total } => {
                    self.update_progress = Some((downloaded, total));
                }
                crate::updater::UpdateEvent::DownloadReady(path) => {
                    self.update_downloading = false;
                    self.update_rx = None;
                    self.update_staged = Some(path);
                    self.update_error = None;
                }
                crate::updater::UpdateEvent::DownloadFailed(e) => {
                    self.update_downloading = false;
                    self.update_rx = None;
                    self.update_error = Some(e);
                }
            }
        }
    }

    fn trigger_update_check(&mut self, ctx: &egui::Context) {
        if self.update_checking || self.update_downloading {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        self.update_checking = true;
        self.update_error = None;
        crate::updater::spawn_check(tx, ctx.clone());
    }

    fn trigger_update_download(&mut self, info: crate::updater::ReleaseInfo, ctx: &egui::Context) {
        if self.update_checking || self.update_downloading {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        self.update_downloading = true;
        self.update_staged = None;
        self.update_progress = Some((0, info.asset_size));
        self.update_error = None;
        crate::updater::spawn_download(info, tx, ctx.clone());
    }

    fn render_about_and_updates(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                theme::icon_circle(ui, 26.0, icons::NavIcon::DiskUsage, theme::accent());
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Updates & Creator")
                        .size(15.0)
                        .strong()
                        .color(text_primary()),
                );
                theme::status_badge(
                    ui,
                    &format!("v{}", crate::updater::CURRENT_VERSION),
                    theme::accent(),
                );
                theme::status_badge(ui, "MIT", theme::text_muted());

                let check_busy = self.update_checking || self.update_downloading;
                if theme::toolbar_btn(
                    ui,
                    if self.update_checking {
                        "Checking..."
                    } else {
                        "Check for Updates"
                    },
                    theme::BtnStyle::Ghost,
                    !check_busy,
                )
                .clicked()
                {
                    self.trigger_update_check(ctx);
                }
                if let Some(ref staged) = self.update_staged.clone() {
                    if theme::toolbar_btn(ui, "Install & Restart", theme::BtnStyle::Safe, true)
                        .on_hover_text("Replace current executable and relaunch DiskManagement")
                        .clicked()
                    {
                        match crate::updater::apply_staged_update(staged) {
                            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                            Err(e) => {
                                self.update_error = Some(format!("Could not launch updater: {e}"));
                            }
                        }
                    }
                } else if let Some(ref info) = self.update_info.clone()
                    && info.is_newer
                    && info.asset_url.is_some()
                    && theme::toolbar_btn(
                        ui,
                        &format!("Download & Update ({})", info.tag),
                        theme::BtnStyle::Primary,
                        !self.update_downloading,
                    )
                    .clicked()
                {
                    self.trigger_update_download(info.clone(), ctx);
                }
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Created by").size(12.0).color(theme::text_muted()));
                ui.label(
                    RichText::new(crate::updater::APP_AUTHOR)
                        .size(12.5)
                        .strong()
                        .color(text_primary()),
                );
                ui.label(RichText::new("· GitHub:").size(12.0).color(theme::text_muted()));
                let profile = ui
                    .add(
                        egui::Label::new(
                            RichText::new("github.com/vanszas")
                                .size(12.0)
                                .strong()
                                .color(theme::accent()),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text(crate::updater::GITHUB_PROFILE_URL);
                if profile.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if profile.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(crate::updater::GITHUB_PROFILE_URL));
                }

                let repo = ui
                    .add(
                        egui::Label::new(
                            RichText::new("Repository ↗")
                                .size(12.0)
                                .color(theme::accent()),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text(crate::updater::GITHUB_REPO_URL);
                if repo.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if repo.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(crate::updater::GITHUB_REPO_URL));
                }

                let rel_url = self
                    .update_info
                    .as_ref()
                    .map(|r| r.html_url.as_str())
                    .unwrap_or(crate::updater::GITHUB_RELEASES_URL);
                let rel_link = ui
                    .add(
                        egui::Label::new(
                            RichText::new("Releases ↗")
                                .size(12.0)
                                .color(theme::text_muted()),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text(rel_url);
                if rel_link.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if rel_link.clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(rel_url));
                }
            });

            ui.add_space(6.0);
            if theme::toolbar_btn(ui, "View changelog", theme::BtnStyle::Secondary, true)
                .clicked()
            {
                self.changelog_version = 0;
                self.show_changelog = true;
            }

            if theme::toolbar_btn(ui, "Add desktop shortcut", theme::BtnStyle::Secondary, true).clicked() {
                self.action_status = Some(match crate::shell_integration::create_desktop_shortcut() {
                    Ok(path) => format!("Desktop shortcut ready: {}", path.display()),
                    Err(err) => format!("Could not add desktop shortcut: {err}"),
                });
            }

            if self.update_downloading {
                let (done, total) = self.update_progress.unwrap_or((0, 0));
                let pct = if total > 0 {
                    ((done as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
                } else {
                    0
                };
                let detail = if total > 0 {
                    format!("{} / {}", format_bytes(done), format_bytes(total))
                } else {
                    format!("{}...", format_bytes(done))
                };
                ui.add_space(6.0);
                theme::loading_bar(ui, pct, "Downloading update", Some(&detail));
            } else if let Some(ref staged) = self.update_staged {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Verified SHA-256 & PE signature ready: {}",
                        staged.file_name().unwrap_or_default().to_string_lossy()
                    ))
                    .size(11.5)
                    .color(status_safe()),
                );
            } else if let Some(ref err) = self.update_error {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Update check: {err}")).size(11.5).color(status_warn()));
            } else if let Some(ref info) = self.update_info {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if info.is_newer {
                        theme::status_badge(
                            ui,
                            &format!("New {} available", info.tag),
                            status_safe(),
                        );
                        ui.label(
                            RichText::new(format!("{} · {}", info.name, info.published_at))
                                .size(11.5)
                                .color(text_primary()),
                        );
                        if info.asset_size > 0 {
                            ui.label(
                                RichText::new(format!("· {}", format_bytes(info.asset_size)))
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            );
                        }
                    } else {
                        theme::status_badge(
                            ui,
                            &format!("Up to date ({})", info.tag),
                            theme::accent(),
                        );
                        ui.label(
                            RichText::new(format!("Latest release on GitHub: {}", info.published_at))
                                .size(11.5)
                                .color(theme::text_muted()),
                        );
                    }
                });

            }
        });
        if self.show_changelog {
            let modal = egui::Modal::new(egui::Id::unique("whats_new")).show(ctx, |ui| {
                let viewport = ctx.content_rect();
                ui.set_width((viewport.width() - 40.0).clamp(160.0, 490.0));
                ui.spacing_mut().item_spacing.y = 7.0;
                ui.heading("Changelog");
                let mut versions = Vec::new();
                if let Some(info) = self.update_info.as_ref().filter(|info| info.is_newer) {
                    versions.push((format!("{} · Available update", info.tag), info.body.as_str()));
                }
                versions.extend(bundled_changelog_versions(include_str!("../../CHANGELOG.md")));
                self.changelog_version = self.changelog_version.min(versions.len().saturating_sub(1));
                if let Some((selected, _)) = versions.get(self.changelog_version) {
                    egui::ComboBox::from_id_salt("changelog_version")
                        .selected_text(format!("Notes for {selected}"))
                        .show_ui(ui, |ui| {
                            for (index, (version, _)) in versions.iter().enumerate() {
                                ui.selectable_value(&mut self.changelog_version, index, version);
                            }
                        });
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt(("changelog_notes", self.changelog_version))
                    .max_height((viewport.height() - 200.0).max(64.0))
                    .show(ui, |ui| {
                        let notes = versions
                            .get(self.changelog_version)
                            .map_or("", |(_, notes)| notes.trim());
                        if notes.is_empty() {
                            ui.label("Release notes are unavailable for this version.");
                        } else {
                            render_changelog_notes(ui, notes);
                        }
                    });
                ui.separator();
                ui.button("Close").clicked()
            });
            if modal.inner || modal.should_close() {
                self.show_changelog = false;
            }
        }
    }

    fn navigation(&mut self, ui: &mut egui::Ui, wide: bool) {
        if wide {
            egui::ScrollArea::vertical()
                .id_salt("sidebar_nav_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.sidebar_compact {
                        ui.vertical_centered(|ui| {
                            for (tab, icon, label) in [
                                (Tab::Overview, icons::NavIcon::Overview, "Overview"),
                                (Tab::Usage, icons::NavIcon::DiskUsage, "Disk Usage"),
                                (Tab::Junk, icons::NavIcon::Cleanup, "Cleanup & Cache"),
                                (Tab::Files, icons::NavIcon::HeavyFiles, "Heavy Files"),
                                (Tab::Duplicates, icons::NavIcon::Duplicates, "Duplicates"),
                                (Tab::Growth, icons::NavIcon::Growth, "Growth & Alerts"),
                                (Tab::SpaceGoal, icons::NavIcon::SpaceGoal, "Space Goal"),
                                (Tab::Performance, icons::NavIcon::GpuVram, "Hardware Monitor"),
                                (Tab::Ram, icons::NavIcon::Ram, "RAM & Focus"),
                                (Tab::Apps, icons::NavIcon::Apps, "Installed Apps"),
                                (Tab::Startup, icons::NavIcon::Startup, "Startup Apps"),
                                (Tab::Services, icons::NavIcon::Tasks, "Background Tasks"),
                                (Tab::Net, icons::NavIcon::Network, "Network"),
                                (Tab::SystemTools, icons::NavIcon::Locksmith, "Locksmith & WSL2"),
                                (Tab::StorageHistory, icons::NavIcon::History, "Action History"),
                                (Tab::StorageSettings, icons::NavIcon::Settings, "Settings"),
                            ] {
                                if icons::nav_rail_icon(ui, self.active_tab == tab, icon, label)
                                    .clicked()
                                {
                                    self.active_tab = tab;
                                }
                            }
                            ui.add_space(6.0);
                            let theme_label = match self.app_theme.mode {
                                ThemeMode::Dark => "Switch to Light",
                                ThemeMode::Light => "Switch to Dark",
                            };
                            if icons::nav_rail_icon(ui, false, icons::NavIcon::Theme, theme_label)
                                .clicked()
                            {
                                self.app_theme = match self.app_theme.mode {
                                    ThemeMode::Dark => AppTheme::light(),
                                    ThemeMode::Light => AppTheme::dark(),
                                };
                                apply_app_theme(ui.ctx(), &self.app_theme);
                            }
                            ui.add_space(6.0);
                            if icons::nav_rail_icon(
                                ui,
                                false,
                                icons::NavIcon::Growth,
                                "Created by vanszas · github.com/vanszas/disk-management",
                            )
                            .clicked()
                            {
                                ui.ctx().open_url(egui::OpenUrl::new_tab(
                                    crate::updater::GITHUB_REPO_URL,
                                ));
                            }
                        });
                        return;
                    }
                    let btn_w = (ui.available_width() - 6.0).max(120.0);
                    let nav_group = |ui: &mut egui::Ui, title: &str| {
                        ui.add_space(7.0);
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(title)
                                    .size(10.0)
                                    .strong()
                                    .color(text_dim()),
                            );
                        });
                        ui.add_space(2.0);
                    };

                    if icons::nav_item(
                        ui,
                        btn_w,
                        self.active_tab == Tab::Overview,
                        icons::NavIcon::Overview,
                        "Overview",
                    )
                    .clicked()
                    {
                        self.active_tab = Tab::Overview;
                    }

                    nav_group(ui, "STORAGE");
                    for (tab, icon, label) in [
                        (Tab::Usage, icons::NavIcon::DiskUsage, "Disk Usage"),
                        (Tab::Junk, icons::NavIcon::Cleanup, "Cleanup & Cache"),
                        (Tab::Files, icons::NavIcon::HeavyFiles, "Heavy Files"),
                        (Tab::Duplicates, icons::NavIcon::Duplicates, "Duplicates"),
                        (Tab::Growth, icons::NavIcon::Growth, "Growth & Alerts"),
                        (Tab::SpaceGoal, icons::NavIcon::SpaceGoal, "Space Goal"),
                    ] {
                        if icons::nav_item(ui, btn_w, self.active_tab == tab, icon, label).clicked() {
                            self.active_tab = tab;
                        }
                    }

                    nav_group(ui, "SYSTEM");
                    for (tab, icon, label) in [
                        (Tab::Performance, icons::NavIcon::GpuVram, "Hardware Monitor"),
                        (Tab::Ram, icons::NavIcon::Ram, "RAM & Focus"),
                        (Tab::Apps, icons::NavIcon::Apps, "Installed Apps"),
                        (Tab::Startup, icons::NavIcon::Startup, "Startup Apps"),
                        (Tab::Services, icons::NavIcon::Tasks, "Background Tasks"),
                        (Tab::Net, icons::NavIcon::Network, "Network"),
                        (Tab::SystemTools, icons::NavIcon::Locksmith, "Locksmith & WSL2"),
                    ] {
                        if icons::nav_item(ui, btn_w, self.active_tab == tab, icon, label).clicked() {
                            self.active_tab = tab;
                        }
                    }

                    nav_group(ui, "APP");
                    for (tab, icon, label) in [
                        (Tab::StorageHistory, icons::NavIcon::History, "Action History"),
                        (Tab::StorageSettings, icons::NavIcon::Settings, "Settings"),
                    ] {
                        if icons::nav_item(ui, btn_w, self.active_tab == tab, icon, label).clicked() {
                            self.active_tab = tab;
                        }
                    }
                    ui.add_space(6.0);
                    let theme_label = match self.app_theme.mode {
                        ThemeMode::Dark => "Switch to Light",
                        ThemeMode::Light => "Switch to Dark",
                    };
                    if icons::theme_toggle_button(ui, btn_w, theme_label).clicked() {
                        self.app_theme = match self.app_theme.mode {
                            ThemeMode::Dark => AppTheme::light(),
                            ThemeMode::Light => AppTheme::dark(),
                        };
                        apply_app_theme(ui.ctx(), &self.app_theme);
                    }
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("by {}", crate::updater::APP_AUTHOR))
                                .size(11.0)
                                .strong()
                                .color(theme::text_muted()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("v{}", crate::updater::CURRENT_VERSION))
                                    .size(10.5)
                                    .color(text_dim()),
                            );
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        let gh = ui
                            .add(
                                egui::Label::new(
                                    RichText::new("github.com/vanszas ↗")
                                        .size(10.5)
                                        .color(theme::accent()),
                                )
                                .sense(egui::Sense::click()),
                            )
                            .on_hover_text(crate::updater::GITHUB_REPO_URL);
                        if gh.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if gh.clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(
                                crate::updater::GITHUB_REPO_URL,
                            ));
                        }
                    });
                    if let Some(ref info) = self.update_info
                        && info.is_newer
                    {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            if theme::toolbar_btn(
                                ui,
                                &format!("Update {}", info.tag),
                                theme::BtnStyle::Accent,
                                true,
                            )
                            .clicked()
                            {
                                self.active_tab = Tab::StorageSettings;
                            }
                        });
                    }
                });
            return;
        }

        for (tab, name, selected) in [
            (Tab::Overview, "Overview", self.active_tab == Tab::Overview),
            (Tab::Usage, "Storage", self.active_tab.is_storage()),
            (Tab::Performance, "Hardware", self.active_tab == Tab::Performance),
            (Tab::Ram, "RAM", self.active_tab == Tab::Ram),
        ] {
            if ui.add(egui::Button::selectable(selected, name)).clicked() {
                self.active_tab = tab;
            }
        }
        ui.menu_button("More", |ui| {
            for (tab, label) in [
                (Tab::Apps, "Installed Apps"),
                (Tab::Startup, "Startup Apps"),
                (Tab::Services, "Background Tasks"),
                (Tab::Net, "Network"),
                (Tab::SystemTools, "Locksmith & WSL2"),
                (Tab::StorageHistory, "Action History"),
                (Tab::StorageSettings, "Settings"),
            ] {
                if ui.selectable_label(self.active_tab == tab, label).clicked() {
                    self.active_tab = tab;
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button(match self.app_theme.mode {
                    ThemeMode::Dark => "Light theme",
                    ThemeMode::Light => "Dark theme",
                })
                .clicked()
            {
                self.app_theme = match self.app_theme.mode {
                    ThemeMode::Dark => AppTheme::light(),
                    ThemeMode::Light => AppTheme::dark(),
                };
                apply_app_theme(ui.ctx(), &self.app_theme);
                ui.close();
            }
        });
    }
}

impl eframe::App for DiskApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if ui.ctx().input(|input| input.viewport().close_requested())
            && let Some(target) = self.spotlight.as_mut()
            && !target.zip_tools.can_close_window()
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if !self.scanning && crate::tray::report_requested() { self.open_monitor_report(); }
        if !self.scanning && crate::tray::cleanup_requested() { self.open_cleanup_review(); }
        if let Some(dir) = crate::tray::scan_requested() {
            let ctx = ui.ctx().clone();
            self.open_scan_path(&ctx, dir);
        }
        self.render(ui);
    }
}

impl DiskApp {
    fn render(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        theme::set_spotlight_active(self.spotlight.is_some());
        if !self.theme_applied {
            apply_app_theme(&ctx, &self.app_theme);
            self.theme_applied = true;
        }

        self.poll_channels();
        if self.picked_scan_pending {
            self.picked_scan_pending = false;
            self.trigger_scan(&ctx);
        }
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let demo_mode = self.visual_audit.as_ref().is_some_and(|a| a.demo_mode);
        if self.visual_audit.is_none()
            && !self.update_checked_startup
            && !self.update_checking
            && !self.update_downloading
        {
            self.update_checked_startup = true;
            self.trigger_update_check(&ctx);
        }
        self.performance.tick(
            &ctx,
            !demo_mode && !minimized && self.active_tab == Tab::Performance,
            !demo_mode && !minimized && self.active_tab == Tab::Overview,
        );
        let wide = ui.available_width() >= 1020.;
        let root = self.scan_target();
        let scope = (root.clone(), self.fast_mode);
        if !demo_mode && !self.scanning && !self.action_busy && self.audit_scope.as_ref() != Some(&scope) {
            self.audit_scope = Some(scope);
            self.scan_percent = None;
            self.audit_loading = true;
            self.audit_loading_started = Some(std::time::Instant::now());
            self.report = None;
            self.prev_snapshot = None;
            self.folder_deltas.clear();
            let tx = self.action_tx.clone();
            let ctx = ctx.clone();
            let fast = self.fast_mode;
            let root = root.clone();
            std::thread::spawn(move || {
                let result =
                    scanner::growth::load_audit(&root, fast).map_err(|err| err.to_string());
                let _ = tx.send(ScanMessage::StorageSavedReport(root, fast, result));
                ctx.request_repaint();
            });
        }
        if !demo_mode {
            self.growth_view.poll(ui, &root, self.fast_mode);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(60));
        if !demo_mode
            && !self.scanning
            && self
                .storage_refresh
                .is_none_or(|time| time.elapsed().as_secs() >= 60)
        {
            self.storage_refresh = Some(std::time::Instant::now());
            let tx = self.action_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(ScanMessage::StorageDrives(list_drives()));
                ctx.request_repaint();
            });
        }
        if self.daily_scan {
            ctx.request_repaint_after(std::time::Duration::from_secs(60));
            if !self.scanning && !self.action_busy {
                let key = (
                    self.scan_target(),
                    self.fast_mode,
                    chrono::Local::now().date_naive(),
                );
                if self.daily_checked.as_ref() != Some(&key) {
                    if !scanner::growth::recorded(&key.0, key.1, key.2) {
                        self.trigger_scan(&ctx);
                    }
                    self.daily_checked = Some(key);
                }
            }
        }

        // Single responsive top navigation & telemetry bar
        egui::Panel::top("top_bar")
            .frame(
                egui::Frame::new()
                    .fill(self.app_theme.colors.surface)
                    .stroke(Stroke::new(1.0, self.app_theme.colors.border))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ui, |ui| {
                let render_controls = |ui: &mut egui::Ui, app: &mut DiskApp| {
                    if app.scanning {
                        if theme::toolbar_btn(
                            ui,
                            "Stop",
                            theme::BtnStyle::Danger,
                            app.scan_phase != "Saving history",
                        )
                        .clicked()
                        {
                            if let Some(ref cancel) = app.scan_cancel {
                                cancel.store(true, Ordering::Relaxed);
                            }
                        }
                    } else if theme::toolbar_btn(
                        ui,
                        app.scan_label(),
                        theme::BtnStyle::Primary,
                        !app.action_busy,
                    )
                    .clicked()
                    {
                        app.trigger_scan(&ctx);
                    }

                    ui.add_enabled_ui(!app.scanning, |ui| ui.horizontal_wrapped(|ui| {
                    if app.folder_scope.is_some()
                        && theme::toolbar_btn(ui, "Use drive", theme::BtnStyle::Ghost, true)
                            .clicked()
                    {
                        app.folder_scope = None;
                    }
                    egui::ComboBox::from_id_salt("drive_selector")
                        .selected_text(&app.selected_drive)
                        .width(58.0)
                        .show_ui(ui, |ui| {
                            for d in &app.drives {
                                let val = format!("{}:\\", d.letter);
                                if ui.selectable_value(&mut app.selected_drive, val.clone(), val).clicked() {
                                    app.folder_scope = None;
                                }
                            }
                        });

                    ui.menu_button("Scan options", |ui| {
                    ui.checkbox(&mut app.fast_mode, "Fast scan").on_hover_text(
                        "Fast Scan: skip crawling deep Windows internals (WinSxS, System32, DriverStore, .git); known caches are still audited.",
                    );

                    if ui.checkbox(&mut app.daily_scan, "Daily scan").on_hover_text(
                        "Record the current drive or folder once a day while the app is open."
                    ).changed() {
                        app.daily_checked = None;
                    }

                    if let Some(ref rep) = app.report {
                        if ui.button("Export").on_hover_text("Export disk-audit-report.json").clicked() {
                            if let Ok(json) = serde_json::to_string_pretty(rep) {
                                let out = PathBuf::from("disk-audit-report.json");
                                if std::fs::write(&out, json).is_ok() {
                                    app.action_status =
                                        Some("Exported disk-audit-report.json".to_string());
                                }
                            }
                        }
                    }
                    });
                    if let Some(folder) = &app.folder_scope {
                        let label = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy();
                        ui.label(theme::truncate_middle(&label, 24)).on_hover_text(folder.display().to_string());
                    }
                    }));
                    if let Some(ref info) = app.update_info
                        && info.is_newer
                        && !app.scanning
                        && theme::toolbar_btn(
                            ui,
                            &format!("Update {}", info.tag),
                            theme::BtnStyle::Accent,
                            true,
                        )
                        .on_hover_text("Download and install latest release from GitHub")
                        .clicked()
                    {
                        app.active_tab = Tab::StorageSettings;
                    }
                };

                if !wide {
                    ui.horizontal_wrapped(|ui| self.navigation(ui, false));
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(self.active_tab.title())
                            .size(16.5)
                            .strong()
                            .color(text_primary()),
                    );
                    if self.active_tab.is_storage()
                        || self.active_tab == Tab::Overview
                        || self.scanning
                        || self.active_tab == Tab::Apps
                    {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| render_controls(ui, self),
                        );
                    }
                });

                if let Some(percent) = self.scan_percent
                    && (self.scanning
                        || ((self.active_tab.is_storage()
                            || self.active_tab == Tab::Overview
                            || self.active_tab == Tab::Apps)
                            && self.action_status.is_some()))
                {
                    ui.add_space(6.0);
                    if self.scanning {
                        if self.showing_saved_scan {
                            ui.weak("Showing the last completed scan");
                        }
                        let elapsed = self
                            .scan_started
                            .map_or(0, |started| started.elapsed().as_secs());
                        let eta = if percent >= 8 && percent < 98 && elapsed >= 2 {
                            let est_total = (elapsed as f32 * 100.0 / f32::from(percent)).round() as u64;
                            format!(" · ~{}s left", est_total.saturating_sub(elapsed))
                        } else {
                            String::new()
                        };
                        let summary = format!(
                            "{elapsed}s elapsed{eta} · {} · {} files ({}/s){}",
                            format_bytes(self.scan_bytes_seen),
                            self.scan_files_seen,
                            self.scan_files_per_sec,
                            if self.scan_detail.is_empty() {
                                String::new()
                            } else {
                                format!(" · {}", truncate_middle(&self.scan_detail, 46))
                            }
                        );
                        theme::loading_bar(ui, percent, &self.scan_phase, Some(&summary));
                    } else {
                        theme::loading_bar(ui, percent, &self.scan_phase, None);
                    }
                }

                if self.audit_loading
                    && (self.active_tab == Tab::Overview || self.active_tab.is_storage())
                {
                    ui.add_space(6.0);
                    let started = *self
                        .audit_loading_started
                        .get_or_insert_with(std::time::Instant::now);
                    let pct = theme::estimated_loading_pct(started, 900.0);
                    let target_str = root.display().to_string();
                    theme::loading_bar(ui, pct, "Loading Saved Scan", Some(&target_str));
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                }

                if self.action_busy || self.action_status.is_some() {
                    ui.add_space(6.0);
                    if self.action_busy {
                        let started = *self
                            .action_started
                            .get_or_insert_with(std::time::Instant::now);
                        let pct = self
                            .action_percent
                            .unwrap_or_else(|| theme::estimated_loading_pct(started, 1500.0));
                        ui.horizontal(|ui| {
                            let bar_w = (ui.available_width() - 64.0).max(160.0);
                            ui.allocate_ui_with_layout(
                                egui::vec2(bar_w, 30.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_max_width(bar_w);
                                    theme::loading_bar(
                                        ui,
                                        pct,
                                        "Working",
                                        self.action_status.as_deref(),
                                    );
                                },
                            );
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Stop").size(11.5).color(status_crit()),
                                    )
                                    .small(),
                                )
                                .on_hover_text("Stop after the current item finishes")
                                .clicked()
                            {
                                crate::actions::request_action_cancel();
                                self.action_status =
                                    Some("Stopping after current item...".to_string());
                            }
                        });
                        if self.action_percent.is_none() {
                            ctx.request_repaint_after(std::time::Duration::from_millis(60));
                        }
                    } else if let Some(msg) = self.action_status.clone() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(msg).size(11.5).color(status_safe()));
                            if ui.small_button("Dismiss").clicked() {
                                self.action_status = None;
                                if !self.scanning {
                                    self.scan_percent = None;
                                }
                            }
                        });
                    }
                }

                // Zero-overhead threshold alert strip
                if !self.alerts_dismissed {
                    let mut alerts: Vec<String> = Vec::new();
                    let prefs = crate::storage::preferences();
                    let threshold = prefs.low_gib.saturating_mul(1 << 30);
                    let low_drive = self.drives.iter().find(|drive| drive.free_bytes < threshold);
                    if let Some(drive) = low_drive {
                        alerts.push(format!("{}: has {} free", drive.letter, format_bytes(drive.free_bytes)));
                    }
                    for (path, growth, _) in self.growth_view.watch_alerts().iter().take(3) {
                        alerts.push(format!("{} +{}", path.display(), format_bytes(*growth)));
                    }
                    let bloat_spikes = if prefs.monitor.bloat_alert {
                        self.growth_view.bloat_spikes()
                    } else {
                        &[]
                    };
                    for spike in bloat_spikes.iter().take(2) {
                        let name = spike
                            .folder
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| spike.folder.display().to_string());
                        alerts.push(format!(
                            "Bloat spike: {name} +{} (+{:.0}%)",
                            format_bytes(spike.delta_bytes),
                            spike.delta_pct
                        ));
                    }
                    if self.ram_snapshot.summary.memory_load_pct >= 85 {
                        alerts.push(format!(
                            "RAM at {}%",
                            self.ram_snapshot.summary.memory_load_pct
                        ));
                    }
                    if !alerts.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("Alert: {}", alerts.join("  ·  ")))
                                    .size(11.5)
                                    .color(status_warn()),
                            );
                            if let Some(drive) = low_drive
                                && ui.small_button("Review storage").clicked()
                            {
                                self.selected_drive = format!("{}:\\", drive.letter);
                                self.folder_scope = None;
                                self.active_tab = Tab::Growth;
                            }
                            if (!self.growth_view.watch_alerts().is_empty() || !bloat_spikes.is_empty())
                                && ui.small_button("View growth & spikes").clicked()
                            {
                                self.active_tab = Tab::Growth;
                            }
                            if ui.small_button("Dismiss").clicked() {
                                self.alerts_dismissed = true;
                            }
                        });
                    }
                }
            });

        if wide {
            let rail_w = if self.sidebar_compact { 62.0 } else { 202.0 };
            egui::Panel::left("main_navigation")
                .resizable(false)
                .exact_size(rail_w)
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg_surface())
                        .stroke(Stroke::new(1.0, theme::border()))
                        .inner_margin(egui::Margin::symmetric(10, 12)),
                )
                .show(ui, |ui| {
                    if self.sidebar_compact {
                        ui.vertical_centered(|ui| {
                            icons::draw_database_logo(ui, 28.0);
                            ui.add_space(4.0);
                            if theme::row_btn(ui, "»", theme::BtnStyle::Ghost, true)
                                .on_hover_text("Expand sidebar labels")
                                .clicked()
                            {
                                self.sidebar_compact = false;
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            icons::draw_database_logo(ui, 26.0);
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("DiskMgmt")
                                    .size(14.5)
                                    .strong()
                                    .color(text_primary()),
                            );
                            ui.colored_label(theme::accent(), format!("v{}", crate::updater::CURRENT_VERSION));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if theme::row_btn(ui, "«", theme::BtnStyle::Ghost, true)
                                    .on_hover_text("Collapse sidebar to icon rail")
                                    .clicked()
                                {
                                    self.sidebar_compact = true;
                                }
                            });
                        });
                    }
                    ui.add_space(10.);
                    self.navigation(ui, true);
                });
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::colors().background)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ui, |ui| {
                let mut started_msg: Option<String> = None;
                let mut saved_snapshot: Option<(StorageSnapshot, String)> = None;

                if !wide && self.active_tab.is_storage() {
                    ui.horizontal_wrapped(|ui| {
                        for (tab, name) in [(Tab::Usage, "Disk usage"), (Tab::SpaceGoal, "Space goal"), (Tab::Growth, "Growth"),
                            (Tab::Files,"Files"), (Tab::Junk,"Cache"), (Tab::Duplicates,"Duplicates")] {
                            if ui.selectable_label(self.active_tab == tab, name).clicked() { self.active_tab = tab; }
                        }
                        ui.menu_button("Manage", |ui| {
                            for (tab,name) in [(Tab::StorageHistory,"Action history"), (Tab::StorageSettings,"Storage settings")] {
                                if ui.selectable_label(self.active_tab == tab, name).clicked() { self.active_tab = tab; ui.close(); }
                            }
                        });
                    });
                    ui.separator();
                }
                match self.active_tab {
                    Tab::Overview => {
                        let mut overview_scroll = egui::ScrollArea::vertical().id_salt("overview_scroll");
                        if let Some(audit) = self.visual_audit.as_ref().filter(|audit| !audit.demo_mode && !audit.done) {
                            // The audit advances its index while the current screenshot is in flight.
                            if let Some(offset) = [470.0, 640.0, 1040.0]
                                .get(audit.step.wrapping_sub(18))
                            {
                                overview_scroll = overview_scroll.vertical_scroll_offset(*offset);
                            }
                        }
                        overview_scroll.show(ui, |ui| {

                        let telemetry = self.performance.overview_telemetry();
                        let old_drive = self.selected_drive.clone();
                        let scan_lbl = self.scan_label();
                        let overview_root = self.scan_target();
                        let mut open_types = false;
                        let out = render_overview(
                            ui,
                            crate::ui::overview::OverviewState {
                                drives: &self.drives,
                                selected_drive: &mut self.selected_drive,
                                report: self.report.as_ref(),
                                prev_snapshot: self.prev_snapshot.as_ref(),
                                folder_deltas: &self.folder_deltas,
                                drill_stack: &mut self.drill_stack,
                                pending_folder_recycle: &mut self.pending_folder_recycle,
                                folder_input: &mut self.folder_input,
                                growth_series: self.growth_view.series(),
                                growth_timeframe: &mut self.overview_growth_tf,
                                action_busy: self.action_busy,
                                scanning: self.scanning,
                                scan_label: scan_lbl,
                                telemetry: &telemetry,
                                action_tx: &self.action_tx,
                            },
                            |ui, selected_drive| {
                                let root = if selected_drive == old_drive {
                                    overview_root.as_path()
                                } else {
                                    std::path::Path::new(selected_drive)
                                };
                                open_types = self.usage_view.render_overview_types(ui, root, self.fast_mode);
                                self.performance.overview_health(ui);
                            },
                        );
                        if self.selected_drive != old_drive {
                            self.folder_scope = None;
                        }
                        if out.on_action_started.is_some() {
                            started_msg = out.on_action_started;
                        }
                        if out.on_snapshot_saved.is_some() {
                            saved_snapshot = out.on_snapshot_saved;
                        }
                        if let Some((path, bytes)) = out.preview {
                            let (path, bytes, folder, _) = self.resolve_usage_preview(path, bytes, false);
                            self.spotlight_status = None;
                            self.spotlight = Some(preview::SpotlightTarget::from_path(path, bytes, folder, None));
                        }
                        if out.on_photos {
                            self.usage_view.show_photos();
                        }
                        if open_types || out.on_photos {
                            self.active_tab = Tab::Usage;
                        }
                        if let Some((path, bytes)) = self.usage_view.take_overview_preview() {
                            self.spotlight_status = None;
                            self.spotlight = Some(preview::SpotlightTarget::from_path(path, bytes, false, None));
                        }
                        if out.on_open_perf {
                            self.active_tab = Tab::Performance;
                        }
                        if out.on_open_ram {
                            self.active_tab = Tab::Ram;
                        }
                        if out.on_open_cleanup {
                            self.active_tab = Tab::Junk;
                        }
                        if out.on_duplicates {
                            self.active_tab = Tab::Duplicates;
                        }
                        if out.on_receiver {
                            self.system_tools.focus_receiver = true;
                            self.active_tab = Tab::SystemTools;
                        }
                        if out.on_open_growth {
                            self.active_tab = Tab::Growth;
                        }
                        if out.on_browse_folder {
                            crate::actions::spawn_pick_folder(self.action_tx.clone(), ctx.clone());
                        }
                        if out.on_trigger_scan {
                            self.trigger_scan(&ctx);
                        }
                        if out.on_submit_folder_input {
                            let path = std::path::Path::new(self.folder_input.trim());
                            match path.canonicalize() {
                                Ok(path)
                                    if path.is_dir()
                                        && std::path::Path::new(self.folder_input.trim())
                                            .is_absolute() =>
                                {
                                    self.scan_specific_folder(&ctx, path);
                                }
                                _ => {
                                    self.action_status =
                                        Some("Enter an existing absolute folder path.".into())
                                }
                            }
                        }
                        if let Some(folder) = out.on_scan_folder {
                            self.scan_specific_folder(&ctx, folder);
                        }
                        });
                    }
                    Tab::SpaceGoal | Tab::StorageHistory | Tab::StorageSettings => {
                        if self.active_tab == Tab::StorageSettings {
                            self.render_about_and_updates(ui, &ctx);
                            ui.add_space(8.0);
                        }
                        if let Some(drive) = self.drives.iter().find(|drive| self.selected_drive.get(..1) == Some(drive.letter.as_str())) {
                            let page = match self.active_tab {
                                Tab::StorageHistory => storage_view::Page::History,
                                Tab::StorageSettings => storage_view::Page::Settings,
                                _ => storage_view::Page::Goal,
                            };
                            let scan_label = self.scan_label();
                            let requested = self.storage_view.render(ui, drive, &self.drives, self.report.as_ref(), &self.duplicates_groups,
                                self.action_busy || self.scanning, &self.action_tx, &mut started_msg, page,
                                scan_label, !self.audit_loading && !self.scanning);
                            match requested {
                                Some(storage_view::ScanRequest::Audit) => self.trigger_scan(&ctx),
                                Some(storage_view::ScanRequest::Duplicates) => {
                                    if !self.duplicates_state.scanning {
                                        self.duplicates_state.scope =
                                            crate::ui::duplicates_view::DupScope::FullDrive;
                                        self.duplicates_state.begin_scan(
                                            vec![drive.root.clone()],
                                            &self.action_tx,
                                            &ctx,
                                        );
                                    }
                                    self.active_tab = Tab::Duplicates;
                                }
                                None => {}
                            }
                        } else { ui.label("Select an available local drive."); }
                    }
                    Tab::Usage => {
                        let root = self.scan_target();
                        let label = self.scan_label();
                        match self.usage_view.render(
                            ui,
                            &root,
                            self.fast_mode,
                            label,
                            !self.scanning && !self.action_busy,
                            self.folder_scope.is_some(),
                        ) {
                            usage_view::UsageAction::None => {}
                            usage_view::UsageAction::RescanCurrent => self.trigger_scan(&ctx),
                            usage_view::UsageAction::ScanFolder(path) => {
                                self.scan_specific_folder(&ctx, path);
                            }
                            usage_view::UsageAction::ResetToDrive => {
                                self.folder_scope = None;
                            }
                            usage_view::UsageAction::Archive(path, folder) => {
                                let mut target = preview::SpotlightTarget::from_path(path, 0, folder, None);
                                target.open_archive(&ctx);
                                self.spotlight_status = None;
                                self.spotlight = Some(target);
                            }
                            usage_view::UsageAction::Lock(path, folder) => {
                                let (path, bytes, folder, already_locked) = self.resolve_usage_preview(path, 0, folder);
                                let mut target = preview::SpotlightTarget::from_path(path, bytes, folder, None);
                                if !already_locked {
                                    target.open_lock();
                                }
                                self.spotlight_status = None;
                                self.spotlight = Some(target);
                            }
                            usage_view::UsageAction::Preview(path, bytes, is_folder) => {
                                self.spotlight_status = None;
                                let (path, bytes, is_folder, _) = self.resolve_usage_preview(path, bytes, is_folder);
                                self.spotlight = Some(preview::SpotlightTarget::from_path(
                                    path,
                                    bytes,
                                    is_folder,
                                    None,
                                ));
                            }
                        }
                    }
                    Tab::Growth => {
                        let root = self.scan_target();
                        let label = self.scan_label();
                        if self.growth_view.render(ui, &root, self.fast_mode, label, !self.scanning && !self.action_busy) {
                            self.trigger_scan(&ctx);
                        }
                    }
                    Tab::Junk => {
                        if let Some(ref mut rep) = self.report {
                            render_junk_view(
                                ui,
                                &mut rep.junk_items,
                                &mut self.junk_state,
                                self.action_busy || self.scanning,
                                &self.action_tx,
                                &mut started_msg,
                            );
                        } else {
                            self.prompt_scan(ui, "Scan this location to find cache and junk.");
                        }
                    }
                    Tab::Files => {
                        if let Some(ref rep) = self.report {
                            render_files_view(
                                ui,
                                &rep.heavy_files,
                                &mut self.files_state,
                                self.action_busy,
                                &self.action_tx,
                                &mut started_msg,
                            );
                        } else {
                            self.prompt_scan(ui, "Scan this location to find large files.");
                        }
                    }
                    Tab::Apps => {
                        if let Some(ref rep) = self.report {
                            render_apps_view(
                                ui,
                                &rep.installed_apps,
                                &mut self.apps_state,
                                self.action_busy,
                                &self.action_tx,
                                &mut started_msg,
                            );
                        } else {
                            self.prompt_scan(ui, "Run a scan to list installed applications.");
                        }
                    }
                    Tab::Ram => {
                        if !minimized && self.ram_state.auto_refresh {
                            ctx.request_repaint_after(std::time::Duration::from_secs(2));
                        }
                        render_ram_view(
                            ui,
                            &self.ram_snapshot,
                            &mut self.ram_state,
                            self.action_busy,
                            &self.action_tx,
                            &mut started_msg,
                        );
                    }
                    Tab::Performance => {
                        if self.performance.render(ui) { self.active_tab = Tab::Ram; }
                    }
                    Tab::Net => {
                        if !minimized && self.net_state.auto_refresh {
                            ctx.request_repaint_after(std::time::Duration::from_secs(4));
                        }
                        render_network_view(
                            ui,
                            &self.net_snapshot,
                            &mut self.net_state,
                            self.action_busy,
                            &self.action_tx,
                            &mut started_msg,
                        );
                    }
                    Tab::Duplicates => {
                        render_duplicates_view(
                            ui,
                            &self.selected_drive,
                            &mut self.duplicates_groups,
                            &mut self.duplicates_state,
                            self.action_busy,
                            &self.action_tx,
                            &mut started_msg,
                        );
                    }
                    Tab::Startup => {
                        render_startup_view(
                            ui,
                            &self.startup_apps,
                            &mut self.startup_state,
                            self.action_busy,
                            &self.action_tx,
                            &mut started_msg,
                        );
                    }
                    Tab::Services => {
                        render_services_view(
                            ui,
                            &self.background_items,
                            &mut self.services_state,
                            self.action_busy,
                            &self.action_tx,
                            &mut started_msg,
                        );
                    }
                    Tab::SystemTools => {
                        self.system_tools.render(ui);
                    }
                }

                if let Some((snap, msg)) = saved_snapshot {
                    if let Some(ref rep) = self.report {
                        self.folder_deltas = compute_folder_deltas(rep, &snap);
                    }
                    self.prev_snapshot = Some(snap);
                    self.action_status = Some(msg);
                }

                if let Some(msg) = started_msg {
                    self.action_busy = true;
                    self.action_started = Some(std::time::Instant::now());
                    self.action_percent = Some(1);
                    self.action_status = Some(msg);
                }
            });

        if let Some((path, size_bytes, modified)) = self.files_state.pending_preview.take() {
            self.spotlight_status = None;
            self.spotlight = Some(preview::SpotlightTarget::from_path(
                path,
                size_bytes,
                false,
                modified,
            ));
        }
        if let Some((path, size_bytes, modified_str)) = self.duplicates_state.pending_preview.take() {
            self.spotlight_status = None;
            self.spotlight = Some(preview::SpotlightTarget::from_path(
                path,
                size_bytes,
                false,
                Some(modified_str),
            ));
        }

        if let Some(mut target) = self.spotlight.take() {
            theme::set_spotlight_active(true);
            match preview::render_spotlight_overlay(
                &ctx,
                &mut target,
                self.action_busy || self.scanning,
                &mut self.spotlight_status,
            ) {
                preview::SpotlightAction::Close => {
                    self.spotlight_status = None;
                }
                preview::SpotlightAction::Drill(dir) => {
                    self.spotlight_status = None;
                    self.active_tab = Tab::Usage;
                    self.usage_view.navigate_to(dir);
                }
                preview::SpotlightAction::ScanFolder(dir) => {
                    self.spotlight_status = None;
                    self.scan_specific_folder(&ctx, dir);
                }
                preview::SpotlightAction::Recycle(path, is_dir) => {
                    self.spotlight_status = None;
                    self.action_busy = true;
                    self.action_started = Some(std::time::Instant::now());
                    self.action_percent = Some(1);
                    self.action_status = Some(format!("Moving {} to Recycle Bin...", path.display()));
                    crate::actions::spawn_recycle_path(
                        path,
                        is_dir,
                        self.action_tx.clone(),
                        ctx.clone(),
                    );
                }
                preview::SpotlightAction::Locked { original, vault } => {
                    let bytes = std::fs::metadata(&vault).map_or(0, |meta| meta.len());
                    self.usage_view.replace_locked_path(&original, vault.clone(), bytes);
                    self.active_tab = Tab::Usage;
                    if let Some(report) = &mut self.report {
                        report.heavy_files.retain(|file| !file.path.starts_with(&original));
                        report.top_folders.retain(|folder| folder.path != original);
                    }
                    self.spotlight_status = None;
                    self.action_status = Some(format!("Locked · 100% · {}", vault.display()));
                    if let Err(error) = std::env::current_exe().and_then(|exe| crate::shell_integration::register_locked_files(&exe)) {
                        self.action_status = Some(format!("Locked · 100% · Could not enable Explorer opening: {error}"));
                    }
                }
                preview::SpotlightAction::Shredded(path, bytes) => {
                    self.spotlight_status = None;
                    self.usage_view.prune_deleted_path(&path);
                    for grp in &mut self.duplicates_groups {
                        grp.files.retain(|f| f.path != path);
                        grp.wasted_bytes = grp
                            .size_bytes
                            .saturating_mul((grp.files.len() as u64).saturating_sub(1));
                    }
                    self.duplicates_groups.retain(|g| g.files.len() >= 2);
                    if let Some(ref mut rep) = self.report {
                        rep.total_scanned_bytes = rep.total_scanned_bytes.saturating_sub(bytes);
                        rep.heavy_files.retain(|f| f.path != path);
                        for folder in &mut rep.top_folders {
                            if path.starts_with(&folder.path) {
                                folder.size_bytes = folder.size_bytes.saturating_sub(bytes);
                                folder.file_count = folder.file_count.saturating_sub(1);
                            }
                        }
                    }
                    self.action_status = Some(format!(
                        "Securely shredded {} ({}).",
                        path.display(),
                        crate::models::format_bytes(bytes)
                    ));
                }
                preview::SpotlightAction::None => {
                    self.spotlight = Some(target);
                }
            }
        }
        theme::set_spotlight_active(self.spotlight.is_some());

        self.step_visual_audit(&ctx);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn table_cell_keeps_tall_action_visible_and_clips_adjacent_columns() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            theme::table_cell(ui, 120.0, 16.0, true, |ui| {
                let button = theme::row_btn(ui, "Open", theme::BtnStyle::Secondary, true);
                assert!(ui.clip_rect().contains_rect(button.rect));
                assert_eq!(ui.clip_rect().width(), 120.0);
            });
        });
        output.textures_delta.clear();
    }

    #[test]
    fn changelog_button_opens_and_version_click_changes_notes() {
        fn text_position(shape: &egui::Shape, text: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(shape) if shape.galley.text().contains(text) => {
                    Some(shape.pos + shape.galley.size() / 2.0)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| text_position(s, text)),
                _ => None,
            }
        }

        let mut app = DiskApp::default();
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 480.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.render_about_and_updates(ui, &ctx),
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, text| {
            output.shapes.iter().find_map(|s| {
                text_position(&s.shape, text).filter(|pos| s.clip_rect.contains(*pos))
            })
        };
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let settings = frame(vec![]);
        let badge = format!("v{}", crate::updater::CURRENT_VERSION);
        assert!(find(&settings, &badge).is_some());
        let open = find(&settings, "View changelog").unwrap();
        frame(vec![egui::Event::PointerMoved(open), click(open, true)]);
        frame(vec![click(open, false)]);
        let dialog = frame(vec![]);
        let initial_version = bundled_changelog_versions(include_str!("../../CHANGELOG.md"))
            .next().unwrap().0;
        let picker_label = format!("Notes for {initial_version}");
        let picker = find(&dialog, &picker_label).unwrap();
        frame(vec![egui::Event::PointerMoved(picker), click(picker, true)]);
        frame(vec![click(picker, false)]);
        let mut popup = frame(vec![]);
        // New releases push the historical fixture below the visible menu.
        for _ in 0..32 {
            if find(&popup, "0.4.10 - 2026").is_some() {
                break;
            }
            let row = find(&popup, &initial_version).unwrap_or(picker);
            frame(vec![egui::Event::PointerMoved(row + egui::vec2(0.0, 50.0))]);
            frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -80.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }]);
            for _ in 0..30 {
                popup = frame(vec![]);
            }
        }
        let older = find(&popup, "0.4.10 - 2026").unwrap_or_else(|| {
            let texts: Vec<_> = popup.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            }).collect();
            panic!("Version menu did not render at {picker:?}: {texts:?}")
        });
        frame(vec![egui::Event::PointerMoved(older), click(older, true)]);
        let selected = frame(vec![click(older, false)]);
        assert!(find(&selected, "Locked items open in a private Windows viewer").is_some());
        assert!(find(&selected, "standalone password prompt").is_none());
    }

    #[test]
    fn cancelled_scan_keeps_its_last_percent_and_completed_scan_reaches_100() {
        let mut app = DiskApp::default();
        app.handle_message(ScanMessage::Progress {
            phase: "Fast Scan".into(),
            detail: String::new(),
            files_seen: 100,
            bytes_seen: 2000,
            files_per_sec: 50,
            percent: 41,
        });
        app.handle_message(ScanMessage::Completed(ScanReport::default(), None));
        assert_eq!(app.scan_percent, Some(41));
        assert_eq!(app.scan_phase, "Scan stopped");
        let completed = ScanReport {
            scanned_at: Some(chrono::Local::now()),
            ..Default::default()
        };
        app.handle_message(ScanMessage::Completed(completed, None));
        assert_eq!(app.scan_percent, Some(100));
        assert_eq!(app.scan_phase, "Scan complete");
    }

    #[test]
    fn primary_pages_render_at_supported_sizes_and_scaling() {
        let mut app = DiskApp::default();
        app.update_checked_startup = true;
        for native_scale in [1.0, 1.5] {
            for physical_width in [630.0, 840.0, 1280.0, 1536.0] {
                let ctx = egui::Context::default();
                for tab in [
                    Tab::Overview,
                    Tab::Usage,
                    Tab::SpaceGoal,
                    Tab::Growth,
                    Tab::Junk,
                    Tab::Files,
                    Tab::Duplicates,
                    Tab::Apps,
                    Tab::Ram,
                    Tab::Net,
                    Tab::Startup,
                    Tab::Services,
                    Tab::Performance,
                    Tab::SystemTools,
                    Tab::StorageSettings,
                ] {
                    app.active_tab = tab;
                    app.show_changelog = tab == Tab::StorageSettings;
                    let mut input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(physical_width / native_scale, 720. / native_scale),
                        )),
                        ..Default::default()
                    };
                    input
                        .viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(native_scale);
                    let mut output = ctx.run_ui(input, |ui| app.render(ui));
                    output.textures_delta.clear();
                    assert!(
                        !output.shapes.is_empty(),
                        "{tab:?} at {physical_width}px / scale {native_scale}"
                    );
                }
            }
        }
    }
}

fn bundled_changelog_versions(notes: &str) -> impl Iterator<Item = (String, &str)> {
    notes.split("\n## ").skip(1).filter_map(|section| {
        let (title, body) = section.split_once('\n')?;
        let label = if title.trim() == "[Unreleased]" {
            "This build · Unreleased".to_owned()
        } else {
            title.trim().replace(['[', ']'], "")
        };
        Some((label, body))
    })
}

fn render_changelog_notes(ui: &mut egui::Ui, notes: &str) {
    for line in notes.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if let Some(heading) = line.strip_prefix("### ").or_else(|| line.strip_prefix("## ")) {
            ui.add_space(4.0);
            ui.label(RichText::new(heading).small().strong().weak());
        } else if let Some(item) = line.strip_prefix("- ") {
            ui.label(format!("• {}", item.replace("**", "").replace('`', "")));
        } else if !line.starts_with("# ") && !line.starts_with("For maintainers:") {
            ui.label(line.replace("**", ""));
        }
    }
}

fn table_viewport(ui: &mut egui::Ui, render: impl FnOnce(&mut egui::Ui)) {
    const TABLE_WIDTH: f32 = 770.;
    if ui.available_width() >= TABLE_WIDTH {
        render(ui);
    } else {
        ui.weak("Scroll sideways for more columns and actions.");
        egui::ScrollArea::horizontal()
            .id_salt("legacy_table")
            .show(ui, |ui| {
                ui.set_width(TABLE_WIDTH);
                render(ui);
            });
    }
}

fn scan_prompt(ui: &mut egui::Ui, message: &str, label: &str, enabled: bool) -> bool {
    ui.label(message);
    theme::toolbar_btn(ui, label, theme::BtnStyle::Primary, enabled).clicked()
}
