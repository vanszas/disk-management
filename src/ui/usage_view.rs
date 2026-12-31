#[path = "treemap.rs"]
mod treemap;

use crate::{actions::open_in_explorer, models::format_bytes, scanner::growth};
use crate::scanner::pro_tools::{ExtensionStat, aggregate_by_extension};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

type Dataset = (bool, chrono::NaiveDate, growth::Capture);
type TypeStats = Arc<Vec<ExtensionStat>>;
type ResultData = Result<Option<(Arc<Dataset>, Usage, TypeStats, TypeStats)>, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageAction {
    Archive(PathBuf, bool),
    Lock(PathBuf, bool),
    None,
    RescanCurrent,
    ScanFolder(PathBuf),
    ResetToDrive,
    Preview(PathBuf, u64, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowAction {
    Select,
    Archive,
    Lock,
    None,
    Drill,
    Recycle,
    Scan,
    Preview,
    Open,
    Reveal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ViewMode {
    #[default]
    List,
    Treemap,
    Gallery,
    ByType,
}

#[derive(Default)]
pub struct UsageView {
    scope: Option<(PathBuf, bool)>,
    folder: PathBuf,
    history: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    input: String,
    search: String,
    kind: Option<String>,
    page: usize,
    mode: ViewMode,
    browse_mode: ViewMode,
    data: Option<Arc<Dataset>>,
    root_types: Option<TypeStats>,
    folder_types: Option<(PathBuf, TypeStats)>,
    type_query: String,
    filter_query: String,
    gallery_images: BTreeMap<PathBuf, Option<egui::TextureHandle>>,
    gallery_pending: Option<Receiver<Vec<(PathBuf, Option<egui::ColorImage>)>>>,
    overview_type_query: String,
    overview_extension: Option<String>,
    overview_preview: Option<(PathBuf, u64)>,
    selecting: bool,
    selection: BTreeMap<PathBuf, bool>,
    confirm_selection: bool,
    batch_acknowledged: bool,
    batch_recycle: Option<Receiver<(Vec<PathBuf>, Vec<String>)>>,
    dirty: bool,
    result: Option<Usage>,
    pending: Option<Receiver<ResultData>>,
    pending_started: Option<std::time::Instant>,
    error: Option<String>,
    hovered_row: Option<(String, u64, PathBuf, bool)>,
    demo_hover_row: Option<usize>,
    focused_row: Option<usize>,
    pending_recycle: Option<(PathBuf, bool)>,
    recycle_acknowledged: bool,
    recycle_pending: Option<(PathBuf, Receiver<crate::models::ScanMessage>)>,
    operation_status: Option<(String, bool)>,
}

struct Usage {
    rows: Vec<(PathBuf, u64, bool)>,
    bytes: u64,
    files: usize,
    matches: usize,
}

impl UsageView {
    fn load_gallery_images(
        &mut self,
        ctx: &egui::Context,
        visible_files: &[PathBuf],
    ) {
        if let Some(pending) = &self.gallery_pending {
            match pending.try_recv() {
                Ok(images) => {
                    self.gallery_pending = None;
                    for (path, image) in images {
                        let texture = image.map(|image| {
                            ctx.load_texture(path.to_string_lossy(), image, egui::TextureOptions::LINEAR)
                        });
                        self.gallery_images.insert(path, texture);
                    }
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.gallery_pending = None,
            }
        }
        if self.gallery_images.len() > 128 {
            self.gallery_images.retain(|path, _| visible_files.contains(path));
        }
        let missing: Vec<_> = visible_files.iter()
            .filter(|path| !self.gallery_images.contains_key(*path))
            .take(8)
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.gallery_pending = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let images = missing.into_iter()
                .map(|path| {
                    let image = super::preview::load_gallery_thumbnail(&path);
                    (path, image)
                })
                .collect();
            let _ = tx.send(images);
            ctx.request_repaint();
        });
    }

    fn request_recycle(&mut self, path: &Path, folder: bool) {
        if self.pending_recycle.is_some() || self.recycle_pending.is_some() {
            return;
        }
        let safety = crate::safety::classify_path_safety(path);
        if let Some(reason) = safety.protected_reason() {
            self.operation_status = Some((format!("Protected: {reason}"), false));
        } else if crate::storage::user_protected(path, folder) {
            self.operation_status = Some(("This folder contains a protected path.".into(), false));
        } else {
            self.recycle_acknowledged = false;
            self.pending_recycle = Some((path.to_owned(), folder));
        }
    }

    pub fn show_photos(&mut self) {
        if let Some((root, _)) = self.scope.clone() { self.navigate_to(root); }
        self.selection.clear();
        self.unfilter(ViewMode::Gallery);
        self.kind = Some(":photos".into());
        self.page = 0;
        self.dirty = true;
    }

    fn unfilter(&mut self, mode: ViewMode) -> bool {
        let changed = self.kind.is_some() || !self.search.is_empty();
        self.kind = None;
        self.search.clear();
        self.input.clear();
        self.mode = mode;
        if mode != ViewMode::ByType {
            self.browse_mode = mode;
        }
        changed
    }

    fn in_type_view(&self) -> bool {
        self.kind.is_some() || self.mode == ViewMode::ByType
    }

    pub fn invalidate(&mut self) {
        self.gallery_images.clear();
        self.gallery_pending = None;
        self.scope = None;
    }

    pub fn navigate_to(&mut self, dir: PathBuf) {
        if dir != self.folder {
            if self.history.last() != Some(&self.folder) {
                self.history.push(self.folder.clone());
            }
            self.forward.clear();
            self.folder = dir;
            self.kind = None;
            self.page = 0;
            self.search.clear();
            self.input.clear();
            self.focused_row = None;
            self.pending_recycle = None;
            self.dirty = true;
        }
    }

    pub fn load_demo_data(
        &mut self,
        root: PathBuf,
        folder: PathBuf,
        history: Vec<PathBuf>,
        rows: Vec<(PathBuf, u64, bool)>,
        kinds: Vec<(String, u64, u64)>,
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
        self.demo_hover_row = Some(1);
        self.hovered_row = rows.get(1).map(|(p, b, is_f)| {
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            (name, *b, p.clone(), *is_f)
        });
        let date = chrono::NaiveDate::from_ymd_opt(2026, 11, 28)
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        self.data = Some(Arc::new((true, date, growth::Capture::default())));
        let stats = Arc::new(kinds.into_iter().map(|(extension, size, count)| ExtensionStat {
            ext: if extension.is_empty() { "(no ext)".into() } else { format!(".{extension}") },
            bytes: size,
            files: count,
            share_pct: size as f32 * 100.0 / bytes.max(1) as f32,
        }).collect());
        self.root_types = Some(Arc::clone(&stats));
        self.folder_types = Some((self.folder.clone(), stats));
        self.result = Some(Usage {
            rows,
            bytes,
            files,
            matches,
        });
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some() || self.recycle_pending.is_some() || self.batch_recycle.is_some()
    }

    pub fn replace_locked_path(&mut self, original: &Path, vault: PathBuf, bytes: u64) {
        self.prune_deleted_path(original);
        if let Some(data) = &mut self.data {
            Arc::make_mut(data).2.files.insert(vault, bytes);
        }
        self.selection.retain(|path, _| !path.starts_with(original));
        self.mode = ViewMode::List;
        self.unfilter(ViewMode::List);
        self.hovered_row = None;
        self.focused_row = None;
        self.page = 0;
    }

    pub fn prune_deleted_path(&mut self, removed_path: &Path) {
        self.gallery_images.retain(|path, _| !path.starts_with(removed_path));
        self.gallery_pending = None;
        if let Some(ref mut dataset) = self.data {
            self.root_types = None;
            self.folder_types = None;
            self.dirty = true;
            let shared = Arc::make_mut(dataset);
            shared
                .2
                .files
                .retain(|p, _| p != removed_path && !p.starts_with(removed_path));
        }
        if let Some(ref mut usage) = self.result {
            usage
                .rows
                .retain(|(p, _, _)| p != removed_path && !p.starts_with(removed_path));
            usage.matches = usage.rows.len();
            usage.bytes = usage.rows.iter().map(|(_, b, _)| *b).sum();
            self.focused_row = clamp_focus_index(self.focused_row, usage.rows.len());
        }
        self.history.retain(|path| path != removed_path && !path.starts_with(removed_path));
        self.forward.retain(|path| path != removed_path && !path.starts_with(removed_path));
        if self.folder == removed_path || self.folder.starts_with(removed_path) {
            self.folder = removed_path.parent().unwrap_or(removed_path).to_owned();
            self.history.retain(|path| path != &self.folder);
            self.forward.clear();
        }
        self.dirty = true;
    }

    fn request(&mut self, ctx: &egui::Context) {
        let Some((root, fast)) = self.scope.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let data = self.data.clone();
        let folder = self.folder.clone();
        let search = self.search.clone();
        let kind = self.kind.clone();
        let root_types = self.root_types.clone();
        let folder_types = self.folder_types.as_ref().filter(|(path, _)| path == &folder)
            .map(|(_, stats)| Arc::clone(stats));
        self.dirty = false;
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
                        let root_types = root_types.unwrap_or_else(|| Arc::new(aggregate_by_extension(&data.2.files, &root)));
                        let folder_types = if folder == root {
                            Arc::clone(&root_types)
                        } else {
                            folder_types.unwrap_or_else(|| Arc::new(aggregate_by_extension(&data.2.files, &folder)))
                        };
                        (data, usage, root_types, folder_types)
                    })
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn prepare(&mut self, ctx: &egui::Context, root: &Path, fast: bool) {
        self.history.retain(|path| path.exists());
        self.forward.retain(|path| path.exists());
        if self.folder != root && !self.folder.exists() {
            let previous = self.history.iter().rev().find(|path| path.exists()).cloned();
            let destination = previous.or_else(|| self.folder.parent().filter(|path| path.exists()).map(Path::to_owned));
            if let Some(destination) = destination {
                self.folder = destination;
                self.history.retain(|path| path.exists() && path != &self.folder);
                self.forward.clear();
                self.kind = None;
                self.search.clear();
                self.input.clear();
                self.page = 0;
                self.dirty = true;
            }
        }
        let scope = (root.to_owned(), fast);
        if self.scope.as_ref() != Some(&scope) {
            let mode = self.browse_mode;
            *self = Self {
                scope: Some(scope),
                folder: root.to_owned(),
                mode,
                browse_mode: mode,
                ..Default::default()
            };
            self.request(ctx);
        }
        if self.dirty {
            self.request(ctx);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.pending = None;
                    match result {
                        Ok(Some((data, usage, root_types, folder_types))) => {
                            self.data = Some(data);
                            self.result = Some(usage);
                            self.root_types = Some(root_types);
                            self.folder_types = Some((self.folder.clone(), folder_types));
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
    }

    pub fn take_overview_preview(&mut self) -> Option<(PathBuf, u64)> {
        self.overview_preview.take()
    }

    pub fn render_overview_types(&mut self, ui: &mut egui::Ui, root: &Path, fast: bool) -> bool {
        self.prepare(ui.ctx(), root, fast);
        let mut selection = None;
        let mut category = None;
        let mut browse_all = false;
        let mut close_results = false;
        let mut open_matches = false;
        super::theme::card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("File types").size(16.0).strong());
                ui.label(egui::RichText::new(root.display().to_string()).small().weak());
            });
            if let Some(stats) = &self.root_types {
                let mut totals = [0u64; 6];
                for stat in stats.iter() {
                    if let Some(i) = CATEGORIES[..6].iter().position(|c| c.2.split_whitespace().any(|ext| ext.eq_ignore_ascii_case(extension_key(stat)))) {
                        totals[i] += stat.bytes;
                    }
                }
                let mut order = [0,1,2,3,4,5];
                order.sort_by_key(|&i| std::cmp::Reverse(totals[i]));
                let total = stats.iter().map(|s| s.bytes).sum::<u64>().max(1);
                ui.add_space(8.);
                for i in order.into_iter().filter(|&i| totals[i] > 0) {
                    let (key, name, _) = CATEGORIES[i];
                    ui.horizontal(|ui| {
                        if ui.add_sized([126.,28.],egui::Button::new(name)).clicked() { category = Some(key); }
                        ui.add(egui::ProgressBar::new(totals[i] as f32 / total as f32).desired_width((ui.available_width()-100.).max(12.)).desired_height(6.));
                        ui.strong(format_bytes(totals[i]));
                    });
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label("Filter by type");
                    type_search(ui, &mut self.overview_type_query);
                    browse_all = super::theme::row_btn(ui, "All file types", super::theme::BtnStyle::Secondary, true).clicked();
                });
                ui.add_space(7.0);
                let query = self.overview_type_query.trim().to_lowercase();
                let mut found = 0;
                for stat in stats.iter().filter(|stat| matches_type(stat, &query)).take(5) {
                    found += 1;
                    if type_row(ui, stat).clicked() {
                        selection = Some(extension_key(stat).to_owned());
                    }
                }
                if found == 0 {
                    ui.weak("No matching file types.");
                }
                if let Some(extension) = &self.overview_extension {
                    ui.add_space(7.0);
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let name = if extension.is_empty() { "No extension".to_owned() } else { format!(".{extension}") };
                        ui.strong(format!("{name} files"));
                        if ui.small_button("Close results").clicked() {
                            selection = None;
                            close_results = true;
                        }
                    });
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.weak("Finding matching files…");
                    } else if self.kind.as_ref() == Some(extension) && let Some(usage) = &self.result {
                        for (path, bytes, _) in usage.rows.iter().take(8) {
                            ui.horizontal(|ui| {
                                let name = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                                let response = ui.add_sized(
                                    [(ui.available_width() - 84.0).max(30.0), 26.0],
                                    egui::Label::new(name.as_ref()).truncate().sense(egui::Sense::click()),
                                );
                                if response.on_hover_text(path.display().to_string()).clicked() {
                                    self.overview_preview = Some((path.clone(), *bytes));
                                }
                                ui.weak(format_bytes(*bytes));
                            });
                        }
                        if usage.rows.is_empty() {
                            ui.weak("No files match this type.");
                        } else if ui.small_button(format!("Open all {} files in Disk Usage", usage.files)).clicked() {
                            open_matches = true;
                        }
                    }
                }
            } else if self.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Reading saved scan…");
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            } else if let Some(error) = &self.error {
                ui.weak(format!("Could not read saved scan: {error}"));
                if ui.button("Retry").clicked() {
                    self.request(ui.ctx());
                }
            } else if self.data.is_some() {
                ui.weak("No file-type data in this scan.");
            } else {
                ui.weak("Scan this location to see which file types use the most space.");
            }
        });
        if open_matches {
            return true;
        }
        if close_results {
            self.overview_extension = None;
        }
        if let Some(key) = category {
            self.navigate_to(root.to_owned());
            self.unfilter(ViewMode::Gallery);
            self.kind = Some(key.into());
            self.request(ui.ctx());
            return true;
        }
        if browse_all || selection.is_some() {
            self.navigate_to(root.to_owned());
            self.mode = if browse_all { ViewMode::ByType } else { ViewMode::List };
            self.overview_extension = selection.clone();
            self.kind = selection;
            self.search.clear();
            self.input.clear();
            self.page = 0;
            self.focused_row = None;
            self.request(ui.ctx());
            browse_all
        } else {
            false
        }
    }

    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        fast: bool,
        label: &str,
        enabled: bool,
        is_folder_scoped: bool,
    ) -> UsageAction {
        self.prepare(ui.ctx(), root, fast);
        if let Some((_, ref rx)) = self.recycle_pending {
            match rx.try_recv() {
                Ok(crate::models::ScanMessage::ActionFinished {
                    message,
                    freed_bytes,
                    removed_file,
                    removed_folder,
                    ..
                }) => {
                    self.recycle_pending = None;
                    let removed = removed_file.or(removed_folder);
                    let ok = freed_bytes > 0 || removed.is_some();
                    if let Some(removed_path) = removed {
                        self.prune_deleted_path(&removed_path);
                    }
                    self.operation_status = Some((message, ok));
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.recycle_pending = None;
                    self.operation_status = Some(("Recycle worker stopped.".into(), false));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(receiver) = &self.batch_recycle {
            match receiver.try_recv() {
                Ok((removed, errors)) => {
                    self.batch_recycle = None;
                    if let Some(data) = &mut self.data {
                        let files = &mut Arc::make_mut(data).2.files;
                        for path in &removed {
                            while let Some(file) = files.range(path.clone()..).next()
                                .filter(|(file, _)| file.starts_with(path)).map(|(file, _)| file.clone())
                            {
                                files.remove(&file);
                            }
                        }
                    }
                    self.root_types = None;
                    self.folder_types = None;
                    self.operation_status = Some((format!(
                        "Moved {} items to Recycle Bin. {} skipped.{}",
                        removed.len(), errors.len(),
                        errors.first().map(|error| format!(" {error}")).unwrap_or_default()
                    ), errors.is_empty()));
                    self.request(ui.ctx());
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_recycle = None;
                    self.operation_status = Some(("Recycle worker stopped.".into(), false));
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Moving selected items to Recycle Bin…"); });
                    return UsageAction::None;
                }
            }
        }
        ui.heading("Disk usage");
        if self.pending.is_some() {
            let started = *self.pending_started.get_or_insert_with(std::time::Instant::now);
            let pct = super::theme::estimated_loading_pct(started, 900.0);
            super::theme::loading_bar(
                ui,
                pct,
                if self.kind.as_deref() == Some(":photos") { "Comparing photo pixels" } else { "Loading Disk Usage" },
                Some("Reading saved scan index..."),
            );
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            return UsageAction::None;
        }
        self.pending_started = None;
        if let Some(err) = &self.error {
            ui.label(format!("Could not read disk usage: {err}"));
            if super::theme::toolbar_btn(ui, "Retry", super::theme::BtnStyle::Secondary, true).clicked() {
                self.request(ui.ctx());
            }
            return UsageAction::None;
        }
        let (Some(data), Some(usage)) = (&self.data, &self.result) else {
            return if super::scan_prompt(
                ui,
                "Scan this location to see what uses space.",
                label,
                enabled,
            ) {
                UsageAction::RescanCurrent
            } else {
                UsageAction::None
            };
        };
        let stats: &[ExtensionStat] = self.folder_types.as_ref().map_or(&[], |(_, stats)| stats.as_slice());
        let mut action = UsageAction::None;
        let mut refresh = false;
        let mut next_folder: Option<PathBuf> = None;
        let mut nav_from_history = false;
        let mut restore_view = None;
        let in_type_view = self.in_type_view();
        ui.horizontal_wrapped(|ui| {
            if super::theme::toolbar_btn(
                ui,
                "<- Back",
                super::theme::BtnStyle::Secondary,
                in_type_view || !self.history.is_empty(),
            )
            .on_hover_text(if in_type_view { "Return to the unfiltered folder" } else { "Return to the previous folder" })
            .clicked()
            {
                if in_type_view {
                    restore_view = Some(self.browse_mode);
                } else if let Some(prev) = self.history.pop() {
                    self.forward.push(self.folder.clone());
                    next_folder = Some(prev);
                    nav_from_history = true;
                }
            }
            if super::theme::toolbar_btn(
                ui,
                "Forward ->",
                super::theme::BtnStyle::Secondary,
                !self.forward.is_empty(),
            )
            .on_hover_text("Go forward to the next folder")
            .clicked()
                && let Some(fwd) = self.forward.pop()
            {
                self.history.push(self.folder.clone());
                next_folder = Some(fwd);
                nav_from_history = true;
            }
            if super::theme::toolbar_btn(
                ui,
                "Up",
                super::theme::BtnStyle::Secondary,
                self.folder != root,
            )
            .on_hover_text("Go to parent folder")
            .clicked()
            {
                next_folder = self.folder.parent().map(Path::to_owned);
            }
            if super::theme::toolbar_btn(
                ui,
                "Root",
                super::theme::BtnStyle::Ghost,
                self.folder != root || in_type_view || !self.search.is_empty(),
            )
            .on_hover_text("Show the unfiltered root of this scan")
            .clicked()
            {
                restore_view = Some(self.browse_mode);
                if self.folder != root {
                    next_folder = Some(root.to_owned());
                }
            }
            if super::theme::toolbar_btn(
                ui,
                "Open folder",
                super::theme::BtnStyle::Secondary,
                true,
            )
            .clicked()
            {
                open_in_explorer(&self.folder);
            }
            let scan_lbl = if self.folder == root && !is_folder_scoped {
                "Rescan"
            } else {
                "Scan this folder"
            };
            if super::theme::toolbar_btn(
                ui,
                scan_lbl,
                super::theme::BtnStyle::Primary,
                enabled,
            )
            .on_hover_text(format!(
                "Run a fresh live scan scoped to {}",
                self.folder.display()
            ))
            .clicked()
            {
                action = if self.folder == root {
                    UsageAction::RescanCurrent
                } else {
                    UsageAction::ScanFolder(self.folder.clone())
                };
            }
            if is_folder_scoped
                && super::theme::toolbar_btn(
                    ui,
                    "Full drive",
                    super::theme::BtnStyle::Ghost,
                    enabled,
                )
                .on_hover_text("Switch scope back to the full selected drive")
                .clicked()
            {
                action = UsageAction::ResetToDrive;
            }
            super::theme::focus_bar_toggle(ui);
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
        if self.kind.as_deref() == Some(":photos") {
            ui.weak("Visual matches appear together. Review each photo before deleting. Unreadable photos are skipped.");
        }
        if self.kind.as_deref() == Some(":similar") {
            ui.weak("Same size and extension only. Check content in Duplicates before deleting.");
        }
        if self.kind.as_deref() == Some(AI_MODELS_FILTER) {
            ui.weak("Model weights may be shared by several apps. Review the model directory before removal.");
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(mode) = view_mode_toggle(ui, self.mode) {
                if self.mode == ViewMode::ByType || mode == ViewMode::ByType {
                    restore_view = Some(mode);
                } else {
                    self.mode = mode;
                    self.browse_mode = mode;
                }
                self.focused_row = None;
                self.pending_recycle = None;
            }
            if ui.small_button("Restore from Recycle Bin…").clicked() {
                crate::actions::open_recycle_bin();
            }
        });
        let previous_filter = (self.kind.clone(), self.search.clone());
        ui.horizontal_wrapped(|ui| {
            if self.mode != ViewMode::ByType {
                let input = ui.add(
                    egui::TextEdit::singleline(&mut self.input)
                        .desired_width(ui.available_width().min(320.))
                        .hint_text("Search files and folders"),
                );
                if super::theme::toolbar_btn(ui, "Search", super::theme::BtnStyle::Secondary, true)
                    .clicked()
                    || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.search = self.input.trim().to_lowercase();
                    refresh = true;
                }
                if (!self.search.is_empty() || self.kind.is_some())
                    && super::theme::toolbar_btn(ui, "Clear filters", super::theme::BtnStyle::Ghost, true)
                        .clicked()
                {
                    restore_view = Some(self.browse_mode);
                }
                egui::ComboBox::from_id_salt("usage_file_type")
                    .width(125.)
                    .selected_text(filter_label(self.kind.as_deref()))
                    .show_ui(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.filter_query)
                            .hint_text("Search categories or extensions"));
                        let query = self.filter_query.trim().to_lowercase();
                        refresh |= ui.selectable_value(&mut self.kind, None, "All types").changed();
                        egui::ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                            for (key, label, _) in CATEGORIES {
                                if label.to_lowercase().contains(&query) {
                                    refresh |= ui.selectable_value(&mut self.kind, Some((*key).into()), *label).changed();
                                }
                            }
                        for stat in stats {
                            let kind = extension_key(stat);
                            if !filter_label(Some(kind)).to_lowercase().contains(&query) {
                                continue;
                            }
                            refresh |= ui
                                .selectable_value(
                                    &mut self.kind,
                                    Some(kind.to_owned()),
                                    format!("{} · {}", type_label(&stat.ext), format_bytes(stat.bytes)),
                                )
                                .changed();
                        }
                        });
                    });
            }

        });
        if previous_filter.0 != self.kind || previous_filter.1 != self.search {
            self.selection.clear();
            self.selecting = false;
        }
        if in_type_view {
            ui.horizontal_wrapped(|ui| {
                if super::theme::row_btn(ui, "Back to folder", super::theme::BtnStyle::Secondary, true).clicked() {
                    restore_view = Some(self.browse_mode);
                }
                if let Some(extension) = &self.kind {
                    ui.weak(filter_label(Some(extension)));
                }
            });
        }
        ui.separator();
        let focus_on = super::theme::focus_bar_enabled();
        if focus_on {
            if let Some((ref name, bytes, ref hpath, is_f)) = self.hovered_row {
                let sz = format_bytes(bytes);
                let path_str = hpath.display().to_string();
                super::theme::focus_bar_hud(ui, Some((name, &sz, &path_str, is_f)));
            } else {
                super::theme::focus_bar_hud(ui, None);
            }
            ui.add_space(6.0);
        }

        if let Some((target_path, is_folder)) = self.pending_recycle.clone() {
            let dialog = egui::Modal::new(egui::Id::unique("disk_usage_recycle")).show(ui.ctx(), |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 40.0).clamp(180.0, 480.0));
                ui.heading(if is_folder { "Move folder to Recycle Bin?" } else { "Move file to Recycle Bin?" });
                ui.label(target_path.display().to_string());
                if is_folder {
                    ui.colored_label(super::theme::status_warn(), "This moves the entire folder and everything inside it, including items outside the current filter. Apps using this folder may stop working.");
                    ui.checkbox(&mut self.recycle_acknowledged, "I understand this removes all folder contents");
                }
                if !is_folder && crate::safety::is_ai_model_file(&target_path) {
                    ui.colored_label(super::theme::status_warn(), "Apps that use this model may stop loading it.");
                }
                ui.weak("You can restore this item from the Recycle Bin. Moving it there may not free disk space immediately.");
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let cancel = ui.button("Cancel").clicked();
                    let confirm = super::theme::row_btn(
                        ui,
                        "Move to Recycle Bin",
                        super::theme::BtnStyle::Danger,
                        enabled && self.recycle_pending.is_none() && (!is_folder || self.recycle_acknowledged),
                    ).clicked();
                    (cancel, confirm)
                }).inner
            });
            let (cancel, confirm) = dialog.inner;
            if cancel || dialog.should_close() || confirm {
                self.pending_recycle = None;
            }
            if confirm {
                let (tx, rx) = mpsc::channel();
                self.recycle_pending = Some((target_path.clone(), rx));
                self.operation_status = None;
                crate::actions::spawn_recycle_path(target_path, is_folder, tx, ui.ctx().clone());
            }
        } else if let Some((ref path, _)) = self.recycle_pending {
            ui.label(
                egui::RichText::new(format!("Moving {} to Recycle Bin...", path.display()))
                    .size(11.5)
                    .color(super::theme::text_muted()),
            );
            ui.add_space(4.0);
        } else if let Some((ref msg, ok)) = self.operation_status.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(msg)
                        .size(11.5)
                        .color(if ok {
                            super::theme::status_safe()
                        } else {
                            super::theme::status_crit()
                        }),
                );
                if super::theme::row_btn(ui, "Dismiss", super::theme::BtnStyle::Ghost, true).clicked()
                {
                    self.operation_status = None;
                }
            });
            ui.add_space(4.0);
        }

        const TREEMAP_LIMIT: usize = 100;
        let page_size = if self.kind.is_some() { 30 } else { 100 };
        let pages = usage.rows.len().div_ceil(page_size).max(1);
        self.page = self.page.min(pages - 1);
        if self.mode == ViewMode::List && pages > 1 {
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(self.page > 0, egui::Button::new("Previous")).clicked() {
                    self.page -= 1;
                    self.focused_row = None;
                }
                ui.label(format!("Page {} of {pages}", self.page + 1));
                if ui.add_enabled(self.page + 1 < pages, egui::Button::new("Next")).clicked() {
                    self.page += 1;
                    self.focused_row = None;
                }
            });
        }
        let page_start = self.page * page_size;
        let rows = &usage.rows[page_start..(page_start + page_size).min(usage.rows.len())];
        let row_count = rows.len();
        self.focused_row = clamp_focus_index(self.focused_row, row_count);
        let spotlight_active = super::theme::is_spotlight_active();
        let delete_prompt_active = self.confirm_selection || self.pending_recycle.is_some() || self.recycle_pending.is_some() || spotlight_active;
        let allow_keys = self.mode == ViewMode::List
            && !ui.ctx().egui_wants_keyboard_input()
            && !delete_prompt_active;
        let mut key_nav_used = false;
        let mut scroll_to_focused = false;
        let mut recycle_request = None;
        if allow_keys {
            let (down, up, enter, back, del) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Backspace),
                    i.key_pressed(egui::Key::Delete),
                )
            });
            if down {
                self.focused_row = step_focus_index(self.focused_row, row_count, 1);
                key_nav_used = true;
                scroll_to_focused = true;
            } else if up {
                self.focused_row = step_focus_index(self.focused_row, row_count, -1);
                key_nav_used = true;
                scroll_to_focused = true;
            } else if enter {
                if let Some(idx) = self.focused_row
                    && let Some((path, _, is_folder)) = rows.get(idx)
                    && *is_folder
                {
                    next_folder = Some(path.clone());
                }
            } else if back {
                if in_type_view {
                    restore_view = Some(self.browse_mode);
                } else if self.folder != root {
                    next_folder = self.folder.parent().map(Path::to_owned);
                }
            } else if del
                && enabled
                && let Some(idx) = self.focused_row
                && let Some((path, _, is_folder)) = rows.get(idx)
            {
                recycle_request = Some((path.clone(), *is_folder));
            }
        }
        if self.mode == ViewMode::List || self.mode == ViewMode::Treemap {
            ui.horizontal_wrapped(|ui| {
                if (self.mode == ViewMode::Treemap || self.selecting) && ui.add_enabled(enabled, egui::Button::new(if self.selecting { "Clear selection" } else { "Select items" })).clicked() {
                    self.selecting = !self.selecting;
                    if !self.selecting {
                        self.selection.clear();
                    }
                }
                if self.selecting && ui.add_enabled(enabled && !self.selection.is_empty(),
                    egui::Button::new(format!("Trash selected ({})", self.selection.len()))).clicked()
                {
                    self.batch_acknowledged = false;
                    self.confirm_selection = true;
                }
            });
        }
        if self.confirm_selection {
            let dialog = egui::Modal::new(egui::Id::unique("usage_batch_recycle")).show(ui.ctx(), |ui| {
                ui.heading(format!("Move {} items to Recycle Bin?", self.selection.len()));
                ui.set_width((ui.ctx().content_rect().width() - 40.0).clamp(160.0, 480.0));
                if self.selection.values().any(|folder| *folder) {
                    ui.colored_label(super::theme::status_warn(), "Selected folders include all their contents.");
                }
                egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                    for (path, folder) in &self.selection {
                        ui.label(format!("{}: {}", if *folder { "Folder" } else { "File" }, path.display()));
                    }
                });
                if self.selection.keys().any(|path| crate::safety::is_ai_model_file(path)) {
                    ui.colored_label(super::theme::status_warn(), "Apps that use these models may stop loading them.");
                }
                ui.weak("Protected Windows files and profile folders cannot be moved to the Recycle Bin.");
                ui.checkbox(&mut self.batch_acknowledged, "I reviewed the selected paths");
                ui.horizontal_wrapped(|ui| (
                    ui.button("Cancel").clicked(),
                    ui.add_enabled(enabled && self.batch_acknowledged && !self.selection.is_empty(), egui::Button::new("Move to Recycle Bin")).clicked(),
                )).inner
            });
            let (cancel, confirm) = dialog.inner;
            if cancel || confirm || dialog.should_close() {
                self.confirm_selection = false;
                self.batch_acknowledged = false;
            }
            if confirm {
                let items = std::mem::take(&mut self.selection);
                self.selecting = false;
                let (tx, rx) = mpsc::channel();
                self.batch_recycle = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(recycle_selected(items));
                    ctx.request_repaint();
                });
            }
        }
        let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.1);

        let mut menu_target = None;
        let popup_open = egui::Popup::is_any_open(ui.ctx());
        let mut next_hovered: Option<(String, u64, PathBuf, bool)> = None;
        match self.mode {
            ViewMode::List => {
                let mut visible_files = Vec::new();
                egui::ScrollArea::vertical()
                    .id_salt(("usage_rows", self.page))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if usage.rows.is_empty() {
                            ui.weak("No matching files in this saved scan.");
                        }
                        let row_w = (ui.available_width() - 28.0).max(1.0);
                        let spacing = ui.spacing().item_spacing.x;
                        let wide_row = row_w >= 580.0;
                        let size_w = 128.0;
                        let act_w = 210.0;
                        let name_w = (row_w - size_w - act_w - 88.0 - spacing * 3.0).max(120.0);

                        for (row_idx, (path, bytes, folder)) in rows.iter().enumerate() {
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
                                let base_fill = if row_idx % 2 == 0 {
                                    super::theme::row_even()
                                } else {
                                    super::theme::row_odd()
                                };
                                let force_hover = self.demo_hover_row == Some(row_idx)
                                    || (!spotlight_active && self.focused_row == Some(row_idx));
                                let row_id = ui.make_persistent_id(("usage_focus_row", path));
                                let mut checked = self.selection.contains_key(path);
                                let protection = crate::safety::classify_path_safety(path).protected_reason();
                                let locked = !*folder && super::zip_tools::is_vault(path);
                                let thumbnail = if *folder || locked {
                                    None
                                } else {
                                    self.gallery_images.get(path).and_then(Option::as_ref)
                                };
                                let available = enabled && protection.is_none();
                                let mut menu_open = false;
                                let (row_resp, row_hovered) = super::theme::animated_focus_row(
                                    ui,
                                    row_id,
                                    base_fill,
                                    force_hover || (popup_open && self.hovered_row.as_ref()
                                        .is_some_and(|(_, _, target, _)| target == path)),
                                    |ui, t| {
                                        if wide_row {
                                            ui.horizontal_top(|ui| {
                                                if selection_checkbox(ui, &mut checked, available, &relative) {
                                                    update_selection(&mut self.selection, path, *folder, checked);
                                                    self.selecting = true;
                                                }
                                                if !*folder && !locked && list_thumbnail(ui, thumbnail, path) {
                                                    action = UsageAction::Preview(path.clone(), *bytes, false);
                                                }
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(name_w, 28.0),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        ui.set_min_width(name_w);
                                                        ui.set_max_width(name_w);
                                                        if let Some(reason) = protection {
                                                            ui.colored_label(super::theme::status_warn(), "Protected").on_hover_text(reason);
                                                        } else if locked {
                                                            ui.colored_label(super::theme::accent(), "Locked");
                                                        }

                                                        if focus_on && t > 0.01 {
                                                            ui.add_space(6.0 * t);
                                                        }
                                                        let active_focus = focus_on && t > 0.35;
                                                        if *folder {
                                                            if clickable_folder(ui, &relative, path, active_focus) {
                                                                next_folder = Some(path.clone());
                                                            }
                                                        } else if clickable_file(ui, &relative, path, active_focus) {
                                                            action = UsageAction::Preview(path.clone(), *bytes, false);
                                                        }
                                                        if focus_on && t > 0.05 {
                                                            let line_start = ui.cursor().min.x + 8.0;
                                                            let line_end = ui.max_rect().right() - 8.0;
                                                            if line_end - line_start > 18.0 {
                                                                let acc = super::theme::accent();
                                                                let alpha = (95.0 * t).round() as u8;
                                                                let y = ui.max_rect().center().y;
                                                                ui.painter().line_segment(
                                                                    [
                                                                        egui::Pos2::new(line_start, y),
                                                                        egui::Pos2::new(line_end, y),
                                                                    ],
                                                                    egui::Stroke::new(
                                                                        1.0,
                                                                        egui::Color32::from_rgba_unmultiplied(
                                                                            acc.r(),
                                                                            acc.g(),
                                                                            acc.b(),
                                                                            alpha,
                                                                        ),
                                                                    ),
                                                                );
                                                            }
                                                        }
                                                    },
                                                );
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(size_w, 28.0),
                                                    egui::Layout::top_down(egui::Align::Min),
                                                    |ui| {
                                                        ui.set_min_width(size_w);
                                                        ui.set_max_width(size_w);
                                                        ui.label(
                                                            egui::RichText::new(format_bytes(*bytes))
                                                                .strong()
                                                                .color(if focus_on && t > 0.35 {
                                                                    super::theme::accent()
                                                                } else {
                                                                    super::theme::text_primary()
                                                                }),
                                                        );
                                                        ui.add(egui::ProgressBar::new(share).desired_height(3.));
                                                    },
                                                );
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(act_w, 28.0),
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.set_min_width(act_w);
                                                        ui.set_max_width(act_w);
                                                        let row_action = file_actions(ui, path, *folder, enabled, true, &mut menu_open);
                                                        match row_action {
                                                            RowAction::Drill => next_folder = Some(path.clone()),
                                                            RowAction::Scan => {
                                                                action = UsageAction::ScanFolder(path.clone());
                                                            }
                                                            RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                                            RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                                            RowAction::Select => {
                                                                self.selecting = true;
                                                                if self.selection.remove(path).is_none() {
                                                                    self.selection.insert(path.clone(), *folder);
                                                                }
                                                            }
                                                            RowAction::Archive => action = UsageAction::Archive(path.clone(), *folder),
                                                            RowAction::Lock => action = UsageAction::Lock(path.clone(), *folder),
                                                            RowAction::Open | RowAction::Reveal => {
                                                                self.operation_status = open_usage_item(path, row_action).err().map(|err| (err, false));
                                                            }
                                                            RowAction::None => {}
                                                        }
                                                    },
                                                );
                                            });
                                        } else {
                                            ui.vertical(|ui| {
                                                ui.set_max_width(row_w);
                                                let active_focus = focus_on && t > 0.35;
                                                ui.horizontal(|ui| {
                                                    if selection_checkbox(ui, &mut checked, available, &relative) {
                                                        update_selection(&mut self.selection, path, *folder, checked);
                                                        self.selecting = true;
                                                    }
                                                    if !*folder && !locked && list_thumbnail(ui, thumbnail, path) {
                                                        action = UsageAction::Preview(path.clone(), *bytes, false);
                                                    }

                                                        if let Some(reason) = protection {
                                                            ui.colored_label(super::theme::status_warn(), "Protected").on_hover_text(reason);
                                                        } else if locked {
                                                            ui.colored_label(super::theme::accent(), "Locked");
                                                        }
                                                if *folder {
                                                    if clickable_folder(ui, &relative, path, active_focus) {
                                                        next_folder = Some(path.clone());
                                                    }
                                                } else if clickable_file(ui, &relative, path, active_focus) {
                                                    action = UsageAction::Preview(path.clone(), *bytes, false);
                                                }
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(format_bytes(*bytes));
                                                    let row_action = file_actions(ui, path, *folder, enabled, false, &mut menu_open);
                                                        match row_action {
                                                        RowAction::Drill => next_folder = Some(path.clone()),
                                                        RowAction::Scan => {
                                                            action = UsageAction::ScanFolder(path.clone());
                                                        }
                                                        RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                                        RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                                            RowAction::Select => {
                                                                self.selecting = true;
                                                                if self.selection.remove(path).is_none() {
                                                                    self.selection.insert(path.clone(), *folder);
                                                                }
                                                            }
                                                            RowAction::Archive => action = UsageAction::Archive(path.clone(), *folder),
                                                            RowAction::Lock => action = UsageAction::Lock(path.clone(), *folder),
                                                            RowAction::Open | RowAction::Reveal => {
                                                                self.operation_status = open_usage_item(path, row_action).err().map(|err| (err, false));
                                                            }
                                                        RowAction::None => {}
                                                    }
                                                });
                                                ui.add(egui::ProgressBar::new(share).desired_height(3.));
                                            });
                                        }
                                    },
                                );
                                if !*folder && !locked && ui.is_rect_visible(row_resp.rect) {
                                    visible_files.push(path.clone());
                                }
                                let right_click = !delete_prompt_active
                                    && ui.rect_contains_pointer(row_resp.rect)
                                    && ui.input(|input| input.pointer.button_clicked(egui::PointerButton::Secondary));
                                let menu = egui::Popup::context_menu(&row_resp)
                                    .open_memory(right_click.then_some(egui::SetOpenCommand::Bool(true)))
                                    .show(|ui| usage_row_menu(ui, path, *folder, enabled));
                                menu_open |= menu.is_some();
                                if let Some(menu) = menu {
                                    let row_action = menu.inner;
                                    match row_action {
                                        RowAction::Scan => action = UsageAction::ScanFolder(path.clone()),
                                        RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                        RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                                            RowAction::Select => {
                                                                self.selecting = true;
                                                                if self.selection.remove(path).is_none() {
                                                                    self.selection.insert(path.clone(), *folder);
                                                                }
                                                            }
                                                            RowAction::Archive => action = UsageAction::Archive(path.clone(), *folder),
                                                            RowAction::Lock => action = UsageAction::Lock(path.clone(), *folder),
                                                            RowAction::Open | RowAction::Reveal => {
                                                                self.operation_status = open_usage_item(path, row_action).err().map(|err| (err, false));
                                                            }
                                        _ => {}
                                    }
                                }
                                if !spotlight_active && (menu_open || row_hovered) {
                                    let target = (relative, *bytes, path.clone(), *folder);
                                    if menu_open {
                                        menu_target = Some(target);
                                        self.focused_row = Some(row_idx);
                                    } else {
                                        if !key_nav_used && (pointer_moved || self.focused_row.is_none()) {
                                            self.focused_row = Some(row_idx);
                                        }
                                        next_hovered = Some(target);
                                    }
                                }
                                if scroll_to_focused && self.focused_row == Some(row_idx) {
                                    row_resp.scroll_to_me(Some(egui::Align::Center));
                                }
                                ui.add_space(2.0);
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
                self.load_gallery_images(ui.ctx(), &visible_files);
            }
            ViewMode::Treemap => {
                let tm = treemap::render(
                    ui,
                    &usage.rows[..usage.rows.len().min(TREEMAP_LIMIT)],
                    usage.bytes,
                    &self.folder,
                    enabled,
                    self.demo_hover_row,
                    &self.selection,
                    self.selecting,
                );
                next_hovered = tm.hovered;
                match tm.action {
                    treemap::TreemapAction::Drill(path) => next_folder = Some(path),
                    treemap::TreemapAction::Scan(path) => action = UsageAction::ScanFolder(path),
                    treemap::TreemapAction::Recycle(path) => recycle_request = Some((path, true)),
                    treemap::TreemapAction::Preview(path, bytes, is_folder) => {
                        action = UsageAction::Preview(path, bytes, is_folder);
                    }
                    treemap::TreemapAction::Select(path, folder) => {
                        self.selecting = true;
                        if self.selection.remove(&path).is_none() {
                            self.selection.insert(path, folder);
                        }
                    }
                    treemap::TreemapAction::Archive(path, folder) => action = UsageAction::Archive(path, folder),
                    treemap::TreemapAction::Lock(path, folder) => action = UsageAction::Lock(path, folder),
                    treemap::TreemapAction::None => {}
                }
                if usage.matches > TREEMAP_LIMIT {
                    ui.add_space(4.0);
                    ui.weak(format!(
                        "Showing top {} of {} entries by size. Search or filter to narrow treemap.",
                        TREEMAP_LIMIT,
                        usage.matches
                    ));
                }
            }
            ViewMode::Gallery => {
                let width = ui.available_width().min(ui.clip_rect().right() - ui.cursor().left()).max(1.0);
                let gap = ui.spacing().item_spacing.x;
                let columns = ((width + gap) / (156.0 + gap)).floor().clamp(1.0, 8.0) as usize;
                let tile_width = ((width - gap * (columns - 1) as f32) / columns as f32).max(1.0);
                let mut visible_files = Vec::new();
                if usage.rows.is_empty() {
                    ui.weak("No matching files in this saved scan.");
                }
                egui::ScrollArea::vertical().id_salt(("usage_gallery", &self.folder))
                    .show_rows(ui, 130.0, usage.rows.len().div_ceil(columns), |ui, visible| {
                        for row in visible {
                            let start = row * columns;
                            let end = (start + columns).min(usage.rows.len());
                            let (row_rect, _) = ui.allocate_exact_size(
                                egui::vec2(width, 130.0), egui::Sense::hover(),
                            );
                            for (column, (path, bytes, folder)) in usage.rows[start..end].iter().enumerate() {
                                let locked = !*folder && super::zip_tools::is_vault(path);
                                if !*folder && !locked {
                                    visible_files.push(path.clone());
                                }
                                let label = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
                                let rect = egui::Rect::from_min_size(
                                    row_rect.min + egui::vec2(column as f32 * (tile_width + gap), 0.0),
                                    egui::vec2(tile_width, 130.0),
                                );
                                let response = ui.interact(rect, ui.make_persistent_id(path), egui::Sense::click());
                                response.widget_info(|| egui::WidgetInfo::labeled(
                                    egui::Role::Button, true, label.as_ref(),
                                ));
                                let fill = if response.hovered() || response.has_focus() {
                                    ui.visuals().widgets.hovered.bg_fill
                                } else {
                                    super::theme::row_even()
                                };
                                let painter = ui.painter().with_clip_rect(rect);
                                painter.rect_filled(rect, 8.0, fill);
                                let image_area = egui::Rect::from_center_size(
                                    egui::pos2(rect.center().x, rect.top() + 46.0),
                                    egui::vec2((tile_width - 14.0).max(1.0), 76.0),
                                );
                                let texture = if *folder || locked {
                                    None
                                } else {
                                    self.gallery_images.get(path).and_then(Option::as_ref)
                                };
                                let font = egui::TextStyle::Body.resolve(ui.style());
                                let muted = ui.visuals().weak_text_color();
                                if let Some(texture) = texture {
                                    let size = texture.size_vec2();
                                    let scale = (image_area.width() / size.x).min(image_area.height() / size.y).min(1.0);
                                    painter.image(
                                        texture.id(), egui::Rect::from_center_size(image_area.center(), size * scale),
                                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                                        egui::Color32::WHITE,
                                    );
                                } else {
                                    let placeholder = if *folder { "Folder" } else if locked { "Locked" } else { "File" };
                                    painter.text(image_area.center(), egui::Align2::CENTER_CENTER, placeholder, font.clone(), muted);
                                }
                                let color = ui.visuals().text_color();
                                let mut name = egui::text::LayoutJob::simple(
                                    label.into_owned(), font.clone(), color, image_area.width(),
                                );
                                name.wrap.max_rows = 1;
                                let name = painter.layout_job(name);
                                let name_pos = egui::pos2(rect.center().x - name.size().x / 2.0, rect.top() + 88.0);
                                painter.galley(name_pos, name, color);
                                painter.text(
                                    egui::pos2(rect.center().x, rect.top() + 110.0),
                                    egui::Align2::CENTER_TOP, format_bytes(*bytes), font, muted,
                                );
                                if response.on_hover_text(path.display().to_string()).clicked() {
                                    if *folder {
                                        next_folder = Some(path.clone());
                                    } else {
                                        action = UsageAction::Preview(path.clone(), *bytes, false);
                                    }
                                }
                            }
                        }
                    });
                self.load_gallery_images(ui.ctx(), &visible_files);
            }
            ViewMode::ByType => {
                ui.horizontal_wrapped(|ui| {
                    type_search(ui, &mut self.type_query);
                    if !self.type_query.is_empty() && super::theme::row_btn(
                        ui, "Clear", super::theme::BtnStyle::Ghost, true
                    ).clicked() {
                        self.type_query.clear();
                    }
                });
                ui.add_space(4.0);
                let query = self.type_query.trim().to_lowercase();
                let matches: Vec<_> = stats.iter().filter(|stat| matches_type(stat, &query)).collect();
                if matches.is_empty() {
                    ui.weak("No matching file types in this folder.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("usage_by_type_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, TYPE_ROW_HEIGHT, matches.len(), |ui, range| {
                        for index in range {
                            let stat = matches[index];
                            if type_row(ui, stat).clicked() {
                                self.kind = Some(extension_key(stat).to_owned());
                                self.input.clear();
                                self.search.clear();
                                self.mode = ViewMode::List;
                                refresh = true;
                            }
                        }
                    });
            }
        }
        if let Some(mode) = restore_view {
            refresh |= self.unfilter(mode);
            ui.ctx().request_repaint();
        }
        self.hovered_row = menu_target.or(next_hovered);
        if let Some(folder) = next_folder {
            self.selection.clear();
            self.selecting = false;
            if !nav_from_history && folder != self.folder {
                if self.history.last() != Some(&self.folder) {
                    self.history.push(self.folder.clone());
                }
                self.forward.clear();
            }
            self.folder = folder;
            self.unfilter(self.browse_mode);
            refresh = true;
        }
        if refresh {
            self.page = 0;
            self.focused_row = None;
            self.pending_recycle = None;
            self.request(ui.ctx());
        } else if let Some((path, folder)) = recycle_request {
            self.request_recycle(&path, folder);
        }
        action
    }
}

