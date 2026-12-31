mod sensors;
use crate::models::format_bytes;
use crate::scanner::hardware_health::{HealthReport, read_health};
use crate::scanner::ollama::{self, OllamaLoadedModel};
use crate::scanner::performance::{Adapter, Sample, Sampler};
use crate::scanner::ram::{classify_process_safety, terminate_process_safe};
use crate::ui::theme::{
    card_frame, kpi_tile, section_header, status_crit, status_safe, status_warn, text_dim,
    text_muted, text_primary,
};
use egui::{RichText, Stroke};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_secs(1);
const OLLAMA_INTERVAL: Duration = Duration::from_secs(5);
const HEAVY_VRAM_THRESHOLD: u64 = 200 * 1024 * 1024; // 200 MB

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resource {
    Health,
    Cpu,
    Gpu,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GpuSort {
    Dedicated,
    Shared,
    Load,
}

struct Point {
    at: Instant,
    cpu: Option<f64>,
    ram: Option<f64>,
    adapters: HashMap<u64, (Option<f64>, Option<f64>)>,
}

pub struct PerformanceView {
    tx: SyncSender<()>,
    rx: Receiver<Sample>,
    last_request: Option<Instant>,
    pending: bool,
    pub sample: Sample,
    history: VecDeque<Point>,
    resource: Resource,
    adapter: Option<u64>,
    paused: bool,
    process_filter: String,
    pinned: HashSet<(u32, String)>,
    export_status: Option<String>,
    gpu_sort: GpuSort,
    hide_protected_gpu: bool,
    selected_vram_pids: HashSet<u32>,
    pending_end_pid: Option<u32>,
    confirm_batch_vram: bool,
    vram_status: Option<String>,
    ollama_models: Vec<OllamaLoadedModel>,
    ollama_online: bool,
    ollama_last_poll: Option<Instant>,
    ollama_rx: Option<Receiver<Option<Vec<OllamaLoadedModel>>>>,
    ollama_unload_rx: Option<Receiver<Result<String, String>>>,
    ollama_busy: bool,
    init_started: Instant,
    health_request: Option<Receiver<Result<HealthReport, String>>>,
    disk_health: Option<Result<HealthReport, String>>,
    sensors: sensors::Sensors,
    write_history: Option<(Instant, std::io::Result<Vec<crate::write_history::Reading>>)>,
    write_trace: Option<Receiver<std::io::Result<()>>>,
    write_trace_status: Option<(String, bool)>,
}

impl Default for PerformanceView {
    fn default() -> Self {
        let (tx, requests) = mpsc::sync_channel(1);
        let (results, rx) = mpsc::channel();
        // Initialize the provider only when a page asks for its first sample.
        std::thread::spawn(move || {
            let mut sampler = None;
            while requests.recv().is_ok() {
                let sampler = sampler.get_or_insert_with(Sampler::new);
                if results.send(sampler.collect()).is_err() {
                    break;
                }
            }
        });
        Self {
            tx,
            rx,
            last_request: None,
            pending: false,
            sample: Sample::default(),
            history: VecDeque::new(),
            resource: Resource::Health,
            adapter: None,
            paused: false,
            process_filter: String::new(),
            pinned: HashSet::new(),
            export_status: None,
            gpu_sort: GpuSort::Dedicated,
            hide_protected_gpu: false,
            selected_vram_pids: HashSet::new(),
            pending_end_pid: None,
            confirm_batch_vram: false,
            vram_status: None,
            ollama_models: Vec::new(),
            ollama_online: false,
            ollama_last_poll: None,
            ollama_rx: None,
            ollama_unload_rx: None,
            ollama_busy: false,
            init_started: Instant::now(),
            health_request: None,
            disk_health: None,
            sensors: Default::default(),
            write_history: None,
            write_trace: None,
            write_trace_status: None,
        }
    }
}

pub struct OverviewTelemetry {
    pub cpu_pct: Option<f32>,
    pub cpu_name: String,
    pub gpu_pct: Option<f32>,
    pub gpu_name: String,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub ram_used: Option<u64>,
    pub ram_total: Option<u64>,
}

impl PerformanceView {
    pub fn set_demo_sample(&mut self) {
        self.sensors.demo = true;
        const GIB: u64 = 1024 * 1024 * 1024;
        const MIB: u64 = 1024 * 1024;
        self.paused = true;
        self.resource = Resource::Health;
        self.disk_health = Some(Ok(crate::scanner::hardware_health::demo_health()));
        self.sample = Sample {
            cpu_name: "AMD Ryzen 7 8700F 8-Core Processor".into(),
            physical_cores: Some(8),
            logical_cores: 16,
            cpu: Some(34.0),
            ram_used: Some(10 * GIB + 240 * MIB),
            ram_total: Some(16 * GIB),
            adapters: vec![Adapter {
                id: 1,
                name: "NVIDIA GeForce RTX 5060 Ti".into(),
                dedicated_capacity: Some(16 * GIB),
                shared_capacity: Some(8 * GIB),
                dedicated: Some(2640 * MIB),
                shared: Some(284 * MIB),
                load: Some(18.0),
                temperature_c: Some(51),
                ..Default::default()
            }],
            sampled_at: Some(chrono::Local::now()),
            ..Default::default()
        };
    }

    pub fn overview_telemetry(&self) -> OverviewTelemetry {
        let adapter = self
            .sample
            .adapters
            .iter()
            .max_by_key(|a| (a.dedicated.unwrap_or(0), a.dedicated_capacity.unwrap_or(0)));
        OverviewTelemetry {
            cpu_pct: self.sample.cpu.map(|v| v as f32),
            cpu_name: self.sample.cpu_name.clone(),
            gpu_pct: adapter.and_then(|a| a.load).map(|v| v as f32),
            gpu_name: adapter.map(|a| a.name.clone()).unwrap_or_default(),
            vram_used: adapter.and_then(|a| a.dedicated),
            vram_total: adapter.and_then(|a| a.dedicated_capacity),
            ram_used: self.sample.ram_used,
            ram_total: self.sample.ram_total,
        }
    }

    fn trigger_ollama_poll(&mut self, ctx: &egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.ollama_rx = Some(rx);
        self.ollama_last_poll = Some(Instant::now());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ollama::list_loaded_models());
            ctx.request_repaint();
        });
    }

    pub fn tick(&mut self, ctx: &egui::Context, live: bool, overview: bool) {
        if let Some(rx) = &self.ollama_rx {
            if let Ok(res) = rx.try_recv() {
                self.ollama_rx = None;
                match res {
                    Some(models) => {
                        self.ollama_online = true;
                        self.ollama_models = models;
                    }
                    None => {
                        self.ollama_online = false;
                        self.ollama_models.clear();
                    }
                }
            }
        }
        if let Some(rx) = &self.ollama_unload_rx {
            if let Ok(res) = rx.try_recv() {
                self.ollama_unload_rx = None;
                self.ollama_busy = false;
                self.vram_status = Some(match res {
                    Ok(msg) => msg,
                    Err(e) => e,
                });
                self.trigger_ollama_poll(ctx);
                self.last_request = None;
            }
        }
        if live
            && self.ollama_rx.is_none()
            && self
                .ollama_last_poll
                .is_none_or(|at| at.elapsed() >= OLLAMA_INTERVAL)
        {
            self.trigger_ollama_poll(ctx);
        }

        while let Ok(sample) = self.rx.try_recv() {
            self.pending = false;
            if self.paused {
                continue;
            }
            self.history.push_back(Point {
                at: Instant::now(),
                cpu: sample.cpu,
                ram: percent(sample.ram_used, sample.ram_total),
                adapters: sample
                    .adapters
                    .iter()
                    .map(|gpu| {
                        (
                            gpu.id,
                            (gpu.load, percent(gpu.dedicated, gpu.dedicated_capacity)),
                        )
                    })
                    .collect(),
            });
            self.sensors.sample(&sample);
            self.sample = sample;
        }
        if self.paused || (!live && !overview) {
            return;
        }
        let interval = if live {
            INTERVAL
        } else {
            Duration::from_secs(5)
        };
        if !self.pending && self.last_request.is_none_or(|at| at.elapsed() >= interval) {
            self.pending = self.tx.try_send(()).is_ok();
            self.last_request = Some(Instant::now());
        }
        ctx.request_repaint_after(if self.pending {
            Duration::from_millis(100)
        } else {
            interval
        });
    }

    #[allow(dead_code)]
    pub fn overview(&self, ui: &mut egui::Ui) -> Option<bool> {
        let adapter = self
            .sample
            .adapters
            .iter()
            .max_by_key(|a| (a.dedicated.unwrap_or(0), a.dedicated_capacity.unwrap_or(0)));
        let vram_value = adapter
            .and_then(|gpu| gpu.dedicated.map(format_bytes))
            .unwrap_or_else(|| "—".into());
        let vram_detail = adapter.and_then(|gpu| {
            gpu.dedicated_capacity.filter(|&c| c > 0).map(|cap| {
                let pct_v = gpu.dedicated.unwrap_or(0) as f64 / cap as f64 * 100.0;
                format!("of {} ({pct_v:.0}%)", format_bytes(cap))
            })
        });
        let ram_pct = pct(percent(self.sample.ram_used, self.sample.ram_total));
        let ram_detail = match (self.sample.ram_used, self.sample.ram_total) {
            (Some(u), Some(t)) => Some(format!("{} / {}", format_bytes(u), format_bytes(t))),
            _ => None,
        };
        let gpu_detail = adapter.map(|a| a.name.as_str());
        let cpu_detail = if self.sample.cpu_name.is_empty() {
            None
        } else {
            Some(self.sample.cpu_name.as_str())
        };

        let mut nav: Option<bool> = None;
        let cols = if ui.available_width() >= 660.0 { 4 } else { 2 };
        if cols == 4 {
            ui.columns(4, |c| {
                if kpi_tile(&mut c[0], "CPU", &pct(self.sample.cpu), cpu_detail, None).clicked() {
                    nav = Some(false);
                }
                if kpi_tile(
                    &mut c[1],
                    "GPU",
                    &pct(adapter.and_then(|g| g.load)),
                    gpu_detail,
                    None,
                )
                .clicked()
                {
                    nav = Some(false);
                }
                if kpi_tile(&mut c[2], "VRAM", &vram_value, vram_detail.as_deref(), None).clicked()
                {
                    nav = Some(false);
                }
                if kpi_tile(&mut c[3], "RAM", &ram_pct, ram_detail.as_deref(), None).clicked() {
                    nav = Some(true);
                }
            });
        } else {
            ui.columns(2, |c| {
                if kpi_tile(&mut c[0], "CPU", &pct(self.sample.cpu), cpu_detail, None).clicked() {
                    nav = Some(false);
                }
                if kpi_tile(
                    &mut c[1],
                    "GPU",
                    &pct(adapter.and_then(|g| g.load)),
                    gpu_detail,
                    None,
                )
                .clicked()
                {
                    nav = Some(false);
                }
            });
            ui.add_space(6.0);
            ui.columns(2, |c| {
                if kpi_tile(&mut c[0], "VRAM", &vram_value, vram_detail.as_deref(), None).clicked()
                {
                    nav = Some(false);
                }
                if kpi_tile(&mut c[1], "RAM", &ram_pct, ram_detail.as_deref(), None).clicked() {
                    nav = Some(true);
                }
            });
        }
        nav
    }

    fn refresh_health(&mut self, ctx: &egui::Context, manual: bool) {
        self.sensors.refreshed = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.health_request = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if manual {
                read_health()
            } else {
                crate::scanner::hardware_health::query_health()
            };
            let _ = tx.send(result.map_err(|err| err.to_string()));
            ctx.request_repaint();
        });
    }

    pub(super) fn overview_health(&mut self, ui: &mut egui::Ui) {
        self.health_header(ui);
        match &self.disk_health {
            Some(Ok(report)) => {
                for disk in &report.disks {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&disk.name);
                        let color = match disk.wear {
                            Some(90..) => status_crit(),
                            Some(80..) => status_warn(),
                            Some(_) => status_safe(),
                            None => text_muted(),
                        };
                        ui.colored_label(color, disk.summary());
                        ui.label(disk.wear_source());
                        ui.weak(format!("Windows: {}", disk.status));
                    });
                    if disk.wear.is_none() && let Some(reason) = &disk.diagnostic {
                        ui.weak(reason);
                    }
                }
            }
            Some(Err(reason)) => { ui.weak(reason); }
            None => {}
        }
        ui.separator();
    }

    fn health_header(&mut self, ui: &mut egui::Ui) {
        if !self.sensors.demo
            && self.health_request.is_none()
            && self
                .sensors
                .refreshed
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
        {
            self.refresh_health(ui.ctx(), false);
        }
        if let Some(request) = &self.health_request {
            match request.try_recv() {
                Ok(result) => {
                    if let Ok(report) = &result {
                        self.sensors.health(report);
                    }
                    self.disk_health = Some(result);
                    self.health_request = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.disk_health = Some(Err("Drive health check stopped.".into()));
                    self.health_request = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("SSD Health · estimated endurance left");
            if ui
                .add_enabled(
                    self.health_request.is_none(),
                    egui::Button::new("Check drives"),
                )
                .clicked()
            {
                self.refresh_health(ui.ctx(), true);
            }
            if self.health_request.is_some() {
                ui.spinner();
                ui.label("Reading drive sensors...");
            }
        });
    }

    fn render_write_history(&mut self, ui: &mut egui::Ui) {
        use crate::write_history;

        if self.sensors.demo {
            return;
        }
        if self.write_history.as_ref().is_none_or(|(checked, _)| {
            checked.elapsed() >= Duration::from_secs(30)
        }) {
            self.write_history = Some((Instant::now(), write_history::load()));
        }
        if let Some(request) = &self.write_trace {
            match request.try_recv() {
                Ok(result) => {
                    self.write_trace = None;
                    self.write_trace_status = Some(match result {
                        Ok(()) => ("Trace saved. Open the ETL in Windows Performance Analyzer and filter Disk Usage to Write.".into(), false),
                        Err(error) => (error.to_string(), true),
                    });
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.write_trace = None;
                    self.write_trace_status = Some(("Recorder stopped unexpectedly.".into(), true));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        card_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong("SSD write history");
            ui.weak("The tray saves one daily reading per supported SSD.");
            match self.write_history.as_ref().map(|(_, history)| history) {
                Some(Ok(history)) if !history.is_empty() => {
                    let mut drives = std::collections::BTreeMap::<_, Vec<_>>::new();
                    for row in history {
                        drives.entry(&row.identity).or_default().push(row);
                    }
                    for mut rows in drives.into_values() {
                        rows.sort_by_key(|row| row.date);
                        let latest = rows.last().expect("drive has readings");
                        ui.separator();
                        ui.strong(&latest.name);
                        ui.label(format!("Last reading {} · {:.2} TB lifetime writes", latest.date, latest.written_tb));
                        if let Some(wear) = latest.wear {
                            ui.label(format!("Wear used {wear}%"));
                        }
                        for days in [1, 7, 30] {
                            let text = write_history::delta(&rows, days).map_or_else(
                                || "Awaiting comparable readings".into(),
                                |(baseline, gb)| {
                                    let elapsed = (latest.date - baseline.date).num_days();
                                    format!("{gb:.2} GB since {} · {:.2} GB/day over {elapsed} d", baseline.date, gb / elapsed as f64)
                                },
                            );
                            ui.label(format!("{days}-day window · {text}"));
                        }
                    }
                }
                Some(Err(error)) => { ui.colored_label(status_warn(), error.to_string()); }
                _ => { ui.weak("No readings yet. Enable the tray monitor and wait for a supported SMART reading."); }
            }
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.write_trace.is_none(), egui::Button::new("Investigate writes")).clicked() {
                    let (tx, rx) = mpsc::channel();
                    self.write_trace = Some(rx);
                    self.write_trace_status = None;
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(write_history::request_trace());
                        ctx.request_repaint();
                    });
                }
                let directory = write_history::trace_dir();
                if directory.is_dir() && ui.button("Open traces").clicked() {
                    if let Err(error) = std::process::Command::new("explorer.exe").arg(directory).spawn() {
                        self.write_trace_status = Some((error.to_string(), true));
                    }
                }
            });
            ui.weak("Five-minute capture in memory. Requires administrator approval and saves process names and file paths in a local ETL.");
            if self.write_trace.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for approval or recording…");
                });
            }
            if let Some((message, error)) = &self.write_trace_status {
                if *error {
                    ui.colored_label(status_warn(), message);
                } else {
                    ui.label(message);
                }
            }
        });
        ui.add_space(8.0);
    }

    fn render_health(&mut self, ui: &mut egui::Ui) {
        self.health_header(ui);
        if let Some(result) = &self.disk_health {
            match result {
                Ok(report) if report.disks.is_empty() => {
                    ui.label("Windows reported no physical drives.");
                }
                Ok(report) => {
                    for (slot, disk) in report.disks.iter().enumerate() {
                        card_frame().show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            sensors::drive(ui, disk, slot);
                        });
                        ui.add_space(6.0);
                    }
                }
                Err(error) => {
                    ui.colored_label(status_warn(), error);
                }
            }
        }
        ui.weak(
            "Drive counters depend on the Windows driver. Missing counters show as unavailable.",
        );
        ui.add_space(8.0);
        self.render_write_history(ui);
        ui.strong("Live operating conditions");
        card_frame().show(ui, |ui| {
            let ram = self
                .sample
                .ram_used
                .zip(self.sample.ram_total)
                .filter(|(_, total)| *total > 0)
                .map(|(used, total)| format!("{} / {}", format_bytes(used), format_bytes(total)))
                .unwrap_or_else(|| "Unavailable".into());
            metric(ui, "RAM in use", &ram);
            if let Some(Ok(report)) = &self.disk_health {
                metric(
                    ui,
                    "Last Windows memory diagnostic",
                    &report.memory_diagnostic,
                );
                metric(ui, "Display driver recovery", &report.display_recovery);
            }
            metric(ui, "CPU usage", &pct(self.sample.cpu));
            for gpu in &self.sample.adapters {
                ui.separator();
                ui.strong(&gpu.name);
                metric(ui, "GPU usage", &pct(gpu.load));
                metric(
                    ui,
                    "Hardware thermal slowdown",
                    match gpu.sensors.thermal_slowdown {
                        Some(true) => "Active",
                        Some(false) => "Inactive",
                        None => "N/A",
                    },
                );
                metric(
                    ui,
                    "GPU temperature",
                    &gpu.temperature_c
                        .map_or_else(|| "Unavailable".into(), |temp| format!("{temp} °C")),
                );
                if let Some((used, total)) = gpu.dedicated.zip(gpu.dedicated_capacity) {
                    metric(
                        ui,
                        "Dedicated VRAM",
                        &format!("{} / {}", format_bytes(used), format_bytes(total)),
                    );
                }
            }
            if self.sample.adapters.is_empty() {
                ui.weak("GPU telemetry unavailable");
            }
        });
        self.sensors.render(ui);
    }

    pub fn render(&mut self, ui: &mut egui::Ui) -> bool {
        let mut memory_tools = false;
        let ctx = ui.ctx().clone();
        section_header(ui, "Hardware Monitor", None);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Resource::Health, "Health"),
                (Resource::Gpu, "GPU & VRAM"),
                (Resource::Cpu, "CPU"),
                (Resource::Memory, "RAM"),
            ] {
                ui.selectable_value(&mut self.resource, tab, label);
            }
            if self.resource == Resource::Health {
                return;
            }
            if ui
                .button(if self.paused { "Resume" } else { "Pause" })
                .clicked()
            {
                self.paused = !self.paused;
            }
            if ui
                .add_enabled(
                    self.sample.sampled_at.is_some(),
                    egui::Button::new("Export snapshot"),
                )
                .clicked()
            {
                self.export_status = Some(
                    match export(
                        &self.sample,
                        &self.sensors,
                        self.disk_health.as_ref().and_then(|r| r.as_ref().ok()),
                    ) {
                        Ok(path) => format!("Saved {}", path.display()),
                        Err(err) => format!("Export failed: {err}"),
                    },
                );
            }
        });
        if self.resource == Resource::Health {
            egui::ScrollArea::vertical()
                .id_salt("hardware_health")
                .show(ui, |ui| self.render_health(ui));
            return false;
        }
        if let Some(status) = &self.export_status {
            ui.label(status);
        }
        if let Some(at) = self.sample.sampled_at {
            ui.weak(format!(
                "{} · {}",
                if self.paused { "Paused" } else { "Last sample" },
                at.format("%H:%M:%S")
            ));
        } else {
            let pct = crate::ui::theme::estimated_loading_pct(self.init_started, 1100.0);
            crate::ui::theme::loading_bar(
                ui,
                pct,
                "Initializing Hardware Telemetry",
                Some("Querying CPU, DXGI GPU & VRAM counters..."),
            );
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        let now = if self.paused {
            self.history
                .back()
                .map_or_else(Instant::now, |point| point.at)
        } else {
            Instant::now()
        };
        while self
            .history
            .front()
            .is_some_and(|point| now.saturating_duration_since(point.at).as_secs_f32() > 60.)
        {
            self.history.pop_front();
        }
        egui::ScrollArea::vertical()
            .id_salt("performance_content")
            .show(ui, |ui| match self.resource {
                Resource::Health => {},
                Resource::Cpu => {
                    ui.strong(&self.sample.cpu_name);
                    ui.label(format!(
                        "{} physical cores · {} logical processors",
                        self.sample
                            .physical_cores
                            .map_or_else(|| "Unavailable".into(), |n| n.to_string()),
                        self.sample.logical_cores
                    ));
                    metric(ui, "CPU usage", &pct(self.sample.cpu));
                    chart(ui, &self.history, now, |point| point.cpu);
                    ui.collapsing("Logical processors", |ui| {
                        if self.sample.cores.is_empty() {
                            ui.label("Per-processor usage unavailable");
                        }
                        for (core, used) in &self.sample.cores {
                            ui.add(
                                egui::ProgressBar::new((*used / 100.) as f32)
                                    .text(format!("{core} · {used:.0}%")),
                            );
                        }
                    });
                    ui.collapsing("Temperature", |ui| {
                        ui.label("CPU sensor unavailable through Windows performance counters.");
                    });
                    self.processes(ui, None);
                }
                Resource::Gpu => {
                    if self.sample.adapters.is_empty() {
                        ui.label("GPU adapters unavailable");
                    } else {
                        let selected = self
                            .sample
                            .adapters
                            .iter()
                            .find(|gpu| Some(gpu.id) == self.adapter)
                            .unwrap_or(&self.sample.adapters[0]);
                        let mut id = selected.id;
                        egui::ComboBox::from_id_salt("performance_adapter")
                            .selected_text(&selected.name)
                            .show_ui(ui, |ui| {
                                for gpu in &self.sample.adapters {
                                    ui.selectable_value(&mut id, gpu.id, &gpu.name);
                                }
                            });
                        self.adapter = Some(id);
                        let gpu = self
                            .sample
                            .adapters
                            .iter()
                            .find(|gpu| gpu.id == id)
                            .unwrap()
                            .clone();
                        metric(ui, "GPU usage", &pct(gpu.load));
                        metric(
                            ui,
                            "Temperature",
                            &gpu.temperature_c
                                .map_or_else(|| "Unavailable".into(), |c| format!("{c} Â°C")),
                        );
                        chart(ui, &self.history, now, |point| {
                            point.adapters.get(&id).and_then(|metrics| metrics.0)
                        });
                        ui.add_space(8.);
                        let vram_used = gpu.dedicated.unwrap_or(0);
                        let vram_cap = gpu.dedicated_capacity.unwrap_or(0);
                        let vram_free = vram_cap.saturating_sub(vram_used);
                        let vram_ratio = if vram_cap > 0 {
                            (vram_used as f32 / vram_cap as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let (pressure_label, pressure_color) = if vram_ratio >= 0.85 {
                            ("Critical", status_crit())
                        } else if vram_ratio >= 0.70 {
                            ("High", status_warn())
                        } else {
                            ("Normal", status_safe())
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Dedicated VRAM");
                            ui.label(
                                RichText::new(format!(
                                    "{} / {} ({:.0}%)",
                                    bytes(gpu.dedicated),
                                    bytes(gpu.dedicated_capacity),
                                    vram_ratio * 100.0
                                ))
                                .strong()
                                .monospace(),
                            );
                            if vram_cap > 0 {
                                ui.weak(format!("· Free: {}", format_bytes(vram_free)));
                                ui.label(
                                    RichText::new(format!("· Pressure: {pressure_label}"))
                                        .strong()
                                        .color(pressure_color),
                                );
                            }
                        });
                        if vram_cap > 0 {
                            ui.add(
                                egui::ProgressBar::new(vram_ratio)
                                    .fill(pressure_color)
                                    .desired_height(6.0),
                            );
                            ui.add_space(4.);
                            chart(ui, &self.history, now, |point| {
                                point.adapters.get(&id).and_then(|metrics| metrics.1)
                            });
                        }
                        metric(
                            ui,
                            "Shared GPU memory",
                            &format!("{} / {}", bytes(gpu.shared), bytes(gpu.shared_capacity)),
                        );

                        if self.ollama_online || !self.ollama_models.is_empty() {
                            ui.add_space(8.0);
                            card_frame().show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Ollama Models in VRAM")
                                            .size(13.0)
                                            .strong()
                                            .color(text_primary()),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if !self.ollama_models.is_empty()
                                                && ui
                                                    .add_enabled(
                                                        !self.ollama_busy,
                                                        egui::Button::new("Unload All").small(),
                                                    )
                                                    .on_hover_text(
                                                        "Gracefully ask Ollama to evict all loaded models from VRAM",
                                                    )
                                                    .clicked()
                                            {
                                                let names: Vec<String> = self
                                                    .ollama_models
                                                    .iter()
                                                    .map(|m| m.name.clone())
                                                    .collect();
                                                let (tx, rx) = mpsc::channel();
                                                self.ollama_unload_rx = Some(rx);
                                                self.ollama_busy = true;
                                                let ctx_u = ctx.clone();
                                                std::thread::spawn(move || {
                                                    let mut freed = 0usize;
                                                    for name in names {
                                                        if ollama::unload_model(&name).is_ok() {
                                                            freed += 1;
                                                        }
                                                    }
                                                    let _ = tx.send(Ok(format!(
                                                        "Unloaded {freed} Ollama model(s) from VRAM."
                                                    )));
                                                    ctx_u.request_repaint();
                                                });
                                            }
                                            if ui
                                                .add_enabled(
                                                    self.ollama_rx.is_none(),
                                                    egui::Button::new("Refresh").small(),
                                                )
                                                .clicked()
                                            {
                                                self.trigger_ollama_poll(&ctx);
                                            }
                                        },
                                    );
                                });
                                if self.ollama_models.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "Ollama daemon is running; no models currently resident in VRAM.",
                                        )
                                        .size(11.5)
                                        .color(text_dim()),
                                    );
                                } else {
                                    ui.add_space(4.0);
                                    for model in self.ollama_models.clone() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(&model.name)
                                                    .strong()
                                                    .color(text_primary()),
                                            );
                                            ui.label(
                                                RichText::new(format_bytes(model.size_vram))
                                                    .monospace()
                                                    .color(status_warn()),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "VRAM (model total {})",
                                                    format_bytes(model.size_total)
                                                ))
                                                .size(11.5)
                                                .color(text_muted()),
                                            );
                                            if ui
                                                .add_enabled(
                                                    !self.ollama_busy,
                                                    egui::Button::new("Unload").small(),
                                                )
                                                .clicked()
                                            {
                                                let mname = model.name.clone();
                                                let (tx, rx) = mpsc::channel();
                                                self.ollama_unload_rx = Some(rx);
                                                self.ollama_busy = true;
                                                let ctx_u = ctx.clone();
                                                std::thread::spawn(move || {
                                                    let res = ollama::unload_model(&mname).map(|()| {
                                                        format!(
                                                            "Unloaded Ollama model {mname} from VRAM."
                                                        )
                                                    });
                                                    let _ = tx.send(res);
                                                    ctx_u.request_repaint();
                                                });
                                            }
                                        });
                                    }
                                }
                            });
                        }

                        self.processes(ui, Some(&gpu));
                    }
                }
                Resource::Memory => {
                    metric(
                        ui,
                        "Physical memory in use",
                        &format!(
                            "{} / {}",
                            bytes(self.sample.ram_used),
                            bytes(self.sample.ram_total)
                        ),
                    );
                    chart(ui, &self.history, now, |point| point.ram);
                    memory_tools = ui.button("Open memory tools").clicked();
                }
            });
        memory_tools
    }

    fn processes(&mut self, ui: &mut egui::Ui, gpu: Option<&Adapter>) {
        ui.add_space(12.);
        ui.separator();
        ui.strong(if gpu.is_some() {
            "VRAM & GPU Processes"
        } else {
            "Processes"
        });

        let names: HashMap<_, _> = self
            .sample
            .processes
            .iter()
            .map(|row| (row.pid, row.name.as_str()))
            .collect();

        if let Some(gpu) = gpu {
            if let Some(status) = self.vram_status.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(status).size(11.5).color(status_safe()));
                    if ui.small_button("Dismiss").clicked() {
                        self.vram_status = None;
                    }
                });
            }

            let filter = self.process_filter.trim().to_lowercase();
            struct VramRow {
                pid: u32,
                name: String,
                dedicated: u64,
                shared: u64,
                load: Option<f64>,
                protected: Option<&'static str>,
            }

            let mut vram_rows: Vec<VramRow> = gpu
                .processes
                .iter()
                .map(|row| {
                    let name = names
                        .get(&row.pid)
                        .map_or_else(|| format!("PID {}", row.pid), |n| (*n).to_owned());
                    let protected = classify_process_safety(row.pid, &name);
                    VramRow {
                        pid: row.pid,
                        name,
                        dedicated: row.dedicated.unwrap_or(0),
                        shared: row.shared.unwrap_or(0),
                        load: row.load,
                        protected,
                    }
                })
                .collect();

            let active_pids: HashSet<u32> = vram_rows.iter().map(|r| r.pid).collect();
            self.selected_vram_pids
                .retain(|pid| active_pids.contains(pid));

            let reclaimable_total: u64 = vram_rows
                .iter()
                .filter(|r| r.protected.is_none())
                .map(|r| r.dedicated)
                .sum();
            let selected_bytes: u64 = vram_rows
                .iter()
                .filter(|r| self.selected_vram_pids.contains(&r.pid))
                .map(|r| r.dedicated)
                .sum();

            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.process_filter)
                        .hint_text("Filter by name or PID")
                        .desired_width(180.0),
                );
                ui.checkbox(&mut self.hide_protected_gpu, "Hide protected");
                ui.label(RichText::new("Sort:").size(11.5).color(text_dim()));
                ui.selectable_value(&mut self.gpu_sort, GpuSort::Dedicated, "VRAM");
                ui.selectable_value(&mut self.gpu_sort, GpuSort::Shared, "Shared");
                ui.selectable_value(&mut self.gpu_sort, GpuSort::Load, "GPU %");
                ui.weak(format!(
                    "· Non-protected VRAM: {}",
                    format_bytes(reclaimable_total)
                ));
            });

            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button("Select Heavy (>200 MB)")
                    .on_hover_text("Select non-protected processes using more than 200 MB of dedicated VRAM")
                    .clicked()
                {
                    self.selected_vram_pids.clear();
                    self.confirm_batch_vram = false;
                    for r in &vram_rows {
                        if r.protected.is_none() && r.dedicated >= HEAVY_VRAM_THRESHOLD {
                            self.selected_vram_pids.insert(r.pid);
                        }
                    }
                }
                if !self.selected_vram_pids.is_empty() && ui.small_button("Clear").clicked() {
                    self.selected_vram_pids.clear();
                    self.confirm_batch_vram = false;
                }
                if !self.selected_vram_pids.is_empty() {
                    let count = self.selected_vram_pids.len();
                    if !self.confirm_batch_vram {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!(
                                        "Free Selected VRAM ({count} · ~{})",
                                        format_bytes(selected_bytes)
                                    ))
                                    .size(11.5)
                                    .color(status_warn()),
                                )
                                .small(),
                            )
                            .clicked()
                        {
                            self.confirm_batch_vram = true;
                        }
                    } else {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Confirm End ({count})"))
                                        .size(11.5)
                                        .color(status_crit()),
                                )
                                .small(),
                            )
                            .clicked()
                        {
                            let mut ended = 0usize;
                            let mut failed = 0usize;
                            let mut freed = 0u64;
                            for r in &vram_rows {
                                if self.selected_vram_pids.contains(&r.pid) {
                                    match terminate_process_safe(r.pid, &r.name) {
                                        Ok(()) => {
                                            ended += 1;
                                            freed = freed.saturating_add(r.dedicated);
                                        }
                                        Err(_) => failed += 1,
                                    }
                                }
                            }
                            self.selected_vram_pids.clear();
                            self.confirm_batch_vram = false;
                            self.pending_end_pid = None;
                            self.last_request = None;
                            self.vram_status = Some(format!(
                                "Ended {ended} GPU processes (~{} VRAM freed, {failed} failed/protected).",
                                format_bytes(freed)
                            ));
                        }
                        if ui.small_button("Cancel").clicked() {
                            self.confirm_batch_vram = false;
                        }
                    }
                }
            });

            vram_rows.retain(|r| {
                if self.hide_protected_gpu && r.protected.is_some() {
                    return false;
                }
                filter.is_empty()
                    || r.pid.to_string().contains(&filter)
                    || r.name.to_lowercase().contains(&filter)
            });

            vram_rows.sort_by(|a, b| {
                let a_pin = self.pinned.contains(&(a.pid, a.name.clone()));
                let b_pin = self.pinned.contains(&(b.pid, b.name.clone()));
                b_pin.cmp(&a_pin).then_with(|| match self.gpu_sort {
                    GpuSort::Dedicated => b.dedicated.cmp(&a.dedicated),
                    GpuSort::Shared => b.shared.cmp(&a.shared),
                    GpuSort::Load => b.load.unwrap_or(-1.0).total_cmp(&a.load.unwrap_or(-1.0)),
                })
            });

            if vram_rows.is_empty() {
                ui.weak("No matching GPU/VRAM processes");
                return;
            }

            let visible = usize::from(!filter.is_empty()) * 80 + 25;
            for r in vram_rows.iter().take(visible) {
                let key = (r.pid, r.name.clone());
                let pinned = self.pinned.contains(&key);
                ui.push_id(r.pid, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if r.protected.is_none() {
                            let mut checked = self.selected_vram_pids.contains(&r.pid);
                            if ui.checkbox(&mut checked, "").changed() {
                                if checked {
                                    self.selected_vram_pids.insert(r.pid);
                                } else {
                                    self.selected_vram_pids.remove(&r.pid);
                                }
                                self.confirm_batch_vram = false;
                            }
                        }
                        if ui
                            .small_button(if pinned { "Unpin" } else { "Pin" })
                            .clicked()
                        {
                            if pinned {
                                self.pinned.remove(&key);
                            } else {
                                self.pinned.insert(key);
                            }
                        }
                        ui.label(RichText::new(&r.name).strong());
                        ui.weak(format!("#{}", r.pid));
                        ui.label(
                            RichText::new(format_bytes(r.dedicated))
                                .strong()
                                .monospace()
                                .color(if r.dedicated >= HEAVY_VRAM_THRESHOLD {
                                    status_warn()
                                } else {
                                    status_safe()
                                }),
                        );
                        ui.weak(format!(
                            "VRAM · {} shared · {} GPU",
                            format_bytes(r.shared),
                            pct(r.load)
                        ));

                        if let Some(reason) = r.protected {
                            ui.label(RichText::new("Protected").size(10.5).color(text_dim()))
                                .on_hover_text(reason);
                        } else if self.pending_end_pid == Some(r.pid) {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Confirm").size(11.0).color(status_crit()),
                                    )
                                    .small(),
                                )
                                .clicked()
                            {
                                self.pending_end_pid = None;
                                self.selected_vram_pids.remove(&r.pid);
                                self.last_request = None;
                                self.vram_status =
                                    Some(match terminate_process_safe(r.pid, &r.name) {
                                        Ok(()) => format!(
                                            "Ended {} (#{}) · freed ~{} VRAM.",
                                            r.name,
                                            r.pid,
                                            format_bytes(r.dedicated)
                                        ),
                                        Err(err) => err,
                                    });
                            }
                            if ui.small_button("Cancel").clicked() {
                                self.pending_end_pid = None;
                            }
                        } else if ui
                            .small_button("End")
                            .on_hover_text("End this process to free its VRAM")
                            .clicked()
                        {
                            self.pending_end_pid = Some(r.pid);
                        }
                    });
                });
            }
            if vram_rows.len() > visible {
                ui.weak(format!(
                    "{} shown · use the filter to find another process",
                    visible
                ));
            }
            return;
        }

        ui.add(
            egui::TextEdit::singleline(&mut self.process_filter).hint_text("Filter by name or PID"),
        );
        let filter = self.process_filter.trim().to_lowercase();
        let mut rows: Vec<_> = self
            .sample
            .processes
            .iter()
            .map(|row| (row.pid, row.name.clone(), pct(row.cpu)))
            .collect();
        rows.retain(|(pid, name, _)| {
            filter.is_empty()
                || pid.to_string().contains(&filter)
                || name.to_lowercase().contains(&filter)
        });
        rows.sort_by_key(|(pid, name, _)| !self.pinned.contains(&(*pid, name.clone())));
        if rows.is_empty() {
            ui.weak("No matching samples");
        }
        let visible = usize::from(!filter.is_empty()) * 80 + 20;
        for (pid, name, value) in rows.iter().take(visible) {
            let key = (*pid, name.clone());
            let pinned = self.pinned.contains(&key);
            ui.push_id(pid, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(if pinned { "Unpin" } else { "Pin" })
                        .clicked()
                    {
                        if pinned {
                            self.pinned.remove(&key);
                        } else {
                            self.pinned.insert(key);
                        }
                    }
                    ui.label(RichText::new(name).strong());
                    ui.weak(format!("#{pid}"));
                    ui.label(value);
                });
            });
        }
        if rows.len() > visible {
            ui.weak(format!(
                "{} shown · use the filter to find another process",
                visible
            ));
        }
    }
}

