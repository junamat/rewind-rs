//! The bar at the bottom: play controls, timeline and playback options.

use super::theme::*;
use crate::render::playfield::{MEH, MISS};
use crate::session::EventKind;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{Align, Align2, Color32, CursorIcon, Layout, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};
use rewind_core::sim::Ruleset;

pub const HEIGHT: f32 = 64.0;
pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

pub fn event_colour(kind: EventKind) -> Color32 {
    match kind {
        EventKind::Miss => colour(MISS),
        EventKind::SliderBreak => Color32::from_rgb(255, 112, 30),
        EventKind::Meh => colour(MEH),
        EventKind::Ok => Color32::from_rgb(102, 220, 40),
    }
}

pub fn clock_text(time: f64) -> (String, String) {
    let total = time.max(0.0) as u64;
    (format!("{}:{:02}", total / 60_000, total / 1000 % 60), format!(".{:03}", total % 1000))
}

pub enum Action {
    Settings,
    Help,
    Screenshot,
    Open,
}

pub fn show(ui: &mut Ui, rect: Rect, viewer: &mut Viewer, settings: &mut Settings) -> Option<Action> {
    paper(ui.painter(), rect);
    let inner = rect.shrink2(vec2(12.0, 0.0));
    let mut action = None;

    let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 4.0;
    action = more_menu(&mut right).or(action);
    if icon_button(&mut right, icon::GEAR, 22.0, TEXT, "Settings").clicked() {
        action = Some(Action::Settings);
    }
    let tint = if viewer.hidden { PRIMARY } else { DISABLED };
    let eye = if viewer.hidden { icon::EYE_SLASH } else { icon::EYE };
    if icon_button(&mut right, eye, 22.0, tint, "Hidden (F)").clicked() {
        viewer.hidden = !viewer.hidden;
    }
    speed_menu(&mut right, viewer);
    volume_menu(&mut right, settings);
    divider(&mut right);
    rules_switch(&mut right, viewer);
    divider(&mut right);
    if rect.width() > 940.0 {
        event_chips(&mut right, viewer, settings);
        divider(&mut right);
    }
    let end = right.min_rect().left();

    let area = Rect::from_min_max(inner.min, pos2(end - 8.0, inner.bottom()));
    let mut left = ui.new_child(UiBuilder::new().max_rect(area).layout(Layout::left_to_right(Align::Center)));
    left.spacing_mut().item_spacing.x = 2.0;
    if icon_button(&mut left, icon::SKIP_BACK, 18.0, SECONDARY, "Previous event (Q)").clicked() {
        viewer.jump(-1, &settings.shown_events);
    }
    let glyph = if viewer.clock.is_playing() { icon::PAUSE_CIRCLE } else { icon::PLAY_CIRCLE };
    if icon_button(&mut left, glyph, 38.0, TEXT, "Play or pause (Space)").clicked() {
        viewer.toggle();
    }
    if icon_button(&mut left, icon::SKIP_FORWARD, 18.0, SECONDARY, "Next event (E)").clicked() {
        viewer.jump(1, &settings.shown_events);
    }
    left.add_space(6.0);
    let (time, millis) = clock_text(viewer.clock.now());
    let (space, _) = left.allocate_exact_size(vec2(74.0, 24.0), Sense::hover());
    let painter = left.painter();
    let end = painter.text(space.left_center(), Align2::LEFT_CENTER, time, regular(16.0), TEXT);
    painter.text(end.right_center(), Align2::LEFT_CENTER, millis, regular(16.0), DISABLED);

    let start = left.min_rect().right() + 6.0;
    let (length, _) = clock_text(viewer.session.end_time());
    let end = left.painter().text(area.right_center(), Align2::RIGHT_CENTER, length, regular(16.0), TEXT).left();
    let track = Rect::from_min_max(pos2(start, area.top()), pos2(end - 14.0, area.bottom()));
    if track.width() > 40.0 {
        timeline(&mut left, track, viewer, settings);
    }
    action
}

fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 28.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, Color32::from_rgb(64, 64, 64)));
}

/// Chooses which client's rules judge the replay.
fn rules_switch(ui: &mut Ui, viewer: &mut Viewer) {
    let original = Ruleset::of(&viewer.session.replay);
    // The layout goes from right to left.
    for ruleset in [Ruleset::Lazer, Ruleset::Stable] {
        let tip = if ruleset == original {
            format!("Judge with the rules of osu!{}, where it was played (R)", ruleset.name())
        } else {
            format!("Judge the same input with the rules of osu!{} (R)", ruleset.name())
        };
        let on = viewer.session.ruleset == ruleset;
        if chip(ui, ruleset.name(), client_colour(ruleset), on).on_hover_text(tip).clicked() {
            viewer.set_ruleset(ruleset);
        }
    }
}

fn event_chips(ui: &mut Ui, viewer: &Viewer, settings: &mut Settings) {
    let names = ["miss", "break", "50", "100"];
    let tips = ["Misses", "Slider breaks", "50s", "100s"];
    // The layout goes from right to left.
    for i in (0..4).rev() {
        let kind = EventKind::ALL[i];
        let count = viewer.event_counts[i];
        let label = format!("{} {count}", names[i]);
        let tip = format!("{} on the timeline, and where the arrows jump to", tips[i]);
        if chip(ui, &label, event_colour(kind), settings.shown_events[i]).on_hover_text(tip).clicked() {
            settings.shown_events[i] = !settings.shown_events[i];
        }
    }
}

fn timeline(ui: &mut Ui, area: Rect, viewer: &mut Viewer, settings: &Settings) {
    let response = ui.interact(area, ui.scope_id().with("timeline"), Sense::click_and_drag());
    let rail = Rect::from_center_size(area.center(), vec2(area.width(), 6.0));
    let session = viewer.session.clone();
    let (start, end) = (viewer.start.min(0.0), session.end_time());
    let x_of = |time: f64| egui::remap(time as f32, start as f32..=end as f32, rail.x_range());
    let painter = ui.painter();

    // Difficulty graph, resting on the rail.
    if let (Some(first), Some(last)) = (session.map.objects.first(), session.map.objects.last()) {
        let (from, to) = (x_of(first.time), x_of(last.end_time));
        let step = (to - from) / (session.strain.len().max(2) - 1) as f32;
        let played = x_of(viewer.clock.now());
        let height = rail.top() - area.top() - 8.0;
        let mut mesh = egui::Mesh::default();
        for (i, value) in session.strain.iter().enumerate() {
            let x = from + i as f32 * step;
            let tint = if x <= played { 70 } else { 34 };
            mesh.colored_vertex(pos2(x, rail.top() - value * height), Color32::from_white_alpha(tint));
            mesh.colored_vertex(pos2(x, rail.top()), Color32::from_white_alpha(tint / 3));
            if i > 0 {
                let v = i as u32 * 2;
                mesh.add_triangle(v - 2, v - 1, v);
                mesh.add_triangle(v - 1, v + 1, v);
            }
        }
        painter.add(Shape::mesh(mesh));
    }

    painter.rect_filled(rail, 3, Color32::from_white_alpha(56));
    let now = x_of(viewer.clock.now()).clamp(rail.left(), rail.right());
    painter.rect_filled(Rect::from_min_max(rail.min, pos2(now, rail.bottom())), 3, TEXT);

    // The most important events are drawn last, on top.
    for kind in EventKind::ALL.into_iter().rev().filter(|k| settings.shown_events[*k as usize]) {
        let tint = event_colour(kind);
        let (length, width) = if kind == EventKind::Miss { (12.0, 2.0) } else { (8.0, 1.0) };
        let mut last = f32::NEG_INFINITY;
        for event in session.events.iter().filter(|e| e.kind == kind) {
            let x = x_of(event.time);
            if x - last >= 1.0 {
                let y = rail.bottom() + 5.0;
                painter.vline(x, y..=y + length, Stroke::new(width, tint));
                last = x;
            }
        }
    }

    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() || response.dragged(), 0.12);
    painter.circle_filled(pos2(now, rail.center().y), 5.0 + 3.0 * hover, TEXT);
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if let Some(pointer) = response.interact_pointer_pos() {
        let time = egui::remap_clamp(pointer.x, rail.x_range(), start as f32..=end as f32) as f64;
        viewer.clock.seek(time);
    } else if let Some(pointer) = response.hover_pos() {
        let time = egui::remap_clamp(pointer.x, rail.x_range(), start as f32..=end as f32) as f64;
        time_bubble(ui, pos2(pointer.x, area.top() - 14.0), &clock_text(time).0);
    }
}

