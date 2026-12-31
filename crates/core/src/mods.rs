//! Mods, both osu!stable's bit flags and osu!lazer's acronym plus settings form.

use crate::beatmap::Difficulty;
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Mod {
    pub acronym: String,
    #[serde(default)]
    pub settings: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mods(pub Vec<Mod>);

/// Flags in the order osu!stable displays them. NC and PF also set DT and SD.
const LEGACY: [(u32, &str); 17] = [
    (1 << 1, "EZ"),
    (1 << 0, "NF"),
    (1 << 8, "HT"),
    (1 << 3, "HD"),
    (1 << 4, "HR"),
    (1 << 9, "NC"),
    (1 << 6, "DT"),
    (1 << 10, "FL"),
    (1 << 14, "PF"),
    (1 << 5, "SD"),
    (1 << 7, "RX"),
    (1 << 13, "AP"),
    (1 << 12, "SO"),
    (1 << 2, "TD"),
    (1 << 23, "TP"),
    (1 << 30, "MR"),
    (1 << 29, "SV2"),
];

/// Mods that move or restrict objects in ways the simulation does not reproduce.
const UNSUPPORTED: [&str; 8] = ["RD", "TP", "ST", "MG", "RP", "AL", "SG", "RX"];

impl Mods {
    pub fn from_legacy(bits: u32) -> Mods {
        let mut mods: Vec<Mod> = Vec::new();
        for (bit, acronym) in LEGACY {
            let implied = (acronym == "DT" && bits & (1 << 9) != 0) || (acronym == "SD" && bits & (1 << 14) != 0);
            if bits & bit != 0 && !implied {
                mods.push(Mod { acronym: acronym.into(), settings: Map::new() });
            }
        }
        Mods(mods)
    }

    /// osu!stable scores behave like osu!lazer's Classic mod.
    pub fn with_classic(mut self) -> Mods {
        if !self.has("CL") {
            self.0.push(Mod { acronym: "CL".into(), settings: Map::new() });
        }
        self
    }

    pub fn from_json(json: &str) -> Mods {
        serde_json::from_str(json).map(Mods).unwrap_or_default()
    }

    pub fn get(&self, acronym: &str) -> Option<&Mod> {
        self.0.iter().find(|m| m.acronym == acronym)
    }

    pub fn has(&self, acronym: &str) -> bool {
        self.get(acronym).is_some()
    }

    fn number(&self, acronym: &str, setting: &str) -> Option<f64> {
        self.get(acronym)?.settings.get(setting)?.as_f64()
    }

    fn flag(&self, acronym: &str, setting: &str, default: bool) -> bool {
        self.get(acronym).is_some_and(|m| m.settings.get(setting).and_then(Value::as_bool).unwrap_or(default))
    }

    /// Playback rate of the song. Mods that ramp the speed use their initial rate.
    pub fn rate(&self) -> f64 {
        for (acronym, default) in [("DT", 1.5), ("NC", 1.5), ("HT", 0.75), ("DC", 0.75)] {
            if self.has(acronym) {
                return self.number(acronym, "speed_change").unwrap_or(default);
            }
        }
        for acronym in ["WU", "WD", "AS"] {
            if self.has(acronym) {
                return self.number(acronym, "initial_rate").unwrap_or(1.0);
            }
        }
        1.0
    }

    /// Whether the rate change also shifts the pitch.
    pub fn shifts_pitch(&self) -> bool {
        self.has("NC")
            || self.has("DC")
            || self.flag("DT", "adjust_pitch", false)
            || self.flag("HT", "adjust_pitch", false)
    }

    /// Sliders are judged as a whole, like in osu!stable, instead of by their head.
    pub fn classic_sliders(&self) -> bool {
        self.flag("CL", "no_slider_head_accuracy", true)
    }

    pub fn classic_note_lock(&self) -> bool {
        self.flag("CL", "classic_note_lock", true)
    }

    /// Horizontal and vertical reflection of the playfield.
    pub fn flips(&self) -> (bool, bool) {
        if self.has("HR") {
            return (false, true);
        }
        let Some(mirror) = self.get("MR") else { return (false, false) };
        match mirror.settings.get("reflection") {
            Some(Value::String(s)) if s == "1" || s.eq_ignore_ascii_case("vertical") => (false, true),
            Some(Value::String(s)) if s == "2" || s.eq_ignore_ascii_case("both") => (true, true),
            Some(Value::Number(n)) if n.as_i64() == Some(1) => (false, true),
            Some(Value::Number(n)) if n.as_i64() == Some(2) => (true, true),
            _ => (true, false),
        }
    }

    pub fn apply(&self, mut d: Difficulty) -> Difficulty {
        if self.has("EZ") {
            for v in [&mut d.cs, &mut d.ar, &mut d.hp, &mut d.od] {
                *v *= 0.5;
            }
        }
        if self.has("HR") {
            d.cs = (d.cs * 1.3).min(10.0);
            for v in [&mut d.ar, &mut d.hp, &mut d.od] {
                *v = (*v * 1.4).min(10.0);
            }
        }
        if self.has("DA") {
            for (v, key) in [
                (&mut d.cs, "circle_size"),
                (&mut d.ar, "approach_rate"),
                (&mut d.hp, "drain_rate"),
                (&mut d.od, "overall_difficulty"),
            ] {
                if let Some(value) = self.number("DA", key) {
                    *v = value as f32;
                }
            }
        }
        d
    }

    /// Acronyms of active mods whose effect on judgements is not simulated.
    pub fn unsupported(&self) -> Vec<&str> {
        self.0.iter().map(|m| m.acronym.as_str()).filter(|a| UNSUPPORTED.contains(a)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_nightcore_hides_double_time() {
        let mods = Mods::from_legacy((1 << 6) | (1 << 9) | (1 << 3));
        let names: Vec<_> = mods.0.iter().map(|m| m.acronym.as_str()).collect();
        assert_eq!(names, ["HD", "NC"]);
        assert_eq!(mods.rate(), 1.5);
        assert!(mods.shifts_pitch());
    }

    #[test]
    fn lazer_settings_are_read() {
        let mods = Mods::from_json(
            r#"[{"acronym":"DT","settings":{"speed_change":1.2}},{"acronym":"CL","settings":{"classic_note_lock":false}}]"#,
        );
        assert_eq!(mods.rate(), 1.2);
        assert!(mods.classic_sliders());
        assert!(!mods.classic_note_lock());
    }
}
