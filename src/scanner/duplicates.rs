use super::win_walk::{self, filetime_to_local};
use crate::models::{DuplicateFile, DuplicateGroup};
use crate::safety::{classify_path_safety, is_fast_scan_skip_dir};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

fn partial_hash(path: &Path, size: u64) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 4096];

    let n = file.read(&mut buf).ok()?;
    hasher.update(&buf[..n]);

    if size > 8192 && file.seek(SeekFrom::End(-4096)).is_ok() {
        if let Ok(n2) = file.read(&mut buf) {
            hasher.update(&buf[..n2]);
        }
    }

    Some(hasher.finalize().into())
}

fn full_sha256(path: &Path, cancel: &AtomicBool) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest: [u8; 32] = hasher.finalize().into();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Some(hex)
}

pub fn user_library_roots() -> Vec<PathBuf> {
    let Some(up) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    ["Downloads", "Desktop", "Documents", "Videos", "Pictures"]
        .iter()
        .map(|sub| up.join(sub))
        .filter(|p| p.exists())
        .collect()
}

struct DupDirBatch {
    seen_files: u64,
    candidates: Vec<(u64, PathBuf, u64)>,
}

fn walk_dup_dir(
    dir: PathBuf,
    min_size_bytes: u64,
    cancel: &AtomicBool,
    tx: &mpsc::SyncSender<DupDirBatch>,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }

    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut batch = DupDirBatch {
        seen_files: 0,
        candidates: Vec::new(),
    };

    let _ = win_walk::read_dir_win32(&dir, |entry| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }

        if entry.is_dir {
            if entry.is_reparse {
                return true;
            }
            if entry.eq_ignore_ascii_case("System Volume Information")
                || entry.eq_ignore_ascii_case("$Recycle.Bin")
                || entry.eq_ignore_ascii_case("Windows")
                || entry.eq_ignore_ascii_case("node_modules")
                || entry.eq_ignore_ascii_case("target")
                || entry.eq_ignore_ascii_case(".git")
            {
                return true;
            }
            let sub_path = dir.join(entry.name_os());
            if !is_fast_scan_skip_dir(&sub_path) {
                subdirs.push(sub_path);
            }
        } else if !entry.is_reparse {
            batch.seen_files += 1;
            if entry.size >= min_size_bytes {
                batch
                    .candidates
                    .push((entry.size, dir.join(entry.name_os()), entry.last_write_ft));
            }
        }

        true
    });

    if tx.send(batch).is_err() || cancel.load(Ordering::Relaxed) {
        return;
    }

    match subdirs.len() {
        0 => {}
        1 => {
            if let Some(sub) = subdirs.pop() {
                walk_dup_dir(sub, min_size_bytes, cancel, tx);
            }
        }
        _ => {
            subdirs.into_par_iter().for_each(|sub| {
                walk_dup_dir(sub, min_size_bytes, cancel, tx);
            });
        }
    }
}

