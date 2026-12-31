//! Points of a play under each of osu!'s scoring systems.
//!
//! - V1 is osu!stable's normal score, without an upper limit.
//! - V2 is osu!stable's ScoreV2, used in tournaments.
//! - V3 is osu!lazer's standardised score.
//!
//! A total cannot be turned into another system's total, because it does not say when the combo was
//! lost. The replay does, so the conversion scores the same hits again under the other formulas.
//! Hits keep the judgement they got in the original play; only their value changes.

use crate::beatmap::{Beatmap, Difficulty};
use crate::math::{PLAYFIELD_HEIGHT, PLAYFIELD_WIDTH, vec2};
use crate::mods::{Mod, Mods};
use crate::playable::{CheckpointKind, HitObject, Kind, Playable, Spinner};
use crate::replay::Replay;
use crate::sim::{Judgement, Outcome, Part, Rules, Simulation};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scoring {
    V1,
    V2,
    V3,
}

/// osu!lazer changed how much each mod is worth in V3 at the end of 2026.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Balance {
    Original,
    #[default]
    Current,
}

impl Balance {
    /// The one in effect when a replay with this format version was saved.
    pub fn at_version(replay_version: i32) -> Balance {
        if replay_version < 30_000_017 { Balance::Original } else { Balance::Current }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Points {
    pub v1: u64,
    pub v2: u64,
    pub v3: u64,
}

impl Points {
    pub fn get(&self, scoring: Scoring) -> u64 {
        match scoring {
            Scoring::V1 => self.v1,
            Scoring::V2 => self.v2,
            Scoring::V3 => self.v3,
        }
    }
}

/// Points after each event of a simulation.
#[derive(Clone, Debug, Default)]
pub struct ScoreTimeline {
    times: Vec<f64>,
    points: Vec<Points>,
}

impl ScoreTimeline {
    pub fn new(
        beatmap: &Beatmap,
        map: &Playable,
        replay: &Replay,
        sim: &Simulation,
        rules: &Rules,
        mods: &Mods,
        balance: Balance,
    ) -> ScoreTimeline {
        let mut scorer = Scorer::new(beatmap, map, rules, mods, balance);
        let mut timeline = ScoreTimeline::default();
        let mut spins: Vec<(f64, usize, Turn)> = sim.spins.iter().map(|&(t, object)| (t, object, Turn::Full)).collect();
        for (i, object) in map.objects.iter().enumerate().filter(|(_, o)| o.is_spinner()) {
            let half_turns = stable_half_turns(replay, object, rules.rate);
            spins.extend(half_turns.into_iter().map(|t| (t, i, Turn::StableHalf)));
        }
        spins.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut spins = spins.into_iter().peekable();
        for j in &sim.judgements {
            while let Some((time, object, turn)) = spins.next_if(|s| s.0 <= j.time) {
                scorer.spin(object, turn);
                timeline.push(time, scorer.points());
            }
            scorer.judge(j);
            timeline.push(j.time, scorer.points());
        }
        for (time, object, turn) in spins {
            scorer.spin(object, turn);
            timeline.push(time, scorer.points());
        }
        timeline
    }

    fn push(&mut self, time: f64, points: Points) {
        self.times.push(time);
        self.points.push(points);
    }

    pub fn at(&self, time: f64) -> Points {
        self.times.partition_point(|&t| t <= time).checked_sub(1).map_or_else(Points::default, |i| self.points[i])
    }

    pub fn last(&self) -> Points {
        self.points.last().copied().unwrap_or_default()
    }
}

/// What has happened so far to a slider, to judge it as a whole the way osu!stable does.
#[derive(Clone, Copy, Default)]
struct SliderHits {
    head: Option<Outcome>,
    hit: usize,
    judged: usize,
    /// Combo lost by missing the head after everything else was judged. The slider as a whole is
    /// still scored with it.
    lost_combo: Option<u32>,
}

struct Scorer<'a> {
    map: &'a Playable,
    rules: &'a Rules,
    sliders: Vec<SliderHits>,
    /// Full turns and osu!stable's half turns of each spinner.
    turns: Vec<(u32, u32)>,
    v1: V1,
    v2: V2,
    v3: V3,
}

impl<'a> Scorer<'a> {
    fn new(beatmap: &Beatmap, map: &'a Playable, rules: &'a Rules, mods: &Mods, balance: Balance) -> Self {
        let mut scorer = Scorer {
            map,
            rules,
            sliders: vec![SliderHits::default(); map.objects.len()],
            turns: vec![(0, 0); map.objects.len()],
            v1: V1 {
                multiplier: difficulty_multiplier(beatmap) as f64 * legacy_multiplier(mods, false),
                ..Default::default()
            },
            v2: V2 { multiplier: legacy_multiplier(mods, true), ..Default::default() },
            v3: V3 { multiplier: standardised_multiplier(mods, &beatmap.difficulty, balance), ..Default::default() },
        };
        scorer.set_maximums();
        scorer
    }

