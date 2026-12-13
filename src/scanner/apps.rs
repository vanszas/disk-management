use crate::models::{InstalledApp, UsageStatus};
use crate::safety::classify_app_safety;
use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

#[derive(Debug, Clone)]
struct UsageRecord {
    run_count: u32,
    last_used: Option<DateTime<Local>>,
    source: &'static str,
}

fn rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'a'..='m' | 'A'..='M' => ((c as u8) + 13) as char,
            'n'..='z' | 'N'..='Z' => ((c as u8) - 13) as char,
            _ => c,
        })
        .collect()
}

fn filetime_to_local(ft: u64) -> Option<DateTime<Local>> {
    // Windows FILETIME: 100-ns intervals since 1601-01-01
    // Unix epoch starts 11644473600 seconds after 1601-01-01
    if ft == 0 {
        return None;
    }
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    let total_secs = (ft / 10_000_000) as i64;
    let unix_secs = total_secs.checked_sub(EPOCH_DIFF_SECS)?;
    if unix_secs <= 0 || unix_secs > 4_000_000_000 {
        return None;
    }
    Utc.timestamp_opt(unix_secs, 0)
        .single()
        .map(|dt| dt.with_timezone(&Local))
}

fn collect_user_assist() -> HashMap<String, UsageRecord> {
    let mut records: HashMap<String, UsageRecord> = HashMap::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(ua_root) =
        hkcu.open_subkey_with_flags(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist", KEY_READ)
    else {
        return records;
    };

    for guid_res in ua_root.enum_keys() {
        let Ok(guid) = guid_res else { continue };
        let Ok(count_key) = ua_root.open_subkey_with_flags(format!(r"{guid}\Count"), KEY_READ) else {
            continue;
        };

        for val_res in count_key.enum_values() {
            let Ok((raw_name, reg_val)) = val_res else {
                continue;
            };
            let decoded = rot13(&raw_name).to_lowercase();
            let bytes = reg_val.bytes;
            if bytes.len() < 72 {
                continue;
            }

            let run_count = u32::from_le_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
            let ft = u64::from_le_bytes(bytes[60..68].try_into().unwrap_or([0; 8]));
            let last_used = filetime_to_local(ft);

            if run_count == 0 && last_used.is_none() {
                continue;
            }

            // Extract executable or shortcut stem
            let key_stem = Path::new(&decoded)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&decoded)
                .to_string();

            if key_stem.is_empty() {
                continue;
            }

            records
                .entry(key_stem)
                .and_modify(|existing| {
                    existing.run_count = existing.run_count.saturating_add(run_count);
                    if let Some(lu) = last_used {
                        if existing.last_used.map(|e| lu > e).unwrap_or(true) {
                            existing.last_used = Some(lu);
                        }
                    }
                })
                .or_insert(UsageRecord {
                    run_count,
                    last_used,
                    source: "UserAssist",
                });
        }
    }

    records
}

fn collect_prefetch() -> HashMap<String, DateTime<Local>> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir(r"C:\Windows\Prefetch") else {
        return map;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("pf") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        // Format: APPNAME.EXE-HASH.pf
        let exe_part = stem.split('-').next().unwrap_or(stem).to_lowercase();
        let exe_stem = exe_part.strip_suffix(".exe").unwrap_or(&exe_part).to_string();
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                let dt = DateTime::<Local>::from(modified);
                map.entry(exe_stem)
                    .and_modify(|e| {
                        if dt > *e {
                            *e = dt;
                        }
                    })
                    .or_insert(dt);
            }
        }
    }

    map
}

fn normalize_tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .map(|t| t.to_string())
        .collect()
}

fn extract_exe_stem(display_icon: &str) -> Option<String> {
    let cleaned = display_icon.trim().trim_matches('"');
    let path_part = cleaned.split(',').next().unwrap_or(cleaned).trim();
    let path = Path::new(path_part);
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false)
    {
        return path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_lowercase());
    }
    None
}

