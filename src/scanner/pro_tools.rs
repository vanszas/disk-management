use crate::safety::classify_path_safety;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct CorpseItem {
    pub name: String,
    pub path: PathBuf,
    pub root_label: &'static str,
    pub size_bytes: u64,
    pub file_count: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExtensionStat {
    pub ext: String,
    pub bytes: u64,
    pub files: u64,
    pub share_pct: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HygieneKind {
    EmptyDir,
    ZeroByteFile,
    CorruptMedia,
    DeadLink,
}

impl HygieneKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::EmptyDir => "Empty Folder",
            Self::ZeroByteFile => "0-Byte File",
            Self::CorruptMedia => "Corrupt Media",
            Self::DeadLink => "Dead Symlink",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HygieneItem {
    pub kind: HygieneKind,
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

fn normalize_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

pub fn installed_program_tokens() -> HashSet<String> {
    let mut tokens = HashSet::new();
    let subkeys = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (hive, path) in subkeys {
        let Ok(root) = RegKey::predef(hive).open_subkey(path) else {
            continue;
        };
        for name in root.enum_keys().flatten() {
            let Ok(sub) = root.open_subkey(&name) else {
                continue;
            };
            for field in ["DisplayName", "Publisher", "InstallLocation"] {
                if let Ok(val) = sub.get_value::<String, _>(field) {
                    let norm = normalize_token(&val);
                    if norm.len() >= 3 {
                        tokens.insert(norm);
                    }
                    for word in val.split(|c: char| !c.is_ascii_alphanumeric()) {
                        let w = word.to_ascii_lowercase();
                        if w.len() >= 4 {
                            tokens.insert(w);
                        }
                    }
                    if field == "InstallLocation"
                        && let Some(leaf) = Path::new(&val).file_name().and_then(|n| n.to_str())
                    {
                        let ln = normalize_token(leaf);
                        if ln.len() >= 3 {
                            tokens.insert(ln);
                        }
                    }
                }
            }
        }
    }
    tokens
}

pub fn is_matched_by_installed(folder_name: &str, tokens: &HashSet<String>) -> bool {
    let norm = normalize_token(folder_name);
    if norm.len() < 3 {
        return true;
    }
    if tokens.contains(&norm) {
        return true;
    }
    tokens
        .iter()
        .any(|t| t.len() >= 5 && (norm.contains(t.as_str()) || t.contains(norm.as_str())))
}

fn is_protected_corpse_vendor(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "microsoft"
            | "windows"
            | "windowsapps"
            | "temp"
            | "packages"
            | "programs"
            | "crashdumps"
            | "d3dscache"
            | "connecteddevicesplatform"
            | "publishers"
            | "toastnotificationmanager"
            | "squirreltemp"
            | "cef"
            | "electron"
            | "google"
            | "mozilla"
            | "nvidia"
            | "amd"
            | "intel"
            | "pip"
            | "uv"
            | "npm"
            | "npm-cache"
            | "pnpm"
            | "yarn"
            | "cargo"
            | "rustup"
            | "jetbrains"
            | "programsfiles"
            | "common files"
    )
}

pub fn scan_corpse_folders(min_bytes: u64) -> Vec<CorpseItem> {
    let tokens = installed_program_tokens();
    let mut roots: Vec<(&'static str, PathBuf)> = Vec::new();
    if let Some(la) = env::var_os("LOCALAPPDATA") {
        roots.push(("LocalAppData", PathBuf::from(la)));
    }
    if let Some(ad) = env::var_os("APPDATA") {
        roots.push(("Roaming", PathBuf::from(ad)));
    }

    let mut out = Vec::new();
    for (label, root) in roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_dir() || meta.file_type().is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || is_protected_corpse_vendor(&name)
                || classify_path_safety(&path).protected_reason().is_some()
                || is_matched_by_installed(&name, &tokens)
            {
                continue;
            }
            let (size_bytes, file_count) = crate::scanner::junk::dir_size_safe(&path);
            if size_bytes >= min_bytes {
                out.push(CorpseItem {
                    name,
                    path,
                    root_label: label,
                    size_bytes,
                    file_count,
                });
            }
        }
    }

    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    out.truncate(60);
    out
}

pub fn aggregate_by_extension(files: &BTreeMap<PathBuf, u64>, prefix: &Path) -> Vec<ExtensionStat> {
    let mut map: HashMap<String, (u64, u64)> = HashMap::new();
    let mut total_bytes = 0u64;
    for (path, &size) in files {
        if !path.starts_with(prefix) {
            continue;
        }
        total_bytes = total_bytes.saturating_add(size);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .filter(|e| e.len() > 1)
            .unwrap_or_else(|| "(no ext)".to_owned());
        let entry = map.entry(ext).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(size);
        entry.1 += 1;
    }

    let denom = total_bytes.max(1) as f32;
    let mut out: Vec<ExtensionStat> = map
        .into_iter()
        .map(|(ext, (bytes, files))| ExtensionStat {
            ext,
            bytes,
            files,
            share_pct: (bytes as f32 * 100.0) / denom,
        })
        .collect();
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    out
}

fn sha256_file_digest(path: &Path) -> Result<[u8; 32], String> {
    let mut f = File::open(path).map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 128 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().into())
}

