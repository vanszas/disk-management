use crate::models::{format_bytes, BackgroundItem, FolderSize, ScanMessage, StartupApp};
use crate::safety::{classify_path_safety, PathSafety};
use crate::scanner::{apps, drives, duplicates, junk, network, ram, services, startup};
use rayon::prelude::*;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

static ACTION_CANCEL: AtomicBool = AtomicBool::new(false);

pub fn request_action_cancel() {
    ACTION_CANCEL.store(true, Ordering::Relaxed);
}

pub fn clear_action_cancel() {
    ACTION_CANCEL.store(false, Ordering::Relaxed);
}

#[inline]
fn is_action_cancelled() -> bool {
    ACTION_CANCEL.load(Ordering::Relaxed)
}

pub fn query_recycle_bin() -> (u64, u64) {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
    if hr == 0 {
        (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
    } else {
        (0, 0)
    }
}

pub fn open_recycle_bin() {
    let _ = Command::new("explorer.exe")
        .arg("shell:RecycleBinFolder")
        .spawn();
}

pub fn pick_folder_dialog() -> Option<PathBuf> {
    let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.ShowNewFolderButton = $false; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.SelectedPath) }";
    let out = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", ps])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

pub fn pick_file_dialog() -> Option<PathBuf> {
    let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; if ($d.ShowDialog() -eq 'OK') { [Console]::Out.Write($d.FileName) }";
    let out = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", ps])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

pub fn spawn_pick_folder(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        if let Some(path) = pick_folder_dialog() {
            let _ = tx.send(ScanMessage::FolderPicked(path));
            ctx.request_repaint();
        }
    });
}

pub fn open_in_explorer(path: &Path) {
    let _ = reveal_in_explorer(path);
}

pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let metadata = path.metadata().map_err(|err| format!("{}: {err}", path.display()))?;
    if metadata.is_dir() {
        return open_with_default_app(path);
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = unsafe {
        let item = ILCreateFromPathW(windows::core::PCWSTR(wide.as_ptr()));
        if item.is_null() {
            Err(format!("Explorer could not locate {}", path.display()))
        } else {
            let result = SHOpenFolderAndSelectItems(item, None, 0)
                .map_err(|err| format!("Explorer could not select {}: {err}", path.display()));
            ILFree(Some(item));
            result
        }
    };
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

pub fn open_with_default_app(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        Err(format!("Windows could not open {} (ShellExecute code {})", path.display(), res as isize))
    } else {
        Ok(())
    }
}

/// Opens the native Windows "Open with" app chooser dialog for the target file.
pub fn open_with_app_chooser(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    let rundll = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| root.join(r"System32\rundll32.exe"))
        .filter(|candidate| candidate.exists())
        .unwrap_or_else(|| PathBuf::from("rundll32.exe"));
    Command::new(rundll)
        .raw_arg(format!("shell32.dll,OpenAs_RunDLL {}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed opening Windows app chooser: {e}"))
}

pub fn measure_dir_size(path: &Path) -> (u64, u64) {
    junk::dir_size_safe(path)
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return; }
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    clear_readonly_recursive(&entry.path());
                }
            }
        }
    }
}

fn remove_allowlisted_entry(p: &Path) -> Result<(), ()> {
    if trash::delete(p).is_ok() && !p.exists() {
        return Ok(());
    }
    clear_readonly_recursive(p);
    let res = if p.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    };
    if res.is_ok() && !p.exists() {
        Ok(())
    } else {
        Err(())
    }
}

pub fn clean_cache_or_bloat_dir(dir: &Path, is_dev_bloat: bool) -> Result<(u64, u64, u64), String> {
    clean_cache_or_bloat_dir_with_progress(dir, is_dev_bloat, |_, _, _| {})
}

