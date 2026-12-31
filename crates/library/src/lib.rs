//! Where replays and beatmaps come from. Each osu! client is a separate module that implements
//! [`Client`], so supporting another one does not affect the rest of the application.

pub mod lazer;
pub mod realm;
pub mod stable;

use rewind_core::mods::Mods;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// A play stored by one of the clients.
#[derive(Clone, Debug)]
pub struct Score {
    pub client: ClientKind,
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
    /// Seconds since the Unix epoch.
    pub date: i64,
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

pub trait Client: Send + Sync {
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

/// Opens the clients found in their usual locations, or in the given folders when set.
pub fn open_clients(lazer: Option<&Path>, stable: Option<&Path>) -> Vec<Box<dyn Client>> {
    let mut clients: Vec<Box<dyn Client>> = Vec::new();
    let lazer = lazer.map(Path::to_owned).or_else(lazer::default_folder);
    if let Some(client) = lazer.and_then(|f| lazer::Lazer::open(&f)) {
        clients.push(Box::new(client));
    }
    let stable = stable.map(Path::to_owned).or_else(stable::default_folder);
    if let Some(client) = stable.and_then(|f| stable::Stable::open(&f)) {
        clients.push(Box::new(client));
    }
    clients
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