fn counter(value: Option<u64>, unit: &str) -> String {
    value.map_or_else(|| "Unavailable".into(), |value| format!("{value}{unit}"))
}

fn metric(ui: &mut egui::Ui, name: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(name);
        ui.label(RichText::new(value).strong().monospace());
    });
}

fn chart(
    ui: &mut egui::Ui,
    history: &VecDeque<Point>,
    now: Instant,
    value: impl Fn(&Point) -> Option<f64>,
) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 88.), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    for level in [0., 0.5, 1.] {
        let y = rect.bottom() - rect.height() * level;
        painter.hline(rect.x_range(), y, stroke);
    }
    let color = ui.visuals().selection.stroke.color;
    let mut previous: Option<(Instant, egui::Pos2)> = None;
    for point in history {
        if let Some(percent) = value(point) {
            let seconds = now.saturating_duration_since(point.at).as_secs_f32();
            let next = egui::pos2(
                rect.right() - seconds / 60. * rect.width(),
                rect.bottom() - percent.clamp(0., 100.) as f32 / 100. * rect.height(),
            );
            if let Some((at, position)) = previous
                && point.at.saturating_duration_since(at).as_secs_f32() <= 2.5
            {
                painter.line_segment([position, next], Stroke::new(1.6, color));
            } else {
                painter.circle_filled(next, 1.8, color);
            }
            previous = Some((point.at, next));
        } else {
            previous = None;
        }
    }
    ui.horizontal(|ui| {
        ui.weak("60s ago");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.weak("Now");
        });
    });
}

fn percent(used: Option<u64>, max: Option<u64>) -> Option<f64> {
    used.zip(max)
        .filter(|&(_, total)| total > 0)
        .map(|(used, total)| 100. * used as f64 / total as f64)
}

fn bytes(value: Option<u64>) -> String {
    value.map_or_else(|| "Unavailable".into(), format_bytes)
}

fn pct(value: Option<f64>) -> String {
    value.map_or_else(|| "Unavailable".into(), |v| format!("{v:.0}%"))
}

fn export(
    sample: &Sample,
    sensors: &sensors::Sensors,
    health: Option<&HealthReport>,
) -> std::io::Result<std::path::PathBuf> {
    let dir = crate::storage::data_dir().join("exports");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "performance-{}.json",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
    ));
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let mut data = serde_json::to_value(sample)?;
    data["sensor_history"] = serde_json::to_value(sensors)?;
    data["health"] = serde_json::to_value(health)?;
    file.write_all(&serde_json::to_vec_pretty(&data)?)?;
    Ok(path)
}
