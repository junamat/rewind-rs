//! Explains why each note was missed, and measures how the player aims.
//!
//! Aim is judged relative to the movement towards a note. Going past it is overaim, stopping short
//! of it is underaim, and drifting off the line is a sideways error.

use crate::math::Vec2;
use crate::playable::{HitObject, Playable};
use crate::replay::Replay;
use crate::sim::{Judgement, Outcome, Part, Press, PressTarget, Rules, Side, Simulation};

/// When the cursor was on the note this close to the tap, the problem was timing, not distance.
/// It is one frame at 60 Hz: any longer and it hides most of the overaim and underaim.
const AIM_TIMING: f64 = 16.0;
/// Taps this long after the hit window has closed still count as an attempt.
const LATE_TAP: f64 = 100.0;
/// How far back to look when the direction has to come from the movement of the cursor.
const MOVEMENT: f64 = 40.0;
const STEP: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cause {
    /// The cursor went past the note.
    Overaim,
    /// The cursor stopped short of the note.
    Underaim,
    /// The cursor was off to one side of the movement.
    Sideways,
    /// The cursor had already left for the next note.
    EarlyAim,
    /// The cursor was still on its way to the note.
    LateAim,
    /// The cursor was on the note, but no key was pressed.
    NoTap,
    EarlyTap,
    LateTap,
    /// The tap was good, but an earlier note still blocked this one.
    NoteLock,
    /// A second tap right after the one for the previous note.
    ExtraTap,
    /// A key was still down from an earlier note.
    StuckKey,
}

impl Cause {
    pub const ALL: [Cause; 11] = [
        Cause::Overaim,
        Cause::Underaim,
        Cause::Sideways,
        Cause::EarlyAim,
        Cause::LateAim,
        Cause::NoTap,
        Cause::EarlyTap,
        Cause::LateTap,
        Cause::NoteLock,
        Cause::ExtraTap,
        Cause::StuckKey,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Cause::Overaim => "overaim",
            Cause::Underaim => "underaim",
            Cause::Sideways => "sideways",
            Cause::EarlyAim => "early aim",
            Cause::LateAim => "late aim",
            Cause::NoTap => "no tap",
            Cause::EarlyTap => "early tap",
            Cause::LateTap => "late tap",
            Cause::NoteLock => "notelock",
            Cause::ExtraTap => "extra tap",
            Cause::StuckKey => "stuck key",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Cause::Overaim => "The cursor went past the note",
            Cause::Underaim => "The cursor stopped short of the note",
            Cause::Sideways => "The cursor was off to one side",
            Cause::EarlyAim => "The cursor left before the tap",
            Cause::LateAim => "The cursor arrived after the tap",
            Cause::NoTap => "On the note, but no key was pressed",
            Cause::EarlyTap => "Tapped too early to score",
            Cause::LateTap => "Tapped after the hit window",
            Cause::NoteLock => "An earlier note was still blocking it",
            Cause::ExtraTap => "Second tap for the previous note",
            Cause::StuckKey => "A key was still held from before",
        }
    }

    pub fn is_aim(self) -> bool {
        matches!(self, Cause::Overaim | Cause::Underaim | Cause::Sideways | Cause::EarlyAim | Cause::LateAim)
    }
}

/// Distance from the cursor to the centre of a note, in circle radii.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AimError {
    /// Along the movement: positive is past the note.
    pub along: f32,
    /// Across the movement: positive is to the right of it.
    pub across: f32,
}

