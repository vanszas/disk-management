use crate::models::{DuplicateGroup, HeavyFile};
use chrono::Local;
use std::collections::HashMap;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct StaleArtifact {
    pub project: String,
    pub kind: &'static str,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub days_stale: u64,
}

#[derive(Debug, Clone)]
pub struct SystemSpaceItem {
    pub name: &'static str,
    pub path: PathBuf,
    pub bytes: Option<u64>,
    pub note: &'static str,
}

#[derive(Debug, Clone)]
pub struct PhotoEntry {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub hash: u64,
}

#[derive(Debug, Clone)]
pub struct SimilarPhotoGroup {
    pub files: Vec<PhotoEntry>,
    pub reclaimable_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ShrinkResult {
    pub output_path: PathBuf,
    pub original_bytes: u64,
    pub new_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskHealthInfo {
    pub friendly_name: String,
    pub media_type: String,
    pub bus_type: String,
    pub health_status: String,
    pub temperature_c: Option<i32>,
    pub wear_percent: Option<u32>,
    pub read_errors: u64,
    pub write_errors: u64,
    pub power_on_hours: Option<u64>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct RecycleBinEntry {
    pub id: String,
    pub name: String,
    pub original_parent: PathBuf,
    pub deleted_label: String,
    pub raw: trash::TrashItem,
}

fn should_skip_dev_root(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "$recycle.bin"
            | "system volume information"
            | ".git"
            | "appdata"
    )
}

fn dir_modified_days(path: &Path) -> u64 {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok();
    match modified.and_then(|m| SystemTime::now().duration_since(m).ok()) {
        Some(d) => d.as_secs() / 86_400,
        None => 0,
    }
}

fn has_uproject_sibling(parent: &Path) -> bool {
    let Ok(rd) = fs::read_dir(parent) else {
        return false;
    };
    rd.flatten().any(|e| {
        e.path()
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("uproject"))
    })
}

fn has_gradle_sibling(parent: &Path) -> bool {
    parent.join("build.gradle").exists() || parent.join("build.gradle.kts").exists()
}

pub fn scan_stale_dev_artifacts(roots: &[PathBuf], min_stale_days: u64) -> Vec<StaleArtifact> {
    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().cloned().map(|r| (r, 0)).collect();

    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 || found.len() >= 150 {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if !ft.is_dir() || ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if should_skip_dev_root(&lower) {
                continue;
            }

            let kind_opt = match lower.as_str() {
                "node_modules" => Some("node_modules"),
                "target" if dir.join("Cargo.toml").exists() => Some("Rust target"),
                ".venv" | "venv" => Some("Python venv"),
                "intermediate" | "saved" if has_uproject_sibling(&dir) => Some("Unreal cache"),
                "build" | ".gradle" if has_gradle_sibling(&dir) => Some("Gradle build"),
                _ => None,
            };

            if let Some(kind) = kind_opt {
                let stale_days = dir_modified_days(&dir).min(dir_modified_days(&p));
                if stale_days >= min_stale_days {
                    let (size_bytes, _) = super::junk::dir_size_safe(&p);
                    if size_bytes >= 10 * 1024 * 1024 {
                        let project = dir
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| dir.display().to_string());
                        found.push(StaleArtifact {
                            project,
                            kind,
                            path: p,
                            size_bytes,
                            days_stale: stale_days,
                        });
                    }
                }
            } else {
                stack.push((p, depth + 1));
            }
        }
    }

    found.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    found
}

fn find_single_file_size_win32(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut data = unsafe { std::mem::zeroed::<WIN32_FIND_DATAW>() };
    let handle: HANDLE = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe {
        FindClose(handle);
    }
    let size = ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
    Some(size)
}

