//! The selected play of the library, in motion over its background. It is only for show, so it has no sound.

use super::theme::*;
use crate::render::gpu::SceneCallback;
use crate::render::playfield::{self, Options, View};
use crate::render::shapes::{Picture, Scene};
use crate::session::Session;
use crate::settings::{PreviewStart, Settings};
use egui::{Color32, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use egui_wgpu::wgpu::TextureFormat;
use rewind_core::math::Vec2;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Seconds that everything takes to appear: first the background darkens, and then comes the cursor.
const ENTRY: f32 = 0.6;
const EXIT: f32 = 0.25;

pub struct Preview {
    pub replay: PathBuf,
    /// Seconds since the play was selected.
    waited: f32,
    is_wanted: bool,
    /// The user stopped it, so it does not start again by itself.
    was_stopped: bool,
    entered: f32,
    left: f32,
    /// Position in the replay.
    time: f64,
    last_frame: Instant,
}

/// What there is to show, as far as it has been read.
pub struct Contents<'a> {
    pub session: Option<&'a Session>,
    /// The background, to be drawn as it is, and the part of it that fits.
    pub still: Option<(egui::TextureId, Rect)>,
    pub picture: Option<&'a Arc<Picture>>,
    /// Nothing else is coming.
    pub is_complete: bool,
}

