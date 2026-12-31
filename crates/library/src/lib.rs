//! Where replays and beatmaps come from. Each osu! client is a separate module that implements
//! [`Client`], so supporting another one does not affect the rest of the application.

pub mod lazer;
pub mod realm;
pub mod stable;

use rewind_core::mods::Mods;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How a client stores its data. Modified clients usually keep the structure of one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    Lazer,
    Stable,
}

impl fmt::Display for ClientKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            ClientKind::Lazer => "lazer",
            ClientKind::Stable => "stable",
        })
    }
}

/// A folder where a client keeps its data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub kind: ClientKind,
    pub enabled: bool,
}

impl Folder {
    pub fn new(kind: ClientKind, path: PathBuf) -> Folder {
        Folder { name: kind.to_string(), path, kind, enabled: true }
    }

    pub fn open(&self) -> Result<Box<dyn Client>, LibraryError> {
        let name: Arc<str> = self.name.as_str().into();
        Ok(match self.kind {
            ClientKind::Lazer => Box::new(lazer::Lazer::open(name, &self.path)?),
            ClientKind::Stable => Box::new(stable::Stable::open(name, &self.path)?),
        })
    }
}

/// Guesses the structure of a folder from the databases in it.
pub fn detect(folder: &Path) -> Option<ClientKind> {
    if lazer::is_folder(folder) {
        Some(ClientKind::Lazer)
    } else if folder.join("osu!.db").is_file() || folder.join("scores.db").is_file() {
        Some(ClientKind::Stable)
    } else {
        None
    }
}

/// The official clients, when they are in their usual places.
pub fn find_folders() -> Vec<Folder> {
    let lazer = lazer::default_folder().map(|f| Folder::new(ClientKind::Lazer, f));
    let stable = stable::default_folder().map(|f| Folder::new(ClientKind::Stable, f));
    lazer.into_iter().chain(stable).collect()
}

/// Opens every folder found by [`find_folders`].
pub fn open_found() -> Vec<Box<dyn Client>> {
    find_folders().iter().filter_map(|f| f.open().ok()).collect()
}

/// A play stored by one of the clients.
#[derive(Clone, Debug)]
pub struct Score {
    pub client: ClientKind,
    /// Name of the folder that it comes from.
    pub source: Arc<str>,
    pub replay: PathBuf,
    pub beatmap_md5: String,
    pub title: String,
    pub artist: String,
    pub difficulty: String,
    pub player: String,
    pub stars: Option<f64>,
    pub mods: Mods,
    /// Between 0 and 1.
    pub accuracy: f64,
    pub misses: u32,
    pub max_combo: u32,
    /// The player died before the end.
    pub failed: bool,
    /// Seconds since the Unix epoch.
    pub date: i64,
    /// An image, or the beatmap that names it when only the beatmap knows.
    pub background: Option<PathBuf>,
}

/// A beatmap file plus a way to find the songs and images it mentions.
#[derive(Clone, Debug)]
pub struct MapFiles {
    pub osu: PathBuf,
    assets: Assets,
}

#[derive(Clone, Debug)]
enum Assets {
    /// osu!lazer stores files by hash; the names are only in its database.
    Named(HashMap<String, PathBuf>),
    Folder(PathBuf),
}

impl MapFiles {
    /// Path of a file named by the beatmap. osu! ignores case in these names.
    pub fn resolve(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() {
            return None;
        }
        match &self.assets {
            Assets::Named(files) => files.get(&name.to_lowercase()).cloned(),
            Assets::Folder(folder) => resolve_ignoring_case(folder, name),
        }
    }

    /// A beatmap opened directly from a folder.
    pub fn in_folder(osu: PathBuf) -> MapFiles {
        let folder = osu.parent().unwrap_or(Path::new(".")).to_owned();
        MapFiles { osu, assets: Assets::Folder(folder) }
    }
}

/// The image behind [`Score::background`].
pub fn background_image(path: &Path) -> Option<PathBuf> {
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("osu")) {
        return Some(path.to_owned());
    }
    let map = rewind_core::beatmap::Beatmap::parse(&std::fs::read(path).ok()?).ok()?;
    MapFiles::in_folder(path.to_owned()).resolve(&map.background_file)
}

/// Leaves only the first copy of each play. The same one can be in several folders, for example
/// after importing it from osu!stable into osu!lazer.
pub fn remove_copies(scores: &mut Vec<Score>) {
    let mut seen = HashSet::new();
    scores.retain(|s| seen.insert((s.beatmap_md5.clone(), s.player.clone(), s.date, s.max_combo, s.misses)));
}

pub trait Client: Send + Sync {
    /// The name that the user gave to the folder.
    fn name(&self) -> &str;

    fn kind(&self) -> ClientKind;

    fn folder(&self) -> &Path;

    /// Every osu!standard score that has a replay, most recent first.
    fn scores(&self) -> Result<Vec<Score>, LibraryError>;

    fn find_beatmap(&self, md5: &str) -> Result<Option<MapFiles>, LibraryError>;

    /// Folder where the client puts replays that the player exports.
    fn exports(&self) -> PathBuf;

    /// Files whose modification means that there may be new scores.
    fn watched(&self) -> Vec<PathBuf>;
}

#[derive(Debug)]
pub struct LibraryError(pub String);

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LibraryError {}

impl From<realm::RealmError> for LibraryError {
    fn from(e: realm::RealmError) -> Self {
        LibraryError(e.to_string())
    }
}

/// The identifier that replays use for their beatmap.
pub fn md5_hex(bytes: &[u8]) -> String {
    format!("{:x}", md5::compute(bytes))
}

fn resolve_ignoring_case(folder: &Path, name: &str) -> Option<PathBuf> {
    // Names come from downloaded beatmaps, so they must not lead outside of the folder.
    let mut path = folder.to_owned();
    for part in name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." || part.contains(':') {
            return None;
        }
        let exact = path.join(part);
        path = if exact.exists() {
            exact
        } else {
            let wanted = part.to_lowercase();
            std::fs::read_dir(&path)
                .ok()?
                .flatten()
                .find(|e| e.file_name().to_string_lossy().to_lowercase() == wanted)?
                .path()
        };
    }
    (path != folder).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_is_guessed_from_the_databases() {
        let root = std::env::temp_dir().join(format!("rewind-detect-{}", std::process::id()));
        for (name, file) in [("a", "client.realm"), ("b", "osu!.db"), ("c", "scores.db"), ("d", "notes.txt")] {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join(file), b"").unwrap();
        }
        // osu!lazer leaves only this file behind when its data is moved.
        std::fs::create_dir_all(root.join("e")).unwrap();
        std::fs::write(root.join("e/storage.ini"), format!("FullPath = {}", root.join("a").display())).unwrap();
        let found = ["a", "b", "c", "d", "e"].map(|name| detect(&root.join(name)));
        let (lazer, stable) = (Some(ClientKind::Lazer), Some(ClientKind::Stable));
        assert_eq!(found, [lazer, stable, stable, None, lazer]);
        assert!(Folder::new(ClientKind::Lazer, root.join("b")).open().is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_ignore_case_but_stay_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("rewind-names-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("SB")).unwrap();
        std::fs::write(folder.join("SB/Audio.MP3"), b"").unwrap();
        let files = MapFiles::in_folder(folder.join("map.osu"));
        let found = files.resolve("sb\\audio.mp3").unwrap();
        assert!(found.ends_with("Audio.MP3") || found.ends_with("audio.mp3"));
        assert_eq!(files.resolve("../secret"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
