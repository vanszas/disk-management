//! HKCU-only Windows Explorer context menu registration for DiskManagement.
//!
//! Writes strictly under `HKEY_CURRENT_USER\Software\Classes` so enabling or
//! disabling Explorer integration never requires UAC elevation.

use std::io;
use std::path::Path;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

const MENU_LABEL: &str = "Scan with DiskManagement";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContextTarget {
    shell_subkey: &'static str,
    command_subkey: &'static str,
    target_arg: &'static str,
}

const TARGETS: [ContextTarget; 2] = [
    ContextTarget {
        shell_subkey: r"Software\Classes\Directory\shell\DiskManagement",
        command_subkey: r"Software\Classes\Directory\shell\DiskManagement\command",
        target_arg: "%1",
    },
    ContextTarget {
        shell_subkey: r"Software\Classes\Directory\Background\shell\DiskManagement",
        command_subkey: r"Software\Classes\Directory\Background\shell\DiskManagement\command",
        target_arg: "%V",
    },
];

/// Returns `true` when both Directory and Directory\Background HKCU context menu entries exist.
#[cfg_attr(test, allow(dead_code))]
pub fn is_registered() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    TARGETS.iter().all(|target| {
        hkcu.open_subkey_with_flags(target.command_subkey, KEY_READ)
            .and_then(|key| key.get_value::<String, _>(""))
            .is_ok_and(|cmd| is_registered_command_value(&cmd))
    })
}

/// Registers HKCU Explorer context menu entries for folders and folder backgrounds.
#[cfg_attr(test, allow(dead_code))]
pub fn register(exe: &Path) -> io::Result<()> {
    let icon = build_icon_value(exe)?;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    for target in TARGETS {
        let command = build_scan_command(exe, target.target_arg)?;
        let (shell_key, _) = hkcu.create_subkey(target.shell_subkey)?;
        shell_key.set_value("", &MENU_LABEL)?;
        shell_key.set_value("Icon", &icon)?;

        let (command_key, _) = hkcu.create_subkey(target.command_subkey)?;
        command_key.set_value("", &command)?;
    }

    Ok(())
}

/// Removes HKCU Explorer context menu entries for DiskManagement (idempotent if absent).
#[cfg_attr(test, allow(dead_code))]
pub fn unregister() -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    for target in TARGETS {
        match hkcu.delete_subkey_all(target.shell_subkey) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }

    Ok(())
}

pub fn register_locked_files(exe: &Path) -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (extension, _) = hkcu.create_subkey(r"Software\Classes\.dmlock")?;
    let previous = match extension.get_value::<String, _>("") {
        Ok(value) => value,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    if !previous.is_empty() && previous != "DiskManagement.LockedItem" {
        return Err(io::Error::other(
            "Choose DiskManagement as the default app for .dmlock in Windows Settings.",
        ));
    }
    let (handler, _) = hkcu.create_subkey(r"Software\Classes\DiskManagement.LockedItem")?;
    handler.set_value("", &"DiskManagement locked item")?;
    let (command, _) = handler.create_subkey(r"shell\open\command")?;
    command.set_value("", &build_unlock_command(exe)?)?;
    extension.set_value("", &"DiskManagement.LockedItem")?;
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    Ok(())
}

fn build_unlock_command(exe: &Path) -> io::Result<String> {
    Ok(format!(
        r#"{} --unlock "%1""#,
        quote_windows_arg(&normalize_exe_path(exe)?)
    ))
}

fn is_registered_command_value(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    !trimmed.is_empty() && trimmed.contains("--scan")
}

fn normalize_exe_path(exe: &Path) -> io::Result<String> {
    if exe.as_os_str().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Executable path cannot be empty",
        ));
    }

    let raw = exe.to_string_lossy();
    if raw.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Executable path contains invalid control characters",
        ));
    }

    let normalized = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };

    if normalized.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Executable path cannot be blank",
        ));
    }

    Ok(normalized)
}

/// Quotes an argument according to Windows `CommandLineToArgvW` escaping rules.
fn quote_windows_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;

    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }

    // Escape trailing backslashes so they do not escape the closing quote.
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

