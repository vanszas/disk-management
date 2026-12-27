use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathSafety {
    AllowedCache,
    UserFile,
    ProtectedSystem(&'static str),
}

impl PathSafety {
    pub fn protected_reason(&self) -> Option<&'static str> {
        match self {
            PathSafety::ProtectedSystem(r) => Some(r),
            _ => None,
        }
    }
}

struct CachedEnv {
    system_root: String,
    temp: Option<String>,
    tmp: Option<String>,
    explicit_caches: Vec<String>,
    profile_anchors: Vec<String>,
    fast_skip_dirs: Vec<String>,
}

static CACHED_ENV: OnceLock<CachedEnv> = OnceLock::new();

fn cached_env() -> &'static CachedEnv {
    CACHED_ENV.get_or_init(|| {
        let system_root = env_norm("SystemRoot").unwrap_or_else(|| r"c:\windows".to_string());
        let temp = env_norm("TEMP");
        let tmp = env_norm("TMP");
        let user_profile = env_norm("USERPROFILE");

        let explicit_caches = vec![
            format!(r"{system_root}\temp"),
            format!(r"{system_root}\softwaredistribution\download"),
            format!(
                r"{system_root}\serviceprofiles\networkservice\appdata\local\microsoft\windows\deliveryoptimization\cache"
            ),
            r"c:\windows\temp".to_string(),
            r"c:\windows\softwaredistribution\download".to_string(),
            r"c:\windows\serviceprofiles\networkservice\appdata\local\microsoft\windows\deliveryoptimization\cache".to_string(),
        ];

        let profile_anchors = if let Some(ref up) = user_profile {
            vec![
                up.clone(),
                format!(r"{up}\desktop"),
                format!(r"{up}\documents"),
                format!(r"{up}\downloads"),
                format!(r"{up}\pictures"),
                format!(r"{up}\music"),
                format!(r"{up}\videos"),
                format!(r"{up}\appdata"),
                format!(r"{up}\appdata\local"),
                format!(r"{up}\appdata\roaming"),
                format!(r"{up}\appdata\locallow"),
            ]
        } else {
            Vec::new()
        };

        let skip_subs = [
            "winsxs",
            "system32",
            "syswow64",
            "servicing",
            "driverstore",
            "installer",
            "microsoft.net",
            "assembly",
            "diagnostics",
            "inf",
        ];
        let mut fast_skip_dirs = Vec::with_capacity(skip_subs.len() * 2);
        for sub in skip_subs {
            fast_skip_dirs.push(format!(r"{system_root}\{sub}"));
            let fallback = format!(r"c:\windows\{sub}");
            if !fast_skip_dirs.contains(&fallback) {
                fast_skip_dirs.push(fallback);
            }
        }

        CachedEnv {
            system_root,
            temp,
            tmp,
            explicit_caches,
            profile_anchors,
            fast_skip_dirs,
        }
    })
}

