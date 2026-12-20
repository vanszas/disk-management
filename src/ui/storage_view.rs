use crate::actions::{open_in_explorer, spawn_junk_cleanup};
use crate::models::{DriveInfo, DuplicateGroup, ScanMessage, ScanReport, format_bytes};
use crate::scanner::junk::{self, CleanupSize};
use crate::storage::{self, ActionRecord, Preferences};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};

const GIB: u64 = 1 << 30;

#[derive(Clone)]
enum Request {
    Move {
        source: PathBuf,
        target: PathBuf,
        digest: Option<String>,
    },
    Duplicate {
        keep: PathBuf,
        remove: PathBuf,
        hash: String,
    },
}

impl Request {
    fn path(&self) -> &Path {
        match self {
            Self::Move { source, .. } => source,
            Self::Duplicate { remove, .. } => remove,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScanRequest {
    Audit,
    Duplicates,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Goal,
    Settings,
    History,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GoalAction {
    Cache,
    Move,
    Duplicates,
}

pub struct StorageView {
    goal: u64,
    action: GoalAction,
    destination: String,
    selections: HashSet<PathBuf>,
    estimates: HashMap<PathBuf, Option<u64>>,
    measuring: Option<Receiver<HashMap<PathBuf, Option<u64>>>>,
    review: Option<Request>,
    cache_review: bool,
    preview: Option<(PathBuf, String)>,
    protected_path: String,
    watch_path: String,
    watch_gib: u64,
    watchdog_allowlist_input: String,
    cleanup_sizes: HashMap<String, CleanupSize>,
    cleanup_size_rx: Option<Receiver<(String, CleanupSize)>>,
    cleanup_sizes_checked: Option<chrono::DateTime<chrono::Local>>,
    explorer_menu_cached: Option<bool>,
    preferences: Preferences,
    flash: Option<String>,
    current_drive: String,
    before: Option<u64>,
    journal: Vec<ActionRecord>,
    journal_dirty: bool,
    recycle: Option<(u64, u64)>,
    inspection: Option<Receiver<(String, Vec<ActionRecord>, Option<(u64, u64)>)>>,
    duplicate_group: usize,
    keeper: Option<PathBuf>,
    planned_moves: Vec<(Request, Option<u64>)>,
    planned_duplicates: Vec<(Request, Option<u64>)>,
}

impl Default for StorageView {
    fn default() -> Self {
        Self {
            goal: 20,
            action: GoalAction::Cache,
            destination: String::new(),
            preferences: storage::preferences(),
            selections: HashSet::new(),
            estimates: HashMap::new(),
            measuring: None,
            review: None,
            cache_review: false,
            preview: None,
            protected_path: String::new(),
            watch_path: String::new(),
            watch_gib: 10,
            watchdog_allowlist_input: String::new(),
            cleanup_sizes: HashMap::new(),
            cleanup_size_rx: None,
            cleanup_sizes_checked: None,
            explorer_menu_cached: None,
            flash: None,
            current_drive: String::new(),
            before: None,
            journal: Vec::new(),
            journal_dirty: true,
            recycle: None,
            inspection: None,
            duplicate_group: 0,
            keeper: None,
            planned_moves: Vec::new(),
            planned_duplicates: Vec::new(),
        }
    }
}

impl StorageView {
    pub fn changed(&mut self) {
        self.planned_moves.retain(|(item, _)| item.path().is_file());
        self.planned_duplicates
            .retain(|(item, _)| item.path().is_file());
        self.journal_dirty = true;
        self.estimates.clear();
        self.measuring = None;
    }

    fn update_preferences(&mut self, mut update: impl FnMut(&mut Preferences)) {
        let mut preferences = self.preferences.clone();
        update(&mut preferences);
        match storage::save_preferences(preferences.clone()) {
            Ok(()) => {
                self.preferences = preferences;
                self.flash = None;
                crate::tray::reload();
            }
            Err(err) => {
                self.flash = Some(format!("Could not save settings: {err}"));
            }
        }
    }

    pub fn render(
        &mut self,
        ui: &mut egui::Ui,
        drive: &DriveInfo,
        drives: &[DriveInfo],
        report: Option<&ScanReport>,
        groups: &[DuplicateGroup],
        busy: bool,
        tx: &Sender<ScanMessage>,
        started: &mut Option<String>,
        page: Page,
        scan_label: &str,
        offer_scan: bool,
    ) -> Option<ScanRequest> {
        if self.current_drive != drive.letter {
            self.current_drive.clone_from(&drive.letter);
            self.before = Some(drive.free_bytes);
            self.selections.clear();
            self.estimates.clear();
            self.measuring = None;
            self.review = None;
            self.planned_moves.clear();
            self.planned_duplicates.clear();
            self.recycle = None;
            self.journal_dirty = true;
        }
        if let Some(rx) = &self.inspection {
            match rx.try_recv() {
                Ok((letter, journal, recycle)) => {
                    self.inspection = None;
                    self.journal = journal;
                    if letter == drive.letter {
                        self.recycle = recycle;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.inspection = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.journal_dirty && self.inspection.is_none() {
            let (tx, rx) = mpsc::channel();
            let letter = drive.letter.clone();
            let root = drive.root.clone();
            let ctx = ui.ctx().clone();
            self.inspection = Some(rx);
            self.journal_dirty = false;
            std::thread::spawn(move || {
                let _ = tx.send((
                    letter,
                    storage::recent_actions(),
                    storage::recycle_size(&root),
                ));
                ctx.request_repaint();
            });
        }
        if let Some(receiver) = &self.measuring {
            match receiver.try_recv() {
                Ok(result) => {
                    self.estimates = result;
                    self.measuring = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.measuring = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        if page != Page::Goal {
            ui.heading(if page == Page::Settings {
                "Storage settings"
            } else {
                "Action history"
            });
            if let Some(message) = &self.flash {
                ui.label(message);
            }
            egui::ScrollArea::vertical()
                .id_salt("storage_manage")
                .show(ui, |ui| {
                    if page == Page::Settings {
                        self.render_preferences(ui, drives, report);
                    } else {
                        if self.inspection.is_some() {
                            ui.weak("Loading storage activity…");
                        } else if self.journal.is_empty() {
                            ui.weak("No storage actions recorded");
                        }
                        for action in self.journal.iter().filter(|action| {
                            storage::drive_letter(&action.path).as_deref() == Some(&drive.letter)
                        }) {
                            ui.group(|ui| {
                                ui.label(format!(
                                    "{} · {} · {}",
                                    action.at.format("%Y-%m-%d %H:%M"),
                                    action.action,
                                    action.result
                                ));
                                ui.label(action.path.display().to_string());
                                if let (Some(before), Some(after)) = (action.before, action.after) {
                                    ui.label(format!(
                                        "Free {} → {}",
                                        format_bytes(before),
                                        format_bytes(after)
                                    ));
                                }
                                if let (Some(target), Some(digest)) =
                                    (&action.destination, &action.verified_digest)
                                {
                                    ui.label(target.display().to_string());
                                    if ui
                                        .add_enabled(
                                            !busy && action.result == "Verified move completed",
                                            egui::Button::new("Review restore"),
                                        )
                                        .clicked()
                                    {
                                        self.review = Some(Request::Move {
                                            source: target.clone(),
                                            target: action.path.clone(),
                                            digest: Some(digest.clone()),
                                        });
                                    }
                                }
                            });
                        }
                    }
                });
            self.render_review(ui, busy, tx, started);
            return None;
        }

        ui.heading(format!("Space Goal · {}:", drive.letter));
        ui.horizontal_wrapped(|ui| {
            ui.label("Free up");
            ui.add(
                egui::DragValue::new(&mut self.goal)
                    .range(1..=65_536)
                    .suffix(" GiB"),
            );
        });
        let goal = self.goal * GIB;
        let gained = drive
            .free_bytes
            .saturating_sub(self.before.unwrap_or(drive.free_bytes));
        ui.add(
            egui::ProgressBar::new((gained as f64 / goal as f64).clamp(0.0, 1.0) as f32).text(
                format!("{} / {} gained", format_bytes(gained), format_bytes(goal)),
            ),
        );
        ui.label(format!(
            "{} free now · {} remaining to reach target",
            format_bytes(drive.free_bytes),
            format_bytes(goal.saturating_sub(gained))
        ));
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("Space options", |ui| {
                if ui.small_button("Reset goal baseline").clicked() {
                    self.before = Some(drive.free_bytes);
                }
                if ui.small_button("Refresh free space").clicked() {
                    let tx = tx.clone();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(ScanMessage::StorageDrives(
                            crate::scanner::drives::list_drives(),
                        ));
                        ctx.request_repaint();
                    });
                    self.journal_dirty = true;
                }
                if let Some((bytes, items)) = self.recycle {
                    ui.label(format!(
                        "Recycle Bin: {} · {items} items",
                        format_bytes(bytes)
                    ));
                }
                if ui.small_button("Open Recycle Bin").clicked() {
                    let _ = std::process::Command::new("explorer.exe")
                        .arg("shell:RecycleBinFolder")
                        .spawn();
                }
            });
        });
        if let Some(message) = &self.flash {
            ui.label(message);
        }

        ui.horizontal_wrapped(|ui| {
            for (action, label) in [
                (GoalAction::Cache, "Review cache"),
                (GoalAction::Move, "Move files"),
                (GoalAction::Duplicates, "Compare duplicates"),
            ] {
                ui.selectable_value(&mut self.action, action, label);
            }
        });
        ui.separator();
        let mut scan_requested = None;
        egui::ScrollArea::vertical().id_salt("space_goal").show(ui, |ui| {
            if let Some(report) = report {
                let mut cache = report.junk_items.iter()
                    .filter(|item| storage::drive_letter(&item.path).as_deref() == Some(&drive.letter)
                        && !storage::user_protected(&item.path, true)
                        && crate::safety::classify_path_safety(&item.path) == crate::safety::PathSafety::AllowedCache)
                    .collect::<Vec<_>>();
                cache.sort_unstable_by_key(|item| item.path.components().count());
                let mut unique: Vec<_> = Vec::new();
                for item in cache {
                    if !unique.iter().any(|root: &&crate::models::JunkItem| storage::inside(&item.path, &root.path)) {
                        unique.push(item);
                    }
                }
                unique.sort_unstable_by_key(|item| std::cmp::Reverse(item.size_bytes));
                let selected: Vec<_> = unique.iter().copied().filter(|item| self.selections.contains(&item.path)).collect();
                let shortlist: Vec<_> = selected.iter().map(|item| (item.path.clone(), item.category == "Dev Bloat", item.size_bytes)).collect();
                let files_eligible = report.heavy_files.iter().filter(|file|
                    storage::drive_letter(&file.path).as_deref() == Some(&drive.letter) && file.protected_reason.is_none()
                    && crate::safety::classify_path_safety(&file.path) == crate::safety::PathSafety::UserFile
                    && !unique.iter().any(|cache| storage::inside(&file.path, &cache.path))
                    && !report.installed_apps.iter().filter_map(|app| app.install_location.as_deref())
                        .any(|location| storage::inside(&file.path, location)));
                if self.action == GoalAction::Cache {
                ui.scope(|ui| {
                    if unique.is_empty() { ui.weak("No eligible cache in the saved scan"); }
                    let planned = selected.iter().map(|item| item.size_bytes).sum::<u64>();
                    let (bytes, unknown) = selected.iter().fold((0u64, 0usize), |(bytes, unknown), item| {
                        match self.estimates.get(&item.path).copied().flatten() {
                            Some(size) => (bytes.saturating_add(size), unknown),
                            None => (bytes, unknown + 1),
                        }
                    });
                    if selected.is_empty() {
                        ui.label("Choose cache to clear, then review your selection.");
                    } else {
                        ui.label(format!("{} selected · {} listed", selected.len(), format_bytes(planned)));
                        if unknown < selected.len() {
                            ui.weak(format!("{} allocated across measured items", format_bytes(bytes)));
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(!busy && !shortlist.is_empty(), egui::Button::new("Review cleanup")).clicked() {
                            self.cache_review = true;
                        }
                        if ui.add_enabled(!busy && !shortlist.is_empty(), egui::Button::new("Clear selection")).clicked() {
                            self.selections.clear();
                            ui.ctx().request_repaint();
                        }
                    if ui.add_enabled(!busy && self.measuring.is_none() && !shortlist.is_empty(), egui::Button::new("Measure selected allocation")).clicked() {
                        let roots: Vec<_> = shortlist.iter().map(|(path, _, _)| path.clone()).collect();
                        let (tx, receiver) = mpsc::channel();
                        let ctx = ui.ctx().clone();
                        self.measuring = Some(receiver);
                        std::thread::spawn(move || {
                            let results = roots.into_iter().map(|root| {
                                let measured = storage::allocated_tree(&root);
                                (root, measured)
                            }).collect();
                            let _ = tx.send(results);
                            ctx.request_repaint();
                        });
                    }
                    });
                    if self.measuring.is_some() {
                        let measure_id = ui.make_persistent_id("storage_measure_started");
                        let now = std::time::Instant::now();
                        let started = ui.ctx().data_mut(|d| {
                            d.get_temp::<Option<std::time::Instant>>(measure_id)
                                .flatten()
                                .unwrap_or_else(|| {
                                    d.insert_temp(measure_id, Some(now));
                                    now
                                })
                        });
                        let pct = super::theme::estimated_loading_pct(started, 1500.0);
                        super::theme::loading_bar(
                            ui,
                            pct,
                            "Measuring Allocation",
                            Some("Computing on-disk cluster usage..."),
                        );
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                    } else {
                        let measure_id = ui.make_persistent_id("storage_measure_started");
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(measure_id, Option::<std::time::Instant>::None));
                    }
                    ui.separator();
                    for item in &unique {
                        ui.push_id(&item.path, |ui| {
                            let mut checked = self.selections.contains(&item.path);
                            let mut detail = format!("{}\n{}", item.description, item.path.display());
                            if item.category == "Dev Bloat" {
                                detail.push_str("\nBuild or dependency installation may take longer next time.");
                            }
                            let name = super::theme::truncate_middle(&item.name, ((ui.available_width() - 115.) / 7.).max(12.) as usize);
                            ui.horizontal_wrapped(|ui| {
                                if ui.checkbox(&mut checked, name).on_hover_text(detail).changed() {
                                    if checked { self.selections.insert(item.path.clone()); }
                                    else { self.selections.remove(&item.path); }
                                    ui.ctx().request_repaint();
                                }
                                ui.weak(format_bytes(item.size_bytes));
                                if let Some(Some(size)) = self.estimates.get(&item.path) {
                                    ui.weak(format!("{} allocated", format_bytes(*size)));
                                }
                            });
                        });
                    }
                });

                }
                if self.cache_review {
                    let dialog = egui::Modal::new(egui::Id::unique("goal_cache_review")).show(ui.ctx(), |ui| {
                        ui.set_width((ui.ctx().content_rect().width() - 48.).clamp(220., 500.));
                        ui.heading(format!("Clean {} selected cache folders?", selected.len()));
                        ui.label("Some cache contents may be permanently removed if recycling fails.");
                        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                            for item in &selected {
                                ui.strong(format!("{} · {}", item.name, format_bytes(item.size_bytes)));
                                ui.label(&item.description);
                                let path = item.path.display().to_string();
                                ui.add(egui::Label::new(&path).truncate()).on_hover_text(&path);
                            }
                        });
                        if ui.add_enabled(!busy && !shortlist.is_empty(), egui::Button::new("Confirm cache cleanup")).clicked() {
                            spawn_junk_cleanup(shortlist, tx.clone(), ui.ctx().clone());
                            *started = Some("Cleaning selected cache folders…".into());
                            self.selections.clear();
                            self.cache_review = false;
                        }
                        ui.button("Cancel").clicked()
                    });
                    if dialog.inner || dialog.should_close() { self.cache_review = false; }
                }

                if self.action == GoalAction::Move {
                ui.scope(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Existing destination folder");
                        ui.text_edit_singleline(&mut self.destination);
                    });
                    if let Some(letter) = storage::drive_letter(Path::new(self.destination.trim())) {
                        if let Some(bytes) = storage::free(&letter) { ui.label(format!("{}: has {} free", letter, format_bytes(bytes))); }
                    }
                    for file in files_eligible.take(40) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} · {}", file.name, format_bytes(file.size_bytes))).on_hover_text(file.path.display().to_string());
                            if ui.small_button("Open").clicked() { open_in_explorer(&file.path); }
                            if ui.add_enabled(!busy && !self.destination.trim().is_empty(), egui::Button::new("Add move to plan").small()).clicked() {
                                let parent = Path::new(self.destination.trim());
                                if !parent.is_absolute() || storage::drive_letter(parent).as_deref() == Some(&drive.letter) {
                                    self.flash = Some("Choose an absolute folder on another drive.".into());
                                } else if let Some(name) = file.path.file_name() {
                                    let request = Request::Move { source: file.path.clone(), target: parent.join(name), digest: None };
                                    self.planned_moves.retain(|(item, _)| item.path() != file.path);
                                    self.planned_duplicates.retain(|(item, _)| item.path() != file.path);
                                    self.planned_moves.push((request, storage::allocated(&file.path)));
                                }
                            }
                        });
                    }
                    if ui.small_button("Windows installed apps").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:appsfeatures").spawn();
                    }
                    ui.label("Use the app, game launcher, or Windows Settings to move installed software when supported.");
                });
                }
                if self.action == GoalAction::Cache {
                ui.collapsing("Stale downloads and crash files", |ui| {
                    for file in &report.temporary_files {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} · {} · {}", file.name, format_bytes(file.size_bytes),
                                file.modified.map(|at| at.format("%Y-%m-%d").to_string()).unwrap_or_default()));
                            if ui.small_button("Check file").clicked() {
                                let status = storage::file_availability(&file.path);
                                self.flash = Some(format!("{}: {status}", file.name));
                            }
                            if ui.small_button("Open").clicked() { open_in_explorer(&file.path); }
                        });
                    }
                    if report.temporary_files.is_empty() { ui.label("No stale partial downloads or crash files matched the scan."); }
                });
                }
                ui.collapsing("Scan coverage", |ui| {
                    ui.label(format!("{} · {} files · {} unreadable · {} excluded roots · {:.1}s", report.scanned_drive,
                        report.total_scanned_files, report.skipped_entries, report.excluded_entries, report.duration_secs));
                    if let Some(fast) = report.fast_scan {
                        ui.label(if fast { "Fast scan · skips OS internals and .git" } else { "Full scan · Recycle Bin and redirected paths are excluded" });
                    }
                    if let Some(at) = report.scanned_at { ui.label(format!("Finished {}", at.format("%Y-%m-%d %H:%M"))); }
                    if storage::normalized(Path::new(&report.scanned_drive)) == storage::normalized(&drive.root) {
                        let gap = i128::from(drive.used_bytes) - i128::from(report.total_scanned_bytes);
                        ui.label(format!("Windows used {} · observed logical size {} · difference {}{}",
                            format_bytes(drive.used_bytes), format_bytes(report.total_scanned_bytes),
                            if gap < 0 { "-" } else { "" }, format_bytes(gap.unsigned_abs() as u64)));
                        ui.label("System metadata, skipped locations, Recycle Bin, compression, cloud placeholders and hard links can affect this difference.");
                        if let Some((size, _)) = self.recycle {
                            ui.label(format!("Recycle Bin observed separately: {}", format_bytes(size)));
                        }
                    }
                });

            } else if self.action != GoalAction::Duplicates {
                if offer_scan {
                    if super::scan_prompt(ui, "Scan to find cleanup and move candidates.", scan_label, !busy) {
                        scan_requested = Some(ScanRequest::Audit);
                    }
                }
            }

            if self.action == GoalAction::Duplicates {
                if self.render_duplicates(ui, drive, groups, busy) {
                    scan_requested = Some(ScanRequest::Duplicates);
                }
            }
            ui.collapsing("Planned moves and duplicate reviews", |ui| {
                let move_bytes = self.planned_moves.iter().filter_map(|(_, size)| *size).fold(0u64, u64::saturating_add);
                let duplicate_bytes = self.planned_duplicates.iter().filter_map(|(_, size)| *size).fold(0u64, u64::saturating_add);
                let cache_bytes = self.selections.iter().filter_map(|path| self.estimates.get(path).copied().flatten())
                    .fold(0u64, u64::saturating_add);
                ui.label(format!("Measured move allocation: {} · selected cache allocation: {}",
                    format_bytes(move_bytes), format_bytes(cache_bytes)));
                ui.label(format!("Measured duplicate allocation: {} · remains on disk until removed from Recycle Bin",
                    format_bytes(duplicate_bytes)));
                ui.label(format!("Target shortfall after verified moves alone: {}",
                    format_bytes(goal.saturating_sub(gained).saturating_sub(move_bytes))));
                let mut remove = None;
                for (item, allocation) in self.planned_moves.iter().chain(&self.planned_duplicates) {
                    ui.push_id(item.path(), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(item.path().display().to_string());
                            if let Some(bytes) = allocation { ui.label(format_bytes(*bytes)); }
                            else { ui.label("Allocation unavailable"); }
                            if ui.add_enabled(!busy, egui::Button::new("Review")).clicked() { self.review = Some(item.clone()); }
                            if ui.small_button("Remove").clicked() { remove = Some(item.path().to_path_buf()); }
                        });
                    });
                }
                if let Some(path) = remove {
                    self.planned_moves.retain(|(item, _)| item.path() != path);
                    self.planned_duplicates.retain(|(item, _)| item.path() != path);
                }
            });
        });
        self.render_review(ui, busy, tx, started);
        scan_requested
    }

    fn render_duplicates(
        &mut self,
        ui: &mut egui::Ui,
        drive: &DriveInfo,
        groups: &[DuplicateGroup],
        busy: bool,
    ) -> bool {
        let groups: Vec<_> = groups
            .iter()
            .filter(|group| {
                group
                    .files
                    .iter()
                    .any(|file| storage::drive_letter(&file.path).as_deref() == Some(&drive.letter))
            })
            .collect();
        if groups.is_empty() {
            return super::scan_prompt(
                ui,
                "Find matching file contents on this drive.",
                "Scan for duplicates",
                !busy,
            );
        }
        self.duplicate_group = self.duplicate_group.min(groups.len() - 1);
        if ui
            .add(
                egui::DragValue::new(&mut self.duplicate_group)
                    .range(0..=groups.len() - 1)
                    .prefix("Group index "),
            )
            .changed()
        {
            self.keeper = None;
        }
        let group = groups[self.duplicate_group];
        let keeper = self
            .keeper
            .as_ref()
            .filter(|path| group.files.iter().any(|file| &file.path == *path))
            .cloned()
            .unwrap_or_else(|| group.files[0].path.clone());
        egui::ComboBox::from_id_salt("keep_duplicate")
            .selected_text(keeper.display().to_string())
            .show_ui(ui, |ui| {
                for file in &group.files {
                    if ui
                        .selectable_label(file.path == keeper, file.path.display().to_string())
                        .clicked()
                    {
                        self.keeper = Some(file.path.clone());
                    }
                }
            });
        for file in group.files.iter().filter(|file| file.path != keeper) {
            ui.group(|ui| {
                ui.columns(2, |columns| {
                    let keep = group.files.iter().find(|item| item.path == keeper).unwrap();
                    for (column, (label, file)) in
                        columns.iter_mut().zip([("Keep", keep), ("Review", file)])
                    {
                        column.strong(label);
                        column.label(file.path.display().to_string());
                        column.label(format!(
                            "{} · {}",
                            format_bytes(group.size_bytes),
                            file.modified
                                .map(|at| at.format("%Y-%m-%d").to_string())
                                .unwrap_or_default()
                        ));
                        if column.small_button("Open").clicked() {
                            open_in_explorer(&file.path);
                        }
                        if is_text(&file.path) && column.small_button("Preview text").clicked() {
                            self.preview = Some((
                                file.path.clone(),
                                storage::text_preview(&file.path)
                                    .unwrap_or_else(|err| err.to_string()),
                            ));
                        }
                    }
                });
                if ui
                    .add_enabled(
                        !busy
                            && crate::safety::classify_path_safety(&file.path)
                                .protected_reason()
                                .is_none(),
                        egui::Button::new("Add duplicate to plan"),
                    )
                    .clicked()
                {
                    if self
                        .planned_duplicates
                        .iter()
                        .any(|(item, _)| item.path() == keeper)
                    {
                        self.flash = Some("Remove the kept copy from the plan first.".into());
                    } else {
                        self.planned_moves
                            .retain(|(item, _)| item.path() != file.path);
                        self.planned_duplicates
                            .retain(|(item, _)| item.path() != file.path);
                        self.planned_duplicates.push((
                            Request::Duplicate {
                                keep: keeper.clone(),
                                remove: file.path.clone(),
                                hash: group.hash.clone(),
                            },
                            storage::allocated(&file.path),
                        ));
                    }
                }
            });
        }
        if let Some((path, preview)) = &self.preview {
            let mut open = true;
            egui::Window::new("Text preview")
                .open(&mut open)
                .show(ui.ctx(), |ui| {
                    ui.label(path.display().to_string());
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            ui.monospace(preview);
                        });
                });
            if !open {
                self.preview = None;
            }
        }
        false
    }

    fn render_preferences(&mut self, ui: &mut egui::Ui, drives: &[DriveInfo], report: Option<&ScanReport>) {
        ui.heading("Background monitoring");
        let old = self.preferences.monitor.clone();
        let mut m = old.clone();
        ui.checkbox(&mut m.enabled, "Enable tray monitor");
        ui.weak("Checks RAM every minute and free disk space every 15 minutes.");
        ui.horizontal_wrapped(|ui| {
            if m.enabled {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
                if crate::tray::icon_registered() {
                    ui.label("Tray icon registered. Check the hidden-icons arrow (^) near the clock.");
                } else {
                    ui.label("Windows has not confirmed the tray icon yet.");
                }
                if ui.button("Retry tray icon").clicked() {
                    self.flash = crate::tray::repair_icon()
                        .err()
                        .map(|err| format!("Could not retry the tray icon: {err}"));
                }
            } else {
                ui.weak("Turn on the tray monitor to show the icon.");
            }
        });
        ui.add_enabled_ui(m.enabled, |ui| {
            ui.checkbox(&mut m.autostart, "Start in the tray when I sign in");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut m.daily, "Daily summary");
                if m.daily {
                    ui.label("Local time");
                    ui.add(egui::DragValue::new(&mut m.hour).range(0..=23).suffix(" h"));
                    ui.add(egui::DragValue::new(&mut m.minute).range(0..=59).suffix(" min"));
                }
            });
            ui.checkbox(&mut m.ram_alert, "Warn when RAM stays at or above 90% for 5 minutes");
            ui.checkbox(&mut m.disk_alert, "Warn when free space falls below the disk threshold");
            ui.checkbox(&mut m.bloat_alert, "Alert on sudden folder Bloat Spikes");
            ui.checkbox(&mut m.hardware_alert, "Drive warnings and heat alerts (every 5 min)");
            ui.horizontal_wrapped(|ui| {
                ui.label("Monitored drive");
                egui::ComboBox::from_id_salt("monitor_drive")
                    .selected_text(format!("{}:", m.drive))
                    .show_ui(ui, |ui| {
                        for drive in drives {
                            ui.selectable_value(&mut m.drive, drive.letter.clone(), format!("{}: {}", drive.letter, drive.label));
                        }
                    });
            });
        });
        if old != m {
            self.update_preferences(|p| p.monitor = m.clone());
            if self.preferences.monitor == m {
                if let Err(err) = crate::tray::apply(&m) {
                    self.update_preferences(|p| p.monitor = old.clone());
                    let rollback = crate::tray::apply(&self.preferences.monitor);
                    self.flash = Some(match rollback {
                        Ok(()) => format!("Could not apply tray settings: {err}"),
                        Err(other) => format!("Could not apply tray settings: {err}. Recovery failed: {other}"),
                    });
                }
            }
        }
        ui.separator();
        ui.heading("Windows Explorer integration");
        let was_registered = *self
            .explorer_menu_cached
            .get_or_insert_with(crate::shell_integration::is_registered);
        let mut explorer_enabled = was_registered;
        if ui
            .checkbox(
                &mut explorer_enabled,
                "Add 'Scan with DiskManagement' to folder right-click menu",
            )
            .changed()
        {
            let apply_res = if explorer_enabled {
                std::env::current_exe().and_then(|exe| crate::shell_integration::register(&exe))
            } else {
                crate::shell_integration::unregister()
            };
            match apply_res {
                Ok(()) => {
                    let synced = crate::shell_integration::is_registered();
                    self.explorer_menu_cached = Some(synced);
                    self.update_preferences(|p| p.explorer_context_menu = synced);
                    self.flash = Some(if synced {
                        "Explorer context menu registered (current user).".into()
                    } else {
                        "Explorer context menu removed.".into()
                    });
                }
                Err(err) => {
                    let rollback = if was_registered {
                        std::env::current_exe()
                            .and_then(|exe| crate::shell_integration::register(&exe))
                    } else {
                        crate::shell_integration::unregister()
                    };
                    self.explorer_menu_cached = Some(crate::shell_integration::is_registered());
                    self.flash = Some(match rollback {
                        Ok(()) => format!("Could not update Explorer context menu: {err}"),
                        Err(other) => format!(
                            "Could not update Explorer context menu: {err}. Rollback failed: {other}"
                        ),
                    });
                }
            }
        }
        ui.weak("Registers HKCU shell verbs only — no administrator elevation required.");

        ui.separator();
        ui.heading("Daily cleanup");
        let old_auto = self.preferences.auto_clean.clone();
        let mut auto = old_auto.clone();
        ui.checkbox(&mut auto.enabled, "Enable daily cleanup");
        ui.colored_label(super::theme::status_warn(), "Permanently deletes eligible files from checked locations.");
        if auto.enabled {
            ui.checkbox(&mut auto.permanent_cleanup_confirmed, "I understand these files cannot be restored from the Recycle Bin");
        } else {
            auto.permanent_cleanup_confirmed = false;
        }
        ui.weak("Runs at the selected local time while the tray monitor is running. If the PC is asleep, it runs after wake when the monitor resumes.");
        if !self.preferences.monitor.enabled {
            ui.weak("Turn on Enable tray monitor above to run daily cleanup.");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Run at");
            ui.add(egui::DragValue::new(&mut auto.hour).range(0..=23).suffix(" h"));
            ui.add(egui::DragValue::new(&mut auto.minute).range(0..=59).suffix(" min"));
            ui.add(
                egui::DragValue::new(&mut auto.max_cache_age_days)
                    .range(1..=365)
                    .prefix("Min cache age ")
                    .suffix(" days"),
            );
        });
        let targets = junk::daily_cleanup_targets();
        self.render_cleanup_sizes(ui, &targets, &auto.target_allowlist);
        for (name, path) in targets {
            let same_path = |item: &PathBuf| storage::normalized(item) == storage::normalized(&path);
            let mut selected = auto.target_allowlist.iter().any(same_path);
            let changed = ui.horizontal_wrapped(|ui| {
                let response = ui.checkbox(&mut selected, name).on_hover_text(path.display().to_string());
                ui.strong(cleanup_size_label(self.cleanup_sizes.get(&storage::normalized(&path)).copied()));
                response.changed()
            }).inner;
            if changed {
                if selected {
                    auto.target_allowlist.push(path);
                } else {
                    auto.target_allowlist.retain(|item| !same_path(item));
                }
            }
        }
        ui.strong("Project build caches");
        ui.weak(format!("Scan a drive to find Rust and Next.js caches. Cleanup requires over {} days without changes.", auto.max_cache_age_days.max(7)));
        if let Some(report) = report {
            for item in report.junk_items.iter().filter(|item| item.category == crate::scanner::build_cache::CATEGORY) {
                let mut checked = auto.target_allowlist.contains(&item.path);
                ui.push_id(&item.path, |ui| {
                    if ui.checkbox(&mut checked, format!("{} - {} at scan", item.name, format_bytes(item.size_bytes))).changed() {
                        if checked { auto.target_allowlist.push(item.path.clone()); }
                        else { auto.target_allowlist.retain(|path| path != &item.path); }
                    }
                    ui.weak(item.path.display().to_string());
                });
            }
        }
        if auto.target_allowlist.is_empty() {
            ui.weak("Check at least one location to schedule cleanup.");
        }
        let last_run = crate::tray::last_cleanup_epoch().unwrap_or(auto.last_run_epoch);
        if last_run > 0
            && let Some(at) = chrono::DateTime::from_timestamp(last_run, 0)
        {
            let local_at = at.with_timezone(&chrono::Local);
            ui.weak(format!("Last run {}", local_at.format("%Y-%m-%d %H:%M")));
        }
        ui.collapsing("Bloat spike thresholds", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::DragValue::new(&mut auto.bloat_spike_gib).range(1..=1024).suffix(" GiB minimum"));
                ui.add(egui::DragValue::new(&mut auto.bloat_spike_pct).range(5..=255).suffix("% minimum growth"));
            });
        });
        if old_auto != auto {
            self.update_preferences(|p| p.auto_clean = auto.clone());
        }
        ui.collapsing("Manage selected paths", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.text_edit_singleline(&mut self.watchdog_allowlist_input)
                    .on_hover_text("Optional custom safe cache folder");
                if ui.button("Add cache folder").clicked() {
                    match checked_folder(&self.watchdog_allowlist_input) {
                        Some(path) if crate::actions::is_watchdog_eligible_dir(&path) => {
                            self.update_preferences(|settings| {
                                if !settings.auto_clean.target_allowlist.contains(&path) {
                                    settings.auto_clean.target_allowlist.push(path.clone());
                                }
                            });
                            self.watchdog_allowlist_input.clear();
                        }
                        Some(_) => {
                            self.flash = Some(
                                "Folder is not an eligible safe cache (Dev Bloat, AI models, OS, and user folders are blocked)."
                                    .into(),
                            );
                        }
                        None => self.flash = Some("Enter an existing absolute local folder".into()),
                    }
                }
            });
            for path in self.preferences.auto_clean.target_allowlist.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(path.display().to_string());
                    ui.strong(cleanup_size_label(self.cleanup_sizes.get(&storage::normalized(&path)).copied()));
                    if ui.small_button("Remove").clicked() {
                        self.update_preferences(|settings| {
                            settings.auto_clean.target_allowlist.retain(|item| item != &path);
                        });
                    }
                });
            }
        });

        ui.separator();
        let mut threshold = self.preferences.low_gib;
        if ui
            .add(
                egui::DragValue::new(&mut threshold)
                    .range(0..=65_536)
                    .prefix("Low disk threshold ")
                    .suffix(" GiB"),
            )
            .changed()
        {
            self.update_preferences(|settings| settings.low_gib = threshold);
        }
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.protected_path);
            if ui.button("Protect folder").clicked() {
                match checked_folder(&self.protected_path) {
                    Some(path) => self.update_preferences(|settings| {
                        if !settings.protected.contains(&path) {
                            settings.protected.push(path.clone());
                        }
                    }),
                    None => self.flash = Some("Enter an existing absolute local folder".into()),
                }
            }
        });
        for path in self.preferences.protected.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(path.display().to_string());
                if ui.small_button("Remove protection").clicked() {
                    self.update_preferences(|settings| {
                        settings.protected.retain(|item| item != &path)
                    });
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.watch_path);
            ui.add(
                egui::DragValue::new(&mut self.watch_gib)
                    .range(1..=65_536)
                    .suffix(" GiB/week"),
            );
            if ui.button("Watch folder").clicked() {
                match checked_folder(&self.watch_path) {
                    Some(path) => {
                        let weekly_gib = self.watch_gib;
                        self.update_preferences(|settings| {
                            settings.watch.retain(|watch| watch.folder != path);
                            settings.watch.push(storage::Watch {
                                folder: path.clone(),
                                weekly_gib,
                            });
                        });
                    }
                    None => self.flash = Some("Enter an existing absolute local folder".into()),
                }
            }
        });
        for watch in self.preferences.watch.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} · {} GiB/week",
                    watch.folder.display(),
                    watch.weekly_gib
                ));
                if ui.small_button("Remove watch").clicked() {
                    self.update_preferences(|settings| {
                        settings.watch.retain(|item| item.folder != watch.folder)
                    });
                }
            });
        }
    }

    fn render_cleanup_sizes(
        &mut self,
        ui: &mut egui::Ui,
        targets: &[(&str, PathBuf)],
        selected: &[PathBuf],
    ) {
        if let Some(rx) = &self.cleanup_size_rx {
            loop {
                match rx.try_recv() {
                    Ok((path, size)) => { self.cleanup_sizes.insert(path, size); }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.cleanup_size_rx = None;
                        self.cleanup_sizes_checked = Some(chrono::Local::now());
                        break;
                    }
                }
            }
        }
        let refreshing = self.cleanup_size_rx.is_some();
        let refresh = ui.horizontal_wrapped(|ui| {
            ui.strong("Current size");
            let refresh = ui.add_enabled(!refreshing, egui::Button::new("Refresh sizes")).clicked();
            if refreshing {
                ui.spinner();
            } else if let Some(checked) = self.cleanup_sizes_checked {
                ui.weak(format!("Checked {}", checked.format("%H:%M")));
            }
            refresh
        }).inner;
        let mut seen = HashSet::new();
        let paths: Vec<_> = targets.iter().map(|(_, path)| path).chain(selected)
            .filter_map(|path| {
                let key = storage::normalized(path);
                (seen.insert(key.clone()) && (refresh || !self.cleanup_sizes.contains_key(&key)))
                    .then(|| (key, path.clone()))
            })
            .collect();
        if !refreshing && !paths.is_empty() {
            if refresh {
                self.cleanup_sizes.clear();
            }
            let (tx, rx) = mpsc::channel();
            self.cleanup_size_rx = Some(rx);
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                for (key, path) in paths {
                    if tx.send((key, junk::measure_cleanup_location(&path))).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
                drop(tx);
                ctx.request_repaint();
            });
        }
        if !selected.is_empty() {
            let total = selected_cleanup_size(selected, &self.cleanup_sizes);
            ui.strong(format!("Checked locations · {}", cleanup_size_label(total)));
        }
        ui.weak("Logical file sizes. Daily cleanup only removes eligible old files.");
    }

    fn render_review(
        &mut self,
        ui: &egui::Ui,
        busy: bool,
        tx: &Sender<ScanMessage>,
        started: &mut Option<String>,
    ) {
        let Some(request) = self.review.clone() else {
            return;
        };
        let dialog =
            egui::Modal::new(egui::Id::unique("storage_action_review")).show(ui.ctx(), |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(260.0, 520.0));
                match &request {
                    Request::Move { source, target, .. } => {
                        ui.heading("Review verified move");
                        ui.label(format!("From {}", source.display()));
                        ui.label(format!("To {}", target.display()));
                        ui.label("The source is removed after SHA-256 verification succeeds.");
                    }
                    Request::Duplicate { keep, remove, .. } => {
                        ui.heading("Review duplicate recycle");
                        ui.label(format!("Keep {}", keep.display()));
                        ui.label(format!("Recycle {}", remove.display()));
                        ui.label(
                            "Both copies are checked against the saved SHA-256 before recycling.",
                        );
                    }
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Confirm"))
                        .clicked()
                    {
                        *started = Some("Checking file and destination…".into());
                        start_operation(request, tx.clone(), ui.ctx().clone());
                        self.review = None;
                    }
                    ui.button("Cancel").clicked()
                })
                .inner
            });
        if dialog.inner || dialog.should_close() {
            self.review = None;
        }
    }
}