/// The numbers behind the cause of a miss.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detail {
    Nothing,
    /// From the cursor to the edge of the note, in circle radii.
    Distance(f32),
    /// Real milliseconds. What they measure depends on the cause.
    Time(f64),
    /// The earlier note that blocked this one.
    Pending(usize),
    /// The press that stayed down.
    Held(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Miss {
    pub object: usize,
    /// When the game registered the miss.
    pub time: f64,
    pub cause: Cause,
    /// The tap that was meant for this note, if there was one.
    pub press: Option<usize>,
    /// Where the cursor was at the tap, or at the time of the note without one.
    pub cursor: Vec2,
    pub aim: AimError,
    pub detail: Detail,
}

impl Miss {
    /// Explains the miss in a few words, like "34% past the edge".
    pub fn sentence(&self, map: &Playable, sim: &Simulation, rules: &Rules) -> String {
        let number = |object: usize| map.objects[object].combo_number;
        match (self.cause, self.detail) {
            (Cause::Overaim, Detail::Distance(d)) => format!("{:.0}% past the edge", d * 100.0),
            (Cause::Underaim, Detail::Distance(d)) => format!("{:.0}% short of the edge", d * 100.0),
            (_, Detail::Distance(d)) => format!("{:.0}% to the side", d * 100.0),
            (Cause::EarlyAim, Detail::Time(t)) => format!("left {t:.0} ms before the tap"),
            (Cause::LateAim, Detail::Time(t)) => format!("arrived {t:.0} ms after the tap"),
            (Cause::EarlyTap, Detail::Time(t)) => format!("{t:.0} ms before the note"),
            (Cause::LateTap, Detail::Time(t)) => match t - rules.windows.meh / rules.rate {
                closed if closed > 0.0 => format!("{closed:.0} ms after the hit window"),
                _ => format!("{t:.0} ms after the note"),
            },
            (_, Detail::Time(t)) => format!("{t:.0} ms after the last tap"),
            (_, Detail::Pending(object)) => format!("note {} was still pending", number(object)),
            (_, Detail::Held(press)) => match sim.presses[press].target {
                PressTarget::Judged(object) => {
                    format!("{} held since note {}", key(sim.presses[press].side), number(object))
                }
                _ => format!("{} held since before", key(sim.presses[press].side)),
            },
            (_, Detail::Nothing) => "on the note, no key pressed".into(),
        }
    }

    /// The same as [`Miss::sentence`] when there is only room for a number.
    pub fn figure(&self, map: &Playable, sim: &Simulation) -> String {
        match (self.cause, self.detail) {
            (_, Detail::Distance(d)) => format!("{:.0}%", d * 100.0),
            (Cause::EarlyTap, Detail::Time(t)) => format!("−{t:.0} ms"),
            (Cause::LateTap, Detail::Time(t)) => format!("+{t:.0} ms"),
            (_, Detail::Time(t)) => format!("{t:.0} ms"),
            (_, Detail::Pending(object)) => format!("note {}", map.objects[object].combo_number),
            (_, Detail::Held(press)) => key(sim.presses[press].side).into(),
            (_, Detail::Nothing) => String::new(),
        }
    }
}

fn key(side: Side) -> &'static str {
    if side == Side::Left { "K1" } else { "K2" }
}

#[derive(Clone, Copy, Debug)]
pub struct AimPoint {
    pub time: f64,
    pub object: usize,
    pub outcome: Outcome,
    pub error: AimError,
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    /// Missed circles and slider heads, in the order the game registered them.
    pub misses: Vec<Miss>,
    /// Aim on every circle and slider head, hit or not, in the same order.
    pub aim: Vec<AimPoint>,
}

impl Analysis {
    pub fn new(map: &Playable, replay: &Replay, sim: &Simulation, rules: &Rules) -> Analysis {
        let context = Context { map, replay, sim, rules };
        let judged: Vec<&Judgement> = sim.judgements.iter().filter(|j| is_note(map, j)).collect();
        let missed: Vec<&Judgement> = judged.iter().copied().filter(|j| !j.outcome.is_hit()).collect();
        let presses = context.match_presses(&missed);
        let misses: Vec<Miss> = missed.iter().zip(presses).map(|(j, press)| context.explain(j, press)).collect();

        let mut next_miss = misses.iter();
        let aim = judged
            .iter()
            .map(|j| {
                let error = if j.outcome.is_hit() {
                    context.aim_error(j.object, j.cursor, j.time)
                } else {
                    next_miss.next().map_or(AimError::default(), |m| m.aim)
                };
                AimPoint { time: j.time, object: j.object, outcome: j.outcome, error }
            })
            .collect();
        Analysis { misses, aim }
    }