fn normalize_path(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(stripped) = s.strip_prefix("\\\\?\\") {
        s = stripped.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

fn dir_matches_or_inside(norm_path: &str, dir_norm: &str) -> bool {
    if dir_norm.is_empty() {
        return false;
    }
    norm_path == dir_norm
        || (norm_path.starts_with(dir_norm)
            && norm_path.as_bytes().get(dir_norm.len()) == Some(&b'\\'))
}

fn contains_segment_or_ends(norm_path: &str, suffix: &str) -> bool {
    if let Some(pos) = norm_path.find(suffix) {
        let end = pos + suffix.len();
        end == norm_path.len() || norm_path.as_bytes().get(end) == Some(&b'\\')
    } else {
        false
    }
}

fn env_norm(var: &str) -> Option<String> {
    env::var_os(var).map(|v| normalize_path(&PathBuf::from(v)))
}

fn is_under_protected_os_or_program_root(norm: &str, system_root: &str) -> bool {
    dir_matches_or_inside(norm, system_root)
        || dir_matches_or_inside(norm, r"c:\windows")
        || dir_matches_or_inside(norm, r"c:\program files")
        || dir_matches_or_inside(norm, r"c:\program files (x86)")
        || contains_segment_or_ends(norm, r"\windowsapps")
}

/// Fast-mode skip filter for massive protected OS internals and VCS metadata.
pub fn is_fast_scan_skip_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if name.eq_ignore_ascii_case(".git") {
        return true;
    }
    const SKIP_NAMES: &[&str] = &[
        "winsxs",
        "system32",
        "syswow64",
        "servicing",
        "driverstore",
        "installer",
        "microsoft.net",
        "assembly",
        "diagnostics",
        "inf",
    ];
    if !SKIP_NAMES.iter().any(|s| name.eq_ignore_ascii_case(s)) {
        return false;
    }
    let norm = normalize_path(path);
    cached_env().fast_skip_dirs.iter().any(|d| norm == *d)
}

fn ollama_model_store(path: &Path) -> bool {
    let normalized = normalize_path(path);
    contains_segment_or_ends(&normalized, r"\.ollama\models")
        || env_norm("OLLAMA_MODELS").is_some_and(|root| dir_matches_or_inside(&normalized, &root))
}

pub(crate) fn is_ai_model_file(path: &Path) -> bool {
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
    ["gguf", "safetensors"].iter().any(|ext| extension.eq_ignore_ascii_case(ext))
        || (ollama_model_store(path) && (
            path.file_name().and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("sha256-"))
            || normalize_path(path).contains(r"\manifests\")
        ))
}

/// Classifies a filesystem path as cache, user data, or protected.
pub fn classify_path_safety(path: &Path) -> PathSafety {
    if ollama_model_store(path) {
        return PathSafety::ProtectedSystem("Ollama model store. Remove models using ollama rm <name>.");
    }
    if crate::storage::user_protected(path, false) {
        return PathSafety::ProtectedSystem("Folder protected by you");
    }
    let env = cached_env();
    let norm = normalize_path(path);
    if norm.as_bytes().get(1..3) == Some(b":\\") {
        let relative = &norm[3..];
        if relative.is_empty() {
            return PathSafety::ProtectedSystem("Drive root");
        }
        if relative == "users" || relative.strip_prefix("users\\")
            .is_some_and(|profile| !profile.is_empty() && !profile.contains('\\'))
        {
            return PathSafety::ProtectedSystem("Windows profile folder. Removing it can break sign-in or erase user data.");
        }
        if relative == "programdata" {
            return PathSafety::ProtectedSystem("Windows shared application data folder");
        }
    }
    if [r"\steamapps\common", r"\xboxgames", r"\epic games", r"\gog galaxy\games"]
        .iter().any(|root| contains_segment_or_ends(&norm, root))
        || norm.get(2..).is_some_and(|root| {
            dir_matches_or_inside(root, r"\program files")
                || dir_matches_or_inside(root, r"\program files (x86)")
        })
    {
        return PathSafety::ProtectedSystem("Installed software; move through its launcher or Windows Settings");
    }
    if contains_segment_or_ends(&norm, r"\appdata\local\docker\wsl\disk") {
        return PathSafety::ProtectedSystem("Docker virtual disk; use Docker storage tools");
    }

    if env
        .explicit_caches
        .iter()
        .any(|c| dir_matches_or_inside(&norm, c))
    {
        return PathSafety::AllowedCache;
    }

    if let Some(ref temp_dir) = env.temp {
        if dir_matches_or_inside(&norm, temp_dir) {
            return PathSafety::AllowedCache;
        }
    }
    if let Some(ref tmp_dir) = env.tmp {
        if dir_matches_or_inside(&norm, tmp_dir) {
            return PathSafety::AllowedCache;
        }
    }

    const KNOWN_CACHE_SUFFIXES: &[&str] = &[
        r"\appdata\local\temp",
        r"\appdata\local\crashdumps",
        r"\appdata\local\d3dscache",
        r"\appdata\local\nvidia\dxcache",
        r"\appdata\local\nvidia\glcache",
        r"\appdata\local\amd\dxcache",
        r"\appdata\local\google\chrome\user data\default\cache",
        r"\appdata\local\microsoft\edge\user data\default\cache",
        r"\appdata\local\pip\cache",
        r"\appdata\local\npm-cache",
        r"\appdata\roaming\npm-cache",
        r"\appdata\local\uv\cache",
        r"\appdata\local\pnpm\store",
        r"\appdata\roaming\adobe\common\media cache files",
        r"\appdata\roaming\adobe\common\media cache",
        r"\appdata\local\unrealengine\common\deriveddatacache",
        r"\.cargo\registry\cache",
        r"\.nuget\packages",
        r"\.gradle\caches",
        r"\.cache\huggingface",
        r"\.cache\torch",
    ];
    if KNOWN_CACHE_SUFFIXES
        .iter()
        .any(|s| contains_segment_or_ends(&norm, s))
    {
        return PathSafety::AllowedCache;
    }

    // Dev bloat folders only when outside OS / Program Files directories
    if !is_under_protected_os_or_program_root(&norm, &env.system_root) {
        const DEV_SUFFIXES: &[&str] = &[
            r"\node_modules",
            r"\target",
            r"\.venv",
            r"\venv",
            r"\deriveddatacache",
        ];
        if DEV_SUFFIXES
            .iter()
            .any(|s| contains_segment_or_ends(&norm, s))
        {
            return PathSafety::AllowedCache;
        }
    }

    // Critical root / boot / virtual memory / registry hive files
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    if matches!(
        file_name.as_str(),
        "pagefile.sys"
            | "hiberfil.sys"
            | "swapfile.sys"
            | "bootmgr"
            | "bootnxt"
            | "ntldr"
            | "dumpstack.log"
            | "dumpstack.log.tmp"
    ) {
        return PathSafety::ProtectedSystem("Windows Virtual Memory / Boot File");
    }

    if matches!(
        file_name.as_str(),
        "ntuser.dat"
            | "ntuser.dat.log1"
            | "ntuser.dat.log2"
            | "usrclass.dat"
            | "sam"
            | "system"
            | "software"
            | "security"
            | "default"
    ) {
        return PathSafety::ProtectedSystem("Windows Registry Hive");
    }

    // Protected Windows & Program directories
    if dir_matches_or_inside(&norm, &env.system_root) || dir_matches_or_inside(&norm, r"c:\windows")
    {
        return PathSafety::ProtectedSystem("Windows OS System File");
    }

    if dir_matches_or_inside(&norm, r"c:\program files")
        || dir_matches_or_inside(&norm, r"c:\program files (x86)")
        || contains_segment_or_ends(&norm, r"\windowsapps")
    {
        return PathSafety::ProtectedSystem("Installed Application Binary (Use Uninstaller)");
    }

    if dir_matches_or_inside(&norm, r"c:\programdata\microsoft")
        || dir_matches_or_inside(&norm, r"c:\programdata\package cache")
    {
        return PathSafety::ProtectedSystem("Windows ProgramData / Installer Cache");
    }

    const BOOT_RECOVERY_PREFIXES: &[&str] = &[
        r"c:\recovery",
        r"c:\efi",
        r"c:\boot",
        r"c:\$recycle.bin",
        r"c:\system volume information",
        r"c:\config.msi",
    ];
    if BOOT_RECOVERY_PREFIXES
        .iter()
        .any(|p| dir_matches_or_inside(&norm, p))
        || contains_segment_or_ends(&norm, r"\$recycle.bin")
        || contains_segment_or_ends(&norm, r"\system volume information")
    {
        return PathSafety::ProtectedSystem("Windows Boot / Recovery Partition");
    }

    if contains_segment_or_ends(&norm, r"\appdata\local\microsoft\windows")
        || contains_segment_or_ends(&norm, r"\appdata\local\microsoft\windowsapps")
        || contains_segment_or_ends(&norm, r"\appdata\roaming\microsoft\windows")
        || contains_segment_or_ends(&norm, r"\appdata\local\packages")
    {
        return PathSafety::ProtectedSystem("Windows Shell / AppData System Component");
    }

    if env.profile_anchors.iter().any(|a| norm == *a) {
        return PathSafety::ProtectedSystem("Core User Profile Directory");
    }

    // Critical system/driver extensions
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "sys" | "drv" | "efi" | "cat" | "mum" | "manifest")
        || (ext == "msi" && dir_matches_or_inside(&norm, r"c:\windows\installer"))
    {
        return PathSafety::ProtectedSystem("System Driver / Kernel Module");
    }

    PathSafety::UserFile
}