pub(super) fn clamp_focus_index(current: Option<usize>, len: usize) -> Option<usize> {
    if len == 0 {
        None
    } else {
        current.map(|idx| idx.min(len - 1))
    }
}

pub(super) fn step_focus_index(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let next = match current {
        None => {
            if delta >= 0 {
                0
            } else {
                last
            }
        }
        Some(idx) => {
            let clamped = idx.min(last);
            if delta >= 0 {
                clamped.saturating_add(delta as usize).min(last)
            } else {
                clamped.saturating_sub(delta.unsigned_abs())
            }
        }
    };
    Some(next)
}

fn list_thumbnail(ui: &mut egui::Ui, texture: Option<&egui::TextureHandle>, path: &Path) -> bool {
    let size = egui::vec2(60.0, 38.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Preview file"));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 4.0, super::theme::row_odd());
        if let Some(texture) = texture {
            let source = texture.size_vec2();
            let scale = (size.x / source.x).min(size.y / source.y);
            painter.image(
                texture.id(),
                egui::Rect::from_center_size(rect.center(), source * scale),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        } else {
            let label = path.extension().and_then(|ext| ext.to_str())
                .filter(|ext| ext.chars().count() <= 6).unwrap_or("File");
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, label,
                egui::TextStyle::Small.resolve(ui.style()), ui.visuals().weak_text_color());
        }
    }
    response.on_hover_text("Preview file").clicked()
}