    /// Mean error of the notes judged up to `time`, leaving out misses that were nowhere near.
    pub fn mean_aim(&self, time: f64) -> Option<AimError> {
        let seen = &self.aim[..self.aim.partition_point(|p| p.time <= time)];
        let mut sum = AimError::default();
        let mut count = 0;
        for e in seen.iter().map(|p| p.error).filter(|e| e.along.hypot(e.across) <= 3.0) {
            sum.along += e.along;
            sum.across += e.across;
            count += 1;
        }
        (count > 0).then_some(AimError { along: sum.along / count as f32, across: sum.across / count as f32 })
    }
}

/// Whether this is the result of a circle or a slider head, the parts that need a tap.
fn is_note(map: &Playable, j: &Judgement) -> bool {
    let object = &map.objects[j.object];
    match j.part {
        Part::Whole => object.slider().is_none() && !object.is_spinner(),
        Part::SliderHead => true,
        Part::Checkpoint(_) => false,
    }
}

struct Context<'a> {
    map: &'a Playable,
    replay: &'a Replay,
    sim: &'a Simulation,
    rules: &'a Rules,
}

impl Context<'_> {
    /// Pairs each miss with the closest tap that was probably meant for it.
    fn match_presses(&self, missed: &[&Judgement]) -> Vec<Option<usize>> {
        let presses = &self.sim.presses;
        let mut pairs = Vec::new();
        for (m, j) in missed.iter().enumerate() {
            let note = self.map.objects[j.object].time;
            let first = presses.partition_point(|p| p.time < note - self.rules.windows.meh);
            for (p, press) in presses.iter().enumerate().skip(first) {
                let distance = (press.time - note).abs();
                if press.time > note + self.rules.windows.meh {
                    break;
                }
                let available = match press.target {
                    PressTarget::Judged(other) | PressTarget::Blocked(other) if other != j.object => {
                        // Reached another note while tapping for this one.
                        distance < (press.time - self.map.objects[other].time).abs()
                    }
                    _ => true,
                };
                if available {
                    pairs.push((distance, m, p));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut result = vec![None; missed.len()];
        let mut used = vec![false; presses.len()];
        // A tap that caused the miss belongs to it, however far from the note it was.
        for (m, j) in missed.iter().enumerate() {
            if let Some(p) = j.press {
                result[m] = Some(p);
                used[p] = true;
            }
        }
        for (_, m, p) in pairs {
            if result[m].is_none() && !used[p] {
                result[m] = Some(p);
                used[p] = true;
            }
        }
        result
    }

    fn explain(&self, j: &Judgement, press: Option<usize>) -> Miss {
        let i = j.object;
        let note = &self.map.objects[i];
        let (time, cursor) = match press {
            Some(p) => (self.sim.presses[p].time, self.sim.presses[p].pos),
            None => (note.time, self.replay.cursor_at(note.time).unwrap_or(note.pos)),
        };
        let aim = self.aim_error(i, cursor, time);
        let mut press = press;
        let cause = match press {
            Some(p) => self.explain_tap(i, p, aim),
            None if self.was_inside(i, note.time - self.rules.windows.meh, note.time + self.rules.windows.meh) => {
                if self.stuck_key(i).is_some() {
                    Cause::StuckKey
                } else if let Some(late) = self.late_tap(i) {
                    press = Some(late);
                    Cause::LateTap
                } else {
                    Cause::NoTap
                }
            }
            None => geometric_cause(aim),
        };
        let detail = self.detail(i, cause, press, aim);
        Miss { object: i, time: j.time, cause, press, cursor, aim, detail }
    }

    fn detail(&self, i: usize, cause: Cause, press: Option<usize>, aim: AimError) -> Detail {
        let note = self.map.objects[i].time;
        let presses = &self.sim.presses;
        let rate = self.rules.rate;
        let since = |from: f64| press.map_or(Detail::Nothing, |p| Detail::Time((presses[p].time - from).abs() / rate));
        match cause {
            Cause::Overaim | Cause::Underaim | Cause::Sideways => {
                Detail::Distance((aim.along.hypot(aim.across) - 1.0).max(0.0))
            }
            Cause::EarlyAim => self.crossing(i, press, -STEP).map_or(Detail::Nothing, since),
            Cause::LateAim => self.crossing(i, press, STEP).map_or(Detail::Nothing, since),
            Cause::EarlyTap | Cause::LateTap => since(note),
            Cause::ExtraTap => press.and_then(|p| p.checked_sub(1)).map_or(Detail::Nothing, |p| since(presses[p].time)),
            Cause::NoteLock => {
                let tap = press.map_or(note, |p| presses[p].time);
                let pending = |j: &&Judgement| j.object < i && j.time > tap && is_note(self.map, j);
                let blocker = self.sim.judgements.iter().filter(pending).map(|j| j.object).max();
                blocker.map_or(Detail::Nothing, Detail::Pending)
            }
            Cause::StuckKey => self.stuck_key(i).map_or(Detail::Nothing, Detail::Held),
            Cause::NoTap => Detail::Nothing,
        }
    }

    /// When the cursor was on the note closest to the tap, looking back or ahead in small steps.
    fn crossing(&self, i: usize, press: Option<usize>, step: f64) -> Option<f64> {
        let tap = self.sim.presses[press?].time;
        let steps = (AIM_TIMING * self.rules.rate / STEP).ceil() as usize;
        let inside = |t: &f64| self.replay.cursor_at(*t).is_some_and(|c| self.is_inside(i, c));
        (0..=steps).map(|n| tap + n as f64 * step).find(inside)
    }

    fn explain_tap(&self, i: usize, p: usize, aim: AimError) -> Cause {
        let note = &self.map.objects[i];
        let press = &self.sim.presses[p];
        if press.target == PressTarget::Blocked(i) {
            return Cause::NoteLock;
        }
        if self.is_inside(i, press.pos) {
            return if press.time > note.time {
                Cause::LateTap
            } else if self.is_extra_tap(i, p) {
                Cause::ExtraTap
            } else {
                Cause::EarlyTap
            };
        }

        let rate = self.rules.rate;
        if self.was_inside(i, press.time, press.time + AIM_TIMING * rate) {
            return Cause::LateAim;
        }
        if let Some(next) = self.map.objects.get(i + 1).filter(|n| !n.is_spinner())
            && self.was_inside(i, press.time - AIM_TIMING * rate, press.time)
        {
            let to_next = next.pos - note.pos;
            let away = press.pos - note.pos;
            let along = |direction: Option<Vec2>| away.dot(direction.unwrap_or_default()) / away.length();
            // When both movements go about the same way, being ahead is plain overaim.
            if to_next.length() > self.map.radius
                && along(to_next.direction()) > 0.7
                && along(to_next.direction()) > along(self.approach(i, press.time)) + 0.3
            {
                return Cause::EarlyAim;
            }
        }
        geometric_cause(aim)
    }

    fn is_inside(&self, i: usize, cursor: Vec2) -> bool {
        cursor.distance(self.map.objects[i].pos) <= self.map.radius
    }

    fn was_inside(&self, i: usize, from: f64, to: f64) -> bool {
        let steps = ((to - from) / STEP).ceil().max(0.0) as usize;
        (0..=steps).any(|s| {
            let time = (from + s as f64 * STEP).min(to);
            self.replay.cursor_at(time).is_some_and(|c| self.is_inside(i, c))
        })
    }

    /// Whether this tap came much sooner after the previous one than the notes are apart.
    fn is_extra_tap(&self, i: usize, p: usize) -> bool {
        let Some(previous) = p.checked_sub(1).map(|p| &self.sim.presses[p]) else { return false };
        let PressTarget::Judged(other) = previous.target else { return false };
        let gap = self.map.objects[i].time - self.map.objects[other].time;
        other < i && self.sim.presses[p].time - previous.time < gap * 0.5
    }

    /// The key pressed for something earlier that stayed down for as long as this note could be hit.
    fn stuck_key(&self, i: usize) -> Option<usize> {
        let note = &self.map.objects[i];
        let from = note.time - self.rules.windows.ok;
        let to = note.time + self.rules.windows.ok;
        // Holding a slider up to its end is what the player should do.
        let holding_slider = self.map.objects[..i].iter().rev().take(4).any(|o| !is_circle(o) && o.end_time > from);
        let held = |p: &Press| p.time < from && p.release > to;
        if holding_slider {
            return None;
        }
        self.sim.presses.iter().take_while(|p| p.time < from).position(held)
    }

    fn late_tap(&self, i: usize) -> Option<usize> {
        let closed = self.map.objects[i].time + self.rules.windows.meh;
        let presses = &self.sim.presses;
        let first = presses.partition_point(|p| p.time <= closed);
        presses[first..]
            .iter()
            .take_while(|p| p.time <= closed + LATE_TAP * self.rules.rate)
            .position(|p| !matches!(p.target, PressTarget::Judged(_)) && self.is_inside(i, p.pos))
            .map(|p| first + p)
    }

    fn aim_error(&self, i: usize, cursor: Vec2, time: f64) -> AimError {
        let error = (cursor - self.map.objects[i].pos) / self.map.radius;
        let Some(direction) = self.approach(i, time) else {
            return AimError { along: 0.0, across: error.length() };
        };
        AimError { along: error.dot(direction), across: direction.cross(error) }
    }

    /// Direction of the movement that leads to a note, if there is one.
    fn approach(&self, i: usize, time: f64) -> Option<Vec2> {
        let note = &self.map.objects[i];
        if let Some(previous) = i.checked_sub(1).map(|p| &self.map.objects[p]) {
            let from = if previous.is_spinner() {
                self.replay.cursor_at(previous.end_time).unwrap_or(previous.pos)
            } else {
                previous.end_pos()
            };
            // Stacked notes and tiny gaps say nothing about where the player was going.
            if from.distance(note.pos) > self.map.radius * 0.5 {
                return (note.pos - from).direction();
            }
        }
        let before = self.replay.cursor_at(time - MOVEMENT * self.rules.rate)?;
        let now = self.replay.cursor_at(time)?;
        if before.distance(now) > 1.0 { (now - before).direction() } else { None }
    }
}

fn is_circle(object: &HitObject) -> bool {
    object.slider().is_none() && !object.is_spinner()
}

fn geometric_cause(aim: AimError) -> Cause {
    if aim.across.abs() > aim.along.abs() {
        Cause::Sideways
    } else if aim.along > 0.0 {
        Cause::Overaim
    } else {
        Cause::Underaim
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beatmap::Beatmap;
    use crate::math::vec2;
    use crate::mods::Mods;
    use crate::replay::{Buttons, Frame};
    use crate::sim::{Ruleset, simulate};

    /// Three circles in an L: (100,100) at 1000, (300,100) at 1300, (300,300) at 1600.
    /// CS 4 gives a radius of about 36.5, OD 5 a last hit window of about 149 ms.
    const MAP: &str = "osu file format v14\n\n[General]\nMode: 0\nStackLeniency: 0\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:4\nOverallDifficulty:5\nApproachRate:9\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n0,300,4,2,0,50,1,0\n\n[HitObjects]\n100,100,1000,5,0,0:0:0:0:\n300,100,1300,1,0,0:0:0:0:\n300,300,1600,1,0,0:0:0:0:\n";

    /// Frames as `(time, x, y, left, right)`.
    fn replay(frames: &[(f64, f32, f32, bool, bool)], mods: Mods) -> Replay {
        let frames = frames
            .iter()
            .map(|&(time, x, y, l, r)| Frame {
                time,
                pos: vec2(x, y),
                buttons: Buttons(if l { Buttons::M1 } else { 0 } | if r { Buttons::M2 } else { 0 }),
            })
            .collect();
        Replay {
            version: 30_000_019,
            mode: 0,
            beatmap_md5: String::new(),
            player: String::new(),
            score: 0,
            max_combo: 0,
            mods,
            date: 0,
            statistics: Default::default(),
            client_version: "2026.1231.0".into(),
            frames,
        }
    }

    fn causes_on(map: &str, frames: &[(f64, f32, f32, bool, bool)], mods: Mods) -> Vec<(usize, Cause)> {
        causes_under(None, map, frames, mods)
    }

    fn causes_under(
        ruleset: Option<Ruleset>,
        map: &str,
        frames: &[(f64, f32, f32, bool, bool)],
        mods: Mods,
    ) -> Vec<(usize, Cause)> {
        let map = Playable::new(&Beatmap::parse(map.as_bytes()).unwrap(), &mods);
        let replay = replay(frames, mods);
        let rules = Rules::under(ruleset.unwrap_or(Ruleset::of(&replay)), &map, &replay.mods, &replay);
        let sim = simulate(&map, &replay, rules);
        Analysis::new(&map, &replay, &sim, &rules).misses.iter().map(|m| (m.object, m.cause)).collect()
    }

    fn causes(frames: &[(f64, f32, f32, bool, bool)]) -> Vec<(usize, Cause)> {
        causes_on(MAP, frames, Mods::default())
    }

    /// Hits the first and last circles; the middle one is up to the test.
    fn middle(frames: &[(f64, f32, f32, bool, bool)]) -> Vec<(usize, Cause)> {
        let mut all = vec![
            (0.0, 100.0, 100.0, false, false),
            (1000.0, 100.0, 100.0, true, false),
            (1050.0, 100.0, 100.0, false, false),
        ];
        all.extend_from_slice(frames);
        all.extend([
            (1590.0, 300.0, 300.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1650.0, 300.0, 300.0, false, false),
            (1900.0, 300.0, 300.0, false, false),
        ]);
        causes(&all)
    }

    fn tap_at(x: f32, y: f32) -> Vec<(usize, Cause)> {
        middle(&[
            (1250.0, x, y, false, false),
            (1300.0, x, y, false, true),
            (1350.0, x, y, false, false),
            (1470.0, x, y, false, false),
        ])
    }

    fn sentences(ruleset: Ruleset, map: &str, frames: &[(f64, f32, f32, bool, bool)]) -> Vec<(String, String)> {
        let map = Playable::new(&Beatmap::parse(map.as_bytes()).unwrap(), &Mods::default());
        let replay = replay(frames, Mods::default());
        let rules = Rules::under(ruleset, &map, &replay.mods, &replay);
        let sim = simulate(&map, &replay, rules);
        let misses = Analysis::new(&map, &replay, &sim, &rules).misses;
        misses.iter().map(|m| (m.sentence(&map, &sim, &rules), m.figure(&map, &sim))).collect()
    }

    #[test]
    fn misses_are_explained_with_numbers() {
        let say = |ruleset, map: &str, frames: &[_], expected: &[(&str, &str)]| {
            let found = sentences(ruleset, map, frames);
            assert_eq!(found.iter().map(|(s, f)| (s.as_str(), f.as_str())).collect::<Vec<_>>(), expected);
        };
        // The radius is 36.48, so 54.72 is one and a half times as much.
        let frames = [
            (0.0, 100.0, 100.0, true, false),
            (1000.0, 100.0, 100.0, false, true),
            (1050.0, 100.0, 100.0, false, false),
            (1300.0, 354.72, 100.0, true, false),
            (1350.0, 354.72, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ];
        say(Ruleset::Lazer, MAP, &frames, &[("50% past the edge", "50%")]);
        let held = [
            (0.0, 100.0, 100.0, false, false),
            (1000.0, 100.0, 100.0, true, false),
            (1100.0, 300.0, 100.0, true, false),
            (1500.0, 300.0, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ];
        say(Ruleset::Lazer, MAP, &held, &[("K1 held since note 1", "K1")]);
        let blocked = [
            (0.0, 100.0, 100.0, false, false),
            (1040.0, 100.0, 100.0, false, false),
            (1100.0, 300.0, 100.0, true, false),
            (1120.0, 300.0, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ];
        let expected = [("on the note, no key pressed", ""), ("note 1 was still pending", "note 1")];
        say(Ruleset::Stable, &MAP.replace("300,100,1300", "300,100,1100"), &blocked, &expected);
    }

    #[test]
    fn a_clean_play_has_no_misses() {
        assert_eq!(tap_at(300.0, 100.0), []);
    }

    #[test]
    fn aim_errors_follow_the_direction_of_the_movement() {
        assert_eq!(tap_at(345.0, 105.0), [(1, Cause::Overaim)]);
        assert_eq!(tap_at(250.0, 95.0), [(1, Cause::Underaim)]);
        assert_eq!(tap_at(305.0, 50.0), [(1, Cause::Sideways)]);
    }

    #[test]
    fn going_too_far_in_a_straight_line_is_overaim_even_if_the_next_note_is_there() {
        let map = MAP.replace("300,300,1600", "500,120,1600");
        let frames = [
            (0.0, 100.0, 100.0, false, false),
            (1000.0, 100.0, 100.0, true, false),
            (1050.0, 100.0, 100.0, false, false),
            (1290.0, 325.0, 102.0, false, false),
            (1300.0, 345.0, 105.0, false, true),
            (1350.0, 420.0, 115.0, false, false),
            (1600.0, 500.0, 120.0, true, false),
            (1900.0, 500.0, 120.0, false, false),
        ];
        assert_eq!(causes_on(&map, &frames, Mods::default()), [(1, Cause::Overaim)]);
    }

    #[test]
    fn leaving_or_arriving_at_the_wrong_moment_is_not_a_geometric_error() {
        let left_early = middle(&[
            (1250.0, 300.0, 100.0, false, false),
            (1290.0, 300.0, 100.0, false, false),
            (1300.0, 300.0, 150.0, false, true),
            (1350.0, 300.0, 250.0, false, false),
        ]);
        assert_eq!(left_early, [(1, Cause::EarlyAim)]);
        let arrived_late = middle(&[
            (1280.0, 200.0, 100.0, false, false),
            (1300.0, 240.0, 100.0, false, true),
            (1310.0, 300.0, 100.0, false, true),
            (1460.0, 300.0, 100.0, false, false),
        ]);
        assert_eq!(arrived_late, [(1, Cause::LateAim)]);
    }

    #[test]
    fn tapping_errors() {
        let on_note = |frames: &[(f64, bool, bool)]| {
            let frames: Vec<_> = frames.iter().map(|&(t, l, r)| (t, 300.0, 100.0, l, r)).collect();
            middle(&frames)
        };
        assert_eq!(on_note(&[(1100.0, false, false), (1480.0, false, false)]), [(1, Cause::NoTap)]);
        assert_eq!(
            on_note(&[(1100.0, false, false), (1475.0, false, true), (1500.0, false, false)]),
            [(1, Cause::LateTap)]
        );
        assert_eq!(
            on_note(&[(1140.0, false, false), (1145.0, false, true), (1165.0, false, false)]),
            [(1, Cause::ExtraTap)]
        );
        // Far enough from the previous tap, and more than the last window before the note.
        let early = causes(&[
            (0.0, 100.0, 100.0, false, false),
            (960.0, 100.0, 100.0, true, false),
            (1000.0, 300.0, 100.0, false, false),
            (1140.0, 300.0, 100.0, false, true),
            (1200.0, 300.0, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ]);
        assert_eq!(early, [(1, Cause::EarlyTap)]);
    }

    #[test]
    fn a_key_held_since_the_previous_note_is_a_stuck_key() {
        let frames = [
            (0.0, 100.0, 100.0, false, false),
            (1000.0, 100.0, 100.0, true, false),
            (1100.0, 300.0, 100.0, true, false),
            (1500.0, 300.0, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ];
        assert_eq!(causes(&frames), [(1, Cause::StuckKey)]);
    }

    #[test]
    fn a_tap_while_the_previous_note_is_pending_is_notelock() {
        let map = MAP.replace("300,100,1300", "300,100,1100");
        let frames = [
            (0.0, 100.0, 100.0, false, false),
            (1040.0, 100.0, 100.0, false, false),
            (1100.0, 300.0, 100.0, true, false),
            (1120.0, 300.0, 100.0, false, false),
            (1600.0, 300.0, 300.0, true, false),
            (1900.0, 300.0, 300.0, false, false),
        ];
        let found = causes_on(&map, &frames, Mods::default().with_classic());
        assert_eq!(found, [(0, Cause::NoTap), (1, Cause::NoteLock)]);

        // osu!lazer lets the second note go through and misses the first one, for the same input.
        let under = |ruleset| causes_under(Some(ruleset), &map, &frames, Mods::default());
        assert_eq!(under(Ruleset::Lazer), [(0, Cause::NoTap)]);
        assert_eq!(under(Ruleset::Stable), [(0, Cause::NoTap), (1, Cause::NoteLock)]);
    }
}
