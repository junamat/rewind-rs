//! Builds the picture of the playfield at a given moment.

use super::digits;
use super::shapes::{Rgba, Scene, Shape, WHITE, alpha, blend, rgb};
use crate::session::Session;
use rewind_core::math::{PLAYFIELD_HEIGHT, PLAYFIELD_WIDTH, Vec2, vec2};
use rewind_core::playable::{CheckpointKind, HitObject, Slider};
use rewind_core::replay::{Buttons, Frame};
use rewind_core::sim::{FOLLOW_SCALE, Outcome, PressTarget};

pub const LEFT: [u8; 3] = [255, 165, 0];
pub const RIGHT: [u8; 3] = [0, 230, 80];
const BOTH: [u8; 3] = [60, 189, 193];
const NO_KEY: [u8; 3] = [150, 165, 172];
pub const MISS: [u8; 3] = [255, 64, 72];
pub const GREAT: [u8; 3] = [50, 188, 231];
pub const OK: [u8; 3] = [87, 227, 19];
pub const MEH: [u8; 3] = [218, 174, 70];

/// Real milliseconds that circles take to disappear after being hit or missed.
const HIT_FADE: f64 = 180.0;
const MISS_FADE: f64 = 120.0;
const SLIDER_FADE: f64 = 220.0;
const JUDGEMENT_FADE: f64 = 600.0;
/// Frames of cursor movement shown behind it.
const TRAIL: usize = 25;

pub fn outcome_colour(outcome: Outcome) -> [u8; 3] {
    match outcome {
        Outcome::Great | Outcome::TickHit | Outcome::TailHit => GREAT,
        Outcome::Ok => OK,
        Outcome::Meh => MEH,
        _ => MISS,
    }
}

pub fn key_colour(buttons: Buttons) -> [u8; 3] {
    match (buttons.left(), buttons.right()) {
        (true, true) => BOTH,
        (true, false) => LEFT,
        (false, true) => RIGHT,
        (false, false) => NO_KEY,
    }
}

/// Where the playfield goes in the canvas, in pixels.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub origin: Vec2,
    pub scale: f32,
}

impl View {
    /// Fits the playfield, with room for circles on its edges, inside a rectangle.
    pub fn fit(min: Vec2, max: Vec2, radius: f32) -> View {
        let margin = radius + 6.0;
        let size = max - min;
        let scale =
            (size.x / (PLAYFIELD_WIDTH + margin * 2.0)).min(size.y / (PLAYFIELD_HEIGHT + margin * 2.0)).max(0.05);
        let origin = min + size * 0.5 - vec2(PLAYFIELD_WIDTH, PLAYFIELD_HEIGHT) * (scale * 0.5);
        View { origin, scale }
    }

    pub fn at(&self, p: Vec2) -> Vec2 {
        self.origin + p * self.scale
    }
}

pub struct Options {
    pub hidden: bool,
    pub show_border: bool,
}

pub fn draw(scene: &mut Scene, session: &Session, view: View, time: f64, options: &Options) {
    let painter =
        Painter { session, view, time, rate: session.rules.rate, options, radius: session.map.radius * view.scale };
    if options.show_border {
        let size = vec2(PLAYFIELD_WIDTH, PLAYFIELD_HEIGHT) * view.scale;
        let half = [size.x * 0.5, size.y * 0.5];
        scene.add(Shape::frame(view.origin + size * 0.5, half, 6.0, 1.5, alpha(WHITE, 0.16)));
    }
    let around = session.around(time, 1500.0 * painter.rate);
    // Later objects go underneath.
    for i in around.clone().rev() {
        painter.object(scene, i);
    }
    for i in around.clone().rev() {
        painter.approach_circle(scene, i);
    }
    for i in around {
        painter.judgement(scene, i);
    }
    painter.cursor(scene);
    painter.miss(scene);
}