pub fn clean_cache_or_bloat_dir_with_progress<F>(
    dir: &Path,
    is_dev_bloat: bool,
    mut on_progress: F,
) -> Result<(u64, u64, u64), String>
where
    F: FnMut(usize, usize, &str),
{
    if crate::storage::user_protected(dir, true) {
        return Err("Folder contains protected data".into());
    }
    if !dir.exists() {
        return Ok((0, 0, 0));
    }
    let canonical = dir.canonicalize().map_err(|err| err.to_string())?;
    if crate::storage::normalized(dir) != crate::storage::normalized(&canonical) {
        return Err("Redirected cache directory".into());
    }
    if crate::scanner::build_cache::matches_root(dir) {
        let (deleted, skipped, _) = crate::scanner::build_cache::clean(dir, std::time::SystemTime::now(), |_| true)?;
        return Ok((deleted, skipped, if skipped == 0 { 0 } else { measure_dir_size(dir).0 }));
    }
    if classify_path_safety(dir) != PathSafety::AllowedCache {
        return Err(
            "Blocked for safety: Directory is not an allowlisted cache folder".to_string(),
        );
    }

    if is_dev_bloat {
        on_progress(0, 1, "removing folder");
        if trash::delete(dir).is_ok() && !dir.exists() {
            return Ok((1, 0, 0));
        }
        clear_readonly_recursive(dir);
        if fs::remove_dir_all(dir).is_ok() && !dir.exists() {
            return Ok((1, 0, 0));
        }
    }

    let entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("Cannot read directory: {e}"))?
        .flatten()
        .map(|e| e.path())
        .collect();
    let total = entries.len();
    let mut deleted = 0u64;
    let mut locked = 0u64;
    let mut last_emit = std::time::Instant::now();

    for (idx, p) in entries.into_iter().enumerate() {
        if is_action_cancelled() {
            break;
        }
        if idx == 0 || idx + 1 == total || last_emit.elapsed().as_millis() >= 120 {
            let name = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            on_progress(idx + 1, total, &name);
            last_emit = std::time::Instant::now();
        }
        if matches!(classify_path_safety(&p), PathSafety::ProtectedSystem(_)) {
            locked += 1;
            continue;
        }
        match remove_allowlisted_entry(&p) {
            Ok(_) => deleted += 1,
            Err(_) => locked += 1,
        }
    }

    if is_dev_bloat && dir.exists() {
        let _ = fs::remove_dir(dir);
    }

    let (remaining_bytes, _) = measure_dir_size(dir);
    Ok((deleted, locked, remaining_bytes))
}

fn validate_recycle_folder(path: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;

    let mut folders = vec![path.to_owned()];
    while let Some(folder) = folders.pop() {
        for item in std::fs::read_dir(&folder).map_err(|e| format!("Could not inspect {}: {e}", folder.display()))? {
            let item = item.map_err(|e| format!("Could not inspect {}: {e}", folder.display()))?;
            let child = item.path();
            let metadata = std::fs::symlink_metadata(&child)
                .map_err(|e| format!("Could not inspect {}: {e}", child.display()))?;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err(format!("Folder contains a redirected item: {}", child.display()));
            }
            if let Some(reason) = crate::safety::classify_path_safety(&child).protected_reason() {
                return Err(format!("Folder contains a protected item: {} ({reason})", child.display()));
            }
            if metadata.is_dir() {
                folders.push(child);
            }
        }
    }
    Ok(())
}

pub fn move_to_recycle_bin(path: &Path) -> Result<u64, String> {
    if crate::storage::user_protected(path, path.is_dir()) {
        return Err("Path contains protected data".into());
    }
    use std::os::windows::fs::MetadataExt;

    let metadata = fs::symlink_metadata(path).map_err(|err| err.to_string())?;
    if path.parent().is_none() || metadata.file_attributes() & 0x400 != 0 {
        return Err("Drive roots and redirected items cannot be recycled".into());
    }
    let canonical = path.canonicalize().map_err(|err| err.to_string())?;
    if !crate::storage::local_volume(&canonical) {
        return Err("Only items on local drives can be recycled".into());
    }
    if crate::storage::normalized(path) != crate::storage::normalized(&canonical) {
        return Err("Redirected path".into());
    }
    let safety = classify_path_safety(&canonical);
    if let PathSafety::ProtectedSystem(reason) = safety {
        return Err(format!("Blocked for safety: {reason}"));
    }

    let size = if metadata.is_dir() {
        validate_recycle_folder(&canonical)?;
        measure_dir_size(path).0
    } else {
        fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    };

    trash::delete(path).map_err(|err| format!("Failed to move to Recycle Bin: {err}"))?;

    if path.exists() {
        return Err("Item could not be deleted (file may be locked or require admin)".to_string());
    }

    Ok(size)
}

fn parse_uninstall_command(cmd: &str) -> Option<(String, String)> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (exe, mut args) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_quote) = rest.find('"') {
            let exe = rest[..end_quote].trim().to_string();
            let args = rest[end_quote + 1..].trim().to_string();
            (exe, args)
        } else {
            (trimmed.trim_matches('"').to_string(), String::new())
        }
    } else {
        let lower = trimmed.to_lowercase();
        if let Some(idx) = lower.find(".exe") {
            let split_at = idx + 4;
            let exe = trimmed[..split_at].trim().to_string();
            let args = trimmed[split_at..].trim().to_string();
            (exe, args)
        } else if let Some(space) = trimmed.find(char::is_whitespace) {
            (
                trimmed[..space].trim().to_string(),
                trimmed[space + 1..].trim().to_string(),
            )
        } else {
            (trimmed.to_string(), String::new())
        }
    };

    if exe.to_lowercase().contains("msiexec") {
        args = args.replace("/I{", "/X{").replace("/i{", "/X{");
    }

    Some((exe, args))
}

