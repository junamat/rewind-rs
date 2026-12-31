use rewind_library::Folder;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What to do when a new play appears while the user is not looking at another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reaction {
    /// Load it and bring the window to the front.
    Show,
    /// Load it without taking the focus.
    Load,
    Nothing,
}

/// How notes come and go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub fade_in: bool,
    pub fade_out: bool,
    /// Sliders grow from their start.
    pub snake_in: bool,
    /// Sliders disappear behind the ball.
    pub snake_out: bool,
}

impl Default for Notes {
    fn default() -> Self {
        Notes { fade_in: true, fade_out: true, snake_in: true, snake_out: true }
    }
}

/// What makes the selected play of the library move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStart {
    OnClick,
    AfterWait,
    Instantly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub volume: f32,
    pub muted: bool,
    /// Milliseconds that the song is delayed.
    pub audio_offset: i32,
    pub background_dim: f32,
    pub blur: f32,
    pub show_border: bool,
    pub notes: Notes,
    pub show_panels: bool,
    /// Which marks are visible under the graph of the timeline, in the order of `EventKind::ALL`.
    pub timeline_marks: [bool; 4],
    pub preview: PreviewStart,
    /// Seconds before it starts by itself.
    pub preview_wait: f32,
    /// Open replays as soon as they are exported from osu!.
    pub open_exports: bool,
    /// When the player saves the replay of a failed play.
    pub after_failing: Reaction,
    /// When a play reaches the end of the map.
    pub after_finishing: Reaction,
    /// Keep watching for plays after closing the window.
    pub stay_in_tray: bool,
    /// Where to look for plays and beatmaps, in order of preference.
    pub folders: Vec<Folder>,
    /// Folders found automatically that the user does not want.
    pub ignored_folders: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            volume: 0.5,
            muted: false,
            audio_offset: 0,
            background_dim: 0.8,
            blur: 1.0,
            show_border: true,
            notes: Notes::default(),
            show_panels: true,
            timeline_marks: [true; 4],
            preview: PreviewStart::AfterWait,
            preview_wait: 1.0,
            open_exports: true,
            after_failing: Reaction::Show,
            after_finishing: Reaction::Load,
            stay_in_tray: true,
            folders: Vec::new(),
            ignored_folders: Vec::new(),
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

    /// Adds the official clients that were not in the list yet.
    pub fn add_found_folders(&mut self, found: Vec<Folder>) {
        for folder in found {
            if !self.ignored_folders.contains(&folder.path) {
                self.add_folder(folder);
            }
        }
    }

    /// Returns whether it was new.
    pub fn add_folder(&mut self, mut folder: Folder) -> bool {
        if self.folders.iter().any(|f| f.path == folder.path) {
            return false;
        }
        let name = folder.name.clone();
        let mut number = 2;
        while self.folders.iter().any(|f| f.name == folder.name) {
            folder.name = format!("{name} {number}");
            number += 1;
        }
        self.ignored_folders.retain(|p| *p != folder.path);
        self.folders.push(folder);
        true
    }

    pub fn remove_folder(&mut self, index: usize) {
        let folder = self.folders.remove(index);
        self.ignored_folders.push(folder.path);
    }

    /// Points a folder of the list to another place, unless that one is already in the list.
    pub fn move_folder(&mut self, index: usize, path: &Path) -> bool {
        if self.folders.iter().any(|f| f.path == path) {
            return false;
        }
        let Some(folder) = self.folders.get_mut(index) else { return false };
        // Otherwise it would be found again the next time.
        self.ignored_folders.push(std::mem::replace(&mut folder.path, path.to_owned()));
        folder.kind = rewind_library::detect(path).unwrap_or(folder.kind);
        true
    }

    /// Changes the volume by steps of 5 %.
    pub fn turn_volume(&mut self, steps: f32) {
        self.volume = ((self.volume * 100.0 + 5.0 * steps).round() / 100.0).clamp(0.0, 1.0);
        if steps > 0.0 {
            self.muted = false;
        }
    }

    pub fn effective_volume(&self) -> f32 {
        if self.muted { 0.0 } else { self.volume }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rewind_library::ClientKind;

    #[test]
    fn the_wheel_changes_the_volume_by_steps() {
        let mut settings = Settings { volume: 0.72, muted: true, ..Default::default() };
        settings.turn_volume(-1.0);
        assert_eq!((settings.volume, settings.muted), (0.67, true));
        settings.turn_volume(2.0);
        assert_eq!((settings.volume, settings.muted), (0.77, false));
        settings.turn_volume(9.0);
        assert_eq!(settings.volume, 1.0);
        settings.turn_volume(-20.0);
        assert_eq!(settings.volume, 0.0);
    }

    #[test]
    fn found_folders_come_back_only_if_the_user_did_not_remove_them() {
        let found = || vec![Folder::new(ClientKind::Lazer, "/a".into()), Folder::new(ClientKind::Stable, "/b".into())];
        let mut settings = Settings::default();
        settings.add_found_folders(found());
        settings.remove_folder(0);
        assert!(settings.move_folder(0, Path::new("/c")));
        settings.add_found_folders(found());
        assert_eq!(settings.folders.iter().map(|f| f.path.as_path()).collect::<Vec<_>>(), [Path::new("/c")]);

        assert!(settings.add_folder(Folder::new(ClientKind::Stable, "/b".into())));
        assert!(!settings.add_folder(Folder::new(ClientKind::Stable, "/b".into())));
        assert_eq!(settings.folders[1].name, "stable 2");
    }
}
