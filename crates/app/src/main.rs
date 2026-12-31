// Windows would open a console next to the window otherwise.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod clock;
mod instance;
mod library;
mod plays;
mod render;
mod session;
mod settings;
mod tray;
mod ui;
mod viewer;

use instance::{Message, Role};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};

const HELP: &str = "\
Usage: rewind-rs [REPLAY | --latest | --tray]

  REPLAY    open this .osr file
  --latest  show the last play, in the window that is already open if there is one
  --tray    only stay in the system tray";

fn main() -> eframe::Result {
    let message = match std::env::args_os().nth(1) {
        None => Message::Front,
        Some(a) if a == "--latest" => Message::Latest,
        Some(a) if a == "--tray" => {
            tray::run();
            return Ok(());
        }
        Some(a) if a == "--help" || a == "-h" => {
            println!("{HELP}");
            return Ok(());
        }
        // The other copy may be running in a different folder.
        Some(a) => Message::Open(std::path::absolute(&a).unwrap_or(PathBuf::from(a))),
    };
    if instance::send(Role::Window, &message) {
        return Ok(());
    }

    let (sender, messages) = channel();
    let context: Arc<OnceLock<egui::Context>> = Default::default();
    let repaint = context.clone();
    let listening = instance::listen(Role::Window, move |message| {
        let _ = sender.send(message);
        if let Some(ctx) = repaint.get() {
            ctx.request_repaint();
        }
    });
    if let Err(e) = listening {
        eprintln!("other copies cannot use this window: {e}");
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rewind")
            .with_app_id(app::APP_ID)
            .with_icon(egui::IconData { rgba: tray::picture(128), width: 128, height: 128 })
            .with_inner_size([1600.0, 900.0])
            .with_min_inner_size([760.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let create = move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, _> {
        let _ = context.set(cc.egui_ctx.clone());
        let app = app::App::new(cc, message, messages);
        app.follow_tray();
        Ok(Box::new(app))
    };
    eframe::run_native("rewind-rs", options, Box::new(create))
}
