use crate::safety::{PathSafety, classify_path_safety};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::{
    ffi::OsStrExt,
    fs::{FileTimesExt, MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{OnceLock, RwLock};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};

const REPARSE: u32 = 0x400;

pub fn data_dir() -> PathBuf {
    crate::scanner::snapshot::snapshot_dir()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Watch {
    pub folder: PathBuf,
    pub weekly_gib: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoCleanConfig {
    pub enabled: bool,
    pub permanent_cleanup_confirmed: bool,
    pub bloat_spike_gib: u64,
    pub bloat_spike_pct: u8,
    pub max_cache_age_days: u32,
    pub hour: u8,
    pub minute: u8,
    pub target_allowlist: Vec<PathBuf>,
    pub last_run_epoch: i64,
}

impl AutoCleanConfig {
    pub fn due(&self, now: DateTime<Local>, last_day: Option<chrono::NaiveDate>) -> bool {
        use chrono::Timelike;
        let legacy_day = DateTime::from_timestamp(self.last_run_epoch, 0)
            .filter(|_| self.last_run_epoch > 0)
            .map(|at| at.with_timezone(&Local).date_naive());
        self.enabled
            && self.permanent_cleanup_confirmed
            && !self.target_allowlist.is_empty()
            && last_day.is_none_or(|day| day < now.date_naive())
            && legacy_day.is_none_or(|day| day < now.date_naive())
            && (now.hour(), now.minute()) >= (u32::from(self.hour), u32::from(self.minute))
    }
}

impl Default for AutoCleanConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            permanent_cleanup_confirmed: false,
            bloat_spike_gib: 5,
            bloat_spike_pct: 25,
            max_cache_age_days: 14,
            hour: 18,
            minute: 0,
            target_allowlist: Vec::new(),
            last_run_epoch: 0,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub monitor: crate::tray::Settings,
    pub low_gib: u64,
    pub protected: Vec<PathBuf>,
    pub watch: Vec<Watch>,
    #[serde(default)]
    pub explorer_context_menu: bool,
    #[serde(default)]
    pub auto_clean: AutoCleanConfig,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            monitor: Default::default(),
            low_gib: 20,
            protected: Vec::new(),
            watch: Vec::new(),
            explorer_context_menu: false,
            auto_clean: AutoCleanConfig::default(),
        }
    }
}

fn prefs() -> &'static RwLock<Preferences> {
    static PREFS: OnceLock<RwLock<Preferences>> = OnceLock::new();
    PREFS.get_or_init(|| {
        RwLock::new(
            fs::read(data_dir().join("storage-preferences.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default(),
        )
    })
}

pub fn preferences() -> Preferences {
    prefs().read().unwrap().clone()
}

pub fn reload_preferences() -> io::Result<Preferences> {
    let value: Preferences = serde_json::from_slice(&fs::read(data_dir().join("storage-preferences.json"))?)?;
    *prefs().write().unwrap() = value.clone();
    Ok(value)
}

pub fn daily_target_selected(path: &Path) -> bool {
    let settings = prefs().read().unwrap();
    settings.monitor.enabled && settings.auto_clean.enabled
        && settings.auto_clean.permanent_cleanup_confirmed
        && settings.auto_clean.target_allowlist.iter().any(|target| target == path)
}

pub fn save_preferences(value: Preferences) -> io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    let temporary = dir.join(format!("preferences-{}.tmp", std::process::id()));
    let mut current = prefs().write().unwrap();
    fs::write(&temporary, serde_json::to_vec(&value)?)?;
    fs::rename(temporary, dir.join("storage-preferences.json"))?;
    *current = value;
    Ok(())
}

pub fn normalized(path: &Path) -> String {
    let path = path.to_string_lossy().replace('/', "\\");
    path.strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .trim_end_matches('\\')
        .to_lowercase()
}

pub fn inside(path: &Path, root: &Path) -> bool {
    let path = normalized(path);
    let root = normalized(root);
    path == root
        || path
            .strip_prefix(&root)
            .is_some_and(|rest| rest.starts_with('\\'))
}

pub fn user_protected(path: &Path, descendants: bool) -> bool {
    prefs()
        .read()
        .unwrap()
        .protected
        .iter()
        .any(|folder| inside(path, folder) || (descendants && inside(folder, path)))
}

pub fn drive_letter(path: &Path) -> Option<String> {
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some((letter as char).to_ascii_uppercase().to_string())
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn safe_file(path: &Path) -> io::Result<PathBuf> {
    let canonical = path.canonicalize()?;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file()
        || meta.file_attributes() & REPARSE != 0
        || !local_volume(&canonical)
        || normalized(path) != normalized(&canonical)
        || classify_path_safety(&canonical)
            .protected_reason()
            .is_some()
    {
        return Err(io::Error::other(
            "File is protected, redirected, cloud-managed, or unavailable",
        ));
    }
    Ok(canonical)
}

pub fn allocated(path: &Path) -> Option<u64> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(path)
        .ok()?;
    let mut info = FILE_STANDARD_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    (ok != 0 && info.NumberOfLinks == 1).then_some(info.AllocationSize.max(0) as u64)
}

