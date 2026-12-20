use super::win_walk::{self, filetime_to_local, local_to_filetime, wide_eq_ascii};
use crate::models::{FolderSize, HeavyFile, JunkItem, JunkRisk};
use crate::safety::{PathSafety, classify_path_safety, is_fast_scan_skip_dir};
use chrono::{DateTime, Local};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Instant;

const HEAVY_FILE_THRESHOLD: u64 = 50 * 1024 * 1024; // 50 MB
const MAX_HEAVY_FILES: usize = 150;
const DEV_BLOAT_THRESHOLD: u64 = 50 * 1024 * 1024; // 50 MB

#[derive(Clone, Eq, PartialEq)]
struct HeapFile {
    size: u64,
    path: PathBuf,
    modified: Option<DateTime<Local>>,
}

impl Ord for HeapFile {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.size
            .cmp(&other.size)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for HeapFile {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub struct DriveScanResult {
    pub heavy_files: Vec<HeavyFile>,
    pub temporary_files: Vec<HeavyFile>,
    pub top_folders: Vec<FolderSize>,
    pub dev_bloat: Vec<JunkItem>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub skipped_entries: u64,
    pub excluded_entries: u64,
}

fn build_scan_result(
    heap: &BinaryHeap<Reverse<HeapFile>>,
    top_folder_map: &HashMap<PathBuf, (u64, u64)>,
    dev_bloat_map: &HashMap<PathBuf, (String, u64, u64)>,
    total_files: u64,
    total_bytes: u64,
    skipped_entries: u64,
) -> DriveScanResult {
    let mut heavy_files: Vec<HeavyFile> = heap
        .iter()
        .map(|Reverse(hf)| {
            let name = hf
                .path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let extension = hf
                .path
                .extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let protected_reason = classify_path_safety(&hf.path)
                .protected_reason()
                .map(str::to_string);
            HeavyFile {
                name,
                path: hf.path.clone(),
                size_bytes: hf.size,
                modified: hf.modified,
                extension,
                protected_reason,
            }
        })
        .collect();
    heavy_files.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let mut top_folders: Vec<FolderSize> = top_folder_map
        .iter()
        .map(|(path, (size_bytes, file_count))| {
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            FolderSize {
                name,
                path: path.clone(),
                size_bytes: *size_bytes,
                file_count: *file_count,
            }
        })
        .collect();
    top_folders.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let mut dev_bloat: Vec<JunkItem> = dev_bloat_map
        .iter()
        .filter(|(_, (_, size, _))| *size >= DEV_BLOAT_THRESHOLD)
        .map(|(path, (desc, size_bytes, file_count))| {
            let folder_name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let parent_name = path
                .parent()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            JunkItem {
                name: if parent_name.is_empty() {
                    folder_name
                } else {
                    format!("{parent_name}\\{folder_name}")
                },
                category: "Dev Bloat".to_string(),
                path: path.clone(),
                size_bytes: *size_bytes,
                file_count: *file_count,
                risk: JunkRisk::Review,
                description: desc.clone(),
                selected: false,
            }
        })
        .collect();
    dev_bloat.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    dev_bloat.truncate(40);

    DriveScanResult {
        heavy_files,
        temporary_files: Vec::new(),
        top_folders,
        dev_bloat,
        total_files,
        total_bytes,
        skipped_entries,
        excluded_entries: 0,
    }
}

struct ScanCtx<'a> {
    fast_mode: bool,
    cancel: &'a AtomicBool,
    excluded: AtomicU64,
    approx_files: AtomicU64,
    want_capture: bool,
    history_dir: Option<PathBuf>,
    stale_before_ft: u64,
}

struct DirBatch {
    dir_label: PathBuf,
    top_folder: Option<PathBuf>,
    root_files: Vec<(PathBuf, u64)>,
    dev_bloat: Option<(PathBuf, &'static str)>,
    files: u64,
    bytes: u64,
    skipped: u64,
    capture_files: Vec<(PathBuf, u64)>,
    capture_skipped: u64,
    heavy_files: Vec<HeapFile>,
    temp_files: Vec<HeavyFile>,
}

fn parent_has_extension(dir: &Path, target_ext: &str) -> bool {
    let Some(parent) = dir.parent() else {
        return false;
    };
    std::fs::read_dir(parent).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case(target_ext))
        })
    })
}

fn is_parent_stale_30d(dir: &Path) -> bool {
    dir.parent()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|d| d >= std::time::Duration::from_secs(30 * 86_400))
}