fn run_elevated_powershell(exe: &str, args: &str) -> Result<(), String> {
    let exe_esc = exe.replace('\'', "''");
    let script = if args.trim().is_empty() {
        format!("Start-Process -FilePath '{exe_esc}' -Verb RunAs -Wait")
    } else {
        let args_esc = args.trim().replace('\'', "''");
        format!(
            "Start-Process -FilePath '{exe_esc}' -ArgumentList '{args_esc}' -Verb RunAs -Wait"
        )
    };

    let status = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .map_err(|e| format!("Failed to launch elevated uninstaller: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("Uninstaller exited with status: {status}"))
    }
}

pub fn run_uninstaller_command(uninstall_cmd: &str) -> Result<(), String> {
    let (exe, args) =
        parse_uninstall_command(uninstall_cmd).ok_or_else(|| "Empty uninstall command".to_string())?;

    let mut command = Command::new(&exe);
    if !args.trim().is_empty() {
        command.raw_arg(args.trim());
    }

    match command.status() {
        Ok(status) => {
            if status.success() {
                Ok(())
            } else {
                Err(format!("Uninstaller exited with code {:?}", status.code()))
            }
        }
        Err(e) if e.raw_os_error() == Some(740) => run_elevated_powershell(&exe, &args),
        Err(_) => run_elevated_powershell(&exe, &args),
    }
}

pub fn spawn_junk_cleanup(
    targets: Vec<(PathBuf, bool, u64)>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    clear_action_cancel();
    thread::spawn(move || {
        let mut total_deleted = 0u64;
        let mut total_locked = 0u64;
        let mut total_freed = 0u64;
        let mut first_err: Option<String> = None;
        let num_targets = targets.len();
        let mut updated_junk = Vec::with_capacity(num_targets);

        for (target_idx, (path, is_dev_bloat, old_bytes)) in targets.into_iter().enumerate() {
            if is_action_cancelled() {
                break;
            }
            let folder_label = path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            let freed_so_far = total_freed;
            let base_pct = ((target_idx as f32 / num_targets.max(1) as f32) * 98.0) as u8;
            let _ = tx.send(ScanMessage::ActionProgress {
                percent: base_pct.clamp(1, 98),
                detail: format!(
                    "Cleaning [{}/{}] {folder_label} ({}) · freed {}...",
                    target_idx + 1,
                    num_targets,
                    format_bytes(old_bytes),
                    format_bytes(freed_so_far)
                ),
            });
            ctx.request_repaint();

            let drive = crate::storage::drive_letter(&path);
            let before = drive.as_deref().and_then(crate::storage::free);
            let result = clean_cache_or_bloat_dir_with_progress(
                &path,
                is_dev_bloat,
                |done, total, item_name| {
                    let frac = (target_idx as f32 + (done as f32 / total.max(1) as f32))
                        / num_targets.max(1) as f32;
                    let pct = (frac * 98.0).round().clamp(1.0, 99.0) as u8;
                    let _ = tx.send(ScanMessage::ActionProgress {
                        percent: pct,
                        detail: format!(
                            "Cleaning [{}/{}] {folder_label}: {done}/{total} ({item_name}) · freed {}...",
                            target_idx + 1,
                            num_targets,
                            format_bytes(freed_so_far)
                        ),
                    });
                    ctx.request_repaint();
                },
            );
            let journal = crate::storage::record(&crate::storage::ActionRecord {
                at: chrono::Local::now(), action: "Clean cache".into(), path: path.clone(),
                destination: None, verified_digest: None,
                result: match &result {
                    Ok((deleted, locked, _)) => format!("{deleted} removed; {locked} skipped"),
                    Err(err) => err.clone(),
                },
                before, after: drive.as_deref().and_then(crate::storage::free),
            });
            if let Err(err) = journal {
                first_err.get_or_insert_with(|| format!("History unavailable: {err}"));
            }
            match result {
                Ok((deleted, locked, remaining_bytes)) => {
                    total_deleted += deleted;
                    total_locked += locked;
                    total_freed += old_bytes.saturating_sub(remaining_bytes);
                    let remaining_files = if remaining_bytes == 0 && !path.exists() {
                        0
                    } else if remaining_bytes == 0 {
                        locked
                    } else {
                        measure_dir_size(&path).1
                    };
                    updated_junk.push((path, remaining_bytes, remaining_files));
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    let (rem_b, rem_f) = measure_dir_size(&path);
                    updated_junk.push((path, rem_b, rem_f));
                }
            }
        }

        let updated_drives = drives::list_drives();
        let message = match first_err {
            Some(err) if total_deleted == 0 => err,
            Some(err) => format!(
                "Cleaned {total_deleted} items ({} removed from scan scope). {total_locked} skipped. {err}",
                format_bytes(total_freed)
            ),
            None => format!(
                "Cleaned {total_deleted} items ({} removed from scan scope, {total_locked} skipped).",
                format_bytes(total_freed)
            ),
        };

        let _ = tx.send(ScanMessage::ActionFinished {
            message,
            freed_bytes: total_freed,
            updated_drives,
            updated_junk: Some(updated_junk),
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_recycle_path(
    path: PathBuf,
    is_folder: bool,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());

        let drive = crate::storage::drive_letter(&path);
        let before = drive.as_deref().and_then(crate::storage::free);
        let outcome = if path.is_dir() == is_folder {
            move_to_recycle_bin(&path)
        } else {
            Err("Item changed since the scan. Scan again before recycling it.".into())
        };
        let after = drive.as_deref().and_then(crate::storage::free);
        let audit = crate::storage::record(&crate::storage::ActionRecord {
            at: chrono::Local::now(), action: "Remove item".into(), path: path.clone(),
            destination: None, verified_digest: None, before, after,
            result: match &outcome { Ok(_) => "Removed from original location".into(), Err(err) => err.clone() },
        });
        let notice = audit.err().map(|err| format!(" · History unavailable: {err}")).unwrap_or_default();
        match outcome {
            Ok(freed) => {
                let updated_drives = drives::list_drives();
                let (removed_file, removed_folder) = if is_folder {
                    (None, Some(path))
                } else {
                    (Some(path), None)
                };
                let _ = tx.send(ScanMessage::ActionFinished {
                    message: format!("Removed {name} from its original location ({}).{notice}", format_bytes(freed)),
                    freed_bytes: freed,
                    updated_drives,
                    updated_junk: None,
                    removed_file,
                    removed_folder,
                    updated_apps: None,
                });
            }
            Err(err) => {
                let updated_drives = drives::list_drives();
                let _ = tx.send(ScanMessage::ActionFinished {
                    message: format!("{err}{notice}"),
                    freed_bytes: 0,
                    updated_drives,
                    updated_junk: None,
                    removed_file: None,
                    removed_folder: None,
                    updated_apps: None,
                });
            }
        }
        ctx.request_repaint();
    });
}

pub fn spawn_uninstall_app(
    app_name: String,
    uninstall_cmd: String,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let result = run_uninstaller_command(&uninstall_cmd);
        let updated_apps = apps::scan_installed_apps();
        let updated_drives = drives::list_drives();

        let still_present = updated_apps
            .iter()
            .any(|a| a.name.eq_ignore_ascii_case(&app_name));

        let message = match result {
            Ok(_) if !still_present => format!("Uninstalled {app_name} and refreshed app list."),
            Ok(_) => format!(
                "Uninstaller for {app_name} finished (click Refresh if its background helper is still completing)."
            ),
            Err(err) => format!("Uninstall for {app_name}: {err}"),
        };

        let _ = tx.send(ScanMessage::ActionFinished {
            message,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: Some(updated_apps),
        });
        ctx.request_repaint();
    });
}

pub fn spawn_refresh_apps(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let updated_apps = apps::scan_installed_apps();
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::ActionFinished {
            message: format!("Refreshed installed applications ({} entries).", updated_apps.len()),
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: Some(updated_apps),
        });
        ctx.request_repaint();
    });
}