pub fn recycle_size(root: &Path) -> Option<(u64, u64)> {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let ok = unsafe { SHQueryRecycleBinW(wide(root).as_ptr(), &mut info) };
    (ok >= 0).then_some((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

pub(crate) fn local_volume(path: &Path) -> bool {
    drive_letter(path).is_some_and(|letter| {
        let root = PathBuf::from(format!("{letter}:\\"));
        matches!(unsafe { GetDriveTypeW(wide(&root).as_ptr()) }, 2 | 3)
    })
}

pub fn free(drive: &str) -> Option<u64> {
    let mut available = 0;
    let root = PathBuf::from(format!("{drive}:\\"));
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(&root).as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

pub fn sha256(file: &mut File, mut progress: impl FnMut(u64)) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..count]);
        total += count as u64;
        progress(total);
    }
}

pub fn recycle_duplicate(keep: &Path, remove: &Path, expected: &str) -> io::Result<()> {
    let keep = safe_file(keep)?;
    let remove = safe_file(remove)?;
    if normalized(&keep) == normalized(&remove) {
        return Err(io::Error::other("Choose a different copy to keep"));
    }
    let mut keeper = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&keep)?;
    let mut candidate = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(&remove)?;
    require_single_stream(&keep)?;
    require_single_stream(&remove)?;
    for file in [&mut keeper, &mut candidate] {
        let actual = sha256(file, |_| {})?;
        if format!("{:x}", Sha256Hex(actual)) != expected {
            return Err(io::Error::other(
                "Contents changed since the duplicate scan",
            ));
        }
    }
    trash::delete(remove).map_err(io::Error::other)
}

fn require_single_stream(path: &Path) -> io::Result<()> {
    let mut stream = WIN32_FIND_STREAM_DATA::default();
    let handle = unsafe {
        FindFirstStreamW(
            wide(path).as_ptr(),
            FindStreamInfoStandard,
            (&mut stream as *mut WIN32_FIND_STREAM_DATA).cast(),
            0,
        )
    };
    if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let next =
        unsafe { FindNextStreamW(handle, (&mut stream as *mut WIN32_FIND_STREAM_DATA).cast()) };
    let end = io::Error::last_os_error().raw_os_error();
    unsafe { FindClose(handle) };
    if next != 0 || end != Some(38) {
        return Err(io::Error::other("Extra file streams require manual review"));
    }
    Ok(())
}

struct Sha256Hex([u8; 32]);

impl std::fmt::LowerHex for Sha256Hex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ActionRecord {
    pub at: DateTime<Local>,
    pub action: String,
    pub path: PathBuf,
    pub destination: Option<PathBuf>,
    #[serde(default)]
    pub verified_digest: Option<String>,
    pub result: String,
    pub before: Option<u64>,
    pub after: Option<u64>,
}

pub fn record(action: &ActionRecord) -> io::Result<()> {
    let dir = data_dir().join("actions");
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!(
        "{}-{}.json",
        action.at.timestamp_nanos_opt().unwrap_or_default(),
        std::process::id()
    ));
    let temporary = file.with_extension("tmp");
    let mut output = File::create(&temporary)?;
    output.write_all(&serde_json::to_vec(action)?)?;
    output.sync_all()?;
    drop(output);
    fs::rename(temporary, file)
}

pub fn recent_actions() -> Vec<ActionRecord> {
    let Ok(entries) = fs::read_dir(data_dir().join("actions")) else {
        return Vec::new();
    };
    let mut paths = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    paths.sort_unstable_by(|a, b| b.cmp(a));
    paths
        .into_iter()
        .take(100)
        .filter_map(|path| serde_json::from_slice(&fs::read(path).ok()?).ok())
        .collect()
}

