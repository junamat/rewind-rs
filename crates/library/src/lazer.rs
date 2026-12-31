//! osu!lazer: a Realm database plus a folder of files named after their SHA-256.

use crate::realm::{Column, Key, Realm, RealmError, Row, Table};
use crate::{Assets, Client, ClientKind, LibraryError, MapFiles, Score};
use rewind_core::mods::Mods;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const DATABASE: &str = "client.realm";
/// `ScoreRank.F`
const FAILED: i64 = -1;

pub struct Lazer {
    name: Arc<str>,
    folder: PathBuf,
}

/// osu!lazer uses the same folder name on every platform, but not the same parent.
pub fn default_folder() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") { dirs::config_dir() } else { dirs::data_dir() }?;
    let candidates = [
        base.join("osu"),
        // Flatpak keeps its own data folder.
        dirs::home_dir()?.join(".var/app/sh.ppy.osu/data/osu"),
    ];
    candidates.into_iter().find(|f| f.exists())
}

pub(crate) fn is_folder(folder: &Path) -> bool {
    moved_storage(folder).as_deref().unwrap_or(folder).join(DATABASE).is_file()
}

impl Lazer {
    pub fn open(name: Arc<str>, folder: &Path) -> Result<Lazer, LibraryError> {
        let folder = moved_storage(folder).unwrap_or_else(|| folder.to_owned());
        if !folder.join(DATABASE).is_file() {
            return Err(LibraryError(format!("there is no {DATABASE} in this folder")));
        }
        Ok(Lazer { name, folder })
    }

    fn database(&self) -> Result<Realm, RealmError> {
        Realm::open(&self.folder.join(DATABASE))
    }

    fn stored(&self, hash: &str) -> Option<PathBuf> {
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        valid.then(|| self.folder.join("files").join(&hash[..1]).join(&hash[..2]).join(hash))
    }

    /// The game can replace parts of the database while it is being read, so retry a few times.
    fn read<T>(&self, query: impl Fn(&Realm) -> Result<T, RealmError>) -> Result<T, LibraryError> {
        let mut attempt = 0;
        loop {
            match self.database().and_then(|db| query(&db)) {
                Err(RealmError::Corrupt) if attempt < 4 => {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                result => return Ok(result?),
            }
        }
    }
}

/// Players can move their library; the original folder then only says where it went.
fn moved_storage(folder: &Path) -> Option<PathBuf> {
    let config = std::fs::read_to_string(folder.join("storage.ini")).ok()?;
    let path = config.lines().filter_map(|l| l.split_once('=')).find(|(key, _)| key.trim() == "FullPath")?.1.trim();
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// The tables that describe files, used by both queries.
struct Files<'a> {
    usages: Table<'a>,
    usage_file: Column,
    usage_name: Column,
    files: Table<'a>,
    file_hash: Column,
}

impl<'a> Files<'a> {
    fn new(db: &'a Realm) -> Result<Self, RealmError> {
        let usages = db.table("class_RealmNamedFileUsage")?;
        let files = db.table("class_File")?;
        Ok(Files {
            usage_file: usages.column("File")?,
            usage_name: usages.column("Filename")?,
            file_hash: files.column("Hash")?,
            usages,
            files,
        })
    }

    /// Name and hash of a file usage.
    fn get(&self, usage: Key) -> Result<Option<(String, String)>, RealmError> {
        let Some(row) = self.usages.find(usage)? else { return Ok(None) };
        let Some(file) = self.usages.link(row, self.usage_file)? else { return Ok(None) };
        let Some(file) = self.files.find(file)? else { return Ok(None) };
        let name = self.usages.string(row, self.usage_name)?.unwrap_or_default();
        Ok(self.files.string(file, self.file_hash)?.map(|hash| (name, hash)))
    }

    fn list(&self, usages: Vec<Key>) -> Result<Vec<(String, String)>, RealmError> {
        usages.into_iter().filter_map(|u| self.get(u).transpose()).collect()
    }
}

fn count(statistics: &str, name: &str) -> u32 {
    // The JSON is flat and written by the game, so a full parser is not needed.
    let key = format!("\"{name}\":");
    statistics
        .split_once(&key)
        .map(|(_, rest)| rest.trim_start().chars().take_while(char::is_ascii_digit).collect::<String>())
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0)
}

impl Client for Lazer {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> ClientKind {
        ClientKind::Lazer
    }

    fn folder(&self) -> &Path {
        &self.folder
    }

    fn exports(&self) -> PathBuf {
        self.folder.join("exports")
    }

    fn watched(&self) -> Vec<PathBuf> {
        vec![self.folder.join(DATABASE)]
    }