pub fn inspect_hidden_system_space(drive: &str) -> Vec<SystemSpaceItem> {
    let letter = drive.chars().next().unwrap_or('C').to_ascii_uppercase();
    let root = PathBuf::from(format!("{letter}:\\"));
    let sys_files = [
        ("hiberfil.sys", "Hibernate file (shrink/disable via powercfg -h off)", true),
        ("pagefile.sys", "Windows virtual memory swap file", true),
        ("swapfile.sys", "Modern app virtual memory swap file", true),
    ];

    let mut out = Vec::new();
    for (fname, note, is_file) in sys_files {
        let p = root.join(fname);
        let bytes = if is_file {
            find_single_file_size_win32(&p)
        } else {
            None
        };
        out.push(SystemSpaceItem {
            name: fname,
            path: p,
            bytes,
            note,
        });
    }

    let sw_dist = root.join("Windows").join("SoftwareDistribution").join("Download");
    let sw_bytes = sw_dist.exists().then(|| super::junk::dir_size_safe(&sw_dist).0);
    out.push(SystemSpaceItem {
        name: "Windows Update Cache",
        path: sw_dist,
        bytes: sw_bytes,
        note: "Downloaded Windows Update installers",
    });

    let winsxs = root.join("Windows").join("WinSxS");
    let winsxs_bytes = if winsxs.exists() {
        fs::read_dir(&winsxs).ok().map(|rd| {
            rd.flatten()
                .take(400)
                .filter_map(|e| e.metadata().ok().map(|m| m.len()))
                .sum()
        })
    } else {
        None
    };
    out.push(SystemSpaceItem {
        name: "WinSxS (Shallow Sample)",
        path: winsxs,
        bytes: winsxs_bytes,
        note: "Component Store (clean via DISM StartComponentCleanup)",
    });

    let svi = root.join("System Volume Information");
    let svi_bytes = fs::read_dir(&svi)
        .ok()
        .map(|_| super::junk::dir_size_safe(&svi).0);
    out.push(SystemSpaceItem {
        name: "System Volume Information",
        path: svi,
        bytes: svi_bytes,
        note: "Shadow Copies & Restore Points (Requires Admin to measure)",
    });

    out
}

#[inline]
pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

pub fn group_by_dhash(mut items: Vec<PhotoEntry>, max_dist: u32) -> Vec<SimilarPhotoGroup> {
    items.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let mut used = vec![false; items.len()];
    let mut groups = Vec::new();

    for i in 0..items.len() {
        if used[i] {
            continue;
        }
        let mut group = vec![items[i].clone()];
        used[i] = true;
        for j in (i + 1)..items.len() {
            if !used[j] && hamming_distance(items[i].hash, items[j].hash) <= max_dist {
                used[j] = true;
                group.push(items[j].clone());
            }
        }
        if group.len() >= 2 {
            group.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
            let reclaimable_bytes: u64 = group.iter().skip(1).map(|p| p.size_bytes).sum();
            groups.push(SimilarPhotoGroup {
                files: group,
                reclaimable_bytes,
            });
        }
    }

    groups.sort_unstable_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes));
    groups
}