fn detect_dev_bloat(dir: &Path, name_wide: &[u16]) -> Option<&'static str> {
    let (fresh, stale) = if wide_eq_ascii(name_wide, "node_modules") {
        ("Node.js dependencies", "Node.js dependencies (stale >30d)")
    } else if wide_eq_ascii(name_wide, "target") {
        ("Rust build artifacts", "Rust build artifacts (stale >30d)")
    } else if wide_eq_ascii(name_wide, ".venv") || wide_eq_ascii(name_wide, "venv") {
        ("Python virtualenv", "Python virtualenv (stale >30d)")
    } else if wide_eq_ascii(name_wide, "DerivedDataCache") {
        ("Unreal Engine DDC", "Unreal Engine DDC (stale >30d)")
    } else if wide_eq_ascii(name_wide, ".next") {
        ("Next.js build cache", "Next.js build cache (stale >30d)")
    } else if wide_eq_ascii(name_wide, "Intermediate") && parent_has_extension(dir, "uproject") {
        (
            "Unreal Engine Intermediate",
            "Unreal Engine Intermediate (stale >30d)",
        )
    } else if wide_eq_ascii(name_wide, "obj") && parent_has_extension(dir, "csproj") {
        (".NET build obj", ".NET build obj (stale >30d)")
    } else {
        return None;
    };

    if matches!(classify_path_safety(dir), PathSafety::ProtectedSystem(_)) {
        return None;
    }

    Some(if is_parent_stale_30d(dir) { stale } else { fresh })
}