fn same_volume_prefix(a: &Path, b: &Path) -> bool {
    a.components().next() == b.components().next()
}

/// Replaces verified identical duplicate copies on the same NTFS volume with zero-loss hardlinks.
pub fn hardlink_deduplicate_files(
    keeper: &Path,
    duplicates: &[PathBuf],
) -> Result<(usize, u64), String> {
    if classify_path_safety(keeper).protected_reason().is_some() {
        return Err("Refused protected keeper path.".to_owned());
    }
    let keeper_meta =
        fs::symlink_metadata(keeper).map_err(|e| format!("Keeper missing: {e}"))?;
    if !keeper_meta.is_file() || keeper_meta.file_type().is_symlink() {
        return Err("Keeper must be a regular file.".to_owned());
    }
    let keeper_len = keeper_meta.len();
    let keeper_hash = sha256_file_digest(keeper)?;

    let mut linked = 0usize;
    let mut saved_bytes = 0u64;

    for dup in duplicates {
        if dup == keeper || !same_volume_prefix(keeper, dup) {
            continue;
        }
        if classify_path_safety(dup).protected_reason().is_some() {
            continue;
        }
        let Ok(d_meta) = fs::symlink_metadata(dup) else {
            continue;
        };
        if !d_meta.is_file() || d_meta.file_type().is_symlink() || d_meta.len() != keeper_len {
            continue;
        }
        let Ok(d_hash) = sha256_file_digest(dup) else {
            continue;
        };
        if d_hash != keeper_hash {
            continue;
        }

        let Some(parent) = dup.parent() else {
            continue;
        };
        let tmp_link = parent.join(format!(".dm_hl_tmp_{}_{}", std::process::id(), linked));
        let _ = fs::remove_file(&tmp_link);
        if fs::hard_link(keeper, &tmp_link).is_err() {
            continue;
        }
        if fs::rename(&tmp_link, dup).is_err() {
            let _ = fs::remove_file(&tmp_link);
            continue;
        }
        linked += 1;
        saved_bytes = saved_bytes.saturating_add(keeper_len);
    }

    Ok((linked, saved_bytes))
}

pub fn compress_folder_lzx(path: &Path, uncompress: bool) -> Result<String, String> {
    if !path.is_dir() {
        return Err("Target must be an existing directory.".to_owned());
    }
    if classify_path_safety(path).protected_reason().is_some() {
        return Err("Refused compressing protected system folder.".to_owned());
    }
    let mut args = if uncompress {
        vec!["/u", "/s", "/i", "/q"]
    } else {
        vec!["/c", "/s", "/i", "/q", "/exe:lzx"]
    };
    let path_str = path.display().to_string();
    args.push(&path_str);

    let out = Command::new("compact.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(&args)
        .output()
        .map_err(|e| format!("Failed launching compact.exe: {e}"))?;

    let summary = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ");
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() { summary } else { err });
    }
    Ok(if summary.is_empty() {
        "NTFS LZX operation completed.".to_owned()
    } else {
        summary
    })
}

