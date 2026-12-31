//! Builds the picture of the playfield at a given moment.

use super::digits;
use super::shapes::{Rgba, Scene, Shape, WHITE, alpha, blend, rgb};
use crate::session::Session;
use crate::settings::Notes;
use rewind_core::analysis::{Cause, Detail, Miss};
use rewind_core::math::{PLAYFIELD_HEIGHT, PLAYFIELD_WIDTH, Vec2, vec2};
use rewind_core::playable::{CheckpointKind, HitObject, Slider};
use rewind_core::replay::{Buttons, Frame};
use rewind_core::sim::{FOLLOW_SCALE, Outcome, Side};

pub const LEFT: [u8; 3] = [255, 165, 0];
pub const RIGHT: [u8; 3] = [63, 220, 107];
const NO_KEY: [u8; 3] = [174, 182, 200];
pub const MISS: [u8; 3] = [255, 64, 88];
pub const GREAT: [u8; 3] = [102, 204, 255];
pub const OK: [u8; 3] = [155, 214, 60];
pub const MEH: [u8; 3] = [255, 204, 34];

/// Real milliseconds that circles take to disappear after being hit or missed.
const HIT_FADE: f64 = 180.0;
const MISS_FADE: f64 = 120.0;
const SLIDER_FADE: f64 = 220.0;
const JUDGEMENT_FADE: f64 = 600.0;
/// Frames of cursor movement shown behind it.
const TRAIL: usize = 16;

pub fn outcome_colour(outcome: Outcome) -> [u8; 3] {
    match outcome {
        Outcome::Great | Outcome::TickHit | Outcome::TailHit => GREAT,
        Outcome::Ok => OK,
        Outcome::Meh => MEH,
        _ => MISS,
    }
}

fn trail_colour(buttons: Buttons) -> [u8; 3] {
    match (buttons.left(), buttons.right()) {
        (true, _) => LEFT,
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
    pub notes: Notes,
    /// Leaves out what explains the play, with only a dot for the cursor, which is this visible.
    pub plain_cursor: Option<f32>,
}

pub fn draw(scene: &mut Scene, session: &Session, view: View, time: f64, options: &Options) {
    let painter = Painter {
        session,
        view,
        time,
        rate: session.rules.rate,
        options,
        radius: session.map.radius * view.scale,
        miss: session.miss_at(time).filter(|_| options.plain_cursor.is_none()),
    };
    if options.show_border {
        painter.corners(scene);
    }
    let around = session.around(time, 1500.0 * painter.rate);
    // Later objects go underneath.
    for i in around.clone().rev() {
        painter.object(scene, i);
    }
    for i in around.clone().rev() {
        painter.approach_circle(scene, i);
    }
    if let Some(shown) = options.plain_cursor {
        if let Some(cursor) = session.replay.cursor_at(time) {
            scene.add(Shape::disc(view.at(cursor), 9.6 * view.scale, alpha(WHITE, shown)));
        }
        return;
    }
    for i in around {
        painter.judgement(scene, i);
    }
    // Over everything else, because notes that were just hit often cover it.
    painter.missed_note(scene);
    painter.cursor(scene);
}

struct Painter<'a> {
    session: &'a Session,
    view: View,
    time: f64,
    rate: f64,
    options: &'a Options,
    /// Circle radius in pixels.
    radius: f32,
    miss: Option<&'a Miss>,
}

