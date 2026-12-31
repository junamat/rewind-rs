// Windows would open a console next to the window otherwise.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod clock;
mod library;
mod plays;
mod render;
mod session;
mod settings;
mod ui;
mod viewer;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let replay = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rewind")
            .with_app_id("rewind-rs")
            .with_inner_size([1440.0, 860.0])
            .with_min_inner_size([760.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native("rewind-rs", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, replay)))))
}
