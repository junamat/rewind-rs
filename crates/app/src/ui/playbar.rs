//! The bar at the bottom: play controls, timeline and playback options.

use super::hud;
use super::theme::*;
use crate::render::playfield::{MEH, MISS, OK};
use crate::session::EventKind;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{
    Align2, Color32, CursorIcon, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Sense, Shape, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

pub const HEIGHT: f32 = 92.0;
/// Where the controls are centred.
const MIDDLE: f32 = 48.0;

fn event_colour(kind: EventKind) -> Color32 {
    match kind {
        EventKind::Miss => colour(MISS),
        EventKind::SliderBreak => Color32::from_rgb(255, 139, 61),
        EventKind::Meh => colour(MEH),
        EventKind::Ok => colour(OK),
    }
}

pub enum Action {
    Open,
    Screenshot,
    Help,
}

pub fn show(ui: &mut Ui, rect: Rect, viewer: &mut Viewer, settings: &mut Settings) -> Option<Action> {
    ui.painter().rect_filled(rect, 0, BAR);
    let middle = rect.top() + MIDDLE;
    let at = |x: f32, width: f32| Rect::from_center_size(pos2(x, middle), vec2(width, 44.0));

    if transport(ui, at(rect.left() + 36.0, 38.0), "Previous miss (Q)", Transport::Previous) {
        viewer.jump(-1);
    }
    let play = if viewer.clock.is_playing() { Transport::Pause } else { Transport::Play };
    if transport(ui, at(rect.left() + 74.0, 38.0), "Play or pause (Space)", play) {
        viewer.toggle();
    }
    if transport(ui, at(rect.left() + 112.0, 38.0), "Next miss (E)", Transport::Next) {
        viewer.jump(1);
    }
    const GAP: f32 = 24.0;
    let precise = |time: f64| format!("{}.{:03}", hud::clock(time), time as u64 % 1000);
    let write = |text: String, font: egui::FontId, tint: Color32| ui.painter().layout_no_wrap(text, font, tint);
    let end = viewer.session.end_time();
    // The room for the time is that of the longest one, so that the graph never moves. All digits are as wide.
    let room = write(precise(end), medium(18.0), TEXT).size().x;
    let time = write(precise(viewer.clock.now().max(0.0)), medium(18.0), TEXT);
    let left = rect.left() + 121.0 + GAP;
    let length = write(hud::clock(end), regular(14.0), faded(TEXT, 0.55));
    let right = rect.right();
    let length_left = right - 228.0 - length.size().x;
    ui.painter().galley(pos2(left, middle - time.size().y * 0.5), time, TEXT);
    ui.painter().galley(pos2(length_left, middle - length.size().y * 0.5), length, TEXT);

    let track = Rect::from_x_y_ranges(left + room + GAP..=length_left - GAP, rect.y_range());
    if track.width() > 40.0 {
        timeline(ui, track, viewer, &settings.timeline_marks);
    }
    hidden_button(ui, Rect::from_x_y_ranges(right - 210.0..=right - 178.0, middle - 12.0..=middle + 12.0), viewer);
    // As tall as the bar, so that their menus touch it.
    let tall = |x: f32, width: f32| Rect::from_x_y_ranges(right - x - width..=right - x, rect.y_range());
    marks_menu(ui, tall(128.0, 44.0), viewer, settings);
    speed_menu(ui, tall(80.0, 48.0), viewer);
    let left = viewer.wheel.shows_volume_until - ui.input(|i| i.time);
    if left > 0.0 {
        ui.ctx().request_repaint_after_secs(left as f32);
    }
    volume_menu(ui, tall(42.0, 36.0), settings, left > 0.0);
    more_menu(ui, tall(0.0, 42.0), settings)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Previous,
    Play,
    Pause,
    Next,
}

fn transport(ui: &Ui, rect: Rect, tip: &str, kind: Transport) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(tip), Sense::click());
    hover_square(ui, rect, &response);
    let painter = ui.painter();
    let c = rect.center();
    let bar = |x: f32, width: f32, half: f32| {
        painter.rect_filled(Rect::from_center_size(c + vec2(x, 0.0), vec2(width, half * 2.0)), 0, TEXT);
    };
    // From the flat side to the tip.
    let triangle = |from: f32, to: f32, half: f32| {
        let mut points = vec![c + vec2(from, -half), c + vec2(to, 0.0), c + vec2(from, half)];
        if to < from {
            points.reverse();
        }
        painter.add(Shape::convex_polygon(points, TEXT, Stroke::NONE));
    };
    match kind {
        Transport::Previous => {
            bar(-7.5, 3.0, 9.0);
            triangle(7.5, -5.0, 9.0);
        }
        Transport::Next => {
            triangle(-7.5, 5.0, 9.0);
            bar(7.5, 3.0, 9.0);
        }
        // Further to the right than its centre, because the tip weighs less than the flat side.
        Transport::Play => triangle(-7.0, 11.0, 11.0),
        Transport::Pause => {
            bar(-4.5, 5.0, 10.0);
            bar(4.5, 5.0, 10.0);
        }
    }
    response.on_hover_text(tip).clicked()
}

