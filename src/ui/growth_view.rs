use crate::actions::open_in_explorer;
use crate::models::format_bytes;
use crate::scanner::growth::{self, Report};
use egui::{RichText, ScrollArea};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

struct History {
    source_fast: bool,
    reports: Vec<Report>,
    dates: Vec<chrono::NaiveDate>,
    trends: growth::Trends,
    series: Vec<growth::GrowthPoint>,
}

type LoadResult = Result<Option<History>, String>;

pub struct GrowthView {
    period: usize,
    key: Option<(PathBuf, bool)>,
    loading_key: Option<(PathBuf, bool)>,
    pending: Option<Receiver<LoadResult>>,
    pending_started: Option<std::time::Instant>,
    result: Option<LoadResult>,
    review: Option<PathBuf>,
    filter: growth::Filter,
    min_mib: u64,
    start_date: Option<chrono::NaiveDate>,
    end_date: Option<chrono::NaiveDate>,
    custom: Option<Result<Report, String>>,
    custom_rx: Option<Receiver<Result<Report, String>>>,
    custom_started: Option<std::time::Instant>,
    custom_key: Option<(PathBuf, bool, usize)>,
    showing_stale: bool,
    processes: Option<Receiver<Result<Vec<String>, String>>>,
    process_started: Option<std::time::Instant>,
    process_result: Option<Result<Vec<String>, String>>,
    demo_series: Vec<growth::GrowthPoint>,
}

impl Default for GrowthView {
    fn default() -> Self {
        Self {
            period: 1,
            key: None,
            loading_key: None,
            pending: None,
            pending_started: None,
            result: None,
            review: None,
            filter: Default::default(),
            min_mib: 0,
            start_date: None,
            end_date: None,
            custom: None,
            custom_rx: None,
            custom_started: None,
            custom_key: None,
            showing_stale: false,
            processes: None,
            process_started: None,
            process_result: None,
            demo_series: Vec::new(),
        }
    }
}

impl GrowthView {
    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn series(&self) -> &[growth::GrowthPoint] {
        if !self.demo_series.is_empty() {
            &self.demo_series
        } else if let Some(Ok(Some(history))) = &self.result {
            &history.series
        } else {
            &[]
        }
    }

    pub fn set_demo_series(&mut self) {
        const GIB: u64 = 1024 * 1024 * 1024;
        let today = chrono::Local::now().date_naive();
        let offsets = [
            (270, 488),
            (210, 512),
            (150, 535),
            (90, 548),
            (60, 562),
            (30, 578),
            (24, 582),
            (18, 591),
            (12, 586),
            (6, 601),
            (3, 605),
            (1, 609),
            (0, 612),
        ];
        self.demo_series = offsets
            .into_iter()
            .filter_map(|(days_ago, used_gib)| {
                today
                    .checked_sub_days(chrono::Days::new(days_ago))
                    .map(|date| growth::GrowthPoint {
                        date,
                        used_bytes: used_gib * GIB,
                        free_bytes: Some((930 - used_gib) * GIB),
                    })
            })
            .collect();
    }

    pub fn invalidate(&mut self) {
        self.loading_key = None;
        self.showing_stale = self
            .result
            .as_ref()
            .is_some_and(|result| matches!(result, Ok(Some(_))));
        if !self.showing_stale {
            self.result = None;
        }
        self.custom = None;
        self.custom_rx = None;
    }