    /// Plays the whole beatmap perfectly to learn what V2 and V3 are relative to.
    fn set_maximums(&mut self) {
        let (mut v2, mut v3) = (V2::default(), V3::default());
        let classic = self.rules.classic_sliders;
        for object in &self.map.objects {
            if let Some(slider) = object.slider() {
                v2.part(30, true);
                v3.add(if classic { 30 } else { 300 }, 1.0, Combo::Affected);
                for c in &slider.checkpoints {
                    let tail = c.kind == CheckpointKind::Tail;
                    v2.part(if c.kind == CheckpointKind::Tick { 10 } else { 30 }, true);
                    match (tail, classic) {
                        (true, true) => v3.add(10, 1.0, Combo::Unaffected),
                        (true, false) => v3.add(150, 1.0, Combo::Affected),
                        (false, _) => v3.add(30, 1.0, Combo::Affected),
                    }
                }
                v2.object(300, false);
                if classic {
                    v3.add(300, 1.0, Combo::Affected);
                }
            } else {
                v2.object(300, true);
                v3.add(300, 1.0, Combo::Affected);
            }
        }
        self.v2.max_combo_portion = v2.combo_portion;
        self.v2.objects = v2.judged;
        self.v3.max_combo_portion = v3.combo_portion;
        self.v3.judgements = v3.judged;
    }

    fn points(&self) -> Points {
        Points { v1: self.v1.score, v2: self.v2.total(), v3: self.v3.total() }
    }

    fn judge(&mut self, j: &Judgement) {
        self.judge_v3(j);
        let object = &self.map.objects[j.object];
        let Some(slider) = object.slider() else {
            let value = base_value(j.outcome);
            self.v1.object(value, true);
            self.v2.object(value, true);
            return;
        };

        let hit = j.outcome.is_hit();
        match j.part {
            Part::SliderHead => {
                self.sliders[j.object].head = Some(self.head_outcome(j));
                if !hit && self.sliders[j.object].judged == slider.checkpoints.len() {
                    self.sliders[j.object].lost_combo = Some(self.v1.combo);
                }
                self.legacy_part(30, hit, true);
            }
            Part::Checkpoint(c) => {
                let kind = slider.checkpoints[c].kind;
                let value = if kind == CheckpointKind::Tick { 10 } else { 30 };
                self.legacy_part(value, hit, kind != CheckpointKind::Tail);
            }
            Part::Whole => {}
        }
        let hits = &mut self.sliders[j.object];
        if j.part != Part::Whole {
            hits.judged += 1;
            hits.hit += usize::from(hit);
        }
        // osu!lazer does not judge the slider as a whole, so its last part stands in for it.
        let last = match j.part {
            Part::Whole => true,
            Part::Checkpoint(c) => !self.rules.classic_sliders && slider.checkpoints[c].kind == CheckpointKind::Tail,
            Part::SliderHead => false,
        };
        if last {
            let whole = whole_slider(hits.hit, slider.checkpoints.len() + 1);
            // ScoreV2 does not let a slider score better than its head. A missed head allows a 50.
            let head = hits.head.map_or(0, base_value);
            let value = base_value(whole);
            let capped = value.min(head.max(50));
            let combo = self.v1.combo;
            self.v1.combo = hits.lost_combo.unwrap_or(combo);
            self.v2.combo = self.v1.combo;
            self.v1.object(value, false);
            self.v2.object(capped, false);
            if hits.lost_combo.is_some() {
                self.v1.combo = combo;
                self.v2.combo = combo;
            }
        }
    }

