//! The corner of the analyzer: buttons to the library and the recent plays, and the panel to change to one
//! of them without leaving.

use super::home::{misses, ruleset};
use super::theme::*;
use crate::plays;
use egui::{Align2, Color32, CursorIcon, Id, Rect, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use rewind_library::Score;
use std::f32::consts::PI;
use std::path::{Path, PathBuf};

const WIDTH: f32 = 360.0;
const ROW: f32 = 58.0;
const BUTTON: f32 = 60.0;
/// The room that both buttons take.
pub const BUTTONS: f32 = BUTTON * 2.0;

pub enum Action {
    Library,
    /// Opens or closes the panel.
    Toggle,
    Open(PathBuf),
}

/// `rect` is the part of the window that the panel may cover from top to bottom.
pub fn show(ctx: &egui::Context, rect: Rect, scores: &[Score], active: Option<&Path>, is_open: bool) -> Option<Action> {
    let shown = slide(ctx, "recent", is_open);
    let area = egui::Area::new(Id::unique("recent")).fixed_pos(rect.min).constrain(false).fade_in(false);
    let output = area.show(ctx, |ui| {
        let mut action = None;
        let mut size = vec2(BUTTONS, BUTTON);
        if shown > 0.0 {
            size = vec2(size.x.max(WIDTH * shown), rect.height());
            let left = rect.left() - WIDTH * (1.0 - shown);
            let panel = Rect::from_min_size(pos2(left, rect.top()), vec2(WIDTH, rect.height()));
            action = list(ui, panel, scores, active).map(Action::Open);
        }
        // Nothing under it gets the clicks or the wheel.
        ui.set_min_size(size);
        let place = |n: f32| Rect::from_min_size(rect.min + vec2(BUTTON * n, 0.0), vec2(BUTTON, BUTTON));
        let library = button(ui, place(0.0), "Library (Esc)", if is_open { PANEL } else { BAR });
        let recent = button(ui, place(1.0), "Recent plays (L)", if is_open { SELECTED } else { BAR });
        library_icon(ui, place(0.0));
        recent_icon(ui, place(1.0));
        match (library, recent) {
            (true, _) => Some(Action::Library),
            (_, true) => Some(Action::Toggle),
            _ => action,
        }
    });
    output.inner
}

fn button(ui: &Ui, rect: Rect, tip: &str, fill: Color32) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(tip), Sense::click());
    ui.painter().rect_filled(rect, 0, fill);
    hover_square(ui, rect, &response);
    response.on_hover_text(tip).clicked()
}

fn library_icon(ui: &Ui, rect: Rect) {
    let corner = rect.center() - vec2(12.0, 12.0);
    let stroke = Stroke::new(2.0, TEXT);
    for y in [7.5, 16.5] {
        let square = Rect::from_center_size(corner + vec2(5.5, y), vec2(5.0, 5.0));
        ui.painter().rect_stroke(square, 0, stroke, StrokeKind::Middle);
        ui.painter().line_segment([corner + vec2(12.0, y), corner + vec2(21.0, y)], stroke);
    }
}

/// A clock with an arrow that goes back.
fn recent_icon(ui: &Ui, rect: Rect) {
    let corner = rect.center() - vec2(12.0, 12.0);
    let stroke = Stroke::new(2.0, TEXT);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| corner + vec2(x, y)).collect();
        ui.painter().add(Shape::line(points, stroke));
    };
    line(&[(4.0, 4.0), (4.0, 9.0), (9.0, 9.0)]);
    line(&[(12.0, 8.0), (12.0, 13.0), (15.5, 15.0)]);
    let from = (-4.0f32).atan2(-7.5);
    let turn: Vec<_> = (0..=40)
        .map(|i| egui::lerp(from..=PI, i as f32 / 40.0))
        .map(|a| (12.0 + 8.5 * a.cos(), 13.0 + 8.5 * a.sin()))
        .collect();
    line(&turn);
}

/// The hour of a play, with its date unless it is from today.
fn when(date: i64) -> String {
    let Some(date) = plays::local(date) else { return String::new() };
    let is_today = date.date_naive() == chrono::Local::now().date_naive();
    date.format(if is_today { "%H:%M" } else { "%d/%m %H:%M" }).to_string()
}

/// The list. Returns the play that was clicked, if any.
fn list(ui: &mut Ui, rect: Rect, scores: &[Score], active: Option<&Path>) -> Option<PathBuf> {
    ui.interact(rect, ui.scope_id().with("panel"), Sense::click_and_drag());
    ui.painter().rect_filled(rect, 0, PANEL);
    let title = pos2(rect.left() + BUTTONS + 16.0, rect.top() + BUTTON * 0.5);
    ui.painter().text(title, Align2::LEFT_CENTER, "Recent plays", bold(17.0), TEXT);
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.with_min_y(rect.top() + BUTTON)));
    child.spacing_mut().item_spacing.y = 2.0;
    // Always in sight, because nothing else says that there are more.
    child.spacing_mut().scroll = egui::style::ScrollStyle {
        foreground_color: false,
        bar_width: 5.0,
        floating_width: 5.0,
        bar_outer_margin: 4.0,
        dormant_handle_opacity: 1.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        ..egui::style::ScrollStyle::floating()
    };
    let widgets = &mut child.visuals_mut().widgets;
    (widgets.inactive.bg_fill, widgets.hovered.bg_fill, widgets.active.bg_fill) = (OUTLINE, SECONDARY, TEXT);
    let mut open = None;
    egui::ScrollArea::vertical().id_salt("recent").auto_shrink(false).show_rows(
        &mut child,
        ROW,
        scores.len(),
        |ui, range| {
            for score in &scores[range] {
                let is_active = active == Some(score.replay.as_path());
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                let fill = if is_active || response.hovered() { SELECTED } else { PANEL };
                let painter = ui.painter();
                painter.rect_filled(rect, 0, fill);
                let block = Rect::from_min_size(rect.min, vec2(42.0, ROW));
                client_block(painter, block, ruleset(score.client), 22.0);
                let (left, right) = (block.right() + 14.0, rect.right() - 16.0);
                let (top, bottom) = (rect.top() + 19.0, rect.bottom() - 18.0);
                let accuracy = format!("{:.2}%", score.accuracy * 100.0);
                let edge = painter.text(pos2(right, top), Align2::RIGHT_CENTER, accuracy, medium(15.0), TEXT).left();
                let name = elided(painter, &score.title, medium(14.0), TEXT, edge - left - 10.0);
                painter.galley(pos2(left, top - name.size().y * 0.5), name, TEXT);
                let (count, tint) = misses(score);
                let text = painter.text(pos2(left, bottom), Align2::LEFT_CENTER, count, bold(13.0), tint);
                let text = painter.text(text.right_center(), Align2::LEFT_CENTER, " miss", regular(12.0), tint);
                let mods = mod_text(painter, &score.mods, text.right() + 10.0, bottom, 12.0);
                let end = if score.mods.0.is_empty() { text.right() } else { mods };
                let date = if score.failed { format!("failed {}", when(score.date)) } else { when(score.date) };
                let date = painter.text(pos2(right, bottom), Align2::RIGHT_CENTER, date, regular(12.0), SECONDARY);
                let name = format!("[{}]", score.difficulty);
                let name = elided(painter, &name, regular(12.0), SECONDARY, date.left() - end - 20.0);
                painter.galley(pos2(end + 10.0, bottom - name.size().y * 0.5), name, SECONDARY);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if response.clicked() {
                    open = Some(score.replay.clone());
                }
            }
        },
    );
    open
}
