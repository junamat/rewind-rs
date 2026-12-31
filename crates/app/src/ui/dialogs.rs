//! Settings and help.

use super::theme::*;
use crate::settings::Settings;
use egui::{Align, Color32, Layout, Ui};
use std::path::PathBuf;

fn dialog(ctx: &egui::Context, title: &str, width: f32, contents: impl FnOnce(&mut Ui)) -> bool {
    let frame = egui::Frame::new().fill(Color32::from_rgb(36, 36, 36)).corner_radius(RADIUS).inner_margin(24);
    let modal = egui::Modal::new(egui::Id::unique(title)).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(medium(20.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = close_button(ui, 18.0, "Close").clicked();
            });
        });
        ui.add_space(8.0);
        contents(ui);
        close
    });
    modal.inner || modal.should_close()
}

fn section(ui: &mut Ui, name: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(name).font(medium(12.0)).color(PRIMARY));
}

fn line(ui: &mut Ui, name: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

fn percent(ui: &mut Ui, value: &mut f32) {
    ui.add(
        egui::Slider::new(value, 0.0..=1.0)
            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
            .custom_parser(|t| t.trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)),
    );
}

/// Which osu! folder the user wants to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Lazer,
    Stable,
}

pub struct Found {
    pub lazer: Option<PathBuf>,
    pub stable: Option<PathBuf>,
}

/// Returns whether to close it, and the folder to choose if any.
pub fn settings(ctx: &egui::Context, settings: &mut Settings, found: &Found) -> (bool, Option<Folder>) {
    let mut choose = None;
    let close = dialog(ctx, "Settings", 460.0, |ui| {
        section(ui, "PLAYFIELD");
        line(ui, "Background dim", |ui| percent(ui, &mut settings.background_dim));
        line(ui, "Background blur", |ui| percent(ui, &mut settings.background_blur));
        line(ui, "Playfield border", |ui| _ = switch(ui, &mut settings.show_border));
        line(ui, "Analysis panels", |ui| _ = switch(ui, &mut settings.show_panels));
        section(ui, "AUDIO");
        line(ui, "Volume", |ui| percent(ui, &mut settings.volume));
        line(ui, "Delay the song", |ui| {
            ui.add(egui::Slider::new(&mut settings.audio_offset, -150..=150).suffix(" ms"));
        });
        section(ui, "OSU!");
        line(ui, "Open replays when they are exported", |ui| _ = switch(ui, &mut settings.open_exports));
        let folders = [
            (Folder::Lazer, "lazer", &found.lazer, &mut settings.lazer_folder),
            (Folder::Stable, "stable", &found.stable, &mut settings.stable_folder),
        ];
        for (folder, name, found, chosen) in folders {
            line(ui, name, |ui| {
                if chosen.is_some() && close_button(ui, 14.0, "Find it automatically").clicked() {
                    *chosen = None;
                }
                if icon_button(ui, icon::FOLDER_OPEN, 18.0, TEXT, "Choose the folder").clicked() {
                    choose = Some(folder);
                }
                let (text, tint) = match found {
                    Some(path) => (path.display().to_string(), SECONDARY),
                    None => ("not found".into(), DISABLED),
                };
                let label = egui::RichText::new(text).font(regular(12.0)).color(tint);
                ui.add(egui::Label::new(label).truncate());
            });
        }
    });
    (close, choose)
}

pub fn help(ctx: &egui::Context) -> bool {
    const SHORTCUTS: [(&str, &str); 13] = [
        ("Space", "Play or pause"),
        ("Q  /  E", "Previous or next event on the timeline"),
        ("A  /  D,  ←  /  →", "One frame back or forward"),
        ("Ctrl + ←  /  →", "1 ms back or forward"),
        ("Shift + ←  /  →", "1 second back or forward"),
        ("W  /  S,  ↑  /  ↓", "Faster or slower"),
        ("Wheel", "Move through the replay"),
        ("Alt + wheel", "Zoom the key overlay"),
        ("F", "Hidden"),
        ("H", "Analysis panels"),
        ("R", "Rules of stable or lazer"),
        ("M", "Mute"),
        ("Ctrl + O", "Open a replay"),
    ];
    dialog(ctx, "Shortcuts", 430.0, |ui| {
        for (keys, what) in SHORTCUTS {
            line(ui, what, |ui| _ = ui.label(egui::RichText::new(keys).font(medium(13.0)).color(PRIMARY)));
        }
    })
}
