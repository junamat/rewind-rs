//! Position in the replay. The audio follows this clock, so playback also works without sound.

use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct State {
    /// Position in milliseconds at `since`.
    position: f64,
    since: Instant,
    pub playing: bool,
    /// Beatmap milliseconds per real millisecond.
    pub speed: f64,
    /// Playback rate that is applied to the pitch, as in Nightcore.
    pub pitch: f64,
    pub volume: f32,
    end: f64,
}

impl State {
    pub fn position_at(&self, now: Instant) -> f64 {
        if !self.playing {
            return self.position;
        }
        let elapsed = now.saturating_duration_since(self.since).as_secs_f64() * 1000.0;
        (self.position + elapsed * self.speed).min(self.end)
    }
}

#[derive(Clone)]
pub struct Clock(Arc<Mutex<State>>);

impl Clock {
    pub fn new(start: f64, end: f64, speed: f64, pitch: f64, volume: f32) -> Clock {
        let since = Instant::now();
        Clock(Arc::new(Mutex::new(State { position: start, since, playing: false, speed, pitch, volume, end })))
    }

    pub fn state(&self) -> State {
        *self.0.lock().unwrap()
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.0.lock().unwrap();
        let now = Instant::now();
        state.position = state.position_at(now);
        state.since = now;
        change(&mut state);
    }

    pub fn now(&self) -> f64 {
        self.state().position_at(Instant::now())
    }

    pub fn is_playing(&self) -> bool {
        self.state().playing
    }

    pub fn has_ended(&self) -> bool {
        let state = self.state();
        state.position_at(Instant::now()) >= state.end
    }

    pub fn toggle(&self, start: f64) {
        let ended = self.has_ended();
        self.change(|s| {
            if ended {
                s.position = start;
            }
            s.playing = ended || !s.playing;
        });
    }

    pub fn pause(&self) {
        self.change(|s| s.playing = false);
    }

    pub fn seek(&self, position: f64) {
        self.change(|s| s.position = position.min(s.end));
    }

    pub fn set_speed(&self, speed: f64) {
        self.change(|s| s.speed = speed);
    }

    pub fn set_volume(&self, volume: f32) {
        self.change(|s| s.volume = volume);
    }
}