fn view_mode_toggle(ui: &mut egui::Ui, mode: ViewMode) -> Option<ViewMode> {
    let mut selected = None;
    let c = super::theme::colors();
    egui::Frame::new()
        .fill(c.surface)
        .stroke(egui::Stroke::new(1.0, c.border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(3, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (target, label) in [
                    (ViewMode::List, "List"),
                    (ViewMode::Treemap, "Treemap"),
                    (ViewMode::Gallery, "Gallery"),
                    (ViewMode::ByType, "By Type"),
                ] {
                    let active = mode == target;
                    let style = if active {
                        super::theme::BtnStyle::Accent
                    } else {
                        super::theme::BtnStyle::Ghost
                    };
                    if super::theme::styled_btn(ui, label, style, true, 28.0, 12.5, 7)
                        .on_hover_text(match target {
                            ViewMode::List => "Show folders and files as a sorted size list",
                            ViewMode::Treemap => "Show proportional squarified treemap tiles",
                            ViewMode::Gallery => "Browse file thumbnails and open previews",
                            ViewMode::ByType => "Show total size and share grouped by file extension",
                        })
                        .clicked()
                    {
                        selected = Some(target);
                    }
                }
            });
        });
    selected
}

fn clickable_folder(ui: &mut egui::Ui, label: &str, full_path: &Path, focused: bool) -> bool {
    let color = if focused {
        super::theme::accent()
    } else {
        super::theme::text_primary()
    };
    let resp = ui.add(
        egui::Label::new(
            egui::RichText::new(label)
                .strong()
                .color(color),
        )
        .truncate()
        .sense(egui::Sense::click()),
    );
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(format!(
        "Click to drill into {}",
        full_path.display()
    ))
    .clicked()
}

