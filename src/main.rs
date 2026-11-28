#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod mcp;
mod models;
mod safety;
mod scanner;
mod storage;
mod tray;
mod ui;
mod updater;

use eframe::egui;
use ui::DiskApp;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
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
            .with_resizable(false)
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
    let report = args.iter().any(|a| a == "--monitor-report");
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
        Box::new(move |_cc| {
            let mut app = DiskApp::default();
            if report { app.open_monitor_report(); }
            if let Some(dir) = demo_dir {
                app.enable_demo_screenshots(dir);
            } else if let Some(dir) = audit_dir {
                app.enable_visual_audit(dir);
            }
            Ok(Box::new(app))
        }),
    )
}
