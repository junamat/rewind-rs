//! The panel to change to another play without leaving the analyzer.

use super::corner::{self, Action};
use super::home::{misses, ruleset};
use super::theme::*;
use crate::plays;
use egui::{Align2, CursorIcon, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use rewind_library::Score;
use std::path::Path;

pub const WIDTH: f32 = 360.0;
const ROW: f32 = 58.0;
/// The library is the place to look for older plays, so the list does not go on forever.
const MOST: usize = 33;

/// The hour of a play, with its date unless it is from today.
fn when(date: i64) -> String {
    let Some(date) = plays::local(date) else { return String::new() };
    let is_today = date.date_naive() == chrono::Local::now().date_naive();
    date.format(if is_today { "%H:%M" } else { "%d/%m %H:%M" }).to_string()
}

/// The latest plays, and a way to the library if there are more.
pub fn list(ui: &mut Ui, rect: Rect, buttons: f32, scores: &[Score], active: Option<&Path>) -> Option<Action> {
    let rest = corner::panel(ui, rect, buttons, "Recent plays");
    let mut child = ui.new_child(UiBuilder::new().max_rect(rest));
    child.spacing_mut().item_spacing.y = 2.0;
    always_show_scroll_bar(&mut child);
    let mut action = None;
    egui::ScrollArea::vertical().id_salt("recent").auto_shrink(false).show(&mut child, |ui| {
        for score in scores.iter().take(MOST) {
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
                action = Some(Action::Open(score.replay.clone()));
            }
        }
        if scores.len() > MOST && library_row(ui) {
            action = Some(Action::Library);
        }
    });
    action
}

/// The end of the list. Returns whether it was clicked.
fn library_row(ui: &mut Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::click());
    let painter = ui.painter();
    painter.rect_filled(rect, 0, if response.hovered() { SELECTED } else { RAISED });
    corner::library_icon(ui, rect.with_max_x(rect.left() + 42.0));
    let left = rect.left() + 56.0;
    painter.text(pos2(left, rect.top() + 21.0), Align2::LEFT_CENTER, "Looking for more?", medium(14.0), TEXT);
    let below = pos2(left, rect.top() + 40.0);
    painter.text(below, Align2::LEFT_CENTER, "Look in the library", regular(12.0), SECONDARY);
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