const TYPE_ROW_HEIGHT: f32 = 39.0;

const AI_MODELS_FILTER: &str = ":ai-models";
const CATEGORIES: &[(&str, &str, &str)] = &[
    (":images", "Images", "jpg jpeg png gif webp avif heic heif bmp tiff svg dng ico"),
    (":videos", "Videos", "mp4 mkv mov avi webm m4v wmv mpg mpeg 3gp ts"),
    (":audio", "Audio", "mp3 wav flac aac m4a ogg opus wma aiff"),
    (":documents", "Documents", "pdf doc docx xls xlsx ppt pptx txt md csv rtf odt ods odp epub"),
    (":archives", "Archives", "zip rar 7z tar gz bz2 xz zst tgz"),
    (":apps", "Apps & installers", "exe msi msix appx apk dll"),
    (":photos", "Similar photos", "jpg jpeg png webp heic bmp gif avif"),
    (":similar", "Same-size media", "jpg jpeg png webp heic mp4 mov mkv webm"),
    (AI_MODELS_FILTER, "AI models", ""),
];

fn filter_label(filter: Option<&str>) -> String {
    match filter {
        None => "All types".into(),
        Some("") => "No extension".into(),
        Some(key) => CATEGORIES.iter().find(|category| category.0 == key)
            .map_or_else(|| format!(".{key}"), |category| category.1.into()),
    }
}


