use crate::{scanner::ram::get_ram_summary, storage};
use chrono::{Local, NaiveDate, Timelike};
use serde::{Deserialize, Serialize};
use std::os::windows::fs::OpenOptionsExt;
use std::{
    fs, io,
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

fn default_true() -> bool {
    true
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub autostart: bool,
    pub daily: bool,
    pub hour: u8,
    pub minute: u8,
    pub ram_alert: bool,
    pub disk_alert: bool,
    #[serde(default = "default_true")]
    pub bloat_alert: bool,
    pub hardware_alert: bool,
    pub drive: String,
}
impl Settings {
    fn summary_due(
        &self,
        sent: Option<NaiveDate>,
        today: NaiveDate,
        hour: u32,
        minute: u32,
    ) -> bool {
        self.daily
            && sent.is_none_or(|date| date < today)
            && (hour, minute) >= (u32::from(self.hour), u32::from(self.minute))
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            autostart: false,
            daily: true,
            hour: 18,
            minute: 0,
            ram_alert: true,
            disk_alert: true,
            bloat_alert: true,
            hardware_alert: false,
            drive: std::env::var("SystemDrive")
                .unwrap_or_else(|_| "C:".into())
                .trim_end_matches(':')
                .into(),
        }
    }
}
const CLASS: windows_sys::core::PCWSTR = windows_sys::w!("DiskManagement.TrayMonitor");
const CALLBACK: u32 = WM_APP + 1;
const EVENT: u32 = WM_APP + 2;
const RELOAD: u32 = WM_APP + 3;
const TASKBAR_READY: u32 = WM_APP + 4;
const QUIT: u32 = WM_APP + 5;
const REPAIR_ICON: u32 = WM_APP + 6;
const HARDWARE_READY: u32 = WM_APP + 7;
const SAMPLE_TIMER: usize = 1;
const ICON_RETRY_TIMER: usize = 2;
pub const POPUP_TITLE: &str = "DiskManagement Quick Monitor";
fn window() -> HWND {
    let title = wide(&storage::data_dir().to_string_lossy());
    unsafe { FindWindowW(CLASS, title.as_ptr()) }
}
pub fn start() -> io::Result<()> {
    if window().is_null() {
        Command::new(std::env::current_exe()?)
            .arg("--tray")
            .spawn()?;
    }
    Ok(())
}
pub fn repair_icon() -> io::Result<()> {
    let hwnd = window();
    if hwnd.is_null() {
        return start();
    }
    if unsafe { PostMessageW(hwnd, REPAIR_ICON, 0, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn icon_registered() -> bool {
    let hwnd = window();
    if hwnd.is_null() {
        return false;
    }
    let id = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    unsafe { Shell_NotifyIconGetRect(&id, &mut RECT::default()) == 0 }
}

pub fn apply(m: &Settings) -> io::Result<()> {
    use winreg::{RegKey, enums::*};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?
        .0;
    if m.enabled && m.autostart {
        key.set_value(
            "DiskManagementMonitor",
            &format!("\"{}\" --tray", std::env::current_exe()?.display()),
        )?;
    } else if let Err(err) = key.delete_value("DiskManagementMonitor") {
        if err.kind() != io::ErrorKind::NotFound {
            return Err(err);
        }
    }
    let hwnd = window();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, RELOAD, 0, 0);
        }
    }
    if m.enabled {
        start()?;
    }
    Ok(())
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn fill(dst: &mut [u16], s: &str) {
    dst.fill(0);
    let len = dst.len() - 1;
    for (d, c) in dst[..len].iter_mut().zip(s.encode_utf16()) {
        *d = c;
    }
}
unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    let explorer = *TASKBAR_CREATED
        .get_or_init(|| unsafe { RegisterWindowMessageW(windows_sys::w!("TaskbarCreated")) });
    if explorer != 0 && msg == explorer {
        unsafe {
            PostMessageW(h, TASKBAR_READY, 0, 0);
        }
        return 0;
    }
    if msg == CALLBACK {
        unsafe {
            PostMessageW(h, EVENT, w, l);
        }
        return 0;
    }
    unsafe { DefWindowProcW(h, msg, w, l) }
}
fn show(n: &mut NOTIFYICONDATAW, title: &str, body: &str) -> bool {
    n.uFlags = NIF_INFO;
    n.dwInfoFlags = NIIF_INFO;
    fill(&mut n.szInfoTitle, title);
    fill(&mut n.szInfo, body);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, n) != 0 }
}
fn ensure_icon(n: &mut NOTIFYICONDATAW) {
    n.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    unsafe {
        if Shell_NotifyIconW(NIM_MODIFY, n) != 0 || Shell_NotifyIconW(NIM_ADD, n) != 0 {
            KillTimer(n.hWnd, ICON_RETRY_TIMER);
        } else {
            SetTimer(n.hWnd, ICON_RETRY_TIMER, 2_000, None);
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct History {
    sent: Option<NaiveDate>,
    drive: String,
    previous_free: Option<u64>,
    disk_low: bool,
    ram_high: bool,
    bloat_alert_day: Option<NaiveDate>,
    watchdog_day: Option<NaiveDate>,
    watchdog_last_run: Option<i64>,
}
struct BgTickResult {
    day: NaiveDate,
    spikes: Vec<crate::scanner::growth::BloatSpike>,
    watchdog_ran: Option<(i64, crate::actions::WatchdogCleanReport)>,
}
#[derive(Default)]
struct Samples {
    day: Option<NaiveDate>,
    count: u32,
    sum: u64,
    peak: u32,
    last: i64,
    high_since: Option<i64>,
    disk_time: i64,
    free: Option<u64>,
    bg_time: i64,
    hardware_time: i64,
    hardware_rx: Option<std::sync::mpsc::Receiver<crate::scanner::hardware_health::HealthReport>>,
    last_warning: Option<String>,
    bg_rx: Option<std::sync::mpsc::Receiver<BgTickResult>>,
}
impl Samples {
    fn record(&mut self, day: NaiveDate, now: i64, pct: u32) -> bool {
        if self.day != Some(day) {
            self.day = Some(day);
            self.count = 0;
            self.sum = 0;
            self.peak = 0;
        }
        if !(0..=90).contains(&(now - self.last)) || pct < 90 {
            self.high_since = None;
        }
        self.last = now;
        self.count += 1;
        self.sum += u64::from(pct);
        self.peak = self.peak.max(pct);
        pct >= 90 && now - *self.high_since.get_or_insert(now) >= 300
    }
    fn update_hardware(&mut self, p: &storage::Preferences, n: &mut NOTIFYICONDATAW) {
        let m = &p.monitor;
        if let Some(rx) = &self.hardware_rx {
            match rx.try_recv() {
                Ok(report) => {
                    let message = report.warning();
                    fill(
                        &mut n.szTip,
                        &format!("DiskManagement\n{}", report.tooltip()),
                    );
                    ensure_icon(n);
                    self.hardware_rx = None;
                    if m.hardware_alert && message != self.last_warning {
                        if message
                            .as_deref()
                            .is_none_or(|body| show(n, "Hardware Monitor", body))
                        {
                            self.last_warning = message;
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.hardware_rx = None;
                    fill(&mut n.szTip, "DiskManagement · Drive sensors unavailable");
                    ensure_icon(n);
                }
                Err(_) => {}
            }
        }
    }
    fn tick(&mut self, p: &storage::Preferences, h: &mut History, n: &mut NOTIFYICONDATAW) {
        let m = &p.monitor;
        let now = Local::now();
        let stamp = now.timestamp();
        let day = now.date_naive();
        self.update_hardware(p, n);
        if self.hardware_rx.is_none() && !(0..300).contains(&(stamp - self.hardware_time)) {
            self.hardware_time = stamp;
            let (tx, rx) = std::sync::mpsc::channel();
            self.hardware_rx = Some(rx);
            let owner = n.hWnd as usize;
            std::thread::spawn(move || {
                if let Ok(report) = crate::scanner::hardware_health::query_health() {
                    if let Err(error) = crate::write_history::record(&report) {
                        eprintln!("SSD write history: {error}");
                    }
                    let _ = tx.send(report);
                }
                drop(tx);
                unsafe {
                    PostMessageW(owner as HWND, HARDWARE_READY, 0, 0);
                }
            });
        }
        if let Some(rx) = &self.bg_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.bg_rx = None;
                    if m.bloat_alert
                        && h.bloat_alert_day != Some(res.day)
                        && let Some(top) = res.spikes.first()
                    {
                        let name = top
                            .folder
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| top.folder.display().to_string());
                        let body = if res.spikes.len() > 1 {
                            format!(
                                "{name} grew +{} (+{:.0}%), plus {} more folder(s).",
                                crate::models::format_bytes(top.delta_bytes),
                                top.delta_pct,
                                res.spikes.len() - 1
                            )
                        } else {
                            format!(
                                "{name} grew +{} (+{:.0}%) since the previous scan.",
                                crate::models::format_bytes(top.delta_bytes),
                                top.delta_pct
                            )
                        };
                        if show(n, "Folder bloat spike detected", &body) {
                            h.bloat_alert_day = Some(res.day);
                        }
                    }
                    if let Some((ran_at, report)) = res.watchdog_ran {
                        h.watchdog_day = Some(res.day);
                        h.watchdog_last_run = Some(ran_at);
                        if report.deleted_items > 0 {
                            let _ = show(
                                n,
                                "Daily cleanup",
                                &format!(
                                    "Deleted {} old files across {} selected locations.",
                                    report.deleted_items, report.cleaned_targets
                                ),
                            );
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.bg_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let need_bloat_check = m.bloat_alert && h.bloat_alert_day != Some(day);
        let need_watchdog = p.auto_clean.due(now, h.watchdog_day);
        if (need_watchdog || (need_bloat_check && !(0..900).contains(&(stamp - self.bg_time))))
            && self.bg_rx.is_none()
        {
            self.bg_time = stamp;
            let (tx, rx) = std::sync::mpsc::channel();
            self.bg_rx = Some(rx);
            let drive_root = std::path::PathBuf::from(format!("{}:\\", m.drive));
            let auto_cfg = p.auto_clean.clone();
            std::thread::spawn(move || {
                let spikes = if need_bloat_check {
                    let mut tr =
                        crate::scanner::growth::trends(&drive_root, true).unwrap_or_default();
                    if tr.latest.is_none() {
                        tr = crate::scanner::growth::trends(&drive_root, false).unwrap_or_default();
                    }
                    tr.bloat_spikes
                } else {
                    Vec::new()
                };
                let watchdog_ran = if need_watchdog {
                    crate::actions::run_watchdog_clean(&auto_cfg)
                        .ok()
                        .map(|rep| (chrono::Local::now().timestamp(), rep))
                } else {
                    None
                };
                let _ = tx.send(BgTickResult {
                    day,
                    spikes,
                    watchdog_ran,
                });
            });
        }
        let ram = get_ram_summary();
        if ram.total_phys_bytes > 0 {
            let high = self.record(day, stamp, ram.memory_load_pct);
            if !m.ram_alert || ram.memory_load_pct < 90 {
                h.ram_high = false;
            }
            if m.ram_alert && high && !h.ram_high {
                h.ram_high = show(
                    n,
                    "High memory use",
                    "RAM has stayed at or above 90% for five minutes.",
                );
            }
        }
        if h.drive != m.drive {
            h.drive = m.drive.clone();
            h.previous_free = None;
            h.disk_low = false;
            self.disk_time = 0;
            self.free = None;
        }
        let due = m.summary_due(h.sent, day, now.hour(), now.minute());
        if !(0..900).contains(&(stamp - self.disk_time)) || due {
            self.disk_time = stamp;
            self.free = storage::free(&m.drive);
            if let Some(bytes) = self.free {
                let low = m.disk_alert && bytes < p.low_gib.saturating_mul(1 << 30);
                if !low {
                    h.disk_low = false;
                }
                if low && !h.disk_low {
                    h.disk_low = show(
                        n,
                        "Low disk space",
                        &format!("{}: has {:.1} GiB free.", m.drive, gib(bytes)),
                    );
                }
            }
        }
        if due && self.day == Some(day) && self.count > 0 {
            let mut body = format!(
                "RAM averaged {}%, peak {}% across {} samples today.",
                self.sum / u64::from(self.count),
                self.peak,
                self.count
            );
            if let Some(bytes) = self.free {
                body.push_str(&format!(" {}: {:.1} GiB free.", m.drive, gib(bytes)));
                if let Some(old) = h.previous_free {
                    body.push_str(&format!(
                        " {:+.1} GiB since the last summary.",
                        gib(bytes) - gib(old)
                    ));
                }
            }
            if show(n, "Daily usage summary", &body) {
                h.sent = Some(day);
                h.previous_free = self.free;
            }
        }
    }
}
fn gib(bytes: u64) -> f64 {
    bytes as f64 / 1073741824.0
}
fn open(report: bool) -> io::Result<()> {
    let h = unsafe { FindWindowW(null(), windows_sys::w!("DiskManagement")) };
    if !h.is_null() {
        unsafe {
            if report {
                SetPropW(
                    h,
                    windows_sys::w!("DiskManagement.OpenGrowth"),
                    1usize as HANDLE,
                );
            }
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            SetForegroundWindow(h);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(h, null(), 0);
        }
        return Ok(());
    }
    let mut cmd = Command::new(std::env::current_exe()?);
    if report {
        cmd.arg("--monitor-report");
    }
    cmd.spawn()?;
    Ok(())
}
pub fn open_app(report: bool) -> io::Result<()> {
    open(report)
}

pub fn open_cleanup() -> io::Result<()> {
    let h = unsafe { FindWindowW(null(), windows_sys::w!("DiskManagement")) };
    if h.is_null() {
        Command::new(std::env::current_exe()?).arg("--cleanup-review").spawn()?;
    } else {
        unsafe {
            if SetPropW(h, windows_sys::w!("DiskManagement.OpenCleanup"), 1usize as HANDLE) == 0 {
                return Err(io::Error::last_os_error());
            }
            if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); }
            SetForegroundWindow(h);
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(h, null(), 0);
        }
    }
    Ok(())
}

pub fn cleanup_requested() -> bool {
    let Some(h) = own_main_window() else { return false; };
    unsafe { !RemovePropW(h, windows_sys::w!("DiskManagement.OpenCleanup")).is_null() }
}
pub fn compute_popup_position(
    anchor_px: (i32, i32),
    work_area_px: (i32, i32, i32, i32),
    dpi_scale: f32,
    popup_size: (f32, f32),
) -> (f32, f32) {
    let scale = dpi_scale.max(0.5);
    let ax = anchor_px.0 as f32 / scale;
    let ay = anchor_px.1 as f32 / scale;
    let wl = work_area_px.0 as f32 / scale;
    let wt = work_area_px.1 as f32 / scale;
    let wr = work_area_px.2 as f32 / scale;
    let wb = work_area_px.3 as f32 / scale;
    let (pw, ph) = popup_size;
    let max_x = (wr - pw - 8.0).max(wl + 8.0);
    let max_y = (wb - ph - 8.0).max(wt + 8.0);
    let x = (ax - pw * 0.5).clamp(wl + 8.0, max_x);
    let above_y = ay - ph - 10.0;
    let y = if above_y >= wt + 8.0 {
        above_y.clamp(wt + 8.0, max_y)
    } else {
        (ay + 10.0).clamp(wt + 8.0, max_y)
    };
    (x.round(), y.round())
}
fn close_popup() {
    let h = unsafe { FindWindowW(null(), wide(POPUP_TITLE).as_ptr()) };
    if !h.is_null() {
        unsafe {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
}
fn toggle_popup(hwnd: HWND) -> io::Result<()> {
    let existing = unsafe { FindWindowW(null(), wide(POPUP_TITLE).as_ptr()) };
    if !existing.is_null() {
        close_popup();
        return Ok(());
    }
    let anchor = unsafe {
        let mut nii: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        nii.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
        nii.hWnd = hwnd;
        nii.uID = 1;
        let mut rc = RECT::default();
        if Shell_NotifyIconGetRect(&nii, &mut rc) == 0 {
            let y = if rc.top > 0 { rc.top } else { rc.bottom };
            ((rc.left + rc.right) / 2, y)
        } else {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            (pt.x, pt.y)
        }
    };
    let work_area = unsafe {
        let mut rc = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut rc as *mut _ as *mut _, 0) != 0 {
            (rc.left, rc.top, rc.right, rc.bottom)
        } else {
            (0, 0, 1920, 1040)
        }
    };
    let dpi_scale = unsafe {
        let dc = windows_sys::Win32::Graphics::Gdi::GetDC(null_mut());
        let px = if dc.is_null() {
            96
        } else {
            let v = windows_sys::Win32::Graphics::Gdi::GetDeviceCaps(
                dc,
                windows_sys::Win32::Graphics::Gdi::LOGPIXELSX as i32,
            );
            windows_sys::Win32::Graphics::Gdi::ReleaseDC(null_mut(), dc);
            if v > 0 { v } else { 96 }
        };
        px as f32 / 96.0
    };
    let (x, y) = compute_popup_position(
        anchor,
        work_area,
        dpi_scale,
        (
            crate::ui::tray_popup::POPUP_WIDTH,
            crate::ui::tray_popup::POPUP_HEIGHT,
        ),
    );
    Command::new(std::env::current_exe()?)
        .args(["--tray-popup", "--pos", &format!("{x:.0},{y:.0}")])
        .spawn()?;
    Ok(())
}
fn own_main_window() -> Option<HWND> {
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut pid);
            if pid == std::process::id() {
                return Some(fg);
            }
        }
        let h = FindWindowW(null(), windows_sys::w!("DiskManagement"));
        if !h.is_null() {
            pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() {
                return Some(h);
            }
        }
        None
    }
}
pub fn report_requested() -> bool {
    let Some(h) = own_main_window() else {
        return false;
    };
    unsafe { !RemovePropW(h, windows_sys::w!("DiskManagement.OpenGrowth")).is_null() }
}
pub fn handoff_scan(dir: &std::path::Path) -> io::Result<bool> {
    let h = unsafe { FindWindowW(null(), windows_sys::w!("DiskManagement")) };
    if h.is_null() {
        return Ok(false);
    }
    let data = storage::data_dir();
    fs::create_dir_all(&data)?;
    let pending = data.join("pending-scan.txt");
    let tmp = data.join(format!("pending-scan-{}.tmp", std::process::id()));
    fs::write(&tmp, dir.to_string_lossy().as_bytes())?;
    fs::rename(tmp, pending)?;
    unsafe {
        SetPropW(
            h,
            windows_sys::w!("DiskManagement.OpenScan"),
            1usize as HANDLE,
        );
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(h, null(), 0);
    }
    Ok(true)
}
pub fn scan_requested() -> Option<std::path::PathBuf> {
    let h = own_main_window()?;
    let signaled = unsafe { !RemovePropW(h, windows_sys::w!("DiskManagement.OpenScan")).is_null() };
    if !signaled {
        return None;
    }
    let pending = storage::data_dir().join("pending-scan.txt");
    let raw = fs::read_to_string(&pending).ok()?;
    let _ = fs::remove_file(&pending);
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| std::path::PathBuf::from(trimmed))
}
pub fn last_cleanup_epoch() -> Option<i64> {
    let bytes = fs::read(storage::data_dir().join("monitor-history.json")).ok()?;
    serde_json::from_slice::<History>(&bytes)
        .ok()?
        .watchdog_last_run
}

pub fn reload() {
    let hwnd = window();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, RELOAD, 0, 0);
        }
    }
}
pub fn stop_for_update() {
    close_popup();
    let hwnd = window();
    if !hwnd.is_null() {
        unsafe {
            PostMessageW(hwnd, QUIT, 0, 0);
        }
    }
}
fn menu(h: HWND, paused: bool) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        for (id, label) in [
            (1, "Quick Monitor"),
            (2, "Open DiskManagement"),
            (
                3,
                if paused {
                    "Resume monitoring"
                } else {
                    "Pause for one hour"
                },
            ),
            (4, "Quit monitor"),
        ] {
            AppendMenuW(menu, MF_STRING, id, wide(label).as_ptr());
        }
        let mut pos = POINT::default();
        GetCursorPos(&mut pos);
        SetForegroundWindow(h);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            h,
            null(),
        );
        DestroyMenu(menu);
        id as usize
    }
}
pub fn run() -> io::Result<()> {
    let dir = storage::data_dir();
    fs::create_dir_all(&dir)?;
    let _lock = match fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(dir.join("monitor.lock"))
    {
        Ok(file) => file,
        Err(err) if err.raw_os_error() == Some(32) => return Ok(()),
        Err(err) => return Err(err),
    };
    let read = storage::reload_preferences;
    let mut prefs = read()?;
    if !prefs.monitor.enabled {
        return Ok(());
    }
    unsafe {
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(io::Error::last_os_error());
        }
        let hwnd = CreateWindowExW(
            0,
            CLASS,
            wide(&dir.to_string_lossy()).as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut image = crate::ui::icons::app_window_icon();
        for px in image.rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let mask = vec![0u8; (image.width as usize).div_ceil(16) * 2 * image.height as usize];
        let icon = CreateIcon(
            instance,
            image.width as i32,
            image.height as i32,
            1,
            32,
            mask.as_ptr(),
            image.rgba.as_ptr(),
        );
        let mut n = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uCallbackMessage: CALLBACK,
            hIcon: icon,
            ..Default::default()
        };
        fill(&mut n.szTip, "DiskManagement · Background monitor");

        ensure_icon(&mut n);
        if SetTimer(hwnd, SAMPLE_TIMER, 60_000, None) == 0 {
            return Err(io::Error::last_os_error());
        }
        PostMessageW(hwnd, WM_TIMER, SAMPLE_TIMER, 0);
        let path = dir.join("monitor-history.json");
        let mut history: History = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut persisted = serde_json::to_vec(&history)?;
        let mut samples = Samples::default();
        let mut paused_until = 0;
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, null_mut(), 0, 0);
            if status < 0 {
                return Err(io::Error::last_os_error());
            }
            if status == 0 {
                break;
            }
            let now = Local::now().timestamp();
            match msg.message {
                RELOAD => {
                    prefs = read()?;
                    if !prefs.monitor.enabled {
                        close_popup();
                        break;
                    }
                    samples.disk_time = 0;
                }
                QUIT => {
                    close_popup();
                    break;
                }
                TASKBAR_READY | REPAIR_ICON => ensure_icon(&mut n),
                HARDWARE_READY if now >= paused_until => samples.update_hardware(&prefs, &mut n),
                WM_TIMER if msg.wParam == ICON_RETRY_TIMER => ensure_icon(&mut n),
                WM_TIMER if msg.wParam == SAMPLE_TIMER => {
                    ensure_icon(&mut n);
                    if now >= paused_until {
                        samples.tick(&prefs, &mut history, &mut n);
                        let bytes = serde_json::to_vec(&history)?;
                        if bytes != persisted {
                            let tmp = path.with_extension("tmp");
                            if fs::write(&tmp, &bytes)
                                .and_then(|_| fs::rename(&tmp, &path))
                                .is_ok()
                            {
                                persisted = bytes;
                            }
                        }
                    }
                }
                EVENT => match msg.lParam as u32 {
                    WM_LBUTTONUP => {
                        let _ = toggle_popup(hwnd);
                    }
                    NIN_BALLOONUSERCLICK => {
                        let _ = open(true);
                    }
                    WM_RBUTTONUP => match menu(hwnd, now < paused_until) {
                        1 => {
                            let _ = toggle_popup(hwnd);
                        }
                        2 => {
                            let _ = open(false);
                        }
                        3 => {
                            paused_until = if now < paused_until { 0 } else { now + 3600 };
                            samples.high_since = None;
                        }
                        4 => {
                            close_popup();
                            break;
                        }
                        _ => {}
                    },
                    _ => {}
                },
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        Shell_NotifyIconW(NIM_DELETE, &n);
        DestroyWindow(hwnd);
        DestroyIcon(icon);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_catches_up_once_after_resume() {
        let day = Local::now().date_naive();
        let m = Settings::default();
        assert!(!m.summary_due(None, day, 17, 59));
        assert!(m.summary_due(day.pred_opt(), day, 21, 0));
        assert!(!m.summary_due(Some(day), day, 21, 1));
    }
    #[test]
    fn sustained_pressure_requires_unbroken_samples() {
        let day = Local::now().date_naive();
        let mut s = Samples::default();
        for i in 0..5 {
            assert!(!s.record(day, 1000 + i * 60, 95));
        }
        assert!(s.record(day, 1300, 95));
        assert!(!s.record(day, 1900, 95));
        assert!(!s.record(day, 1960, 75));
        assert!(!s.record(day, 2020, 95));
    }
    #[test]
    fn popup_position_stays_inside_work_area_across_dpi_and_edges() {
        let (x, y) = compute_popup_position((1820, 1040), (0, 0, 1920, 1032), 1.0, (410.0, 520.0));
        assert!(x >= 8.0 && x + 410.0 <= 1912.0);
        assert!(y >= 8.0 && y + 520.0 <= 1024.0);

        let (x2, y2) =
            compute_popup_position((2600, 1520), (0, 0, 2880, 1548), 1.5, (410.0, 520.0));
        assert!(x2 >= 8.0 && x2 + 410.0 <= 1912.0);
        assert!(y2 >= 8.0 && y2 + 520.0 <= 1024.0);

        let (xt, yt) = compute_popup_position((1800, 36), (0, 40, 1920, 1080), 1.0, (410.0, 520.0));
        assert!(xt >= 8.0 && xt + 410.0 <= 1912.0);
        assert!(yt >= 48.0 && yt + 520.0 <= 1072.0);
    }
}