fn collect_image_candidates(roots: &[PathBuf], cap: usize) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = roots.to_vec();
    while let Some(dir) = stack.pop() {
        if out.len() >= cap {
            break;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let p = entry.path();
            if ft.is_dir() && !ft.is_symlink() {
                let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if !should_skip_dev_root(&lower) && lower != "node_modules" {
                    stack.push(p);
                }
            } else if ft.is_file() {
                let is_img = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "bmp"));
                if is_img {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    if size >= 32 * 1024 {
                        out.push((p, size));
                        if out.len() >= cap {
                            break;
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn scan_similar_photos(roots: &[PathBuf], max_dist: u32) -> Result<Vec<SimilarPhotoGroup>, String> {
    let candidates = collect_image_candidates(roots, 600);
    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    let temp_dir = std::env::temp_dir().join(format!("dm-dhash-{}", std::process::id()));
    let _ = fs::create_dir_all(&temp_dir);
    let list_file = temp_dir.join("paths.txt");
    let mut path_list = String::new();
    let mut size_map = HashMap::with_capacity(candidates.len());
    for (p, sz) in &candidates {
        let s = p.display().to_string();
        path_list.push_str(&s);
        path_list.push('\n');
        size_map.insert(s, *sz);
    }
    fs::write(&list_file, path_list).map_err(|e| format!("Failed writing image list: {e}"))?;

    let ps_script = format!(
        "Add-Type -AssemblyName System.Drawing; \
        Get-Content -LiteralPath '{}' | ForEach-Object {{ \
          try {{ \
            $img = [System.Drawing.Image]::FromFile($_); \
            $bmp = New-Object System.Drawing.Bitmap(9, 8); \
            $g = [System.Drawing.Graphics]::FromImage($bmp); \
            $g.DrawImage($img, 0, 0, 9, 8); \
            $g.Dispose(); $img.Dispose(); \
            [uint64]$h = 0; $bit = 0; \
            for ($y = 0; $y -lt 8; $y++) {{ \
              for ($x = 0; $x -lt 8; $x++) {{ \
                $p1 = $bmp.GetPixel($x, $y); $p2 = $bmp.GetPixel($x + 1, $y); \
                $l1 = ($p1.R * 30 + $p1.G * 59 + $p1.B * 11); \
                $l2 = ($p2.R * 30 + $p2.G * 59 + $p2.B * 11); \
                if ($l1 -gt $l2) {{ $h = $h -bor ([uint64]1 -shl $bit) }}; \
                $bit++ \
              }} \
            }}; \
            $bmp.Dispose(); \
            Write-Output (\"$h`t$_\") \
          }} catch {{}} \
        }}",
        list_file.display().to_string().replace('\'', "''")
    );

    let out = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_script])
        .output()
        .map_err(|e| format!("Failed executing PowerShell dHash: {e}"))?;

    let _ = fs::remove_dir_all(&temp_dir);

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();
    for line in stdout.lines() {
        if let Some((hash_str, path_str)) = line.split_once('\t')
            && let Ok(hash) = hash_str.trim().parse::<u64>()
        {
            let p_trim = path_str.trim();
            let size_bytes = size_map.get(p_trim).copied().unwrap_or(0);
            entries.push(PhotoEntry {
                path: PathBuf::from(p_trim),
                size_bytes,
                hash,
            });
        }
    }
    Ok(group_by_dhash(entries, max_dist))
}

pub fn shrink_media_file(path: &Path) -> Result<ShrinkResult, String> {
    if !path.is_file() {
        return Err("Target is not a file.".to_owned());
    }
    let original_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("shrunk");
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "bmp" => {
            let out_path = parent.join(format!("{stem}_shrunk.jpg"));
            let ps = format!(
                "Add-Type -AssemblyName System.Drawing; \
                $src = [System.Drawing.Image]::FromFile('{}'); \
                $maxDim = 2048.0; \
                $scale = [Math]::Min(1.0, [Math]::Min($maxDim / $src.Width, $maxDim / $src.Height)); \
                $nw = [Math]::Max(1, [int]($src.Width * $scale)); \
                $nh = [Math]::Max(1, [int]($src.Height * $scale)); \
                $bmp = New-Object System.Drawing.Bitmap($nw, $nh); \
                $g = [System.Drawing.Graphics]::FromImage($bmp); \
                $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; \
                $g.DrawImage($src, 0, 0, $nw, $nh); \
                $g.Dispose(); $src.Dispose(); \
                $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object {{ $_.MimeType -eq 'image/jpeg' }}; \
                $ep = New-Object System.Drawing.Imaging.EncoderParameters(1); \
                $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, 82L); \
                $bmp.Save('{}', $enc, $ep); \
                $bmp.Dispose()",
                path.display().to_string().replace('\'', "''"),
                out_path.display().to_string().replace('\'', "''")
            );
            let status = Command::new("powershell")
                .creation_flags(0x08000000)
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                .status()
                .map_err(|e| format!("Shrink failed: {e}"))?;
            if !status.success() || !out_path.exists() {
                return Err("Could not compress image.".to_owned());
            }
            let new_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
            Ok(ShrinkResult {
                output_path: out_path,
                original_bytes,
                new_bytes,
            })
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" => {
            let out_path = parent.join(format!("{stem}_shrunk.mp4"));
            let out = Command::new("ffmpeg")
                .creation_flags(0x08000000)
                .args([
                    "-y",
                    "-i",
                    &path.display().to_string(),
                    "-vcodec",
                    "libx264",
                    "-crf",
                    "28",
                    "-preset",
                    "veryfast",
                    "-acodec",
                    "aac",
                    "-b:a",
                    "128k",
                    &out_path.display().to_string(),
                ])
                .output();
            match out {
                Err(_) => Err("Install ffmpeg in PATH to compress videos.".to_owned()),
                Ok(res) if !res.status.success() || !out_path.exists() => {
                    Err("ffmpeg failed compressing video.".to_owned())
                }
                Ok(_) => {
                    let new_bytes = fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                    Ok(ShrinkResult {
                        output_path: out_path,
                        original_bytes,
                        new_bytes,
                    })
                }
            }
        }
        _ => Err("Shrink supports images (.png/.jpg/.bmp) and videos (.mp4/.mkv/.mov/.avi/.webm).".to_owned()),
    }
}

pub fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn reports_dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Downloads").join("DiskManagement-Reports");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn export_heavy_files_csv(files: &[HeavyFile]) -> Result<PathBuf, String> {
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let out_path = reports_dir().join(format!("heavy-files-{ts}.csv"));
    let mut csv = String::from("Name,SizeBytes,Modified,Path,ProtectedReason\n");
    for f in files {
        let mod_str = f
            .modified
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let prot = f.protected_reason.as_deref().unwrap_or("");
        csv.push_str(&format!(
            "{},{},{},{},{}\n",
            csv_escape(&f.name),
            f.size_bytes,
            csv_escape(&mod_str),
            csv_escape(&f.path.display().to_string()),
            csv_escape(prot)
        ));
    }
    fs::write(&out_path, csv).map_err(|e| format!("Failed writing CSV: {e}"))?;
    Ok(out_path)
}

