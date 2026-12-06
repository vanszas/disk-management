use crate::storage;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const APP_AUTHOR: &str = "vanszas";
pub const GITHUB_PROFILE_URL: &str = "https://github.com/vanszas";
pub const GITHUB_REPO_URL: &str = "https://github.com/vanszas/disk-management";
pub const GITHUB_RELEASES_URL: &str = "https://github.com/vanszas/disk-management/releases";
pub const GITHUB_LATEST_API: &str =
    "https://api.github.com/repos/vanszas/disk-management/releases/latest";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: String,
    pub html_url: String,
    pub body: String,
    pub published_at: String,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: u64,
    pub asset_sha256: Option<String>,
    pub sums_url: Option<String>,
    pub is_newer: bool,
}

#[derive(Clone, Debug)]
pub enum UpdateEvent {
    CheckDone(Result<ReleaseInfo, String>),
    DownloadProgress { downloaded: u64, total: u64 },
    DownloadReady(PathBuf),
    DownloadFailed(String),
}

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, is_pre) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, is_pre))
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let Some((cmaj, cmin, cpat, cpre)) = parse_semver_tuple(current) else {
        return false;
    };
    let Some((nmaj, nmin, npat, npre)) = parse_semver_tuple(candidate) else {
        return false;
    };
    match (nmaj, nmin, npat).cmp(&(cmaj, cmin, cpat)) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => cpre && !npre,
    }
}