fn extension_key(stat: &ExtensionStat) -> &str {
    stat.ext.strip_prefix('.').unwrap_or("")
}

fn type_label(kind: &str) -> &str {
    if kind.is_empty() || kind == "(no ext)" { "No extension" } else { kind }
}

fn matches_type(stat: &ExtensionStat, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let ext = stat.ext.to_lowercase();
    let query = query.to_lowercase();
    ext.contains(&query)
        || (extension_key(stat).is_empty() && "no extension".contains(&query))
}

fn type_search(ui: &mut egui::Ui, query: &mut String) {
    ui.add(egui::TextEdit::singleline(query)
        .desired_width(ui.available_width().min(220.0))
        .hint_text("Filter types, e.g. .jpg"));
}

fn type_row(ui: &mut egui::Ui, stat: &ExtensionStat) -> egui::Response {
    use super::theme::{accent, bg_elevated, border, colors, text_muted, text_primary};
    use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), TYPE_ROW_HEIGHT),
        Sense::click(),
    );
    let name = type_label(&stat.ext);
    let size = format_bytes(stat.bytes);
    let share = format!("{:.1}%", stat.share_pct);
    let count = format!("{} files", stat.files);
    response.widget_info(|| egui::WidgetInfo::labeled(
        egui::Role::Button, true, format!("{name}, {count}, {size}, {share}")
    ));

    if ui.is_rect_visible(rect) {
        let painter = ui.painter().with_clip_rect(rect);
        if response.hovered() || response.has_focus() {
            painter.rect_filled(rect, 5.0, colors().elevated);
            if response.has_focus() {
                painter.rect_stroke(rect, 5.0, Stroke::new(1.0, accent()), StrokeKind::Inside);
            }
        } else {
            painter.hline(
                rect.left()..=rect.right(),
                rect.bottom() - 0.5,
                Stroke::new(1.0, border()),
            );
        }

        let left = rect.left() + 9.0;
        let right = rect.right() - 26.0;
        let regular = FontId::proportional(13.0);
        let secondary = FontId::proportional(10.5);
        let size_width = painter.layout_no_wrap(size.clone(), regular.clone(), text_primary()).size().x;
        let chart_width = (rect.width() * 0.24).clamp(70.0, 190.0);
        let reserved = if rect.width() >= 430.0 { chart_width + 79.0 } else { size_width };
        let name_limit = (right - left - reserved - 14.0).max(1.0);
        let mut title = egui::text::LayoutJob::simple_singleline(name.to_owned(), regular.clone(), text_primary());
        title.wrap.max_width = name_limit;
        title.wrap.max_rows = 1;
        title.wrap.break_anywhere = true;
        painter.galley(Pos2::new(left, rect.top() + 3.0), painter.layout_job(title), Color32::PLACEHOLDER);
        painter.text(Pos2::new(left, rect.bottom() - 4.0), Align2::LEFT_BOTTOM, count, secondary.clone(), text_muted());
        painter.text(Pos2::new(right, rect.top() + 3.0), Align2::RIGHT_TOP, size, regular, text_primary());
        painter.text(Pos2::new(right, rect.bottom() - 4.0), Align2::RIGHT_BOTTOM, share, secondary, text_muted());

        if rect.width() >= 430.0 {
            let track_end = right - 79.0;
            let track_start = track_end - chart_width;
            let track = Rect::from_min_max(
                Pos2::new(track_start, rect.center().y - 2.0),
                Pos2::new(track_end, rect.center().y + 2.0),
            );
            painter.rect_filled(track, 2.0, bg_elevated());
            let filled = track.width() * (stat.share_pct / 100.0).clamp(0.0, 1.0);
            painter.rect_filled(Rect::from_min_size(track.min, Vec2::new(filled, track.height())), 2.0, accent());
        }

        let arrow = Pos2::new(rect.right() - 11.0, rect.center().y);
        let arrow_color = if response.hovered() { accent() } else { text_muted() };
        painter.line(
            vec![arrow + Vec2::new(-2.0, -3.0), arrow + Vec2::new(1.0, 0.0), arrow + Vec2::new(-2.0, 3.0)],
            Stroke::new(1.2, arrow_color),
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn clip(ui: &mut egui::Ui, value: &str, strong: bool) {
    let text = egui::RichText::new(value);
    ui.add(egui::Label::new(if strong { text.strong() } else { text.weak() }).truncate())
        .on_hover_text(value);
}

fn clickable_file(ui: &mut egui::Ui, label: &str, full_path: &Path, focused: bool) -> bool {
    let color = if focused {
        super::theme::accent()
    } else {
        super::theme::text_primary()
    };
    let resp = ui.add(
        egui::Label::new(egui::RichText::new(label).color(color))
            .truncate()
            .sense(egui::Sense::click()),
    );
    if resp.hovered() && !super::theme::is_spotlight_active() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(format!("Click to preview/play {}", full_path.display()))
        .clicked()
}

fn recycle_selected(items: BTreeMap<PathBuf, bool>) -> (Vec<PathBuf>, Vec<String>) {
    let mut removed = Vec::new();
    let mut errors = Vec::new();
    for (path, folder) in items {
        let result = if path.is_dir() != folder {
            Err("Item changed since the scan.".into())
        } else if crate::safety::classify_path_safety(&path).protected_reason().is_some() {
            Err("Protected item.".into())
        } else {
            crate::actions::move_to_recycle_bin(&path)
        };
        match result {
            Ok(_) => removed.push(path),
            Err(error) => errors.push(format!("{}: {error}", path.display())),
        }
    }
    (removed, errors)
}

// Index by mean brightness. A match within 16 levels per channel
// must be in this bin or a neighboring bin (triangle inequality).
fn photo_groups(rows: Vec<(PathBuf, u64, bool)>) -> Vec<(PathBuf, u64, bool)> {
    let mut groups = Vec::<([i32; 192], Vec<_>)>::new();
    let mut bins = vec![Vec::<usize>::new(); 16];
    for row in rows {
        let Some(image) = super::preview::photo_sample(&row.0) else { continue };
        let [w, h] = image.size;
        if w < 8 || h < 8 { continue; }
        let mut grid = [0; 192];
        let mut counts = [0; 64];
        for (i, pixel) in image.pixels.iter().enumerate() {
            let cell = (i / w * 8 / h) * 8 + i % w * 8 / w;
            counts[cell] += 1;
            for (c, v) in pixel.to_array()[..3].iter().enumerate() {
                grid[cell * 3 + c] += i32::from(*v);
            }
        }
        for (i, v) in grid.iter_mut().enumerate() { *v /= counts[i / 3]; }
        let bin = grid.iter().sum::<i32>() as usize / 192 / 16;
        let found = bins[bin.saturating_sub(1)..=(bin + 1).min(15)].iter().flatten().find(|&&id| {
            let mut error = 0;
            for (a, b) in grid.iter().zip(&groups[id].0) {
                error += (a - b).abs();
                if error > 16 * 192 { return false; }
            }
            true
        });
        if let Some(&id) = found {
            groups[id].1.push(row);
        } else {
            bins[bin].push(groups.len());
            groups.push((grid, vec![row]));
        }
    }
    groups.into_iter().filter(|(_, g)| g.len() > 1).flat_map(|(_, g)| g).collect()
}

#[test]
#[ignore = "requires synthetic photo fixtures"]
fn photo_fixture() {
    let dir = PathBuf::from(std::env::var_os("DM_PHOTOS").unwrap());
    let rows = ["original.png", "scaled.jpg", "different.png"].map(|name| {
        let path = dir.join(name);
        let size = path.metadata().unwrap().len();
        (path, size, false)
    });
    assert_ne!(rows[0].1, rows[1].1);
    assert_eq!(photo_groups(rows.to_vec()), rows[..2]);
}

fn summarize(
    capture: &growth::Capture,
    folder: &Path,
    search: &str,
    filter: Option<&str>,
) -> Usage {
    let mut entries = BTreeMap::<PathBuf, (u64, bool)>::new();
    let mut rows = Vec::new();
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
        if filter.is_some_and(|filter| {
            if filter == AI_MODELS_FILTER {
                return !crate::safety::is_ai_model_file(path);
            }
            let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
            if let Some((_, _, extensions)) = CATEGORIES.iter().find(|category| category.0 == filter) {
                return !extensions.split_ascii_whitespace().any(|candidate| extension.eq_ignore_ascii_case(candidate));
            }
            !extension.eq_ignore_ascii_case(filter) && (extension.is_ascii() || extension.to_lowercase() != filter)
        }) || (!search.is_empty() && !relative.to_string_lossy().to_lowercase().contains(search)) {
            continue;
        }
        bytes = bytes.saturating_add(size);
        files += 1;
        if filter.is_some() {
            rows.push((path.clone(), size, false));
            continue;
        }
        let is_folder = filter.is_none() && search.is_empty() && parts.next().is_some();
        let key = if is_folder {
            folder.join(first.as_os_str())
        } else {
            path.clone()
        };
        let row = entries.entry(key).or_insert((0, is_folder));
        row.0 = row.0.saturating_add(size);
    }
    rows.extend(entries.into_iter().map(|(path, (bytes, folder))| (path, bytes, folder)));
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    if filter == Some(":photos") {
        rows = photo_groups(rows);
        bytes = rows.iter().map(|row| row.1).sum();
        files = rows.len();
    }
    if filter == Some(":similar") {
        let key = |path: &Path, size| (size, path.extension().unwrap_or_default().to_ascii_lowercase());
        let mut counts = std::collections::HashMap::new();
        for (path, size, _) in &rows {
            *counts.entry(key(path, *size)).or_insert(0usize) += 1;
        }
        rows.retain(|(path, size, _)| *size > 0 && counts[&key(path, *size)] > 1);
        bytes = rows.iter().map(|row| row.1).sum();
        files = rows.len();
    }
    let matches = rows.len();
    if filter.is_none() {
        rows.truncate(100);
    }
    Usage {
        rows,
        bytes,
        files,
        matches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_folder_replaces_old_rows_and_clears_extension_filter() {
        let root = std::env::temp_dir();
        let original = root.join("album");
        let photo = original.join("secret.jpg");
        let vault = root.join("album.dmlock");
        let mut view = UsageView::default();
        view.load_demo_data(root.clone(), root.clone(), vec![], vec![(photo.clone(), 100, false)], vec![], 100, 1);
        let capture = growth::Capture {
            files: [(photo.clone(), 100)].into(),
            ..Default::default()
        };
        view.data = Some(Arc::new((true, chrono::Local::now().date_naive(), capture)));
        view.kind = Some("jpg".into());
        view.selection.insert(photo, false);
        view.replace_locked_path(&original, vault.clone(), 150);
        assert!(view.kind.is_none() && view.selection.is_empty() && view.dirty);
        let capture = &view.data.as_ref().unwrap().2;
        assert_eq!(summarize(capture, &root, "", None).rows, vec![(vault, 150, false)]);
    }

    #[test]
    fn leaving_a_type_preserves_folder_and_previous_view() {
        let folder = std::env::temp_dir();
        for mode in [ViewMode::List, ViewMode::Treemap] {
            let mut view = UsageView {
                folder: folder.clone(),
                history: vec![folder.parent().unwrap().to_owned()],
                mode: ViewMode::List,
                browse_mode: mode,
                kind: Some("jpg".into()),
                search: "photo".into(),
                input: "photo".into(),
                ..Default::default()
            };
            assert!(view.in_type_view());
            assert!(view.unfilter(view.browse_mode));
            assert_eq!(view.mode, mode);
            assert_eq!(view.folder, folder);
            assert_eq!(view.history.len(), 1);
            assert!(!view.in_type_view() && view.search.is_empty() && view.input.is_empty());
        }
    }

    #[test]
    fn batch_recycle_blocks_folder_with_protected_descendant() {
        let root = std::env::current_dir().unwrap().join(format!("diskmanagement-protected-{}", std::process::id()));
        let folder = root.join("nested");
        std::fs::create_dir_all(&folder).unwrap();
        let protected = folder.join("ntuser.dat");
        std::fs::write(&protected, "fixture").unwrap();
        let (moved, skipped) = recycle_selected([(root.clone(), true)].into());
        assert!(moved.is_empty());
        assert!(skipped[0].contains("protected item"));
        assert_eq!(std::fs::read_to_string(&protected).unwrap(), "fixture");
        std::fs::remove_file(protected).unwrap();
        std::fs::remove_dir(folder).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "uses Recycle Bin with generated fixtures"]
    fn batch_recycles_selected_file_and_folder() {
        let root = std::env::temp_dir().join(format!("diskmanagement-batch-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let file = root.join("sample.txt");
        let folder = root.join("folder");
        std::fs::write(&file, "test").unwrap();
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("nested.txt"), "nested").unwrap();
        let (moved, skipped) = recycle_selected([(file.clone(), false), (folder.clone(), true)].into());
        let recycled = crate::scanner::advanced::list_recycle_bin().unwrap();
        for item in recycled {
            if item.raw.original_parent == root {
                crate::scanner::advanced::restore_recycle_item(item.raw).unwrap();
            }
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "test");
        assert_eq!(std::fs::read_to_string(folder.join("nested.txt")).unwrap(), "nested");
        std::fs::remove_dir_all(root).unwrap();
        assert_eq!(moved.len(), 2);
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    #[test]
    fn prune_deleted_current_folder_preserves_a_valid_back_destination() {
        let root = PathBuf::from(r"C:\dm-history-test");
        let deleted = root.join("deleted");
        let mut view = UsageView::default();
        view.folder = deleted.clone();
        view.history = vec![root.clone(), deleted.clone()];
        view.forward = vec![deleted.join("child")];

        view.prune_deleted_path(&deleted);

        assert_eq!(view.folder, root);
        assert!(view.history.is_empty());
        assert!(view.forward.is_empty());
        assert!(view.dirty);
    }

    #[test]
    fn prepare_recovers_when_current_path_was_removed_externally() {
        let base = std::env::temp_dir().join(format!(
            "diskmanagement-history-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let parent = base.join("parent");
        let deleted = parent.join("deleted");
        std::fs::create_dir_all(&deleted).unwrap();
        let mut view = UsageView::default();
        view.folder = deleted.clone();
        view.history = vec![base.clone(), deleted.clone()];
        view.scope = Some((base.clone(), true));
        std::fs::remove_dir(&deleted).unwrap();

        view.prepare(&egui::Context::default(), &base, true);

        assert_eq!(view.folder, base);
        assert!(view.history.iter().all(|path| path.exists()));
        assert!(view.dirty || view.pending.is_some());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn disk_usage_shows_thumbnails_in_list_and_gallery() {
        let root = PathBuf::from(r"C:\dm-gallery");
        let image = root.join("photo.jpg");
        let video = root.join("clip.mp4");
        let vault = root.join("private.dmlock");
        for width in [260.0, 900.0] {
            let ctx = egui::Context::default();
            let mut view = UsageView::default();
            view.load_demo_data(
                root.clone(),
                root.clone(),
                vec![],
                vec![(image.clone(), 20, false), (video.clone(), 10, false), (vault.clone(), 5, false)],
                vec![],
                35,
                3,
            );
            view.mode = ViewMode::Gallery;
            let texture = ctx.load_texture(
                "fixture-thumbnail",
                egui::ColorImage::filled([96, 54], egui::Color32::BLUE),
                egui::TextureOptions::LINEAR,
            );
            let texture_id = texture.id();
            view.gallery_images.insert(image.clone(), Some(texture));
            view.gallery_images.insert(video.clone(), None);

            let frame = |view: &mut UsageView, events| {
                let mut action = UsageAction::None;
                let mut output = ctx.run_ui(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0))),
                    events,
                    ..Default::default()
                }, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| { action = view.render(ui, &root, true, "Scan", true, false); });
                });
                output.textures_delta.clear();
                (output, action)
            };
            let (output, _) = frame(&mut view, vec![]);
            let find_label = |name| {
                output.shapes.iter().rev().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == name => {
                        let bounds = egui::Rect::from_min_size(text.pos, text.galley.size());
                        assert!(shape.clip_rect.expand(1.0).contains_rect(bounds), "{name} at {width}");
                        Some(bounds.center())
                    }
                    _ => None,
                }).expect("visible gallery label")
            };
            let pos = find_label("photo.jpg");
            let video_label = find_label("clip.mp4");
            find_label("Locked");
            if width < 300.0 {
                assert!((video_label.y - pos.y).abs() > 100.0, "{width}: {pos:?}, {video_label:?}");
            } else {
                assert!((video_label.y - pos.y).abs() < 25.0, "{width}: {pos:?}, {video_label:?}");
                assert!((video_label.x - pos.x).abs() > 100.0);
            }
            assert!(view.gallery_pending.is_none());
            let button = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            frame(&mut view, vec![egui::Event::PointerMoved(pos), button(true)]);
            let (_, action) = frame(&mut view, vec![button(false)]);
            assert_eq!(action, UsageAction::Preview(image.clone(), 20, false));
            view.mode = ViewMode::List;
            let (list, _) = frame(&mut view, vec![]);
            assert!(list.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => mesh.texture_id == texture_id,
                _ => false,
            }), "file thumbnail in List at {width}px");
            assert!(view.gallery_pending.is_none());
        }
    }

    #[test]
    fn overview_and_by_type_rows_open_exact_files_at_compact_and_wide_widths() {
        let root = PathBuf::from(r"C:\dm-type-click");
        let photo = root.join("folder").join("photo.JPG");
        let capture = growth::Capture {
            files: [(photo.clone(), 500), (root.join("photo.jpg.txt"), 400), (root.join("README"), 100)]
                .into_iter()
                .chain((0..800).map(|i| (root.join(format!("fixture-{i}.sample{i}")), 1)))
                .collect(),
            ..Default::default()
        };
        for (width, overview) in [
            (260.0, false), (420.0, false), (420.0, true), (580.0, true), (1100.0, false),
        ] {
            let ctx = egui::Context::default();
            let mut view = UsageView::default();
            view.load_demo_data(root.clone(), root.clone(), vec![], vec![], vec![], 1800, 803);
            view.data = Some(Arc::new((true, chrono::Local::now().date_naive(), capture.clone())));
            let stats = Arc::new(aggregate_by_extension(&capture.files, &root));
            view.root_types = Some(Arc::clone(&stats));
            view.folder_types = Some((root.clone(), Arc::clone(&stats)));
            view.mode = ViewMode::ByType;
            if width >= 580.0 {
                view.browse_mode = ViewMode::Treemap;
            }
            let expected_mode = view.browse_mode;
            if overview {
                view.overview_type_query = ".jpg".into();
            }
            let frame = |view: &mut UsageView, events, overview| {
                let mut output = ctx.run_ui(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 500.0))),
                    events,
                    ..Default::default()
                }, |ui| {
                    if overview {
                        view.render_overview_types(ui, &root, true);
                    } else {
                        view.render(ui, &root, true, "Scan", true, false);
                    }
                });
                output.textures_delta.clear();
                output
            };
            let output = frame(&mut view, vec![], overview);
            let texts: Vec<_> = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(label) => Some(label),
                _ => None,
            }).collect();
            assert!(texts.iter().filter(|label| label.galley.text().starts_with(".sample")).count() < 30);
            if overview {
                assert!(!texts.iter().any(|label| label.galley.text().starts_with(".txt")));
            }
            let label = texts.iter().rfind(|label| label.galley.text() == ".jpg").unwrap();
            let size = output.shapes.iter().rev().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "500 B" => Some((text, shape.clip_rect)),
                _ => None,
            }).unwrap();
            assert!((size.0.pos.y - label.pos.y).abs() < 1.0);
            assert!(size.0.pos.x > label.pos.x + label.galley.size().x);
            assert!(size.1.expand(1.0).contains_rect(egui::Rect::from_min_size(size.0.pos, size.0.galley.size())));
            let pos = label.pos + label.galley.size() / 2.0;
            let button = |pressed| egui::Event::PointerButton {
                pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            frame(&mut view, vec![egui::Event::PointerMoved(pos), button(true)], overview);
            frame(&mut view, vec![button(false)], overview);
            assert_eq!(view.mode, ViewMode::List, "row click at width {width}");
            assert_eq!(view.kind.as_deref(), Some("jpg"));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while view.pending.is_some() && std::time::Instant::now() < deadline {
                frame(&mut view, vec![], false);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(view.result.as_ref().unwrap().rows, vec![(photo.clone(), 500, false)]);
            assert!(Arc::ptr_eq(view.root_types.as_ref().unwrap(), &stats));
            let output = frame(&mut view, vec![], false);
            let back = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Back to folder" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            }).expect("visible return action");
            let click = |pressed| egui::Event::PointerButton {
                pos: back, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            };
            frame(&mut view, vec![egui::Event::PointerMoved(back), click(true)], false);
            frame(&mut view, vec![click(false)], false);
            assert!(view.kind.is_none(), "back clears type filter at width {width}");
            assert_eq!(view.folder, root);
            assert_eq!(view.mode, expected_mode);

        }
    }

    #[test]
    fn windows_profile_protection_is_visible_in_list() {
        for width in [420.0, 1100.0] {
            let root = PathBuf::from("C:/");
            let mut view = UsageView::default();
            view.load_demo_data(root.clone(), root.clone(), vec![],
                vec![(root.join("Users"), 100, true), (root.join("ProgramData"), 25, true)],
                vec![], 125, 2);
            let mut output = egui::Context::default().run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))),
                ..Default::default()
            }, |ui| { view.render(ui, &root, true, "Scan", true, false); });
            output.textures_delta.clear();
            let badges = output.shapes.iter().filter(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Protected")
            }).count();
            assert_eq!(badges, 2, "protected indicators at width {width}");
        }
    }

    #[test]
    fn inline_checkbox_toggles_file_and_folder_selection() {
        let ctx = egui::Context::default();
        let folder = PathBuf::from("folder");
        let file = PathBuf::from("file.txt");
        let mut selection = BTreeMap::new();
        let mut frame = |events| {
            let mut centers = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                for (path, folder) in [(&folder, true), (&file, false)] {
                    let mut checked = selection.contains_key(path);
                    let response = ui.horizontal(|ui| {
                        if selection_checkbox(ui, &mut checked, true, path.to_str().unwrap()) {
                            update_selection(&mut selection, path, folder, checked);
                        }
                    }).response;
                    centers.push(response.rect.center());
                }
            });
            output.textures_delta.clear();
            (centers, selection.clone())
        };
        let (centers, _) = frame(vec![]);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        for pos in centers.iter().copied() {
            frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
            frame(vec![click(pos, false)]);
        }
        assert_eq!(frame(vec![]).1, BTreeMap::from([(folder.clone(), true), (file.clone(), false)]));
        let pos = centers[0];
        frame(vec![egui::Event::PointerMoved(pos), click(pos, true)]);
        assert_eq!(frame(vec![click(pos, false)]).1, BTreeMap::from([(file, false)]));
    }

    #[test]
    fn right_click_on_folder_name_opens_the_row_actions() {
        let root = PathBuf::from(r"C:\DiskManagementTest");
        let folder = root.join("Right-click target");
        let other = root.join("Other folder");
        let mut view = UsageView::default();
        view.load_demo_data(
            root.clone(), root.clone(), vec![], vec![(folder.clone(), 100, true), (other, 50, true)], vec![], 150, 2,
        );
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(700.0, 500.0),
                )),
                events,
                ..Default::default()
            }, |ui| { view.render(ui, &root, true, "Scan", true, false); });
            output.textures_delta.clear();
            (output, view.hovered_row.as_ref().map(|(_, _, path, _)| path.clone()))
        };
        let locate = |output: &egui::FullOutput, text| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(label) if label.galley.text() == text => {
                    Some(label.pos + label.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let initial = frame(vec![]).0;
        let other_pos = locate(&initial, "Other folder").unwrap();
        let pos = locate(&initial, "Right-click target").unwrap();
        let right = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), right(true)]);
        frame(vec![right(false)]);
        let (menu, focused) = frame(vec![egui::Event::PointerMoved(other_pos)]);
        assert_eq!(focused.as_ref(), Some(&folder));
        for label in ["Select / Deselect", "Create ZIP…", "Scan this folder", "Open in Explorer", "Delete folder…", "Copy path"] {
            assert!(locate(&menu, label).is_some(), "{label} missing from right-click menu");
        }
        let pos = locate(&menu, "Select / Deselect").unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        frame(vec![click(false)]);
        assert!(locate(&frame(vec![]).0, "Trash selected (1)").is_some());

    }

    #[test]
    fn folder_recycle_review_shows_full_path_and_requires_acknowledgement() {
        let root = PathBuf::from(r"C:\DiskManagementTest");
        let folder = root.join("Sample folder");
        let mut view = UsageView::default();
        view.load_demo_data(
            root.clone(), root.clone(), vec![], vec![(folder.clone(), 100, true)], vec![], 100, 1,
        );
        view.request_recycle(&folder, true);
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO, egui::vec2(420.0, 480.0),
                )),
                ..Default::default()
            }, |ui| { view.render(ui, &root, true, "Scan", true, false); });
            output.textures_delta.clear();
            texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(label) => Some(label.galley.text().to_owned()),
                _ => None,
            }).collect();
        }
        assert!(texts.iter().any(|text| text == &folder.display().to_string()));
        assert!(texts.iter().any(|text| text.contains("entire folder")));
        assert!(texts.iter().any(|text| text.contains("I understand")));
        assert!(!view.recycle_acknowledged);
        assert!(view.recycle_pending.is_none());
    }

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

        let filtered = summarize(&data, root, "two", Some("log"));
        assert_eq!((filtered.bytes, filtered.files), (15, 1));
        assert!(!filtered.rows[0].2);
    }

    #[test]
    fn ai_filter_lists_nested_model_files_by_size() {
        let root = PathBuf::from("drive");
        let gguf = root.join("LM Studio/Llama-3.GGUF");
        let tensor = root.join("models/Qwen/model.safetensors");
        let blob = root.join(".ollama/models/blobs/sha256-abcd");
        let mut capture = crate::scanner::growth::Capture::default();
        capture.files = [
            (gguf.clone(), 20), (tensor.clone(), 10), (blob.clone(), 15),
            (root.join("projects/model.py"), 30),
        ].into_iter().collect();
        capture.files.insert(root.join("one.JPG"), 42);
        capture.files.insert(root.join("two.jpg"), 42);
        capture.files.insert(root.join("other.mp4"), 42);
        let candidates = summarize(&capture, &root, "", Some(":similar"));
        assert_eq!((candidates.files, candidates.bytes), (2, 84));
        let usage = summarize(&capture, &root, "", Some(AI_MODELS_FILTER));
        assert_eq!(usage.rows, vec![(gguf, 20, false), (blob.clone(), 15, false), (tensor, 10, false)]);
        assert_eq!(usage.bytes, 45);
        assert!(crate::safety::classify_path_safety(&blob).protected_reason().is_some());
    }

    #[test]
    fn extension_filter_lists_nested_files_and_keeps_all_pages() {
        let root = PathBuf::from(r"C:\dm-types");
        let mut files: BTreeMap<_, _> = (0..101)
            .map(|i| (root.join("photos").join(format!("{i}.JPG")), 5))
            .collect();
        files.insert(root.join("photos").join("photo.jpg.txt"), 1);
        files.insert(root.join("photos").join("README"), 2);
        let capture = growth::Capture { files, skipped: 0, free_bytes: None };
        let images = summarize(&capture, &root, "100", Some(":images"));
        assert_eq!(images.rows, vec![(root.join("photos").join("100.JPG"), 5, false)]);
        let documents = summarize(&capture, &root, "photos", Some(":documents"));
        assert_eq!(documents.rows, vec![(root.join("photos").join("photo.jpg.txt"), 1, false)]);
        let jpg = summarize(&capture, &root, "", Some("jpg"));
        assert_eq!(jpg.rows.len(), 101);
        assert!(jpg.rows.iter().all(|(_, _, folder)| !folder));
        let no_extension = summarize(&capture, &root, "", Some(""));
        assert_eq!(no_extension.rows, vec![(root.join("photos").join("README"), 2, false)]);
    }

    #[test]
    fn focus_index_navigation_steps_and_clamps_safely() {
        assert_eq!(step_focus_index(None, 0, 1), None);
        assert_eq!(step_focus_index(None, 0, -1), None);
        assert_eq!(clamp_focus_index(Some(3), 0), None);

        assert_eq!(step_focus_index(None, 5, 1), Some(0));
        assert_eq!(step_focus_index(None, 5, -1), Some(4));
        assert_eq!(step_focus_index(Some(0), 5, 1), Some(1));
        assert_eq!(step_focus_index(Some(4), 5, 1), Some(4));
        assert_eq!(step_focus_index(Some(0), 5, -1), Some(0));
        assert_eq!(step_focus_index(Some(3), 5, -1), Some(2));
        assert_eq!(step_focus_index(Some(12), 4, -1), Some(2));
        assert_eq!(clamp_focus_index(Some(10), 3), Some(2));
        assert_eq!(clamp_focus_index(None, 3), None);
    }
}