pub fn spawn_ram_refresh(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let snap = ram::capture_ram_snapshot();
        let _ = tx.send(ScanMessage::RamUpdated(snap));
        ctx.request_repaint();
    });
}

pub fn spawn_end_process(pid: u32, name: String, tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let msg = match ram::terminate_process_safe(pid, &name) {
            Ok(_) => {
                thread::sleep(std::time::Duration::from_millis(250));
                format!("Ended process {name} (PID {pid}).")
            }
            Err(e) => e,
        };
        let snap = ram::capture_ram_snapshot();
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::RamUpdated(snap));
        let _ = tx.send(ScanMessage::ActionFinished {
            message: msg,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_startup_refresh(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let list = startup::list_startup_apps();
        let _ = tx.send(ScanMessage::StartupUpdated(list));
        ctx.request_repaint();
    });
}

pub fn spawn_toggle_startup(
    app: StartupApp,
    enable: bool,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let action_word = if enable { "Enabled" } else { "Disabled" };
        let msg = match startup::set_startup_enabled(&app, enable) {
            Ok(_) => format!("{action_word} startup for {}.", app.name),
            Err(e) => e,
        };
        let list = startup::list_startup_apps();
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::StartupUpdated(list));
        let _ = tx.send(ScanMessage::ActionFinished {
            message: msg,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_drill_folder(dir: PathBuf, tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let Ok(entries) = fs::read_dir(&dir) else {
            return;
        };
        let subdirs: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.is_dir() { Some(p) } else { None }
            })
            .collect();

        let total_sub = subdirs.len().max(1);
        let done_sub = std::sync::atomic::AtomicUsize::new(0);
        let _ = tx.send(ScanMessage::ActionProgress {
            percent: 5,
            detail: format!("Inspecting {} (0/{total_sub} subfolders)...", dir.display()),
        });
        ctx.request_repaint();

        let mut folders: Vec<FolderSize> = subdirs
            .into_par_iter()
            .map(|p| {
                let (size_bytes, file_count) = junk::dir_size_safe(&p);
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.display().to_string());
                let done = done_sub.fetch_add(1, Ordering::Relaxed) + 1;
                if done == total_sub || done % 2 == 0 {
                    let pct = (5.0 + 93.0 * (done as f32 / total_sub as f32)).clamp(5.0, 98.0) as u8;
                    let _ = tx.send(ScanMessage::ActionProgress {
                        percent: pct,
                        detail: format!("Inspecting {done}/{total_sub}: {name}"),
                    });
                    ctx.request_repaint();
                }
                FolderSize {
                    name,
                    path: p,
                    size_bytes,
                    file_count,
                }
            })
            .collect();

        folders.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
        let _ = tx.send(ScanMessage::DrillReady { path: dir, folders });
        ctx.request_repaint();
    });
}

