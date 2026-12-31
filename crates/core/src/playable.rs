//! A beatmap with mods applied: final positions, stacking, timings and slider checkpoints.

use crate::beatmap::{Beatmap, Difficulty, RawKind};
use crate::math::{PLAYFIELD_HEIGHT, PLAYFIELD_WIDTH, Vec2, difficulty_range, vec2};
use crate::mods::Mods;
use crate::path::{ControlPoint, SliderPath};

const OBJECT_RADIUS: f32 = 64.0;
const STACK_DISTANCE: f32 = 3.0;
/// The tail can be judged this many milliseconds before the slider really ends.
pub const TAIL_LENIENCY: f64 = 36.0;
/// Clicking this early on a circle counts as a miss; earlier than that is ignored.
pub const MISS_WINDOW: f64 = 400.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitWindows {
    pub great: f64,
    pub ok: f64,
    pub meh: f64,
}

impl HitWindows {
    pub fn new(od: f64) -> Self {
        let window = |a, b, c| difficulty_range(od, a, b, c).floor() - 0.5;
        HitWindows { great: window(80.0, 50.0, 20.0), ok: window(140.0, 100.0, 60.0), meh: window(200.0, 150.0, 100.0) }
    }

    /// Windows used by osu!lazer before it matched osu!stable's rounding.
    pub fn unrounded(od: f64) -> Self {
        HitWindows {
            great: difficulty_range(od, 80.0, 50.0, 20.0),
            ok: difficulty_range(od, 140.0, 100.0, 60.0),
            meh: difficulty_range(od, 200.0, 150.0, 100.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointKind {
    Tick,
    Repeat,
    Tail,
}

#[derive(Clone, Copy, Debug)]
pub struct Checkpoint {
    pub kind: CheckpointKind,
    pub time: f64,
    /// Position relative to the slider.
    pub offset: Vec2,
    pub span: usize,
}

#[derive(Clone, Debug)]
pub struct Slider {
    pub path: SliderPath,
    pub spans: usize,
    pub span_duration: f64,
    /// Ticks, repeats and the tail, in time order. The head is the object itself.
    pub checkpoints: Vec<Checkpoint>,
}

impl Slider {
    /// Ball position relative to the slider for an overall progress between 0 and 1.
    pub fn ball_offset(&self, progress: f64) -> Vec2 {
        self.path.position_at(self.path_progress(progress))
    }

    /// Converts overall progress into progress along the path, accounting for repeats.
    pub fn path_progress(&self, progress: f64) -> f64 {
        let p = progress.clamp(0.0, 1.0) * self.spans as f64;
        let within = if progress >= 1.0 { 1.0 } else { p.fract() };
        let span = if progress >= 1.0 { self.spans - 1 } else { p as usize };
        if span % 2 == 1 { 1.0 - within } else { within }
    }

    /// Both ends of the part of the path that the ball still has to go through. Until the last span it is
    /// all of it.
    pub fn path_left(&self, progress: f64) -> (f64, f64) {
        let last = self.spans.saturating_sub(1);
        if progress.clamp(0.0, 1.0) * (self.spans as f64) < last as f64 {
            return (0.0, 1.0);
        }
        let ball = self.path_progress(progress);
        if last % 2 == 1 { (0.0, ball) } else { (ball, 1.0) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spinner {
    pub spins_required: i32,
    pub max_bonus_spins: i32,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Circle,
    Slider(Slider),
    Spinner(Spinner),
}

#[derive(Clone, Debug)]
pub struct HitObject {
    pub time: f64,
    pub end_time: f64,
    /// Stacked position.
    pub pos: Vec2,
    pub stack_height: i32,
    /// Index of the combo, used to pick a colour.
    pub combo_index: usize,
    /// Number shown on the circle, starting at 1.
    pub combo_number: usize,
    pub last_in_combo: bool,
    pub kind: Kind,
}

impl HitObject {
    pub fn duration(&self) -> f64 {
        self.end_time - self.time
    }

    pub fn end_pos(&self) -> Vec2 {
        match &self.kind {
            Kind::Slider(s) => self.pos + s.ball_offset(1.0),
            _ => self.pos,
        }
    }

    pub fn slider(&self) -> Option<&Slider> {
        match &self.kind {
            Kind::Slider(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_spinner(&self) -> bool {
        matches!(self.kind, Kind::Spinner(_))
    }

    /// Centre of the follow circle at `time`.
    pub fn ball_pos(&self, time: f64) -> Vec2 {
        match &self.kind {
            Kind::Slider(s) => self.pos + s.ball_offset((time - self.time) / self.duration()),
            _ => self.pos,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Playable {
    pub difficulty: Difficulty,
    pub windows: HitWindows,
    pub preempt: f64,
    pub fade_in: f64,
    pub radius: f32,
    pub objects: Vec<HitObject>,
}

impl Playable {
    pub fn new(map: &Beatmap, mods: &Mods) -> Playable {
        let difficulty = mods.apply(map.difficulty);
        let preempt = difficulty_range(difficulty.ar as f64, 1800.0, 1200.0, 450.0).trunc();
        let scale = object_scale(difficulty.cs);
        let (flip_x, flip_y) = mods.flips();
        let mirror = |p: Vec2| vec2(if flip_x { -p.x } else { p.x }, if flip_y { -p.y } else { p.y });
        let place = |p: Vec2| {
            vec2(if flip_x { PLAYFIELD_WIDTH - p.x } else { p.x }, if flip_y { PLAYFIELD_HEIGHT - p.y } else { p.y })
        };

        let mut objects: Vec<HitObject> = Vec::with_capacity(map.objects.len());
        for raw in &map.objects {
            let (end_time, kind) = match &raw.kind {
                RawKind::Circle => (raw.time, Kind::Circle),
                RawKind::Spinner { end_time } => {
                    let seconds = (end_time - raw.time) / 1000.0;
                    let od = difficulty.od as f64;
                    let spins = |rpm: f64| (rpm / 60.0 * seconds + 0.0001) as i32;
                    let required = spins(difficulty_range(od, 90.0, 150.0, 225.0));
                    let complete = spins(difficulty_range(od, 250.0, 380.0, 430.0));
                    let spinner =
                        Spinner { spins_required: required, max_bonus_spins: (complete - required - 2).max(0) };
                    (*end_time, Kind::Spinner(spinner))
                }
                RawKind::Slider { control, length, repeats } => {
                    let control: Vec<ControlPoint> =
                        control.iter().map(|c| ControlPoint { pos: mirror(c.pos), kind: c.kind }).collect();
                    let path = SliderPath::new(&control, *length);
                    let (end, slider) = build_slider(map, raw.time, path, repeats + 1);
                    (end, Kind::Slider(slider))
                }
            };

            let previous = objects.last_mut();
            let starts_combo = !matches!(raw.kind, RawKind::Spinner { .. })
                && (raw.new_combo || previous.as_ref().is_none_or(|p| p.is_spinner()));
            let (mut combo_index, mut combo_number) =
                previous.as_ref().map_or((0, 1), |p| (p.combo_index, p.combo_number + 1));
            if starts_combo {
                combo_index += raw.combo_offset + 1;
                combo_number = 1;
                if let Some(p) = previous {
                    p.last_in_combo = true;
                }
            }
            objects.push(HitObject {
                time: raw.time,
                end_time,
                pos: if matches!(raw.kind, RawKind::Spinner { .. }) { raw.pos } else { place(raw.pos) },
                stack_height: 0,
                combo_index,
                combo_number,
                last_in_combo: false,
                kind,
            });
        }
        if let Some(last) = objects.last_mut() {
            last.last_in_combo = true;
        }

        let threshold = preempt as f32 * map.stack_leniency;
        if map.version >= 6 {
            stack(&mut objects, threshold);
        } else {
            stack_old(&mut objects, threshold);
        }
        for o in &mut objects {
            if !o.is_spinner() {
                let offset = o.stack_height as f32 * scale * -6.4;
                o.pos += vec2(offset, offset);
            }
        }

        Playable {
            windows: HitWindows::new(difficulty.od as f64),
            difficulty,
            preempt,
            fade_in: 400.0 * (preempt / 450.0).min(1.0),
            radius: OBJECT_RADIUS * scale,
            objects,
        }
    }

    pub fn end_time(&self) -> f64 {
        self.objects.iter().map(|o| o.end_time).fold(0.0, f64::max)
    }
}

/// Includes the tiny enlargement osu! keeps so that old replays still play back correctly.
fn object_scale(cs: f32) -> f32 {
    let range = (cs as f64 - 5.0) / 5.0;
    (1.0f32 as f64 - 0.7f32 as f64 * range) as f32 / 2.0 * 1.00041
}

fn build_slider(map: &Beatmap, start: f64, path: SliderPath, spans: usize) -> (f64, Slider) {
    let beat_length = map.beat_length_at(start);
    let (multiplier, generate_ticks) = map.velocity_at(start);
    let as_beat_length = -100.0 / multiplier;
    let bpm_multiplier = ((-as_beat_length) as f32).clamp(10.0, 1000.0) as f64 / 100.0;
    let velocity = 100.0 * map.difficulty.slider_multiplier / (beat_length * bpm_multiplier);
    let tick_distance =
        if generate_ticks { velocity * beat_length / map.difficulty.slider_tick_rate } else { f64::INFINITY };

    let distance = path.distance();
    let end = start + spans as f64 * distance / velocity;
    let duration = end - start;
    let span_duration = duration / spans as f64;

    let length = distance.min(100_000.0);
    let tick_distance = tick_distance.clamp(0.0, length);
    let min_from_end = velocity * 10.0;
    let mut checkpoints = Vec::new();
    for span in 0..spans {
        let span_start = start + span as f64 * span_duration;
        let reversed = span % 2 == 1;
        if tick_distance > 0.0 {
            let first = checkpoints.len();
            let mut d = tick_distance;
            while d <= length && d < length - min_from_end {
                let progress = d / length;
                let time_progress = if reversed { 1.0 - progress } else { progress };
                checkpoints.push(Checkpoint {
                    kind: CheckpointKind::Tick,
                    time: span_start + time_progress * span_duration,
                    offset: path.position_at(progress),
                    span,
                });
                d += tick_distance;
            }
            if reversed {
                checkpoints[first..].reverse();
            }
        }
        if span + 1 < spans {
            checkpoints.push(Checkpoint {
                kind: CheckpointKind::Repeat,
                time: start + (span + 1) as f64 * span_duration,
                offset: path.position_at(((span + 1) % 2) as f64),
                span,
            });
        }
    }
    checkpoints.push(Checkpoint {
        kind: CheckpointKind::Tail,
        time: start + spans as f64 * span_duration,
        offset: path.position_at((spans % 2) as f64),
        span: spans - 1,
    });
    (end, Slider { path, spans, span_duration, checkpoints })
}

fn stack(objects: &mut [HitObject], threshold: f32) {
    // Positions are not stacked yet at this point, so end positions can be computed once.
    let ends: Vec<Vec2> = objects.iter().map(HitObject::end_pos).collect();
    for i in (1..objects.len()).rev() {
        let mut current = i;
        if objects[i].stack_height != 0 || objects[i].is_spinner() {
            continue;
        }
        if matches!(objects[i].kind, Kind::Circle) {
            for n in (0..i).rev() {
                if objects[n].is_spinner() {
                    continue;
                }
                if (objects[current].time as i32 - objects[n].end_time as i32) as f32 > threshold {
                    break;
                }
                if objects[n].slider().is_some() && ends[n].distance(objects[current].pos) < STACK_DISTANCE {
                    let offset = objects[current].stack_height - objects[n].stack_height + 1;
                    for o in &mut objects[n + 1..=i] {
                        if ends[n].distance(o.pos) < STACK_DISTANCE {
                            o.stack_height -= offset;
                        }
                    }
                    break;
                }
                if objects[n].pos.distance(objects[current].pos) < STACK_DISTANCE {
                    objects[n].stack_height = objects[current].stack_height + 1;
                    current = n;
                }
            }
        } else {
            for n in (0..i).rev() {
                if objects[n].is_spinner() {
                    continue;
                }
                if objects[current].time - objects[n].time > threshold as f64 {
                    break;
                }
                if ends[n].distance(objects[current].pos) < STACK_DISTANCE {
                    objects[n].stack_height = objects[current].stack_height + 1;
                    current = n;
                }
            }
        }
    }
}

/// Stacking used by maps older than version 6.
fn stack_old(objects: &mut [HitObject], threshold: f32) {
    for i in 0..objects.len() {
        if objects[i].stack_height != 0 && objects[i].slider().is_none() {
            continue;
        }
        let mut start = objects[i].end_time;
        let mut slider_stack = 0;
        let path_end = match &objects[i].kind {
            Kind::Slider(s) => objects[i].pos + s.path.position_at(1.0),
            _ => objects[i].pos,
        };
        for j in i + 1..objects.len() {
            if objects[j].time - threshold as f64 > start {
                break;
            }
            if objects[j].pos.distance(objects[i].pos) < STACK_DISTANCE {
                objects[i].stack_height += 1;
                start = objects[j].time;
            } else if objects[j].pos.distance(path_end) < STACK_DISTANCE {
                slider_stack += 1;
                objects[j].stack_height -= slider_stack;
                start = objects[j].time;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(objects: &str) -> Beatmap {
        let text = format!(
            "osu file format v14\n[General]\nStackLeniency:0.7\n[Difficulty]\nCircleSize:4\nOverallDifficulty:10\nApproachRate:10\nSliderMultiplier:1\nSliderTickRate:2\n[TimingPoints]\n0,500,4,2,1,60,1,0\n[HitObjects]\n{objects}"
        );
        Beatmap::parse(text.as_bytes()).unwrap()
    }

    #[test]
    fn hit_windows_match_the_game() {
        let w = HitWindows::new(10.0);
        assert_eq!((w.great, w.ok, w.meh), (19.5, 59.5, 99.5));
    }

    #[test]
    fn stacked_circles_move_up_and_left() {
        let p = Playable::new(&map("100,100,1000,1,0\n100,100,1100,1,0\n100,100,1200,1,0\n"), &Mods::default());
        let heights: Vec<_> = p.objects.iter().map(|o| o.stack_height).collect();
        assert_eq!(heights, [2, 1, 0]);
        assert!(p.objects[0].pos.x < p.objects[1].pos.x);
    }

    #[test]
    fn sliders_shrink_behind_the_ball_in_the_last_span() {
        let p = Playable::new(&map("0,0,1000,2,0,L|100:0,1,100\n0,0,3000,2,0,L|100:0,2,100\n"), &Mods::default());
        let left = |object: usize, progress| p.objects[object].slider().unwrap().path_left(progress);
        assert_eq!([0.0, 0.25, 1.0].map(|t| left(0, t)), [(0.0, 1.0), (0.25, 1.0), (1.0, 1.0)]);
        // The second span goes back to the start.
        assert_eq!([0.25, 0.5, 0.75, 1.0].map(|t| left(1, t)), [(0.0, 1.0), (0.0, 1.0), (0.0, 0.5), (0.0, 0.0)]);
    }

    #[test]
    fn slider_checkpoints_are_in_time_order() {
        // 200px at 100px per beat, with a tick every half beat, going back once.
        let p = Playable::new(&map("0,0,1000,2,0,L|200:0,2,200\n"), &Mods::default());
        let slider = p.objects[0].slider().unwrap();
        let got: Vec<_> = slider.checkpoints.iter().map(|c| (c.kind, c.time)).collect();
        use CheckpointKind::*;
        assert_eq!(
            got,
            [
                (Tick, 1250.0),
                (Tick, 1500.0),
                (Tick, 1750.0),
                (Repeat, 2000.0),
                (Tick, 2250.0),
                (Tick, 2500.0),
                (Tick, 2750.0),
                (Tail, 3000.0)
            ]
        );
        assert_eq!(p.objects[0].ball_pos(2500.0).x.round(), 100.0);
    }

    #[test]
    fn hard_rock_flips_vertically() {
        let mods = Mods::from_legacy(1 << 4);
        let p = Playable::new(&map("100,100,1000,1,0\n"), &mods);
        assert_eq!(p.objects[0].pos, vec2(100.0, 284.0));
        assert!((p.difficulty.cs - 5.2).abs() < 1e-4);
    }
}
