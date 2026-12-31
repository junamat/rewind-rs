//! The bar at the bottom: play controls, timeline and playback options.

use super::hud;
use super::theme::*;
use crate::render::playfield::{MEH, MISS, OK};
use crate::session::EventKind;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{Align2, Color32, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

pub const HEIGHT: f32 = 92.0;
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
    let middle = rect.top() + 48.0;
    let at = |x: f32, width: f32| Rect::from_center_size(pos2(x, middle), vec2(width, 44.0));

    if transport(ui, at(rect.left() + 50.0, 36.0), "Previous miss (Q)", Transport::Previous) {
        viewer.jump(-1, &settings.shown_events);
    }
    let play = if viewer.clock.is_playing() { Transport::Pause } else { Transport::Play };
    if transport(ui, at(rect.left() + 100.0, 48.0), "Play or pause (Space)", play) {
        viewer.toggle();
    }
    if transport(ui, at(rect.left() + 150.0, 36.0), "Next miss (E)", Transport::Next) {
        viewer.jump(1, &settings.shown_events);
    }
    let now = viewer.clock.now().max(0.0);
    let text = format!("{}.{:03}", hud::clock(now), now as u64 % 1000);
    ui.painter().text(pos2(rect.left() + 246.0, middle), Align2::RIGHT_CENTER, text, medium(18.0), TEXT);

    let right = rect.right();
    let track = Rect::from_min_max(pos2(rect.left() + 260.0, rect.top()), pos2(right - 176.0, rect.bottom()));
    if track.width() > 40.0 {
        timeline(ui, track, viewer, settings);
    }
    let length = hud::clock(viewer.session.end_time());
    let quiet = faded(TEXT, 0.55);
    ui.painter().text(pos2(right - 142.0, middle), Align2::CENTER_CENTER, length, regular(14.0), quiet);
    speed_menu(ui, at(right - 96.0, 36.0), viewer);
    volume_menu(ui, at(right - 58.0, 34.0), settings);
    more_menu(ui, at(right - 26.0, 30.0), viewer, settings)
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
fn timeline(ui: &mut Ui, area: Rect, viewer: &mut Viewer, settings: &Settings) {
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
    for kind in EventKind::ALL.into_iter().rev().filter(|k| settings.shown_events[*k as usize]) {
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
    let button = ui.interact(rect, ui.scope_id().with("speed"), Sense::click());
    hover_square(ui, rect, &button);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, speed_label(current), medium(16.0), TEXT);
    egui::Popup::menu(&button.on_hover_text("Speed (Up and Down)")).align(egui::RectAlign::TOP).show(|ui| {
        ui.set_min_width(110.0);
        for speed in SPEEDS {
            let note = match speed {
                0.75 => "HT",
                1.5 => "DT",
                _ => "",
            };
            if menu_item(ui, (speed - current).abs() < 1e-3, &speed_label(speed), note) {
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
    let button = ui.interact(rect, ui.scope_id().with("volume"), Sense::click());
    hover_square(ui, rect, &button);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icons(24.0), TEXT);
    egui::Popup::menu(&button.on_hover_text("Volume (M to mute)"))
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

fn more_menu(ui: &mut Ui, rect: Rect, viewer: &mut Viewer, settings: &mut Settings) -> Option<Action> {
    let mut action = None;
    let button = dots_button(ui, rect);
    egui::Popup::menu(&button).align(egui::RectAlign::TOP_END).show(|ui| {
        ui.set_min_width(230.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut act = |ui: &mut Ui, label: &str, shortcut: &str, does: Action| {
            if menu_item(ui, false, label, shortcut) {
                action = Some(does);
            }
        };
        act(ui, "Library", "Esc", Action::Library);
        act(ui, "Recent plays", "L", Action::Recent);
        act(ui, "Open .osr", "Ctrl+O", Action::Open);
        act(ui, "Save a screenshot", "", Action::Screenshot);
        ui.separator();
        if menu_item(ui, viewer.hidden, "Hidden", "F") {
            viewer.hidden = !viewer.hidden;
        }
        if menu_item(ui, settings.show_panels, "Side panel", "H") {
            settings.show_panels = !settings.show_panels;
        }
        ui.separator();
        ui.label(egui::RichText::new("On the timeline").font(regular(12.0)).color(SECONDARY));
        for (i, name) in ["Misses", "Slider breaks", "50s", "100s"].into_iter().enumerate() {
            if menu_item(ui, settings.shown_events[i], name, &viewer.event_counts[i].to_string()) {
                settings.shown_events[i] = !settings.shown_events[i];
            }
        }
        ui.separator();
        act(ui, "Settings", "", Action::Settings);
        act(ui, "Shortcuts", "", Action::Help);
    });
    action
}
