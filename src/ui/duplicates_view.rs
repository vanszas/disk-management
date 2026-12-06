use crate::actions::{
    open_in_explorer, spawn_batch_recycle, spawn_find_duplicates, spawn_recycle_path,
};
use crate::models::{format_bytes, DuplicateGroup, ScanMessage};
use crate::scanner::duplicates::user_library_roots;
use crate::ui::theme::{
    BtnStyle, animated_focus_row, card_frame, row_btn, row_even, row_odd, status_badge,
    status_dot, status_safe, status_warn, table_cell, table_header_frame, text_dim, text_muted,
    text_primary, toolbar_btn, truncate_middle,
};
use egui::{RichText, ScrollArea};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupScope {
    UserLibraries,
    UserProfile,
    FullDrive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupMode {
    ExactSha256,
    SimilarPhotos,
}

pub struct DuplicatesViewState {
    pub filter: String,
    pub min_size_mb: u64,
    pub scope: DupScope,
    pub mode: DupMode,
    pub scanning: bool,
    pub progress: f32,
    pub progress_text: String,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub selected: HashSet<PathBuf>,
    pub confirm_batch: bool,
    pub confirm_hardlink: bool,
    pub pending_recycle: Option<PathBuf>,
    pub pending_preview: Option<(PathBuf, u64, String)>,
    pub export_status: Option<String>,
    pub similar_busy: bool,
    pub similar_groups: Vec<crate::scanner::advanced::SimilarPhotoGroup>,
    pub selected_similar: HashSet<PathBuf>,
    pub confirm_similar_batch: bool,
    pub similar_rx: Option<Receiver<Result<Vec<crate::scanner::advanced::SimilarPhotoGroup>, String>>>,
}

impl Default for DuplicatesViewState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            min_size_mb: 5,
            scope: DupScope::UserLibraries,
            mode: DupMode::ExactSha256,
            scanning: false,
            progress: 0.0,
            progress_text: String::new(),
            cancel_flag: None,
            selected: HashSet::new(),
            confirm_batch: false,
            confirm_hardlink: false,
            pending_recycle: None,
            pending_preview: None,
            export_status: None,
            similar_busy: false,
            similar_groups: Vec::new(),
            selected_similar: HashSet::new(),
            confirm_similar_batch: false,
            similar_rx: None,
        }
    }
}

impl DuplicatesViewState {
    pub fn begin_scan(
        &mut self,
        roots: Vec<PathBuf>,
        action_tx: &Sender<ScanMessage>,
        ctx: &egui::Context,
    ) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = Some(Arc::clone(&cancel));
        self.scanning = true;
        self.progress = 0.02;
        self.selected.clear();
        self.confirm_batch = false;
        self.progress_text = "Starting duplicate scan...".to_string();
        spawn_find_duplicates(
            roots,
            self.min_size_mb,
            cancel,
            action_tx.clone(),
            ctx.clone(),
        );
    }
}

struct FlatDupRow {
    group_idx: usize,
    file_idx: usize,
    is_newest: bool,
    size_bytes: u64,
    wasted_bytes: u64,
    path: PathBuf,
    modified_str: String,
    protected_reason: Option<String>,
}

