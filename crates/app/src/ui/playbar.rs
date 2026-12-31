//! The bar at the bottom: play controls, timeline and playback options.

use super::hud;
use super::theme::*;
use crate::render::playfield::{MEH, MISS, OK};
use crate::session::EventKind;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{
    Align2, Color32, CursorIcon, PopupCloseBehavior, Pos2, Rect, RectAlign, Sense, Shape, Stroke, Ui, pos2, vec2,
};

pub const HEIGHT: f32 = 92.0;
/// Where the controls are centred.
const MIDDLE: f32 = 48.0;
pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

fn event_colour(kind: EventKind) -> Color32 {
    match kind {
        EventKind::Miss => colour(MISS),
        EventKind::SliderBreak => Color32::from_rgb(255, 139, 61),
        EventKind::Meh => colour(MEH),
        EventKind::Ok => colour(OK),
    }
}

pub enum Action {
    Library,
    Recent,
    Open,
    Screenshot,
    Settings,
    Help,
}

pub fn show(ui: &mut Ui, rect: Rect, viewer: &mut Viewer, settings: &mut Settings) -> Option<Action> {
    ui.painter().rect_filled(rect, 0, BAR);
    let middle = rect.top() + MIDDLE;
    let at = |x: f32, width: f32| Rect::from_center_size(pos2(x, middle), vec2(width, 44.0));

    if transport(ui, at(rect.left() + 50.0, 36.0), "Previous miss (Q)", Transport::Previous) {
        viewer.jump(-1);
    }
    let play = if viewer.clock.is_playing() { Transport::Pause } else { Transport::Play };
    if transport(ui, at(rect.left() + 100.0, 48.0), "Play or pause (Space)", play) {
        viewer.toggle();
    }
    if transport(ui, at(rect.left() + 150.0, 36.0), "Next miss (E)", Transport::Next) {
        viewer.jump(1);
    }
    const GAP: f32 = 24.0;
    let precise = |time: f64| format!("{}.{:03}", hud::clock(time), time as u64 % 1000);
    let write = |text: String, font: egui::FontId, tint: Color32| ui.painter().layout_no_wrap(text, font, tint);
    let end = viewer.session.end_time();
    // The room for the time is that of the longest one, so that the graph never moves. All digits are as wide.
    let room = write(precise(end), medium(18.0), TEXT).size().x;
    let time = write(precise(viewer.clock.now().max(0.0)), medium(18.0), TEXT);
    let left = rect.left() + 163.0 + GAP;
    let length = write(hud::clock(end), regular(14.0), faded(TEXT, 0.55));
    let right = rect.right();
    let length_left = right - 144.0 - length.size().x;
    ui.painter().galley(pos2(left, middle - time.size().y * 0.5), time, TEXT);
    ui.painter().galley(pos2(length_left, middle - length.size().y * 0.5), length, TEXT);

    let track = Rect::from_x_y_ranges(left + room + GAP..=length_left - GAP, rect.y_range());
    if track.width() > 40.0 {
        timeline(ui, track, viewer);
    }
    // As tall as the bar, so that their menus touch it.
    let tall = |x: f32, width: f32| Rect::from_x_y_ranges(right - x - width..=right - x, rect.y_range());
    speed_menu(ui, tall(80.0, 52.0), viewer);
    volume_menu(ui, tall(42.0, 36.0), settings);
    more_menu(ui, tall(0.0, 42.0), viewer, settings)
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
            bar(-10.0, 4.0, 13.0);
            triangle(12.0, -6.0, 13.0);
        }
        Transport::Next => {
            triangle(-12.0, 6.0, 13.0);
            bar(10.0, 4.0, 13.0);
        }
        Transport::Play => triangle(-16.0, 16.0, 20.0),
        Transport::Pause => {
            bar(-8.0, 9.0, 18.0);
            bar(8.0, 9.0, 18.0);
        }
    }
    response.on_hover_text(tip).clicked()
}

/// How hard the map is along the way, with the mistakes under it.
fn timeline(ui: &mut Ui, area: Rect, viewer: &mut Viewer) {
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
    for kind in EventKind::ALL.into_iter().rev() {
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
        for speed in SPEEDS {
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

fn volume_menu(ui: &mut Ui, rect: Rect, settings: &mut Settings) {
    let glyph = match settings.effective_volume() {
        v if v <= 0.0 => icon::SPEAKER_X,
        v if v < 0.5 => icon::SPEAKER_LOW,
        _ => icon::SPEAKER_HIGH,
    };
    let button = menu_button(ui, rect, "volume");
    // The font leaves more room above its icons than below.
    let middle = pos2(rect.center().x, rect.top() + MIDDLE - 2.0);
    ui.painter().text(middle, Align2::CENTER_CENTER, glyph, icons(24.0), TEXT);
    let button = button.on_hover_text("Volume (M to mute)");
    menu(&button, RectAlign::TOP, 280.0, PopupCloseBehavior::CloseOnClickOutside, |ui| {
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
    });
}

fn more_menu(ui: &mut Ui, rect: Rect, viewer: &mut Viewer, settings: &mut Settings) -> Option<Action> {
    let mut action = None;
    let button = dots_button(ui, rect, rect.top() + MIDDLE);
    menu(&button, RectAlign::TOP_END, 280.0, PopupCloseBehavior::CloseOnClick, |ui| {
        let mut act = |ui: &mut Ui, label: &str, shortcut: &str, does: Action| {
            if menu_item(ui, None, label, shortcut) {
                action = Some(does);
            }
        };
        act(ui, "Library", "Esc", Action::Library);
        act(ui, "Recent plays", "L", Action::Recent);
        act(ui, "Open .osr", "Ctrl+O", Action::Open);
        act(ui, "Save a screenshot", "", Action::Screenshot);
        menu_line(ui);
        if menu_item(ui, Some(viewer.hidden), "Hidden", "F") {
            viewer.hidden = !viewer.hidden;
        }
        if menu_item(ui, Some(settings.show_panels), "Side panel", "H") {
            settings.show_panels = !settings.show_panels;
        }
        menu_line(ui);
        act(ui, "Settings", "", Action::Settings);
        act(ui, "Shortcuts", "", Action::Help);
    });
    action
}
