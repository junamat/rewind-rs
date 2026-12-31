//! Settings and help.

use super::theme::*;
use crate::settings::{Reaction, Settings};
use egui::{Align, Color32, Layout, Ui};
use rewind_core::sim::Ruleset;
use rewind_library::ClientKind;
use std::collections::HashMap;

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

fn reaction(ui: &mut Ui, value: &mut Reaction) {
    let choices = [
        (Reaction::Nothing, "nothing", "Do nothing"),
        (Reaction::Load, "load it", "Have it ready without taking the focus"),
        (Reaction::Show, "show it", "Bring the window to the front, at the last miss"),
    ];
    for (choice, name, tip) in choices {
        if chip(ui, name, PRIMARY, *value == choice).on_hover_text(tip).clicked() {
            *value = choice;
        }
    }
}

/// What the user wants to choose a folder for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// A new folder in the list.
    Add,
    /// Another place for the folder at this position.
    Change(usize),
}

/// Returns whether to close it, and what to choose a folder for, if anything.
pub fn settings(
    ctx: &egui::Context,
    settings: &mut Settings,
    problems: &HashMap<usize, String>,
) -> (bool, Option<Choose>) {
    let mut choose = None;
    let close = dialog(ctx, "Settings", 520.0, |ui| {
        let room = ui.ctx().content_rect().height() - 150.0;
        egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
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
            section(ui, "PLAYS");
            line(ui, "After saving a failed play", |ui| reaction(ui, &mut settings.after_failing));
            line(ui, "After finishing a map", |ui| reaction(ui, &mut settings.after_finishing));
            line(ui, "Stay in the tray when the window is closed", |ui| _ = switch(ui, &mut settings.stay_in_tray));
            line(ui, "Open replays when they are exported", |ui| _ = switch(ui, &mut settings.open_exports));
            section(ui, "OSU! FOLDERS");
            choose = folders(ui, settings, problems);
        });
    });
    (close, choose)
}

fn folders(ui: &mut Ui, settings: &mut Settings, problems: &HashMap<usize, String>) -> Option<Choose> {
    let mut choose = None;
    let mut remove = None;
    for (n, folder) in settings.folders.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.set_min_height(30.0);
            switch(ui, &mut folder.enabled).on_hover_text("Use this folder");
            ui.add(egui::TextEdit::singleline(&mut folder.name).desired_width(150.0).char_limit(24));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if close_button(ui, 14.0, "Remove from the list. Nothing is deleted").clicked() {
                    remove = Some(n);
                }
                if icon_button(ui, icon::FOLDER_OPEN, 18.0, TEXT, "Choose another folder").clicked() {
                    choose = Some(Choose::Change(n));
                }
                for (kind, ruleset) in [(ClientKind::Stable, Ruleset::Stable), (ClientKind::Lazer, Ruleset::Lazer)] {
                    let chip = chip(ui, ruleset.name(), client_colour(ruleset), folder.kind == kind);
                    let tip = format!("It stores its data like osu!{kind}");
                    if chip.on_hover_text(tip).clicked() {
                        folder.kind = kind;
                    }
                }
            });
        });
        let (text, tint) = match problems.get(&n).filter(|_| folder.enabled) {
            Some(problem) => (problem.clone(), Color32::from_rgb(255, 183, 77)),
            None => (folder.path.display().to_string(), DISABLED),
        };
        let label = egui::RichText::new(text).font(regular(12.0)).color(tint);
        ui.add(egui::Label::new(label).truncate()).on_hover_text(folder.path.display().to_string());
        ui.add_space(4.0);
    }
    if let Some(n) = remove {
        settings.remove_folder(n);
    }
    if ui.button(format!("{}  Add a folder", icon::PLUS)).clicked() {
        choose = Some(Choose::Add);
    }
    choose
}

pub fn help(ctx: &egui::Context) -> bool {
    const SHORTCUTS: [(&str, &str); 16] = [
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
        ("L", "Recent plays"),
        ("Page Up  /  Page Down", "Newer or older play"),
        ("Ctrl + F", "Search in the library"),
        ("Ctrl + O", "Open a replay"),
    ];
    dialog(ctx, "Shortcuts", 430.0, |ui| {
        for (keys, what) in SHORTCUTS {
            line(ui, what, |ui| _ = ui.label(egui::RichText::new(keys).font(medium(13.0)).color(PRIMARY)));
        }
    })
}