fn build_scan_command(exe: &Path, target_arg: &str) -> io::Result<String> {
    let normalized = normalize_exe_path(exe)?;
    let quoted_exe = quote_windows_arg(&normalized);
    Ok(format!("{quoted_exe} --scan \"{target_arg}\""))
}

fn build_icon_value(exe: &Path) -> io::Result<String> {
    let normalized = normalize_exe_path(exe)?;
    Ok(format!("{},0", quote_windows_arg(&normalized)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_simple_and_spaced_exe_paths() {
        assert_eq!(
            quote_windows_arg(r"C:\Tools\disk-management.exe"),
            r#""C:\Tools\disk-management.exe""#
        );
        assert_eq!(
            quote_windows_arg(r"C:\Program Files\Disk Management\disk-management.exe"),
            r#""C:\Program Files\Disk Management\disk-management.exe""#
        );
    }

    #[test]
    fn escapes_embedded_quotes_and_trailing_backslashes() {
        assert_eq!(
            quote_windows_arg(r#"C:\dir\"quoted"\app.exe"#),
            r#""C:\dir\\\"quoted\"\app.exe""#
        );
        assert_eq!(quote_windows_arg(r"C:\dir\"), r#""C:\dir\\""#);
    }

    #[test]
    fn strips_extended_length_prefix_and_rejects_invalid_paths() {
        assert_eq!(
            normalize_exe_path(Path::new(r"\\?\C:\Apps\disk-management.exe")).unwrap(),
            r"C:\Apps\disk-management.exe"
        );
        assert_eq!(
            normalize_exe_path(Path::new(r"\\?\UNC\fileserver\share\disk-management.exe")).unwrap(),
            r"\\fileserver\share\disk-management.exe"
        );

        assert_eq!(
            normalize_exe_path(Path::new("")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            normalize_exe_path(Path::new("   ")).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            normalize_exe_path(Path::new("C:\\bad\npath.exe"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn builds_directory_and_background_scan_commands() {
        let exe = Path::new(r"C:\Program Files\DiskManagement\disk-management.exe");
        assert_eq!(
            build_scan_command(exe, TARGETS[0].target_arg).unwrap(),
            r#""C:\Program Files\DiskManagement\disk-management.exe" --scan "%1""#
        );
        assert_eq!(
            build_scan_command(exe, TARGETS[1].target_arg).unwrap(),
            r#""C:\Program Files\DiskManagement\disk-management.exe" --scan "%V""#
        );
    }

    #[test]
    fn builds_icon_value_with_index_zero() {
        let exe = Path::new(r"C:\Program Files\DiskManagement\disk-management.exe");
        assert_eq!(
            build_icon_value(exe).unwrap(),
            r#""C:\Program Files\DiskManagement\disk-management.exe",0"#
        );
    }

    #[test]
    fn registry_key_helpers_stay_under_hkcu_classes() {
        assert_eq!(
            TARGETS[0].shell_subkey,
            r"Software\Classes\Directory\shell\DiskManagement"
        );
        assert_eq!(
            TARGETS[0].command_subkey,
            r"Software\Classes\Directory\shell\DiskManagement\command"
        );
        assert_eq!(
            TARGETS[1].shell_subkey,
            r"Software\Classes\Directory\Background\shell\DiskManagement"
        );
        assert_eq!(
            TARGETS[1].command_subkey,
            r"Software\Classes\Directory\Background\shell\DiskManagement\command"
        );
        for target in TARGETS {
            assert!(target.shell_subkey.starts_with(r"Software\Classes\"));
            assert_eq!(
                target.command_subkey,
                format!(r"{}\command", target.shell_subkey)
            );
        }
    }

    #[test]
    fn command_value_validator_checks_scan_flag() {
        assert!(is_registered_command_value(
            r#""C:\Tools\disk-management.exe" --scan "%1""#
        ));
        assert!(!is_registered_command_value(""));
        assert!(!is_registered_command_value("   "));
        assert!(!is_registered_command_value(
            r#""C:\Tools\disk-management.exe""#
        ));
    }
}
