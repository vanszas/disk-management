use crate::models::DriveInfo;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};

const DRIVE_FIXED: u32 = 3;

pub fn list_drives() -> Vec<DriveInfo> {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetLogicalDriveStringsW(buffer.len() as u32, buffer.as_mut_ptr()) };
    if len == 0 {
        return Vec::new();
    }

    let mut drives = Vec::new();
    let slice = &buffer[..len as usize];
    for part in slice.split(|&c| c == 0) {
        if part.is_empty() {
            continue;
        }
        let mut wide_root: Vec<u16> = part.to_vec();
        wide_root.push(0);

        let drive_type = unsafe { GetDriveTypeW(wide_root.as_ptr()) };
        if drive_type != DRIVE_FIXED {
            continue;
        }

        let root_str = OsString::from_wide(part).to_string_lossy().to_string();
        let letter = root_str.chars().next().unwrap_or('C').to_string();

        let mut free_available = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_available,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok == 0 || total_bytes == 0 {
            continue;
        }

        let mut vol_name = [0u16; 260];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        let label = if vol_ok != 0 {
            let nul_pos = vol_name.iter().position(|&c| c == 0).unwrap_or(vol_name.len());
            OsString::from_wide(&vol_name[..nul_pos])
                .to_string_lossy()
                .trim()
                .to_string()
        } else {
            String::new()
        };

        let used_bytes = total_bytes.saturating_sub(total_free);
        drives.push(DriveInfo {
            letter,
            root: PathBuf::from(root_str),
            label: if label.is_empty() {
                "Local Disk".to_string()
            } else {
                label
            },
            total_bytes,
            free_bytes: total_free,
            used_bytes,
        });
    }

    drives
}