struct Painter<'a> {
    session: &'a Session,
    view: View,
    time: f64,
    rate: f64,
    options: &'a Options,
    /// Circle radius in pixels.
    radius: f32,
}

fn progress(time: f64, from: f64, duration: f64) -> f32 {
    ((time - from) / duration.max(1e-3)).clamp(0.0, 1.0) as f32
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl Painter<'_> {
    fn object(&self, scene: &mut Scene, i: usize) {
        let object = &self.session.map.objects[i];
        if object.is_spinner() {
            return self.spinner(scene, object);
        }
        if let Some(slider) = object.slider() {
            self.slider(scene, i, object, slider);
        }
        self.circle(scene, i, object);
    }

    fn appearance(&self, object: &HitObject) -> f32 {
        let map = &self.session.map;
        progress(self.time, object.time - map.preempt, map.fade_in)
    }

    /// Opacity under Hidden, where notes disappear before they have to be hit.
    fn hidden_fade(&self, object: &HitObject, until: f64) -> f32 {
        if !self.options.hidden {
            return 1.0;
        }
        let map = &self.session.map;
        let start = object.time - map.preempt + map.preempt * 0.4;
        1.0 - progress(self.time, start, until - start)
    }

    fn colour(&self, i: usize) -> [f32; 3] {
        rgb(self.session.colour(i))
    }

    fn circle(&self, scene: &mut Scene, i: usize, object: &HitObject) {
        let map = &self.session.map;
        let hidden = self.hidden_fade(object, object.time - map.preempt * 0.3);
        let (mut opacity, mut scale, mut flash) = (self.appearance(object) * hidden, 1.0, 0.0);
        let mut colour = self.colour(i);
        if let Some((judged, hit)) = self.session.fates[i].head
            && self.time >= judged
        {
            let t = progress(self.time, judged, if hit { HIT_FADE } else { MISS_FADE } * self.rate);
            opacity *= 1.0 - t;
            if hit {
                scale += 0.35 * ease_out(t);
                flash = 1.0 - t;
            } else {
                colour = blend(colour, rgb(MISS), 0.7);
            }
        }
        if opacity <= 0.0 {
            return;
        }
        let center = self.view.at(object.pos);
        self.circle_piece(scene, center, self.radius * scale, colour, opacity, flash);
        if flash == 0.0 {
            self.number(scene, center, object.combo_number, opacity);
        }
    }

    fn circle_piece(&self, scene: &mut Scene, center: Vec2, radius: f32, colour: [f32; 3], opacity: f32, flash: f32) {
        scene.add(Shape::glow(center, radius * 1.45, 1.6, alpha(colour, 0.32 * opacity)));
        scene.add(Shape::disc(center, radius, alpha(WHITE, opacity)));
        let ring = blend(colour, WHITE, 0.08);
        let deep = blend(colour, [0.0; 3], 0.45);
        scene.add(Shape::gradient(center, radius * 0.89, alpha(deep, opacity), alpha(ring, opacity), 2.2));
        let core = blend(colour, [0.0; 3], 0.80);
        let core_edge = blend(colour, [0.0; 3], 0.62);
        scene.add(Shape::gradient(center, radius * 0.70, alpha(core, opacity), alpha(core_edge, opacity), 1.6));
        if flash > 0.0 {
            scene.add(Shape::disc(center, radius, alpha(blend(colour, WHITE, 0.6), flash * opacity * 0.7)).additive());
        }
    }

    fn number(&self, scene: &mut Scene, center: Vec2, number: usize, opacity: f32) {
        let height = self.radius * if number < 100 { 0.52 } else { 0.40 };
        let digits: Vec<usize> = number.to_string().bytes().map(|b| (b - b'0') as usize).collect();
        // Cells are wider than the digits in them.
        let advance = height * 2.0 * digits::ASPECT * 0.74;
        for (n, &digit) in digits.iter().enumerate() {
            let x = (n as f32 - (digits.len() - 1) as f32 * 0.5) * advance;
            let half = [height * digits::ASPECT, height];
            scene.add(Shape::glyph(center + vec2(x, 0.0), half, digits::uv(digit), alpha(WHITE, opacity)));
        }
    }

    fn approach_circle(&self, scene: &mut Scene, i: usize) {
        let object = &self.session.map.objects[i];
        let judged = self.session.fates[i].head.is_some_and(|(t, _)| self.time >= t);
        if object.is_spinner() || judged || self.time > object.time || (self.options.hidden && i > 0) {
            return;
        }
        let map = &self.session.map;
        let left = progress(object.time - self.time, 0.0, map.preempt);
        let opacity = progress(self.time, object.time - map.preempt, (map.fade_in * 2.0).min(map.preempt)) * 0.9;
        let radius = self.radius * (1.0 + 3.0 * left);
        let width = (self.radius * 0.085).max(1.5);
        let colour = blend(self.colour(i), WHITE, 0.12);
        scene.add(Shape::ring(self.view.at(object.pos), radius, width, alpha(colour, opacity)));
    }

    fn slider(&self, scene: &mut Scene, i: usize, object: &HitObject, slider: &Slider) {
        let map = &self.session.map;
        let end = self.session.fates[i].result.map_or(object.end_time, |(t, _)| t.max(object.end_time));
        let mut opacity = self.appearance(object);
        let gone = progress(self.time, end.max(object.end_time), SLIDER_FADE * self.rate);
        opacity *= 1.0 - gone;
        if self.options.hidden {
            opacity *= self.hidden_fade(object, object.end_time);
        }
        if opacity <= 0.0 {
            return;
        }
        let colour = self.colour(i);
        // The body grows from the head while it appears.
        let grown = progress(self.time, object.time - map.preempt, map.preempt / 3.0) as f64;
        let points: Vec<Vec2> =
            slider.path.slice(0.0, grown).into_iter().map(|p| self.view.at(object.pos + p)).collect();
        scene.add_body(&points, self.radius, colour, opacity);

        let start = object.time;
        for (c, checkpoint) in slider.checkpoints.iter().enumerate() {
            let position = self.view.at(object.pos + checkpoint.offset);
            if self.time >= checkpoint.time || grown < 1.0 {
                continue;
            }
            match checkpoint.kind {
                CheckpointKind::Tick => {
                    // Ticks of later spans appear once the ball is on its way.
                    let span_start = start + checkpoint.span as f64 * slider.span_duration;
                    if checkpoint.span == 0 || self.time >= span_start {
                        scene.add(Shape::disc(position, self.radius * 0.11, alpha(WHITE, opacity * 0.9)));
                    }
                }
                CheckpointKind::Repeat => {
                    let shown_from = checkpoint.time - slider.span_duration * 2.0;
                    let is_next_here = slider.checkpoints[..c].iter().all(|o| {
                        o.kind != CheckpointKind::Repeat || self.time >= o.time || o.span % 2 != checkpoint.span % 2
                    });
                    if is_next_here && (checkpoint.span < 2 || self.time >= shown_from) {
                        self.reverse_arrow(scene, object, slider, checkpoint.span, position, colour, opacity);
                    }
                }
                CheckpointKind::Tail => {}
            }
        }
        if self.time >= object.time && self.time <= object.end_time {
            self.ball(scene, i, object, colour);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn reverse_arrow(
        &self,
        scene: &mut Scene,
        object: &HitObject,
        slider: &Slider,
        span: usize,
        position: Vec2,
        colour: [f32; 3],
        opacity: f32,
    ) {
        let (at, before) = if span.is_multiple_of(2) { (1.0, 0.97) } else { (0.0, 0.03) };
        let back = slider.path.position_at(before) - slider.path.position_at(at);
        let direction = back.direction().unwrap_or(vec2(1.0, 0.0));
        let beat = ((self.time - object.time) / (300.0 * self.rate)).rem_euclid(1.0) as f32;
        let size = self.radius * (0.36 + 0.06 * (1.0 - ease_out(beat)));
        scene.add(Shape::disc(position, self.radius * 0.89, alpha(blend(colour, [0.0; 3], 0.55), opacity * 0.85)));
        scene.add(Shape::arrow(position, size, self.radius * 0.17, direction, alpha(WHITE, opacity)));
    }

    fn ball(&self, scene: &mut Scene, i: usize, object: &HitObject, colour: [f32; 3]) {
        let center = self.view.at(object.ball_pos(self.time));
        let changes = &self.session.sim.tracking[i];
        let last = changes.partition_point(|c| c.0 <= self.time).checked_sub(1).map(|n| changes[n]);
        let (since, tracking) = last.unwrap_or((object.time, false));
        let t = ease_out(progress(self.time, since, 120.0 * self.rate));
        let shown = if tracking {
            t
        } else if last.is_some() {
            1.0 - t
        } else {
            0.0
        };
        if shown > 0.0 {
            let radius = self.radius * (1.0 + (FOLLOW_SCALE - 1.0) * shown);
            let lost = if tracking { blend(colour, WHITE, 0.35) } else { rgb(MISS) };
            scene.add(Shape::disc(center, radius, alpha(lost, 0.10 * shown)));
            scene.add(Shape::ring(center, radius, (self.radius * 0.07).max(1.5), alpha(lost, 0.75 * shown)));
        }
        scene.add(Shape::glow(center, self.radius * 1.5, 1.8, alpha(colour, 0.5)));
        scene.add(Shape::disc(center, self.radius * 0.84, alpha(WHITE, 0.95)));
        let inner = alpha(blend(colour, WHITE, 0.25), 1.0);
        scene.add(Shape::gradient(center, self.radius * 0.72, inner, alpha(colour, 1.0), 1.5));
    }

    fn spinner(&self, scene: &mut Scene, object: &HitObject) {
        let shown = self.appearance(object) * (1.0 - progress(self.time, object.end_time, SLIDER_FADE * self.rate));
        if shown <= 0.0 {
            return;
        }
        let center = self.view.at(vec2(PLAYFIELD_WIDTH, PLAYFIELD_HEIGHT) * 0.5);
        let radius = PLAYFIELD_HEIGHT * 0.42 * self.view.scale;
        let left = 1.0 - progress(self.time, object.time, object.duration());
        let accent = rgb(GREAT);
        scene.add(Shape::disc(center, radius, [0.0, 0.0, 0.0, 0.30 * shown]));
        scene.add(Shape::ring(center, radius, 3.0, alpha(WHITE, 0.18 * shown)));
        scene.add(Shape::arc(center, radius, 5.0, left, alpha(accent, 0.9 * shown)));
        scene.add(Shape::ring(center, radius * 0.06, 2.0, alpha(WHITE, 0.8 * shown)));
        if self.time >= object.time
            && let Some(cursor) = self.session.replay.cursor_at(self.time)
        {
            let to = self.view.at(cursor);
            scene.add(Shape::line(center, to, 2.0, alpha(accent, 0.0), alpha(accent, 0.6 * shown)));
        }
    }

    /// A small mark on 100s and 50s. Misses have their own drawing.
    fn judgement(&self, scene: &mut Scene, i: usize) {
        let object = &self.session.map.objects[i];
        if let Some((time, outcome @ (Outcome::Ok | Outcome::Meh))) = self.session.fates[i].result
            && self.time >= time
        {
            let t = progress(self.time, time, JUDGEMENT_FADE * self.rate);
            let position = self.view.at(object.end_pos());
            let colour = rgb(outcome_colour(outcome));
            let radius = self.radius * (0.30 + 0.25 * ease_out(t));
            scene.add(Shape::glow(position, radius * 3.0, 2.0, alpha(colour, 0.35 * (1.0 - t))));
            scene.add(Shape::ring(position, radius, self.radius * 0.09, alpha(colour, 1.0 - t)));
        }
    }

    /// Shows a miss as the cursor's distance to the note it was meant for.
    fn miss(&self, scene: &mut Scene) {
        let Some(miss) = self.session.miss_at(self.time) else { return };
        let since = self.time - self.session.moment(miss);
        let t = progress(since, 450.0 * self.rate, 250.0 * self.rate);
        let shown = 1.0 - t;
        let colour = rgb(MISS);
        let note = self.view.at(self.session.map.objects[miss.object].pos);
        let cursor = self.view.at(miss.cursor);
        scene.add(Shape::glow(note, self.radius * 1.7, 1.5, alpha(colour, 0.30 * shown)));
        scene.add(Shape::ring(note, self.radius, 2.0, alpha(colour, 0.85 * shown)));
        if note.distance(cursor) > self.radius
            && let Some(direction) = (cursor - note).direction()
        {
            let edge = note + direction * self.radius;
            scene.add(Shape::line(edge, cursor, 2.0, alpha(colour, 0.35 * shown), alpha(colour, 0.9 * shown)));
        }
        let arm = (self.radius * 0.28).max(7.0);
        scene.add(Shape::cross(cursor, arm, arm * 0.75, [0.0, 0.0, 0.0, 0.55 * shown]));
        scene.add(Shape::cross(cursor, arm, arm * 0.42, alpha(colour, shown)));
    }

    fn cursor(&self, scene: &mut Scene) {
        let replay = &self.session.replay;
        let (Some(last), Some(now)) = (replay.frame_at(self.time), replay.cursor_at(self.time)) else { return };
        let frames = &replay.frames[last.saturating_sub(TRAIL)..=last];
        let unit = (self.view.scale * 1.15).clamp(0.7, 3.0);
        let fade = |n: usize| ((n + 1) as f32 / frames.len() as f32).powf(1.4);
        let colour = |frame: &Frame, a: f32| -> Rgba { alpha(rgb(key_colour(frame.buttons)), a) };

        let current = Frame { time: self.time, pos: now, buttons: frames[frames.len() - 1].buttons };
        let ends = frames[1..].iter().chain(std::iter::once(&current));
        for (n, (a, b)) in frames.iter().zip(ends).enumerate() {
            let (from, to) = (self.view.at(a.pos), self.view.at(b.pos));
            let t = fade(n);
            scene.add(Shape::line(from, to, 2.2 * unit, colour(a, t * 0.7), colour(a, t * 0.8)));
        }
        for (n, frame) in frames.iter().enumerate() {
            let position = self.view.at(frame.pos);
            scene.add(Shape::disc(position, 2.4 * unit, colour(frame, fade(n))));
        }

        let from = frames[0].time;
        let presses = &self.session.sim.presses;
        let first = presses.partition_point(|p| p.time < from);
        for press in presses[first..].iter().take_while(|p| p.time <= self.time) {
            let age = progress(self.time, press.time, (self.time - from).max(1.0));
            let position = self.view.at(press.pos);
            let side = if press.side == rewind_core::sim::Side::Left { LEFT } else { RIGHT };
            let shown = 1.0 - age * 0.8;
            scene.add(Shape::ring(position, 7.0 * unit, 2.0 * unit, alpha(rgb(side), shown)));
            if press.target == PressTarget::Nothing {
                scene.add(Shape::disc(position, 3.0 * unit, alpha(rgb(MISS), shown * 0.8)));
            }
        }

        let position = self.view.at(now);
        let held = rgb(key_colour(current.buttons));
        scene.add(Shape::glow(position, 26.0 * unit, 2.2, alpha(held, 0.75)));
        scene.add(Shape::disc(position, 7.5 * unit, alpha(held, 1.0)));
        scene.add(Shape::disc(position, 5.2 * unit, alpha(WHITE, 1.0)));
    }
}
