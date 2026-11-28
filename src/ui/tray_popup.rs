use crate::models::{DriveInfo, format_bytes};
use crate::scanner::drives::list_drives;
use crate::scanner::growth::{GrowthPoint, GrowthTimeframe, aggregate_series, load_series};
use crate::scanner::performance::{Adapter, Sample, Sampler};
use crate::storage;
use crate::ui::icons::NavIcon;
use crate::ui::theme::{
    AppTheme, BtnStyle, accent, apply_app_theme, area_trend_chart, bg_elevated, bg_surface, border,
    colors, donut_gauge, icon_circle, status_badge, status_crit, status_safe, status_warn,
    text_dim, text_muted, text_primary, toolbar_btn, truncate_middle,
};
use chrono::{Days, Local};
use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const POPUP_WIDTH: f32 = 410.0;
pub const POPUP_HEIGHT: f32 = 586.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupDiskFilter {
    Today,
    Week,
    Month,
    Year,
}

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
    sample_rx: Option<Receiver<Sample>>,
    stop: Arc<AtomicBool>,
    drives: Vec<DriveInfo>,
    selected_drive: String,
    loaded_drive: String,
    disk_filter: PopupDiskFilter,
    growth_series: Vec<GrowthPoint>,
    opened_at: Instant,
    ever_focused: bool,
    theme_applied: bool,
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
        let growth_series = load_series(&PathBuf::from(format!("{selected_drive}:\\")), true)
            .unwrap_or_default();

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut sampler = Sampler::new();
            let _ = tx.send(sampler.collect());
            std::thread::sleep(Duration::from_millis(450));
            while !stop_bg.load(Ordering::Acquire) {
                if tx.send(sampler.collect()).is_err() {
                    break;
                }
                for _ in 0..15 {
                    if stop_bg.load(Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });

        Self {
            sample: Sample::default(),
            sample_rx: Some(rx),
            stop,
            drives,
            loaded_drive: selected_drive.clone(),
            selected_drive,
            disk_filter: PopupDiskFilter::Today,
            growth_series,
            opened_at: Instant::now(),
            ever_focused: false,
            theme_applied: false,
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
            adapters: vec![Adapter {
                id: 1,
                name: "NVIDIA RTX 5060 Ti".into(),
                dedicated_capacity: Some(16 * GIB),
                shared_capacity: Some(8 * GIB),
                dedicated: Some(2640 * MIB),
                shared: Some(284 * MIB),
                load: Some(22.0),
                temperature_c: Some(52),
                ..Default::default()
            }],
            sampled_at: Some(Local::now()),
            ..Default::default()
        };
        let growth_series = vec![
            GrowthPoint { date: d(30), used_bytes: 578 * GIB, free_bytes: Some(352 * GIB) },
            GrowthPoint { date: d(24), used_bytes: 583 * GIB, free_bytes: Some(347 * GIB) },
            GrowthPoint { date: d(18), used_bytes: 590 * GIB, free_bytes: Some(340 * GIB) },
            GrowthPoint { date: d(12), used_bytes: 586 * GIB, free_bytes: Some(344 * GIB) },
            GrowthPoint { date: d(6), used_bytes: 599 * GIB, free_bytes: Some(331 * GIB) },
            GrowthPoint { date: d(3), used_bytes: 604 * GIB, free_bytes: Some(326 * GIB) },
            GrowthPoint { date: d(1), used_bytes: 608 * GIB, free_bytes: Some(322 * GIB) },
            GrowthPoint { date: today, used_bytes: 612 * GIB, free_bytes: Some(318 * GIB) },
        ];

        Self {
            sample,
            sample_rx: None,
            stop: Arc::new(AtomicBool::new(true)),
            drives,
            selected_drive: "C".into(),
            loaded_drive: "C".into(),
            disk_filter: PopupDiskFilter::Today,
            growth_series,
            opened_at: Instant::now(),
            ever_focused: false,
            theme_applied: false,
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

    fn render_contents(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.theme_applied {
            apply_app_theme(ctx, &AppTheme::dark());
            self.theme_applied = true;
        }

        if let Some(rx) = &self.sample_rx {
            while let Ok(s) = rx.try_recv() {
                self.sample = s;
            }
        }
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
        egui::Frame::new()
            .fill(c.background)
            .stroke(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), 90),
            ))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // --- HEADER ---
                let hdr_resp = ui.horizontal(|ui| {
                    icon_circle(ui, 24.0, NavIcon::DiskUsage, accent());
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("DiskManagement")
                            .size(13.5)
                            .strong()
                            .color(text_primary()),
                    );
                    status_badge(ui, "Live", status_safe());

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
                    });
                });
                let hdr_drag = hdr_resp.response.interact(Sense::drag());
                if hdr_drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.add_space(8.0);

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

                let adapter = self
                    .sample
                    .adapters
                    .iter()
                    .max_by_key(|a| (a.dedicated.unwrap_or(0), a.dedicated_capacity.unwrap_or(0)));
                let gpu_pct = adapter.and_then(|a| a.load).map(|v| v as f32);
                let gpu_ratio = gpu_pct.map(|v| v / 100.0).unwrap_or(0.0);
                let gpu_txt = gpu_pct
                    .map(|v| format!("{v:.0}%"))
                    .unwrap_or_else(|| "--".into());
                let gpu_sub = adapter
                    .map(|a| truncate_middle(&a.name, 14))
                    .unwrap_or_else(|| "No discrete GPU".into());

                let temp_c = adapter.and_then(|a| a.temperature_c);
                let temp_ratio = temp_c.map(|t| (t as f32 / 95.0).clamp(0.0, 1.0)).unwrap_or(0.0);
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

                ui.columns(3, |cols| {
                    mini_donut_tile(
                        &mut cols[0],
                        "CPU",
                        &cpu_sub,
                        anim("tray_cpu", cpu_ratio),
                        pct_color(cpu_ratio),
                        &cpu_txt,
                    );
                    mini_donut_tile(
                        &mut cols[1],
                        "GPU",
                        &gpu_sub,
                        anim("tray_gpu", gpu_ratio),
                        pct_color(gpu_ratio),
                        &gpu_txt,
                    );
                    mini_donut_tile(
                        &mut cols[2],
                        "Temp",
                        "GPU Thermal",
                        anim("tray_temp", temp_ratio),
                        temp_col,
                        &temp_txt,
                    );
                });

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

                let vram_used = adapter.and_then(|a| a.dedicated);
                let vram_total = adapter.and_then(|a| a.dedicated_capacity);
                let vram_ratio = match (vram_used, vram_total) {
                    (Some(u), Some(t)) if t > 0 => (u as f32 / t as f32).clamp(0.0, 1.0),
                    _ => 0.0,
                };
                let vram_pct_txt = vram_total
                    .filter(|&t| t > 0)
                    .map(|_| format!("{:.0}%", vram_ratio * 100.0))
                    .unwrap_or_else(|| "--".into());
                let vram_val_txt = match (vram_used, vram_total) {
                    (Some(u), Some(t)) if t > 0 => format!("{} / {}", compact_gb(u), compact_gb(t)),
                    _ => "N/A".into(),
                };

                ui.columns(2, |cols| {
                    wide_donut_tile(
                        &mut cols[0],
                        NavIcon::Ram,
                        "RAM",
                        &ram_val_txt,
                        "System Memory",
                        anim("tray_ram", ram_ratio),
                        pct_color(ram_ratio),
                        &ram_pct_txt,
                    );
                    wide_donut_tile(
                        &mut cols[1],
                        NavIcon::GpuVram,
                        "VRAM",
                        &vram_val_txt,
                        "Dedicated GPU",
                        anim("tray_vram", vram_ratio),
                        pct_color(vram_ratio),
                        &vram_pct_txt,
                    );
                });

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
                            ui.label(
                                RichText::new("Disk Usage")
                                    .size(13.0)
                                    .strong()
                                    .color(text_primary()),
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
                                        egui::ComboBox::from_id_salt("tray_popup_drive_pick")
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
                                ui.horizontal(|ui| {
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
                                            RichText::new(span_lbl).size(10.5).color(text_muted()),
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
                                if !chart.points.is_empty() {
                                    let min_b =
                                        chart.points.iter().map(|(_, b, _)| *b).min().unwrap_or(0);
                                    let max_b =
                                        chart.points.iter().map(|(_, b, _)| *b).max().unwrap_or(0);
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
                                        124.0,
                                    );
                                } else {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(ui.available_width(), 124.0),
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
                                ui.horizontal(|ui| {
                                    donut_gauge(
                                        ui,
                                        66.0,
                                        anim("tray_disk_today", d_ratio),
                                        d_col,
                                        &format!("{:.0}%", d_ratio * 100.0),
                                    );
                                    ui.add_space(10.0);
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} / {}",
                                                format_bytes(d.used_bytes),
                                                format_bytes(d.total_bytes)
                                            ))
                                            .size(13.0)
                                            .strong()
                                            .color(text_primary()),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} free on {}:\\",
                                                format_bytes(d.free_bytes),
                                                d.letter
                                            ))
                                            .size(11.0)
                                            .color(d_col),
                                        );
                                        ui.add_space(2.0);
                                        if let Some(prev) =
                                            self.growth_series.iter().rfind(|p| p.date < today)
                                        {
                                            let delta =
                                                (d.used_bytes as i128) - (prev.used_bytes as i128);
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
                                            ui.label(
                                                RichText::new(
                                                    "Live today · Scan in app for daily delta",
                                                )
                                                .size(10.5)
                                                .color(text_muted()),
                                            );
                                        }
                                    });
                                });

                                if self.drives.len() > 1 {
                                    ui.add_space(4.0);
                                    for other in self.drives.iter().take(2) {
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
                                                    ui.label(
                                                        RichText::new(truncate_middle(
                                                            &other.label,
                                                            12,
                                                        ))
                                                        .size(10.5)
                                                        .color(text_muted()),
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
                                                                    format_bytes(other.free_bytes)
                                                                ))
                                                                .size(10.5)
                                                                .monospace()
                                                                .color(bcol),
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
                                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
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

                ui.add_space(6.0);

                // --- FOOTER ---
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
                                RichText::new("GitHub ↗")
                                    .size(10.5)
                                    .color(accent()),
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
                    ui.label(RichText::new(format!("· v{}", crate::updater::CURRENT_VERSION)).size(10.0).color(text_dim()));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let link = ui
                            .add(
                                egui::Label::new(
                                    RichText::new("Growth & Alerts ›")
                                        .size(11.0)
                                        .color(accent()),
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
    }

    fn step_screenshot(&mut self, ctx: &egui::Context) {
        let Some(ref dir) = self.screenshot_dir else {
            return;
        };
        if self.screenshot_in_flight.load(Ordering::Acquire) {
            ctx.request_repaint();
            return;
        }
        const SHOTS: [(&str, PopupDiskFilter); 2] = [
            ("tray-popup-today.png", PopupDiskFilter::Today),
            ("tray-popup-month.png", PopupDiskFilter::Month),
        ];
        if self.screenshot_step >= SHOTS.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let (name, filter) = SHOTS[self.screenshot_step];
        if self.screenshot_frames == 0 {
            self.disk_filter = filter;
        }
        self.screenshot_frames += 1;
        if self.screenshot_frames >= 8 {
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

fn mini_donut_tile(
    ui: &mut egui::Ui,
    title: &str,
    sub: &str,
    ratio: f32,
    ring_col: Color32,
    center_txt: &str,
) {
    egui::Frame::new()
        .fill(bg_surface())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                donut_gauge(ui, 54.0, ratio, ring_col, center_txt);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(title)
                        .size(12.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.label(RichText::new(sub).size(10.0).color(text_muted()));
            });
        });
}

fn wide_donut_tile(
    ui: &mut egui::Ui,
    icon: NavIcon,
    title: &str,
    value: &str,
    detail: &str,
    ratio: f32,
    ring_col: Color32,
    center_txt: &str,
) {
    egui::Frame::new()
        .fill(bg_surface())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                donut_gauge(ui, 48.0, ratio, ring_col, center_txt);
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
                    ui.label(
                        RichText::new(value)
                            .size(11.5)
                            .strong()
                            .color(text_primary()),
                    );
                    ui.label(RichText::new(detail).size(10.0).color(text_muted()));
                });
            });
        });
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
                    egui::vec2(POPUP_WIDTH, POPUP_HEIGHT),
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
            assert!(!out.shapes.is_empty(), "empty render for {filter:?}");
        }
    }
}
