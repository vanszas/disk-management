use crate::scanner::win_walk::read_dir_win32;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone)]
pub struct VhdxDisk {
    pub label: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

fn collect_vhdx_recursive(dir: &Path, label_hint: &str, seen: &mut HashSet<String>, out: &mut Vec<VhdxDisk>) {
    if !dir.exists() {
        return;
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let _ = read_dir_win32(&cur, |entry| {
            if entry.is_reparse {
                return true;
            }
            if entry.is_dir {
                stack.push(cur.join(entry.name_os()));
            } else {
                let p = cur.join(entry.name_os());
                if p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("vhdx"))
                {
                    let key = p.to_string_lossy().to_lowercase();
                    if seen.insert(key) {
                        let parent_label = p
                            .parent()
                            .and_then(|d| d.file_name())
                            .map(|s| s.to_string_lossy().into_owned())
                            .filter(|s| !s.eq_ignore_ascii_case("LocalState") && !s.eq_ignore_ascii_case("disk"))
                            .unwrap_or_else(|| label_hint.to_string());
                        out.push(VhdxDisk {
                            label: parent_label,
                            path: p,
                            size_bytes: entry.size,
                        });
                    }
                }
            }
            true
        });
    }
}

pub fn scan_wsl_vhdx() -> Vec<VhdxDisk> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    if let Some(local_app) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let packages = local_app.join("Packages");
        if let Ok(entries) = fs::read_dir(&packages) {
            for pkg in entries.flatten() {
                let state = pkg.path().join("LocalState");
                if state.is_dir() {
                    let pkg_name = pkg.file_name().to_string_lossy().into_owned();
                    let label = pkg_name.split('_').next().unwrap_or(&pkg_name).to_string();
                    collect_vhdx_recursive(&state, &label, &mut seen, &mut out);
                }
            }
        }

        let docker_wsl = local_app.join(r"Docker\wsl");
        collect_vhdx_recursive(&docker_wsl, "Docker Desktop WSL2", &mut seen, &mut out);
    }

    if let Some(up) = env::var_os("USERPROFILE").map(PathBuf::from) {
        collect_vhdx_recursive(&up.join("WSL"), "WSL Virtual Disk", &mut seen, &mut out);
    }

    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    out
}

pub fn compact_command_text(path: &Path) -> String {
    let p = path.display().to_string().replace('"', "");
    format!(
        "wsl --shutdown\r\ndiskpart\r\nSELECT VDISK FILE=\"{p}\"\r\nCOMPACT VDISK\r\nEXIT"
    )
}

pub fn compact_vhdx_elevated(path: &Path) -> Result<(u64, u64), String> {
    if !path.is_file() {
        return Err("Virtual disk file does not exist.".to_string());
    }
    let before = fs::metadata(path)
        .map_err(|e| format!("Cannot read virtual disk size: {e}"))?
        .len();

    let _ = Command::new("wsl")
        .creation_flags(0x08000000)
        .arg("--shutdown")
        .output();

    let script_path = env::temp_dir().join(format!("diskmgmt_compact_{}.txt", std::process::id()));
    let escaped_disk = path.display().to_string().replace('"', "");
    let script_body = format!("select vdisk file=\"{escaped_disk}\"\r\ncompact vdisk\r\nexit\r\n");
    fs::write(&script_path, script_body)
        .map_err(|e| format!("Failed writing temporary diskpart script: {e}"))?;

    let escaped_script = script_path.display().to_string().replace('\'', "''");
    let ps_cmd = format!(
        "Start-Process -FilePath 'diskpart.exe' -ArgumentList '/s','\"{escaped_script}\"' -Verb RunAs -Wait"
    );
    let run = Command::new("powershell")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .output();

    let _ = fs::remove_file(&script_path);

    match run {
        Ok(out) if out.status.success() => {
            let after = fs::metadata(path).map(|m| m.len()).unwrap_or(before);
            Ok((before, after))
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                "Elevated diskpart compaction was cancelled or failed.".to_string()
            } else {
                err
            })
        }
        Err(e) => Err(format!("Failed launching elevated diskpart: {e}")),
    }
}