fn cleanup_size_label(size: Option<CleanupSize>) -> String {
    match size {
        Some(CleanupSize::Measured { bytes, partial: false }) => format_bytes(bytes),
        Some(CleanupSize::Measured { bytes: 0, partial: true } | CleanupSize::Unavailable) => {
            "Size unavailable".into()
        }
        Some(CleanupSize::Measured { bytes, partial: true }) => format!("≥ {} · partial", format_bytes(bytes)),
        Some(CleanupSize::Missing) => "Not present".into(),
        None => "Measuring…".into(),
    }
}

fn selected_cleanup_size(
    selected: &[PathBuf],
    sizes: &HashMap<String, CleanupSize>,
) -> Option<CleanupSize> {
    let selected_keys: HashSet<_> = selected.iter().map(|path| storage::normalized(path)).collect();
    let mut counted = HashSet::new();
    let mut bytes = 0u64;
    let mut partial = false;
    let mut measuring = false;
    for path in selected {
        let key = storage::normalized(path);
        if path.ancestors().skip(1).any(|parent| selected_keys.contains(&storage::normalized(parent)))
            || !counted.insert(key.clone())
        {
            continue;
        }
        match sizes.get(&key) {
            Some(CleanupSize::Measured { bytes: size, partial: incomplete }) => {
                bytes = bytes.saturating_add(*size);
                partial |= incomplete;
            }
            Some(CleanupSize::Missing) => {}
            Some(CleanupSize::Unavailable) => partial = true,
            None => measuring = true,
        }
    }
    if bytes == 0 && measuring {
        None
    } else {
        Some(CleanupSize::Measured { bytes, partial: partial || measuring })
    }
}