pub fn is_trusted_download_url(url: &str) -> bool {
    url.starts_with("https://github.com/vanszas/disk-management/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

pub fn parse_sha256sums(text: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim().to_ascii_lowercase();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        let clean_file = file.trim_start_matches('*').to_ascii_lowercase();
        if clean_file == target && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn parse_latest_release(json: &[u8], current_version: &str) -> Result<ReleaseInfo, String> {
    let val: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("Invalid GitHub response: {e}"))?;
    if let Some(msg) = val.get("message").and_then(|v| v.as_str()) {
        return Err(format!("GitHub API: {msg}"));
    }
    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Latest release tag missing".to_string())?
        .to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(&tag)
        .to_string();
    let html_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(GITHUB_RELEASES_URL)
        .to_string();
    let body = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = val
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(10)
        .collect();

    let assets = val
        .get("assets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut chosen_exe: Option<&serde_json::Value> = None;
    let mut sums_url: Option<String> = None;
    for asset in &assets {
        let aname = asset
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let lower = aname.to_ascii_lowercase();
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if lower == "sha256sums.txt" && is_trusted_download_url(url) {
            sums_url = Some(url.to_string());
        } else if lower.ends_with(".exe") && is_trusted_download_url(url) {
            let preferred = lower.contains("windows") || lower.contains("x64") || lower.contains("disk-management");
            if chosen_exe.is_none() || preferred {
                chosen_exe = Some(asset);
            }
        }
    }

    let (asset_name, asset_url, asset_size, asset_sha256) = if let Some(a) = chosen_exe {
        let aname = a
            .get("name")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let url = a
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .filter(|u| is_trusted_download_url(u))
            .map(ToString::to_string);
        let size = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
        let digest = a
            .get("digest")
            .and_then(|v| v.as_str())
            .and_then(|s| s.strip_prefix("sha256:"))
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(|h| h.to_ascii_lowercase());
        (aname, url, size, digest)
    } else {
        (None, None, 0, None)
    };

    Ok(ReleaseInfo {
        is_newer: is_newer_version(current_version, &version),
        tag,
        name,
        html_url,
        body,
        published_at,
        asset_name,
        asset_url,
        asset_size,
        asset_sha256,
        sums_url,
    })
}

fn curl_user_agent() -> String {
    format!("DiskManagement/{CURRENT_VERSION} (https://github.com/vanszas/disk-management)")
}

pub fn extract_tag_from_release_url(url: &str) -> Option<String> {
    let (_, after) = url.split_once("/releases/tag/")?;
    let tag = after
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if tag.is_empty() {
        None
    } else {
        Some(tag.to_owned())
    }
}

pub fn parse_head_content_length(headers: &str) -> (bool, u64) {
    let mut last_ok = false;
    let mut last_len = 0u64;
    for raw in headers.lines() {
        let line = raw.trim();
        if line.starts_with("HTTP/") {
            last_ok = line.split_whitespace().nth(1) == Some("200");
        } else if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
            && let Ok(n) = v.trim().parse::<u64>()
        {
            last_len = n;
        }
    }
    (last_ok, last_len)
}

pub fn fetch_latest_via_web_redirect(current_version: &str) -> Result<ReleaseInfo, String> {
    let ua = curl_user_agent();
    let latest_url = format!("{GITHUB_RELEASES_URL}/latest");
    let out = Command::new("curl.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-sSI",
            "-L",
            "--connect-timeout",
            "10",
            "--max-time",
            "20",
            "-o",
            "NUL",
            "-w",
            "%{url_effective}",
            "-H",
            &format!("User-Agent: {ua}"),
            &latest_url,
        ])
        .output()
        .map_err(|e| format!("Could not invoke curl.exe: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("Release lookup failed (curl exit {:?})", out.status.code())
        } else {
            err
        });
    }
    let effective = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let tag = extract_tag_from_release_url(&effective)
        .ok_or_else(|| "Could not determine latest tag from GitHub release redirect.".to_owned())?;
    let version = tag.trim_start_matches(['v', 'V']).to_owned();

    let asset_name = format!("disk-management-{tag}-windows-x64.exe");
    let candidate_url = format!("{GITHUB_RELEASES_URL}/download/{tag}/{asset_name}");
    let candidate_sums = format!("{GITHUB_RELEASES_URL}/download/{tag}/SHA256SUMS.txt");

    let head_out = Command::new("curl.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-sSI",
            "-L",
            "--connect-timeout",
            "10",
            "--max-time",
            "20",
            "-H",
            &format!("User-Agent: {ua}"),
            &candidate_url,
        ])
        .output()
        .ok();
    let (ok_asset, size) = head_out
        .as_ref()
        .filter(|o| o.status.success())
        .map(|o| parse_head_content_length(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or((false, 0));

    let (resolved_name, resolved_url, resolved_size) =
        if ok_asset && is_trusted_download_url(&candidate_url) {
            (Some(asset_name), Some(candidate_url), size)
        } else {
            (None, None, 0)
        };
    let sums_url = is_trusted_download_url(&candidate_sums).then_some(candidate_sums);

    Ok(ReleaseInfo {
        is_newer: is_newer_version(current_version, &version),
        name: format!("DiskManagement {tag}"),
        tag,
        html_url: effective,
        body: String::new(),
        published_at: String::new(),
        asset_name: resolved_name,
        asset_url: resolved_url,
        asset_size: resolved_size,
        asset_sha256: None,
        sums_url,
    })
}

pub fn spawn_check(tx: Sender<UpdateEvent>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let ua = curl_user_agent();
        let output = Command::new("curl.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-sSLf",
                "--connect-timeout",
                "10",
                "--max-time",
                "25",
                "-H",
                "Accept: application/vnd.github+json",
                "-H",
                &format!("User-Agent: {ua}"),
                GITHUB_LATEST_API,
            ])
            .output();
        let api_res = match output {
            Ok(out) if out.status.success() => parse_latest_release(&out.stdout, CURRENT_VERSION),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if err.is_empty() {
                    Err(format!("Update check failed (curl exit {:?})", out.status.code()))
                } else {
                    Err(err)
                }
            }
            Err(e) => Err(format!("Could not invoke curl.exe: {e}")),
        };
        let res = match api_res {
            Ok(info) => Ok(info),
            Err(_) => fetch_latest_via_web_redirect(CURRENT_VERSION),
        };
        let _ = tx.send(UpdateEvent::CheckDone(res));
        ctx.request_repaint();
    });
}

fn sha256_file(path: &Path) -> io::Result<(String, bool)> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 2];
    let n = file.read(&mut header)?;
    let is_mz = n == 2 && header == *b"MZ";
    let mut hasher = Sha256::new();
    hasher.update(&header[..n]);
    let mut buf = [0u8; 65536];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    let digest = hasher.finalize();
    let hex = digest.iter().map(|b| format!("{b:02x}")).collect();
    Ok((hex, is_mz))
}