fn part(value: f32, from: f32, to: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

impl Preview {
    pub fn new(replay: PathBuf) -> Preview {
        Preview {
            replay,
            waited: 0.0,
            is_wanted: false,
            was_stopped: false,
            entered: 0.0,
            left: 0.0,
            time: 0.0,
            last_frame: Instant::now(),
        }
    }

    fn toggle(&mut self) {
        self.is_wanted = !self.is_wanted;
        self.was_stopped = !self.is_wanted;
    }

    /// Moves on by some seconds. `play` has where the replay starts and ends and its rate, once it can be shown.
    fn step(&mut self, seconds: f32, start: PreviewStart, wait: f32, play: Option<(f64, f64, f64)>) {
        self.waited += seconds;
        if !self.was_stopped {
            self.is_wanted |= match start {
                PreviewStart::OnClick => false,
                PreviewStart::AfterWait => self.waited >= wait,
                PreviewStart::Instantly => true,
            };
        }
        let Some((from, to, rate)) = play else { return };
        if self.is_wanted {
            if self.entered == 0.0 {
                self.time = from;
            }
            self.left = (self.left - seconds).max(0.0);
            self.entered = (self.entered + seconds).min(ENTRY);
        } else if self.entered > 0.0 {
            self.left += seconds;
            if self.left >= EXIT {
                (self.entered, self.left) = (0.0, 0.0);
            }
        }
        if self.entered > 0.0 {
            self.time += seconds as f64 * 1000.0 * rate;
            if self.time >= to {
                self.time = from;
            }
        }
    }

    /// How dark the background is, and how visible the button and the cursor are.
    fn stage(&self) -> (f32, f32, f32) {
        let dark = smooth(part(self.entered, 0.0, 0.5)) * (1.0 - smooth(part(self.left, 0.0, EXIT)));
        let button = (1.0 - part(self.entered, 0.0, 0.15)).max(part(self.left, 0.1, EXIT));
        let cursor = part(self.entered, 0.35, ENTRY) * (1.0 - part(self.left, 0.0, 0.15));
        (dark, button, cursor)
    }

    /// It stands still unless `is_active`.
    pub fn show(
        &mut self,
        ui: &Ui,
        rect: Rect,
        contents: &Contents,
        settings: &Settings,
        is_active: bool,
        target: TextureFormat,
    ) {
        let response = ui.interact(rect, ui.scope_id().with("preview"), Sense::click());
        if response.clicked() {
            self.toggle();
        }
        let now = Instant::now();
        // Coming back after a while, it continues where it was.
        let seconds = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let session = contents.session.filter(|_| contents.picture.is_some() || contents.is_complete);
        if is_active {
            let play = session.map(|s| {
                let (from, to) = s.preview();
                (from, to, s.rules.rate)
            });
            self.step(seconds, settings.preview, settings.preview_wait, play);
            if session.is_some() && (self.is_wanted || self.entered > 0.0) {
                ui.ctx().request_repaint();
            } else if !self.is_wanted && !self.was_stopped && settings.preview == PreviewStart::AfterWait {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
        }

        let (dark, button, cursor) = self.stage();
        let painter = ui.painter().with_clip_rect(rect);
        if let Some(session) = session.filter(|_| dark > 0.0) {
            let ppp = ui.ctx().pixels_per_point();
            let size = rect.size() * ppp;
            let view = View::fit(Vec2::ZERO, Vec2 { x: size.x, y: size.y }, session.map.radius);
            let mut scene = Scene {
                size: [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32],
                dim: settings.background_dim,
                blur: settings.blur,
                picture: contents.picture.cloned(),
                ..Default::default()
            };
            let hidden = session.replay.mods.has("HD");
            let options = Options { hidden, show_border: false, notes: settings.notes, plain_cursor: Some(cursor) };
            playfield::draw(&mut scene, session, view, self.time, &options);
            painter.add(egui_wgpu::Callback::new_paint_callback(rect, SceneCallback { scene, target }));
        }
        // On top of the notes, which come out as it fades.
        let still = Color32::WHITE.gamma_multiply(1.0 - dark);
        match contents.still {
            Some((texture, uv)) => _ = painter.image(texture, rect, uv, still),
            None => _ = painter.rect_filled(rect, 0, faded(RAISED, 1.0 - dark)),
        }
        // There is nothing to play if the replay could not be read.
        if contents.session.is_none() && contents.is_complete {
            return;
        }
        let corner = Rect::from_min_size(rect.left_bottom() - vec2(0.0, 48.0), vec2(48.0, 48.0));
        painter.rect_filled(corner, 0, faded(BAR, button));
        let at = |x: f32, y: f32| -> Pos2 { pos2(corner.left() + x, corner.top() + y) };
        let triangle = vec![at(18.5, 14.0), at(34.5, 24.0), at(18.5, 34.0)];
        painter.add(Shape::convex_polygon(triangle, faded(TEXT, button), Stroke::NONE));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Preview"));
        response.on_hover_cursor(CursorIcon::PointingHand);
    }

    #[cfg(test)]
    pub fn position(&self) -> Option<f64> {
        (self.entered > 0.0).then_some(self.time.round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAY: Option<(f64, f64, f64)> = Some((5000.0, 6000.0, 1.5));

    #[test]
    fn it_starts_by_itself_unless_it_was_stopped() {
        let mut preview = Preview::new(PathBuf::new());
        preview.step(0.5, PreviewStart::OnClick, 1.0, PLAY);
        preview.step(0.4, PreviewStart::AfterWait, 1.0, PLAY);
        assert_eq!(preview.stage(), (0.0, 1.0, 0.0));
        // The replay is still being read when the wait ends.
        preview.step(0.2, PreviewStart::AfterWait, 1.0, None);
        assert_eq!(preview.position(), None);
        preview.step(0.1, PreviewStart::AfterWait, 1.0, PLAY);
        assert_eq!(preview.position(), Some(5150.0));

        preview.toggle();
        for _ in 0..30 {
            preview.step(0.1, PreviewStart::Instantly, 1.0, PLAY);
        }
        assert_eq!(preview.stage(), (0.0, 1.0, 0.0));
        preview.toggle();
        preview.step(0.1, PreviewStart::OnClick, 1.0, PLAY);
        assert_eq!(preview.position(), Some(5150.0));
    }

    #[test]
    fn it_repeats_without_going_back_to_the_background() {
        let mut preview = Preview::new(PathBuf::new());
        for _ in 0..6 {
            preview.step(0.1, PreviewStart::Instantly, 1.0, PLAY);
        }
        preview.step(0.1, PreviewStart::Instantly, 1.0, PLAY);
        assert_eq!(preview.position(), Some(5000.0));
        assert_eq!(preview.stage(), (1.0, 0.0, 1.0));
    }
}
