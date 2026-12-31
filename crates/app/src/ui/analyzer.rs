//! The page where a replay is watched.

use super::theme::*;
use super::{hud, playbar};
use crate::render::gpu::SceneCallback;
use crate::render::playfield::{self, Options, View};
use crate::render::shapes::Scene;
use crate::settings::Settings;
use crate::viewer::Viewer;
use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};
use egui_wgpu::wgpu::TextureFormat;
use rewind_core::math::Vec2;

const GAP: f32 = 16.0;
const EDGE: f32 = 12.0;
const KEYS_HEIGHT: f32 = 84.0;

pub fn show(
    ui: &mut Ui,
    rect: Rect,
    viewer: &mut Viewer,
    settings: &mut Settings,
    target: TextureFormat,
) -> Option<playbar::Action> {
    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - playbar::HEIGHT), rect.max);
    let canvas = Rect::from_min_max(rect.min, pos2(rect.right(), bar.top() - GAP));
    if canvas.is_positive() {
        show_canvas(ui, canvas, viewer, settings, target);
    }
    playbar::show(ui, bar, viewer, settings)
}

fn show_canvas(ui: &mut Ui, canvas: Rect, viewer: &mut Viewer, settings: &Settings, target: TextureFormat) {
    let ppp = ui.ctx().pixels_per_point();
    let response = ui.interact(canvas, ui.scope_id().with("canvas"), Sense::click());
    if response.clicked() {
        viewer.toggle();
    }
    let session = viewer.session.clone();
    let time = viewer.clock.now();

    // The panels leave the middle free unless the window is too narrow for them.
    let panels = settings.show_panels && canvas.width() > 940.0 && canvas.height() > 420.0;
    let side = if panels { hud::PANEL_WIDTH + EDGE } else { 0.0 };
    let middle = Rect::from_min_max(
        pos2(canvas.left() + side + EDGE, canvas.top() + EDGE),
        pos2(canvas.right() - side - EDGE, canvas.bottom() - EDGE),
    );
    let keys = Rect::from_min_size(middle.min, vec2(middle.width(), KEYS_HEIGHT));
    let field =
        Rect::from_min_max(pos2(middle.left(), keys.bottom() + 6.0), pos2(middle.right(), middle.bottom() - 40.0));

    let size = [(canvas.width() * ppp).round().max(1.0) as u32, (canvas.height() * ppp).round().max(1.0) as u32];
    let to_pixels = |p: Pos2| Vec2 { x: (p.x - canvas.left()) * ppp, y: (p.y - canvas.top()) * ppp };
    let view = View::fit(to_pixels(field.min), to_pixels(field.max), session.map.radius);
    let mut scene = Scene {
        size,
        corner: RADIUS as f32 * ppp,
        dim: settings.background_dim,
        blur: settings.background_blur,
        picture: viewer.picture.clone(),
        ..Default::default()
    };
    let options = Options { hidden: viewer.hidden, show_border: settings.show_border };
    playfield::draw(&mut scene, &session, view, time, &options);
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(canvas, SceneCallback { scene, target }));

    let miss = session.miss_at(time);
    if let Some(miss) = miss {
        let on_screen = |p: Vec2| {
            let p = view.at(p);
            canvas.min + vec2(p.x, p.y) / ppp
        };
        let (at, note) = (on_screen(miss.cursor), on_screen(session.map.objects[miss.object].pos));
        let since = (time - session.moment(miss)) / session.rules.rate;
        let opacity = 1.0 - ((since - 450.0) / 250.0).clamp(0.0, 1.0) as f32;
        hud::miss_label(ui.painter(), at, note, canvas.shrink(8.0), miss, opacity);
    }

    let on_keys = hud::keys_overlay(ui, keys, viewer);
    hud::hit_error(ui, pos2(field.center().x, middle.bottom() - 14.0), viewer);
    if panels {
        hud::stats(ui, pos2(canvas.left() + EDGE, canvas.top() + EDGE), viewer);
        let left = canvas.right() - EDGE - hud::PANEL_WIDTH;
        let mut y = canvas.top() + EDGE;
        y += hud::aim(ui, pos2(left, y), viewer) + 8.0;
        y += hud::causes(ui, pos2(left, y), viewer) + 8.0;
        let room = canvas.bottom() - EDGE - 54.0 - y;
        if let Some(miss) = miss.filter(|_| room > 112.0) {
            hud::miss_details(ui, pos2(left, y), &session, miss);
        }
        hud::key_counters(ui, canvas.max - vec2(EDGE, EDGE), viewer);
    }

    if response.hovered() || on_keys.hovered() {
        wheel(ui, viewer);
    }
}

/// The wheel moves through the replay, or zooms the key overlay while Alt is held.
fn wheel(ui: &Ui, viewer: &mut Viewer) {
    let (scroll, alt) = ui.input(|i| (i.smooth_scroll_delta().y, i.modifiers.alt));
    if scroll == 0.0 {
        return;
    }
    if alt {
        viewer.key_window = (viewer.key_window * (1.0 - scroll as f64 * 0.004)).clamp(100.0, 2000.0);
    } else {
        viewer.clock.pause();
        viewer.nudge(-scroll as f64 * 1.2 * viewer.session.rules.rate);
    }
}