/// How hard the map is along the way, with the mistakes under it.
fn timeline(ui: &mut Ui, area: Rect, viewer: &mut Viewer, marks: &[bool; 4]) {
    const HEIGHT: f32 = 38.0;
    let response = ui.interact(area, ui.scope_id().with("timeline"), Sense::click_and_drag());
    let session = viewer.session.clone();
    let (start, end) = (viewer.start.min(0.0), session.end_time());
    let x_of = |time: f64| egui::remap(time as f32, start as f32..=end as f32, area.x_range());
    let painter = ui.painter();
    let ground = area.top() + 48.0;
    let time = viewer.clock.now();
    let now = x_of(time).clamp(area.left(), area.right());

    if let (Some(first), Some(last)) = (session.map.objects.first(), session.map.objects.last()) {
        let (from, to) = (x_of(first.time), x_of(last.end_time));
        let step = (to - from) / (session.strain.len().max(2) - 1) as f32;
        let mut mesh = egui::Mesh::default();
        for (i, value) in session.strain.iter().enumerate() {
            let x = from + i as f32 * step;
            mesh.colored_vertex(pos2(x, ground - value.max(0.04) * HEIGHT), Color32::WHITE);
            mesh.colored_vertex(pos2(x, ground), Color32::WHITE);
            if i > 0 {
                let v = i as u32 * 2;
                mesh.add_triangle(v - 2, v - 1, v);
                mesh.add_triangle(v - 1, v + 1, v);
            }
        }
        // The same shape twice, each half with its colour.
        let halves = [(area.left()..=now, ACCENT), (now..=area.right(), EMPTY)];
        for (part, tint) in halves {
            let mut mesh = mesh.clone();
            mesh.vertices.iter_mut().for_each(|v| v.color = tint);
            let clip = Rect::from_x_y_ranges(part, area.y_range());
            painter.with_clip_rect(clip.intersect(painter.clip_rect())).add(Shape::mesh(mesh));
        }
    }

    // The most important events are drawn last, on top.
    for (kind, _) in EventKind::ALL.into_iter().zip(marks).rev().filter(|(_, visible)| **visible) {
        let (top, height) =
            if matches!(kind, EventKind::Miss | EventKind::SliderBreak) { (4.0, 22.0) } else { (8.0, 13.0) };
        let mut last = f32::NEG_INFINITY;
        for event in session.events.iter().filter(|e| e.kind == kind) {
            let x = x_of(event.time);
            if x - last >= 1.0 {
                let mark = Rect::from_min_size(pos2(x - 1.5, ground + top), vec2(3.0, height));
                painter.rect_filled(mark, 0, event_colour(kind));
                last = x;
            }
        }
    }
    painter.rect_filled(Rect::from_x_y_ranges(now - 1.0..=now + 1.0, area.top() + 4.0..=ground + 4.0), 0, TEXT);
    if session.miss_at(time).is_some() {
        let mark = Rect::from_x_y_ranges(now - 3.0..=now + 3.0, ground + 4.0..=ground + 32.0);
        painter.rect_filled(mark, 0, colour(MISS));
    }

    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let time_at = |x: f32| egui::remap_clamp(x, area.x_range(), start as f32..=end as f32) as f64;
    if let Some(pointer) = response.interact_pointer_pos() {
        viewer.clock.seek(time_at(pointer.x));
    } else if let Some(pointer) = response.hover_pos() {
        time_bubble(ui, pos2(pointer.x, area.top() - 14.0), &hud::clock(time_at(pointer.x)));
    }
}

