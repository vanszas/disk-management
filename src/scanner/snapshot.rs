use crate::models::{ScanReport, StorageSnapshot};
use chrono::Local;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;

pub(crate) fn snapshot_dir() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("DiskManagement").join("snapshots")
}

fn snapshot_file_for_drive(drive: &str) -> PathBuf {
    let letter = drive
        .chars()
        .find(|c| c.is_ascii_alphabetic())
        .unwrap_or('C')
        .to_ascii_uppercase();
    snapshot_dir().join(format!("drive_{letter}_latest.json"))
}

pub fn save_storage_snapshot(report: &ScanReport) -> Result<PathBuf, String> {
    let dir = snapshot_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create snapshot folder: {e}"))?;

    let snap = StorageSnapshot {
        drive: report.scanned_drive.clone(),
        saved_at: Local::now(),
        total_scanned_bytes: report.total_scanned_bytes,
        folders: report.top_folders.iter().take(60).cloned().collect(),
    };

    let path = snapshot_file_for_drive(&report.scanned_drive);
    let json = serde_json::to_string(&snap).map_err(|e| format!("Serialize error: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Write error: {e}"))?;
    Ok(path)
}

pub fn load_storage_snapshot(drive: &str) -> Option<StorageSnapshot> {
    let path = snapshot_file_for_drive(drive);
    let txt = fs::read_to_string(path).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn compute_folder_deltas(
    current: &ScanReport,
    previous: &StorageSnapshot,
) -> HashMap<PathBuf, i64> {
    let prev_map: HashMap<&PathBuf, u64> = previous
        .folders
        .iter()
        .map(|f| (&f.path, f.size_bytes))
        .collect();

    let mut deltas = HashMap::new();
    for f in &current.top_folders {
        if let Some(&old_bytes) = prev_map.get(&f.path) {
            let diff = (f.size_bytes as i128) - (old_bytes as i128);
            let clamped = diff.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
            if clamped != 0 {
                deltas.insert(f.path.clone(), clamped);
            }
        } else if f.size_bytes > 0 {
            deltas.insert(
                f.path.clone(),
                f.size_bytes.min(i64::MAX as u64) as i64,
            );
        }
    }
    deltas
}