fn checked_folder(input: &str) -> Option<PathBuf> {
    let path = Path::new(input.trim());
    if !path.is_absolute() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    (path.is_dir() && storage::drive_letter(&path).is_some()).then_some(path)
}

#[cfg(test)]
mod cleanup_size_tests {
    use super::*;

    #[test]
    fn selected_sizes_count_nested_paths_once_and_report_missing_data() {
        let cache = PathBuf::from(r"C:\Temp");
        let nested = cache.join("Nested");
        let other = PathBuf::from(r"C:\Shaders");
        let mut sizes = HashMap::from([
            (storage::normalized(&cache), CleanupSize::Measured { bytes: 200, partial: false }),
            (storage::normalized(&nested), CleanupSize::Measured { bytes: 100, partial: false }),
        ]);
        let selected = [cache, nested, other.clone()];
        assert_eq!(selected_cleanup_size(&selected, &sizes),
            Some(CleanupSize::Measured { bytes: 200, partial: true }));
        sizes.insert(storage::normalized(&other), CleanupSize::Missing);
        assert_eq!(selected_cleanup_size(&selected, &sizes),
            Some(CleanupSize::Measured { bytes: 200, partial: false }));
    }
}

fn is_text(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "txt" | "log" | "csv" | "json" | "md" | "ini"
            )
        })
}

