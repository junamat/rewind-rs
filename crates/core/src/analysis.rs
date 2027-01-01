//! Explains why each note was missed, and measures how the player aims.
//!
//! First, every tap of the play is paired with the note that it was probably meant for. Then each miss
//! gets its cause from where the cursor was around its tap, and from how far off the tap was.
//!
//! Aim is judged relative to the movement towards a note. Going past it is overaim, stopping short
//! of it is underaim, and drifting off the line is a sideways error.

use crate::math::Vec2;
use crate::playable::{HitObject, Playable};
use crate::replay::Replay;
use crate::sim::{Judgement, Outcome, Part, Press, PressTarget, Rules, Side, Simulation};
use std::ops::Range;

/// The cost of leaving a note without a tap, or a tap without a note, when they are paired. Like the
/// rest of the times here, in real milliseconds.
const NO_TAP: f64 = 150.0;
const SPARE_TAP: f64 = 100.0;
/// The cost of a tap that reached another note.
const OTHER_NOTE: f64 = 10.0;
/// Taps this far outside of the hit window still count as an attempt.
const OUTSIDE: f64 = 100.0;
/// The rhythm of the player comes from this many taps, no older than `RHYTHM_AGE`.
const RHYTHM: usize = 8;
const RHYTHM_AGE: f64 = 3000.0;
/// How far from the centre, in circle radii, the cursor only grazed a note.
const GRAZED: f32 = 0.7;
/// The cursor has to stay on a note for this long to count as being there.
const STAY: f64 = 8.0;
/// How long before and after a tap to look for the cursor on the note.
const AROUND_TAP: f64 = 50.0;
/// How long before and after a note and its tap the cursor is aiming at it.
const ATTEMPT: f64 = 100.0;
/// How far back to look when the direction has to come from the movement of the cursor.
const MOVEMENT: f64 = 40.0;
/// How long before a tap the cursor may have landed on the note that it bounced off.
const LANDED: f64 = 120.0;
/// The notes that a jump leads to are this close in time, and this close in circle radii.
const GROUP: f64 = 500.0;
const STACKED: f32 = 0.7;
/// The cursor may already be on a wrong note this long before the one that it should be on, and a wrong
/// note is less than `AHEAD` after it.
const TOO_SOON: f64 = 30.0;
const AHEAD: f64 = 700.0;
/// The cursor goes through a note without stopping if it keeps this much of the speed it has around it.
/// In real plays, about 95% of the notes in spaced streams are above this and 90% or more of the jumps below.
const FLOW: f32 = 0.4;
/// A stream has at least this many notes.
const STREAM: usize = 5;
/// The map goes on ahead with turns of up to these degrees. Squares turn by 90, and not all of them are exact.
const TURN: f32 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cause {
    /// The cursor went past the note.
    Overaim,
    /// The cursor stopped short of the note.
    Underaim,
    /// The cursor was off to one side of the movement.
    Sideways,
    /// The cursor had already left for the next note. Flowing through a stream it is overaim.
    EarlyAim,
    /// The cursor was still on its way to the note. Flowing through a stream it is underaim.
    LateAim,
    /// The cursor landed on the note, bounced out of it and came back, with the tap while it was out.
    Rebound,
    /// The player went to a later note, tapped there and came back.
    WrongNote,
    /// No key was pressed for the note.
    NoTap,
    EarlyTap,
    LateTap,
    /// The tap was good, but an earlier note still blocked this one.
    NoteLock,
    /// A tap that was not meant for any note.
    ExtraTap,
    /// A key was still down from an earlier note.
    StuckKey,
}