pub fn run_docker_prune() -> Result<String, String> {
    let out = Command::new("docker")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["system", "prune", "-f"])
        .output()
        .map_err(|e| format!("Docker CLI unavailable: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if !out.status.success() {
        return Err(if stderr.is_empty() { stdout } else { stderr });
    }
    Ok(stdout
        .lines()
        .last()
        .unwrap_or("Docker prune completed.")
        .to_owned())
}

pub fn run_wsl_fstrim() -> Result<String, String> {
    let out = Command::new("wsl.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-e", "sh", "-c", "fstrim -av 2>&1 || fstrim -v / 2>&1"])
        .output()
        .map_err(|e| format!("WSL CLI unavailable: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() && text.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "WSL fstrim failed.".to_owned()
        } else {
            err
        });
    }
    Ok(if text.is_empty() {
        "WSL TRIM completed.".to_owned()
    } else {
        text.lines().take(2).collect::<Vec<_>>().join(" · ")
    })
}

pub fn is_corrupt_media_header(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "webp" | "mp4" | "mov" | "pdf"
    ) {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut head = [0u8; 16];
    let Ok(n) = f.read(&mut head) else {
        return false;
    };
    if n < 8 {
        return true;
    }
    match ext.as_str() {
        "jpg" | "jpeg" => head[0] != 0xFF || head[1] != 0xD8,
        "png" => !head.starts_with(b"\x89PNG\r\n\x1a\n"),
        "webp" => n < 12 || &head[0..4] != b"RIFF" || &head[8..12] != b"WEBP",
        "mp4" | "mov" => n < 8 || &head[4..8] != b"ftyp",
        "pdf" => !head.starts_with(b"%PDF-"),
        _ => false,
    }
}

pub fn scan_hygiene(root: &Path, max_results: usize) -> Vec<HygieneItem> {
    let mut out = Vec::new();
    let mut dirs_bottom_up = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if classify_path_safety(&dir).protected_reason().is_some() {
            continue;
        }
        dirs_bottom_up.push(dir.clone());
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if classify_path_safety(&path).protected_reason().is_some() {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if meta.file_type().is_symlink() {
                if !path.exists() {
                    out.push(HygieneItem {
                        kind: HygieneKind::DeadLink,
                        name,
                        path,
                        size_bytes: 0,
                    });
                }
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let len = meta.len();
                if len == 0 {
                    out.push(HygieneItem {
                        kind: HygieneKind::ZeroByteFile,
                        name,
                        path,
                        size_bytes: 0,
                    });
                } else if len < 32 * 1024 * 1024 && is_corrupt_media_header(&path) {
                    out.push(HygieneItem {
                        kind: HygieneKind::CorruptMedia,
                        name,
                        path,
                        size_bytes: len,
                    });
                }
            }
            if out.len() >= max_results {
                break;
            }
        }
        if out.len() >= max_results {
            break;
        }
    }

    if out.len() < max_results {
        let mut empty_set: HashSet<PathBuf> = HashSet::new();
        for dir in dirs_bottom_up.into_iter().rev() {
            if dir == root {
                continue;
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            let all_empty = rd
                .flatten()
                .all(|e| empty_set.contains(&e.path()));
            if all_empty {
                let name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                empty_set.insert(dir.clone());
                out.push(HygieneItem {
                    kind: HygieneKind::EmptyDir,
                    name,
                    path: dir,
                    size_bytes: 0,
                });
                if out.len() >= max_results {
                    break;
                }
            }
        }
    }

    out.truncate(max_results);
    out
}

