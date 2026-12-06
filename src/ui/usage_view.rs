#[path = "treemap.rs"]
mod treemap;

use crate::{actions::open_in_explorer, models::format_bytes, scanner::growth};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

type Dataset = (bool, chrono::NaiveDate, growth::Capture);
type ResultData = Result<Option<(Arc<Dataset>, Usage)>, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageAction {
    None,
    RescanCurrent,
    ScanFolder(PathBuf),
    ResetToDrive,
    Preview(PathBuf, u64, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowAction {
    None,
    Drill,
    Recycle,
    Scan,
    Preview,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ViewMode {
    #[default]
    List,
    Treemap,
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
    mode: ViewMode,
    data: Option<Arc<Dataset>>,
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
    recycle_status: Option<(String, bool)>,
}

struct Usage {
    rows: Vec<(PathBuf, u64, bool)>,
    kinds: Vec<(String, u64)>,
    bytes: u64,
    files: usize,
    matches: usize,
}

impl UsageView {
    fn request_recycle(&mut self, path: &Path, folder: bool) {
        if self.pending_recycle.is_some() || self.recycle_pending.is_some() {
            return;
        }
        let safety = crate::safety::classify_path_safety(path);
        if let Some(reason) = safety.protected_reason() {
            self.recycle_status = Some((format!("Protected: {reason}"), false));
        } else if crate::storage::user_protected(path, folder) {
            self.recycle_status = Some(("This folder contains a protected path.".into(), false));
        } else {
            self.recycle_acknowledged = false;
            self.pending_recycle = Some((path.to_owned(), folder));
        }
    }

    pub fn invalidate(&mut self) {
        self.scope = None;
    }

    pub fn navigate_to(&mut self, dir: PathBuf) {
        if dir != self.folder {
            if self.history.last() != Some(&self.folder) {
                self.history.push(self.folder.clone());
            }
            self.forward.clear();
            self.folder = dir;
            self.search.clear();
            self.input.clear();
            self.focused_row = None;
            self.pending_recycle = None;
            self.result = None;
        }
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
        self.result = Some(Usage {
            rows,
            kinds,
            bytes,
            files,
            matches,
        });
    }

    pub fn is_busy(&self) -> bool {
        self.pending.is_some() || self.recycle_pending.is_some()
    }

    pub fn prune_deleted_path(&mut self, removed_path: &Path) {
        if let Some(ref mut dataset) = self.data {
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
        is_folder_scoped: bool,
    ) -> UsageAction {
        let scope = (root.to_owned(), fast);
        if self.scope.as_ref() != Some(&scope) {
            let mode = self.mode;
            *self = Self {
                scope: Some(scope),
                folder: root.to_owned(),
                mode,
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
                    self.recycle_status = Some((message, ok));
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.recycle_pending = None;
                    self.recycle_status = Some(("Recycle worker stopped.".into(), false));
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
            return UsageAction::None;
        }
        self.pending_started = None;
        if let Some(err) = &self.error {
            ui.label(format!("Could not read disk usage: {err}"));
            if super::theme::toolbar_btn(ui, "Retry", super::theme::BtnStyle::Secondary, true).clicked() {
                self.request(ui);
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
        let mut action = UsageAction::None;
        let mut refresh = false;
        let mut next_folder: Option<PathBuf> = None;
        let mut nav_from_history = false;
        ui.horizontal_wrapped(|ui| {
            if super::theme::toolbar_btn(
                ui,
                "<- Back",
                super::theme::BtnStyle::Secondary,
                !self.history.is_empty(),
            )
            .on_hover_text("Return to the previous folder you browsed")
            .clicked()
                && let Some(prev) = self.history.pop()
            {
                self.forward.push(self.folder.clone());
                next_folder = Some(prev);
                nav_from_history = true;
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
                self.folder != root,
            )
            .clicked()
            {
                next_folder = Some(root.to_owned());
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
        ui.horizontal_wrapped(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.input)
                    .desired_width(ui.available_width().min(220.))
                    .hint_text("Find files"),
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
            let prev_mode = self.mode;
            view_mode_toggle(ui, &mut self.mode);
            if self.mode != prev_mode {
                self.focused_row = None;
                self.pending_recycle = None;
            }
        });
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
                self.recycle_status = None;
                crate::actions::spawn_recycle_path(target_path, is_folder, tx, ui.ctx().clone());
            }
        } else if let Some((ref path, _)) = self.recycle_pending {
            ui.label(
                egui::RichText::new(format!("Moving {} to Recycle Bin...", path.display()))
                    .size(11.5)
                    .color(super::theme::text_muted()),
            );
            ui.add_space(4.0);
        } else if let Some((ref msg, ok)) = self.recycle_status.clone() {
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
                    self.recycle_status = None;
                }
            });
            ui.add_space(4.0);
        }

        let row_count = usage.rows.len();
        self.focused_row = clamp_focus_index(self.focused_row, row_count);
        let spotlight_active = super::theme::is_spotlight_active();
        let delete_prompt_active = self.pending_recycle.is_some() || self.recycle_pending.is_some() || spotlight_active;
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
                    && let Some((path, _, is_folder)) = usage.rows.get(idx)
                    && *is_folder
                {
                    next_folder = Some(path.clone());
                }
            } else if back {
                if self.folder != root {
                    next_folder = self.folder.parent().map(Path::to_owned);
                }
            } else if del
                && enabled
                && let Some(idx) = self.focused_row
                && let Some((path, _, is_folder)) = usage.rows.get(idx)
            {
                recycle_request = Some((path.clone(), *is_folder));
            }
        }
        let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.1);

        let mut next_hovered: Option<(String, u64, PathBuf, bool)> = None;
        match self.mode {
            ViewMode::List => {
                egui::ScrollArea::vertical()
                    .id_salt("usage_rows")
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
                        let name_w = (row_w - size_w - act_w - spacing * 2.0).max(120.0);

                        for (row_idx, (path, bytes, folder)) in usage.rows.iter().enumerate() {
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

                                let (row_resp, row_hovered) = super::theme::animated_focus_row(
                                    ui,
                                    row_id,
                                    base_fill,
                                    force_hover,
                                    |ui, t| {
                                        if wide_row {
                                            ui.horizontal_top(|ui| {
                                                ui.allocate_ui_with_layout(
                                                    egui::vec2(name_w, 28.0),
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        ui.set_min_width(name_w);
                                                        ui.set_max_width(name_w);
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
                                                        match file_actions(ui, path, *folder, enabled, true) {
                                                            RowAction::Drill => next_folder = Some(path.clone()),
                                                            RowAction::Scan => {
                                                                action = UsageAction::ScanFolder(path.clone());
                                                            }
                                                            RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                                            RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                                            RowAction::None => {}
                                                        }
                                                    },
                                                );
                                            });
                                        } else {
                                            ui.vertical(|ui| {
                                                ui.set_max_width(row_w);
                                                let active_focus = focus_on && t > 0.35;
                                                if *folder {
                                                    if clickable_folder(ui, &relative, path, active_focus) {
                                                        next_folder = Some(path.clone());
                                                    }
                                                } else if clickable_file(ui, &relative, path, active_focus) {
                                                    action = UsageAction::Preview(path.clone(), *bytes, false);
                                                }
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(format_bytes(*bytes));
                                                    match file_actions(ui, path, *folder, enabled, false) {
                                                        RowAction::Drill => next_folder = Some(path.clone()),
                                                        RowAction::Scan => {
                                                            action = UsageAction::ScanFolder(path.clone());
                                                        }
                                                        RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                                        RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                                        RowAction::None => {}
                                                    }
                                                });
                                                ui.add(egui::ProgressBar::new(share).desired_height(3.));
                                            });
                                        }
                                    },
                                );
                                let right_click = !delete_prompt_active
                                    && ui.rect_contains_pointer(row_resp.rect)
                                    && ui.input(|input| input.pointer.button_clicked(egui::PointerButton::Secondary));
                                let menu = egui::Popup::context_menu(&row_resp)
                                    .open_memory(right_click.then_some(egui::SetOpenCommand::Bool(true)))
                                    .show(|ui| usage_row_menu(ui, path, *folder, enabled));
                                if let Some(menu) = menu {
                                    match menu.inner {
                                        RowAction::Scan => action = UsageAction::ScanFolder(path.clone()),
                                        RowAction::Recycle => recycle_request = Some((path.clone(), *folder)),
                                        RowAction::Preview => action = UsageAction::Preview(path.clone(), *bytes, *folder),
                                        _ => {}
                                    }
                                }
                                if !spotlight_active && row_hovered {
                                    if !key_nav_used && (pointer_moved || self.focused_row.is_none()) {
                                        self.focused_row = Some(row_idx);
                                    }
                                    next_hovered = Some((relative, *bytes, path.clone(), *folder));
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
            }
            ViewMode::Treemap => {
                let tm = treemap::render(
                    ui,
                    &usage.rows,
                    usage.bytes,
                    &self.folder,
                    enabled,
                    self.demo_hover_row,
                );
                next_hovered = tm.hovered;
                match tm.action {
                    treemap::TreemapAction::Drill(path) => next_folder = Some(path),
                    treemap::TreemapAction::Scan(path) => action = UsageAction::ScanFolder(path),
                    treemap::TreemapAction::Recycle(path) => recycle_request = Some((path, true)),
                    treemap::TreemapAction::Preview(path, bytes, is_folder) => {
                        action = UsageAction::Preview(path, bytes, is_folder);
                    }
                    treemap::TreemapAction::None => {}
                }
                if usage.matches > usage.rows.len() {
                    ui.add_space(4.0);
                    ui.weak(format!(
                        "Showing top {} of {} entries by size. Search or filter to narrow treemap.",
                        usage.rows.len(),
                        usage.matches
                    ));
                }
            }
            ViewMode::ByType => {
                let stats = crate::scanner::pro_tools::aggregate_by_extension(
                    &data.2.files,
                    &self.folder,
                );
                egui::ScrollArea::vertical()
                    .id_salt("usage_by_type_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if stats.is_empty() {
                            ui.weak("No file extension statistics found in this folder.");
                        } else {
                            for stat in stats.iter().take(60) {
                                super::theme::card_frame().show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        if super::theme::row_btn(
                                            ui,
                                            &stat.ext,
                                            super::theme::BtnStyle::Secondary,
                                            true,
                                        )
                                        .on_hover_text("Click to filter List view by this extension")
                                        .clicked()
                                        {
                                            let filter_q = if stat.ext == "(no ext)" {
                                                String::new()
                                            } else {
                                                stat.ext.clone()
                                            };
                                            self.input = filter_q.clone();
                                            self.search = filter_q.to_ascii_lowercase();
                                            self.mode = ViewMode::List;
                                            refresh = true;
                                        }
                                        ui.label(
                                            egui::RichText::new(format_bytes(stat.bytes))
                                                .strong()
                                                .monospace()
                                                .color(super::theme::accent()),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} files · {:.1}%",
                                                stat.files, stat.share_pct
                                            ))
                                            .size(11.5)
                                            .color(super::theme::text_muted()),
                                        );
                                    });
                                    ui.add(
                                        egui::ProgressBar::new((stat.share_pct / 100.0).clamp(0.0, 1.0))
                                            .desired_height(4.0),
                                    );
                                });
                                ui.add_space(3.0);
                            }
                        }
                    });
            }
        }
        self.hovered_row = next_hovered;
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
            self.focused_row = None;
            self.pending_recycle = None;
            self.request(ui);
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