pub fn spawn_find_duplicates(
    roots: Vec<PathBuf>,
    min_size_mb: u64,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let groups = duplicates::find_duplicates(
            &roots,
            min_size_mb * 1024 * 1024,
            &cancel,
            |progress, msg| {
                let _ = tx.send(ScanMessage::DuplicatesProgress {
                    progress,
                    detail: msg.to_string(),
                });
                ctx.request_repaint();
            },
        );
        let _ = tx.send(ScanMessage::DuplicatesReady(groups));
        ctx.request_repaint();
    });
}

pub fn spawn_batch_recycle(
    paths: Vec<PathBuf>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    clear_action_cancel();
    thread::spawn(move || {
        let mut total_freed = 0u64;
        let mut deleted = 0u64;
        let mut failed = 0u64;
        let total = paths.len();
        let mut last_emit = std::time::Instant::now();
        for (idx, p) in paths.into_iter().enumerate() {
            if is_action_cancelled() {
                break;
            }
            if idx == 0 || idx + 1 == total || last_emit.elapsed().as_millis() >= 120 {
                let pct = (((idx + 1) as f32 / total.max(1) as f32) * 99.0).round().clamp(1.0, 99.0) as u8;
                let _ = tx.send(ScanMessage::ActionProgress {
                    percent: pct,
                    detail: format!(
                        "Recycling duplicate {}/{} (freed {})...",
                        idx + 1,
                        total,
                        format_bytes(total_freed)
                    ),
                });
                ctx.request_repaint();
                last_emit = std::time::Instant::now();
            }
            match move_to_recycle_bin(&p) {
                Ok(freed) => {
                    total_freed += freed;
                    deleted += 1;
                }
                Err(_) => {
                    failed += 1;
                }
            }
        }
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::ActionFinished {
            message: format!(
                "Recycled {deleted} duplicate files (freed {}, {failed} failed/protected).",
                format_bytes(total_freed)
            ),
            freed_bytes: total_freed,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_background_refresh(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let items = services::list_background_items();
        let _ = tx.send(ScanMessage::BackgroundReady(items));
        ctx.request_repaint();
    });
}

pub fn spawn_toggle_background(
    item: BackgroundItem,
    enable: bool,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let action_word = if enable { "Enabled" } else { "Disabled/Manual" };
        let msg = match services::toggle_background_item(&item, enable) {
            Ok(_) => format!("{action_word}: {}.", item.display_name),
            Err(e) => e,
        };
        let items = services::list_background_items();
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::BackgroundReady(items));
        let _ = tx.send(ScanMessage::ActionFinished {
            message: msg,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_focus_reclaim(
    targets: Vec<(u32, String)>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    spawn_focus_reclaim_with_profile(
        crate::scanner::focus_profiles::FocusProfile::Standard,
        targets,
        tx,
        ctx,
    );
}

pub fn spawn_focus_reclaim_with_profile(
    profile: crate::scanner::focus_profiles::FocusProfile,
    targets: Vec<(u32, String)>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let (stats, snap) = crate::scanner::focus_profiles::run_reclaim(profile, targets);
        let updated_drives = drives::list_drives();
        let label = profile.label();
        let msg = if stats.trimmed > 0 {
            format!(
                "{label}: closed {} procs, trimmed {} working sets, freed ~{} RAM ({} skipped).",
                stats.closed,
                stats.trimmed,
                format_bytes(stats.freed_bytes),
                stats.failed
            )
        } else if stats.freed_bytes > 0 {
            format!(
                "{label}: closed {} processes, freed ~{} RAM ({} skipped).",
                stats.closed,
                format_bytes(stats.freed_bytes),
                stats.failed
            )
        } else {
            format!(
                "{label}: closed {} processes ({} skipped).",
                stats.closed, stats.failed
            )
        };

        let _ = tx.send(ScanMessage::RamUpdated(snap));
        let _ = tx.send(ScanMessage::ActionFinished {
            message: msg,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_net_refresh(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let snap = network::capture_net_snapshot();
        let _ = tx.send(ScanMessage::NetUpdated(snap));
        ctx.request_repaint();
    });
}

pub fn spawn_flush_dns(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let msg = match network::flush_dns_cache() {
            Ok(m) => m,
            Err(e) => e,
        };
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::ActionFinished {
            message: msg,
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_trim_ram(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        let (count, freed) = ram::trim_idle_working_sets();
        let snap = ram::capture_ram_snapshot();
        let updated_drives = drives::list_drives();
        let _ = tx.send(ScanMessage::RamUpdated(snap));
        let _ = tx.send(ScanMessage::ActionFinished {
            message: format!(
                "Trimmed working sets on {count} user processes (reclaimed ~{}).",
                format_bytes(freed)
            ),
            freed_bytes: 0,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_smart_clean(
    junk_targets: Vec<(PathBuf, u64)>,
    temp_files: Vec<PathBuf>,
    tx: Sender<ScanMessage>,
    ctx: egui::Context,
) {
    clear_action_cancel();
    thread::spawn(move || {
        let mut total_freed = 0u64;
        let mut deleted_items = 0u64;
        let mut locked_items = 0u64;
        let num_junk = junk_targets.len();
        let num_temp = temp_files.len();
        let mut updated_junk_entries: Vec<(PathBuf, u64, u64)> = Vec::with_capacity(num_junk);

        for (idx, (dir, before_size)) in junk_targets.into_iter().enumerate() {
            if is_action_cancelled() {
                break;
            }
            let label = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| dir.display().to_string());
            let freed_so_far = total_freed;
            let junk_share = if num_temp > 0 { 85.0 } else { 98.0 };
            let pct_base = ((idx as f32 / num_junk.max(1) as f32) * junk_share)
                .round()
                .clamp(1.0, 98.0) as u8;
            let _ = tx.send(ScanMessage::ActionProgress {
                percent: pct_base,
                detail: format!(
                    "Smart Clean [{}/{}] {label} · freed {}...",
                    idx + 1,
                    num_junk.max(1),
                    format_bytes(freed_so_far)
                ),
            });
            ctx.request_repaint();

            match clean_cache_or_bloat_dir_with_progress(&dir, false, |done, total, item| {
                let frac = (idx as f32 + (done as f32 / total.max(1) as f32)) / num_junk.max(1) as f32;
                let pct = (frac * junk_share).round().clamp(1.0, 98.0) as u8;
                let _ = tx.send(ScanMessage::ActionProgress {
                    percent: pct,
                    detail: format!(
                        "Smart Clean [{}/{}] {label}: {done}/{total} ({item}) · freed {}...",
                        idx + 1,
                        num_junk.max(1),
                        format_bytes(freed_so_far)
                    ),
                });
                ctx.request_repaint();
            }) {
                Ok((deleted, locked, _)) => {
                    deleted_items += deleted;
                    locked_items += locked;
                    let (rem_bytes, rem_files) = measure_dir_size(&dir);
                    total_freed = total_freed.saturating_add(before_size.saturating_sub(rem_bytes));
                    updated_junk_entries.push((dir, rem_bytes, rem_files));
                }
                Err(_) => {
                    locked_items += 1;
                }
            }
        }

        let mut last_emit = std::time::Instant::now();
        for (idx, file) in temp_files.into_iter().enumerate() {
            if is_action_cancelled() {
                break;
            }
            if idx == 0 || idx + 1 == num_temp || last_emit.elapsed().as_millis() >= 120 {
                let temp_base = if num_junk > 0 { 85.0 } else { 2.0 };
                let span = 99.0 - temp_base;
                let pct = (temp_base + ((idx + 1) as f32 / num_temp.max(1) as f32) * span)
                    .round()
                    .clamp(1.0, 99.0) as u8;
                let _ = tx.send(ScanMessage::ActionProgress {
                    percent: pct,
                    detail: format!(
                        "Smart Clean: recycling stale temp {}/{} · freed {}...",
                        idx + 1,
                        num_temp,
                        format_bytes(total_freed)
                    ),
                });
                ctx.request_repaint();
                last_emit = std::time::Instant::now();
            }
            match move_to_recycle_bin(&file) {
                Ok(freed) => {
                    deleted_items += 1;
                    total_freed = total_freed.saturating_add(freed);
                }
                Err(_) => {
                    locked_items += 1;
                }
            }
        }

        let stopped = is_action_cancelled();
        let updated_drives = drives::list_drives();
        let prefix = if stopped {
            "Smart Clean stopped"
        } else {
            "Smart Clean finished"
        };
        let _ = tx.send(ScanMessage::ActionFinished {
            message: format!(
                "{prefix}: freed {} ({deleted_items} items cleaned, {locked_items} skipped/locked).",
                format_bytes(total_freed)
            ),
            freed_bytes: total_freed,
            updated_drives,
            updated_junk: Some(updated_junk_entries),
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

pub fn spawn_empty_recycle_bin(tx: Sender<ScanMessage>, ctx: egui::Context) {
    thread::spawn(move || {
        use windows_sys::Win32::UI::Shell::{
            SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
        };
        let (before_bytes, before_items) = query_recycle_bin();
        let _ = tx.send(ScanMessage::ActionProgress {
            percent: 35,
            detail: format!(
                "Emptying Recycle Bin ({}, {before_items} items)...",
                format_bytes(before_bytes)
            ),
        });
        ctx.request_repaint();

        let hr = unsafe {
            SHEmptyRecycleBinW(
                std::ptr::null_mut(),
                std::ptr::null(),
                SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
            )
        };
        let _ = tx.send(ScanMessage::ActionProgress {
            percent: 90,
            detail: "Refreshing drive free space...".to_string(),
        });
        ctx.request_repaint();
        let (after_bytes, _) = query_recycle_bin();
        let freed = before_bytes.saturating_sub(after_bytes);
        let updated_drives = drives::list_drives();
        let message = if hr == 0 {
            format!(
                "Recycle Bin emptied (freed {}, {before_items} items permanently removed).",
                format_bytes(freed)
            )
        } else {
            format!("Recycle Bin cleanup returned status 0x{:08X}.", hr as u32)
        };

        let _ = tx.send(ScanMessage::ActionFinished {
            message,
            freed_bytes: freed,
            updated_drives,
            updated_junk: None,
            removed_file: None,
            removed_folder: None,
            updated_apps: None,
        });
        ctx.request_repaint();
    });
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchdogCleanReport {
    pub cleaned_targets: usize,
    pub deleted_items: u64,
    pub freed_bytes: u64,
    pub skipped_targets: usize,
}

/// Validates that `dir` is safe for unattended watchdog cache cleaning.
///
/// Requires `PathSafety::AllowedCache` and `!user_protected`, and explicitly
/// rejects Dev Bloat folders, AI model caches, OS/Program directories, and user folders.
pub fn is_watchdog_eligible_dir(dir: &Path) -> bool {
    if !dir.is_absolute()
        || dir.parent().is_none()
        || crate::storage::user_protected(dir, true)
        || std::env::var_os("USERPROFILE").is_some_and(|profile| {
            let profile = PathBuf::from(profile);
            crate::storage::inside(&profile, dir)
                || ["Desktop", "Documents", "Downloads", "Pictures", "Videos", "Music"]
                    .iter()
                    .any(|folder| crate::storage::inside(dir, &profile.join(folder)))
        })
    {
        return false;
    }
    if classify_path_safety(dir) != PathSafety::AllowedCache {
        return false;
    }
    let norm = crate::storage::normalized(dir);
    let has_segment = |seg: &str| {
        norm.find(seg).is_some_and(|pos| {
            let end = pos + seg.len();
            end == norm.len() || norm.as_bytes().get(end) == Some(&b'\\')
        })
    };

    // Explicitly reject OS/system/program roots.
    if norm.starts_with(r"c:\windows")
        || norm.starts_with(r"c:\program files")
        || norm.starts_with(r"c:\programdata")
        || has_segment(r"\windows")
    {
        return false;
    }

    // Explicitly reject Dev Bloat, virtualization disks, and AI model weights.
    const BLOCKED_SUFFIXES: &[&str] = &[
        r"\node_modules",
        r"\target",
        r"\.venv",
        r"\venv",
        r"\deriveddatacache",
        r"\.ollama\models",
        r"\.cache\huggingface",
        r"\.cache\torch",
        r"\.nuget\packages",
        r"\.gradle\caches",
        r"\pnpm\store",
        r"\docker\wsl\disk",
    ];
    !BLOCKED_SUFFIXES.iter().any(|s| has_segment(s))
}

fn clean_stale_cache_entries(
    dir: &Path,
    cutoff: std::time::SystemTime,
    selected: impl Fn(&Path) -> bool,
) -> (u64, u64) {
    use std::os::windows::fs::MetadataExt;

    let mut folders = vec![dir.to_owned()];
    let mut deleted = 0u64;
    let mut bytes = 0u64;
    while let Some(folder) = folders.pop() {
        if !is_watchdog_eligible_dir(&folder)
            || !folder.canonicalize().is_ok_and(|real| {
                crate::storage::normalized(&folder) == crate::storage::normalized(&real)
            })
        {
            continue;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            if !selected(dir) {
                return (deleted, bytes);
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            if meta.is_dir() {
                folders.push(path);
            } else if meta.is_file()
                && meta.modified().is_ok_and(|modified| modified <= cutoff)
                && is_watchdog_eligible_dir(&path)
                && let Ok(safe) = crate::storage::safe_file(&path)
                && fs::remove_file(safe).is_ok()
            {
                deleted += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    (deleted, bytes)
}

pub fn run_watchdog_clean(cfg: &crate::storage::AutoCleanConfig) -> Result<WatchdogCleanReport, String> {
    let now_epoch = chrono::Local::now().timestamp();
    run_watchdog_clean_at(cfg, now_epoch, crate::storage::daily_target_selected)
}

pub fn run_watchdog_clean_at(
    cfg: &crate::storage::AutoCleanConfig,
    now_epoch: i64,
    selected: impl Fn(&Path) -> bool,
) -> Result<WatchdogCleanReport, String> {
    let now = chrono::DateTime::from_timestamp(now_epoch, 0)
        .ok_or("Invalid cleanup time")?
        .with_timezone(&chrono::Local);
    if !cfg.due(now, None) {
        return Err("Daily cleanup is not scheduled for this time or has no selected targets".into());
    }
    let cutoff = std::time::SystemTime::now()
        - std::time::Duration::from_secs(u64::from(cfg.max_cache_age_days.clamp(1, 365)) * 86_400);
    let candidates = cfg.target_allowlist.clone();

    let mut report = WatchdogCleanReport::default();
    for dir in candidates {
        if !dir.is_dir() {
            report.skipped_targets += 1;
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&dir) else {
            report.skipped_targets += 1;
            continue;
        };
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            report.skipped_targets += 1;
            continue;
        }
        let Ok(canonical) = dir.canonicalize() else {
            report.skipped_targets += 1;
            continue;
        };
        if !crate::storage::local_volume(&canonical)
            || crate::storage::normalized(&dir) != crate::storage::normalized(&canonical)
        {
            report.skipped_targets += 1;
            continue;
        }
        let (deleted, freed) = if crate::scanner::build_cache::matches_root(&dir) {
            let Ok((count, skipped, bytes)) = crate::scanner::build_cache::clean(&dir, cutoff, &selected) else {
                report.skipped_targets += 1;
                continue;
            };
            if skipped > 0 { report.skipped_targets += 1; }
            (count, bytes)
        } else if is_watchdog_eligible_dir(&dir) {
            clean_stale_cache_entries(&dir, cutoff, &selected)
        } else {
            report.skipped_targets += 1;
            continue;
        };
        if deleted > 0 {
            report.cleaned_targets += 1;
            report.deleted_items += deleted;
            report.freed_bytes = report.freed_bytes.saturating_add(freed);
            let _ = crate::storage::record(&crate::storage::ActionRecord {
                at: chrono::Local::now(),
                action: "Daily cleanup".into(),
                path: dir.clone(),
                destination: None,
                verified_digest: None,
                before: None,
                after: None,
                result: format!("Deleted {deleted} files · {} logical size", format_bytes(freed)),
            });
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_cleanup_does_not_remove_new_files_in_an_old_folder() -> std::io::Result<()> {
        use std::fs::FileTimes;
        use std::time::{Duration, SystemTime};

        let base = std::env::temp_dir().join(format!("dm-cleanup-test-{}", std::process::id()));
        fs::create_dir(&base)?;
        let result = (|| {
            let cache = base.join(r"AppData\Local\Temp");
            let subfolder = cache.join("old-folder");
            let project = cache.join("node_modules");
            fs::create_dir_all(&subfolder)?;
            fs::create_dir_all(&project)?;
            let fresh = subfolder.join("fresh.tmp");
            fs::write(&fresh, "keep")?;
            let past = SystemTime::now() - Duration::from_secs(86_400 * 10);
            let stale = subfolder.join("stale.tmp");
            let blocked = project.join("stale-project-file.tmp");
            for path in [&stale, &blocked] {
                fs::write(path, "old")?;
                fs::File::options().write(true).open(path)?
                    .set_times(FileTimes::new().set_modified(past))?;
            }
            let cutoff = SystemTime::now() - Duration::from_secs(86_400);
            assert_eq!(clean_stale_cache_entries(&cache, cutoff, |_| false), (0, 0));
            assert_eq!(clean_stale_cache_entries(&cache, cutoff, |_| true), (1, 3));
            assert!(!stale.exists());
            assert!(fresh.exists() && blocked.exists());
            Ok(())
        })();
        result.and(fs::remove_dir_all(base))
    }

    #[test]
    fn watchdog_guards_reject_disabled_cooldown_and_unsafe_paths() {
        let disabled = crate::storage::AutoCleanConfig::default();
        assert!(run_watchdog_clean_at(&disabled, 200_000, |_| true).is_err());

        let cooldown = crate::storage::AutoCleanConfig {
            enabled: true,
            last_run_epoch: 100_000,
            ..Default::default()
        };
        assert!(run_watchdog_clean_at(&cooldown, 100_000 + 3600, |_| true).is_err());

        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Windows\Temp")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Windows\System32")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Users\Test\Documents")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Projects\app\node_modules")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Projects\app\target")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Projects\app\.venv")));
        assert!(!is_watchdog_eligible_dir(Path::new(r"C:\Users\Test\.ollama\models")));
        assert!(is_watchdog_eligible_dir(Path::new(
            r"C:\Users\Test\AppData\Local\pip\Cache"
        )));
    }

    #[test]
    fn watchdog_skips_ineligible_allowlist_entries() {
        let cfg = crate::storage::AutoCleanConfig {
            enabled: true,
            permanent_cleanup_confirmed: true,
            last_run_epoch: 0,
            hour: 0,
            target_allowlist: vec![
                PathBuf::from(r"C:\Windows\Temp"),
                PathBuf::from(r"C:\Projects\repo\node_modules"),
                PathBuf::from(r"C:\Users\Anyone\Documents"),
            ],
            ..Default::default()
        };
        let report = run_watchdog_clean_at(&cfg, 200_000, |_| true).unwrap();
        assert_eq!(report.cleaned_targets, 0);
        assert_eq!(report.deleted_items, 0);
        assert_eq!(report.skipped_targets, 3);
    }
}
