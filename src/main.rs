#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod editor;
mod fs_tree;
mod syntax;
mod theme;

use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let initial_path = std::env::args().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ide-rust")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "ide-rust",
        options,
        Box::new(|cc| Ok(Box::new(app::IdeApp::new(cc, initial_path)))),
    )
}
