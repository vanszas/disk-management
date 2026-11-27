use crate::{actions::open_in_explorer, models::format_bytes, scanner::growth};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

type Dataset = (bool, chrono::NaiveDate, growth::Capture);
type ResultData = Result<Option<(Arc<Dataset>, Usage)>, String>;

#[derive(Default)]
pub struct UsageView {
    scope: Option<(PathBuf, bool)>,
    folder: PathBuf,
    history: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    input: String,
    search: String,
    kind: Option<String>,
    data: Option<Arc<Dataset>>,
    result: Option<Usage>,
    pending: Option<Receiver<ResultData>>,
    pending_started: Option<std::time::Instant>,
    error: Option<String>,
}

struct Usage {
    rows: Vec<(PathBuf, u64, bool)>,
    kinds: Vec<(String, u64)>,
    bytes: u64,
    files: usize,
    matches: usize,
}

impl UsageView {
    pub fn invalidate(&mut self) {
        self.scope = None;
    }

    pub fn load_demo_data(
        &mut self,
        root: PathBuf,
        folder: PathBuf,
        history: Vec<PathBuf>,
        rows: Vec<(PathBuf, u64, bool)>,
        kinds: Vec<(String, u64)>,
        bytes: u64,
        files: usize,
    ) {
        let matches = rows.len();
        self.scope = Some((root, true));
        self.folder = folder;
        self.history = history;
        self.forward.clear();
        self.input.clear();
        self.search.clear();
        self.kind = None;
        self.pending = None;
        self.pending_started = None;
        self.error = None;
        let date = chrono::NaiveDate::from_ymd_opt(2026, 11, 28)
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        self.data = Some(Arc::new((true, date, growth::Capture::default())));
        self.result = Some(Usage {
            rows,
            kinds,
            bytes,
            files,
            matches,
        });
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some()
    }

