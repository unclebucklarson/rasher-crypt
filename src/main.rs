#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ops;
mod store;
mod theme;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([760.0, 520.0])
            .with_app_id("rasher-crypt")
            .with_icon(theme::app_icon()),
        ..Default::default()
    };
    // A folder may be given on the command line; otherwise start at home.
    let start = std::env::args_os()
        .nth(1)
        .and_then(|p| std::path::absolute(p).ok())
        .filter(|p| p.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| std::path::PathBuf::from("/"));
    eframe::run_native(
        "Rasher Crypt",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, start)))),
    )
}
