use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub letter: String,
    pub root: PathBuf,
    pub label: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
}

impl DriveInfo {
    pub fn used_ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64) as f32
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JunkRisk {
    Safe,
    Review,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JunkItem {
    pub name: String,
    pub category: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: u64,
    pub risk: JunkRisk,
    pub description: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeavyFile {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified: Option<DateTime<Local>>,
    pub extension: String,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderSize {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UsageStatus {
    NeverRecorded,
    RarelyUsed,
    Active,
    Unknown,
}

impl UsageStatus {
    pub fn label(&self) -> &'static str {
        match self {
            UsageStatus::NeverRecorded => "Unused",
            UsageStatus::RarelyUsed => "Rare (>30d)",
            UsageStatus::Active => "Active",
            UsageStatus::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    #[serde(default)]
    pub icon_path: Option<PathBuf>,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub estimated_size_bytes: u64,
    pub install_location: Option<PathBuf>,
    pub uninstall_string: Option<String>,
    pub install_date: Option<String>,
    pub run_count: u32,
    pub last_used: Option<DateTime<Local>>,
    pub usage_source: String,
    pub status: UsageStatus,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanReport {
    pub drives: Vec<DriveInfo>,
    pub scanned_drive: String,
    pub junk_items: Vec<JunkItem>,
    pub heavy_files: Vec<HeavyFile>,
    pub top_folders: Vec<FolderSize>,
    pub installed_apps: Vec<InstalledApp>,
    pub total_scanned_files: u64,
    pub total_scanned_bytes: u64,
    pub skipped_entries: u64,
    pub duration_secs: f32,
    #[serde(default)]
    pub scanned_at: Option<DateTime<Local>>,
    #[serde(default)]
    pub excluded_entries: u64,
    #[serde(default)]
    pub fast_scan: Option<bool>,
    #[serde(default)]
    pub temporary_files: Vec<HeavyFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RamSummary {
    pub total_phys_bytes: u64,
    pub avail_phys_bytes: u64,
    pub used_phys_bytes: u64,
    pub memory_load_pct: u32,
    pub total_page_bytes: u64,
    pub avail_page_bytes: u64,
    pub used_page_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessRamInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RamSnapshot {
    pub summary: RamSummary,
    pub processes: Vec<ProcessRamInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupScope {
    CurrentUser,
    AllUsers,
    StartupFolder,
}

impl StartupScope {
    pub fn label(&self) -> &'static str {
        match self {
            StartupScope::CurrentUser => "User (HKCU)",
            StartupScope::AllUsers => "System (HKLM)",
            StartupScope::StartupFolder => "Startup Folder",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartupApp {
    pub name: String,
    pub command: String,
    pub scope: StartupScope,
    pub registry_subkey: String,
    pub approved_subkey: String,
    pub is_hklm: bool,
    pub enabled: bool,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateFile {
    pub path: PathBuf,
    pub modified: Option<DateTime<Local>>,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub hash: String,
    pub size_bytes: u64,
    pub wasted_bytes: u64,
    pub files: Vec<DuplicateFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackgroundKind {
    ScheduledTask,
    WindowsService,
}

impl BackgroundKind {
    pub fn label(&self) -> &'static str {
        match self {
            BackgroundKind::ScheduledTask => "Task",
            BackgroundKind::WindowsService => "Service",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackgroundItem {
    pub id: String,
    pub display_name: String,
    pub command_or_path: String,
    pub kind: BackgroundKind,
    pub status_label: String,
    pub enabled: bool,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuSummary {
    pub name: String,
    pub driver_version: String,
    pub utilization_pct: u32,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
    pub temperature_c: Option<u32>,
    pub power_watts: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessGpuInfo {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
    pub dedicated_vram_bytes: u64,
    pub shared_vram_bytes: u64,
    pub gpu_util_pct: u32,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GpuSnapshot {
    pub summary: GpuSummary,
    pub processes: Vec<ProcessGpuInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetConnection {
    pub protocol: String,
    pub local_addr: String,
    pub remote_addr: String,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: String,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetSnapshot {
    pub connections: Vec<NetConnection>,
    pub established_count: usize,
    pub listening_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageSnapshot {
    pub drive: String,
    pub saved_at: DateTime<Local>,
    pub total_scanned_bytes: u64,
    pub folders: Vec<FolderSize>,
}

#[derive(Debug, Clone)]
pub enum ScanMessage {
    Progress {
        phase: String,
        detail: String,
        files_seen: u64,
        bytes_seen: u64,
        files_per_sec: u64,
        percent: u8,
    },
    AppsReady(Vec<InstalledApp>),
    JunkReady(Vec<JunkItem>),
    DriveSnapshot {
        heavy_files: Vec<HeavyFile>,
        top_folders: Vec<FolderSize>,
        dev_bloat: Vec<JunkItem>,
        total_files: u64,
        total_bytes: u64,
        skipped_entries: u64,
    },
    Completed(ScanReport, Option<String>),
    RamUpdated(RamSnapshot),
    NetUpdated(NetSnapshot),
    StartupUpdated(Vec<StartupApp>),
    DrillReady {
        path: PathBuf,
        folders: Vec<FolderSize>,
    },
    DuplicatesProgress {
        progress: f32,
        detail: String,
    },
    DuplicatesReady(Vec<DuplicateGroup>),
    BackgroundReady(Vec<BackgroundItem>),
    ActionProgress {
        percent: u8,
        detail: String,
    },
    StorageProgress(String),
    StorageDrives(Vec<DriveInfo>),
    StorageSavedReport(PathBuf, bool, Result<Option<ScanReport>, String>),
    FolderPicked(PathBuf),
    ActionFinished {
        message: String,
        freed_bytes: u64,
        updated_drives: Vec<DriveInfo>,
        updated_junk: Option<Vec<(PathBuf, u64, u64)>>,
        removed_file: Option<PathBuf>,
        removed_folder: Option<PathBuf>,
        updated_apps: Option<Vec<InstalledApp>>,
    },
    #[allow(dead_code)]
    Error(String),
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}
