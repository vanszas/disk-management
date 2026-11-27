use crate::models::{GpuSnapshot, GpuSummary, ProcessGpuInfo};
use crate::scanner::ram::{capture_ram_snapshot, classify_process_safety};
use serde::Deserialize;
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::Command;

#[derive(Deserialize)]
struct PsGpuProcRow {
    #[serde(rename = "Pid")]
    pid: u32,
    #[serde(rename = "Dedicated")]
    dedicated: u64,
    #[serde(rename = "Shared")]
    shared: u64,
    #[serde(rename = "Util")]
    util: Option<u32>,
}

#[derive(Deserialize)]
struct PsWmiGpu {
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "DriverVersion")]
    driver: Option<String>,
    #[serde(rename = "AdapterRAM")]
    adapter_ram: Option<u64>,
}

fn query_nvidia_smi() -> Option<GpuSummary> {
    let out = Command::new("nvidia-smi")
        .creation_flags(0x08000000)
        .args([
            "--query-gpu=name,driver_version,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;

    if !out.status.success() {
        return None;
    }

    let line = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
    if parts.len() < 7 {
        return None;
    }

    let name = parts[0].to_string();
    let driver_version = parts[1].to_string();
    let utilization_pct = parts[2].parse::<u32>().unwrap_or(0);
    let used_mb = parts[3].parse::<u64>().unwrap_or(0);
    let total_mb = parts[4].parse::<u64>().unwrap_or(0);
    let temperature_c = parts[5].parse::<u32>().ok();
    let power_watts = parts[6].parse::<f32>().ok();

    Some(GpuSummary {
        name,
        driver_version,
        utilization_pct,
        vram_used_bytes: used_mb * 1024 * 1024,
        vram_total_bytes: total_mb * 1024 * 1024,
        temperature_c,
        power_watts,
    })
}

fn query_wmi_gpu_fallback() -> GpuSummary {
    let out = Command::new("powershell")
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Get-CimInstance Win32_VideoController | Select-Object -First 1 Name,DriverVersion,AdapterRAM | ConvertTo-Json -Compress",
        ])
        .output();

    if let Ok(o) = out {
        if o.status.success() {
            let txt = String::from_utf8_lossy(&o.stdout);
            if let Ok(row) = serde_json::from_str::<PsWmiGpu>(txt.trim()) {
                return GpuSummary {
                    name: row.name.unwrap_or_else(|| "Windows GPU".to_string()),
                    driver_version: row.driver.unwrap_or_default(),
                    utilization_pct: 0,
                    vram_used_bytes: 0,
                    vram_total_bytes: row.adapter_ram.unwrap_or(0),
                    temperature_c: None,
                    power_watts: None,
                };
            }
        }
    }
    GpuSummary {
        name: "No GPU Info".to_string(),
        ..Default::default()
    }
}

fn query_gpu_processes() -> Vec<PsGpuProcRow> {
    let ps = r#"
$mem = @{}
Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue | ForEach-Object {
  if ($_.Name -match '^pid_(\d+)_' -and ($_.DedicatedUsage -gt 0 -or $_.SharedUsage -gt 0)) {
    $p = [int]$matches[1]
    if (-not $mem.ContainsKey($p)) { $mem[$p] = @{ d = 0L; s = 0L; u = 0 } }
    $mem[$p].d += [int64]$_.DedicatedUsage
    $mem[$p].s += [int64]$_.SharedUsage
  }
}
Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue | ForEach-Object {
  if ($_.Name -match '^pid_(\d+)_' -and $_.UtilizationPercentage -gt 0) {
    $p = [int]$matches[1]
    if ($mem.ContainsKey($p)) {
      $u = [int]$_.UtilizationPercentage
      if ($u -gt $mem[$p].u) { $mem[$p].u = $u }
    }
  }
}
$mem.GetEnumerator() | ForEach-Object {
  [PSCustomObject]@{ Pid = $_.Key; Dedicated = $_.Value.d; Shared = $_.Value.s; Util = $_.Value.u }
} | ConvertTo-Json -Compress
"#;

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

    let txt = String::from_utf8_lossy(&out.stdout);
    let trimmed = txt.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    if trimmed.starts_with('[') {
        serde_json::from_str(trimmed).unwrap_or_default()
    } else if let Ok(single) = serde_json::from_str::<PsGpuProcRow>(trimmed) {
        vec![single]
    } else {
        Vec::new()
    }
}

pub fn capture_gpu_snapshot() -> GpuSnapshot {
    let mut summary = query_nvidia_smi().unwrap_or_else(query_wmi_gpu_fallback);
    let raw_procs = query_gpu_processes();

    let ram_snap = capture_ram_snapshot();
    let proc_map: HashMap<u32, (String, String)> = ram_snap
        .processes
        .into_iter()
        .map(|p| (p.pid, (p.name, p.exe_path)))
        .collect();

    let mut processes: Vec<ProcessGpuInfo> = raw_procs
        .into_iter()
        .map(|r| {
            let (name, exe_path) = proc_map
                .get(&r.pid)
                .cloned()
                .unwrap_or_else(|| (format!("PID {}", r.pid), String::new()));
            let protected_reason = classify_process_safety(r.pid, &name).map(str::to_string);
            ProcessGpuInfo {
                pid: r.pid,
                name,
                exe_path,
                dedicated_vram_bytes: r.dedicated,
                shared_vram_bytes: r.shared,
                gpu_util_pct: r.util.unwrap_or(0),
                protected_reason,
            }
        })
        .collect();

    if summary.vram_used_bytes == 0 && !processes.is_empty() {
        summary.vram_used_bytes = processes.iter().map(|p| p.dedicated_vram_bytes).sum();
    }

    processes.sort_by(|a, b| b.dedicated_vram_bytes.cmp(&a.dedicated_vram_bytes));
    GpuSnapshot { summary, processes }
}