/// Overwrites a sensitive non-protected regular file with pseudo-random data and zeros, flushes, and unlinks it.
pub fn shred_file_secure(path: &Path) -> Result<u64, String> {
    if classify_path_safety(path).protected_reason().is_some() {
        return Err("Refused shredding protected path.".to_owned());
    }
    let meta = fs::symlink_metadata(path).map_err(|e| format!("File missing: {e}"))?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err("Secure Shred only supports regular files.".to_owned());
    }
    let len = meta.len();

    if len > 0 {
        let mut file = OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|e| format!("Cannot open file for shredding: {e}"))?;

        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            ^ (std::process::id() as u64);

        let mut buf = vec![0u8; 65_536];
        let mut rem = len;
        while rem > 0 {
            let chunk = rem.min(buf.len() as u64) as usize;
            for b in &mut buf[..chunk] {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                *b = (seed & 0xFF) as u8;
            }
            file.write_all(&buf[..chunk])
                .map_err(|e| format!("Overwrite pass 1 failed: {e}"))?;
            rem -= chunk as u64;
        }
        let _ = file.sync_all();

        file.seek(SeekFrom::Start(0))
            .map_err(|e| format!("Seek failed: {e}"))?;
        buf.fill(0);
        let mut rem_zero = len;
        while rem_zero > 0 {
            let chunk = rem_zero.min(buf.len() as u64) as usize;
            file.write_all(&buf[..chunk])
                .map_err(|e| format!("Zero pass failed: {e}"))?;
            rem_zero -= chunk as u64;
        }
        let _ = file.sync_all();
    }

    fs::remove_file(path).map_err(|e| format!("Unlink after shred failed: {e}"))?;
    Ok(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpse_token_matching_handles_publishers_and_unknowns() {
        let mut tokens = HashSet::new();
        tokens.insert("obsidian".to_owned());
        tokens.insert("blenderfoundation".to_owned());
        assert!(is_matched_by_installed("Obsidian", &tokens));
        assert!(is_matched_by_installed("Blender Foundation", &tokens));
        assert!(!is_matched_by_installed("UninstalledOldGame", &tokens));
    }

    #[test]
    fn aggregates_extensions_descending_with_shares() {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from(r"C:\Work\a.mp4"), 300);
        files.insert(PathBuf::from(r"C:\Work\b.mp4"), 300);
        files.insert(PathBuf::from(r"C:\Work\c.zip"), 400);
        files.insert(PathBuf::from(r"D:\Other\x.iso"), 9000);

        let stats = aggregate_by_extension(&files, Path::new(r"C:\Work"));
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].ext, ".mp4");
        assert_eq!(stats[0].bytes, 600);
        assert_eq!(stats[0].files, 2);
        assert!((stats[0].share_pct - 60.0).abs() < 0.1);
        assert_eq!(stats[1].ext, ".zip");
    }

    #[test]
    fn hardlink_dedup_links_identical_files_and_skips_mismatched() {
        let dir = env::temp_dir().join(format!("dm-hl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let keeper = dir.join("keeper.bin");
        let dup = dir.join("dup.bin");
        let diff = dir.join("diff.bin");
        fs::write(&keeper, b"hello-identical-bytes").unwrap();
        fs::write(&dup, b"hello-identical-bytes").unwrap();
        fs::write(&diff, b"hello-different-bytes").unwrap();

        let (linked, saved) =
            hardlink_deduplicate_files(&keeper, &[dup.clone(), diff.clone()]).unwrap();
        assert_eq!(linked, 1);
        assert_eq!(saved, b"hello-identical-bytes".len() as u64);
        assert_eq!(fs::read(&dup).unwrap(), b"hello-identical-bytes");
        assert_eq!(fs::read(&diff).unwrap(), b"hello-different-bytes");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hygiene_scan_and_secure_shred_work() {
        let dir = env::temp_dir().join(format!("dm-hyg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let empty = dir.join("nested_empty");
        fs::create_dir_all(&empty).unwrap();
        let zero = dir.join("zero.txt");
        let bad_png = dir.join("broken.png");
        let secret = dir.join("secret.txt");
        fs::write(&zero, b"").unwrap();
        fs::write(&bad_png, b"NOT_A_VALID_PNG_FILE").unwrap();
        fs::write(&secret, b"top-secret-payload").unwrap();

        let found = scan_hygiene(&dir, 50);
        assert!(found.iter().any(|i| i.kind == HygieneKind::ZeroByteFile && i.path == zero));
        assert!(found.iter().any(|i| i.kind == HygieneKind::CorruptMedia && i.path == bad_png));
        assert!(found.iter().any(|i| i.kind == HygieneKind::EmptyDir && i.path == empty));

        let shredded = shred_file_secure(&secret).unwrap();
        assert_eq!(shredded, 18);
        assert!(!secret.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
