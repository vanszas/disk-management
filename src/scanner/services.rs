use crate::models::{BackgroundItem, BackgroundKind};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::process::Command;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

#[derive(Deserialize)]
struct PsTaskRow {
    #[serde(rename = "TaskPath")]
    task_path: String,
    #[serde(rename = "TaskName")]
    task_name: String,
    #[serde(rename = "State")]
    state: serde_json::Value,
    #[serde(rename = "Execute")]
    execute: Option<serde_json::Value>,
}

fn classify_service_safety(name: &str, display: &str, image_path: &str) -> Option<&'static str> {
    let combined = format!("{name} {display} {image_path}").to_lowercase();

    if combined.contains("\\windows\\system32\\")
        || combined.contains("\\windows\\syswow64\\")
        || combined.contains("\\windows\\servicing\\")
        || combined.contains("%systemroot%\\system32\\")
        || combined.contains("%systemroot%\\syswow64\\")
        || combined.contains("svchost.exe")
        || image_path.to_lowercase().starts_with("system32\\")
    {
        return Some("Windows Core System Service");
    }

    if combined.contains("defender")
        || combined.contains("msmpeng")
        || combined.contains("windefend")
        || combined.contains("security")
        || combined.contains("mpssvc")
        || combined.contains("wuauserv")
        || combined.contains("dhcp")
        || combined.contains("dnscache")
        || combined.contains("audiosrv")
        || combined.contains("driverstore")
        || combined.contains("nvidia")
        || combined.contains("nvdisplay")
        || combined.contains("amd")
        || combined.contains("intel")
        || combined.contains("realtek")
        || combined.contains("rtkaudu")
    {
        return Some("Critical Driver / Core Security Service");
    }

    None
}

fn classify_task_safety(task_path: &str, task_name: &str) -> Option<&'static str> {
    let p = task_path.to_lowercase();
    let n = task_name.to_lowercase();
    if p.starts_with("\\microsoft\\windows\\") || n.contains("defender") {
        return Some("Windows Core Scheduled Task");
    }
    None
}

fn collect_third_party_services() -> Vec<BackgroundItem> {
    let mut items = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(services_key) =
        hklm.open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ)
    else {
        return items;
    };

    for svc_name_res in services_key.enum_keys() {
        let Ok(svc_name) = svc_name_res else {
            continue;
        };
        let Ok(svc_key) = services_key.open_subkey_with_flags(&svc_name, KEY_READ) else {
            continue;
        };

        let svc_type: u32 = svc_key.get_value("Type").unwrap_or(0);
        // 16 = WIN32_OWN_PROCESS, 32 = WIN32_SHARE_PROCESS; skip kernel drivers (1, 2)
        if svc_type < 16 {
            continue;
        }

        let start: u32 = svc_key.get_value("Start").unwrap_or(3);
        let image_path: String = svc_key.get_value("ImagePath").unwrap_or_default();
        if image_path.is_empty() {
            continue;
        }

        let display_name: String = svc_key
            .get_value("DisplayName")
            .unwrap_or_else(|_| svc_name.clone());
        // Skip localized resource strings like @%SystemRoot%\...
        if display_name.starts_with('@') && image_path.to_lowercase().contains("svchost") {
            continue;
        }

        let protected_reason =
            classify_service_safety(&svc_name, &display_name, &image_path).map(str::to_string);
        let status_label = match start {
            0 | 1 | 2 => "Auto".to_string(),
            3 => "Manual".to_string(),
            4 => "Disabled".to_string(),
            _ => "Other".to_string(),
        };

        items.push(BackgroundItem {
            id: svc_name,
            display_name,
            command_or_path: image_path,
            kind: BackgroundKind::WindowsService,
            status_label,
            enabled: start <= 2,
            protected_reason,
        });
    }

    items
}

fn collect_scheduled_tasks() -> Vec<BackgroundItem> {
    let mut items = Vec::new();
    let ps_script = r#"
$tasks = Get-ScheduledTask | Where-Object { $_.TaskPath -notlike '\Microsoft\Windows\*' } | ForEach-Object {
  $exe = ($_.Actions | Select-Object -First 1 -ExpandProperty Execute -ErrorAction SilentlyContinue)
  [PSCustomObject]@{
    TaskPath = $_.TaskPath
    TaskName = $_.TaskName
    State = "$($_.State)"
    Execute = $exe
  }
}
$tasks | ConvertTo-Json -Compress
"#;

    let Ok(out) = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps_script])
        .output()
    else {
        return items;
    };

    if !out.status.success() {
        return items;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return items;
    }

    let rows: Vec<PsTaskRow> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else if let Ok(single) = serde_json::from_str::<PsTaskRow>(trimmed) {
        vec![single]
    } else {
        Vec::new()
    };

    for row in rows {
        let full_id = format!("{}{}", row.task_path, row.task_name);
        let state_str = match &row.state {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let enabled = !state_str.eq_ignore_ascii_case("Disabled") && state_str != "1";
        let protected_reason =
            classify_task_safety(&row.task_path, &row.task_name).map(str::to_string);

        let exec_str = match &row.execute {
            Some(serde_json::Value::String(s)) if !s.is_empty() => s.clone(),
            Some(serde_json::Value::Array(arr)) => arr
                .first()
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            _ => row.task_path.clone(),
        };

        items.push(BackgroundItem {
            id: full_id,
            display_name: row.task_name,
            command_or_path: exec_str,
            kind: BackgroundKind::ScheduledTask,
            status_label: if enabled { "Enabled".to_string() } else { "Disabled".to_string() },
            enabled,
            protected_reason,
        });
    }

    items
}

pub fn list_background_items() -> Vec<BackgroundItem> {
    let mut items = collect_scheduled_tasks();
    items.extend(collect_third_party_services());
    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.protected_reason.is_some().cmp(&b.protected_reason.is_some()))
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    items
}

pub fn toggle_background_item(item: &BackgroundItem, enable: bool) -> Result<(), String> {
    if let Some(ref reason) = item.protected_reason {
        return Err(format!("Blocked for safety: {reason}"));
    }

    match item.kind {
        BackgroundKind::ScheduledTask => {
            let flag = if enable { "/ENABLE" } else { "/DISABLE" };
            let status = Command::new("schtasks")
                .args(["/Change", "/TN", &item.id, flag])
                .status();
            if status.map(|s| s.success()).unwrap_or(false) {
                return Ok(());
            }
            let tn_esc = item.id.replace('\'', "''").replace('"', "\\\"");
            let ps_cmd = format!(
                "Start-Process -FilePath 'schtasks.exe' -ArgumentList '/Change /TN \"{tn_esc}\" {flag}' -Verb RunAs -Wait -WindowStyle Hidden"
            );
            let elev = Command::new("powershell")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
                .status()
                .map_err(|e| format!("Failed to update scheduled task: {e}"))?;
            if elev.success() {
                Ok(())
            } else {
                Err(format!("Failed to update scheduled task {}", item.display_name))
            }
        }
        BackgroundKind::WindowsService => {
            let start_mode = if enable { "auto" } else { "demand" };
            let svc_esc = item.id.replace('\'', "''").replace('"', "\\\"");
            let ps_cmd = format!(
                "Start-Process -FilePath 'sc.exe' -ArgumentList 'config \"{svc_esc}\" start= {start_mode}' -Verb RunAs -Wait -WindowStyle Hidden"
            );
            let elev = Command::new("powershell")
                .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
                .status()
                .map_err(|e| format!("Failed to update service: {e}"))?;
            if elev.success() {
                Ok(())
            } else {
                Err(format!("Failed to update service {}", item.display_name))
            }
        }
    }
}