    pub(super) fn poll(&mut self, ui: &egui::Ui, root: &Path, fast: bool) {
        let key = (root.to_path_buf(), fast);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.result = None;
            self.review = None;
            self.showing_stale = false;
            self.start_date = None;
            self.end_date = None;
            self.custom = None;
            self.custom_rx = None;
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => Some(Err("History worker stopped.".into())),
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.pending = None;
                if self.loading_key.as_ref() == self.key.as_ref() {
                    self.result = Some(result);
                    self.showing_stale = false;
                }
            }
        }
        if (self.result.is_none() || self.showing_stale) && self.pending.is_none() {
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            self.loading_key = self.key.clone();
            let root = root.to_path_buf();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = (|| -> std::io::Result<Option<History>> {
                    let Some((source_fast, reports)) = growth::load(&root, fast)? else {
                        return Ok(None);
                    };
                    let dates = growth::dates(&root, source_fast)?;
                    let trends = growth::trends(&root, source_fast).unwrap_or_default();
                    let series = growth::load_series(&root, source_fast).unwrap_or_default();
                    Ok(Some(History {
                        source_fast,
                        reports,
                        dates,
                        trends,
                        series,
                    }))
                })();
                let _ = tx.send(result.map_err(|err| err.to_string()));
                ctx.request_repaint();
            });
        }
    }

    #[allow(dead_code)]
    pub fn overview_label(&mut self, ui: &egui::Ui, root: &Path, fast: bool) -> String {
        self.poll(ui, root, fast);
        if let Some(Ok(Some(history))) = &self.result
            && let Some(report) = history.reports.get(1)
            && let Some(baseline) = report.baseline
        {
            let days = (report.latest - baseline).num_days();
            return format!(
                "Storage Growth · {} added / {days} days",
                format_bytes(report.added)
            );
        }
        "Storage Growth".into()
    }

    pub fn watch_alerts(&self) -> &[(PathBuf, u64, u64)] {
        match &self.result {
            Some(Ok(Some(history))) => &history.trends.watch_alerts,
            _ => &[],
        }
    }

    pub fn bloat_spikes(&self) -> &[growth::BloatSpike] {
        match &self.result {
            Some(Ok(Some(history))) => &history.trends.bloat_spikes,
            _ => &[],
        }
    }

    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        fast: bool,
        scan_label: &str,
        scan_enabled: bool,
    ) -> bool {
        ui.heading("Storage Growth");
        bounded_label(ui, RichText::new(root.display().to_string()).weak());
        ui.horizontal_wrapped(|ui| {
            for (index, (_, label)) in growth::PERIODS.iter().enumerate() {
                if ui
                    .selectable_value(&mut self.period, index, *label)
                    .changed()
                {
                    self.review = None;
                    self.custom = None;
                    self.custom_rx = None;
                }
            }
            if ui.small_button("Refresh").clicked() {
                self.invalidate();
            }
        });
        self.poll(ui, root, fast);
        ui.add_space(6.0);
        ui.separator();
        ScrollArea::vertical()
            .id_salt("growth_report")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.render_report(ui, root, scan_label, scan_enabled)
            })
            .inner
    }

    fn render_report(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        scan_label: &str,
        scan_enabled: bool,
    ) -> bool {
        if self.pending.is_some() {
            let started = *self.pending_started.get_or_insert_with(std::time::Instant::now);
            let pct = super::theme::estimated_loading_pct(started, 2500.0);
            super::theme::loading_bar(
                ui,
                pct,
                "Loading Storage History",
                Some(&root.display().to_string()),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        } else {
            self.pending_started = None;
        }
        let history = match &self.result {
            Some(Ok(Some(history))) => history,
            Some(Ok(None)) => {
                return super::scan_prompt(
                    ui,
                    "No saved history for this location.",
                    scan_label,
                    scan_enabled,
                );
            }
            Some(Err(err)) => {
                ui.label(format!("Could not read history: {err}"));
                return false;
            }
            None => return false,
        };
        let default_report = &history.reports[self.period];
        if default_report.latest < chrono::Local::now().date_naive() {
            ui.label(format!("Latest file scan: {}", default_report.latest));
            if ui.add_enabled(scan_enabled, egui::Button::new("Scan to find what changed")).clicked() {
                return true;
            }
        }
        let days = growth::PERIODS[self.period].0;
        let scan_kind = if history.source_fast {
            "Fast scan"
        } else {
            "Full scan"
        };
        let key = (root.to_path_buf(), history.source_fast, self.period);
        if self.custom_key.as_ref() != Some(&key) {
            self.custom_rx = None;
            self.custom = None;
        }
        if let Some(receiver) = &self.custom_rx {
            match receiver.try_recv() {
                Ok(result) => {
                    self.custom = Some(result);
                    self.custom_rx = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.custom_rx = None;
                    self.custom = Some(Err("Report worker stopped".into()));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut run = false;
        if !history.trends.bloat_spikes.is_empty() {
            super::theme::card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    super::theme::status_badge(ui, "Bloat Spike", super::theme::status_crit());
                    ui.strong("Sudden folder growth since the previous daily scan");
                });
                ui.add_space(4.0);
                for spike in &history.trends.bloat_spikes {
                    ui.horizontal_wrapped(|ui| {
                        super::theme::status_badge(
                            ui,
                            &format!("+{} (+{:.0}%)", format_bytes(spike.delta_bytes), spike.delta_pct),
                            super::theme::status_warn(),
                        );
                        bounded_label(ui, RichText::new(spike.folder.display().to_string()).strong());
                        if ui
                            .add_enabled(self.custom_rx.is_none(), egui::Button::new("Filter").small())
                            .clicked()
                        {
                            self.filter.folder = spike.folder.display().to_string();
                            run = true;
                        }
                        if ui.small_button("Open").clicked() {
                            open_in_explorer(&spike.folder);
                        }
                    });
                }
            });
            ui.add_space(6.0);
        }
        ui.collapsing("Filters and dates", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter.folder)
                        .hint_text("Folder path")
                        .desired_width(ui.available_width().min(250.)),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter.extension)
                        .hint_text("Extension")
                        .desired_width(96.0),
                );
                ui.add(
                    egui::DragValue::new(&mut self.min_mib)
                        .range(0..=1_048_576)
                        .suffix(" MiB minimum"),
                );
                run |= ui
                    .add_enabled(self.custom_rx.is_none(), egui::Button::new("Apply filters"))
                    .clicked();
                if ui.small_button("Reset").clicked() {
                    self.custom = None;
                    self.custom_rx = None;
                    self.filter = Default::default();
                    self.min_mib = 0;
                    self.start_date = None;
                    self.end_date = None;
                }
            });
            ui.collapsing("Compare saved dates", |ui| {
                ui.horizontal_wrapped(|ui| {
                    select_date(ui, "from", &mut self.start_date, &history.dates);
                    select_date(ui, "to", &mut self.end_date, &history.dates);
                    run |= ui
                        .add_enabled(
                            self.custom_rx.is_none()
                                && self
                                    .start_date
                                    .zip(self.end_date)
                                    .is_some_and(|(start, end)| start < end),
                            egui::Button::new("Compare dates"),
                        )
                        .clicked();
                });
            });
        });
        if self.custom_rx.is_some() {
            let started = *self.custom_started.get_or_insert_with(std::time::Instant::now);
            let pct = super::theme::estimated_loading_pct(started, 1800.0);
            super::theme::loading_bar(
                ui,
                pct,
                "Comparing Saved Sizes",
                Some("Diffing folder captures..."),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        } else {
            self.custom_started = None;
        }
        if let Some(Err(err)) = &self.custom {
            ui.label(format!("Could not compare dates: {err}"));
        }
        let report = self
            .custom
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .unwrap_or(default_report);
        ui.collapsing("Folder and weekly insights", |ui| {
            ui.collapsing("Folders contributing most growth", |ui| {
                let largest = report.folders.first().map_or(1, |(_, size)| *size).max(1);
                for (folder, bytes) in &report.folders {
                    ui.add(
                        egui::ProgressBar::new((*bytes as f64 / largest as f64) as f32)
                            .text(format!("+{}", format_bytes(*bytes))),
                    );
                    if ui.link(folder.display().to_string()).clicked() && self.custom_rx.is_none() {
                        self.filter.folder = folder.display().to_string();
                        run = true;
                    }
                }
                if report.folders.is_empty() {
                    ui.label("Folder growth appears after a comparison.");
                }
            });
            ui.collapsing("Weekly recurring growth, watches and forecast", |ui| {
                if let Some(week) = history.reports.get(1) {
                    ui.label(format!(
                        "{} newly observed or grown · {} in the latest scan",
                        format_bytes(week.added),
                        format_bytes(week.total_bytes)
                    ));
                }
                if let Some(date) = history.trends.latest {
                    ui.label(format!("Trend snapshot: {date}"));
                }
                for (path, count, samples, bytes) in &history.trends.recurring {
                    if ui
                        .link(format!(
                            "{} · grew in {count}/{samples} comparisons · +{}",
                            path.display(),
                            format_bytes(*bytes)
                        ))
                        .clicked()
                        && self.custom_rx.is_none()
                    {
                        self.filter.folder = path.display().to_string();
                        run = true;
                    }
                }
                for (path, count, samples, bytes) in &history.trends.recurring_files {
                    if ui
                        .link(format!(
                            "{} · grew in {count}/{samples} comparisons · +{}",
                            path.display(),
                            format_bytes(*bytes)
                        ))
                        .clicked()
                    {
                        self.review = Some(path.clone());
                        self.processes = None;
                        self.process_result = None;
                    }
                }
                for (path, bytes, limit) in &history.trends.watch_alerts {
                    if ui
                        .link(format!(
                            "{} exceeded {} · +{}",
                            path.display(),
                            format_bytes(*limit),
                            format_bytes(*bytes)
                        ))
                        .clicked()
                        && self.custom_rx.is_none()
                    {
                        self.filter.folder = path.display().to_string();
                        run = true;
                    }
                }
                if let Some((limit, days)) = history.trends.free_forecast {
                    ui.label(format!(
                        "At the observed pace, free space could fall below {} in about {:.1} days.",
                        format_bytes(limit),
                        days
                    ));
                }
                if history.trends.latest.is_none() {
                    ui.label("Trend summaries appear as daily scans are recorded.");
                }
            });
        });
        if run && self.custom_rx.is_none() {
            let start = self.start_date.or(default_report.baseline);
            let end = self.end_date.unwrap_or(default_report.latest);
            let mut filter = self.filter.clone();
            filter.min_bytes = self.min_mib << 20;
            let (tx, rx) = mpsc::channel();
            self.custom_rx = Some(rx);
            self.custom_key = Some(key);
            let ctx = ui.ctx().clone();
            let root = root.to_path_buf();
            let fast = history.source_fast;
            std::thread::spawn(move || {
                let _ = tx.send(
                    growth::range(&root, fast, start, end, filter).map_err(|err| err.to_string()),
                );
                ctx.request_repaint();
            });
        }
        if let Some(baseline) = report.baseline {
            let actual_days = (report.latest - baseline).num_days();
            ui.label(format!(
                "{baseline} to {} · {actual_days} days · {scan_kind}",
                report.latest
            ));
            if self.custom.is_none() && actual_days != days as i64 {
                ui.label(format!(
                    "No scan exactly {} day(s) before the latest scan.",
                    days
                ));
            }
            ui.label(format!(
                "{} added · {} reduced in files still visible (logical file sizes)",
                format_bytes(report.added),
                format_bytes(report.reduced)
            ));
            if report.missing > 0 || report.skipped > 0 {
                ui.label(format!(
                    "{} paths no longer seen · {} unreadable entries across both scans",
                    report.missing, report.skipped
                ));
            }
            if report.rows.is_empty() {
                ui.label("No growing files in the observed paths.");
            }
        } else {
            ui.label(format!("Saved {} · {scan_kind}", report.latest));
            ui.weak("Growth appears once scans from two dates are available.");
        }
        ui.add_space(8.0);
        let changed = report.baseline.is_some();
        let row_w = (ui.available_width() - 14.0).max(260.0);
        let wide = row_w >= 560.0;
        ui.strong(if changed {
            "Files contributing to growth"
        } else {
            "Largest files"
        });
        ui.add_space(4.0);
        if wide && !report.rows.is_empty() {
            file_columns(
                ui,
                row_w,
                |ui| {
                    ui.weak("File");
                },
                |ui| {
                    ui.weak(if changed { "Increase" } else { "Size" });
                },
                |_| {},
            );
            ui.separator();
        }
        for row in &report.rows {
            let selected = ui
                .push_id(&row.path, |ui| render_file_row(ui, row, changed, wide, row_w))
                .inner;
            if selected {
                self.review = Some(row.path.clone());
                self.processes = None;
                self.process_result = None;
            }
            ui.separator();
        }
        if let Some(receiver) = &self.processes {
            match receiver.try_recv() {
                Ok(result) => {
                    self.process_result = Some(result);
                    self.processes = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.processes = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(path) = &self.review {
            let dialog = egui::Modal::new(egui::Id::unique("growth_review")).show(ui.ctx(), |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(220.0, 480.0));
                ui.heading("Review file");
                bounded_label(ui, RichText::new(path.display().to_string()).weak());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open location").clicked() {
                        open_in_explorer(path);
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                    }
                });
                match std::fs::metadata(path) {
                    Ok(meta) if meta.is_file() => {
                        ui.label(format!("Current size: {}", format_bytes(meta.len())));
                        if let Some(reason) =
                            crate::safety::classify_path_safety(path).protected_reason()
                        {
                            ui.label(reason);
                        }
                        if ui
                            .add_enabled(
                                self.processes.is_none(),
                                egui::Button::new("Check processes using file"),
                            )
                            .clicked()
                        {
                            let (tx, rx) = mpsc::channel();
                            self.processes = Some(rx);
                            let path = path.clone();
                            let ctx = ui.ctx().clone();
                            std::thread::spawn(move || {
                                let _ = tx.send(
                                    crate::storage::using_processes(&path)
                                        .map_err(|err| err.to_string()),
                                );
                                ctx.request_repaint();
                            });
                        }
                        if self.processes.is_some() {
                            let started = *self.process_started.get_or_insert_with(std::time::Instant::now);
                            let pct = super::theme::estimated_loading_pct(started, 600.0);
                            super::theme::loading_bar(ui, pct, "Checking File Locks", None);
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                        } else {
                            self.process_started = None;
                        }
                        if let Some(result) = &self.process_result {
                            match result {
                                Ok(apps) if apps.is_empty() => {
                                    ui.label("Windows reported no current file users.");
                                }
                                Ok(apps) => {
                                    ui.label(format!("Current file users: {}", apps.join(", ")));
                                }
                                Err(err) => {
                                    ui.label(format!("Process check unavailable: {err}"));
                                }
                            }
                        }
                    }
                    _ => {
                        ui.label("File unavailable. It may have moved since the scan.");
                    }
                }
                ui.button("Close").clicked()
            });
            if dialog.inner || dialog.should_close() {
                self.review = None;
            }
        }
        false
    }
}

