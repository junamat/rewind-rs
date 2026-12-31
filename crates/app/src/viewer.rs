//! The replay being watched and the controls over it.

use crate::audio::Output;
use crate::clock::Clock;
use crate::render::shapes::Picture;
use crate::session::{EventKind, Session};
use crate::ui::analyzer::Wheel;
use rewind_core::replay::Buttons;
use rewind_core::sim::Ruleset;
use std::sync::Arc;

/// One of the keys that the player used, for the counters.
pub struct Key {
    pub left: bool,
    presses: Vec<f64>,
}

impl Key {
    pub fn count(&self, time: f64) -> usize {
        self.presses.partition_point(|&t| t <= time)
    }
}

/// osu!stable marks the mouse button too when a key is pressed.
fn is_held(buttons: Buttons, mask: u8) -> bool {
    let keyboard = match mask {
        Buttons::M1 => buttons.0 & Buttons::K1 != 0,
        Buttons::M2 => buttons.0 & Buttons::K2 != 0,
        _ => false,
    };
    buttons.0 & mask != 0 && !keyboard
}

pub struct Viewer {
    pub session: Arc<Session>,
    pub clock: Clock,
    pub audio: Option<Output>,
    pub picture: Option<Arc<Picture>>,
    /// Where playback starts: shortly before the first note.
    pub start: f64,
    pub hidden: bool,
    pub keys: Vec<Key>,
    /// Real milliseconds at each side of the key overlay.
    pub key_window: f64,
    pub wheel: Wheel,
}

impl Viewer {
    pub fn new(session: Session, volume: f32) -> Viewer {
        let first = session.map.objects.first().map_or(0.0, |o| o.time);
        let start = first - session.map.preempt - 700.0 * session.rules.rate;
        let mods = &session.replay.mods;
        let pitch = if mods.shifts_pitch() { mods.rate() } else { 1.0 };
        Viewer {
            clock: Clock::new(start, session.end_time(), mods.rate(), pitch, volume),
            hidden: mods.has("HD"),
            keys: keys(&session),
            session: Arc::new(session),
            audio: None,
            picture: None,
            start,
            key_window: 590.0,
            wheel: Wheel::default(),
        }
    }

    /// Judges the same input with the rules of the other client.
    pub fn set_ruleset(&mut self, ruleset: Ruleset) {
        if ruleset != self.session.ruleset {
            self.session = Arc::new(self.session.under(ruleset));
        }
    }

    pub fn toggle(&self) {
        self.clock.toggle(self.start);
    }

    /// Moves by real time, so that it feels the same at any rate.
    pub fn nudge(&self, milliseconds: f64) {
        self.clock.seek((self.clock.now() + milliseconds).max(self.start.min(0.0)));
    }

    /// The speeds of the menu, with that of the play.
    pub fn speeds(&self) -> Vec<f64> {
        speeds_with(self.session.replay.mods.rate())
    }

    /// Reaches any speed, unlike `step_speed`.
    pub fn turn_speed(&self, steps: f32) {
        self.clock.set_speed((self.clock.state().speed + 0.05 * steps as f64).clamp(0.25, 4.0));
    }

    pub fn step_speed(&self, direction: i32) {
        let speed = self.clock.state().speed;
        let speeds = self.speeds();
        let next = if direction > 0 {
            speeds.into_iter().find(|s| *s > speed + 1e-3)
        } else {
            speeds.into_iter().rev().find(|s| *s < speed - 1e-3)
        };
        if let Some(next) = next {
            self.clock.set_speed(next);
        }
    }

    /// Pauses at the next or previous miss, or at the worst thing that happened in a play without any.
    pub fn jump(&self, direction: i32) {
        let events = &self.session.events;
        let worst = EventKind::ALL.into_iter().find(|k| events.iter().any(|e| e.kind == *k));
        self.jump_among(events.iter().filter(|e| Some(e.kind) == worst).map(|e| e.time), direction);
    }

    /// Pauses at the last miss, usually the reason why a play was failed.
    pub fn jump_to_last_miss(&self) {
        let session = &self.session;
        if let Some(last) = session.analysis.misses.iter().map(|m| session.moment(m)).reduce(f64::max) {
            self.stop_at(last);
        }
    }

    fn jump_among(&self, times: impl Iterator<Item = f64>, direction: i32) {
        let now = self.clock.now();
        let target = if direction > 0 {
            times.filter(|t| *t > now + 1.0).reduce(f64::min)
        } else {
            times.filter(|t| *t < now - 1.0).reduce(f64::max)
        };
        if let Some(time) = target {
            self.stop_at(time);
        }
    }

    pub fn stop_at(&self, time: f64) {
        self.clock.pause();
        self.clock.seek(time);
    }
}

fn speeds_with(own: f64) -> Vec<f64> {
    let mut speeds = vec![0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
    if speeds.iter().all(|s| (s - own).abs() > 1e-3) {
        speeds.push(own);
        speeds.sort_by(f64::total_cmp);
    }
    speeds
}

fn keys(session: &Session) -> Vec<Key> {
    let all = [(true, Buttons::K1), (false, Buttons::K2), (true, Buttons::M1), (false, Buttons::M2)];
    all.into_iter()
        .map(|(left, mask)| {
            let mut held = false;
            let mut presses = Vec::new();
            for frame in &session.replay.frames {
                let now = is_held(frame.buttons, mask);
                if now && !held {
                    presses.push(frame.time);
                }
                held = now;
            }
            Key { left, presses }
        })
        .filter(|k| !k.presses.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_has_the_speed_of_the_play_once_and_in_order() {
        assert_eq!(speeds_with(1.5), [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0]);
        assert_eq!(speeds_with(1.23), [0.25, 0.5, 0.75, 1.0, 1.23, 1.5, 2.0, 4.0]);
    }
}
