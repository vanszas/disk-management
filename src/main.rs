#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod mcp;
mod models;
mod safety;
mod scanner;
mod storage;
mod ui;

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
            if let Some(dir) = demo_dir {
                app.enable_demo_screenshots(dir);
            } else if let Some(dir) = audit_dir {
                app.enable_visual_audit(dir);
            }
            Ok(Box::new(app))
        }),
    )
}
