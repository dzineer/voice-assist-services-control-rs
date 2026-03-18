#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod icon;
mod services;
mod theme;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    // Locate config.json: check env var, then next to the executable, then cwd
    let config_path = std::env::var("DEVPANEL_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            // Try next to the executable first
            if let Ok(exe) = std::env::current_exe() {
                let beside_exe = exe.parent().unwrap_or(exe.as_ref()).join("config.json");
                if beside_exe.exists() {
                    return beside_exe;
                }
            }
            // Fall back to cwd
            PathBuf::from("config.json")
        });

    let config_dir = config_path
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .canonicalize()
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let panel_config = config::PanelConfig::load(&config_path);
    let base_dir = panel_config.resolve_base_dir(&config_dir);

    eprintln!("[main] base_dir = {}", base_dir.display());

    // ── eframe window — normal decorated window ──
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([700.0, 780.0])
            .with_min_inner_size([480.0, 640.0])
            .with_decorations(true)
            .with_resizable(true)
            .with_title("Voice Assist Services Control"),
        ..Default::default()
    };

    eframe::run_native(
        "Voice Assist Services Control",
        options,
        Box::new(move |cc| Ok(Box::new(app::DevPanel::new(cc, base_dir, panel_config)))),
    )
}
