//! Running totals of a simulation, so that any moment of the replay can be shown instantly.

use crate::playable::{CheckpointKind, Playable};
use crate::sim::{Outcome, Part, Rules, Simulation};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub great: u32,
    pub ok: u32,
    pub meh: u32,
    pub miss: u32,
    pub ticks_hit: u32,
    pub ticks_missed: u32,
    pub tails_hit: u32,
    pub tails_missed: u32,
    /// Sliders that broke the combo after their head was hit.
    pub slider_breaks: u32,
    pub combo: u32,
    pub max_combo: u32,
    score: u32,
    max_score: u32,
    /// Accumulated hit errors, already divided by the playback rate.
    hits: u32,
    error_sum: f64,
    error_square_sum: f64,
}

impl Totals {
    /// Between 0 and 1. A play with no judgements yet counts as perfect.
    pub fn accuracy(&self) -> f64 {
        if self.max_score == 0 { 1.0 } else { self.score as f64 / self.max_score as f64 }
    }

    /// Accuracy as osu!stable shows it, which only looks at 300s, 100s, 50s and misses.
    pub fn stable_accuracy(&self) -> f64 {
        let total = self.great + self.ok + self.meh + self.miss;
        if total == 0 {
            return 1.0;
        }
        (self.great * 300 + self.ok * 100 + self.meh * 50) as f64 / (total * 300) as f64
    }

    pub fn mean_error(&self) -> Option<f64> {
        (self.hits > 0).then_some(self.error_sum / self.hits as f64)
    }

    pub fn unstable_rate(&self) -> Option<f64> {
        let mean = self.mean_error()?;
        let variance = self.error_square_sum / self.hits as f64 - mean * mean;
        Some(variance.max(0.0).sqrt() * 10.0)
    }
}

/// Totals after each judgement of a simulation.
#[derive(Clone, Debug, Default)]
pub struct Timeline {
    times: Vec<f64>,
    totals: Vec<Totals>,
}

impl Timeline {
    pub fn new(map: &Playable, sim: &Simulation, rules: &Rules) -> Timeline {
        let mut now = Totals::default();
        let breaks = sim.slider_breaks();
        let mut timeline = Timeline::default();
        for (n, j) in sim.judgements.iter().enumerate() {
            let (score, max_score) = match j.outcome {
                Outcome::Great => (300, 300),
                Outcome::Ok => (100, 300),
                Outcome::Meh => (50, 300),
                Outcome::Miss => (0, 300),
                Outcome::TickHit => (30, 30),
                Outcome::TickMiss => (0, 30),
                Outcome::TailHit | Outcome::TailMiss => {
                    let value = if rules.classic_sliders { 10 } else { 150 };
                    (if j.outcome.is_hit() { value } else { 0 }, value)
                }
            };
            now.score += score;
            now.max_score += max_score;
            match j.outcome {
                Outcome::Great => now.great += 1,
                Outcome::Ok => now.ok += 1,
                Outcome::Meh => now.meh += 1,
                Outcome::Miss => now.miss += 1,
                Outcome::TickHit => now.ticks_hit += 1,
                Outcome::TickMiss => now.ticks_missed += 1,
                Outcome::TailHit => now.tails_hit += 1,
                Outcome::TailMiss => now.tails_missed += 1,
            }
            let affects_combo = gives_combo(map, j.object, j.part, rules);
            if j.outcome.breaks_combo() && affects_combo {
                now.combo = 0;
            } else if j.outcome.is_hit() && affects_combo {
                now.combo += 1;
                now.max_combo = now.max_combo.max(now.combo);
            }
            if breaks.binary_search(&n).is_ok() {
                now.slider_breaks += 1;
            }
            if let (Some(offset), true) = (j.offset, j.outcome.is_hit()) {
                let error = offset / rules.rate;
                now.hits += 1;
                now.error_sum += error;
                now.error_square_sum += error * error;
            }
            timeline.times.push(j.time);
            timeline.totals.push(now);
        }
        timeline
    }

    pub fn at(&self, time: f64) -> Totals {
        self.times.partition_point(|&t| t <= time).checked_sub(1).map_or_else(Totals::default, |i| self.totals[i])
    }

    /// The combo that has just been lost, until the next hit starts a new one.
    pub fn lost_combo(&self, time: f64) -> Option<u32> {
        let seen = &self.totals[..self.times.partition_point(|&t| t <= time)];
        let now = seen.last()?;
        (now.combo == 0).then(|| seen.iter().rev().map(|t| t.combo).find(|&c| c > 0)).flatten()
    }

    pub fn last(&self) -> Totals {
        self.totals.last().copied().unwrap_or_default()
    }
}

/// Exactly one of the tail and the whole slider gives combo, depending on the rules.
fn gives_combo(map: &Playable, object: usize, part: Part, rules: &Rules) -> bool {
    let Some(slider) = map.objects[object].slider() else { return true };
    match part {
        Part::SliderHead => true,
        Part::Whole => !rules.tail_gives_combo,
        Part::Checkpoint(c) => slider.checkpoints[c].kind != CheckpointKind::Tail || rules.tail_gives_combo,
    }
}
