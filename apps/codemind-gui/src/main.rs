//! CodeMind desktop application.

// No console window for the GUI on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod chat;
mod fonts;
mod msg;
mod theme;
mod views;
mod widgets;

use eframe::egui;

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_env("CODEMIND_LOG")).with_writer(std::io::stderr).init();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    let icon = egui::IconData { rgba: widgets::icon_rgba(128), width: 128, height: 128 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CodeMind")
            .with_app_id("io.github.littlefarm7.CodeMind")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(icon),
        ..Default::default()
    };
    let handle = rt.handle().clone();
    let res = eframe::run_native("CodeMind", options, Box::new(move |cc| Ok(Box::new(app::GuiApp::new(cc, handle)) as Box<dyn eframe::App>)));
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    res
}
