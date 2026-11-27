use crate::scanner::ram::classify_process_safety;
use crate::scanner::win_walk::read_dir_win32;
use std::collections::HashSet;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
    RmStartSession,
};

#[derive(Debug, Clone)]
pub struct LockingProcess {
    pub pid: u32,
    pub name: String,
    pub service_name: String,
    pub protected_reason: Option<String>,
}

struct RmSessionGuard(u32);

impl Drop for RmSessionGuard {
    fn drop(&mut self) {
        unsafe {
            RmEndSession(self.0);
        }
    }
}

fn wide_z(path: &Path) -> Vec<u16> {
    let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
    w.push(0);
    w
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn collect_target_files(target: &Path, limit: usize) -> Vec<PathBuf> {
    if target.is_file() {
        return vec![target.to_path_buf()];
    }
    let mut files = Vec::new();
    let mut stack = vec![target.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if files.len() >= limit {
            break;
        }
        let _ = read_dir_win32(&dir, |entry| {
            if entry.is_reparse {
                return true;
            }
            let p = dir.join(entry.name_os());
            if entry.is_dir {
                stack.push(p);
            } else {
                files.push(p);
            }
            files.len() < limit
        });
    }
    files
}

pub fn find_locking_processes(target: &Path) -> Result<Vec<LockingProcess>, String> {
    if !target.exists() {
        return Err("Path does not exist.".to_string());
    }

    let files = collect_target_files(target, 64);
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let mut session: u32 = 0;
    let mut session_key = [0u16; (CCH_RM_SESSION_KEY as usize) + 1];
    let rc = unsafe { RmStartSession(&mut session, 0, session_key.as_mut_ptr()) };
    if rc != 0 {
        return Err(format!("RmStartSession failed (Win32 error {rc})."));
    }
    let _guard = RmSessionGuard(session);

    let wide_paths: Vec<Vec<u16>> = files.iter().map(|p| wide_z(p)).collect();
    let ptrs: Vec<*const u16> = wide_paths.iter().map(|w| w.as_ptr()).collect();

    let reg_rc = unsafe {
        RmRegisterResources(
            session,
            ptrs.len() as u32,
            ptrs.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
        )
    };
    if reg_rc != 0 {
        return Err(format!("RmRegisterResources failed (Win32 error {reg_rc})."));
    }

    let mut needed: u32 = 0;
    let mut count: u32 = 8;
    let mut reboot_reasons: u32 = 0;
    let mut infos = vec![RM_PROCESS_INFO::default(); count as usize];

    loop {
        let mut cur_count = count;
        let list_rc = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut cur_count,
                infos.as_mut_ptr(),
                &mut reboot_reasons,
            )
        };
        if list_rc == 0 {
            infos.truncate(cur_count as usize);
            break;
        }
        if list_rc == ERROR_MORE_DATA {
            count = needed.max(count + 8);
            infos.resize(count as usize, RM_PROCESS_INFO::default());
            continue;
        }
        return Err(format!("RmGetList failed (Win32 error {list_rc})."));
    }

    let mut seen_pids = HashSet::new();
    let mut out = Vec::with_capacity(infos.len());
    for info in infos {
        let pid = info.Process.dwProcessId;
        if pid == 0 || !seen_pids.insert(pid) {
            continue;
        }
        let mut name = utf16_z_to_string(&info.strAppName);
        if name.is_empty() {
            name = format!("PID {pid}");
        }
        let service_name = utf16_z_to_string(&info.strServiceShortName);
        let protected_reason = classify_process_safety(pid, &name).map(str::to_string);
        out.push(LockingProcess {
            pid,
            name,
            service_name,
            protected_reason,
        });
    }

    Ok(out)
}
