//! The panel to change to another recent play without leaving the analyzer.

use super::home::{ago, misses};
use super::theme::*;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use rewind_library::Score;
use std::path::{Path, PathBuf};

pub const WIDTH: f32 = 320.0;
const ROW: f32 = 58.0;

/// Returns the play to open, if one was clicked.
pub fn show(ui: &mut Ui, rect: Rect, scores: &[Score], active: Option<&Path>) -> Option<PathBuf> {
    // Clicks must not reach the playfield.
    ui.interact(rect, ui.scope_id().with("recent"), Sense::click_and_drag());
    ui.painter().rect_filled(rect, RADIUS, Color32::from_rgb(24, 24, 26));
    let title = pos2(rect.left() + 16.0, rect.top() + 24.0);
    ui.painter().text(title, Align2::LEFT_CENTER, "Recent plays", medium(16.0), TEXT);
    let list = Rect::from_min_max(rect.min + vec2(6.0, 46.0), rect.max - vec2(2.0, 6.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    child.spacing_mut().item_spacing.y = 2.0;
    let mut open = None;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(&mut child, ROW, scores.len(), |ui, range| {
        for score in &scores[range] {
            let is_active = active == Some(score.replay.as_path());
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width() - 8.0, ROW), Sense::click());
            let hover = if response.hovered() { 14 } else { 0 };
            let fill = if is_active { faded(PRIMARY, 0.22) } else { Color32::from_white_alpha(hover) };
            let painter = ui.painter();
            painter.rect_filled(rect, 6, fill);
            if is_active {
                painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, ROW)), 1, PRIMARY);
            }
            let (left, right) = (rect.left() + 12.0, rect.right() - 10.0);
            let (top, bottom) = (rect.top() + 19.0, rect.bottom() - 17.0);
            let accuracy = format!("{:.2}%", score.accuracy * 100.0);
            let edge = painter.text(pos2(right, top), Align2::RIGHT_CENTER, accuracy, medium(14.0), TEXT).left();
            let name = format!("{} [{}]", score.title, score.difficulty);
            let tint = if is_active { PRIMARY } else { TEXT };
            let name = elided(painter, &name, medium(14.0), tint, edge - left - 10.0);
            painter.galley(pos2(left, top - name.size().y * 0.5), name, tint);
            let (text, tint) = misses(score);
            let text = painter.text(pos2(left, bottom), Align2::LEFT_CENTER, text, medium(12.0), tint);
            mod_text(painter, &score.mods, text.right() + 10.0, bottom, 12.0);
            let date = if score.failed { format!("failed {}", ago(score.date)) } else { ago(score.date) };
            painter.text(pos2(right, bottom), Align2::RIGHT_CENTER, date, regular(12.0), DISABLED);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() && !is_active {
                open = Some(score.replay.clone());
            }
        }
    });
    open
}