/// Returns a protection reason if an installed app is a core OS component, runtime, or driver.
pub fn classify_app_safety(
    name: &str,
    publisher: &str,
    install_location: Option<&Path>,
) -> Option<&'static str> {
    let name_lc = name.to_lowercase();
    let pub_lc = publisher.to_lowercase();

    if let Some(loc) = install_location {
        let loc_norm = normalize_path(loc);
        let sys_root = &cached_env().system_root;
        if dir_matches_or_inside(&loc_norm, sys_root)
            || dir_matches_or_inside(&loc_norm, r"c:\windows")
        {
            return Some("Windows OS Component");
        }
    }

    let is_vcpp_runtime = name_lc.contains("visual c++")
        && (name_lc.contains("redistributable")
            || name_lc.contains("runtime")
            || name_lc.contains("minimum runtime")
            || name_lc.contains("additional runtime"));

    if is_vcpp_runtime
        || name_lc.contains("microsoft .net")
        || name_lc.contains(".net runtime")
        || name_lc.contains(".net desktop runtime")
        || name_lc.contains("asp.net core")
        || name_lc.contains("webview2")
        || name_lc.contains("windows software development kit")
        || name_lc.contains("windows sdk")
        || name_lc.contains("directx")
        || name_lc.contains("vulkan runtime")
        || name_lc.contains("msxml")
    {
        return Some("Critical Runtime / Redistributable");
    }

    if name_lc.contains("driver")
        || name_lc.contains("chipset")
        || name_lc.contains("nvidia graphics")
        || name_lc.contains("nvidia physx")
        || name_lc.contains("nvidia hd audio")
        || name_lc.contains("nvidia frameview")
        || name_lc.contains("amd software")
        || name_lc.contains("intel(r) graphics")
        || name_lc.contains("intel(r) management engine")
        || name_lc.contains("intel(r) rapid storage")
        || name_lc.contains("intel(r) wireless")
        || name_lc.contains("realtek")
        || name_lc.contains("windows driver package")
    {
        return Some("Hardware Driver / Core Service");
    }

    if pub_lc.contains("microsoft")
        && (name_lc.contains("update health tools")
            || name_lc.contains("windows pc health")
            || name_lc.contains("microsoft edge")
            || name_lc.contains("onedrive")
            || name_lc.contains("security")
            || name_lc.contains("defender"))
    {
        return Some("Microsoft Core Component");
    }

    None
}

#[cfg(test)]
mod protected_profile_tests {
    use super::*;

    #[test]
    fn blocks_whole_profile_and_system_folders_without_blocking_personal_files() {
        for path in [
            "C:/", "C:/Users", "C:/Users/OtherAccount", "D:/Users", "C:/ProgramData",
            "C:/Windows", "C:/Program Files", "C:/pagefile.sys", "C:/hiberfil.sys",
        ] {
            assert!(classify_path_safety(Path::new(path)).protected_reason().is_some(), "{path}");
        }
        for path in ["C:/Users/OtherAccount/Documents/report.txt", "C:/UsersBackup/project"] {
            assert_eq!(classify_path_safety(Path::new(path)), PathSafety::UserFile, "{path}");
        }
    }
}
