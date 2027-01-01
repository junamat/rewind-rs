//! Judges a replay against a beatmap.
//!
//! This follows osu!lazer's own logic: `StartTimeOrderedHitPolicy` and `LegacyHitPolicy` for note
//! lock, `SliderInputManager` for slider tracking and `SpinnerSpinHistory` for spinners. osu!stable
//! replays run through the same code with the Classic rules enabled.

use crate::math::{PLAYFIELD_HEIGHT, PLAYFIELD_WIDTH, Vec2, vec2};
use crate::mods::Mods;
use crate::playable::{CheckpointKind, HitObject, HitWindows, Kind, MISS_WINDOW, Playable, Slider, TAIL_LENIENCY};
use crate::replay::{Buttons, Frame, Replay};
use std::collections::HashSet;

/// The follow circle grows to this size while the slider is being tracked.
pub const FOLLOW_SCALE: f32 = 2.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    Great,
    Ok,
    Meh,
    Miss,
    /// Slider ticks and repeats, and slider heads under Classic rules.
    TickHit,
    TickMiss,
    TailHit,
    /// Missing a slider end does not break combo.
    TailMiss,
}

impl Outcome {
    pub fn is_hit(self) -> bool {
        !matches!(self, Outcome::Miss | Outcome::TickMiss | Outcome::TailMiss)
    }

