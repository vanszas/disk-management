use crate::models::{ProcessRamInfo, RamSnapshot, RamSummary};
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_TERMINATE, PROCESS_VM_READ,
};

pub fn classify_process_safety(pid: u32, name: &str) -> Option<&'static str> {
    if pid <= 4 || pid == std::process::id() {
        return Some(if pid <= 4 {
            "Windows Kernel / System Process"
        } else {
            "DiskManagement (Current App)"
        });
    }
    let lc = name.to_lowercase();
    match lc.as_str() {
        "system"
        | "registry"
        | "smss.exe"
        | "csrss.exe"
        | "wininit.exe"
        | "services.exe"
        | "lsass.exe"
        | "lsaiso.exe"
        | "winlogon.exe"
        | "svchost.exe"
        | "dwm.exe"
        | "fontdrvhost.exe"
        | "memory compression"
        | "msmpeng.exe"
        | "nissrv.exe"
        | "securityhealthservice.exe"
        | "spoolsv.exe"
        | "audiodg.exe"
        | "ctfmon.exe"
        | "sihost.exe"
        | "taskhostw.exe"
        | "explorer.exe" => Some("Critical Windows OS / Shell Process"),
        _ => None,
    }
}

pub fn get_ram_summary() -> RamSummary {
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut mem) };
    if ok == 0 {
        return RamSummary::default();
    }

    let total_phys = mem.ullTotalPhys;
    let avail_phys = mem.ullAvailPhys;
    let used_phys = total_phys.saturating_sub(avail_phys);
    let total_page = mem.ullTotalPageFile;
    let avail_page = mem.ullAvailPageFile;
    let used_page = total_page.saturating_sub(avail_page);

    RamSummary {
        total_phys_bytes: total_phys,
        avail_phys_bytes: avail_phys,
        used_phys_bytes: used_phys,
        memory_load_pct: mem.dwMemoryLoad,
        total_page_bytes: total_page,
        avail_page_bytes: avail_page,
        used_page_bytes: used_page,
    }
}

pub fn capture_ram_snapshot() -> RamSnapshot {
    let summary = get_ram_summary();
    let mut processes = Vec::new();

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return RamSnapshot { summary, processes };
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    let mut has_next = unsafe { Process32FirstW(snap, &mut entry) } != 0;
    while has_next {
        let pid = entry.th32ProcessID;
        let nul_pos = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..nul_pos])
            .to_string_lossy()
            .to_string();

        if pid > 0 && !name.is_empty() {
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                    0,
                    pid,
                )
            };
            let handle = if handle.is_null() {
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) }
            } else {
                handle
            };

            let mut working_set = 0u64;
            let mut private_bytes = 0u64;
            let mut exe_path = String::new();

            if !handle.is_null() {
                let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
                pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
                let mem_ok = unsafe {
                    GetProcessMemoryInfo(
                        handle,
                        &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
                        pmc.cb,
                    )
                };
                if mem_ok != 0 {
                    working_set = pmc.WorkingSetSize as u64;
                    private_bytes = pmc.PrivateUsage as u64;
                }

                let mut path_buf = [0u16; 512];
                let mut len = path_buf.len() as u32;
                let path_ok = unsafe {
                    QueryFullProcessImageNameW(handle, 0, path_buf.as_mut_ptr(), &mut len)
                };
                if path_ok != 0 && len > 0 {
                    exe_path = OsString::from_wide(&path_buf[..len as usize])
                        .to_string_lossy()
                        .to_string();
                }

                unsafe { CloseHandle(handle) };
            }

            if working_set > 0 || private_bytes > 0 {
                let protected_reason = classify_process_safety(pid, &name).map(str::to_string);
                processes.push(ProcessRamInfo {
                    pid,
                    name,
                    exe_path,
                    working_set_bytes: working_set,
                    private_bytes,
                    protected_reason,
                });
            }
        }

        has_next = unsafe { Process32NextW(snap, &mut entry) } != 0;
    }

    unsafe { CloseHandle(snap) };

    processes.sort_by(|a, b| b.working_set_bytes.cmp(&a.working_set_bytes));
    RamSnapshot { summary, processes }
}

pub fn terminate_process_safe(pid: u32, name: &str) -> Result<(), String> {
    if let Some(reason) = classify_process_safety(pid, name) {
        return Err(format!("Blocked for safety: {reason}"));
    }

    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return Err(format!(
            "Cannot open process {name} (PID {pid}) — may require Administrator privileges."
        ));
    }
    let ok = unsafe { TerminateProcess(handle, 1) };
    unsafe { CloseHandle(handle) };

    if ok == 0 {
        Err(format!("Failed to terminate {name} (PID {pid})."))
    } else {
        Ok(())
    }
}

/// Trims unused working-set pages from non-protected user processes via Win32 EmptyWorkingSet.
pub fn trim_idle_working_sets() -> (u32, u64) {
    let before = get_ram_summary();
    let snap = capture_ram_snapshot();
    let mut trimmed = 0u32;

    for p in snap.processes {
        if p.protected_reason.is_some() {
            continue;
        }
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                0,
                p.pid,
            )
        };
        if !handle.is_null() {
            let ok = unsafe { EmptyWorkingSet(handle) };
            unsafe { CloseHandle(handle) };
            if ok != 0 {
                trimmed += 1;
            }
        }
    }

    let after = get_ram_summary();
    let freed = after
        .avail_phys_bytes
        .saturating_sub(before.avail_phys_bytes);
    (trimmed, freed)
}