fn select_date(
    ui: &mut egui::Ui,
    label: &str,
    selected: &mut Option<chrono::NaiveDate>,
    dates: &[chrono::NaiveDate],
) {
    egui::ComboBox::from_id_salt(label)
        .selected_text(selected.map_or_else(|| label.to_owned(), |date| date.to_string()))
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, label);
            for &date in dates {
                ui.selectable_value(selected, Some(date), date.to_string());
            }
        });
}

fn bounded_label(ui: &mut egui::Ui, text: RichText) {
    let full = text.text().to_owned();
    ui.add(egui::Label::new(text).truncate())
        .on_hover_text(full);
}

fn file_columns(
    ui: &mut egui::Ui,
    row_w: f32,
    file: impl FnOnce(&mut egui::Ui),
    size: impl FnOnce(&mut egui::Ui),
    action: impl FnOnce(&mut egui::Ui),
) {
    let spacing = ui.spacing().item_spacing.x;
    let size_w = 120.0;
    let act_w = 90.0;
    let name_w = (row_w - size_w - act_w - spacing * 2.0).max(120.0);
    ui.horizontal_top(|ui| {
        file_column(ui, name_w, file);
        file_column(ui, size_w, size);
        file_column(ui, act_w, action);
    });
}

fn file_column(ui: &mut egui::Ui, width: f32, render: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 28.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            render(ui);
        },
    );
}