    pub fn breaks_combo(self) -> bool {
        matches!(self, Outcome::Miss | Outcome::TickMiss)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A circle, a spinner, or a whole slider under Classic rules.
    Whole,
    SliderHead,
    Checkpoint(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Judgement {
    pub time: f64,
    pub object: usize,
    pub part: Part,
    pub outcome: Outcome,
    /// Hit error, for circles and slider heads that were clicked.
    pub offset: Option<f64>,
    pub cursor: Vec2,
    /// Index of the press that caused this judgement.
    pub press: Option<usize>,
}

impl Judgement {
    /// Judgements that the player sees as a 300, 100, 50 or miss.
    pub fn is_basic(&self) -> bool {
        matches!(self.outcome, Outcome::Great | Outcome::Ok | Outcome::Meh | Outcome::Miss)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressTarget {
    /// The press judged this object, for better or worse.
    Judged(usize),
    /// The cursor was on this object, but an earlier one still blocked it.
    Blocked(usize),
    /// The cursor was on this object, but far too early to count.
    Ignored(usize),
    Nothing,
}

#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub time: f64,
    pub release: f64,
    pub side: Side,
    pub pos: Vec2,
    pub target: PressTarget,
}

/// Whose rules judge a play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ruleset {
    Lazer,
    Stable,
}

impl Ruleset {
    /// The client that the replay was made in.
    pub fn of(replay: &Replay) -> Ruleset {
        if replay.is_lazer() { Ruleset::Lazer } else { Ruleset::Stable }
    }

    pub fn name(self) -> &'static str {
        match self {
            Ruleset::Lazer => "lazer",
            Ruleset::Stable => "stable",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub windows: HitWindows,
    pub classic_sliders: bool,
    pub classic_note_lock: bool,
    /// Under osu!stable's ScoreV2 a slider cannot score better than its head.
    pub score_v2: bool,
    /// osu!stable checks ticks at a single instant, even while the slider's head is still pending.
    /// osu!lazer waits for the head, and accepts the tail at any point of the last 36 ms.
    pub stable_sliders: bool,
    /// Whether hitting the tail adds combo. In osu!lazer's Classic the slider as a whole does it.
    pub tail_gives_combo: bool,
    pub rate: f64,
}

impl Rules {
    pub fn new(map: &Playable, mods: &Mods, replay: &Replay) -> Rules {
        Rules {
            windows: if replay.is_lazer() && uses_unrounded_windows(&replay.client_version) {
                HitWindows::unrounded(map.difficulty.od as f64)
            } else {
                map.windows
            },
            classic_sliders: mods.classic_sliders(),
            classic_note_lock: mods.classic_note_lock(),
            score_v2: mods.has("SV2"),
            stable_sliders: !replay.is_lazer(),
            tail_gives_combo: !mods.classic_sliders() || !replay.is_lazer(),
            rate: mods.rate(),
        }
    }

    /// The rules that would judge the same input in either client. In the replay's own client they
    /// are the ones it was played with, including the options of osu!lazer's Classic.
    pub fn under(ruleset: Ruleset, map: &Playable, mods: &Mods, replay: &Replay) -> Rules {
        if ruleset == Ruleset::of(replay) {
            return Rules::new(map, mods, replay);
        }
        let stable = ruleset == Ruleset::Stable;
        Rules {
            windows: map.windows,
            classic_sliders: stable,
            classic_note_lock: stable,
            score_v2: stable && mods.has("SV2"),
            stable_sliders: stable,
            tail_gives_combo: true,
            rate: mods.rate(),
        }
    }
}

/// osu!lazer adopted osu!stable's hit window rounding during 2025.
fn uses_unrounded_windows(client_version: &str) -> bool {
    let mut parts = client_version.split(['.', '-']).map(|p| p.parse::<u32>().unwrap_or(0));
    let (year, day) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    year != 0 && (year, day) < ROUNDED_WINDOWS_SINCE
}

const ROUNDED_WINDOWS_SINCE: (u32, u32) = (2025, 700);

#[derive(Clone, Debug, Default)]
pub struct Simulation {
    /// In the order they happened.
    pub judgements: Vec<Judgement>,
    pub presses: Vec<Press>,
    /// For each object, the changes of slider tracking as `(time, tracking)`.
    pub tracking: Vec<Vec<(f64, bool)>>,
    /// Every full turn completed on a spinner, as `(time, object)`.
    pub spins: Vec<(f64, usize)>,
    /// Objects from this one on were never reached because the play ends earlier.
    pub reached: usize,
}

impl Simulation {
    /// Judgements that broke the combo inside of a slider that was not a miss, one for each slider.
    pub fn slider_breaks(&self) -> Vec<usize> {
        let mut settled: HashSet<usize> =
            self.judgements.iter().filter(|j| j.outcome == Outcome::Miss).map(|j| j.object).collect();
        let is_break = |j: &Judgement| j.outcome == Outcome::TickMiss && settled.insert(j.object);
        self.judgements.iter().map(is_break).enumerate().filter(|(_, b)| *b).map(|(i, _)| i).collect()
    }

    /// Forgets what happened after the results that the game counted. osu!lazer keeps recording for a
    /// moment after a play is failed, when nothing can be hit anymore.
    fn stop_after(&mut self, results: usize) {
        let extra = self.judgements.iter().enumerate().filter(|(_, j)| j.is_basic()).nth(results);
        let Some((first, _)) = extra else { return };
        let unreached = self.judgements.drain(first..).filter(|j| j.is_basic()).map(|j| j.object).min();
        self.reached = self.reached.min(unreached.unwrap_or(self.reached));
    }
}

struct State {
    judged: bool,
    head_judged: bool,
    head: Option<Outcome>,
    checkpoints: Vec<Option<bool>>,
    tracking: bool,
    /// Key used on the head. Only that key tracks until every other key has been released.
    head_key: Option<Side>,
    any_key_after: Option<f64>,
    last_buttons: Buttons,
    spin: Spin,
}

impl State {
    fn new(object: &HitObject) -> State {
        State {
            judged: false,
            head_judged: false,
            head: None,
            checkpoints: vec![None; object.slider().map_or(0, |s| s.checkpoints.len())],
            tracking: false,
            head_key: None,
            any_key_after: None,
            last_buttons: Buttons::default(),
            spin: Spin::default(),
        }
    }

    /// Whether the clickable part has been judged: the circle itself, or a slider's head.
    fn circle_judged(&self, object: &HitObject) -> bool {
        if object.slider().is_some() { self.head_judged } else { self.judged }
    }
}

#[derive(Default)]
struct Spin {
    last_angle: Option<f32>,
    accumulated: f32,
    at_last_completion: f32,
    current_max: f32,
    completed: i32,
}

impl Spin {
    fn total(&self) -> f32 {
        360.0 * self.completed as f32 + self.current_max
    }

    fn update(&mut self, cursor: Vec2, active: bool, rate: f64) {
        let v = cursor - vec2(PLAYFIELD_WIDTH / 2.0, PLAYFIELD_HEIGHT / 2.0);
        let angle = -v.x.atan2(v.y).to_degrees();
        let mut delta = self.last_angle.map_or(0.0, |last| angle - last);
        if delta > 180.0 {
            delta -= 360.0;
        } else if delta < -180.0 {
            delta += 360.0;
        }
        self.last_angle = Some(angle);
        if !active || delta == 0.0 {
            return;
        }
        self.accumulated += (delta as f64 * rate) as f32;
        let current = self.accumulated - self.at_last_completion;
        self.current_max = self.current_max.max(current.abs());
        while self.current_max >= 360.0 {
            let direction = (self.accumulated - self.at_last_completion).signum();
            self.completed += 1;
            self.at_last_completion += direction * 360.0;
            self.current_max = (self.accumulated - self.at_last_completion).abs();
        }
    }
}

struct Engine<'a> {
    map: &'a Playable,
    rules: Rules,
    states: Vec<State>,
    /// Everything before this index is finished.
    first: usize,
    /// Everything from this index on has not appeared yet.
    end: usize,
    time: f64,
    cursor: Vec2,
    buttons: Buttons,
    held: [Option<usize>; 2],
    out: Simulation,
}

pub fn simulate(map: &Playable, replay: &Replay, rules: Rules) -> Simulation {
    let mut engine = Engine {
        map,
        rules,
        states: map.objects.iter().map(State::new).collect(),
        first: 0,
        end: 0,
        time: f64::NEG_INFINITY,
        cursor: Vec2::ZERO,
        buttons: Buttons::default(),
        held: [None, None],
        out: Simulation { tracking: vec![Vec::new(); map.objects.len()], ..Default::default() },
    };
    engine.run(&replay.frames);
    let mut out = engine.out;
    let counted: i64 = ["great", "ok", "meh", "miss"].iter().map(|name| replay.count(name)).sum();
    if replay.is_lazer() && counted > 0 {
        out.stop_after(counted as usize);
    }
    out
}

impl Engine<'_> {
    fn run(&mut self, frames: &[Frame]) {
        let Some(&last) = frames.last() else { return };
        let mut previous = frames[0];
        for &frame in frames {
            let span = frame.time - previous.time;
            let mut t = previous.time + 1.0;
            while t < frame.time {
                if self.first == self.end {
                    // Nothing on screen: jump to the moment the next object appears.
                    let next = self.map.objects.get(self.first).map_or(f64::INFINITY, |o| o.time - self.map.preempt);
                    t = t.max(next.floor()).min(frame.time);
                    if t >= frame.time {
                        break;
                    }
                }
                self.cursor = previous.pos.lerp(frame.pos, ((t - previous.time) / span) as f32);
                self.advance(t);
                self.update();
                t += 1.0;
            }
            self.cursor = frame.pos;
            self.advance(frame.time);
            self.apply_buttons(frame.buttons);
            self.update();
            previous = frame;
        }

        // A finished play may stop recording just before the last judgements are made.
        let map_end = self.map.end_time();
        if last.time >= map_end - self.rules.windows.meh {
            let mut t = last.time + 1.0;
            while t <= map_end + self.rules.windows.meh + 2.0 {
                self.advance(t);
                self.update();
                t += 1.0;
            }
        }
        for press in self.held.into_iter().flatten() {
            self.out.presses[press].release = self.time;
        }
        let end = self.time;
        self.out.reached = self
            .map
            .objects
            .iter()
            .zip(&self.states)
            .position(|(o, s)| !s.judged && o.time + self.rules.windows.meh > end)
            .unwrap_or(self.map.objects.len());
    }

    fn advance(&mut self, time: f64) {
        self.time = time;
        let objects = &self.map.objects;
        while self.end < objects.len() && objects[self.end].time - self.map.preempt <= time {
            self.end += 1;
        }
        while self.first < self.end && self.states[self.first].judged {
            self.first += 1;
        }
    }

    fn judge(&mut self, object: usize, part: Part, outcome: Outcome, press: Option<usize>) {
        let offset = (press.is_some() && part_is_clickable(part)).then(|| self.time - self.map.objects[object].time);
        self.out.judgements.push(Judgement {
            time: self.time,
            object,
            part,
            outcome,
            offset,
            cursor: self.cursor,
            press,
        });
    }

    fn apply_buttons(&mut self, buttons: Buttons) {
        let before = std::mem::replace(&mut self.buttons, buttons);
        for (i, side, was, is) in
            [(0, Side::Left, before.left(), buttons.left()), (1, Side::Right, before.right(), buttons.right())]
        {
            if was
                && !is
                && let Some(press) = self.held[i].take()
            {
                self.out.presses[press].release = self.time;
            }
            if is && !was {
                let index = self.out.presses.len();
                self.out.presses.push(Press {
                    time: self.time,
                    release: self.time,
                    side,
                    pos: self.cursor,
                    target: PressTarget::Nothing,
                });
                self.held[i] = Some(index);
                self.out.presses[index].target = self.press(index, side);
            }
        }
    }

    /// Sends a press to the topmost object under the cursor, which is the earliest one.
    fn press(&mut self, press: usize, side: Side) -> PressTarget {
        let map = self.map;
        for i in self.first..self.end {
            let object = &map.objects[i];
            if object.is_spinner() {
                continue;
            }
            let state = &self.states[i];
            // Under classic note lock a slider head keeps swallowing clicks until the slider ends.
            let accepts = !state.circle_judged(object)
                || (self.rules.classic_note_lock && object.slider().is_some() && !state.judged);
            if !accepts || object.pos.distance(self.cursor) > map.radius {
                continue;
            }
            let target = if state.circle_judged(object) { PressTarget::Nothing } else { self.click(i, press) };
            let state = &mut self.states[i];
            state.head_key = state.head_key.or(Some(side));
            return target;
        }
        PressTarget::Nothing
    }

    fn click(&mut self, i: usize, press: usize) -> PressTarget {
        let delta = self.time - self.map.objects[i].time;
        if self.is_locked(i) {
            return PressTarget::Blocked(i);
        }
        if delta.abs() > MISS_WINDOW {
            return PressTarget::Ignored(i);
        }
        let w = self.rules.windows;
        let outcome = match delta.abs() {
            d if d <= w.great => Outcome::Great,
            d if d <= w.ok => Outcome::Ok,
            d if d <= w.meh => Outcome::Meh,
            _ => Outcome::Miss,
        };
        self.judge_circle(i, outcome, Some(press));
        if outcome.is_hit() && self.map.objects[i].slider().is_some() {
            self.after_head_hit(i);
        }
        PressTarget::Judged(i)
    }

    /// Note lock: whether an earlier object still has to be judged before this one can be hit.
    fn is_locked(&self, i: usize) -> bool {
        let objects = &self.map.objects;
        let target = &objects[i];
        if self.rules.classic_note_lock {
            if target.slider().is_none()
                && i > self.first
                && objects[i - 1].stack_height > 0
                && !self.states[i - 1].judged
            {
                return true;
            }
            return (self.first..i).any(|n| !self.states[n].judged && objects[n].end_time + 3.0 < target.time);
        }
        (self.first..i)
            .rev()
            .find(|&n| !objects[n].is_spinner() && objects[n].time < target.time)
            .is_some_and(|n| !self.states[n].circle_judged(&objects[n]) && self.time < objects[n].time)
    }

    /// Judges a circle or a slider head, and misses everything before it unless in Classic.
    fn judge_circle(&mut self, i: usize, outcome: Outcome, press: Option<usize>) {
        let object = &self.map.objects[i];
        // The game processes these misses before the hit that causes them, which matters for combo.
        if !self.rules.classic_note_lock {
            for n in self.first..i {
                let earlier = &self.map.objects[n];
                if earlier.is_spinner() || earlier.time >= object.time || self.states[n].circle_judged(earlier) {
                    continue;
                }
                if earlier.slider().is_some() {
                    self.states[n].head_judged = true;
                    let miss = if self.rules.classic_sliders { Outcome::TickMiss } else { Outcome::Miss };
                    self.judge(n, Part::SliderHead, miss, None);
                } else {
                    self.states[n].judged = true;
                    self.judge(n, Part::Whole, Outcome::Miss, None);
                }
            }
        }

        if object.slider().is_some() {
            let state = &mut self.states[i];
            state.head_judged = true;
            state.head = Some(outcome);
            let outcome = match (self.rules.classic_sliders, outcome.is_hit()) {
                (true, true) => Outcome::TickHit,
                (true, false) => Outcome::TickMiss,
                (false, _) => outcome,
            };
            self.judge(i, Part::SliderHead, outcome, press);
        } else {
            self.states[i].judged = true;
            self.judge(i, Part::Whole, outcome, press);
        }
    }

    /// Per-frame logic that does not depend on new presses.
    fn update(&mut self) {
        for i in self.first..self.end {
            if self.states[i].judged {
                continue;
            }
            let map = self.map;
            let object = &map.objects[i];
            match &object.kind {
                Kind::Circle => {
                    if self.time - object.time > self.rules.windows.meh {
                        self.judge_circle(i, Outcome::Miss, None);
                    }
                }
                Kind::Slider(slider) => self.update_slider(i, object, slider),
                Kind::Spinner(spinner) => {
                    let active = object.time <= self.time && self.time < object.end_time && self.buttons.any();
                    let spin = &mut self.states[i].spin;
                    let before = spin.completed;
                    spin.update(self.cursor, active, self.rules.rate);
                    let after = spin.completed;
                    self.out.spins.extend((before..after).map(|_| (self.time, i)));
                    if self.time >= object.end_time {
                        let progress = if spinner.spins_required == 0 {
                            1.0
                        } else {
                            spin.total() / 360.0 / spinner.spins_required as f32
                        };
                        let outcome = match progress {
                            p if p >= 1.0 => Outcome::Great,
                            p if p > 0.9 => Outcome::Ok,
                            p if p > 0.75 => Outcome::Meh,
                            _ => Outcome::Miss,
                        };
                        self.states[i].judged = true;
                        self.judge(i, Part::Whole, outcome, None);
                    }
                }
            }
        }
    }

    fn update_slider(&mut self, i: usize, object: &HitObject, slider: &Slider) {
        let in_area = self.in_follow_area(object, self.states[i].tracking);
        self.update_tracking(i, in_area);

        let window = self.rules.windows.meh;
        let last_chance = if self.rules.stable_sliders { window.min(object.duration()) } else { window };
        if !self.states[i].head_judged && self.time - object.time > last_chance {
            self.judge_circle(i, Outcome::Miss, None);
        }

        if self.states[i].head_judged || self.rules.stable_sliders {
            for (c, checkpoint) in slider.checkpoints.iter().enumerate() {
                if self.states[i].checkpoints[c].is_some() {
                    continue;
                }
                let is_tail = checkpoint.kind == CheckpointKind::Tail;
                let lead = if is_tail { self.tail_lead(object) } else { 0.0 };
                if self.time < checkpoint.time - lead {
                    // Checkpoints are in time order and the tail waits for all the others.
                    break;
                }
                let must_decide = !is_tail || self.rules.stable_sliders || self.time >= checkpoint.time;
                if self.states[i].tracking {
                    self.judge_checkpoint(i, c, is_tail, true);
                } else if must_decide {
                    self.judge_checkpoint(i, c, is_tail, false);
                }
            }
        }

        let tail_judged = self.states[i].checkpoints.last().is_some_and(Option::is_some);
        if tail_judged && self.states[i].head_judged && self.time >= object.end_time {
            let state = &mut self.states[i];
            state.judged = true;
            if state.tracking {
                state.tracking = false;
                self.out.tracking[i].push((self.time, false));
            }
            if self.rules.classic_sliders {
                let state = &self.states[i];
                let total = state.checkpoints.len() + 1;
                let hit = state.checkpoints.iter().filter(|c| **c == Some(true)).count()
                    + usize::from(state.head.is_some_and(Outcome::is_hit));
                let outcome = match hit {
                    h if h == total => Outcome::Great,
                    0 => Outcome::Miss,
                    h if h * 2 >= total => Outcome::Ok,
                    _ => Outcome::Meh,
                };
                let outcome = match (outcome, state.head) {
                    (Outcome::Great, Some(Outcome::Ok)) if self.rules.score_v2 => Outcome::Ok,
                    (Outcome::Great | Outcome::Ok, Some(Outcome::Meh | Outcome::Miss)) if self.rules.score_v2 => {
                        Outcome::Meh
                    }
                    _ => outcome,
                };
                self.judge(i, Part::Whole, outcome, None);
            }
        }
    }

    /// How long before its end the tail starts being judged.
    fn tail_lead(&self, object: &HitObject) -> f64 {
        if self.rules.stable_sliders { TAIL_LENIENCY.min(object.duration() / 2.0) } else { TAIL_LENIENCY }
    }

    fn judge_checkpoint(&mut self, i: usize, c: usize, is_tail: bool, hit: bool) {
        self.states[i].checkpoints[c] = Some(hit);
        let outcome = match (is_tail, hit) {
            (true, true) => Outcome::TailHit,
            (true, false) => Outcome::TailMiss,
            (false, true) => Outcome::TickHit,
            (false, false) => Outcome::TickMiss,
        };
        self.judge(i, Part::Checkpoint(c), outcome, None);
    }

    fn follow_radius(&self, expanded: bool) -> f32 {
        if expanded { self.map.radius * FOLLOW_SCALE } else { self.map.radius }
    }

    fn in_follow_area(&self, object: &HitObject, expanded: bool) -> bool {
        let r = self.follow_radius(expanded);
        (self.cursor - object.ball_pos(self.time)).length_sq() <= r * r
    }

    /// When the head is hit late, decides the checkpoints the ball has already gone past.
    fn after_head_hit(&mut self, i: usize) {
        let map = self.map;
        let object = &map.objects[i];
        let Some(slider) = object.slider() else { return };
        if !self.in_follow_area(object, true) {
            return;
        }
        let r = self.follow_radius(true);
        let passed = slider.checkpoints.iter().take_while(|c| c.time <= self.time).count();
        let all_in_range = slider.checkpoints[..passed]
            .iter()
            .zip(&self.states[i].checkpoints)
            .filter(|(_, judged)| judged.is_none())
            .all(|(c, _)| {
                let progress = (c.time - object.time) / object.duration();
                (object.pos + slider.ball_offset(progress) - self.cursor).length_sq() <= r * r
            });
        for c in 0..passed {
            if self.states[i].checkpoints[c].is_none() {
                let is_tail = slider.checkpoints[c].kind == CheckpointKind::Tail;
                self.judge_checkpoint(i, c, is_tail, all_in_range);
            }
        }
        let in_area = all_in_range || self.in_follow_area(object, false);
        self.update_tracking(i, in_area);
    }

    fn update_tracking(&mut self, i: usize, in_area: bool) {
        let state = &mut self.states[i];
        match state.head_key {
            None => state.any_key_after = None,
            Some(key) if state.any_key_after.is_none() => {
                let other_held = match key {
                    Side::Left => state.last_buttons.right(),
                    Side::Right => state.last_buttons.left(),
                };
                if !other_held {
                    state.any_key_after = Some(self.time);
                }
            }
            Some(_) => {}
        }
        state.last_buttons = self.buttons;
        let valid_key = match state.head_key {
            Some(key) if state.any_key_after.is_none_or(|t| self.time <= t) => match key {
                Side::Left => self.buttons.left(),
                Side::Right => self.buttons.right(),
            },
            _ => self.buttons.any(),
        };
        let tracking = in_area && valid_key;
        if tracking != state.tracking {
            state.tracking = tracking;
            self.out.tracking[i].push((self.time, tracking));
        }
    }
}

fn part_is_clickable(part: Part) -> bool {
    matches!(part, Part::Whole | Part::SliderHead)
}
