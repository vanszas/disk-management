use chrono::{DateTime, Local};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    WIN32_FIND_DATAW,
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