    /// Slider parts in V1 and V2, where missing the tail keeps the combo.
    fn legacy_part(&mut self, value: u32, hit: bool, breaks_combo: bool) {
        if hit {
            self.v1.part(value);
            self.v2.part(value, true);
        } else if breaks_combo {
            self.v1.combo = 0;
            self.v2.combo = 0;
        }
    }

    /// Classic slider heads are only hit or missed, but the click says what they would have been.
    fn head_outcome(&self, j: &Judgement) -> Outcome {
        let (Outcome::TickHit, Some(offset)) = (j.outcome, j.offset) else {
            return if j.outcome == Outcome::TickMiss { Outcome::Miss } else { j.outcome };
        };
        let w = self.rules.windows;
        match offset.abs() {
            d if d <= w.great => Outcome::Great,
            d if d <= w.ok => Outcome::Ok,
            _ => Outcome::Meh,
        }
    }

    fn judge_v3(&mut self, j: &Judgement) {
        let mut outcome = j.outcome;
        if let (Part::Whole, Some(slider)) = (j.part, self.map.objects[j.object].slider()) {
            // Undoes the ScoreV2 cap, which V3 does not have.
            outcome = whole_slider(self.sliders[j.object].hit, slider.checkpoints.len() + 1);
        }
        let combo = if outcome.is_hit() { Combo::Affected } else { Combo::Broken };
        match outcome {
            Outcome::Great | Outcome::Ok | Outcome::Meh | Outcome::Miss => {
                self.v3.add(300, base_value(outcome) as f64 / 300.0, combo);
            }
            Outcome::TickHit | Outcome::TickMiss => self.v3.add(30, f64::from(outcome.is_hit()), combo),
            Outcome::TailHit | Outcome::TailMiss => {
                let hit = f64::from(outcome.is_hit());
                if self.rules.classic_sliders {
                    self.v3.add(10, hit, Combo::Unaffected);
                } else if outcome.is_hit() {
                    self.v3.add(150, hit, Combo::Affected);
                } else {
                    self.v3.add(150, hit, Combo::Ignored);
                }
            }
        }
    }