fn folder_size_shallow(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten().take(400) {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

pub fn scan_installed_apps() -> Vec<InstalledApp> {
    let user_assist = collect_user_assist();
    let prefetch = collect_prefetch();
    let now = Local::now();
    let thirty_days_ago = now - Duration::days(30);

    let roots = [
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

    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut apps: Vec<InstalledApp> = Vec::new();

    for (hive, subkey_path) in roots {
        let root_key = RegKey::predef(hive);
        let Ok(uninstall_key) = root_key.open_subkey_with_flags(subkey_path, KEY_READ) else {
            continue;
        };

        for key_name_res in uninstall_key.enum_keys() {
            let Ok(key_name) = key_name_res else { continue };
            let Ok(app_key) = uninstall_key.open_subkey_with_flags(&key_name, KEY_READ) else {
                continue;
            };

            let sys_comp: u32 = app_key.get_value("SystemComponent").unwrap_or(0);
            if sys_comp == 1 {
                continue;
            }
            if app_key.get_value::<String, _>("ParentKeyName").is_ok() {
                continue;
            }

            let Ok(name) = app_key.get_value::<String, _>("DisplayName") else {
                continue;
            };
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }

            let version: String = app_key.get_value("DisplayVersion").unwrap_or_default();
            if !seen.insert((name.to_lowercase(), version.clone())) {
                continue;
            }

            let publisher: String = app_key.get_value("Publisher").unwrap_or_default();
            let install_date: Option<String> = app_key.get_value("InstallDate").ok();
            let uninstall_string: Option<String> = app_key
                .get_value::<String, _>("UninstallString")
                .ok()
                .or_else(|| app_key.get_value::<String, _>("QuietUninstallString").ok());

            let install_location: Option<PathBuf> = app_key
                .get_value::<String, _>("InstallLocation")
                .ok()
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.exists());

            // EstimatedSize in Registry is in KB
            let reg_size_kb: u32 = app_key.get_value("EstimatedSize").unwrap_or(0);
            let mut estimated_size_bytes = (reg_size_kb as u64) * 1024;
            if estimated_size_bytes == 0 {
                if let Some(ref loc) = install_location {
                    estimated_size_bytes = folder_size_shallow(loc);
                }
            }

            let display_icon: String = app_key.get_value("DisplayIcon").unwrap_or_default();
            let exe_stem = extract_exe_stem(&display_icon);
            let name_tokens = normalize_tokens(&name);

            // Match usage signals
            let mut run_count = 0u32;
            let mut last_used: Option<DateTime<Local>> = None;
            let mut usage_source = String::from("No activity recorded");

            if let Some(ref stem) = exe_stem {
                if let Some(rec) = user_assist.get(stem) {
                    run_count = rec.run_count;
                    last_used = rec.last_used;
                    usage_source = rec.source.to_string();
                }
                if let Some(pf_dt) = prefetch.get(stem) {
                    if last_used.map(|lu| *pf_dt > lu).unwrap_or(true) {
                        last_used = Some(*pf_dt);
                        usage_source = "Prefetch".to_string();
                    }
                }
            }

            // Token fallback against UserAssist & Prefetch
            if last_used.is_none() && run_count == 0 {
                for (ua_key, rec) in &user_assist {
                    if name_tokens.iter().any(|t| ua_key == t || (t.len() >= 5 && ua_key.contains(t))) {
                        run_count = rec.run_count;
                        last_used = rec.last_used;
                        usage_source = "UserAssist (matched)".to_string();
                        break;
                    }
                }
            }

            if last_used.is_none() {
                for (pf_key, pf_dt) in &prefetch {
                    if name_tokens.iter().any(|t| pf_key == t || (t.len() >= 5 && pf_key.contains(t))) {
                        last_used = Some(*pf_dt);
                        usage_source = "Prefetch (matched)".to_string();
                        break;
                    }
                }
            }

            let status = if let Some(lu) = last_used {
                if lu >= thirty_days_ago {
                    UsageStatus::Active
                } else {
                    UsageStatus::RarelyUsed
                }
            } else if run_count > 0 {
                UsageStatus::RarelyUsed
            } else {
                UsageStatus::NeverRecorded
            };

            let protected_reason =
                classify_app_safety(&name, &publisher, install_location.as_deref())
                    .map(str::to_string);

            let icon_path = display_icon.rsplit_once(',')
                .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
                .map_or(display_icon.as_str(), |(path, _)| path)
                .trim().trim_matches('"');
            let icon_path = PathBuf::from(icon_path);
            let icon_path = icon_path.is_absolute().then_some(icon_path);
            apps.push(InstalledApp {
                icon_path,
                name,
                publisher,
                version,
                estimated_size_bytes,
                install_location,
                uninstall_string,
                install_date,
                run_count,
                last_used,
                usage_source,
                status,
                protected_reason,
            });
        }
    }

    // Sort: Unused/RarelyUsed first, then largest size first
    apps.sort_by(|a, b| {
        a.status
            .cmp(&b.status)
            .then_with(|| b.estimated_size_bytes.cmp(&a.estimated_size_bytes))
    });

    apps
}