fn progress(time: f64, from: f64, duration: f64) -> f32 {
    ((time - from) / duration.max(1e-3)).clamp(0.0, 1.0) as f32
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

impl Painter<'_> {
    /// A length of the design, where the playfield is drawn at one and a half times its size.
    fn unit(&self, length: f32) -> f32 {
        length * (self.view.scale / 1.5).clamp(0.6, 3.0)
    }

    fn corners(&self, scene: &mut Scene) {
        let size = vec2(PLAYFIELD_WIDTH, PLAYFIELD_HEIGHT);
        let (arm, width) = (self.unit(18.0), self.unit(2.0));
        let colour = alpha(WHITE, 0.4);
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let corner = self.view.at(vec2(size.x * x, size.y * y));
            let towards = vec2(1.0 - 2.0 * x, 1.0 - 2.0 * y);
            // Two boxes that touch without covering each other, because they are translucent.
            let flat = corner + vec2(towards.x * arm, towards.y * width) * 0.5;
            scene.add(Shape::bar(flat, [arm * 0.5, width * 0.5], colour));
            let upright = corner + vec2(towards.x * width, towards.y * (arm + width)) * 0.5;
            scene.add(Shape::bar(upright, [width * 0.5, (arm - width) * 0.5], colour));
        }
    }

    /// The note of the miss on screen is drawn in red instead of its own colour.
    fn missed_note(&self, scene: &mut Scene) {
        let Some(miss) = self.miss else { return };
        let object = &self.session.map.objects[miss.object];
        let shown = self.session.miss_opacity(miss, self.time);
        // The time to hit it has passed.
        let opacity = if miss.cause == Cause::LateTap { 0.55 * shown } else { shown };
        let center = self.view.at(object.pos);
        let colour = rgb(MISS);
        scene.add(Shape::disc(center, self.radius, alpha(colour, 0.16 * opacity)));
        let width = self.unit(3.0);
        scene.add(Shape::ring(center, self.radius - width * 0.5, width, alpha(colour, opacity)));
        self.number(scene, center, self.radius, object.combo_number, 0.5 * opacity);
    }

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
        self.fade_in(object, self.session.map.fade_in)
    }

    /// Opacity of something that comes with a note and takes this long, unless notes appear at once.
    fn fade_in(&self, object: &HitObject, duration: f64) -> f32 {
        let start = object.time - self.session.map.preempt;
        if self.options.notes.fade_in || object.is_spinner() {
            return progress(self.time, start, duration);
        }
        if self.time >= start { 1.0 } else { 0.0 }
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
        if self.miss.is_some_and(|m| m.object == i) {
            return;
        }
        let map = &self.session.map;
        let hidden = self.hidden_fade(object, object.time - map.preempt * 0.3);
        let (mut opacity, mut scale) = (self.appearance(object) * hidden, 1.0);
        let mut colour = self.colour(i);
        if let Some((judged, hit)) = self.session.fates[i].head
            && self.time >= judged
        {
            let t = progress(self.time, judged, if hit { HIT_FADE } else { MISS_FADE } * self.rate);
            opacity *= 1.0 - t;
            if hit && !self.options.notes.fade_out {
                return;
            }
            if hit {
                scale += 0.2 * ease_out(t);
            } else if self.options.plain_cursor.is_none() {
                colour = blend(colour, rgb(MISS), 0.7);
            }
        }
        if opacity <= 0.0 {
            return;
        }
        let center = self.view.at(object.pos);
        let radius = self.radius * scale;
        scene.add(Shape::note(center, radius, alpha(colour, opacity)));
        self.number(scene, center, radius, object.combo_number, opacity);
    }

    fn number(&self, scene: &mut Scene, center: Vec2, radius: f32, number: usize, opacity: f32) {
        let height = radius * if number < 100 { 0.50 } else { 0.38 };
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
        let opacity = self.fade_in(object, (map.fade_in * 2.0).min(map.preempt)) * 0.9;
        let radius = self.radius * (1.0 + 3.0 * left);
        let width = (self.radius * 0.073).max(1.5);
        let colour = self.colour(i);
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
        let notes = self.options.notes;
        let grown =
            if notes.snake_in { progress(self.time, object.time - map.preempt, map.preempt / 3.0) as f64 } else { 1.0 };
        // Like in osu!lazer, it stays whole while its circle has not been hit.
        let is_followed = self.session.fates[i].head.is_some_and(|(t, hit)| hit && self.time >= t);
        let (from, to) = if notes.snake_out && is_followed && self.time >= object.time {
            slider.path_left(progress(self.time, object.time, object.duration()) as f64)
        } else {
            (0.0, grown)
        };
        let points: Vec<Vec2> = slider.path.slice(from, to).into_iter().map(|p| self.view.at(object.pos + p)).collect();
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
                        self.reverse_arrow(scene, object, slider, checkpoint.span, position, opacity);
                    }
                }
                CheckpointKind::Tail => {}
            }
        }
        if self.time >= object.time && self.time <= object.end_time {
            self.ball(scene, i, object, colour);
        }
    }

    fn reverse_arrow(
        &self,
        scene: &mut Scene,
        object: &HitObject,
        slider: &Slider,
        span: usize,
        position: Vec2,
        opacity: f32,
    ) {
        let (at, before) = if span.is_multiple_of(2) { (1.0, 0.97) } else { (0.0, 0.03) };
        let back = slider.path.position_at(before) - slider.path.position_at(at);
        let direction = back.direction().unwrap_or(vec2(1.0, 0.0));
        let beat = ((self.time - object.time) / (300.0 * self.rate)).rem_euclid(1.0) as f32;
        let size = self.radius * (0.36 + 0.06 * (1.0 - ease_out(beat)));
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
            let lost =
                if tracking || self.options.plain_cursor.is_some() { blend(colour, WHITE, 0.35) } else { rgb(MISS) };
            scene.add(Shape::disc(center, radius, alpha(lost, 0.10 * shown)));
            scene.add(Shape::ring(center, radius, (self.radius * 0.07).max(1.5), alpha(lost, 0.75 * shown)));
        }
        scene.add(Shape::disc(center, self.radius * 0.84, alpha(WHITE, 1.0)));
        scene.add(Shape::disc(center, self.radius * 0.74, alpha(colour, 1.0)));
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
            scene.add(Shape::ring(position, radius, self.radius * 0.09, alpha(colour, 1.0 - t)));
        }
    }

    fn cursor(&self, scene: &mut Scene) {
        let replay = &self.session.replay;
        let (Some(last), Some(now)) = (replay.frame_at(self.time), replay.cursor_at(self.time)) else { return };
        let frames = &replay.frames[last.saturating_sub(TRAIL)..=last];
        // Only the oldest part fades, so that the way to a note can be followed.
        let fade = |n: usize| ((n + 1) as f32 / (frames.len() as f32 * 0.5)).min(1.0);
        let colour = |frame: &Frame, a: f32| -> Rgba { alpha(rgb(trail_colour(frame.buttons)), a) };
        let buttons = frames[frames.len() - 1].buttons;
        let current = Frame { time: self.time, pos: now, buttons };
        let ends = frames[1..].iter().chain(std::iter::once(&current));
        for (n, (a, b)) in frames.iter().zip(ends).enumerate() {
            let (from, to) = (self.view.at(a.pos), self.view.at(b.pos));
            let t = fade(n) * 0.9;
            scene.add(Shape::line(from, to, self.unit(2.5), colour(a, t), colour(a, t)));
        }
        for (n, frame) in frames.iter().enumerate() {
            scene.add(Shape::disc(self.view.at(frame.pos), self.unit(3.5), colour(frame, fade(n))));
        }

        let position = self.view.at(now);
        let (radius, width) = (self.unit(17.0), self.unit(3.0));
        let held = match (buttons.left(), buttons.right()) {
            (true, true) => {
                // One ring for each key, with the last one that was pressed inside.
                let pressed = |side| {
                    let presses = &self.session.sim.presses;
                    let end = presses.partition_point(|p| p.time <= self.time);
                    presses[..end].iter().rposition(|p| p.side == side)
                };
                let (inner, outer) =
                    if pressed(Side::Left) > pressed(Side::Right) { (LEFT, RIGHT) } else { (RIGHT, LEFT) };
                scene.add(Shape::ring(position, radius * 1.57, width, alpha(rgb(outer), 1.0)));
                inner
            }
            _ => trail_colour(buttons),
        };
        let miss = self.miss.map(|m| (m, self.session.miss_opacity(m, self.time)));
        if let Some((Miss { detail: Detail::Held(press), .. }, shown)) = miss {
            let stuck = if self.session.sim.presses[*press].side == Side::Left { LEFT } else { RIGHT };
            scene.add(Shape::disc(position, radius, alpha(rgb(stuck), 0.45 * shown)));
        }
        scene.add(Shape::ring(position, radius, width, alpha(rgb(held), 1.0)));
        if let Some((miss, shown)) = miss.filter(|(m, _)| m.cause.is_aim()) {
            if let (Cause::LateAim, Detail::Time(after)) = (miss.cause, miss.detail) {
                self.way_to_the_note(scene, miss, after * self.rate, shown);
            }
            let cursor = self.view.at(miss.cursor);
            scene.add(Shape::cross(cursor, self.unit(12.0), self.unit(5.0), alpha(rgb(MISS), shown)));
        }
    }

    /// Dots along the rest of the movement, for a cursor that arrived after the tap.
    fn way_to_the_note(&self, scene: &mut Scene, miss: &Miss, after: f64, shown: f32) {
        let from = self.session.moment(miss);
        let position = |t: f64| self.session.replay.cursor_at(t).map(|p| self.view.at(p));
        let Some(mut last) = position(from) else { return };
        let gap = self.unit(8.0);
        // A little further than the edge, so that it is clear that it goes in.
        let until = from + after + 12.0 * self.rate;
        let mut time = from;
        while time < until {
            time += 0.25;
            let Some(next) = position(time) else { return };
            if next.distance(last) >= gap {
                scene.add(Shape::disc(next, self.unit(1.5), alpha(rgb(NO_KEY), shown)));
                last = next;
            }
        }
    }
}