pub fn find_duplicates<F>(
    roots: &[PathBuf],
    min_size_bytes: u64,
    cancel: &Arc<AtomicBool>,
    on_progress: F,
) -> Vec<DuplicateGroup>
where
    F: Fn(f32, &str) + Send + Sync,
{
    on_progress(0.02, "Stage 1/3: Indexing file sizes...");
    let mut by_size: HashMap<u64, Vec<(PathBuf, u64)>> = HashMap::new();
    let seen_files = AtomicU64::new(0);
    let mut matched_files = 0u64;
    let mut last_emit = Instant::now();

    let (tx, rx) = mpsc::sync_channel::<DupDirBatch>(2048);
    std::thread::scope(|scope| {
        let cancel_ref = cancel.as_ref();
        scope.spawn(move || {
            let workers = std::thread::available_parallelism()
                .map(|n| n.get().clamp(4, 12))
                .unwrap_or(8);
            if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(workers).build() {
                pool.install(|| {
                    roots.par_iter().for_each(|root| {
                        walk_dup_dir(root.clone(), min_size_bytes, cancel_ref, &tx);
                    });
                });
            } else {
                for root in roots {
                    walk_dup_dir(root.clone(), min_size_bytes, cancel_ref, &tx);
                }
            }
            drop(tx);
        });

        for batch in &rx {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let seen = seen_files.fetch_add(batch.seen_files, Ordering::Relaxed) + batch.seen_files;
            matched_files += batch.candidates.len() as u64;
            for (size, path, ft) in batch.candidates {
                by_size.entry(size).or_default().push((path, ft));
            }
            if last_emit.elapsed().as_millis() >= 90 {
                let pct =
                    (0.04 + 0.36 * (1.0 - (-((seen as f32) / 120_000.0)).exp())).min(0.40);
                on_progress(
                    pct,
                    &format!(
                        "Stage 1/3: {seen} files scanned ({matched_files} candidates >= {} MB)...",
                        min_size_bytes / (1024 * 1024)
                    ),
                );
                last_emit = Instant::now();
            }
        }
        drop(rx);
    });

    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }

    let size_candidates: Vec<(u64, PathBuf, u64)> = by_size
        .into_iter()
        .filter(|(_, files)| files.len() >= 2)
        .flat_map(|(size, files)| files.into_iter().map(move |(p, ft)| (size, p, ft)))
        .collect();

    let total_partial = size_candidates.len().max(1);
    let done_partial = AtomicUsize::new(0);
    on_progress(
        0.42,
        &format!("Stage 2/3: Partial-hashing 0/{total_partial} candidates..."),
    );

    let partial_matches: Vec<(u64, PathBuf, u64, [u8; 32])> = size_candidates
        .into_par_iter()
        .filter_map(|(size, p, ft)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let res = partial_hash(&p, size).map(|h| (size, p, ft, h));
            let done = done_partial.fetch_add(1, Ordering::Relaxed) + 1;
            if done % 25 == 0 || done == total_partial {
                let pct = 0.42 + 0.28 * (done as f32 / total_partial as f32);
                on_progress(
                    pct,
                    &format!("Stage 2/3: Partial-hashing {done}/{total_partial}..."),
                );
            }
            res
        })
        .collect();

    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }

    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<(PathBuf, u64)>> = HashMap::new();
    for (size, p, ft, h) in partial_matches {
        by_partial.entry((size, h)).or_default().push((p, ft));
    }

    let full_candidates: Vec<(u64, PathBuf, u64)> = by_partial
        .into_iter()
        .filter(|(_, files)| files.len() >= 2)
        .flat_map(|((size, _), files)| files.into_iter().map(move |(p, ft)| (size, p, ft)))
        .collect();

    let total_full = full_candidates.len().max(1);
    let done_full = AtomicUsize::new(0);
    on_progress(
        0.70,
        &format!("Stage 3/3: SHA-256 hashing 0/{total_full} files..."),
    );

    let full_hashed: Vec<(u64, String, PathBuf, u64)> = full_candidates
        .into_par_iter()
        .filter_map(|(size, p, ft)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let res = full_sha256(&p, cancel).map(|h| (size, h, p, ft));
            let done = done_full.fetch_add(1, Ordering::Relaxed) + 1;
            if done % 4 == 0 || done == total_full {
                let pct = 0.70 + 0.29 * (done as f32 / total_full as f32);
                on_progress(
                    pct,
                    &format!("Stage 3/3: SHA-256 hashing {done}/{total_full}..."),
                );
            }
            res
        })
        .collect();

    let mut by_full: HashMap<(u64, String), Vec<DuplicateFile>> = HashMap::new();
    for (size, hash, path, ft) in full_hashed {
        let protected_reason = classify_path_safety(&path)
            .protected_reason()
            .map(str::to_string);
        by_full
            .entry((size, hash))
            .or_default()
            .push(DuplicateFile {
                path,
                modified: filetime_to_local(ft),
                protected_reason,
            });
    }

    let mut groups: Vec<DuplicateGroup> = by_full
        .into_iter()
        .filter(|(_, files)| files.len() >= 2)
        .map(|((size_bytes, hash), mut files)| {
            files.sort_by(|a, b| b.modified.cmp(&a.modified));
            let wasted_bytes = size_bytes.saturating_mul((files.len() as u64).saturating_sub(1));
            DuplicateGroup {
                hash,
                size_bytes,
                wasted_bytes,
                files,
            }
        })
        .collect();

    groups.sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes));
    groups
}