pub fn export_duplicates_csv(groups: &[DuplicateGroup]) -> Result<PathBuf, String> {
    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let out_path = reports_dir().join(format!("duplicates-{ts}.csv"));
    let mut csv = String::from("Group,Status,SizeBytes,Modified,Path\n");
    for (g_idx, grp) in groups.iter().enumerate() {
        for (f_idx, f) in grp.files.iter().enumerate() {
            let status = if f_idx == 0 { "KeepNewest" } else { "DuplicateCopy" };
            let mod_str = f
                .modified
                .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default();
            csv.push_str(&format!(
                "{},{},{},{},{}\n",
                g_idx + 1,
                status,
                grp.size_bytes,
                csv_escape(&mod_str),
                csv_escape(&f.path.display().to_string())
            ));
        }
    }
    fs::write(&out_path, csv).map_err(|e| format!("Failed writing CSV: {e}"))?;
    Ok(out_path)
}

pub fn parse_disk_health_json(raw: &str) -> Vec<DiskHealthInfo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let val: serde_json::Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let items: Vec<&serde_json::Value> = match val {
        serde_json::Value::Array(ref arr) => arr.iter().collect(),
        serde_json::Value::Object(_) => vec![&val],
        _ => return Vec::new(),
    };

    items
        .into_iter()
        .filter_map(|v| {
            let name = v.get("FriendlyName")?.as_str()?.trim().to_owned();
            if name.is_empty() {
                return None;
            }
            let as_opt_i32 = |k: &str| v.get(k).and_then(|x| x.as_i64()).map(|n| n as i32);
            let as_opt_u64 = |k: &str| v.get(k).and_then(|x| x.as_u64());
            Some(DiskHealthInfo {
                friendly_name: name,
                media_type: v
                    .get("MediaType")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Unknown")
                    .to_owned(),
                bus_type: v
                    .get("BusType")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Unknown")
                    .to_owned(),
                health_status: v
                    .get("HealthStatus")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Unknown")
                    .to_owned(),
                temperature_c: as_opt_i32("Temperature").filter(|&t| t > 0 && t < 150),
                wear_percent: as_opt_u64("Wear").map(|w| w.min(100) as u32),
                read_errors: as_opt_u64("ReadErrorsTotal").unwrap_or(0),
                write_errors: as_opt_u64("WriteErrorsTotal").unwrap_or(0),
                power_on_hours: as_opt_u64("PowerOnHours").filter(|&h| h > 0),
                size_bytes: as_opt_u64("Size").unwrap_or(0),
            })
        })
        .collect()
}

pub fn query_disk_health() -> Vec<DiskHealthInfo> {
    let ps = "Get-PhysicalDisk | ForEach-Object { \
        $r = $_ | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue; \
        [PSCustomObject]@{ \
            FriendlyName = $_.FriendlyName; \
            MediaType = [string]$_.MediaType; \
            BusType = [string]$_.BusType; \
            HealthStatus = [string]$_.HealthStatus; \
            Size = [uint64]$_.Size; \
            Temperature = if ($r) { $r.Temperature } else { $null }; \
            Wear = if ($r) { $r.Wear } else { $null }; \
            ReadErrorsTotal = if ($r) { $r.ReadErrorsTotal } else { $null }; \
            WriteErrorsTotal = if ($r) { $r.WriteErrorsTotal } else { $null }; \
            PowerOnHours = if ($r) { $r.PowerOnHours } else { $null } \
        } \
    } | ConvertTo-Json -Compress";
    let Ok(out) = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_disk_health_json(&String::from_utf8_lossy(&out.stdout))
}

pub fn list_recycle_bin() -> Result<Vec<RecycleBinEntry>, String> {
    let mut items =
        trash::os_limited::list().map_err(|e| format!("Failed reading Recycle Bin: {e}"))?;
    items.sort_by(|a, b| b.time_deleted.cmp(&a.time_deleted));
    Ok(items
        .into_iter()
        .map(|raw| {
            let deleted_label = chrono::DateTime::from_timestamp(raw.time_deleted, 0)
                .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_else(|| "Unknown".to_owned());
            RecycleBinEntry {
                id: raw.id.to_string_lossy().into_owned(),
                name: raw.name.to_string_lossy().into_owned(),
                original_parent: raw.original_parent.clone(),
                deleted_label,
                raw,
            }
        })
        .collect())
}

