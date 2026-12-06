use chrono::{DateTime, Local};
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GENERIC_READ, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch,
    FindFirstFileExW, FindNextFileW, OPEN_EXISTING, WIN32_FIND_DATAW,
};

const WINDOWS_TO_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;

pub(crate) struct WinDirEntry<'a> {
    pub name_wide: &'a [u16],
    pub size: u64,
    pub last_write_ft: u64,
    pub is_dir: bool,
    pub is_reparse: bool,
}

impl WinDirEntry<'_> {
    #[inline]
    pub fn name_os(&self) -> OsString {
        OsString::from_wide(self.name_wide)
    }

    #[inline]
    pub fn eq_ignore_ascii_case(&self, ascii: &str) -> bool {
        wide_eq_ignore_ascii_case(self.name_wide, ascii)
    }

    #[inline]
    pub fn is_temp_extension(&self) -> Option<&'static str> {
        let dot_pos = self.name_wide.iter().rposition(|&c| c == b'.' as u16)?;
        let ext = &self.name_wide[dot_pos + 1..];
        if wide_eq_ignore_ascii_case(ext, "part") {
            Some("part")
        } else if wide_eq_ignore_ascii_case(ext, "crdownload") {
            Some("crdownload")
        } else if wide_eq_ignore_ascii_case(ext, "dmp") {
            Some("dmp")
        } else if wide_eq_ignore_ascii_case(ext, "mdmp") {
            Some("mdmp")
        } else {
            None
        }
    }
}

#[inline]
pub(crate) fn wide_eq_ignore_ascii_case(wide: &[u16], ascii: &str) -> bool {
    let bytes = ascii.as_bytes();
    if wide.len() != bytes.len() {
        return false;
    }
    wide.iter()
        .zip(bytes.iter())
        .all(|(&w, &b)| w <= 0x7F && (w as u8).eq_ignore_ascii_case(&b))
}

#[inline]
pub(crate) fn wide_eq_ascii(wide: &[u16], ascii: &str) -> bool {
    let bytes = ascii.as_bytes();
    if wide.len() != bytes.len() {
        return false;
    }
    wide.iter()
        .zip(bytes.iter())
        .all(|(&w, &b)| w == u16::from(b))
}

#[inline]
pub(crate) fn filetime_to_local(ft: u64) -> Option<DateTime<Local>> {
    let unix_100ns = ft.checked_sub(WINDOWS_TO_UNIX_EPOCH_100NS)?;
    let secs = (unix_100ns / 10_000_000) as i64;
    let nanos = ((unix_100ns % 10_000_000) * 100) as u32;
    DateTime::from_timestamp(secs, nanos).map(|dt| dt.with_timezone(&Local))
}

#[inline]
pub(crate) fn local_to_filetime(dt: DateTime<Local>) -> u64 {
    let secs = dt.timestamp();
    if secs < 0 {
        return WINDOWS_TO_UNIX_EPOCH_100NS;
    }
    let ticks = (secs as u64)
        .saturating_mul(10_000_000)
        .saturating_add(u64::from(dt.timestamp_subsec_nanos() / 100));
    ticks.saturating_add(WINDOWS_TO_UNIX_EPOCH_100NS)
}

struct FindHandle(HANDLE);

impl Drop for FindHandle {
    #[inline]
    fn drop(&mut self) {
        if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
            unsafe {
                FindClose(self.0);
            }
        }
    }
}

fn build_search_pattern(dir: &Path) -> Vec<u16> {
    let mut raw: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
        .collect();

    const BS: u16 = b'\\' as u16;
    const Q: u16 = b'?' as u16;
    const COL: u16 = b':' as u16;
    const STAR: u16 = b'*' as u16;

    let has_extended_prefix =
        raw.len() >= 4 && raw[0] == BS && raw[1] == BS && raw[2] == Q && raw[3] == BS;

    let mut pattern = if has_extended_prefix {
        raw
    } else if raw.len() >= 2 && raw[0] == BS && raw[1] == BS {
        let mut out = Vec::with_capacity(raw.len() + 10);
        out.extend_from_slice(&[
            BS,
            BS,
            Q,
            BS,
            b'U' as u16,
            b'N' as u16,
            b'C' as u16,
            BS,
        ]);
        out.extend_from_slice(&raw[2..]);
        out
    } else if raw.len() >= 3
        && raw[0] <= 0x7F
        && (raw[0] as u8).is_ascii_alphabetic()
        && raw[1] == COL
        && raw[2] == BS
    {
        let mut out = Vec::with_capacity(raw.len() + 8);
        out.extend_from_slice(&[BS, BS, Q, BS]);
        out.append(&mut raw);
        out
    } else {
        raw
    };

    if pattern.last().copied() != Some(BS) {
        pattern.push(BS);
    }
    pattern.push(STAR);
    pattern.push(0);
    pattern
}