fn selection_checkbox(ui: &mut egui::Ui, checked: &mut bool, enabled: bool, name: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Checkbox::without_text(checked))
        .on_hover_text(format!("Select {name}"));
    response.widget_info(|| egui::WidgetInfo::selected(
        egui::Role::CheckBox, enabled, *checked, format!("Select {name}"),
    ));
    response.changed()
}

fn update_selection(selection: &mut BTreeMap<PathBuf, bool>, path: &Path, folder: bool, checked: bool) {
    if checked {
        selection.insert(path.to_owned(), folder);
    } else {
        selection.remove(path);
    }
}

fn usage_row_menu(ui: &mut egui::Ui, path: &Path, folder: bool, enabled: bool) -> RowAction {
    let safe = enabled && crate::safety::classify_path_safety(path).protected_reason().is_none();
    if ui.add_enabled(safe, egui::Button::new("Select / Deselect")).clicked() {
        ui.close();
        return RowAction::Select;
    }
    let zip = !folder && super::zip_tools::is_zip(path);
    let rar = !folder && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rar"));
    if rar && ui.button("Open RAR").clicked() {
        ui.close();
        return RowAction::Open;
    }
    if ui.add_enabled(zip || safe, egui::Button::new(if zip { "Extract ZIP…" } else { "Create ZIP…" })).clicked() {
        ui.close();
        return RowAction::Archive;
    }
    if !folder && super::zip_tools::is_vault(path) {
        if ui.add_enabled(safe, egui::Button::new("Unlock with password…")).clicked() {
            ui.close();
            return RowAction::Archive;
        }
    } else if ui.add_enabled(safe, egui::Button::new("Lock with password…")).clicked() {
        ui.close();
        return RowAction::Lock;
    }
    ui.separator();
    if ui.button(if folder { "Focus / Inspect…" } else { "Preview / Play…" }).clicked() {
        ui.close();
        return RowAction::Preview;
    }
    if folder && ui.add_enabled(enabled, egui::Button::new("Scan this folder")).clicked() {
        ui.close();
        return RowAction::Scan;
    }
    if ui.button("Open in Explorer").clicked() {
        ui.close();
        return RowAction::Reveal;
    }
    if folder && ui.add_enabled(enabled, egui::Button::new("Delete folder…")).clicked() {
        ui.close();
        return RowAction::Recycle;
    }
    if ui.button("Copy path").clicked() {
        ui.ctx().copy_text(path.display().to_string());
        ui.close();
    }
    RowAction::None
}

