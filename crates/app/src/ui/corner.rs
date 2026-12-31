//! The buttons at the top left, which are in the same place in every screen, and the panels that come out
//! from under them.

use super::dialogs::{self, Choose};
use super::recent;
use super::theme::*;
use crate::settings::Settings;
use egui::{Color32, Id, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use rewind_library::Score;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};

pub const BUTTON: f32 = 60.0;
/// The room that the buttons take in the library.
pub const IN_LIBRARY: f32 = BUTTON * 2.0;
/// The room that they take in the analyzer, which also has the recent plays.
pub const IN_ANALYZER: f32 = BUTTON * 3.0;

/// Only one of them can be open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Settings,
    Recent,
}

pub enum Action {
    Library,
    /// Opens a panel, or closes it if it was open.
    Toggle(Panel),
    Open(PathBuf),
    Choose(Choose),
}

/// What the panels show and change.
pub struct Contents<'a> {
    pub scores: &'a [Score],
    pub active: Option<&'a Path>,
    pub settings: &'a mut Settings,
    pub problems: &'a HashMap<usize, String>,
}

/// `rect` is the part of the window that the panels may cover from top to bottom.
pub fn show(
    ctx: &egui::Context,
    rect: Rect,
    in_library: bool,
    open: Option<Panel>,
    contents: Contents,
) -> Option<Action> {
    let settings = slide(ctx, "settings", open == Some(Panel::Settings));
    let recent = slide(ctx, "recent", open == Some(Panel::Recent));
    let buttons = if in_library { IN_LIBRARY } else { IN_ANALYZER };
    let area = egui::Area::new(Id::unique("corner")).fixed_pos(rect.min).constrain(false).fade_in(false);
    let output = area.show(ctx, |ui| {
        let mut action = None;
        let mut size = vec2(buttons, BUTTON);
        let mut place = |width: f32, shown: f32| {
            let width = width.min(rect.width());
            size = vec2(size.x.max(width * shown), rect.height());
            Rect::from_min_size(rect.min - vec2(width * (1.0 - shown), 0.0), vec2(width, rect.height()))
        };
        if settings > 0.0 {
            let place = place(dialogs::WIDTH, settings);
            let (close, choose) = dialogs::settings(ui, place, buttons, contents.settings, contents.problems);
            if close && open == Some(Panel::Settings) {
                action = Some(Action::Toggle(Panel::Settings));
            }
            action = choose.map(Action::Choose).or(action);
        }
        if recent > 0.0 {
            let place = place(recent::WIDTH, recent);
            action = recent::list(ui, place, buttons, contents.scores, contents.active).map(Action::Open).or(action);
        }
        // Nothing under it gets the clicks or the wheel.
        ui.set_min_size(size);
        let mut button = |n: f32, tip: &str, panel: Option<Panel>, icon: fn(&Ui, Rect)| {
            let place = Rect::from_min_size(rect.min + vec2(BUTTON * n, 0.0), vec2(BUTTON, BUTTON));
            let fill = match open {
                None => BAR,
                Some(_) if open == panel => SELECTED,
                Some(_) => PANEL,
            };
            if button(ui, place, tip, fill) {
                action = Some(panel.map_or(Action::Library, Action::Toggle));
            }
            icon(ui, place);
            place
        };
        let library = button(0.0, if in_library { "Library" } else { "Library (Esc)" }, None, library_icon);
        button(1.0, "Settings", Some(Panel::Settings), settings_icon);
        if !in_library {
            button(2.0, "Recent plays (L)", Some(Panel::Recent), recent_icon);
        }
        if in_library {
            ui.painter().rect_filled(library.with_min_y(library.bottom() - 4.0), 0, TEXT);
        }
        action
    });
    output.inner
}

fn button(ui: &Ui, rect: Rect, tip: &str, fill: Color32) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(tip), Sense::click());
    ui.painter().rect_filled(rect, 0, fill);
    hover_square(ui, rect, &response);
    response.on_hover_text(tip).clicked()
}

/// Draws lines in a square of 24 by 24 in the middle of a button.
fn draw(ui: &Ui, rect: Rect, is_closed: bool, points: &[(f32, f32)]) {
    let corner = rect.center() - vec2(12.0, 12.0);
    let points = points.iter().map(|&(x, y)| corner + vec2(x, y)).collect();
    let stroke = Stroke::new(2.0, TEXT);
    ui.painter().add(if is_closed { Shape::closed_line(points, stroke) } else { Shape::line(points, stroke) });
}

/// A house, because it is the main page.
fn library_icon(ui: &Ui, rect: Rect) {
    draw(ui, rect, false, &[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)]);
    let walls = [(6.0, 9.5), (6.0, 20.0), (10.5, 20.0), (10.5, 14.5), (13.5, 14.5), (13.5, 20.0), (18.0, 20.0)];
    draw(ui, rect, false, &[&walls[..], &[(18.0, 9.5)]].concat());
}

/// A gear with eight teeth.
fn settings_icon(ui: &Ui, rect: Rect) {
    let point = |radius: f32, angle: f32| (12.0 + radius * angle.sin(), 12.0 - radius * angle.cos());
    let tooth = |n: i32| {
        let middle = n as f32 * TAU / 8.0;
        [(7.4, -0.27), (10.2, -0.17), (10.2, 0.17), (7.4, 0.27)].map(|(radius, turn)| point(radius, middle + turn))
    };
    let edge: Vec<_> = (0..8).flat_map(tooth).collect();
    draw(ui, rect, true, &edge);
    ui.painter().circle_stroke(rect.center(), 3.2, Stroke::new(2.0, TEXT));
}

/// A clock with an arrow that goes back.
fn recent_icon(ui: &Ui, rect: Rect) {
    draw(ui, rect, false, &[(4.0, 4.0), (4.0, 9.0), (9.0, 9.0)]);
    draw(ui, rect, false, &[(12.0, 8.0), (12.0, 13.0), (15.5, 15.0)]);
    let from = (-4.0f32).atan2(-7.5);
    let turn: Vec<_> = (0..=40)
        .map(|i| egui::lerp(from..=PI, i as f32 / 40.0))
        .map(|a| (12.0 + 8.5 * a.cos(), 13.0 + 8.5 * a.sin()))
        .collect();
    draw(ui, rect, false, &turn);
}

/// What the panels have in common: the background and a title next to the buttons. Returns the rest.
pub fn panel(ui: &Ui, rect: Rect, buttons: f32, title: &str) -> Rect {
    ui.interact(rect, ui.scope_id().with(("panel", title)), Sense::click_and_drag());
    ui.painter().rect_filled(rect, 0, PANEL);
    let place = pos2(rect.left() + buttons + 16.0, rect.top() + BUTTON * 0.5);
    ui.painter().text(place, egui::Align2::LEFT_CENTER, title, bold(17.0), TEXT);
    rect.with_min_y(rect.top() + BUTTON)
}