#[inline]
fn is_dot_or_dotdot(name: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    (name.len() == 1 && name[0] == DOT) || (name.len() == 2 && name[0] == DOT && name[1] == DOT)
}

pub(crate) fn read_dir_win32<F>(dir: &Path, mut on_entry: F) -> Result<(), ()>
where
    F: FnMut(&WinDirEntry<'_>) -> bool,
{
    let pattern = build_search_pattern(dir);
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };

    let raw_handle = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if raw_handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        return if err == ERROR_FILE_NOT_FOUND || err == ERROR_NO_MORE_FILES {
            Ok(())
        } else {
            Err(())
        };
    }

    let handle = FindHandle(raw_handle);

    loop {
        let len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let name_wide = &data.cFileName[..len];

        if !is_dot_or_dotdot(name_wide) {
            let attrs = data.dwFileAttributes;
            let entry = WinDirEntry {
                name_wide,
                size: (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow),
                last_write_ft: (u64::from(data.ftLastWriteTime.dwHighDateTime) << 32)
                    | u64::from(data.ftLastWriteTime.dwLowDateTime),
                is_dir: (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0,
                is_reparse: (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0,
            };
            if !on_entry(&entry) {
                break;
            }
        }

        let has_next = unsafe { FindNextFileW(handle.0, &mut data) != 0 };
        if !has_next {
            return if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
                Ok(())
            } else {
                Err(())
            };
        }
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct MftEntry {
    pub frn: u64,
    pub parent_frn: u64,
    pub name: OsString,
    pub is_dir: bool,
    pub is_reparse: bool,
}

pub(crate) fn drive_root_letter(path: &Path) -> Option<char> {
    let s = path.to_str()?;
    let bytes = s.as_bytes();
    if (bytes.len() == 2 && bytes[1] == b':')
        || (bytes.len() == 3 && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
    {
        let ch = bytes[0] as char;
        if ch.is_ascii_alphabetic() {
            return Some(ch.to_ascii_uppercase());
        }
    }
    None
}

pub(crate) fn resolve_mft_paths(
    drive_root: &Path,
    entries: &[MftEntry],
) -> Vec<(PathBuf, bool, bool)> {
    const FRN_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    const NTFS_ROOT_FRN: u64 = 5;

    let mut dir_map: HashMap<u64, (u64, usize)> = HashMap::new();
    for (idx, e) in entries.iter().enumerate() {
        if e.is_dir {
            dir_map.insert(e.frn & FRN_MASK, (e.parent_frn & FRN_MASK, idx));
        }
    }

    let mut cache: HashMap<u64, PathBuf> = HashMap::new();
    cache.insert(NTFS_ROOT_FRN, drive_root.to_path_buf());

    fn resolve_dir(
        frn: u64,
        entries: &[MftEntry],
        dir_map: &HashMap<u64, (u64, usize)>,
        cache: &mut HashMap<u64, PathBuf>,
        depth: u8,
    ) -> Option<PathBuf> {
        let key = frn & 0x0000_FFFF_FFFF_FFFF;
        if let Some(p) = cache.get(&key) {
            return Some(p.clone());
        }
        if depth > 64 {
            return None;
        }
        let &(parent_frn, idx) = dir_map.get(&key)?;
        if parent_frn == key {
            return None;
        }
        let parent_path = resolve_dir(parent_frn, entries, dir_map, cache, depth + 1)?;
        let full = parent_path.join(&entries[idx].name);
        cache.insert(key, full.clone());
        Some(full)
    }

    let mut resolved = Vec::with_capacity(entries.len());
    for e in entries {
        if (e.frn & FRN_MASK) == NTFS_ROOT_FRN {
            continue;
        }
        if let Some(parent_path) = resolve_dir(e.parent_frn, entries, &dir_map, &mut cache, 0) {
            resolved.push((parent_path.join(&e.name), e.is_dir, e.is_reparse));
        }
    }
    resolved
}

/// Attempts fast NTFS USN/MFT enumeration when running elevated on a local NTFS volume.
/// Returns `None` gracefully if non-admin, non-NTFS, or cancelled so callers fall back to `read_dir_win32`.
pub(crate) fn try_enumerate_ntfs_volume(
    drive_root: &Path,
    cancel: &AtomicBool,
) -> Option<Vec<(PathBuf, bool, bool)>> {
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, MFT_ENUM_DATA_V0, USN_JOURNAL_DATA_V0,
        USN_RECORD_V2,
    };

    let letter = drive_root_letter(drive_root)?;
    let vol_str = format!("\\\\.\\{letter}:");
    let wide: Vec<u16> = vol_str.encode_utf16().chain(std::iter::once(0)).collect();

    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    struct VolHandle(HANDLE);
    impl Drop for VolHandle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    let _vol = VolHandle(handle);

    let mut journal: USN_JOURNAL_DATA_V0 = unsafe { std::mem::zeroed() };
    let mut bytes_ret: u32 = 0;
    let q_ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null(),
            0,
            (&mut journal as *mut USN_JOURNAL_DATA_V0).cast(),
            std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        )
    };
    if q_ok == 0 {
        return None;
    }

    let mut med = MFT_ENUM_DATA_V0 {
        StartFileReferenceNumber: 0,
        LowUsn: 0,
        HighUsn: journal.NextUsn,
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut raw_entries = Vec::with_capacity(65_536);

    loop {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        bytes_ret = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_ENUM_USN_DATA,
                (&med as *const MFT_ENUM_DATA_V0).cast(),
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || bytes_ret <= 8 {
            break;
        }

        let next_usn = u64::from_le_bytes(buf[0..8].try_into().ok()?);
        let mut offset = 8usize;
        let total = bytes_ret as usize;
        while offset + std::mem::size_of::<USN_RECORD_V2>() <= total {
            let rec_ptr = unsafe { buf.as_ptr().add(offset).cast::<USN_RECORD_V2>() };
            let rec = unsafe { std::ptr::read_unaligned(rec_ptr) };
            let rec_len = rec.RecordLength as usize;
            if rec_len == 0 || offset + rec_len > total {
                break;
            }
            if rec.MajorVersion == 2 {
                let name_off = offset + rec.FileNameOffset as usize;
                let name_bytes = rec.FileNameLength as usize;
                if name_bytes >= 2 && name_off + name_bytes <= offset + rec_len {
                    let count = name_bytes / 2;
                    let mut wide_name = Vec::with_capacity(count);
                    for i in 0..count {
                        let lo = buf[name_off + i * 2];
                        let hi = buf[name_off + i * 2 + 1];
                        wide_name.push(u16::from_le_bytes([lo, hi]));
                    }
                    let attrs = rec.FileAttributes;
                    raw_entries.push(MftEntry {
                        frn: rec.FileReferenceNumber,
                        parent_frn: rec.ParentFileReferenceNumber,
                        name: OsString::from_wide(&wide_name),
                        is_dir: (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0,
                        is_reparse: (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0,
                    });
                }
            }
            offset += rec_len;
        }
        if next_usn == med.StartFileReferenceNumber {
            break;
        }
        med.StartFileReferenceNumber = next_usn;
    }

    if raw_entries.is_empty() {
        return None;
    }
    Some(resolve_mft_paths(drive_root, &raw_entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_drive_root_letters() {
        assert_eq!(drive_root_letter(Path::new(r"C:\")), Some('C'));
        assert_eq!(drive_root_letter(Path::new("d:")), Some('D'));
        assert_eq!(drive_root_letter(Path::new(r"C:\Users\demo")), None);
    }

    #[test]
    fn resolves_mft_parent_links_and_skips_orphans() {
        let entries = vec![
            MftEntry {
                frn: (1u64 << 48) | 100,
                parent_frn: 5,
                name: OsString::from("Projects"),
                is_dir: true,
                is_reparse: false,
            },
            MftEntry {
                frn: 101,
                parent_frn: (2u64 << 48) | 100,
                name: OsString::from("main.rs"),
                is_dir: false,
                is_reparse: false,
            },
            MftEntry {
                frn: 102,
                parent_frn: 9999,
                name: OsString::from("orphan.bin"),
                is_dir: false,
                is_reparse: false,
            },
        ];
        let out = resolve_mft_paths(Path::new(r"C:\"), &entries);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, PathBuf::from(r"C:\Projects"));
        assert_eq!(out[1].0, PathBuf::from(r"C:\Projects\main.rs"));
    }
}