fn file_actions(
    ui: &mut egui::Ui,
    path: &Path,
    folder: bool,
    enabled: bool,
    rtl: bool,
    menu_open: &mut bool,
) -> RowAction {
    let mut act = RowAction::None;
    let mut draw_menu = |ui: &mut egui::Ui, act: &mut RowAction| {
        let menu = ui.menu_button("⋯", |ui| usage_row_menu(ui, path, folder, enabled));
        *menu_open = menu.inner.is_some();
        menu.response.on_hover_text("More actions");
        if let Some(action) = menu.inner
            && action != RowAction::None
        {
            *act = action;
        }
    };

    if rtl {
        draw_menu(ui, &mut act);
        if folder {
            if super::theme::row_btn(
                ui,
                "Scan",
                super::theme::BtnStyle::Accent,
                enabled,
            )
            .on_hover_text("Run a live scan scoped to this folder")
            .clicked()
            {
                act = RowAction::Scan;
            }
            if super::theme::row_btn(ui, "Drill", super::theme::BtnStyle::Secondary, true)
                .on_hover_text("Browse subfolders inside this directory")
                .clicked()
            {
                act = RowAction::Drill;
            }
        } else {
            if super::theme::row_btn(ui, "Open", super::theme::BtnStyle::Secondary, true).clicked() {
                act = if super::zip_tools::is_vault(path) || super::zip_tools::is_zip(path) {
                    RowAction::Archive
                } else {
                    RowAction::Open
                };
            }
            let preview_lbl = if matches!(
                super::preview::classify_media_kind(path, false),
                super::preview::MediaKind::Video | super::preview::MediaKind::Audio
            ) {
                "Play"
            } else {
                "Preview"
            };
            if super::theme::row_btn(ui, preview_lbl, super::theme::BtnStyle::Accent, true)
                .on_hover_text("Focus & play/preview before deleting")
                .clicked()
            {
                act = RowAction::Preview;
            }
        }
    } else {
        if folder {
            if super::theme::row_btn(ui, "Drill", super::theme::BtnStyle::Secondary, true)
                .on_hover_text("Browse subfolders inside this directory")
                .clicked()
            {
                act = RowAction::Drill;
            }
            if super::theme::row_btn(
                ui,
                "Scan",
                super::theme::BtnStyle::Accent,
                enabled,
            )
            .on_hover_text("Run a live scan scoped to this folder")
            .clicked()
            {
                act = RowAction::Scan;
            }
        } else {
            let preview_lbl = if matches!(
                super::preview::classify_media_kind(path, false),
                super::preview::MediaKind::Video | super::preview::MediaKind::Audio
            ) {
                "Play"
            } else {
                "Preview"
            };
            if super::theme::row_btn(ui, preview_lbl, super::theme::BtnStyle::Accent, true)
                .on_hover_text("Focus & play/preview before deleting")
                .clicked()
            {
                act = RowAction::Preview;
            }
            if super::theme::row_btn(ui, "Open", super::theme::BtnStyle::Secondary, true)
                .clicked()
            {
                act = if super::zip_tools::is_vault(path) || super::zip_tools::is_zip(path) {
                    RowAction::Archive
                } else {
                    RowAction::Open
                };
            }
        }
        draw_menu(ui, &mut act);
    }
    act
}

fn open_usage_item(path: &Path, action: RowAction) -> Result<(), String> {
    if action == RowAction::Reveal {
        return crate::actions::reveal_in_explorer(path);
    }
    crate::actions::open_with_default_app(path).map_err(|error| {
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rar")) && path.is_file() {
            format!("{error}. Associate .rar with an archive app in Windows. For multipart RAR, open the first part with every part in the same folder.")
        } else {
            error
        }
    })
}