    fn request(&mut self, ui: &egui::Ui) {
        let Some((root, fast)) = self.scope.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ui.ctx().clone();
        let data = self.data.clone();
        let folder = self.folder.clone();
        let search = self.search.clone();
        let kind = self.kind.clone();
        self.pending = Some(rx);
        self.pending_started = Some(std::time::Instant::now());
        self.result = None;
        self.error = None;
        std::thread::spawn(move || {
            let data = match data {
                Some(data) => Ok(Some(data)),
                None => growth::load_usage_capture(&root, fast).map(|data| data.map(Arc::new)),
            };
            let result = data
                .map(|data| {
                    data.map(|data| {
                        let usage = summarize(&data.2, &folder, &search, kind.as_deref());
                        (data, usage)
                    })
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        fast: bool,
        label: &str,
        enabled: bool,
    ) -> bool {
        let scope = (root.to_owned(), fast);
        if self.scope.as_ref() != Some(&scope) {
            *self = Self {
                scope: Some(scope),
                folder: root.to_owned(),
                ..Default::default()
            };
            self.request(ui);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok(Some((data, usage))) => {
                            self.data = Some(data);
                            self.result = Some(usage);
                        }
                        Ok(None) => {}
                        Err(err) => self.error = Some(err),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.error = Some("Storage worker stopped.".into());
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        ui.heading("Disk usage");
        if self.pending.is_some() {
            let started = *self.pending_started.get_or_insert_with(std::time::Instant::now);
            let pct = super::theme::estimated_loading_pct(started, 900.0);
            super::theme::loading_bar(
                ui,
                pct,
                "Loading Disk Usage",
                Some("Reading saved scan index..."),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            return false;
        }
        self.pending_started = None;
        if let Some(err) = &self.error {
            ui.label(format!("Could not read disk usage: {err}"));
            if ui.button("Retry").clicked() {
                self.request(ui);
            }
            return false;
        }
        let (Some(data), Some(usage)) = (&self.data, &self.result) else {
            return super::scan_prompt(
                ui,
                "Scan this location to see what uses space.",
                label,
                enabled,
            );
        };
        let mut refresh = false;
        let mut next_folder: Option<PathBuf> = None;
        let mut nav_from_history = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.history.is_empty(), egui::Button::new("<- Back"))
                .on_hover_text("Return to the previous folder you browsed")
                .clicked()
                && let Some(prev) = self.history.pop()
            {
                self.forward.push(self.folder.clone());
                next_folder = Some(prev);
                nav_from_history = true;
            }
            if ui
                .add_enabled(!self.forward.is_empty(), egui::Button::new("Forward ->"))
                .on_hover_text("Go forward to the next folder")
                .clicked()
                && let Some(fwd) = self.forward.pop()
            {
                self.history.push(self.folder.clone());
                next_folder = Some(fwd);
                nav_from_history = true;
            }
            if ui
                .add_enabled(self.folder != root, egui::Button::new("Up"))
                .on_hover_text("Go to parent folder")
                .clicked()
            {
                next_folder = self.folder.parent().map(Path::to_owned);
            }
            if ui
                .add_enabled(self.folder != root, egui::Button::new("Root"))
                .clicked()
            {
                next_folder = Some(root.to_owned());
            }
            if ui.button("Open folder").clicked() {
                open_in_explorer(&self.folder);
            }
        });
        if let Ok(rel) = self.folder.strip_prefix(root) {
            ui.horizontal_wrapped(|ui| {
                let root_label = root.display().to_string();
                if self.folder == root {
                    ui.label(egui::RichText::new(&root_label).strong().color(super::theme::accent()));
                } else if ui.link(&root_label).clicked() {
                    next_folder = Some(root.to_owned());
                }
                let mut acc = root.to_path_buf();
                let comps: Vec<_> = rel
                    .components()
                    .filter_map(|c| match c {
                        std::path::Component::Normal(s) => Some(s.to_owned()),
                        _ => None,
                    })
                    .collect();
                for (idx, seg) in comps.iter().enumerate() {
                    acc = acc.join(seg);
                    ui.weak("›");
                    let name = seg.to_string_lossy().into_owned();
                    if idx + 1 == comps.len() {
                        ui.label(egui::RichText::new(name).strong().color(super::theme::accent()));
                    } else if ui.link(&name).on_hover_text(acc.display().to_string()).clicked() {
                        next_folder = Some(acc.clone());
                    }
                }
            });
        } else {
            clip(ui, &self.folder.display().to_string(), false);
        }
        ui.strong(format!(
            "{} · {} files",
            format_bytes(usage.bytes),
            usage.files
        ));
        ui.weak(format!(
            "Logical size · saved {} · {}{}",
            data.1,
            if data.0 { "Fast scan" } else { "Full scan" },
            if data.2.skipped > 0 {
                " · unreadable entries skipped"
            } else {
                ""
            }
        ));
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .desired_width(ui.available_width().min(220.))
                    .hint_text("Find files"),
            );
            if ui.button("Search").clicked()
                || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.search = self.input.trim().to_lowercase();
                refresh = true;
            }
            if (!self.search.is_empty() || self.kind.is_some())
                && ui.button("Clear filters").clicked()
            {
                self.input.clear();
                self.search.clear();
                self.kind = None;
                refresh = true;
            }
            egui::ComboBox::from_id_salt("usage_file_type")
                .width(125.)
                .selected_text(self.kind.as_deref().map_or("All types", type_label))
                .show_ui(ui, |ui| {
                    refresh |= ui
                        .selectable_value(&mut self.kind, None, "All types")
                        .changed();
                    for (kind, bytes) in &usage.kinds {
                        refresh |= ui
                            .selectable_value(
                                &mut self.kind,
                                Some(kind.clone()),
                                format!("{} · {}", type_label(kind), format_bytes(*bytes)),
                            )
                            .changed();
                    }
                });
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("usage_rows")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if usage.rows.is_empty() {
                    ui.weak("No matching files in this saved scan.");
                }
                let row_w = (ui.available_width() - 14.0).max(260.0);
                let spacing = ui.spacing().item_spacing.x;
                let wide_row = row_w >= 540.0;
                let size_w = 132.0;
                let act_w = 132.0;
                let name_w = (row_w - size_w - act_w - spacing * 2.0).max(120.0);

                for (path, bytes, folder) in &usage.rows {
                    ui.push_id(path, |ui| {
                        let relative = path
                            .strip_prefix(&self.folder)
                            .unwrap_or(path)
                            .display()
                            .to_string();
                        let share = if usage.bytes == 0 {
                            0.
                        } else {
                            *bytes as f32 / usage.bytes as f32
                        };
                        if wide_row {
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(name_w, 30.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_width(name_w);
                                        ui.set_max_width(name_w);
                                        clip(ui, &relative, true);
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(size_w, 30.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_min_width(size_w);
                                        ui.set_max_width(size_w);
                                        ui.label(format_bytes(*bytes));
                                        ui.add(egui::ProgressBar::new(share).desired_height(3.));
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(act_w, 30.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_width(act_w);
                                        ui.set_max_width(act_w);
                                        if file_actions(ui, path, *folder) {
                                            next_folder = Some(path.clone());
                                        }
                                    },
                                );
                            });
                        } else {
                            ui.vertical(|ui| {
                                ui.set_max_width(row_w);
                                clip(ui, &relative, true);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(format_bytes(*bytes));
                                    if file_actions(ui, path, *folder) {
                                        next_folder = Some(path.clone());
                                    }
                                });
                                ui.add(egui::ProgressBar::new(share).desired_height(3.));
                            });
                        }
                        ui.separator();
                    });
                }
                if usage.matches > usage.rows.len() {
                    ui.weak(format!(
                        "Showing {} of {} results by size. Search to narrow results.",
                        usage.rows.len(),
                        usage.matches
                    ));
                }
            });
        if let Some(folder) = next_folder {
            if !nav_from_history && folder != self.folder {
                if self.history.last() != Some(&self.folder) {
                    self.history.push(self.folder.clone());
                }
                self.forward.clear();
            }
            self.folder = folder;
            self.search.clear();
            self.input.clear();
            refresh = true;
        }
        if refresh {
            self.request(ui);
        }
        false
    }
}