fn walk_dir(
    ctx: &ScanCtx<'_>,
    dir: PathBuf,
    top_folder: Option<PathBuf>,
    dev_bloat: Option<(PathBuf, &'static str)>,
    tx: &mpsc::SyncSender<DirBatch>,
) {
    if ctx.cancel.load(Ordering::Relaxed) {
        return;
    }

    let mut subdirs: Vec<(PathBuf, Option<PathBuf>, Option<(PathBuf, &'static str)>)> = Vec::new();
    let mut batch = DirBatch {
        dir_label: dir.clone(),
        top_folder: top_folder.clone(),
        root_files: Vec::new(),
        dev_bloat: dev_bloat.clone(),
        files: 0,
        bytes: 0,
        skipped: 0,
        capture_files: Vec::new(),
        capture_skipped: 0,
        heavy_files: Vec::new(),
        temp_files: Vec::new(),
    };

    let read_res = win_walk::read_dir_win32(&dir, |entry| {
        if ctx.cancel.load(Ordering::Relaxed) {
            return false;
        }

        if entry.is_dir {
            if entry.is_reparse {
                ctx.excluded.fetch_add(1, Ordering::Relaxed);
                return true;
            }
            if entry.eq_ignore_ascii_case("System Volume Information")
                || entry.eq_ignore_ascii_case("$Recycle.Bin")
            {
                ctx.excluded.fetch_add(1, Ordering::Relaxed);
                return true;
            }

            let sub_path = dir.join(entry.name_os());
            if entry.eq_ignore_ascii_case("growth")
                && ctx.history_dir.as_deref() == Some(sub_path.as_path())
            {
                return true;
            }
            if ctx.fast_mode && is_fast_scan_skip_dir(&sub_path) {
                ctx.excluded.fetch_add(1, Ordering::Relaxed);
                return true;
            }

            let sub_top = top_folder.clone().or_else(|| Some(sub_path.clone()));
            let sub_bloat = detect_dev_bloat(&sub_path, entry.name_wide)
                .map(|label| (sub_path.clone(), label))
                .or_else(|| dev_bloat.clone());
            subdirs.push((sub_path, sub_top, sub_bloat));
        } else if !entry.is_reparse {
            batch.files += 1;
            batch.bytes = batch.bytes.saturating_add(entry.size);

            let need_root_bucket = top_folder.is_none();
            let need_capture = ctx.want_capture
                && (entry.size >= 256 * 1024 || ctx.approx_files.load(Ordering::Relaxed) <= 25_000);
            let temp_ext = entry
                .is_temp_extension()
                .filter(|_| entry.last_write_ft <= ctx.stale_before_ft);
            let is_heavy = entry.size >= HEAVY_FILE_THRESHOLD;

            if need_root_bucket || need_capture || temp_ext.is_some() || is_heavy {
                let name_os = entry.name_os();
                let path = dir.join(&name_os);

                if need_root_bucket {
                    batch.root_files.push((path.clone(), entry.size));
                }

                if need_capture {
                    if path.to_str().is_some() {
                        batch.capture_files.push((path.clone(), entry.size));
                    } else {
                        batch.capture_skipped += 1;
                    }
                }

                if let Some(ext) = temp_ext
                    && let Some(modified_dt) = filetime_to_local(entry.last_write_ft)
                {
                    batch.temp_files.push(HeavyFile {
                        name: name_os.to_string_lossy().into_owned(),
                        path: path.clone(),
                        size_bytes: entry.size,
                        modified: Some(modified_dt),
                        extension: ext.to_string(),
                        protected_reason: classify_path_safety(&path)
                            .protected_reason()
                            .map(str::to_string),
                    });
                }

                if is_heavy {
                    batch.heavy_files.push(HeapFile {
                        size: entry.size,
                        path,
                        modified: filetime_to_local(entry.last_write_ft),
                    });
                }
            }
        }

        true
    });

    if read_res.is_err() {
        batch.skipped += 1;
    }

    if batch.files > 0 {
        ctx.approx_files.fetch_add(batch.files, Ordering::Relaxed);
    }

    if tx.send(batch).is_err() || ctx.cancel.load(Ordering::Relaxed) {
        return;
    }

    match subdirs.len() {
        0 => {}
        1 => {
            if let Some((sub_path, sub_top, sub_bloat)) = subdirs.pop() {
                walk_dir(ctx, sub_path, sub_top, sub_bloat, tx);
            }
        }
        _ => {
            subdirs
                .into_par_iter()
                .for_each(|(sub_path, sub_top, sub_bloat)| {
                    walk_dir(ctx, sub_path, sub_top, sub_bloat, tx);
                });
        }
    }
}

pub fn scan_drive<F>(
    root: &Path,
    fast_mode: bool,
    cancel: &Arc<AtomicBool>,
    mut capture: Option<&mut super::growth::Capture>,
    mut on_progress: F,
) -> DriveScanResult
where
    F: FnMut(u64, u64, &str, Option<DriveScanResult>),
{
    let mut top_folder_map: HashMap<PathBuf, (u64, u64)> = HashMap::new();
    let mut dev_bloat_map: HashMap<PathBuf, (String, u64, u64)> = HashMap::new();
    let mut heap: BinaryHeap<Reverse<HeapFile>> = BinaryHeap::with_capacity(MAX_HEAVY_FILES + 1);
    let mut temporary_files = Vec::new();
    let stale_before = Local::now() - chrono::Duration::days(7);
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    let mut skipped_entries = 0u64;
    let mut last_emit = Instant::now();
    let mut last_snapshot = Instant::now();

    let want_capture = capture.is_some();
    let history_dir = want_capture.then(|| super::snapshot::snapshot_dir().join("growth"));
    let initial_bloat = find_dev_bloat_ancestor(root);

    if win_walk::drive_root_letter(root).is_some()
        && let Some(mft_entries) = win_walk::try_enumerate_ntfs_volume(root, cancel)
    {
        return scan_via_mft_entries(
            root,
            fast_mode,
            cancel,
            mft_entries,
            capture,
            history_dir.as_deref(),
            stale_before,
            &mut on_progress,
        );
    }

    let ctx = ScanCtx {
        fast_mode,
        cancel: cancel.as_ref(),
        excluded: AtomicU64::new(0),
        approx_files: AtomicU64::new(0),
        want_capture,
        history_dir,
        stale_before_ft: local_to_filetime(stale_before),
    };

    let (tx, rx) = mpsc::sync_channel::<DirBatch>(4096);
    std::thread::scope(|scope| {
        let ctx_ref = &ctx;
        scope.spawn(move || {
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().clamp(4, 12))
                .unwrap_or(8);
            if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(workers).build() {
                pool.install(|| {
                    walk_dir(ctx_ref, root.to_path_buf(), None, initial_bloat, &tx);
                });
            } else {
                walk_dir(ctx_ref, root.to_path_buf(), None, initial_bloat, &tx);
            }
            drop(tx);
        });

        for batch in &rx {
            if cancel.load(Ordering::Relaxed) {
                break;
            }

            total_files += batch.files;
            total_bytes = total_bytes.saturating_add(batch.bytes);
            skipped_entries += batch.skipped;

            if let Some(capture) = capture.as_deref_mut() {
                capture.skipped += batch.capture_skipped;
                for (path, size) in batch.capture_files {
                    if total_files <= 25_000 || size >= 256 * 1024 {
                        capture.files.insert(path, size);
                    }
                }
            }

            if batch.files > 0 {
                if let Some(top_path) = batch.top_folder {
                    let entry_bucket = top_folder_map.entry(top_path).or_insert((0, 0));
                    entry_bucket.0 = entry_bucket.0.saturating_add(batch.bytes);
                    entry_bucket.1 += batch.files;
                } else {
                    for (file_path, size) in batch.root_files {
                        let entry_bucket = top_folder_map.entry(file_path).or_insert((0, 0));
                        entry_bucket.0 = entry_bucket.0.saturating_add(size);
                        entry_bucket.1 += 1;
                    }
                }

                if let Some((bloat_path, label)) = batch.dev_bloat {
                    let b = dev_bloat_map
                        .entry(bloat_path)
                        .or_insert_with(|| (label.to_string(), 0, 0));
                    b.1 = b.1.saturating_add(batch.bytes);
                    b.2 += batch.files;
                }
            }

            if !batch.temp_files.is_empty() {
                temporary_files.extend(batch.temp_files);
                if temporary_files.len() >= 100 {
                    temporary_files.sort_unstable_by_key(|file| Reverse(file.size_bytes));
                    temporary_files.truncate(50);
                }
            }

            for hf in batch.heavy_files {
                heap.push(Reverse(hf));
                if heap.len() > MAX_HEAVY_FILES {
                    heap.pop();
                }
            }

            let need_snapshot = last_snapshot.elapsed().as_millis() >= 600;
            if need_snapshot || last_emit.elapsed().as_millis() >= 75 {
                let label = batch.dir_label.to_str().unwrap_or("");
                let snapshot = if need_snapshot {
                    last_snapshot = Instant::now();
                    Some(build_scan_result(
                        &heap,
                        &top_folder_map,
                        &dev_bloat_map,
                        total_files,
                        total_bytes,
                        skipped_entries,
                    ))
                } else {
                    None
                };
                on_progress(total_files, total_bytes, label, snapshot);
                last_emit = Instant::now();
            }
        }

        drop(rx);
    });

    let mut result = build_scan_result(
        &heap,
        &top_folder_map,
        &dev_bloat_map,
        total_files,
        total_bytes,
        skipped_entries,
    );
    temporary_files.sort_unstable_by_key(|file| Reverse(file.size_bytes));
    temporary_files.truncate(50);
    if !cancel.load(Ordering::Relaxed) {
        super::build_cache::discover(&mut result.dev_bloat, dev_bloat_map.keys(), root);
    }
    result.temporary_files = temporary_files;
    result.excluded_entries = ctx.excluded.load(Ordering::Relaxed);
    result
}

fn find_dev_bloat_ancestor(path: &Path) -> Option<(PathBuf, &'static str)> {
    for ancestor in path.ancestors() {
        if let Some(fname) = ancestor.file_name().and_then(|s| s.to_str()) {
            let kind = match fname {
                "node_modules" => Some("Node.js dependencies"),
                "target" => Some("Rust build artifacts"),
                ".next" => Some("Next.js build cache"),
                ".venv" | "venv" => Some("Python virtualenv"),
                "DerivedDataCache" => Some("Unreal Engine DDC"),
                _ => None,
            };
            if let Some(label) = kind {
                return (!matches!(classify_path_safety(ancestor), PathSafety::ProtectedSystem(_)))
                    .then(|| (ancestor.to_path_buf(), label));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn scan_via_mft_entries<F>(
    root: &Path,
    fast_mode: bool,
    cancel: &AtomicBool,
    mft_entries: Vec<(PathBuf, bool, bool)>,
    mut capture: Option<&mut super::growth::Capture>,
    history_dir: Option<&Path>,
    stale_before: DateTime<Local>,
    on_progress: &mut F,
) -> DriveScanResult
where
    F: FnMut(u64, u64, &str, Option<DriveScanResult>),
{
    let mut top_folder_map: HashMap<PathBuf, (u64, u64)> = HashMap::new();
    let mut dev_bloat_map: HashMap<PathBuf, (String, u64, u64)> = HashMap::new();
    let mut heap: BinaryHeap<Reverse<HeapFile>> = BinaryHeap::with_capacity(MAX_HEAVY_FILES + 1);
    let mut temporary_files = Vec::new();
    let mut total_files = 0u64;
    let mut total_bytes = 0u64;
    let mut skipped_entries = 0u64;
    let mut excluded_entries = 0u64;
    let mut last_emit = Instant::now();
    let mut last_snapshot = Instant::now();
    let want_capture = capture.is_some();
    let stale_before_sys: std::time::SystemTime = stale_before.into();

    let file_paths: Vec<PathBuf> = mft_entries
        .into_iter()
        .filter_map(|(path, is_dir, is_reparse)| {
            if is_reparse || is_dir {
                if is_reparse {
                    excluded_entries += 1;
                }
                return None;
            }
            if let Some(hdir) = history_dir
                && path.starts_with(hdir)
            {
                return None;
            }
            let skip_sys = path.components().any(|c| {
                c.as_os_str()
                    .to_str()
                    .is_some_and(|s| {
                        s.eq_ignore_ascii_case("System Volume Information")
                            || s.eq_ignore_ascii_case("$Recycle.Bin")
                    })
            });
            if skip_sys || (fast_mode && is_fast_scan_skip_dir(&path)) {
                excluded_entries += 1;
                return None;
            }
            Some(path)
        })
        .collect();

    for chunk in file_paths.chunks(4096) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let stat_chunk: Vec<_> = chunk
            .par_iter()
            .map(|p| {
                let meta = std::fs::symlink_metadata(p).ok();
                (p, meta)
            })
            .collect();

        for (path, meta_opt) in stat_chunk {
            let Some(meta) = meta_opt else {
                skipped_entries += 1;
                continue;
            };
            let size = meta.len();
            let modified_dt = meta.modified().ok().map(DateTime::<Local>::from);
            total_files += 1;
            total_bytes = total_bytes.saturating_add(size);

            if let Ok(rel) = path.strip_prefix(root) {
                if let Some(first) = rel.components().next() {
                    let top_path = root.join(first.as_os_str());
                    let entry = top_folder_map.entry(top_path).or_insert((0, 0));
                    entry.0 = entry.0.saturating_add(size);
                    entry.1 += 1;
                }
            }

            if let Some(cap) = capture.as_deref_mut()
                && want_capture
                && (total_files <= 25_000 || size >= 256 * 1024)
            {
                cap.files.insert(path.clone(), size);
            }

            if let Some((bloat_path, label)) = find_dev_bloat_ancestor(path) {
                let b = dev_bloat_map
                    .entry(bloat_path)
                    .or_insert_with(|| (label.to_string(), 0, 0));
                b.1 = b.1.saturating_add(size);
                b.2 += 1;
            }

            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if matches!(ext.as_str(), "part" | "crdownload" | "dmp" | "mdmp")
                && meta.modified().ok().is_some_and(|m| m <= stale_before_sys)
            {
                temporary_files.push(HeavyFile {
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path: path.clone(),
                    size_bytes: size,
                    modified: modified_dt,
                    extension: ext,
                    protected_reason: classify_path_safety(path)
                        .protected_reason()
                        .map(str::to_string),
                });
            }

            if size >= HEAVY_FILE_THRESHOLD {
                heap.push(Reverse(HeapFile {
                    size,
                    path: path.clone(),
                    modified: modified_dt,
                }));
                if heap.len() > MAX_HEAVY_FILES {
                    heap.pop();
                }
            }
        }

        let need_snapshot = last_snapshot.elapsed().as_millis() >= 600;
        if need_snapshot || last_emit.elapsed().as_millis() >= 75 {
            let label = chunk.last().and_then(|p| p.to_str()).unwrap_or("");
            let snapshot = if need_snapshot {
                last_snapshot = Instant::now();
                Some(build_scan_result(
                    &heap,
                    &top_folder_map,
                    &dev_bloat_map,
                    total_files,
                    total_bytes,
                    skipped_entries,
                ))
            } else {
                None
            };
            on_progress(total_files, total_bytes, label, snapshot);
            last_emit = Instant::now();
        }
    }

    let mut result = build_scan_result(
        &heap,
        &top_folder_map,
        &dev_bloat_map,
        total_files,
        total_bytes,
        skipped_entries,
    );
    temporary_files.sort_unstable_by_key(|file| Reverse(file.size_bytes));
    temporary_files.truncate(50);
    if !cancel.load(Ordering::Relaxed) {
        super::build_cache::discover(&mut result.dev_bloat, dev_bloat_map.keys(), root);
    }
    result.temporary_files = temporary_files;
    result.excluded_entries = excluded_entries;
    result
}