    fn spin(&mut self, object: usize, turn: Turn) {
        let Kind::Spinner(spinner) = &self.map.objects[object].kind else { return };
        let (full, half) = &mut self.turns[object];
        match turn {
            Turn::Full => {
                *full += 1;
                self.v3.bonus += standardised_spin_bonus(spinner, *full);
            }
            Turn::StableHalf => {
                *half += 1;
                let bonus = legacy_spin_bonus(self.map, object, *half);
                self.v1.score += bonus as u64;
                // ScoreV2 gives less than half for the turns past the requirement.
                self.v2.bonus += if bonus > 100 { 500 } else { bonus };
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Turn {
    Full,
    StableHalf,
}

/// When each half turn of a spinner is completed in osu!stable, where the disc has inertia and a
/// maximum speed instead of following the cursor.
fn stable_half_turns(replay: &Replay, object: &HitObject, rate: f64) -> Vec<f64> {
    const MAX_VELOCITY: f64 = 0.05;
    let max_acceleration = 0.00008 + ((5000.0 - object.duration()) / 1000.0 / 2000.0).max(0.0);
    let centre = vec2(PLAYFIELD_WIDTH / 2.0, PLAYFIELD_HEIGHT / 2.0);

    let mut times = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    let (mut target, mut velocity, mut half_turns) = (0.0f64, 0.0f64, 0.0f64);
    let mut still_frames = 0;
    let first = replay.frames.partition_point(|f| f.time < object.time);
    for frame in replay.frames[first..].iter().take_while(|f| f.time <= object.end_time) {
        let v = frame.pos - centre;
        let angle = (v.y as f64).atan2(v.x as f64);
        let (last_time, last_angle) = last.unwrap_or((object.time, angle));
        last = Some((frame.time, angle));
        let elapsed = frame.time - last_time;
        let mut delta = angle - last_angle;
        if delta < -PI {
            delta += 2.0 * PI;
        } else if delta > PI {
            delta -= 2.0 * PI;
        }

        if delta == 0.0 {
            // A single repeated position is taken as a missing frame rather than as stopping.
            target = if still_frames < 1 { target / 3.0 } else { 0.0 };
            still_frames += 1;
        } else {
            still_frames = 0;
            let delta = if frame.buttons.any() { delta } else { 0.0 };
            target = delta / (elapsed / rate).max(1.0);
        }
        let change = max_acceleration * elapsed / rate;
        velocity = (velocity + (target - velocity).clamp(-change, change)).clamp(-MAX_VELOCITY, MAX_VELOCITY);

        let before = half_turns as u32;
        half_turns += (velocity * elapsed / PI).abs();
        // Only one half turn can count per frame.
        if half_turns as u32 != before {
            times.push(frame.time);
        }
    }
    times
}

fn base_value(outcome: Outcome) -> u32 {
    match outcome {
        Outcome::Great => 300,
        Outcome::Ok => 100,
        Outcome::Meh => 50,
        _ => 0,
    }
}

/// osu!stable judges sliders by the share of parts that were hit.
fn whole_slider(hit: usize, total: usize) -> Outcome {
    match hit {
        h if h == total => Outcome::Great,
        0 => Outcome::Miss,
        h if h * 2 >= total => Outcome::Ok,
        _ => Outcome::Meh,
    }
}

/// Points osu!stable gives for the nth half turn of a spinner.
fn legacy_spin_bonus(map: &Playable, object: usize, count: u32) -> u32 {
    let od = map.difficulty.od as f64;
    let per_second = crate::math::difficulty_range(od, 3.0, 5.0, 7.5);
    let required = (map.objects[object].duration() / 1000.0 * per_second) as u32 + 3;
    if count > required && (count - required).is_multiple_of(2) {
        1100
    } else if count > 1 && count.is_multiple_of(2) {
        100
    } else {
        0
    }
}

/// Points osu!lazer gives for the nth full turn of a spinner.
fn standardised_spin_bonus(spinner: &Spinner, count: u32) -> u32 {
    let normal = spinner.spins_required.max(0) as u32 + 2;
    match count {
        n if n <= normal => 10,
        n if n <= normal + spinner.max_bonus_spins as u32 => 50,
        _ => 0,
    }
}

#[derive(Default)]
struct V1 {
    multiplier: f64,
    combo: u32,
    score: u64,
}

impl V1 {
    fn part(&mut self, value: u32) {
        self.score += value as u64;
        self.combo += 1;
    }

    /// `own_combo` is false for sliders, whose parts have already given the combo.
    fn object(&mut self, value: u32, own_combo: bool) {
        if value > 0 {
            let combo = self.combo.saturating_sub(1) as f64;
            self.score += value as u64 + (combo * ((value / 25) as f64 * self.multiplier)) as u64;
            self.combo += u32::from(own_combo);
        } else {
            self.combo = 0;
        }
    }
}

#[derive(Default)]
struct V2 {
    multiplier: f64,
    combo: u32,
    combo_portion: f64,
    max_combo_portion: f64,
    hit_value: u32,
    judged: u32,
    objects: u32,
    bonus: u32,
}

impl V2 {
    fn part(&mut self, value: u32, own_combo: bool) {
        self.combo += u32::from(own_combo);
        self.combo_portion += value as f64 * (1.0 + self.combo as f64 / 10.0);
    }

    fn object(&mut self, value: u32, own_combo: bool) {
        self.judged += 1;
        self.hit_value += value;
        if value > 0 {
            self.part(value, own_combo);
        } else {
            self.combo = 0;
        }
    }

    fn total(&self) -> u64 {
        if self.objects == 0 {
            return 0;
        }
        let accuracy = if self.judged == 0 { 1.0 } else { self.hit_value as f64 / (self.judged * 300) as f64 };
        let combo = 700_000.0 * self.combo_portion / self.max_combo_portion;
        let accuracy = 300_000.0 * accuracy.powi(10) * self.judged as f64 / self.objects as f64;
        ((combo + accuracy + self.bonus as f64) * self.multiplier).round_ties_even() as u64
    }
}

enum Combo {
    Affected,
    Broken,
    /// Counts for the combo portion at the current combo, without changing it.
    Unaffected,
    /// Not even counted in the combo portion.
    Ignored,
}

#[derive(Default)]
struct V3 {
    multiplier: f64,
    combo: u32,
    combo_portion: f64,
    max_combo_portion: f64,
    base: f64,
    max_base: f64,
    judged: u32,
    judgements: u32,
    bonus: u32,
}

impl V3 {
    fn add(&mut self, max_value: u32, share: f64, combo: Combo) {
        self.judged += 1;
        self.base += max_value as f64 * share;
        self.max_base += max_value as f64;
        match combo {
            Combo::Affected => self.combo += 1,
            Combo::Broken => self.combo = 0,
            Combo::Unaffected => {}
            Combo::Ignored => return,
        }
        self.combo_portion += max_value as f64 * (self.combo as f64).sqrt();
    }

    fn total(&self) -> u64 {
        if self.judgements == 0 {
            return 0;
        }
        let accuracy = if self.max_base == 0.0 { 1.0 } else { self.base / self.max_base };
        let combo = 500_000.0 * accuracy * self.combo_portion / self.max_combo_portion;
        let accuracy = 500_000.0 * accuracy.powi(5) * self.judged as f64 / self.judgements as f64;
        let without_mods = (combo + accuracy + self.bonus as f64).round_ties_even();
        (without_mods * self.multiplier).round_ties_even() as u64
    }
}

/// The beatmap's own multiplier in V1, which ignores mods.
fn difficulty_multiplier(map: &Beatmap) -> i32 {
    let (Some(first), Some(last)) = (map.objects.first(), map.objects.last()) else { return 0 };
    let ms = |t: f64| t.round_ties_even() as i64;
    let breaks: i64 = map.breaks.iter().map(|&(start, end)| ms(end) - ms(start)).sum();
    let drain = (ms(last.time) - ms(first.time) - breaks) / 1000;
    let density =
        if drain == 0 { 16.0 } else { ((map.objects.len() as f64 / drain as f64 * 8.0) as f32).clamp(0.0, 16.0) };
    let d = &map.difficulty;
    ((d.hp as f64 + d.od as f64 + d.cs as f64 + density as f64) / 38.0 * 5.0).round_ties_even() as i32
}

/// Mod multiplier in V1 and V2. Mods that only exist in osu!lazer are worth 1.
fn legacy_multiplier(mods: &Mods, v2: bool) -> f64 {
    mods.0
        .iter()
        .map(|m| match m.acronym.as_str() {
            "NF" if !v2 => 0.5,
            "EZ" => 0.5,
            "HT" | "DC" => 0.3,
            "HD" => 1.06,
            "HR" => {
                if v2 {
                    1.10
                } else {
                    1.06
                }
            }
            "DT" | "NC" => {
                if v2 {
                    1.20
                } else {
                    1.12
                }
            }
            "FL" => 1.12,
            "SO" => 0.9,
            "RX" | "AP" => 0.0,
            _ => 1.0,
        })
        .product()
}

fn number(m: &Mod, setting: &str, default: f64) -> f64 {
    m.settings.get(setting).and_then(|v| v.as_f64()).unwrap_or(default)
}

fn flag(m: &Mod, setting: &str, default: bool) -> bool {
    m.settings.get(setting).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn truncate(value: f64, steps: f64) -> f64 {
    (value * steps).trunc() / steps
}

/// Mod multiplier in V3.
pub fn standardised_multiplier(mods: &Mods, difficulty: &Difficulty, balance: Balance) -> f64 {
    let multiplier = match balance {
        Balance::Original => original_multiplier,
        Balance::Current => current_multiplier,
    };
    mods.0.iter().map(|m| multiplier(m, mods, difficulty)).product()
}

fn original_multiplier(m: &Mod, _: &Mods, _: &Difficulty) -> f64 {
    // Only the default settings of these mods gave a bonus.
    let by_default = |value| if m.settings.is_empty() { value } else { 1.0 };
    match m.acronym.as_str() {
        "EZ" | "NF" | "DA" | "WU" | "WD" | "MG" | "AS" => 0.5,
        "HT" | "DC" | "DT" | "NC" => {
            let default = if matches!(m.acronym.as_str(), "HT" | "DC") { 0.75 } else { 1.5 };
            let speed = number(m, "speed_change", default);
            let change = truncate(speed, 10.0) - 1.0;
            if speed >= 1.0 { 1.0 + change / 5.0 } else { 0.6 + change }
        }
        "HR" | "HD" => by_default(1.06),
        "FL" | "BL" => by_default(1.12),
        "TP" | "RX" | "AP" => 0.1,
        "CL" => 0.96,
        "SO" => 0.9,
        "SY" => 0.8,
        _ => 1.0,
    }
}

fn current_multiplier(m: &Mod, mods: &Mods, original: &Difficulty) -> f64 {
    match m.acronym.as_str() {
        "EZ" => (0.8 - (0.1 * (number(m, "retries", 2.0) - 2.0)).max(0.0)).max(0.4),
        "NF" => 0.5,
        "HT" | "DC" => slower(number(m, "speed_change", 0.75)),
        "DT" | "NC" => faster(number(m, "speed_change", 1.5)),
        "HR" => 1.09,
        // Blinds already covers what these two hide.
        "HD" | "TC" if mods.has("BL") => 1.0,
        "HD" => {
            let approach_circles_only = flag(m, "only_fade_approach_circles", false);
            let timing_is_visible = ["WG", "GR", "DF", "RP", "DP"].iter().any(|a| mods.has(a));
            1.04 - 0.02 * f64::from(approach_circles_only) - 0.02 * f64::from(timing_is_visible)
        }
        "TC" => 1.02,
        "FL" => {
            let value = (1.2 - 0.2 * (number(m, "size_multiplier", 1.0) - 1.0)).clamp(1.02, 1.2);
            let value = if flag(m, "combo_based_size", true) { value } else { 1.0 + (value - 1.0) / 5.0 };
            if mods.has("FF") { 1.0 + (value - 1.0) / 2.0 } else { value }
        }
        "BL" => 1.24,
        "TP" => 0.01,
        "DA" => {
            let change = |setting, base: f32| {
                (1.0 - (number(m, setting, base as f64) as f32 as f64 - base as f64).abs() * 0.5).max(0.1)
            };
            (change("circle_size", original.cs)
                * change("drain_rate", original.hp)
                * change("overall_difficulty", original.od)
                * change("approach_rate", original.ar))
            .max(0.1)
        }
        "CL" => {
            if flag(m, "classic_note_lock", true) {
                0.985
            } else {
                0.96
            }
        }
        "RD" | "AD" => 0.7,
        "RX" | "AP" | "AS" => 0.1,
        "SO" => 0.95,
        "DF" => 1.0 - (0.02 * (number(m, "start_scale", 2.0) - 2.0)).max(0.0),
        "WU" | "WD" => {
            let end = if m.acronym == "WU" { 1.5 } else { 0.75 };
            let (a, b) = (number(m, "initial_rate", 1.0), number(m, "final_rate", end));
            let worth = |speed: f64| if speed < 1.0 { slower(speed) } else { faster(speed) };
            0.8 * worth(a.min(b)) + 0.2 * worth(a.max(b))
        }
        "MG" => 0.7 - number(m, "attraction_strength", 0.5) * 0.6,
        "SY" => 0.99,
        _ => 1.0,
    }
}

fn slower(speed: f64) -> f64 {
    truncate(speed, 20.0) * 1.4 - 0.5
}

fn faster(speed: f64) -> f64 {
    let value = truncate(speed, 10.0);
    let penalty = if value != 1.5 && value != 1.0 { 0.01 } else { 0.0 };
    (value - 1.0) * 0.46 + 1.0 - penalty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim;

    /// Three circles and a slider, hit perfectly at `offset` ms from their time.
    fn play(mods: &str, offset: f64, skip: Option<usize>) -> Points {
        let map = "osu file format v14\n[Difficulty]\nHPDrainRate:5\nCircleSize:4\nOverallDifficulty:5\n\
            ApproachRate:5\nSliderMultiplier:1\nSliderTickRate:1\n[TimingPoints]\n0,500,4,2,0,100,1,0\n[HitObjects]\n\
            100,100,1000,1,0\n100,100,1500,1,0\n100,100,2000,1,0\n100,100,2500,2,0,L|150:100,1,50\n";
        let beatmap = Beatmap::parse(map.as_bytes()).unwrap();
        let mods = Mods::from_json(mods);
        let map = Playable::new(&beatmap, &mods);
        let frame = |time, x, down| crate::replay::Frame {
            time,
            pos: vec2(x, 100.0),
            buttons: crate::replay::Buttons(u8::from(down)),
        };
        let mut frames = vec![frame(0.0, 100.0, false)];
        for (i, o) in map.objects.iter().enumerate().filter(|(i, _)| Some(*i) != skip) {
            let end = if i == 3 { 2800.0 } else { o.time + offset + 50.0 };
            frames.push(frame(o.time + offset - 1.0, 100.0, false));
            frames.push(frame(o.time + offset, 100.0, true));
            frames.push(frame(end, if i == 3 { 150.0 } else { 100.0 }, false));
        }
        frames.push(frame(4000.0, 100.0, false));
        let replay = Replay {
            version: 30_000_019,
            mode: 0,
            beatmap_md5: String::new(),
            player: String::new(),
            score: 0,
            max_combo: 0,
            mods: mods.clone(),
            date: 0,
            statistics: Default::default(),
            client_version: "2026.1231.0".into(),
            frames,
        };
        let rules = Rules::new(&map, &mods, &replay);
        let result = sim::simulate(&map, &replay, rules);
        ScoreTimeline::new(&beatmap, &map, &replay, &result, &rules, &mods, Balance::Current).last()
    }

    #[test]
    fn a_perfect_play_reaches_the_maximum() {
        // Difficulty multiplier: (5 + 5 + 4 + 16) / 38 * 5 = 4. The third circle has a combo bonus
        // of 1 * 12 * 4, and the slider, at 5 combo, of 4 * 12 * 4.
        let v1 = 3 * 300 + 48 + 2 * 30 + 300 + 192;
        assert_eq!(play("[]", 0.0, None), Points { v1, v2: 1_000_000, v3: 1_000_000 });
        assert_eq!(play(r#"[{"acronym":"HD"}]"#, 0.0, None).v3, 1_040_000);
        assert_eq!(play(r#"[{"acronym":"HD"}]"#, 0.0, None).v2, 1_060_000);
        assert_eq!(play(r#"[{"acronym":"CL"}]"#, 0.0, None).v3, 985_000);
    }

    #[test]
    fn slider_heads_only_matter_where_the_system_judges_them() {
        // Every hit is a 100. V1 forgives the slider, and so does Classic in V3.
        let points = play("[]", 80.0, None);
        assert_eq!(points.v1, 3 * 100 + 16 + 2 * 30 + 300 + 192);
        assert!(points.v2 < 1_000_000 / 2);
        assert!(points.v3 as f64 / 1_000_000.0 < play(r#"[{"acronym":"CL"}]"#, 80.0, None).v3 as f64 / 985_000.0);
    }

    #[test]
    fn a_miss_costs_combo_in_every_system() {
        let (full, missed) = (play("[]", 0.0, None), play("[]", 0.0, Some(1)));
        assert_eq!(missed.v1, 2 * 300 + 2 * 30 + 300 + 2 * 48);
        assert!(missed.v2 < full.v2 && missed.v3 < full.v3);
    }
}