fn time_bubble(ui: &Ui, center: Pos2, text: &str) {
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("time"));
    let painter = ui.ctx().layer_painter(layer);
    let text = painter.layout_no_wrap(text.into(), medium(12.0), TEXT);
    let rect = Rect::from_center_size(center, text.size() + vec2(14.0, 8.0));
    painter.rect_filled(rect, 0, SELECTED);
    painter.galley(rect.center() - text.size() * 0.5, text, TEXT);
}

/// Hidden is not a filter: it changes how the notes look.
fn hidden_button(ui: &Ui, rect: Rect, viewer: &mut Viewer) {
    let response = ui.interact(rect.expand2(vec2(0.0, 10.0)), ui.scope_id().with("hidden"), Sense::click());
    let ink = if viewer.hidden {
        ui.painter().rect_filled(rect, 0, Color32::from_rgb(255, 204, 34));
        BACKGROUND
    } else {
        let tint = if response.hovered() { SECONDARY } else { OUTLINE };
        ui.painter().rect_stroke(rect, 0, Stroke::new(2.0, tint), StrokeKind::Inside);
        if response.hovered() { TEXT } else { SECONDARY }
    };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, "HD", bold(14.0), ink);
    let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Hidden (F)");
    if response.clicked() {
        viewer.hidden = !viewer.hidden;
    }
}

/// Chooses what is marked under the graph.
fn marks_menu(ui: &mut Ui, rect: Rect, viewer: &Viewer, settings: &mut Settings) {
    let button = menu_button(ui, rect, "marks");
    let c = pos2(rect.center().x, rect.top() + MIDDLE);
    let at = |points: &[(f32, f32)]| points.iter().map(|&(x, y)| c + vec2(x, y)).collect::<Vec<_>>();
    if settings.timeline_marks.contains(&false) {
        let cone = at(&[(-10.0, -9.0), (10.0, -9.0), (2.5, 0.0), (-2.5, 0.0)]);
        let spout = at(&[(-2.5, -0.5), (2.5, -0.5), (2.5, 10.0), (-2.5, 7.0)]);
        for part in [cone, spout] {
            ui.painter().add(Shape::convex_polygon(part, TEXT, Stroke::NONE));
        }
    }
    let outline = at(&[(-10.0, -9.0), (10.0, -9.0), (2.5, 0.0), (2.5, 10.0), (-2.5, 7.0), (-2.5, 0.0)]);
    ui.painter().add(Shape::closed_line(outline, Stroke::new(2.0, TEXT)));
    let button = button.on_hover_text("What the timeline shows");
    menu(&button, RectAlign::TOP, 280.0, PopupCloseBehavior::CloseOnClickOutside, |ui| {
        menu_title(ui, "On the timeline");
        for (kind, visible) in EventKind::ALL.into_iter().zip(&mut settings.timeline_marks) {
            let name = match kind {
                EventKind::Miss => "Misses",
                EventKind::SliderBreak => "Slider breaks",
                EventKind::Meh => "50s",
                EventKind::Ok => "100s",
            };
            let count = viewer.session.events.iter().filter(|e| e.kind == kind).count();
            if menu_mark(ui, *visible, event_colour(kind), name, count) {
                *visible = !*visible;
            }
        }
    });
}

