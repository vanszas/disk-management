#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod mcp;
mod models;
mod safety;
mod scanner;
mod shell_integration;
mod storage;
mod tray;
mod ui;
mod updater;
mod write_history;

use eframe::egui;
use std::path::{Path, PathBuf};
use ui::DiskApp;

fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn normalize_scan_target(raw: &Path) -> Option<PathBuf> {
    if raw.as_os_str().is_empty() || raw.to_string_lossy().trim().is_empty() {
        return None;
    }
    let canonical = raw.canonicalize().ok()?;
    let target = if canonical.is_file() {
        canonical.parent()?.to_path_buf()
    } else {
        canonical
    };
    let clean = strip_verbatim_prefix(target);
    clean.is_dir().then_some(clean)
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "--check-drive-health") {
        if let Some(port) = args.get(2).and_then(|arg| arg.parse::<u16>().ok()) {
            let _ = scanner::hardware_health::send_health_report(port);
        }
        return Ok(());
    }

    if args.get(1).is_some_and(|arg| arg == "--record-disk-writes") {
        std::process::exit(write_history::record_trace());
    }

    if args.iter().any(|a| a == "--mcp") {
        mcp::run_stdio_server();
        return Ok(());
    }

    let audit_dir = args
        .windows(2)
        .find(|w| w[0] == "--visual-audit")
        .map(|w| std::path::PathBuf::from(&w[1]));
    let demo_dir = args
        .windows(2)
        .find(|w| w[0] == "--demo-screenshots")
        .map(|w| std::path::PathBuf::from(&w[1]));

    let popup_shot_dir = args
        .windows(2)
        .find(|w| w[0] == "--tray-popup-screenshot")
        .map(|w| std::path::PathBuf::from(&w[1]));

    if args.iter().any(|a| a == "--tray-popup") || popup_shot_dir.is_some() {
        let pos = args
            .windows(2)
            .find(|w| w[0] == "--pos")
            .and_then(|w| w[1].split_once(','))
            .and_then(|(x, y)| Some([x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?]));
        let mut vb = egui::ViewportBuilder::default()
            .with_inner_size([ui::tray_popup::POPUP_WIDTH, ui::tray_popup::POPUP_HEIGHT])
            .with_min_inner_size([320.0, 420.0])
            .with_max_inner_size([920.0, 960.0])
            .with_resizable(true)
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_icon(ui::icons::app_window_icon())
            .with_title(tray::POPUP_TITLE);
        if let Some([px, py]) = pos {
            vb = vb.with_position([px, py]);
        }
        let options = eframe::NativeOptions {
            viewport: vb,
            ..Default::default()
        };
        return eframe::run_native(
            tray::POPUP_TITLE,
            options,
            Box::new(move |_cc| {
                let app = if let Some(dir) = popup_shot_dir {
                    ui::tray_popup::TrayPopupApp::new_demo(Some(dir))
                } else {
                    ui::tray_popup::TrayPopupApp::new()
                };
                Ok(Box::new(app))
            }),
        );
    }

    if args.iter().any(|a| a == "--tray") {
        if let Err(err) = tray::run() {
            eprintln!("Tray monitor: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.get(1).is_some_and(|argument| argument == "--register-locked-files") {
        if let Err(error) = std::env::current_exe().and_then(|exe| shell_integration::register_locked_files(&exe)) {
            eprintln!("Could not register locked files: {error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let vault = args.windows(2).find(|w| w[0] == "--unlock")
        .map(|w| PathBuf::from(&w[1]))
        .or_else(|| args.get(1).map(PathBuf::from).filter(|path|
            path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dmlock"))));
    if let Some(vault) = vault {
        return ui::open_password_popup(vault);
    }
    let scan_dir = args
        .windows(2)
        .find(|w| w[0] == "--scan")
        .and_then(|w| normalize_scan_target(Path::new(&w[1])));
    if demo_dir.is_none()
        && audit_dir.is_none()
        && let Some(ref dir) = scan_dir
        && matches!(tray::handoff_scan(dir), Ok(true))
    {
        return Ok(());
    }
    let report = args.iter().any(|a| a == "--monitor-report");
    let cleanup_review = args.iter().any(|a| a == "--cleanup-review");
    if demo_dir.is_none() && audit_dir.is_none() && storage::preferences().monitor.enabled {
        if let Err(err) = tray::start() { eprintln!("Tray monitor: {err}"); }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1060.0, 700.0])
            .with_min_inner_size([420.0, 380.0])
            .with_icon(ui::icons::app_window_icon())
            .with_title("DiskManagement"),
        ..Default::default()
    };

    eframe::run_native(
        "DiskManagement",
        options,
        Box::new(move |cc| {
            let mut app = DiskApp::default();
            if report { app.open_monitor_report(); }
            if cleanup_review { app.open_cleanup_review(); }
            if let Some(dir) = scan_dir {
                app.open_scan_path(&cc.egui_ctx, dir);
            }
            if let Some(dir) = demo_dir {
                app.enable_demo_screenshots(dir);
            } else if let Some(dir) = audit_dir {
                app.enable_visual_audit(dir);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_scan_target_resolves_dirs_and_file_parents() {
        let dir = std::env::temp_dir().join(format!("dm-scan-arg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.txt");
        std::fs::write(&file, b"ok").unwrap();

        let from_dir = normalize_scan_target(&dir).unwrap();
        let from_file = normalize_scan_target(&file).unwrap();
        assert_eq!(from_dir, from_file);
        assert!(from_dir.is_dir());
        assert!(normalize_scan_target(Path::new("")).is_none());
        assert!(normalize_scan_target(&dir.join("missing")).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