fn fetch_sums_hash(sums_url: &str, asset_name: &str) -> Option<String> {
    if !is_trusted_download_url(sums_url) {
        return None;
    }
    let ua = curl_user_agent();
    let out = Command::new("curl.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-sSLf",
            "--connect-timeout",
            "10",
            "--max-time",
            "20",
            "-H",
            &format!("User-Agent: {ua}"),
            sums_url,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_sha256sums(&text, asset_name)
}

pub fn spawn_download(release: ReleaseInfo, tx: Sender<UpdateEvent>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let Some(url) = release.asset_url.clone() else {
            let _ = tx.send(UpdateEvent::DownloadFailed(
                "No Windows .exe asset found in latest release.".into(),
            ));
            ctx.request_repaint();
            return;
        };
        if !is_trusted_download_url(&url) {
            let _ = tx.send(UpdateEvent::DownloadFailed(
                "Blocked untrusted download host.".into(),
            ));
            ctx.request_repaint();
            return;
        }
        let updates_dir = storage::data_dir().join("updates");
        if let Err(e) = fs::create_dir_all(&updates_dir) {
            let _ = tx.send(UpdateEvent::DownloadFailed(e.to_string()));
            ctx.request_repaint();
            return;
        }
        let raw_name = release
            .asset_name
            .clone()
            .unwrap_or_else(|| format!("disk-management-{}.exe", release.tag));
        let safe_name: String = raw_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .collect();
        let final_path = updates_dir.join(&safe_name);
        let part_path = updates_dir.join(format!("{safe_name}.part"));
        let _ = fs::remove_file(&part_path);

        let ua = curl_user_agent();
        let mut child = match Command::new("curl.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-sSLf",
                "--connect-timeout",
                "15",
                "--max-time",
                "300",
                "-H",
                &format!("User-Agent: {ua}"),
                "-o",
            ])
            .arg(&part_path)
            .arg(&url)
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(UpdateEvent::DownloadFailed(format!("curl.exe failed: {e}")));
                ctx.request_repaint();
                return;
            }
        };

        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) => {
                    let downloaded = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
                    let _ = tx.send(UpdateEvent::DownloadProgress {
                        downloaded,
                        total: release.asset_size,
                    });
                    ctx.request_repaint();
                    std::thread::sleep(Duration::from_millis(120));
                }
                Err(e) => break Err(e),
            }
        };

        match status {
            Ok(st) if st.success() => {}
            Ok(st) => {
                let _ = fs::remove_file(&part_path);
                let _ = tx.send(UpdateEvent::DownloadFailed(format!(
                    "Download failed (exit {:?})",
                    st.code()
                )));
                ctx.request_repaint();
                return;
            }
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                let _ = tx.send(UpdateEvent::DownloadFailed(e.to_string()));
                ctx.request_repaint();
                return;
            }
        }

        let downloaded = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        if downloaded < 1_000_000 {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(UpdateEvent::DownloadFailed(
                "Downloaded file is unexpectedly small.".into(),
            ));
            ctx.request_repaint();
            return;
        }

        let (actual_hash, is_mz) = match sha256_file(&part_path) {
            Ok(v) => v,
            Err(e) => {
                let _ = fs::remove_file(&part_path);
                let _ = tx.send(UpdateEvent::DownloadFailed(e.to_string()));
                ctx.request_repaint();
                return;
            }
        };
        if !is_mz {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(UpdateEvent::DownloadFailed(
                "Downloaded binary failed Windows PE header check.".into(),
            ));
            ctx.request_repaint();
            return;
        }

        let expected_hash = release.asset_sha256.clone().or_else(|| {
            let s_url = release.sums_url.as_deref()?;
            let a_name = release.asset_name.as_deref()?;
            fetch_sums_hash(s_url, a_name)
        });
        if let Some(exp) = expected_hash
            && actual_hash != exp
        {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(UpdateEvent::DownloadFailed(
                "SHA-256 checksum verification failed.".into(),
            ));
            ctx.request_repaint();
            return;
        }

        let _ = fs::remove_file(&final_path);
        if let Err(e) = fs::rename(&part_path, &final_path) {
            let _ = fs::remove_file(&part_path);
            let _ = tx.send(UpdateEvent::DownloadFailed(e.to_string()));
            ctx.request_repaint();
            return;
        }

        let _ = tx.send(UpdateEvent::DownloadProgress {
            downloaded,
            total: downloaded.max(release.asset_size),
        });
        let _ = tx.send(UpdateEvent::DownloadReady(final_path));
        ctx.request_repaint();
    });
}