pub fn move_verified(
    source: &Path,
    destination: &Path,
    expected: Option<&str>,
    mut progress: impl FnMut(&str, u64, u64),
    mut prepared: impl FnMut(String) -> io::Result<()>,
) -> io::Result<()> {
    let source = safe_file(source)?;
    if classify_path_safety(&source) != PathSafety::UserFile {
        return Err(io::Error::other("Choose a personal file"));
    }
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::other("Choose an existing destination folder"))?;
    let name = destination
        .file_name()
        .ok_or_else(|| io::Error::other("Choose a destination filename"))?;
    let canonical_parent = parent.canonicalize()?;
    if normalized(parent) != normalized(&canonical_parent) || !canonical_parent.is_dir() {
        return Err(io::Error::other("Destination is unavailable or redirected"));
    }
    let destination = canonical_parent.join(name);
    if !local_volume(&destination) {
        return Err(io::Error::other("Choose a fixed or removable local disk"));
    }
    let target_drive =
        drive_letter(&destination).ok_or_else(|| io::Error::other("Choose a local drive"))?;
    if classify_path_safety(&destination) != PathSafety::UserFile {
        return Err(io::Error::other("Destination is protected"));
    }
    if normalized(&source) == normalized(&destination) || destination.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        ));
    }
    // Holding DELETE access with read-only sharing freezes source identity until disposition.
    let mut input = OpenOptions::new()
        .access_mode(GENERIC_READ_ACCESS | DELETE)
        .share_mode(FILE_SHARE_READ)
        .open(&source)?;
    let bytes = input.metadata()?.len();
    if free(&target_drive).is_none_or(|available| available < bytes) {
        return Err(io::Error::other(
            "Insufficient or unknown destination free space",
        ));
    }
    require_single_stream(&source)?;
    let metadata = input.metadata()?;
    if metadata.file_attributes() & (FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_READONLY) != 0 {
        return Err(io::Error::other(
            "Move encrypted or read-only files through Explorer",
        ));
    }
    progress("Reading source", 0, bytes);
    let digest = sha256(&mut input, |n| progress("Reading source", n, bytes))?;
    let digest_text = format!("{:x}", Sha256Hex(digest));
    if expected.is_some_and(|expected| expected != digest_text) {
        return Err(io::Error::other("File changed since the recorded move"));
    }
    prepared(digest_text)?;
    input.rewind()?;
    let mut copy = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ)
        .open(&destination)?;
    let verified = (|| -> io::Result<()> {
        let mut buffer = [0u8; 65536];
        let mut copied = 0;
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            copy.write_all(&buffer[..n])?;
            copied += n as u64;
            progress("Copying", copied, bytes);
        }
        copy.rewind()?;
        if sha256(&mut copy, |n| progress("Verifying destination", n, bytes))? != digest {
            return Err(io::Error::other("SHA-256 mismatch"));
        }
        copy.set_times(
            std::fs::FileTimes::new()
                .set_modified(metadata.modified()?)
                .set_created(metadata.created()?),
        )?;
        copy.sync_all()
    })();
    if let Err(err) = verified {
        return Err(io::Error::other(format!(
            "Source retained; inspect the incomplete destination copy ({err})"
        )));
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            input.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::other(format!(
            "Verified copy saved; source retained ({})",
            io::Error::last_os_error()
        )));
    }
    drop(input);
    if source.try_exists()? {
        return Err(io::Error::other(
            "Verified copy saved; source removal is pending",
        ));
    }
    Ok(())
}

const GENERIC_READ_ACCESS: u32 = 0x80000000;

pub fn allocated_tree(root: &Path) -> Option<u64> {
    let root = root.canonicalize().ok()?;
    let mut bytes = 0u64;
    let mut complete = true;
    let mut stack = vec![root];

    while let Some(dir) = stack.pop() {
        let res = crate::scanner::win_walk::read_dir_win32(&dir, |entry| {
            if entry.is_reparse {
                complete = false;
                return true;
            }
            if entry.is_dir {
                stack.push(dir.join(entry.name_os()));
            } else if let Some(size) = allocated(&dir.join(entry.name_os())) {
                bytes = bytes.saturating_add(size);
            } else {
                complete = false;
            }
            true
        });
        if res.is_err() {
            complete = false;
        }
    }
    complete.then_some(bytes)
}

pub fn file_availability(path: &Path) -> &'static str {
    if safe_file(path).is_err() {
        return "protected, unavailable or redirected";
    }
    if OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .is_ok()
    {
        "no conflicting open handle detected"
    } else {
        "in use or access denied"
    }
}