impl Cause {
    pub const ALL: [Cause; 13] = [
        Cause::Overaim,
        Cause::Underaim,
        Cause::Sideways,
        Cause::EarlyAim,
        Cause::LateAim,
        Cause::Rebound,
        Cause::WrongNote,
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
            Cause::Rebound => "rebound",
            Cause::WrongNote => "wrong note",
            Cause::NoTap => "no tap",
            Cause::EarlyTap => "early tap",
            Cause::LateTap => "late tap",
            Cause::NoteLock => "notelock",
            Cause::ExtraTap => "extra tap",
            Cause::StuckKey => "stuck key",
        }
    }

    pub fn is_aim(self) -> bool {
        matches!(
            self,
            Cause::Overaim
                | Cause::Underaim
                | Cause::Sideways
                | Cause::EarlyAim
                | Cause::LateAim
                | Cause::Rebound
                | Cause::WrongNote
        )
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
    /// An earlier note that was not tapped, so the next ones were hit with the taps of others.
    Untapped(usize),
    /// A mistimed tap for an earlier note, with the same effect. The real milliseconds are negative
    /// when it was early.
    Mistimed {
        object: usize,
        press: usize,
        by: f64,
    },
    /// The same, when that tap failed for any other reason.
    Started {
        object: usize,
        press: usize,
    },
    /// The press that stayed down.
    Held(usize),
    /// The later note that was tapped first.
    Instead(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Miss {
    pub object: usize,
    /// When the game registered the miss.
    pub time: f64,
    pub cause: Cause,
    /// The tap that was meant for this note, if there was one, even if it was on another one.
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
            (Cause::Rebound, Detail::Distance(_)) => format!("bounced off note {}", number(self.object)),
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
            (_, Detail::Untapped(object)) => format!("note {} was not tapped", number(object)),
            (_, Detail::Mistimed { object, by, .. }) => {
                let side = if by < 0.0 { "early" } else { "late" };
                format!("note {} was tapped {:.0} ms {side}", number(object), by.abs())
            }
            (_, Detail::Started { object, .. }) => {
                let note = number(object);
                match self.cause {
                    Cause::Overaim => format!("went past note {note}"),
                    Cause::Underaim => format!("stopped short of note {note}"),
                    Cause::Sideways => format!("went to the side of note {note}"),
                    Cause::EarlyAim => format!("left note {note} before its tap"),
                    Cause::LateAim => format!("got to note {note} after its tap"),
                    Cause::Rebound => format!("bounced off note {note}"),
                    _ => format!("note {note} was blocked"),
                }
            }
            (_, Detail::Held(press)) => match sim.presses[press].target {
                PressTarget::Judged(object) => {
                    format!("{} held since note {}", key(sim.presses[press].side), number(object))
                }
                _ => format!("{} held since before", key(sim.presses[press].side)),
            },
            (_, Detail::Instead(object)) => format!("tapped note {} instead", number(object)),
            (Cause::NoTap, Detail::Nothing) if self.aim.along.hypot(self.aim.across) <= 1.0 => {
                "on the note, no key pressed".into()
            }
            (Cause::NoTap, Detail::Nothing) => "no key pressed".into(),
            (_, Detail::Nothing) => "something else took the tap".into(),
        }
    }

    /// The same as [`Miss::sentence`] when there is only room for a number.
    pub fn figure(&self, map: &Playable, sim: &Simulation) -> String {
        match (self.cause, self.detail) {
            (_, Detail::Distance(d)) => format!("{:.0}%", d * 100.0),
            (Cause::EarlyTap, Detail::Time(t)) => format!("−{t:.0} ms"),
            (Cause::LateTap, Detail::Time(t)) => format!("+{t:.0} ms"),
            (_, Detail::Time(t)) => format!("{t:.0} ms"),
            (_, Detail::Mistimed { by, .. }) => format!("{}{:.0} ms", if by < 0.0 { "−" } else { "+" }, by.abs()),
            (
                _,
                Detail::Pending(object)
                | Detail::Untapped(object)
                | Detail::Started { object, .. }
                | Detail::Instead(object),
            ) => format!("note {}", map.objects[object].combo_number),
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
        let judged: Vec<&Judgement> = sim.judgements.iter().filter(|j| is_note(map, j)).collect();
        let mut context = Context { map, replay, sim, rules, taps: Vec::new() };
        context.taps = context.pair_taps(&judged);
        let missed = judged.iter().filter(|j| !j.outcome.is_hit());
        let misses: Vec<Miss> = missed.map(|j| context.explain(j)).collect();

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
    /// The tap that was probably meant for each object, whatever the game did with it.
    taps: Vec<Option<usize>>,
}

/// The cheapest ways of pairing all the notes up to one with the taps before `first`, and then with one
/// more each time.
struct Row {
    first: usize,
    costs: Vec<f64>,
    steps: Vec<Step>,
}

#[derive(Clone, Copy)]
enum Step {
    SkipNote,
    SkipTap,
    Pair,
}

impl Row {
    /// The cost with the taps before `end`. The ones that are out of reach are left without a note.
    fn cost(&self, end: usize) -> f64 {
        let last = (end - self.first).min(self.costs.len() - 1);
        self.costs[last] + (end - self.first - last) as f64 * SPARE_TAP
    }
}

impl Context<'_> {
    /// Pairs the taps of the play with its notes, in order and as close as possible to the rhythm.
    fn pair_taps(&self, judged: &[&Judgement]) -> Vec<Option<usize>> {
        let mut notes = judged.to_vec();
        notes.sort_by_key(|j| j.object);
        let hits = notes.iter().filter(|j| j.outcome.is_hit());
        let offsets: Vec<f64> = hits.filter_map(|j| Some(self.offset(j.object, j.press?))).collect();
        // The first time only the habit of the player is known, and with it, the rhythm of each moment.
        let habit = if offsets.len() >= 20 { median(offsets) } else { 0.0 };
        let taps = self.pair_around(&notes, |_| habit);
        self.pair_around(&notes, |i| self.rhythm(&taps, i).unwrap_or(habit))
    }

    fn pair_around(&self, notes: &[&Judgement], rhythm: impl Fn(usize) -> f64) -> Vec<Option<usize>> {
        let (presses, rate) = (&self.sim.presses, self.rules.rate);
        let reach = self.rules.windows.meh + OUTSIDE * rate;
        let mut rows = vec![Row { first: 0, costs: vec![0.0], steps: vec![Step::SkipTap] }];
        for j in notes {
            let (note, before) = (self.map.objects[j.object].time, &rows[rows.len() - 1]);
            let expected = rhythm(j.object);
            let first = presses.partition_point(|p| p.time < note - reach).max(before.first);
            let end = presses.partition_point(|p| p.time <= note + reach).max(first);
            let mut row = Row { first, costs: Vec::new(), steps: Vec::new() };
            for tap in first..=end {
                let mut best = (before.cost(tap) + NO_TAP, Step::SkipNote);
                let mut consider = |cost: f64, step: Step| {
                    if cost < best.0 {
                        best = (cost, step);
                    }
                };
                if let Some(p) = tap.checked_sub(1).filter(|p| *p >= first) {
                    consider(row.costs[p - first] + SPARE_TAP, Step::SkipTap);
                    if self.could_be_for(j.object, p) {
                        let other = matches!(presses[p].target, PressTarget::Judged(o) if o != j.object);
                        let error = (self.offset(j.object, p) - expected).abs();
                        consider(before.cost(p) + error + if other { OTHER_NOTE } else { 0.0 }, Step::Pair);
                    }
                }
                row.costs.push(best.0);
                row.steps.push(best.1);
            }
            rows.push(row);
        }

        let mut taps = vec![None; self.map.objects.len()];
        let (mut n, mut end) = (notes.len(), presses.len());
        while n > 0 {
            let row = &rows[n];
            end = end.min(row.first + row.steps.len() - 1);
            match row.steps[end - row.first] {
                Step::SkipNote => n -= 1,
                Step::SkipTap => end -= 1,
                Step::Pair => {
                    (n, end) = (n - 1, end - 1);
                    taps[notes[n].object] = Some(end);
                }
            }
        }
        taps
    }

    /// Whether a tap close to a note may have been meant for it.
    fn could_be_for(&self, i: usize, p: usize) -> bool {
        let (press, meh) = (&self.sim.presses[p], self.rules.windows.meh);
        let offset = press.time - self.map.objects[i].time;
        let is_free = !matches!(press.target, PressTarget::Judged(_));
        if offset < -meh {
            is_free || press.target == PressTarget::Judged(i)
        } else {
            offset <= meh || is_free || self.is_inside(i, press.pos)
        }
    }

    /// How late the player was tapping just before a note, or early if it is negative.
    fn rhythm(&self, taps: &[Option<usize>], i: usize) -> Option<f64> {
        let since = self.map.objects[i].time - RHYTHM_AGE * self.rules.rate;
        let recent = (0..i).rev().take(RHYTHM * 2).take_while(|n| self.map.objects[*n].time > since);
        let offsets: Vec<f64> = recent.filter_map(|n| Some(self.offset(n, taps[n]?))).take(RHYTHM).collect();
        (offsets.len() >= RHYTHM / 2).then(|| median(offsets))
    }

    /// Real milliseconds from a note to a tap.
    fn offset(&self, i: usize, p: usize) -> f64 {
        (self.sim.presses[p].time - self.map.objects[i].time) / self.rules.rate
    }

    fn explain(&self, j: &Judgement) -> Miss {
        let i = j.object;
        let note = &self.map.objects[i];
        let instead = self.wrong_note(i);
        // A tap that caused the miss belongs to it, whatever it was meant for.
        let press = instead.map(|(_, press)| press).or(j.press).or(self.taps[i]);
        let (time, cursor) = match press {
            Some(p) => (self.sim.presses[p].time, self.sim.presses[p].pos),
            None => (note.time, self.replay.cursor_at(note.time).unwrap_or(note.pos)),
        };
        let (mut cursor, mut aim) = (cursor, self.aim_error(i, cursor, time));
        let (cause, detail) = match press {
            _ if let Some((other, _)) = instead => (Cause::WrongNote, Some(Detail::Instead(other))),
            Some(p) if j.press.is_some() => (self.explain_bad_hit(i, p), None),
            Some(p) => self.explain_tap(j, p),
            None if self.stuck_key(i).is_some() => (Cause::StuckKey, None),
            None => (Cause::NoTap, None),
        };
        let detail = detail.unwrap_or_else(|| self.detail(i, cause, press, aim));
        // The aim that failed was the one at the earlier note.
        if let Detail::Started { object, press } = detail
            && cause.is_aim()
        {
            let press = &self.sim.presses[press];
            (cursor, aim) = (press.pos, self.aim_error(object, press.pos, press.time));
        }
        Miss { object: i, time: j.time, cause, press, cursor, aim, detail }
    }

    fn detail(&self, i: usize, cause: Cause, press: Option<usize>, aim: AimError) -> Detail {
        let note = self.map.objects[i].time;
        let presses = &self.sim.presses;
        let rate = self.rules.rate;
        let since = |from: f64| press.map_or(Detail::Nothing, |p| Detail::Time((presses[p].time - from).abs() / rate));
        match cause {
            Cause::Overaim | Cause::Underaim | Cause::Sideways | Cause::Rebound => {
                Detail::Distance((aim.along.hypot(aim.across) - 1.0).max(0.0))
            }
            Cause::EarlyAim => self.crossing(i, press, -1.0).map_or(Detail::Nothing, since),
            Cause::LateAim => self.crossing(i, press, 1.0).map_or(Detail::Nothing, since),
            Cause::EarlyTap | Cause::LateTap => since(note),
            Cause::ExtraTap => press.and_then(|p| p.checked_sub(1)).map_or(Detail::Nothing, |p| since(presses[p].time)),
            Cause::NoteLock => {
                let tap = press.map_or(note, |p| presses[p].time);
                let pending = |j: &&Judgement| j.object < i && j.time > tap && is_note(self.map, j);
                let blocker = self.sim.judgements.iter().filter(pending).map(|j| j.object).max();
                blocker.map_or(Detail::Nothing, Detail::Pending)
            }
            Cause::StuckKey => self.stuck_key(i).map_or(Detail::Nothing, Detail::Held),
            Cause::NoTap | Cause::WrongNote => Detail::Nothing,
        }
    }

    /// When the cursor was on the note closest to the tap, looking back or ahead in small steps.
    fn crossing(&self, i: usize, press: Option<usize>, step: f64) -> Option<f64> {
        let tap = self.sim.presses[press?].time;
        let steps = (AROUND_TAP * self.rules.rate).ceil() as usize;
        (0..=steps).map(|n| tap + n as f64 * step).find(|t| self.is_on(i, *t))
    }

    /// The later note that the player went to instead of this one before coming back, and the tap there.
    fn wrong_note(&self, i: usize) -> Option<(usize, usize)> {
        let previous = i.checked_sub(1)?;
        let is_hit = |j: &Judgement| j.object == previous && j.outcome.is_hit() && is_note(self.map, j);
        if !self.sim.judgements.iter().any(is_hit) {
            return None;
        }
        let later = i + 1..(i + 4).min(self.map.objects.len());
        later.filter(|q| self.is_apart(i, *q) && !self.is_flow(i, *q)).find_map(|q| Some((q, self.tap_at(i, q)?)))
    }

    /// Whether only going to the later note `q` explains being on it at the time of `i`, and not the way
    /// to `i` or any other note.
    fn is_apart(&self, i: usize, q: usize) -> bool {
        let objects = &self.map.objects;
        let (note, other, previous) = (&objects[i], &objects[q], &objects[i - 1]);
        let near = |a: Vec2, b: Vec2, radii: f32| a.distance(b) <= self.map.radius * radii;
        let ahead = (other.time - note.time) / self.rules.rate;
        let (from, way) = (previous.end_pos(), note.pos - previous.end_pos());
        let along = (other.pos - from).dot(way) / way.length_sq().max(1.0);
        !other.is_spinner()
            && ahead > 0.0
            && ahead < AHEAD
            && !near(other.pos, note.pos, 1.2)
            && !near(other.pos, from + way * along.clamp(0.0, 1.0), 1.2)
            && !objects[i.saturating_sub(3)..i].iter().any(|o| !o.is_spinner() && near(o.end_pos(), other.pos, 1.5))
            && !objects[i + 1..q].iter().any(|o| !o.is_spinner() && near(o.pos, other.pos, 1.5))
            && !(i + 1..(i + 6).min(objects.len())).any(|n| n != q && near(objects[n].pos, note.pos, 1.5))
    }

    /// Whether the later note `q` is where a stream through `i` goes on to. Being on it too soon is not
    /// following the stream well, and not going to another note.
    fn is_flow(&self, i: usize, q: usize) -> bool {
        let objects = &self.map.objects;
        let (previous, note, other) = (&objects[i - 1], &objects[i], &objects[q]);
        let (before, after) = (note.time - previous.time, other.time - note.time);
        let way = note.pos - previous.end_pos();
        way.length() <= self.map.radius * 1.5
            && (before - after).abs() <= before.max(after) * 0.1
            && way.dot(other.pos - note.pos) > 0.0
    }

    /// The tap on the later note `q` while it was the turn of `i`, if the cursor came back from there.
    fn tap_at(&self, i: usize, q: usize) -> Option<usize> {
        let (previous, note, other) = (&self.map.objects[i - 1], &self.map.objects[i], &self.map.objects[q]);
        let (presses, rate, radius) = (&self.sim.presses, self.rules.rate, self.map.radius);
        let only_on = |on: usize, off: usize, t: f64| self.is_on(on, t) && !self.is_on(off, t);
        // When the cursor got to one of the two notes, if it stayed there.
        let arrival = |on: usize, off: usize, from: f64, to: f64| {
            let mut times = each_millisecond(from, to).filter(|t| only_on(on, off, *t));
            let first = times.next()?;
            ((1 + times.count()) as f64 / rate >= STAY).then_some(first)
        };
        let from = note.time - TOO_SOON * rate;
        let there = arrival(q, i, from, (note.time + other.time) * 0.5)?;
        let turn = (note.time + self.map.objects[self.neighbours(i).1?].time) * 0.5;
        let first = presses.partition_point(|p| p.time < from);
        let on_other = |p: &Press| self.is_inside(q, p.pos) && !self.is_inside(i, p.pos);
        let tap = first + presses[first..].iter().take_while(|p| p.time < turn).position(on_other)?;
        // After being on the note, it is leaving it too soon.
        let was_on = previous.end_pos().distance(note.pos) >= radius * 1.2
            && each_millisecond(previous.time, there).any(|t| self.is_on(i, t));
        let back = arrival(i, q, there, other.time + 150.0 * rate)?;
        (!was_on && back <= other.time + self.rules.windows.great).then_some(tap)
    }

    /// A tap that reached the note, but so far from its time that it was a miss.
    fn explain_bad_hit(&self, i: usize, p: usize) -> Cause {
        if self.sim.presses[p].time > self.map.objects[i].time {
            Cause::LateTap
        } else if self.taps[i] == Some(p) {
            Cause::EarlyTap
        } else {
            Cause::ExtraTap
        }
    }

    fn explain_tap(&self, j: &Judgement, p: usize) -> (Cause, Option<Detail>) {
        let (i, press) = (j.object, &self.sim.presses[p]);
        if press.target == PressTarget::Blocked(i) {
            return (Cause::NoteLock, None);
        }
        if !self.is_inside(i, press.pos) {
            return (self.explain_outside(i, p), None);
        }
        let offset = press.time - self.map.objects[i].time;
        if offset.abs() > self.rules.windows.meh || j.time < press.time {
            return (if offset > 0.0 { Cause::LateTap } else { Cause::EarlyTap }, None);
        }
        match press.target {
            PressTarget::Judged(taker) => self.explain_taken(taker),
            // It went to a slider that was still pending.
            _ => (Cause::NoteLock, None),
        }
    }

    /// A tap for a note with the cursor off it. Either of them could be to blame.
    fn explain_outside(&self, i: usize, p: usize) -> Cause {
        if self.is_rebound(i, p) {
            return Cause::Rebound;
        }
        let press = &self.sim.presses[p];
        let (note, windows, rate) = (&self.map.objects[i], self.rules.windows, self.rules.rate);
        let aim = self.aim_error(i, press.pos, press.time);
        let mistimed = if press.time > note.time { Cause::LateTap } else { Cause::EarlyTap };
        if (press.time - note.time).abs() > windows.meh {
            return mistimed;
        }
        let (previous, next) = self.neighbours(i);
        let halfway = |other: usize| (self.map.objects[other].time + note.time) * 0.5;
        let start = previous.map_or(f64::MIN, halfway);
        let end = next.map_or(f64::MAX, halfway);

        let closest = self.closest(i, press.time, start, end);
        let depth = closest.distance(note.pos) / self.map.radius;
        let grazed = depth > GRAZED;
        let around = AROUND_TAP * rate;
        let was_on = self.time_on(i, (press.time - around).max(start).min(press.time), press.time) >= STAY;
        let will_be_on = self.time_on(i, press.time, (press.time + around).min(end).max(press.time)) >= STAY;
        if was_on && will_be_on && !grazed {
            return geometric_cause(aim);
        }
        // Better aim would have been enough for this tap.
        let aim_is_to_blame = grazed && press.pos.distance(closest) <= self.map.radius;
        if !aim_is_to_blame
            && (press.time - note.time).abs() > windows.great
            && self.time_on(i, note.time - windows.great, note.time + windows.great) >= STAY
            && self.is_on_time(i, start, end)
        {
            return mistimed;
        }
        if grazed && depth <= 1.0 {
            return geometric_cause(aim);
        }
        if will_be_on && !was_on {
            return match self.is_approaching(i, press.time, previous) {
                true if self.flows_to(i) => Cause::Underaim,
                true => Cause::LateAim,
                false => geometric_cause(aim),
            };
        }
        if was_on && self.is_leaving(i, press, next) {
            return if self.flows_from(i) { Cause::Overaim } else { Cause::EarlyAim };
        }
        geometric_cause(aim)
    }

    /// Whether the flow of a stream led the cursor to a note. Being late is then the same as stopping short.
    fn flows_to(&self, i: usize) -> bool {
        self.stream(i).is_some_and(|s| s.start < i)
    }

    /// Whether the flow of a stream leads on from a note. Being early is then the same as going too far.
    fn flows_from(&self, i: usize) -> bool {
        self.stream(i).is_some_and(|s| s.start < i && i + 1 < s.end)
    }

    /// The notes of the stream that a note belongs to, if the player flowed through it.
    fn stream(&self, i: usize) -> Option<Range<usize>> {
        let objects = &self.map.objects;
        let gap = |n: usize| objects[n + 1].time - objects[n].time;
        // Only its last note can be a slider.
        let is_linked = |n: usize| is_circle(&objects[n]) && !objects[n + 1].is_spinner() && gap(n) > 0.0;
        let run = |rhythm: f64| {
            let follows = |n: &usize| is_linked(*n) && (gap(*n) - rhythm).abs() <= rhythm * 0.1;
            let start = i - (0..i).rev().take_while(follows).count();
            let end = i + 1 + (i..objects.len() - 1).take_while(follows).count();
            Some(start..end).filter(|run| run.len() >= STREAM && self.is_stream(run))
        };
        // At a change of rhythm, the stream that leads to the note comes first.
        let before = i.checked_sub(1).and_then(|n| run(gap(n)));
        before.or_else(|| (i + 1 < objects.len()).then(|| run(gap(i))).flatten())
    }

    /// Whether notes with the same rhythm are a stream and not jumps. Neither their speed nor their spacing
    /// tell them apart, and the tempo of the map may be half or double. But in most of a stream the map goes
    /// on ahead, the player alternates the keys and the cursor does not stop at the notes.
    fn is_stream(&self, run: &Range<usize>) -> bool {
        let objects = &self.map.objects;
        let way = |n: usize| (objects[n + 1].pos - objects[n].pos).direction();
        let goes_on = |n: &usize| Some(way(n - 1)?.dot(way(*n)?) > TURN.to_radians().cos());
        let inner = run.start + 1..run.end - 1;
        let ahead = inner.clone().filter(|n| goes_on(n) == Some(true)).count();
        let side = |n: usize| self.taps[n].map(|p| self.sim.presses[p].side);
        let pairs = (run.start..run.end - 1).filter_map(|n| Some(side(n)? != side(n + 1)?));
        let (alternated, repeated): (Vec<bool>, Vec<bool>) = pairs.partition(|changes| *changes);
        ahead * 2 > inner.len()
            && alternated.len() > repeated.len()
            && inner.clone().filter(|n| self.goes_through(*n)).count() * 2 > inner.len()
    }

    /// Whether the cursor went by a note, between the ones before and after it, without stopping there.
    fn goes_through(&self, i: usize) -> bool {
        let [previous, note, next] = [i - 1, i, i + 1].map(|n| self.map.objects[n].time);
        let step = 4.0 * self.rules.rate;
        let count = ((next - previous) / step) as usize;
        let time = |n: usize| previous + n as f64 * step;
        let speed = |t: f64| self.cursor(t - 2.0 * step).distance(self.cursor(t + 2.0 * step));
        let speeds: Vec<f32> = (0..=count).map(|n| speed(time(n))).collect();
        let fastest = |speeds: &[f32]| speeds.iter().copied().fold(0.0, f32::max);
        let (start, end) = ((previous + note) * 0.5, (note + next) * 0.5);
        // A stop is slower than the movement at both sides of it. Being slower only than one is a change of
        // spacing.
        (0..=count).filter(|n| (start..=end).contains(&time(*n))).all(|n| {
            let around = fastest(&speeds[..=n]).min(fastest(&speeds[n..]));
            around > 0.0 && speeds[n] >= around * FLOW
        })
    }

    /// Whether the cursor was out of a note at its tap only because it bounced off it.
    fn is_rebound(&self, i: usize, p: usize) -> bool {
        let (press, rate) = (&self.sim.presses[p], self.rules.rate);
        if self.is_inside(i, press.pos) || (press.time - self.map.objects[i].time).abs() > self.rules.windows.meh {
            return false;
        }
        let Some(since) = self.could_land(i, press.pos) else { return false };
        let landed = self.time_on(i, since.max(press.time - LANDED * rate), press.time) >= STAY;
        landed && self.time_on(i, press.time, press.time + AROUND_TAP * rate) >= STAY
    }

    /// Since when the cursor could be landing on a note to bounce off it towards `out`. Without a stop
    /// there is nothing to bounce off: wiggles, streams and curved sliders are played in one movement.
    fn could_land(&self, i: usize, out: Vec2) -> Option<f64> {
        let (note, earlier) = (&self.map.objects[i], &self.map.objects[..i]);
        let (radius, rate) = (self.map.radius, self.rules.rate);
        let previous = earlier.last()?;
        if let Some(slider) = previous.slider() {
            let reach = (1..=20).map(|n| slider.path.position_at(n as f64 / 20.0).length()).fold(0.0, f32::max);
            let is_straight = slider.path.distance() as f32 <= reach * 1.15;
            let has_stop = reach < radius || is_straight && note.time - previous.time >= 100.0 * rate;
            return (has_stop && previous.end_pos().distance(note.pos) <= radius).then_some(previous.time);
        }
        // The jump that led to this note and the ones stacked with it.
        let mut recent = earlier.iter().rev().take_while(|o| !o.is_spinner() && o.time > note.time - GROUP * rate);
        let stacked = recent.position(|o| o.end_pos().distance(note.pos) > radius * STACKED)?;
        let from = earlier[i - 1 - stacked].end_pos();
        if stacked == 0 || from.distance(note.pos) <= radius * 2.0 {
            return None;
        }
        let goes_back = (out - note.pos).direction()?.dot((note.pos - from).direction()?) <= -0.5;
        goes_back.then_some(earlier[i - stacked].time - 60.0 * rate)
    }

    /// The tap was good, but it went to an earlier note that was still pending under the cursor. Each
    /// note may have been hit with the tap of the next one, so the mistake is where that starts.
    fn explain_taken(&self, taker: usize) -> (Cause, Option<Detail>) {
        let mut first = taker;
        while let Some(p) = self.taps[first]
            && let PressTarget::Judged(earlier) = self.sim.presses[p].target
            && earlier < first
        {
            first = earlier;
        }
        let untapped = (Cause::NoTap, Some(Detail::Untapped(first)));
        let Some(press) = self.taps[first] else {
            return self.stuck_key(first).map_or(untapped, |held| (Cause::StuckKey, Some(Detail::Held(held))));
        };
        let (windows, rate) = (self.rules.windows, self.rules.rate);
        let (great, by) = (windows.great / rate, self.offset(first, press));
        let usual = self.rhythm(&self.taps, first).unwrap_or(0.0);
        let mistimed = if by < 0.0 { Cause::EarlyTap } else { Cause::LateTap };
        let cause = if self.is_rebound(first, press) {
            Cause::Rebound
        } else if by < -windows.meh / rate {
            // So early that it was not for that note.
            return untapped;
        } else if by.abs() > great && (by - usual) * by.signum() > great {
            mistimed
        } else if self.is_inside(first, self.sim.presses[press].pos) {
            if by > windows.meh / rate { mistimed } else { Cause::NoteLock }
        } else {
            self.explain_outside(first, press)
        };
        let detail = match cause {
            Cause::EarlyTap | Cause::LateTap => Detail::Mistimed { object: first, press, by },
            _ => Detail::Started { object: first, press },
        };
        (cause, Some(detail))
    }

    /// The closest notes before and after one that are not at the same time.
    fn neighbours(&self, i: usize) -> (Option<usize>, Option<usize>) {
        let objects = &self.map.objects;
        let previous = (0..i).rev().find(|n| !objects[*n].is_spinner() && objects[*n].time < objects[i].time);
        let next = (i + 1..objects.len()).find(|n| !objects[*n].is_spinner() && objects[*n].time > objects[i].time);
        (previous, next)
    }

    fn cursor(&self, time: f64) -> Vec2 {
        self.replay.cursor_at(time).unwrap_or(Vec2::ZERO)
    }

    fn is_inside(&self, i: usize, cursor: Vec2) -> bool {
        cursor.distance(self.map.objects[i].pos) <= self.map.radius
    }

    fn is_on(&self, i: usize, time: f64) -> bool {
        self.is_inside(i, self.cursor(time))
    }

    /// Real milliseconds that the cursor spent on a note.
    fn time_on(&self, i: usize, from: f64, to: f64) -> f64 {
        each_millisecond(from, to).filter(|t| self.is_on(i, *t)).count() as f64 / self.rules.rate
    }

    /// Where the cursor was closest to the centre of a note while aiming at it.
    fn closest(&self, i: usize, tap: f64, start: f64, end: f64) -> Vec2 {
        let (note, attempt) = (&self.map.objects[i], ATTEMPT * self.rules.rate);
        let from = start.max(tap.min(note.time) - attempt);
        let to = end.min(tap.max(note.time) + attempt);
        let positions = each_millisecond(from, to).map(|t| self.cursor(t));
        positions.min_by(|a, b| a.distance(note.pos).total_cmp(&b.distance(note.pos))).unwrap_or(note.pos)
    }

    /// Whether the cursor was on a note, and not on the way to another one, when a 300 was possible.
    fn is_on_time(&self, i: usize, start: f64, end: f64) -> bool {
        let (note, great) = (self.map.objects[i].time, self.rules.windows.great);
        each_millisecond(start.max(note - great), end.min(note + great)).any(|t| self.is_on(i, t))
    }

    /// Whether the cursor was still moving towards a note, at half the speed that it needed or more.
    fn is_approaching(&self, i: usize, time: f64, previous: Option<usize>) -> bool {
        let (note, rate) = (&self.map.objects[i], self.rules.rate);
        let distance = |t: f64| self.cursor(t).distance(note.pos) as f64;
        let speed = (distance(time - 8.0 * rate) - distance(time + 8.0 * rate)) / 16.0;
        let needed = previous
            .map(|p| &self.map.objects[p])
            .map_or(0.0, |p| p.end_pos().distance(note.pos) as f64 / ((note.time - p.time) / rate).max(1.0));
        speed >= needed * 0.5
    }

    /// Whether the cursor was off a note because it was going to the next one. When both movements go
    /// about the same way, being ahead is plain overaim.
    fn is_leaving(&self, i: usize, press: &Press, next: Option<usize>) -> bool {
        let note = &self.map.objects[i];
        let away = (press.pos - note.pos).direction().unwrap_or_default();
        let along = |direction: Option<Vec2>| direction.map_or(0.0, |d| d.dot(away));
        let to_next = along(next.and_then(|n| (self.map.objects[n].pos - note.pos).direction()));
        to_next > 0.7 && to_next > along(self.approach(i, press.time)) + 0.3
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

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn each_millisecond(from: f64, to: f64) -> impl Iterator<Item = f64> {
    (0..=(to - from).max(0.0) as usize).map(move |n| from + n as f64)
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
    fn nothing_counts_after_the_play_is_failed() {
        let map = Playable::new(&Beatmap::parse(MAP.as_bytes()).unwrap(), &Mods::default());
        let still = [(0.0, 0.0, 0.0, false, false), (1900.0, 0.0, 0.0, false, false)];
        let mut replay = replay(&still, Mods::default());
        let missed = |replay: &Replay| {
            let rules = Rules::new(&map, &replay.mods, replay);
            let sim = simulate(&map, replay, rules);
            (Analysis::new(&map, replay, &sim, &rules).misses.len(), sim.reached)
        };
        assert_eq!(missed(&replay), (3, 3));
        replay.statistics.insert("miss".into(), 2);
        assert_eq!(missed(&replay), (2, 2));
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

    /// The cause of the miss at the note `missed` of `count`, 60 px and 100 ms apart. The map goes in each of
    /// the `headings`, in degrees, over and over. The cursor spends `travel` of the time between two notes
    /// moving, and gets to the missed one `delay` notes late.
    fn aimed_with(
        (missed, count): (usize, usize),
        headings: &[f32],
        alternate: bool,
        travel: f64,
        delay: f64,
    ) -> Option<Cause> {
        let mut notes = vec![vec2(40.0, 100.0)];
        for n in 1..count {
            let angle = headings[(n - 1) % headings.len()].to_radians();
            notes.push(notes[n - 1] + vec2(angle.cos(), angle.sin()) * 60.0);
        }
        let mut objects = String::new();
        for (n, note) in notes.iter().enumerate() {
            objects += &format!("{},{},{},{},0\n", note.x, note.y, 1000 + n * 100, if n == 0 { 5 } else { 1 });
        }
        let cursor = |t: f64| {
            let late = delay * (1.0 - (t - missed as f64).abs() / 1.5).max(0.0);
            let t = (t - late).clamp(0.0, count as f64 - 1.001);
            let part = (1.0 - (1.0 - t.fract()) / travel).max(0.0);
            notes[t as usize].lerp(notes[t as usize + 1], part as f32)
        };
        let mut frames = vec![(0.0, 40.0, 100.0, false, false)];
        for t in (900..1000 + count as i32 * 100).step_by(5) {
            let (pos, tap) = (cursor((t as f64 - 1000.0) / 100.0), (t - 1000) / 100);
            let (down, left) = (t >= 1000 && t % 100 < 40, !alternate || tap % 2 == 0);
            frames.push((t as f64, pos.x, pos.y, down && left, down && !left));
        }
        let end = notes[count - 1];
        frames.push((1700.0 + count as f64 * 100.0, end.x, end.y, false, false));
        causes_with(&objects, &frames).into_iter().find(|(n, _)| *n == missed).map(|(_, cause)| cause)
    }

    #[test]
    fn flowing_through_a_stream_early_and_late_aim_are_overaim_and_underaim() {
        let (wavy, zigzag) = ([0.0, 30.0], [0.0, 120.0]);
        assert_eq!(aimed_with((3, 7), &wavy, true, 1.0, 0.7), Some(Cause::Underaim));
        assert_eq!(aimed_with((3, 7), &[0.0, 75.0], true, 1.0, -0.7), Some(Cause::Overaim));
        // Also at its last note, and at a corner of a square one.
        assert_eq!(aimed_with((6, 7), &wavy, true, 1.0, 0.7), Some(Cause::Underaim));
        let corner = [0.0, 0.0, 0.0, 110.0, 110.0, 110.0];
        assert_eq!(aimed_with((3, 7), &corner, true, 1.0, 0.7), Some(Cause::Underaim));
        // With a note only at each corner, a square is one and a triangle is not.
        let (square, triangle) = ([0.0, 90.0, 180.0, 270.0], [0.0, 120.0, 240.0]);
        assert_eq!(aimed_with((3, 7), &square, true, 1.0, 0.7), Some(Cause::Underaim));
        assert_eq!(aimed_with((3, 7), &triangle, true, 1.0, 0.7), Some(Cause::LateAim));
        // Snapping to each note, the moment is what fails.
        assert_eq!(aimed_with((3, 7), &wavy, true, 0.5, 0.35), Some(Cause::LateAim));
        // Neither a few notes, nor tapping them with one key, nor going back at each one is a stream.
        assert_eq!(aimed_with((2, 4), &wavy, true, 1.0, 0.7), Some(Cause::LateAim));
        assert_eq!(aimed_with((3, 7), &wavy, false, 1.0, 0.7), Some(Cause::LateAim));
        assert_eq!(aimed_with((3, 7), &[0.0, 75.0], false, 1.0, -0.7), Some(Cause::EarlyAim));
        assert_eq!(aimed_with((3, 7), &zigzag, true, 1.0, 0.7), Some(Cause::LateAim));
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
            on_note(&[
                (1140.0, false, false),
                (1145.0, false, true),
                (1165.0, false, false),
                (1300.0, false, true),
                (1350.0, false, false),
            ]),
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
    fn a_note_without_a_tap_is_no_tap_wherever_the_cursor_is() {
        assert_eq!(middle(&[(1300.0, 200.0, 100.0, false, false)]), [(1, Cause::NoTap)]);
    }

    #[test]
    fn with_the_cursor_there_on_time_the_tap_is_to_blame() {
        let found = middle(&[
            (1280.0, 300.0, 100.0, false, false),
            (1330.0, 300.0, 100.0, false, false),
            (1350.0, 300.0, 150.0, false, false),
            (1370.0, 300.0, 200.0, false, true),
            (1390.0, 300.0, 250.0, false, false),
        ]);
        assert_eq!(found, [(1, Cause::LateTap)]);
    }

    #[test]
    fn grazing_a_note_is_bad_aim_if_the_tap_was_good_enough() {
        // It gets as close as 0.9 radii, and the tap is 60 ms late.
        let found = middle(&[
            (1290.0, 230.0, 100.0, false, false),
            (1300.0, 267.2, 100.0, false, false),
            (1320.0, 267.2, 100.0, false, false),
            (1340.0, 255.0, 100.0, false, false),
            (1360.0, 255.0, 100.0, false, true),
            (1400.0, 255.0, 100.0, false, false),
        ]);
        assert_eq!(found, [(1, Cause::Underaim)]);
    }

    /// A stream of notes every 100 ms that almost touch, and a tap for each one. These are its offsets.
    /// The tap for the note at `missed` is off the note.
    fn stream(ruleset: Ruleset, offsets: &[Option<f64>], missed: Option<usize>) -> Vec<(String, String)> {
        let times: Vec<f64> = (0..offsets.len()).map(|n| 1000.0 + n as f64 * 100.0).collect();
        let (head, _) = MAP.split_once("100,100,1000").unwrap();
        let x = |n: usize| 100.0 + n as f32 * 10.0;
        let mut map = head.replace("OverallDifficulty:5", "OverallDifficulty:8");
        let mut frames = vec![(0.0, 100.0, 100.0, false, false)];
        for (n, (time, offset)) in times.iter().zip(offsets).enumerate() {
            map += &format!("{},100,{time},{},0,0:0:0:0:\n", x(n), if n == 0 { 5 } else { 1 });
            if let Some(offset) = offset {
                let (left, tap) = (n % 2 == 0, time + offset);
                // The first ones of a mistake are made before the cursor gets to the stream.
                let y = if *offset <= -40.0 || missed == Some(n) { 20.0 } else { 100.0 };
                frames.extend([(tap, x(n), y, left, !left), (tap + 30.0, x(n), y, false, false)]);
            }
        }
        frames.push((times[times.len() - 1] + 700.0, x(times.len() - 1), 100.0, false, false));
        let parsed = Playable::new(&Beatmap::parse(map.as_bytes()).unwrap(), &Mods::default());
        let replay = replay(&frames, Mods::default());
        let rules = Rules::under(ruleset, &parsed, &replay.mods, &replay);
        let sim = simulate(&parsed, &replay, rules);
        let misses = Analysis::new(&parsed, &replay, &sim, &rules).misses;
        misses.iter().map(|m| (m.cause.label().into(), m.sentence(&parsed, &sim, &rules))).collect()
    }

    #[test]
    fn taps_taken_by_earlier_notes_are_explained_by_what_started_it() {
        let good = Some(0.0);
        let say = |ruleset, offsets: &[_], missed, label: &str, sentence: &str| {
            assert_eq!(stream(ruleset, offsets, missed), [(label.to_owned(), sentence.to_owned())]);
        };
        let untapped = [good, good, good, good, good, None, good, good];
        let early = [good, good, good, good, good, Some(-45.0), good, good];
        for ruleset in [Ruleset::Lazer, Ruleset::Stable] {
            assert_eq!(stream(ruleset, &[good; 8], None), []);
            say(ruleset, &early, None, "early tap", "note 6 was tapped 45 ms early");
            // Each note is hit with the tap of the next one, and the last one is left without any.
            say(ruleset, &untapped, None, "no tap", "note 6 was not tapped");
            say(ruleset, &[good; 8], Some(5), "overaim", "went past note 6");
        }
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

    /// The causes on a map with the objects of `MAP` replaced by these lines.
    fn causes_with(objects: &str, frames: &[(f64, f32, f32, bool, bool)]) -> Vec<(usize, Cause)> {
        let (head, _) = MAP.split_once("100,100,1000").unwrap();
        causes_on(&format!("{head}{objects}"), frames, Mods::default())
    }

    /// Jumps to (300,100) for 1300, leaves through `out` and is back just after the tap for 1400 there.
    fn bounce(out: f32) -> Vec<(f64, f32, f32, bool, bool)> {
        vec![
            (0.0, 100.0, 100.0, false, false),
            (1000.0, 100.0, 100.0, true, false),
            (1050.0, 100.0, 100.0, false, false),
            (1290.0, 300.0, 100.0, false, false),
            (1300.0, 300.0, 100.0, false, true),
            (1340.0, 300.0, 100.0, false, false),
            (1390.0, out, 100.0, false, false),
            (1400.0, out, 100.0, true, false),
            (1420.0, 300.0, 100.0, false, false),
            (2400.0, 300.0, 100.0, false, false),
        ]
    }

    #[test]
    fn bouncing_off_stacked_notes_is_a_rebound() {
        let double = "100,100,1000,5,0\n300,100,1300,1,0\n300,100,1400,1,0\n";
        assert_eq!(causes_with(double, &bounce(255.0)), [(2, Cause::Rebound)]);
        // Not when it leaves on the other side, or when the notes are only close, as in a wiggle or a stream.
        assert_eq!(causes_with(double, &bounce(345.0)), [(2, Cause::Overaim)]);
        let wiggle = "100,100,1000,5,0\n330,100,1300,1,0\n300,100,1400,1,0\n";
        assert_eq!(causes_with(wiggle, &bounce(255.0)), [(2, Cause::Overaim)]);
        let stream = "240,100,1200,5,0\n270,100,1300,1,0\n300,100,1400,1,0\n";
        assert!(causes_with(stream, &bounce(255.0)).contains(&(2, Cause::Underaim)));
    }

    #[test]
    fn a_rebound_that_starts_a_chain_explains_the_rest() {
        // The tap for the third note of the stack goes to the one that was missed.
        let (head, _) = MAP.split_once("100,100,1000").unwrap();
        let triple = "100,100,1000,5,0\n300,100,1300,1,0\n300,100,1400,1,0\n300,100,1500,1,0\n";
        let mut frames = bounce(255.0);
        let note = |found: &str, figure: &str| [(found.to_owned(), figure.to_owned())];
        let lone = triple.replace("300,100,1500,1,0\n", "");
        let said = sentences(Ruleset::Lazer, &format!("{head}{lone}"), &frames);
        assert_eq!(said, note("bounced off note 3", "23%"));
        frames.splice(9..9, [(1500.0, 300.0, 100.0, false, true), (1550.0, 300.0, 100.0, false, false)]);
        assert_eq!(causes_with(triple, &frames), [(3, Cause::Rebound)]);
        let said = sentences(Ruleset::Lazer, &format!("{head}{triple}"), &frames);
        assert_eq!(said, note("bounced off note 3", "note 3"));
    }

    #[test]
    fn bouncing_at_the_end_of_a_slider_needs_a_stop() {
        // A slider from (200,100) that ends where the note for 1400 is, left and entered again.
        let run = |slider: &str, start: f64| {
            let objects = format!("200,100,{start},6,0,{slider}\n300,100,1400,1,0\n");
            let frames = [
                (0.0, 200.0, 100.0, false, false),
                (start, 200.0, 100.0, true, false),
                (1350.0, 300.0, 100.0, true, false),
                (1375.0, 300.0, 100.0, false, false),
                (1395.0, 345.0, 100.0, false, false),
                (1400.0, 345.0, 100.0, false, true),
                (1420.0, 300.0, 100.0, false, false),
                (2400.0, 300.0, 100.0, false, false),
            ];
            causes_with(&objects, &frames)
        };
        assert_eq!(run("L|300:100,1,100", 1150.0), [(1, Cause::Rebound)]);
        // A kick slider and a curved one are left in flow.
        assert_eq!(run("L|300:100,1,100", 1310.0), [(1, Cause::Overaim)]);
        assert_eq!(run("P|250:150|300:100,1,157", 1100.0), [(1, Cause::Overaim)]);
    }

    #[test]
    fn tapping_a_later_note_and_coming_back_is_a_wrong_note() {
        let map = MAP.replace("300,300,1600", "300,300,1950");
        // It goes straight to the third note, and then to `then`.
        let run = |then: (f32, f32)| {
            let frames = [
                (0.0, 100.0, 100.0, false, false),
                (1000.0, 100.0, 100.0, true, false),
                (1050.0, 100.0, 100.0, false, false),
                (1280.0, 300.0, 300.0, false, false),
                (1300.0, 300.0, 300.0, false, true),
                (1340.0, 300.0, 300.0, false, false),
                (1400.0, then.0, then.1, false, false),
                (1600.0, then.0, then.1, false, false),
                (1700.0, 300.0, 300.0, false, false),
                (1950.0, 300.0, 300.0, true, false),
                (1990.0, 300.0, 300.0, false, false),
                (2600.0, 300.0, 300.0, false, false),
            ];
            (causes_on(&map, &frames, Mods::default()), sentences(Ruleset::Lazer, &map, &frames))
        };
        let (found, said) = run((300.0, 100.0));
        assert_eq!(found, [(1, Cause::WrongNote)]);
        assert_eq!(said, [("tapped note 3 instead".into(), "note 3".into())]);
        // Skipping the note is bad aim.
        assert_eq!(run((300.0, 300.0)).0, [(1, Cause::Sideways)]);
    }

    #[test]
    fn getting_ahead_of_a_stream_is_not_a_wrong_note() {
        // The notes almost touch. The cursor goes around the second one to the third and comes back.
        let run = |third: &str, around: (f32, f32), on: (f32, f32)| {
            let objects = format!("250,100,1200,5,0\n300,100,1300,1,0\n{third},1,0\n");
            let frames = [
                (0.0, 250.0, 100.0, false, false),
                (1200.0, 250.0, 100.0, true, false),
                (1230.0, 250.0, 100.0, false, false),
                (1250.0, around.0, around.1, false, false),
                (1290.0, on.0, on.1, false, false),
                (1300.0, on.0, on.1, false, true),
                (1340.0, on.0, on.1, false, false),
                (1360.0, 300.0, 100.0, false, false),
                (1440.0, 300.0, 100.0, false, false),
                (2400.0, 300.0, 100.0, false, false),
            ];
            causes_with(&objects, &frames).contains(&(1, Cause::WrongNote))
        };
        assert!(!run("350,100,1400", (300.0, 40.0), (350.0, 100.0)));
        // It is one when the rhythm changes or when the third note is not further ahead.
        assert!(run("350,100,1600", (300.0, 40.0), (350.0, 100.0)));
        assert!(run("285,155,1400", (265.0, 125.0), (285.0, 155.0)));
    }

    #[test]
    fn a_stuck_key_that_starts_a_chain_explains_the_rest() {
        // The same stream without the tap for its sixth note, and the keys of the fifth one until 1620.
        let run = |ruleset, held: bool| {
            let (head, _) = MAP.split_once("100,100,1000").unwrap();
            let mut map = head.replace("OverallDifficulty:5", "OverallDifficulty:8");
            let mut frames = vec![(0.0, 100.0, 100.0, false, false)];
            for n in 0..8 {
                let (time, x) = (1000.0 + n as f64 * 100.0, 100.0 + n as f32 * 10.0);
                map += &format!("{x},100,{time},{},0,0:0:0:0:\n", if n == 0 { 5 } else { 1 });
                let stuck = held && (4..6).contains(&n);
                let left = n % 2 == 0;
                match n {
                    5 => frames.push((time, x, 100.0, stuck, false)),
                    6 if held => frames.extend([(time, x, 100.0, true, true), (time + 30.0, x, 100.0, false, false)]),
                    _ => frames.extend([(time, x, 100.0, left, !left), (time + 30.0, x, 100.0, stuck, false)]),
                }
            }
            frames.push((2400.0, 170.0, 100.0, false, false));
            sentences(ruleset, &map, &frames)
        };
        for ruleset in [Ruleset::Lazer, Ruleset::Stable] {
            assert_eq!(run(ruleset, false), [("note 6 was not tapped".into(), "note 6".into())]);
            assert_eq!(run(ruleset, true), [("K1 held since note 5".into(), "K1".into())]);
        }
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
