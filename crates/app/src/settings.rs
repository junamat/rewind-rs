use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    /// Milliseconds that the song is delayed.
    pub audio_offset: i32,
    pub background_dim: f32,
    pub background_blur: f32,
    pub show_border: bool,
    pub show_panels: bool,
    /// Open replays as soon as they are exported from osu!.
    pub open_exports: bool,
    /// Misses, slider breaks, 50s and 100s on the timeline.
    pub shown_events: [bool; 4],
    pub lazer_folder: Option<PathBuf>,
    pub stable_folder: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.5,
            muted: false,
            audio_offset: 0,
            background_dim: 0.8,
            background_blur: 0.6,
            show_border: true,
            show_panels: true,
            open_exports: true,
            shown_events: [true, true, true, false],
            lazer_folder: None,
            stable_folder: None,
        }
    }
}

impl Settings {
    fn path() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("rewind-rs").join("settings.json"))
    }

    pub fn load() -> Settings {
        Self::path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else { return };
        let result = std::fs::create_dir_all(path.parent().expect("it always has a parent"))
            .and_then(|_| std::fs::write(&path, serde_json::to_vec_pretty(self).expect("settings are plain data")));
        if let Err(e) = result {
            eprintln!("could not save the settings: {e}");
        }
    }

    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}