fn render_file_row(
    ui: &mut egui::Ui,
    row: &growth::Growth,
    changed: bool,
    wide: bool,
    row_w: f32,
) -> bool {
    let file = |ui: &mut egui::Ui| {
        let name = row
            .path
            .file_name()
            .unwrap_or(row.path.as_os_str())
            .to_string_lossy();
        bounded_label(ui, RichText::new(name).strong());
        if let Some(parent) = row.path.parent() {
            let location = parent.display().to_string();
            let budget = (ui.available_width() / 6.7) as usize;
            ui.add(
                egui::Label::new(
                    RichText::new(super::theme::truncate_middle(&location, budget.max(15))).weak(),
                )
                .truncate(),
            )
            .on_hover_text(location);
        }
    };
    let value = if changed {
        format!(
            "+{}",
            format_bytes(row.size.saturating_sub(row.previous.unwrap_or_default()))
        )
    } else {
        format_bytes(row.size)
    };
    let mut open = false;
    if wide {
        file_columns(
            ui,
            row_w,
            file,
            |ui| {
                ui.strong(&value);
                if changed {
                    ui.weak(if row.previous.is_some() {
                        "Grew"
                    } else {
                        "New"
                    });
                }
            },
            |ui| {
                open = ui.small_button("Details").clicked();
            },
        );
    } else {
        file(ui);
        ui.horizontal_wrapped(|ui| {
            ui.strong(&value);
            if changed {
                ui.weak(if row.previous.is_some() {
                    "Grew"
                } else {
                    "New"
                });
            }
            open = ui.small_button("Details").clicked();
        });
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_and_paths_fit_compact_and_wide_rows() {
        let row = growth::Growth {
            path: PathBuf::from(format!(
                r"C:\{}\{}\{}.bin",
                "a".repeat(140),
                "b".repeat(120),
                "c".repeat(170)
            )),
            size: 9_000_000_000,
            previous: Some(800_000_000),
        };
        for width in [360., 550., 560., 840.] {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 400.),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let limit = ui.available_rect_before_wrap().right();
                render_file_row(
                    ui,
                    &row,
                    true,
                    width >= 560.,
                    (ui.available_width() - 14.0).max(260.0),
                );
                assert!(
                    ui.min_rect().right() <= limit + 1.,
                    "row overflow at {width}px"
                );
            });
            output.textures_delta.clear();
        }
    }
}
