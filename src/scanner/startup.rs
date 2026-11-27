use crate::models::{StartupApp, StartupScope};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY};
use winreg::{RegKey, RegValue};

fn classify_startup_safety(name: &str, command: &str) -> Option<&'static str> {
    let n = name.to_lowercase();
    let c = command.to_lowercase();
    if n.contains("securityhealth")
        || n.contains("windowsdefender")
        || c.contains("securityhealthsystray.exe")
        || c.contains("\\windows\\system32\\")
    {
        return Some("Windows Core Security / System Service");
    }
    if n.contains("rtkauduservice") || n.contains("realtek") {
        return Some("Hardware Audio Driver Service");
    }
    None
}

fn read_startup_approved(hive: winreg::HKEY, approved_subkey: &str, value_name: &str) -> bool {
    let root = RegKey::predef(hive);
    let Ok(key) = root.open_subkey_with_flags(approved_subkey, KEY_READ) else {
        return true;
    };
    let Ok(val) = key.get_raw_value(value_name) else {
        return true;
    };
    if let Some(&first_byte) = val.bytes.first() {
        // Windows StartupApproved: even (0x02, 0x06) = Enabled, odd (0x01, 0x03, 0x05) = Disabled
        (first_byte & 1) == 0
    } else {
        true
    }
}

pub fn list_startup_apps() -> Vec<StartupApp> {
    let mut list = Vec::new();

    let reg_sources = [
        (
            HKEY_CURRENT_USER,
            false,
            StartupScope::CurrentUser,
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            true,
            StartupScope::AllUsers,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
        ),
        (
            HKEY_LOCAL_MACHINE,
            true,
            StartupScope::AllUsers,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
        ),
    ];

    for (hive, is_hklm, scope, run_subkey, approved_subkey) in reg_sources {
        let root = RegKey::predef(hive);
        let Ok(run_key) = root.open_subkey_with_flags(run_subkey, KEY_READ) else {
            continue;
        };
        for val_res in run_key.enum_values() {
            let Ok((name, reg_val)) = val_res else {
                continue;
            };
            let command = String::from_utf8_lossy(
                &reg_val
                    .bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&w| w != 0)
                    .flat_map(|w| char::from_u32(w as u32))
                    .collect::<String>()
                    .into_bytes(),
            )
            .to_string();

            let cmd_clean = run_key
                .get_value::<String, _>(&name)
                .unwrap_or(command);

            let enabled = read_startup_approved(hive, approved_subkey, &name);
            let protected_reason = classify_startup_safety(&name, &cmd_clean).map(str::to_string);

            list.push(StartupApp {
                name,
                command: cmd_clean,
                scope,
                registry_subkey: run_subkey.to_string(),
                approved_subkey: approved_subkey.to_string(),
                is_hklm,
                enabled,
                protected_reason,
            });
        }
    }

    // Current User Startup Folder
    if let Some(app_data) = env::var_os("APPDATA") {
        let startup_dir = PathBuf::from(app_data)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        let approved_subkey =
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
        if let Ok(entries) = fs::read_dir(&startup_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if fname.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let enabled = read_startup_approved(HKEY_CURRENT_USER, approved_subkey, fname);
                let cmd_str = path.display().to_string();
                let protected_reason = classify_startup_safety(fname, &cmd_str).map(str::to_string);
                list.push(StartupApp {
                    name: fname.to_string(),
                    command: cmd_str,
                    scope: StartupScope::StartupFolder,
                    registry_subkey: startup_dir.display().to_string(),
                    approved_subkey: approved_subkey.to_string(),
                    is_hklm: false,
                    enabled,
                    protected_reason,
                });
            }
        }
    }

    // Enabled first, then alphabetical
    list.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    list
}

fn current_filetime_le() -> [u8; 8] {
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let filetime = (unix_secs + 11_644_473_600) * 10_000_000;
    filetime.to_le_bytes()
}

pub fn set_startup_enabled(app: &StartupApp, enabled: bool) -> Result<(), String> {
    if let Some(ref reason) = app.protected_reason {
        return Err(format!("Blocked for safety: {reason}"));
    }

    let mut bytes = [0u8; 12];
    if enabled {
        bytes[0] = 0x02;
    } else {
        bytes[0] = 0x03;
        let ft = current_filetime_le();
        bytes[4..12].copy_from_slice(&ft);
    }

    let hive = if app.is_hklm {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let root = RegKey::predef(hive);
    let direct = root
        .create_subkey_with_flags(&app.approved_subkey, KEY_SET_VALUE)
        .and_then(|(key, _)| {
            key.set_raw_value(
                &app.name,
                &RegValue {
                    bytes: bytes.to_vec().into(),
                    vtype: REG_BINARY,
                },
            )
        });

    if direct.is_ok() {
        return Ok(());
    }

    // Fallback: elevated reg.exe for HKLM entries
    let hive_prefix = if app.is_hklm { "HKLM" } else { "HKCU" };
    let hex_data: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    let full_key = format!(r"{hive_prefix}\{}", app.approved_subkey);
    let arg_list = format!(
        "add \"{}\" /v \"{}\" /t REG_BINARY /d {} /f",
        full_key.replace('"', "\\\""),
        app.name.replace('"', "\\\""),
        hex_data
    );
    let ps_cmd = format!(
        "Start-Process -FilePath 'reg.exe' -ArgumentList '{}' -Verb RunAs -Wait -WindowStyle Hidden",
        arg_list.replace('\'', "''")
    );

    let status = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .status()
        .map_err(|e| format!("Failed to update startup setting: {e}"))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("Failed to update startup setting (exit {status})."))
    }
}
