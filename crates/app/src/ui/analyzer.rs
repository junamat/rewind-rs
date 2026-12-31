//! The page where a replay is watched.

use super::theme::{WHEEL_STEP, slide};
use super::{hud, playbar};
use crate::render::gpu::SceneCallback;
use crate::render::playfield::{self, Options, View};
use crate::render::shapes::Scene;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use egui_wgpu::wgpu::TextureFormat;
use rewind_core::analysis::Detail;
use rewind_core::math::Vec2;

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    viewer: &mut Viewer,
    settings: &mut Settings,
    target: TextureFormat,
) -> Option<playbar::Action> {
    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - playbar::HEIGHT), rect.max);
    // Narrow windows need the room for the playfield.
    let side = hud::PANEL_WIDTH * slide(ui.ctx(), "side", settings.show_panels && rect.width() > 960.0);
    let stage = Rect::from_min_max(rect.min, pos2(rect.right() - side, bar.top()));
    if stage.is_positive() {
        show_stage(ui, stage, viewer, settings, target);
    }
    if side > 0.0 {
        let size = vec2(hud::PANEL_WIDTH, bar.top() - rect.top());
        hud::panel(ui, Rect::from_min_size(stage.right_top(), size), viewer);
    }
    playbar::show(ui, bar, viewer, settings)
}

/// What each step of the wheel counts for in the replay, compared with `WHEEL_STEP`.
const REPLAY_STEP: f32 = 40.0;

fn show_stage(ui: &mut Ui, stage: Rect, viewer: &mut Viewer, settings: &Settings, target: TextureFormat) {
    let ppp = ui.ctx().pixels_per_point();
    let response = ui.interact(stage, ui.scope_id().with("stage"), Sense::click());
    if response.clicked() {
        viewer.toggle();
    }
    let session = viewer.session.clone();
    let time = viewer.clock.now();

    let lanes = Rect::from_min_size(stage.min, vec2(stage.width(), hud::LANES_HEIGHT));
    let field = Rect::from_min_max(pos2(stage.left(), lanes.bottom() + 38.0), stage.max - vec2(0.0, 4.0));

    let size = [(stage.width() * ppp).round().max(1.0) as u32, (stage.height() * ppp).round().max(1.0) as u32];
    let to_pixels = |p: Pos2| Vec2 { x: (p.x - stage.left()) * ppp, y: (p.y - stage.top()) * ppp };
    let view = View::fit(to_pixels(field.min), to_pixels(field.max), session.map.radius);
    let mut scene = Scene {
        size,
        dim: settings.background_dim,
        blur: settings.blur,
        picture: viewer.picture.clone(),
        ..Default::default()
    };
    let options =
        Options { hidden: viewer.hidden, show_border: settings.show_border, notes: settings.notes, plain_cursor: None };
    playfield::draw(&mut scene, &session, view, time, &options);
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(stage, SceneCallback { scene, target }));

    let over_stage = ui.painter().with_clip_rect(stage);
    hud::totals(&over_stage, stage, viewer);
    hud::hit_error(ui, pos2(stage.center().x, stage.bottom() - 19.0), viewer);
    if let Some(miss) = session.miss_at(time) {
        let on_screen = |p: Vec2| {
            let p = view.at(p);
            stage.min + vec2(p.x, p.y) / ppp
        };
        let note = |object: usize| on_screen(session.map.objects[object].pos);
        let places = hud::Places {
            cursor: on_screen(miss.cursor),
            note: note(miss.object),
            pending: if let Detail::Pending(n) = miss.detail { Some(note(n)) } else { None },
            radius: session.map.radius * view.scale / ppp,
        };
        hud::miss_label(&over_stage, &places, stage.shrink(8.0), &session, miss, session.miss_opacity(miss, time));
    }
    let on_lanes = hud::lanes(ui, lanes, viewer);

    // Even if the pointer is elsewhere, because the movement goes on for some frames after the event.
    viewer.scrolls_by_lines = ui.input(|i| last_scroll_is_by_lines(&i.events)).unwrap_or(viewer.scrolls_by_lines);

    if response.hovered() || on_lanes.hovered() {
        wheel(ui, viewer);
    }
}

/// Whether the latest scroll comes from a wheel, which counts steps instead of a distance.
fn last_scroll_is_by_lines(events: &[egui::Event]) -> Option<bool> {
    events.iter().rev().find_map(|event| match event {
        egui::Event::MouseWheel { unit, .. } => Some(*unit == egui::MouseWheelUnit::Line),
        _ => None,
    })
}

/// The wheel moves through the replay, or zooms the keys while Alt is held.
fn wheel(ui: &Ui, viewer: &mut Viewer) {
    let (scroll, alt) = ui.input(|i| (i.smooth_scroll_delta().y, i.modifiers.alt));
    if scroll == 0.0 {
        return;
    }
    // Lists move faster with a wheel, but the replay does not. Touchpads give an exact distance.
    let scroll = if viewer.scrolls_by_lines { scroll * REPLAY_STEP / WHEEL_STEP } else { scroll };
    if alt {
        viewer.key_window = (viewer.key_window * (1.0 - scroll as f64 * 0.004)).clamp(100.0, 2000.0);
    } else {
        viewer.clock.pause();
        viewer.nudge(-scroll as f64 * 1.2 * viewer.session.rules.rate);
    }
}