fn start_operation(request: Request, tx: Sender<ScanMessage>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let (path, target, action) = match &request {
            Request::Move { source, target, .. } => (source, Some(target.clone()), "Move file"),
            Request::Duplicate { remove, .. } => (remove, None, "Recycle verified duplicate"),
        };
        let drive = storage::drive_letter(path);
        let before = drive.as_deref().and_then(storage::free);
        let mut entry = ActionRecord {
            at: chrono::Local::now(),
            action: action.into(),
            path: path.clone(),
            destination: target,
            verified_digest: None,
            result: "In progress".into(),
            before,
            after: None,
        };
        let logical = std::fs::metadata(path).map_or(0, |meta| meta.len());
        let operation = storage::record(&entry).and_then(|()| match &request {
            Request::Move {
                source,
                target,
                digest,
            } => {
                let mut last = std::time::Instant::now();
                storage::move_verified(
                    source,
                    target,
                    digest.as_deref(),
                    |phase, done, total| {
                        if done == 0 || last.elapsed().as_millis() >= 150 {
                            let status = format!(
                                "{phase} · {} / {}",
                                format_bytes(done),
                                format_bytes(total)
                            );
                            let _ = tx.send(ScanMessage::StorageProgress(status));
                            ctx.request_repaint();
                            last = std::time::Instant::now();
                        }
                    },
                    |digest| {
                        entry.verified_digest = Some(digest);
                        storage::record(&entry)
                    },
                )
            }
            Request::Duplicate { keep, remove, hash } => {
                storage::recycle_duplicate(keep, remove, hash)
            }
        });
        let ok = operation.is_ok();
        entry.result = match operation {
            Ok(()) if entry.destination.is_some() => "Verified move completed".into(),
            Ok(()) => "Moved to Recycle Bin".into(),
            Err(err) => err.to_string(),
        };
        entry.after = drive.as_deref().and_then(storage::free);
        let mut message = entry.result.clone();
        if let (Some(before), Some(after)) = (entry.before, entry.after) {
            message.push_str(&format!(
                " · free {} → {}",
                format_bytes(before),
                format_bytes(after)
            ));
        }
        if let Err(err) = storage::record(&entry) {
            message.push_str(&format!(" · History error: {err}"));
        }
        let _ = tx.send(ScanMessage::ActionFinished {
            message,
            freed_bytes: if ok { logical } else { 0 },
            updated_drives: crate::scanner::drives::list_drives(),
            removed_file: ok.then_some(path.clone()),
            removed_folder: None,
            updated_junk: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}