fn speed_label(speed: f64) -> String {
    format!("{}x", (speed * 100.0).round() / 100.0)
}

fn speed_menu(ui: &mut Ui, rect: Rect, viewer: &mut Viewer) {
    let current = viewer.clock.state().speed;
    let button = menu_button(ui, rect, "speed");
    let end = pos2(rect.right() - 8.0, rect.top() + MIDDLE);
    ui.painter().text(end, Align2::RIGHT_CENTER, speed_label(current), medium(16.0), TEXT);
    let button = button.on_hover_text("Speed (Up and Down)");
    menu(&button, RectAlign::TOP, 130.0, PopupCloseBehavior::CloseOnClick, |ui| {
        for speed in viewer.speeds() {
            let note = match speed {
                0.75 => "HT",
                1.5 => "DT",
                _ => "",
            };
            if menu_choice(ui, (speed - current).abs() < 1e-3, &speed_label(speed), note, None) {
                viewer.clock.set_speed(speed);
            }
        }
    });
}

/// `just_changed` with the wheel, so it is shown for a moment even if nobody opened it.
fn volume_menu(ui: &mut Ui, rect: Rect, settings: &mut Settings, just_changed: bool) {
    let glyph = match settings.effective_volume() {
        v if v <= 0.0 => icon::SPEAKER_X,
        v if v < 0.5 => icon::SPEAKER_LOW,
        _ => icon::SPEAKER_HIGH,
    };
    // Never over another menu.
    let peeks = just_changed && !Popup::is_any_open(ui.ctx());
    if peeks {
        ui.painter().rect_filled(rect, 0, RAISED);
    }
    let button = menu_button(ui, rect, "volume");
    // The font leaves more room above its icons than below.
    let middle = pos2(rect.center().x, rect.top() + MIDDLE - 2.0);
    ui.painter().text(middle, Align2::CENTER_CENTER, glyph, icons(24.0), TEXT);
    let button = button.on_hover_text("Volume (M to mute)");
    let contents = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if icon_button(ui, glyph, 20.0, TEXT, "Mute").clicked() {
                settings.muted = !settings.muted;
            }
            ui.add_space(10.0);
            if slider(ui, 150.0, &mut settings.volume, 0.0..=1.0, 0.0).changed() {
                settings.muted = false;
            }
            let (value, _) = ui.allocate_exact_size(vec2(54.0, 24.0), Sense::hover());
            let text = format!("{:.0}%", settings.volume * 100.0);
            ui.painter().text(value.right_center(), Align2::RIGHT_CENTER, text, medium(15.0), TEXT);
        });
    };
    if peeks && !button.clicked() {
        menu_peek(&button, RectAlign::TOP, 280.0, contents);
    } else {
        menu(&button, RectAlign::TOP, 280.0, PopupCloseBehavior::CloseOnClickOutside, contents);
    }
}

fn more_menu(ui: &mut Ui, rect: Rect, settings: &mut Settings) -> Option<Action> {
    let mut action = None;
    let button = dots_button(ui, rect, rect.top() + MIDDLE);
    menu(&button, RectAlign::TOP_END, 280.0, PopupCloseBehavior::CloseOnClick, |ui| {
        let mut act = |ui: &mut Ui, label: &str, shortcut: &str, does: Action| {
            if menu_item(ui, None, label, shortcut) {
                action = Some(does);
            }
        };
        act(ui, "Open .osr", "Ctrl+O", Action::Open);
        act(ui, "Save a screenshot", "", Action::Screenshot);
        menu_line(ui);
        if menu_item(ui, Some(settings.show_panels), "Side panel", "H") {
            settings.show_panels = !settings.show_panels;
        }
        menu_line(ui);
        act(ui, "Shortcuts", "", Action::Help);
    });
    action
}