    fn scores(&self) -> Result<Vec<Score>, LibraryError> {
        self.read(|db| {
            let files = Files::new(db)?;
            let scores = db.table("class_Score")?;
            let maps = db.table("class_Beatmap")?;
            let metadata = db.table("class_BeatmapMetadata")?;
            let users = db.table("class_RealmUser")?;
            let sets = db.table("class_BeatmapSet")?;
            let rulesets = db.table("class_Ruleset")?;

            let col = |t: &Table, name: &str| t.column(name);
            let (ruleset, deleted) = (col(&scores, "Ruleset")?, col(&scores, "DeletePending")?);
            let (score_files, score_map) = (col(&scores, "Files")?, col(&scores, "BeatmapInfo")?);
            let (accuracy, date) = (col(&scores, "Accuracy")?, col(&scores, "Date")?);
            let (mods, statistics) = (col(&scores, "Mods")?, col(&scores, "Statistics")?);
            let rank = col(&scores, "Rank")?;
            let (combo, user) = (col(&scores, "MaxCombo")?, col(&scores, "User")?);
            let (title, artist) = (col(&metadata, "Title")?, col(&metadata, "Artist")?);
            let background = col(&metadata, "BackgroundFile")?;

            // Resolving a set's files is the slowest part and many scores share a set.
            let mut backgrounds: HashMap<Key, Option<PathBuf>> = HashMap::new();
            let mut out = Vec::new();
            for row in scores.rows()? {
                if scores.bool(row, deleted)? {
                    continue;
                }
                let standard = match scores.link(row, ruleset)?.map(|k| rulesets.find(k)).transpose()?.flatten() {
                    Some(r) => rulesets.string(r, col(&rulesets, "ShortName")?)?.as_deref() == Some("osu"),
                    None => false,
                };
                if !standard {
                    continue;
                }
                let replay = files
                    .list(scores.links(row, score_files)?)?
                    .into_iter()
                    .find(|(name, _)| name.ends_with(".osr"))
                    .and_then(|(_, hash)| self.stored(&hash));
                let Some(replay) = replay else { continue };
                // Scores outlive their beatmap when the player deletes it.
                let Some(map_key) = scores.link(row, score_map)? else { continue };
                let Some(map) = maps.find(map_key)? else { continue };
                let Some(info) =
                    maps.link(map, col(&maps, "Metadata")?)?.map(|k| metadata.find(k)).transpose()?.flatten()
                else {
                    continue;
                };

                let image = match backgrounds.get(&map_key) {
                    Some(known) => known.clone(),
                    None => {
                        let wanted = metadata.string(info, background)?.unwrap_or_default().to_lowercase();
                        let set =
                            maps.link(map, col(&maps, "BeatmapSet")?)?.map(|k| sets.find(k)).transpose()?.flatten();
                        let found = match set {
                            Some(set) if !wanted.is_empty() => files
                                .list(sets.links(set, col(&sets, "Files")?)?)?
                                .into_iter()
                                .find(|(name, _)| name.to_lowercase() == wanted)
                                .and_then(|(_, hash)| self.stored(&hash)),
                            _ => None,
                        };
                        backgrounds.insert(map_key, found.clone());
                        found
                    }
                };
                let player = match scores.link(row, user)?.map(|k| users.find(k)).transpose()?.flatten() {
                    Some(u) => users.string(u, col(&users, "Username")?)?,
                    None => None,
                };
                let statistics = scores.string(row, statistics)?.unwrap_or_default();
                let text = |table: &Table, row: Row, column: Column| {
                    Ok::<_, RealmError>(table.string(row, column)?.unwrap_or_default())
                };
                out.push(Score {
                    client: ClientKind::Lazer,
                    source: self.name.clone(),
                    replay,
                    beatmap_md5: text(&maps, map, col(&maps, "MD5Hash")?)?,
                    title: text(&metadata, info, title)?,
                    artist: text(&metadata, info, artist)?,
                    difficulty: text(&maps, map, col(&maps, "DifficultyName")?)?,
                    player: player.unwrap_or_default(),
                    stars: Some(maps.double(map, col(&maps, "StarRating")?)?).filter(|s| *s >= 0.0),
                    mods: Mods::from_json(&scores.string(row, mods)?.unwrap_or_default()),
                    accuracy: scores.double(row, accuracy)?,
                    misses: count(&statistics, "miss"),
                    max_combo: scores.int(row, combo)?.unwrap_or(0) as u32,
                    failed: scores.int(row, rank)? == Some(FAILED),
                    date: scores.timestamp(row, date)?.unwrap_or(0),
                    background: image,
                });
            }
            out.sort_by_key(|s| std::cmp::Reverse(s.date));
            Ok(out)
        })
    }

    fn find_beatmap(&self, md5: &str) -> Result<Option<MapFiles>, LibraryError> {
        self.read(|db| {
            let maps = db.table("class_Beatmap")?;
            let sets = db.table("class_BeatmapSet")?;
            let (hash, md5_column) = (maps.column("Hash")?, maps.column("MD5Hash")?);
            for row in maps.rows()? {
                if maps.string(row, md5_column)?.as_deref() != Some(md5) {
                    continue;
                }
                let osu = maps.string(row, hash)?.and_then(|h| self.stored(&h));
                let set = maps.link(row, maps.column("BeatmapSet")?)?.map(|k| sets.find(k)).transpose()?.flatten();
                let (Some(osu), Some(set)) = (osu, set) else { continue };
                let assets = Files::new(db)?
                    .list(sets.links(set, sets.column("Files")?)?)?
                    .into_iter()
                    .filter_map(|(name, hash)| Some((name.replace('\\', "/").to_lowercase(), self.stored(&hash)?)))
                    .collect();
                return Ok(Some(MapFiles { osu, assets: Assets::Named(assets) }));
            }
            Ok(None)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_do_not_match_longer_names() {
        let json = r#"{"large_tick_miss":7,"miss":3,"great":120}"#;
        assert_eq!(count(json, "miss"), 3);
        assert_eq!(count(json, "great"), 120);
        assert_eq!(count(json, "meh"), 0);
    }

    #[test]
    fn hashes_that_are_not_hashes_have_no_path() {
        let lazer = Lazer { name: "lazer".into(), folder: "/osu".into() };
        assert_eq!(lazer.stored("../../etc/passwd"), None);
        let hash = "ab".repeat(32);
        assert!(lazer.stored(&hash).unwrap().ends_with(format!("files/a/ab/{hash}")));
    }
}