pub fn render_duplicates_view(
    ui: &mut egui::Ui,
    selected_drive: &str,
    groups: &mut Vec<DuplicateGroup>,
    state: &mut DuplicatesViewState,
    action_busy: bool,
    action_tx: &Sender<ScanMessage>,
    on_action_started: &mut Option<String>,
) {
    if let Some(ref rx) = state.similar_rx
        && let Ok(res) = rx.try_recv()
    {
        state.similar_rx = None;
        state.similar_busy = false;
        match res {
            Ok(g) => state.similar_groups = g,
            Err(e) => state.export_status = Some(e),
        }
    }

    let total_wasted: u64 = groups.iter().map(|g| g.wasted_bytes).sum();

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut state.mode, DupMode::ExactSha256, "Exact Duplicates (SHA-256)");
        ui.selectable_value(&mut state.mode, DupMode::SimilarPhotos, "Similar Photos (dHash)");
        if state.mode == DupMode::ExactSha256
            && toolbar_btn(ui, "Export CSV", BtnStyle::Secondary, !groups.is_empty()).clicked()
        {
            match crate::scanner::advanced::export_duplicates_csv(groups) {
                Ok(p) => state.export_status = Some(format!("Exported to {}", p.display())),
                Err(e) => state.export_status = Some(e),
            }
        }
    });
    if let Some(ref msg) = state.export_status {
        ui.label(RichText::new(msg).size(11.5).color(status_safe()));
    }
    ui.add_space(4.0);

    if state.mode == DupMode::SimilarPhotos {
        let sim_wasted: u64 = state.similar_groups.iter().map(|g| g.reclaimable_bytes).sum();
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                status_dot(ui, if sim_wasted > 0 { status_warn() } else { status_safe() });
                ui.label(
                    RichText::new(format!(
                        "Similar Photo Groups (dHash <= 6): {}  ·  Reclaimable: {}",
                        state.similar_groups.len(),
                        format_bytes(sim_wasted)
                    ))
                    .size(12.0)
                    .monospace()
                    .color(text_primary()),
                );
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut state.scope, DupScope::UserLibraries, "Libraries");
                ui.selectable_value(&mut state.scope, DupScope::UserProfile, "Profile");
                let scan_lbl = if state.similar_busy { "Hashing Photos..." } else { "Find Similar Photos" };
                if toolbar_btn(ui, scan_lbl, BtnStyle::Primary, !state.similar_busy).clicked() {
                    let roots = match state.scope {
                        DupScope::UserLibraries => {
                            let libs = user_library_roots();
                            if libs.is_empty() { vec![PathBuf::from(selected_drive)] } else { libs }
                        }
                        DupScope::UserProfile | DupScope::FullDrive => std::env::var_os("USERPROFILE")
                            .map(|p| vec![PathBuf::from(p)])
                            .unwrap_or_else(|| vec![PathBuf::from(selected_drive)]),
                    };
                    let (tx, rx) = mpsc::channel();
                    state.similar_rx = Some(rx);
                    state.similar_busy = true;
                    state.selected_similar.clear();
                    state.confirm_similar_batch = false;
                    let ctx_c = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let res = crate::scanner::advanced::scan_similar_photos(&roots, 6);
                        let _ = tx.send(res);
                        ctx_c.request_repaint();
                    });
                }
                if !state.similar_groups.is_empty()
                    && row_btn(ui, "Keep Best (Largest)", BtnStyle::Secondary, true).clicked()
                {
                    state.selected_similar.clear();
                    for g in &state.similar_groups {
                        for f in g.files.iter().skip(1) {
                            state.selected_similar.insert(f.path.clone());
                        }
                    }
                }
                if !state.selected_similar.is_empty() {
                    if !state.confirm_similar_batch {
                        if row_btn(ui, &format!("Recycle ({})", state.selected_similar.len()), BtnStyle::Danger, !action_busy).clicked() {
                            state.confirm_similar_batch = true;
                        }
                    } else {
                        if row_btn(ui, "Confirm Recycle", BtnStyle::Danger, !action_busy).clicked() {
                            let targets: Vec<PathBuf> = state.selected_similar.drain().collect();
                            for grp in state.similar_groups.iter_mut() {
                                grp.files.retain(|f| !targets.contains(&f.path));
                                grp.reclaimable_bytes = grp.files.iter().skip(1).map(|f| f.size_bytes).sum();
                            }
                            state.similar_groups.retain(|g| g.files.len() >= 2);
                            *on_action_started = Some(format!("Recycling {} similar photos...", targets.len()));
                            spawn_batch_recycle(targets, action_tx.clone(), ui.ctx().clone());
                            state.confirm_similar_batch = false;
                        }
                        if row_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                            state.confirm_similar_batch = false;
                        }
                    }
                }
            });
        });
        ui.add_space(6.0);
        ScrollArea::vertical().id_salt("similar_photos_scroll").show(ui, |ui| {
            if state.similar_groups.is_empty() {
                ui.weak("Click 'Find Similar Photos' to detect visually similar burst shots or screenshots via perceptual dHash.");
            }
            for (gi, g) in state.similar_groups.iter().enumerate() {
                card_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new(format!("Group #{} · {} similar images · Save {}", gi + 1, g.files.len(), format_bytes(g.reclaimable_bytes)))
                            .size(12.0)
                            .strong()
                            .color(status_safe()),
                    );
                    for (fi, f) in g.files.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            let mut chk = state.selected_similar.contains(&f.path);
                            if ui.checkbox(&mut chk, "").changed() {
                                if chk { state.selected_similar.insert(f.path.clone()); }
                                else { state.selected_similar.remove(&f.path); }
                            }
                            if fi == 0 {
                                status_badge(ui, "BEST", status_safe());
                            }
                            ui.label(RichText::new(format_bytes(f.size_bytes)).monospace().size(11.5).color(text_primary()));
                            ui.label(RichText::new(f.path.display().to_string()).monospace().size(11.0).color(text_muted()));
                            if row_btn(ui, "Preview", BtnStyle::Accent, true).clicked() {
                                state.pending_preview = Some((f.path.clone(), f.size_bytes, "Photo".to_owned()));
                            }
                        });
                    }
                });
                ui.add_space(4.0);
            }
        });
        return;
    }

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, if total_wasted > 0 { status_warn() } else { status_safe() });
            ui.label(
                RichText::new(format!(
                    "Duplicate Groups: {}  ·  Reclaimable Waste: {}",
                    groups.len(),
                    format_bytes(total_wasted)
                ))
                .size(12.0)
                .monospace()
                .color(text_primary()),
            );
        });
        if state.scanning {
            ui.add_space(6.0);
            let pct = (state.progress * 100.0).round().clamp(0.0, 100.0) as u8;
            crate::ui::theme::loading_bar(
                ui,
                pct,
                "Scanning Duplicates",
                Some(&state.progress_text),
            );
        }
    });

    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Filter duplicate filename or path...")
                .desired_width(185.0),
        );

        ui.selectable_value(&mut state.scope, DupScope::UserLibraries, "Libraries")
            .on_hover_text("Downloads, Desktop, Documents, Videos, Pictures (fastest, safest)");
        ui.selectable_value(&mut state.scope, DupScope::UserProfile, "Profile")
            .on_hover_text("Entire %USERPROFILE%");
        ui.selectable_value(&mut state.scope, DupScope::FullDrive, "Drive")
            .on_hover_text("Entire selected drive");

        ui.label(RichText::new("Min:").size(11.5).color(text_muted()));
        for mb in [1u64, 5, 25, 100] {
            ui.selectable_value(&mut state.min_size_mb, mb, format!("{mb}MB"));
        }

        if state.scanning {
            if toolbar_btn(ui, "Stop", BtnStyle::Danger, true).clicked() {
                if let Some(ref c) = state.cancel_flag {
                    c.store(true, Ordering::Relaxed);
                }
            }
        } else if toolbar_btn(ui, "Find Duplicates", BtnStyle::Primary, true).clicked() {
            let roots = match state.scope {
                DupScope::UserLibraries => {
                    let libs = user_library_roots();
                    if libs.is_empty() {
                        vec![PathBuf::from(selected_drive)]
                    } else {
                        libs
                    }
                }
                DupScope::UserProfile => std::env::var_os("USERPROFILE")
                    .map(|p| vec![PathBuf::from(p)])
                    .unwrap_or_else(|| vec![PathBuf::from(selected_drive)]),
                DupScope::FullDrive => vec![PathBuf::from(selected_drive)],
            };
            let cancel = Arc::new(AtomicBool::new(false));
            state.cancel_flag = Some(Arc::clone(&cancel));
            state.scanning = true;
            state.progress = 0.02;
            state.selected.clear();
            state.confirm_batch = false;
            state.progress_text = "Starting duplicate scan...".to_string();
            spawn_find_duplicates(
                roots,
                state.min_size_mb,
                cancel,
                action_tx.clone(),
                ui.ctx().clone(),
            );
        }
    });

    // Smart batch selection bar
    if !groups.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if row_btn(ui, "Auto-Select Older", BtnStyle::Secondary, true)
                .on_hover_text("Keep the newest copy in each group and select older non-protected duplicates")
                .clicked()
            {
                state.selected.clear();
                state.confirm_batch = false;
                for g in groups.iter() {
                    for f in g.files.iter().skip(1) {
                        if f.protected_reason.is_none() {
                            state.selected.insert(f.path.clone());
                        }
                    }
                }
            }
            if row_btn(ui, "Select Safe Downloads", BtnStyle::Secondary, true).clicked() {
                state.selected.clear();
                state.confirm_batch = false;
                for g in groups.iter() {
                    let mut selected_in_group = 0usize;
                    let total = g.files.len();
                    for f in &g.files {
                        if selected_in_group + 1 >= total {
                            break; // Always keep at least 1 copy
                        }
                        let p_lc = f.path.to_string_lossy().to_lowercase();
                        if f.protected_reason.is_none() && p_lc.contains("\\downloads\\") {
                            state.selected.insert(f.path.clone());
                            selected_in_group += 1;
                        }
                    }
                }
            }
            if !state.selected.is_empty()
                && row_btn(ui, "Clear Selection", BtnStyle::Ghost, true).clicked()
            {
                state.selected.clear();
                state.confirm_batch = false;
                state.confirm_hardlink = false;
            }
            if !state.selected.is_empty() {
                if !state.confirm_hardlink {
                    if row_btn(
                        ui,
                        &format!("Hardlink Selected ({})", state.selected.len()),
                        BtnStyle::Secondary,
                        !action_busy,
                    )
                    .on_hover_text("Zero-loss NTFS dedup: replace copies on the same drive with hardlinks to the keeper file")
                    .clicked()
                    {
                        state.confirm_hardlink = true;
                        state.confirm_batch = false;
                    }
                } else {
                    if row_btn(ui, "Confirm Hardlink", BtnStyle::Primary, !action_busy).clicked() {
                        let sel = state.selected.clone();
                        let mut linked_total = 0usize;
                        let mut saved_total = 0u64;
                        let mut linked_paths: HashSet<PathBuf> = HashSet::new();
                        for grp in groups.iter() {
                            let keeper = grp.files.iter().find(|f| !sel.contains(&f.path));
                            let dups: Vec<PathBuf> = grp
                                .files
                                .iter()
                                .filter(|f| sel.contains(&f.path) && f.protected_reason.is_none())
                                .map(|f| f.path.clone())
                                .collect();
                            if let Some(keep) = keeper
                                && !dups.is_empty()
                                && let Ok((cnt, bytes)) = crate::scanner::pro_tools::hardlink_deduplicate_files(&keep.path, &dups)
                                && cnt > 0
                            {
                                linked_total += cnt;
                                saved_total += bytes;
                                linked_paths.extend(dups);
                            }
                        }
                        if linked_total > 0 {
                            for grp in groups.iter_mut() {
                                grp.files.retain(|f| !linked_paths.contains(&f.path));
                                grp.wasted_bytes = grp
                                    .size_bytes
                                    .saturating_mul((grp.files.len() as u64).saturating_sub(1));
                            }
                            groups.retain(|g| g.files.len() >= 2);
                        }
                        state.selected.clear();
                        state.confirm_hardlink = false;
                        state.export_status = Some(format!(
                            "Zero-loss hardlink deduped {linked_total} files (reclaimed {}).",
                            format_bytes(saved_total)
                        ));
                    }
                    if row_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                        state.confirm_hardlink = false;
                    }
                }
            }
            if !state.selected.is_empty() {
                if !state.confirm_batch {
                    if row_btn(
                        ui,
                        &format!("Recycle Selected ({})", state.selected.len()),
                        BtnStyle::Danger,
                        !action_busy,
                    )
                    .clicked()
                    {
                        state.confirm_batch = true;
                    }
                } else {
                    if row_btn(ui, "Confirm Batch Recycle", BtnStyle::Danger, !action_busy)
                        .clicked()
                    {
                        let targets: Vec<PathBuf> = state.selected.drain().collect();
                        for grp in groups.iter_mut() {
                            grp.files.retain(|f| !targets.contains(&f.path));
                            grp.wasted_bytes = grp
                                .size_bytes
                                .saturating_mul((grp.files.len() as u64).saturating_sub(1));
                        }
                        groups.retain(|g| g.files.len() >= 2);
                        *on_action_started =
                            Some(format!("Recycling {} duplicate files...", targets.len()));
                        spawn_batch_recycle(targets, action_tx.clone(), ui.ctx().clone());
                        state.confirm_batch = false;
                    }
                    if row_btn(ui, "Cancel", BtnStyle::Ghost, true).clicked() {
                        state.confirm_batch = false;
                    }
                }
            }
        });
    }

    ui.add_space(6.0);

    let query = state.filter.to_lowercase();
    let mut rows: Vec<FlatDupRow> = Vec::new();
    for (g_idx, g) in groups.iter().enumerate() {
        let group_matches = query.is_empty()
            || g.files
                .iter()
                .any(|f| f.path.to_string_lossy().to_lowercase().contains(&query));
        if !group_matches {
            continue;
        }
        for (f_idx, f) in g.files.iter().enumerate() {
            rows.push(FlatDupRow {
                group_idx: g_idx,
                file_idx: f_idx,
                is_newest: f_idx == 0,
                size_bytes: g.size_bytes,
                wasted_bytes: g.wasted_bytes,
                path: f.path.clone(),
                modified_str: f
                    .modified
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_else(|| "—".to_string()),
                protected_reason: f.protected_reason.clone(),
            });
        }
    }

    super::table_viewport(ui, |ui| {
        let avail_w = (ui.available_width() - 14.0).max(320.0);
        let spacing = ui.spacing().item_spacing.x;
        let fixed_pad = 16.0 + spacing * 5.0;
        let chk_w = 24.0;
        let grp_w = 84.0;
        let date_w = 82.0;
        let size_w = 84.0;
        let act_w = 188.0;
        let path_w = (avail_w - chk_w - grp_w - date_w - size_w - act_w - fixed_pad).max(120.0);

        table_header_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                table_cell(ui, chk_w, 16.0, false, |_| {});
                table_cell(ui, grp_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Group").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, path_w, 16.0, false, |ui| {
                    ui.label(RichText::new("Duplicate File Path").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, date_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Modified").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, size_w, 16.0, true, |ui| {
                    ui.label(RichText::new("File Size").size(11.5).strong().color(text_muted()));
                });
                table_cell(ui, act_w, 16.0, true, |ui| {
                    ui.label(RichText::new("Actions").size(11.5).strong().color(text_muted()));
                });
            });
        });

        ScrollArea::vertical()
            .id_salt("duplicates_table_scroll")
            .auto_shrink([false, false])
            .show_rows(ui, 36.0, rows.len(), |ui, range| {
                let max_path_chars = ((path_w / 6.8) as usize).max(16);
                for row_i in range {
                    let row = &rows[row_i];
                    let full_path = row.path.display().to_string();
                    let bg = if row.group_idx % 2 == 0 {
                        row_even()
                    } else {
                        row_odd()
                    };

                    let row_id = ui.make_persistent_id(("dup_focus_row", &row.path));
                    animated_focus_row(ui, row_id, bg, false, |ui, _t| {
                        ui.horizontal(|ui| {
                            table_cell(ui, chk_w, 24.0, false, |ui| {
                                if row.protected_reason.is_none() {
                                    let mut checked = state.selected.contains(&row.path);
                                    if ui.checkbox(&mut checked, "").changed() {
                                        if checked {
                                            state.selected.insert(row.path.clone());
                                        } else {
                                            state.selected.remove(&row.path);
                                        }
                                    }
                                }
                            });

                            table_cell(ui, grp_w, 24.0, false, |ui| {
                                status_dot(
                                    ui,
                                    if row.is_newest {
                                        status_safe()
                                    } else {
                                        status_warn()
                                    },
                                );
                                let lbl = if row.is_newest {
                                    format!("#{} Keep", row.group_idx + 1)
                                } else {
                                    format!("#{} Copy {}", row.group_idx + 1, row.file_idx)
                                };
                                ui.label(
                                    RichText::new(lbl)
                                        .size(11.5)
                                        .monospace()
                                        .color(if row.is_newest {
                                            status_safe()
                                        } else {
                                            text_muted()
                                        }),
                                )
                                .on_hover_text(format!(
                                    "Wasted in group: {}",
                                    format_bytes(row.wasted_bytes)
                                ));
                            });

                            table_cell(ui, path_w, 24.0, false, |ui| {
                                ui.label(
                                    RichText::new(truncate_middle(&full_path, max_path_chars))
                                        .size(11.5)
                                        .monospace()
                                        .color(text_primary()),
                                )
                                .on_hover_text(&full_path);
                            });

                            table_cell(ui, date_w, 24.0, true, |ui| {
                                ui.label(
                                    RichText::new(&row.modified_str)
                                        .size(11.5)
                                        .monospace()
                                        .color(text_dim()),
                                );
                            });

                            table_cell(ui, size_w, 24.0, true, |ui| {
                                ui.label(
                                    RichText::new(format_bytes(row.size_bytes))
                                        .size(12.0)
                                        .monospace()
                                        .color(text_primary()),
                                );
                            });

                            table_cell(ui, act_w, 24.0, true, |ui| {
                                if let Some(ref reason) = row.protected_reason {
                                    status_badge(ui, "Protected", text_dim())
                                        .on_hover_text(reason);
                                } else if state.pending_recycle.as_ref() == Some(&row.path) {
                                    if row_btn(ui, "No", BtnStyle::Ghost, true).clicked() {
                                        state.pending_recycle = None;
                                    }
                                    if row_btn(ui, "Confirm", BtnStyle::Danger, !action_busy).clicked()
                                    {
                                        *on_action_started = Some(format!(
                                            "Deleting duplicate {}...",
                                            row.path
                                                .file_name()
                                                .map(|s| s.to_string_lossy().to_string())
                                                .unwrap_or_default()
                                        ));
                                        spawn_recycle_path(
                                            row.path.clone(),
                                            false,
                                            action_tx.clone(),
                                            ui.ctx().clone(),
                                        );
                                        state.pending_recycle = None;
                                    }
                                } else if row_btn(ui, "Recycle", BtnStyle::Danger, !action_busy)
                                    .clicked()
                                {
                                    state.pending_recycle = Some(row.path.clone());
                                }
                                let preview_lbl = if super::preview::classify_media_kind(&row.path, false) == super::preview::MediaKind::Video
                                    || super::preview::classify_media_kind(&row.path, false) == super::preview::MediaKind::Audio
                                {
                                    "Play"
                                } else {
                                    "Preview"
                                };
                                if row_btn(ui, preview_lbl, BtnStyle::Accent, true)
                                    .on_hover_text("Focus & play/preview before selecting")
                                    .clicked()
                                {
                                    state.pending_preview = Some((
                                        row.path.clone(),
                                        row.size_bytes,
                                        row.modified_str.clone(),
                                    ));
                                }
                                if row_btn(ui, "Open", BtnStyle::Secondary, true).clicked() {
                                    open_in_explorer(&row.path);
                                }
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
    });
}