fn view_mode_toggle(ui: &mut egui::Ui, mode: &mut ViewMode) {
    let c = super::theme::colors();
    egui::Frame::new()
        .fill(c.surface)
        .stroke(egui::Stroke::new(1.0, c.border))
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::symmetric(3, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (target, label) in [
                    (ViewMode::List, "List"),
                    (ViewMode::Treemap, "Treemap"),
                    (ViewMode::ByType, "By Type"),
                ] {
                    let active = *mode == target;
                    let style = if active {
                        super::theme::BtnStyle::Accent
                    } else {
                        super::theme::BtnStyle::Ghost
                    };
                    if super::theme::styled_btn(ui, label, style, true, 22.0, 11.5, 11)
                        .on_hover_text(match target {
                            ViewMode::List => "Show folders and files as a sorted size list",
                            ViewMode::Treemap => "Show proportional squarified treemap tiles",
                            ViewMode::ByType => "Show total size and share grouped by file extension",
                        })
                        .clicked()
                    {
                        *mode = target;
                    }
                }
            });
        });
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
    fn right_click_on_folder_name_opens_the_row_actions() {
        let root = PathBuf::from(r"C:\DiskManagementTest");
        let folder = root.join("Right-click target");
        let mut view = UsageView::default();
        view.load_demo_data(
            root.clone(), root.clone(), vec![], vec![(folder, 100, true)], vec![], 100, 1,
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
            output
        };
        let locate = |output: &egui::FullOutput, text| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(label) if label.galley.text() == text => {
                    Some(label.pos + label.galley.size() / 2.0)
                }
                _ => None,
            })
        };
        let pos = locate(&frame(vec![]), "Right-click target").unwrap();
        let right = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), right(true)]);
        frame(vec![right(false)]);
        let menu = frame(vec![]);
        for label in ["Scan this folder", "Open in Explorer", "Delete folder…", "Copy path"] {
            assert!(locate(&menu, label).is_some(), "{label} missing from right-click menu");
        }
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
        assert_eq!(usage.kinds[0], ("log".into(), 20));
        let filtered = summarize(&data, root, "two", Some("log"));
        assert_eq!((filtered.bytes, filtered.files), (15, 1));
        assert!(!filtered.rows[0].2);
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

fn usage_row_menu(ui: &mut egui::Ui, path: &Path, folder: bool, enabled: bool) -> RowAction {
    if ui.button(if folder { "Focus / Inspect…" } else { "Preview / Play…" }).clicked() {
        ui.close();
        return RowAction::Preview;
    }
    if folder && ui.add_enabled(enabled, egui::Button::new("Scan this folder")).clicked() {
        ui.close();
        return RowAction::Scan;
    }
    if ui.button("Open in Explorer").clicked() {
        open_in_explorer(path);
        ui.close();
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
) -> RowAction {
    let mut act = RowAction::None;
    let draw_menu = |ui: &mut egui::Ui, act: &mut RowAction| {
        let menu = ui.menu_button("⋯", |ui| usage_row_menu(ui, path, folder, enabled));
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
                open_in_explorer(path);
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
                open_in_explorer(path);
            }
        }
        draw_menu(ui, &mut act);
    }
    act
}