fn type_label(kind: &str) -> &str {
    if kind.is_empty() {
        "No extension"
    } else {
        kind
    }
}

fn clip(ui: &mut egui::Ui, value: &str, strong: bool) {
    let text = egui::RichText::new(value);
    ui.add(egui::Label::new(if strong { text.strong() } else { text.weak() }).truncate())
        .on_hover_text(value);
}

fn summarize(
    capture: &growth::Capture,
    folder: &Path,
    search: &str,
    filter: Option<&str>,
) -> Usage {
    let mut entries = BTreeMap::<PathBuf, (u64, bool)>::new();
    let mut kinds = BTreeMap::<String, u64>::new();
    let mut bytes = 0u64;
    let mut files = 0;
    for (path, &size) in capture
        .files
        .range(folder.to_owned()..)
        .take_while(|(path, _)| path.starts_with(folder))
    {
        let Ok(relative) = path.strip_prefix(folder) else {
            continue;
        };
        let mut parts = relative.components();
        let Some(first) = parts.next() else {
            continue;
        };
        let kind = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_lowercase();
        let total = kinds.entry(kind.clone()).or_default();
        *total = total.saturating_add(size);
        if filter.is_some_and(|filter| filter != kind)
            || (!search.is_empty() && !relative.to_string_lossy().to_lowercase().contains(search))
        {
            continue;
        }
        bytes = bytes.saturating_add(size);
        files += 1;
        let is_folder = search.is_empty() && parts.next().is_some();
        let key = if is_folder {
            folder.join(first.as_os_str())
        } else {
            path.clone()
        };
        let row = entries.entry(key).or_insert((0, is_folder));
        row.0 = row.0.saturating_add(size);
    }
    let mut rows: Vec<_> = entries
        .into_iter()
        .map(|(path, (bytes, folder))| (path, bytes, folder))
        .collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let matches = rows.len();
    rows.truncate(100);
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Usage {
        rows,
        kinds,
        bytes,
        files,
        matches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_include_nested_bytes_and_search_includes_small_files() {
        let data = growth::Capture {
            files: [
                (PathBuf::from(r"C:\scan\a\one.LOG"), 5),
                (PathBuf::from(r"C:\scan\a\deep\two.log"), 15),
                (PathBuf::from(r"C:\scan\readme"), 2),
                (PathBuf::from(r"C:\scanner\other.log"), 100),
            ]
            .into(),
            ..Default::default()
        };
        let root = Path::new(r"C:\scan");
        let usage = summarize(&data, root, "", None);
        assert_eq!((usage.bytes, usage.files, usage.matches), (22, 3, 2));
        assert_eq!(usage.rows[0], (root.join("a"), 20, true));
        assert_eq!(usage.kinds[0], ("log".into(), 20));
        let filtered = summarize(&data, root, "two", Some("log"));
        assert_eq!((filtered.bytes, filtered.files), (15, 1));
        assert!(!filtered.rows[0].2);
    }
}

fn file_actions(ui: &mut egui::Ui, path: &Path, folder: bool) -> bool {
    let browse = folder && ui.small_button("Browse").clicked();
    ui.menu_button("⋯", |ui| {
        if ui.button("Open in Explorer").clicked() {
            open_in_explorer(path);
            ui.close();
        }
        if ui.button("Copy path").clicked() {
            ui.ctx().copy_text(path.display().to_string());
            ui.close();
        }
    })
    .response
    .on_hover_text("File actions");
    browse
}