pub fn apply_staged_update(staged_exe: &Path) -> io::Result<()> {
    let mut f = File::open(staged_exe)?;
    let mut hdr = [0u8; 2];
    f.read_exact(&mut hdr)?;
    if hdr != *b"MZ" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Staged file is not a valid Windows executable.",
        ));
    }
    let current_exe = std::env::current_exe()?;
    let updates_dir = storage::data_dir().join("updates");
    fs::create_dir_all(&updates_dir)?;
    let script_path = updates_dir.join("apply-update.cmd");

    let cur_str = current_exe.to_string_lossy();
    let new_str = staged_exe.to_string_lossy();
    let bak_str = format!("{cur_str}.bak");
    let script = format!(
        "@echo off\r\n\
         set \"DST={cur_str}\"\r\n\
         set \"SRC={new_str}\"\r\n\
         set \"BAK={bak_str}\"\r\n\
         set /a TRIES=0\r\n\
         :waitlock\r\n\
         ping -n 2 127.0.0.1 >nul\r\n\
         if exist \"%BAK%\" del /f /q \"%BAK%\" >nul 2>&1\r\n\
         move /y \"%DST%\" \"%BAK%\" >nul 2>&1\r\n\
         if errorlevel 1 (\r\n\
           set /a TRIES+=1\r\n\
           if %TRIES% LSS 20 goto waitlock\r\n\
           exit /b 1\r\n\
         )\r\n\
         move /y \"%SRC%\" \"%DST%\" >nul 2>&1\r\n\
         if errorlevel 1 (\r\n\
           move /y \"%BAK%\" \"%DST%\" >nul 2>&1\r\n\
           exit /b 1\r\n\
         )\r\n\
         start \"\" \"%DST%\"\r\n\
         del /f /q \"%BAK%\" >nul 2>&1\r\n\
         del /f /q \"%~f0\" >nul 2>&1\r\n"
    );
    fs::write(&script_path, script)?;

    crate::tray::stop_for_update();
    Command::new("cmd.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/C"])
        .arg(&script_path)
        .spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_tags_and_prereleases() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.2.0", "v0.2.1"));
        assert!(is_newer_version("0.2.0", "1.0.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(is_newer_version("0.2.0-rc1", "0.2.0"));
        assert!(!is_newer_version("0.2.0", "0.2.0-rc1"));
    }

    #[test]
    fn parses_github_latest_release_and_sha256sums() {
        let json = br#"{
            "tag_name": "v0.3.0",
            "name": "DiskManagement v0.3.0",
            "html_url": "https://github.com/vanszas/disk-management/releases/tag/v0.3.0",
            "published_at": "2026-11-28T12:00:00Z",
            "body": "Faster scans",
            "assets": [
                {
                    "name": "SHA256SUMS.txt",
                    "size": 106,
                    "browser_download_url": "https://github.com/vanszas/disk-management/releases/download/v0.3.0/SHA256SUMS.txt"
                },
                {
                    "name": "disk-management-v0.3.0-windows-x64.exe",
                    "size": 18000000,
                    "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "browser_download_url": "https://github.com/vanszas/disk-management/releases/download/v0.3.0/disk-management-v0.3.0-windows-x64.exe"
                }
            ]
        }"#;
        let info = parse_latest_release(json, "0.2.0").unwrap();
        assert!(info.is_newer);
        assert_eq!(info.tag, "v0.3.0");
        assert_eq!(
            info.asset_name.as_deref(),
            Some("disk-management-v0.3.0-windows-x64.exe")
        );
        assert_eq!(
            info.asset_sha256.as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(info.sums_url.is_some());

        let sums = "0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef  disk-management-v0.3.0-windows-x64.exe\n";
        assert_eq!(
            parse_sha256sums(sums, "disk-management-v0.3.0-windows-x64.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn blocks_untrusted_download_urls() {
        assert!(is_trusted_download_url(
            "https://github.com/vanszas/disk-management/releases/download/v0.2.0/disk-management-v0.2.0-windows-x64.exe"
        ));
        assert!(is_trusted_download_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(!is_trusted_download_url(
            "http://github.com/vanszas/disk-management/releases/download/v0.2.0/app.exe"
        ));
        assert!(!is_trusted_download_url(
            "https://evil.example.com/vanszas/disk-management/app.exe"
        ));
    }

    #[test]
    fn extracts_tag_and_parses_head_content_length() {
        assert_eq!(
            extract_tag_from_release_url("https://github.com/vanszas/disk-management/releases/tag/v0.3.2"),
            Some("v0.3.2".into())
        );
        assert_eq!(
            extract_tag_from_release_url("https://github.com/vanszas/disk-management/releases/tag/v0.3.2/?foo=1"),
            Some("v0.3.2".into())
        );
        assert_eq!(
            extract_tag_from_release_url("https://github.com/vanszas/disk-management/releases"),
            None
        );

        let headers = "HTTP/1.1 302 Found\r\nContent-Length: 0\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 18937856\r\n";
        assert_eq!(parse_head_content_length(headers), (true, 18_937_856));
    }
}