fn time_bubble(ui: &Ui, center: Pos2, text: &str) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("time"));
    let painter = ui.ctx().layer_painter(layer);
    let text = painter.layout_no_wrap(text.into(), medium(12.0), TEXT);
    let rect = Rect::from_center_size(center, text.size() + vec2(14.0, 8.0));
    painter.rect_filled(rect, 4, Color32::from_rgb(97, 97, 97));
    painter.galley(rect.center() - text.size() * 0.5, text, TEXT);
}

fn speed_label(speed: f64) -> String {
    format!("{}x", (speed * 100.0).round() / 100.0)
}

fn speed_menu(ui: &mut Ui, viewer: &mut Viewer) {
    let current = viewer.clock.state().speed;
    let text = egui::RichText::new(speed_label(current)).font(regular(15.0));
    let button = ui.add(egui::Button::new(text).frame(false).min_size(vec2(52.0, 32.0)));
    egui::Popup::menu(&button.on_hover_text("Speed (Up and Down)")).align(egui::RectAlign::TOP).show(|ui| {
        ui.set_min_width(110.0);
        for speed in SPEEDS {
            let note = match speed {
                0.75 => "  HT",
                1.5 => "  DT",
                _ => "",
            };
            let label = format!("{}{note}", speed_label(speed));
            if ui.selectable_label((speed - current).abs() < 1e-3, label).clicked() {
                viewer.clock.set_speed(speed);
            }
        }
    });
}

fn volume_menu(ui: &mut Ui, settings: &mut Settings) {
    let glyph = match settings.effective_volume() {
        v if v <= 0.0 => icon::SPEAKER_X,
        v if v < 0.5 => icon::SPEAKER_LOW,
        _ => icon::SPEAKER_HIGH,
    };
    let button = icon_button(ui, glyph, 22.0, TEXT, "Volume (M to mute)");
    egui::Popup::menu(&button)
        .align(egui::RectAlign::TOP)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.horizontal(|ui| {
                if icon_button(ui, glyph, 18.0, SECONDARY, "Mute").clicked() {
                    settings.muted = !settings.muted;
                }
                if ui.add(egui::Slider::new(&mut settings.volume, 0.0..=1.0).show_value(false)).changed() {
                    settings.muted = false;
                }
                ui.label(format!("{:.0}%", settings.volume * 100.0));
            });
        });
}

fn more_menu(ui: &mut Ui) -> Option<Action> {
    let mut action = None;
    let button = icon_button(ui, "", 22.0, TEXT, "More");
    for i in -1..=1 {
        ui.painter().circle_filled(button.rect.center() + vec2(0.0, i as f32 * 6.0), 2.0, TEXT);
    }
    egui::Popup::menu(&button).align(egui::RectAlign::TOP_END).show(|ui| {
        ui.set_min_width(170.0);
        if ui.selectable_label(false, format!("{}  Open replay…", icon::FOLDER_OPEN)).clicked() {
            action = Some(Action::Open);
        }
        if ui.selectable_label(false, format!("{}  Take screenshot", icon::CAMERA)).clicked() {
            action = Some(Action::Screenshot);
        }
        if ui.selectable_label(false, format!("{}  Shortcuts", icon::KEYBOARD)).clicked() {
            action = Some(Action::Help);
        }
    });
    action
}
