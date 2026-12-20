pub(crate) mod hardware_health;
pub(crate) mod smart;
pub mod advanced;
pub mod build_cache;
pub mod apps;
pub mod drives;
pub mod duplicates;
pub mod files;
pub mod focus_profiles;
pub mod gpu;
pub mod growth;
pub mod junk;
pub mod lan_offload;
pub mod locksmith;
pub mod network;
pub mod ollama;
pub mod performance;
pub mod pro_tools;
pub mod ram;
pub mod services;
pub mod snapshot;
pub mod startup;
pub(crate) mod win_walk;
pub mod wsl;

use crate::models::{ScanMessage, ScanReport};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Instant;

pub fn start_scan(
    drive_root: PathBuf,
    fast_mode: bool,
    previous_bytes: Option<u64>,
    cancel: Arc<AtomicBool>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let started = Instant::now();

        let _ = tx.send(ScanMessage::Progress {
            phase: "Initializing".to_string(),
            detail: "Reading drives, caches & installed apps...".to_string(),
            files_seen: 0,
            bytes_seen: 0,
            files_per_sec: 0,
            percent: 0,
        });
        ctx.request_repaint();

        let drive_list = drives::list_drives();
        let expected_bytes = previous_bytes.filter(|&bytes| bytes > 0).or_else(|| {
            drive_list
                .iter()
                .find(|drive| drive.root == drive_root)
                .map(|drive| {
                    if fast_mode {
                        (drive.used_bytes as f64 * 0.88) as u64
                    } else {
                        drive.used_bytes
                    }
                })
                .filter(|&bytes| bytes > 0)
        });
        // Run junk & app audits concurrently with the drive walk
        let tx_apps = tx.clone();
        let ctx_apps = ctx.clone();
        let apps_handle = thread::spawn(move || {
            let installed = apps::scan_installed_apps();
            let _ = tx_apps.send(ScanMessage::AppsReady(installed.clone()));
            ctx_apps.request_repaint();
            installed
        });

        let tx_junk = tx.clone();
        let ctx_junk = ctx.clone();
        let junk_handle = thread::spawn(move || {
            let known_junk = junk::scan_known_junk();
            let _ = tx_junk.send(ScanMessage::JunkReady(known_junk.clone()));
            ctx_junk.request_repaint();
            known_junk
        });

        let _ = tx.send(ScanMessage::Progress {
            phase: if fast_mode { "Fast Scan" } else { "Full Scan" }.to_string(),
            detail: format!("Scanning {}", drive_root.display()),
            files_seen: 0,
            bytes_seen: 0,
            files_per_sec: 0,
            percent: 5,
        });
        ctx.request_repaint();

        let mut capture = growth::Capture::default();
        let drive_res = files::scan_drive(
            &drive_root,
            fast_mode,
            &cancel,
            Some(&mut capture),
            |count, bytes_seen, current_dir, snapshot| {
                let elapsed = started.elapsed().as_secs_f32().max(0.05);
                let files_per_sec = (count as f32 / elapsed) as u64;
                if let Some(snap) = snapshot {
                    let _ = tx.send(ScanMessage::DriveSnapshot {
                        heavy_files: snap.heavy_files,
                        top_folders: snap.top_folders,
                        dev_bloat: snap.dev_bloat,
                        total_files: snap.total_files,
                        total_bytes: snap.total_bytes,
                        skipped_entries: snap.skipped_entries,
                    });
                }

                let _ = tx.send(ScanMessage::Progress {
                    phase: if fast_mode { "Fast Scan" } else { "Full Scan" }.to_string(),
                    detail: current_dir.to_string(),
                    files_seen: count,
                    bytes_seen,
                    files_per_sec,
                    percent: scan_percent(count, bytes_seen, expected_bytes),
                });
                ctx.request_repaint();
            },
        );

        if !cancel.load(Ordering::Relaxed) {
            let _ = tx.send(ScanMessage::Progress {
                phase: "Finishing audit".into(),
                detail: drive_root.display().to_string(),
                files_seen: drive_res.total_files,
                bytes_seen: drive_res.total_bytes,
                files_per_sec: 0,
                percent: 95,
            });
            ctx.request_repaint();
        }
        let installed_apps = apps_handle.join().unwrap_or_default();
        let mut junk_items = junk_handle.join().unwrap_or_default();
        junk_items.extend(drive_res.dev_bloat);
        junk_items.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

        let was_cancelled = cancel.load(Ordering::Relaxed);
        if !was_cancelled {
            let _ = tx.send(ScanMessage::Progress {
                phase: "Saving history".into(),
                detail: drive_root.display().to_string(),
                files_seen: drive_res.total_files,
                bytes_seen: drive_res.total_bytes,
                files_per_sec: 0,
                percent: 98,
            });
            ctx.request_repaint();
        }
        let mut history_error = if was_cancelled {
            None
        } else if capture.files.is_empty() && drive_res.skipped_entries > 0 {
            Some("Growth history not saved: scan could not read files.".to_string())
        } else {
            capture.skipped += drive_res.skipped_entries;
            capture.free_bytes = crate::storage::drive_letter(&drive_root)
                .as_deref()
                .and_then(crate::storage::free);
            let date = chrono::Local::now().date_naive();
            growth::save(&drive_root, fast_mode, date, &capture)
                .and_then(|()| growth::save_summary(&drive_root, fast_mode, date, &capture))
                .err()
                .map(|err| format!("Could not save growth history: {err}"))
        };
        let report = ScanReport {
            drives: drive_list,
            scanned_drive: if was_cancelled {
                format!("{} (partial)", drive_root.display())
            } else {
                drive_root.display().to_string()
            },
            junk_items,
            heavy_files: drive_res.heavy_files,
            top_folders: drive_res.top_folders,
            installed_apps,
            total_scanned_files: drive_res.total_files,
            total_scanned_bytes: drive_res.total_bytes,
            skipped_entries: drive_res.skipped_entries,
            duration_secs: started.elapsed().as_secs_f32(),
            scanned_at: (!was_cancelled).then(chrono::Local::now),
            excluded_entries: drive_res.excluded_entries,
            fast_scan: Some(fast_mode),
            temporary_files: drive_res.temporary_files,
        };

        if !was_cancelled
            && history_error.is_none()
            && let Err(err) = growth::save_audit(&drive_root, fast_mode, &report)
        {
            history_error = Some(format!("History saved, but could not store audit: {err}"));
        }
        let _ = tx.send(ScanMessage::Completed(report, history_error));
        ctx.request_repaint();
    });
}

fn scan_percent(files: u64, bytes: u64, expected_bytes: Option<u64>) -> u8 {
    let fraction = match expected_bytes {
        Some(expected) if expected > 0 => (bytes as f64 / expected as f64).clamp(0.0, 1.0),
        _ => files as f64 / (files as f64 + 25_000.0),
    };
    (5.0 + 89.0 * fraction).floor() as u8
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    #[test]
    fn estimates_increase_and_reserve_completion_for_finalization() {
        for expected in [None, Some(8_000), Some(0)] {
            assert_eq!(scan_percent(0, 0, expected), 5);
            let estimates: Vec<_> = [1, 50, 500, 5_000, u64::MAX]
                .into_iter()
                .map(|value| scan_percent(value, value, expected))
                .collect();
            assert!(estimates.windows(2).all(|pair| pair[0] <= pair[1]));
            assert!(estimates.into_iter().all(|percent| percent < 95));
        }
    }
}