pub fn restore_recycle_item(item: trash::TrashItem) -> Result<(), String> {
    let original = item.original_path();
    trash::os_limited::restore_all(std::iter::once(item))
        .map_err(|e| format!("Restore failed: {e}"))?;
    if !original.exists() {
        return Err(format!("Windows did not restore {}. Check the original folder and permissions.", original.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "uses the Windows Recycle Bin with a generated fixture"]
    fn windows_recycle_bin_browses_and_restores_fixture() {
        let folder = std::env::temp_dir().join(format!(
            "disk-management-trash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("photo.bmp");
        let mut bmp = [0u8; 58];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[2] = 58;
        bmp[10] = 54;
        bmp[14] = 40;
        bmp[18] = 1;
        bmp[22] = 1;
        bmp[26] = 1;
        bmp[28] = 24;
        bmp[34] = 4;
        bmp[56] = 255;
        std::fs::write(&file, bmp).unwrap();
        trash::delete(&file).unwrap();
        let item = list_recycle_bin().unwrap().into_iter()
            .find(|item| item.raw.original_path() == file).expect("fixture visible in Recycle Bin");
        assert!(!file.exists());
        let preview = crate::ui::preview::load_shell_thumbnail(std::path::Path::new(&item.raw.id), 64, 64);
        std::fs::write(&file, b"replacement").unwrap();
        assert!(restore_recycle_item(item.raw.clone()).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"replacement");
        std::fs::remove_file(&file).unwrap();
        restore_recycle_item(item.raw).unwrap();
        let content = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        assert_eq!(content, bmp);
        assert!(preview.is_some(), "Windows Shell can preview a recycled bitmap");
    }

    #[test]
    fn csv_escape_handles_commas_and_quotes() {
        assert_eq!(csv_escape("plain.txt"), "plain.txt");
        assert_eq!(csv_escape("a, \"b\".txt"), "\"a, \"\"b\"\".txt\"");
    }

    #[test]
    fn dhash_groups_similar_hashes_sorted_largest_first() {
        let items = vec![
            PhotoEntry { path: PathBuf::from("small.jpg"), size_bytes: 100, hash: 0b1010 },
            PhotoEntry { path: PathBuf::from("large.jpg"), size_bytes: 500, hash: 0b1011 },
            PhotoEntry { path: PathBuf::from("other.jpg"), size_bytes: 900, hash: u64::MAX },
        ];
        assert_eq!(hamming_distance(0b1010, 0b1011), 1);
        let groups = group_by_dhash(items, 4);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].files[0].path, PathBuf::from("large.jpg"));
        assert_eq!(groups[0].reclaimable_bytes, 100);
    }

    #[test]
    fn scan_stale_dev_artifacts_finds_rust_target() {
        let root = std::env::temp_dir().join(format!("dm-stale-test-{}", std::process::id()));
        let proj = root.join("demo-crate");
        let target = proj.join("target");
        let _ = fs::create_dir_all(&target);
        fs::write(proj.join("Cargo.toml"), "[package]\nname=\"demo\"").unwrap();
        let big = vec![0u8; 11 * 1024 * 1024];
        fs::write(target.join("artifact.rlib"), &big).unwrap();

        let found = scan_stale_dev_artifacts(&[root.clone()], 0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, "Rust target");
        assert!(found[0].size_bytes >= 11 * 1024 * 1024);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_disk_health_json_single_and_array() {
        let single = r#"{"FriendlyName":"Samsung SSD 990 PRO","MediaType":"SSD","BusType":"NVMe","HealthStatus":"Healthy","Size":1000204886016,"Temperature":41,"Wear":2,"ReadErrorsTotal":0,"WriteErrorsTotal":0,"PowerOnHours":420}"#;
        let parsed = parse_disk_health_json(single);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].temperature_c, Some(41));
        assert_eq!(parsed[0].wear_percent, Some(2));
        assert_eq!(parsed[0].power_on_hours, Some(420));

        let arr = r#"[{"FriendlyName":"Drive A","HealthStatus":"Healthy","Temperature":null},{"FriendlyName":"Drive B","HealthStatus":"Warning","Temperature":68,"Wear":85}]"#;
        let parsed_arr = parse_disk_health_json(arr);
        assert_eq!(parsed_arr.len(), 2);
        assert_eq!(parsed_arr[0].temperature_c, None);
        assert_eq!(parsed_arr[1].health_status, "Warning");
        assert_eq!(parsed_arr[1].wear_percent, Some(85));
    }
}