pub fn text_preview(path: &Path) -> io::Result<String> {
    let mut bytes = Vec::new();
    File::open(safe_file(path)?)?
        .take(32_768)
        .read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn using_processes(path: &Path) -> io::Result<Vec<String>> {
    use windows_sys::Win32::System::RestartManager::*;
    safe_file(path)?;
    let path = wide(path);
    let mut session = 0u32;
    let mut key = [0u16; (CCH_RM_SESSION_KEY + 1) as usize];
    let status = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let result = (|| {
        let status = unsafe {
            RmRegisterResources(
                session,
                1,
                &path.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut needed = 0;
        let mut count = 0;
        let mut reasons = 0;
        let status = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut count,
                std::ptr::null_mut(),
                &mut reasons,
            )
        };
        if status == 0 {
            return Ok(Vec::new());
        }
        if status != 234 || needed > 1024 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut entries = vec![RM_PROCESS_INFO::default(); needed as usize];
        count = needed;
        let status = unsafe {
            RmGetList(
                session,
                &mut needed,
                &mut count,
                entries.as_mut_ptr(),
                &mut reasons,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(entries
            .into_iter()
            .take(count as usize)
            .map(|entry| {
                let end = entry
                    .strAppName
                    .iter()
                    .position(|&n| n == 0)
                    .unwrap_or(entry.strAppName.len());
                format!(
                    "{} (PID {})",
                    String::from_utf16_lossy(&entry.strAppName[..end]),
                    entry.Process.dwProcessId
                )
            })
            .collect())
    })();
    unsafe { RmEndSession(session) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalized_folder_comparison_respects_boundaries() {
        assert!(inside(
            Path::new(r"\\?\C:\Data\File.txt"),
            Path::new(r"c:\data")
        ));
        assert!(!inside(
            Path::new(r"C:\Database\File.txt"),
            Path::new(r"c:\data")
        ));
        assert!(inside(Path::new(r"C:\data"), Path::new(r"C:\")));
    }

    #[test]
    fn verified_move_preserves_source_on_collision_and_restores_verified_copy() -> io::Result<()> {
        let dir = std::env::current_dir()?.join(format!(
            "dm-move-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&dir)?;
        let result = (|| -> io::Result<()> {
            let source = dir.join("source.txt");
            let target = dir.join("destination.txt");
            fs::write(&source, b"original file content")?;
            fs::write(&target, b"existing destination")?;
            assert_eq!(
                move_verified(&source, &target, None, |_, _, _| {}, |_| Ok(()))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read(&source)?, b"original file content");
            assert_eq!(fs::read(&target)?, b"existing destination");
            fs::remove_file(&target)?;
            let exclusive = OpenOptions::new().read(true).share_mode(0).open(&source)?;
            assert!(move_verified(&source, &target, None, |_, _, _| {}, |_| Ok(())).is_err());
            assert!(!target.exists());
            drop(exclusive);
            let mut digest = None;
            move_verified(
                &source,
                &target,
                None,
                |_, _, _| {},
                |value| {
                    digest = Some(value);
                    Ok(())
                },
            )?;
            assert!(!source.exists());
            assert_eq!(fs::read(&target)?, b"original file content");
            assert!(
                move_verified(
                    &target,
                    &source,
                    Some("wrong digest"),
                    |_, _, _| {},
                    |_| Ok(())
                )
                .is_err()
            );
            assert!(target.exists());
            move_verified(
                &target,
                &source,
                digest.as_deref(),
                |_, _, _| {},
                |_| Ok(()),
            )?;
            assert_eq!(fs::read(&source)?, b"original file content");
            assert!(!target.exists());
            Ok(())
        })();
        let cleanup = fs::remove_dir_all(&dir);
        result.and(cleanup)
    }

    #[test]
    fn preferences_backward_compat_deserializes_legacy_json() {
        let legacy = r#"{
            "monitor": {
                "enabled": true,
                "autostart": false,
                "daily": true,
                "hour": 18,
                "minute": 0,
                "ram_alert": true,
                "disk_alert": true,
                "drive": "C"
            },
            "low_gib": 25,
            "protected": [],
            "watch": []
        }"#;
        let parsed: Preferences = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.low_gib, 25);
        assert!(!parsed.explorer_context_menu);
        assert_eq!(parsed.auto_clean, AutoCleanConfig::default());
        assert!(!parsed.auto_clean.enabled);
        assert_eq!(parsed.auto_clean.bloat_spike_gib, 5);
        assert_eq!(parsed.auto_clean.bloat_spike_pct, 25);
        assert_eq!(parsed.auto_clean.max_cache_age_days, 14);
        assert!(parsed.auto_clean.target_allowlist.is_empty());
        assert_eq!(parsed.auto_clean.last_run_epoch, 0);
        assert!(parsed.monitor.bloat_alert);
    }

    #[test]
    fn daily_cleanup_requires_selected_targets_and_runs_once_after_local_schedule() {
        use chrono::TimeZone;
        let mut cfg = AutoCleanConfig {
            enabled: true,
            permanent_cleanup_confirmed: true,
            ..Default::default()
        };
        let now = Local.with_ymd_and_hms(2026, 11, 29, 19, 0, 0).single().unwrap();
        assert!(!cfg.due(now, None));
        cfg.target_allowlist.push(PathBuf::from(r"C:\Users\Example\AppData\Local\Temp"));
        assert!(!cfg.due(now - chrono::Duration::hours(2), None));
        assert!(cfg.due(now, now.date_naive().pred_opt()));
        assert!(!cfg.due(now, Some(now.date_naive())));
        cfg.permanent_cleanup_confirmed = false;
        assert!(!cfg.due(now, None));
    }
}
