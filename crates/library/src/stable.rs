//! osu!stable: `osu!.db` for beatmaps, `scores.db` for local scores and `Data/r` for replays.

use crate::{Client, ClientKind, LibraryError, MapFiles, Score};
use rewind_core::mods::Mods;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// .NET ticks at the Unix epoch and at the Windows file time epoch.
const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
const FILE_TIME_EPOCH_TICKS: i64 = 504_911_232_000_000_000;

pub struct Stable {
    name: Arc<str>,
    folder: PathBuf,
    songs: PathBuf,
    beatmaps: Mutex<Option<(SystemTime, Arc<Beatmaps>)>>,
}

type Beatmaps = HashMap<String, Entry>;

struct Entry {
    title: String,
    artist: String,
    difficulty: String,
    /// Without mods, when the game has calculated them.
    stars: Option<f64>,
    osu: PathBuf,
}

pub fn default_folder() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("osu!"));
        // osu-winello writes the chosen folder here.
        if let Ok(path) = std::fs::read_to_string(local.join("osuconfig/osupath")) {
            candidates.push(PathBuf::from(path.trim()));
        }
        candidates.push(local.join("osu-wine/osu!"));
    }
    candidates.push(PathBuf::from("C:\\Program Files\\osu!"));
    candidates.push(PathBuf::from("C:\\Program Files (x86)\\osu!"));
    candidates.into_iter().find(|f| f.join("osu!.db").exists() && f.join("osu!.exe").exists())
}

impl Stable {
    pub fn open(name: Arc<str>, folder: &Path) -> Result<Stable, LibraryError> {
        if !folder.join("osu!.db").is_file() {
            return Err(LibraryError("there is no osu!.db in this folder".into()));
        }
        Ok(Stable { name, songs: songs_folder(folder), folder: folder.to_owned(), beatmaps: Mutex::new(None) })
    }

    /// Reading `osu!.db` takes a moment in big libraries, so it is kept until the game changes it.
    fn beatmaps(&self) -> Result<Arc<Beatmaps>, LibraryError> {
        let path = self.folder.join("osu!.db");
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let mut cache = self.beatmaps.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((time, beatmaps)) = &*cache
            && *time == modified
        {
            return Ok(beatmaps.clone());
        }
        let bytes = std::fs::read(&path).map_err(|e| LibraryError(format!("could not open osu!.db: {e}")))?;
        let beatmaps =
            read_beatmaps(&bytes, &self.songs).ok_or_else(|| LibraryError("osu!.db could not be read".into()))?;
        let beatmaps = Arc::new(beatmaps);
        *cache = Some((modified, beatmaps.clone()));
        Ok(beatmaps)
    }
}

/// The songs folder can be changed in the per-user configuration file.
fn songs_folder(folder: &Path) -> PathBuf {
    let configured = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("osu!.") && name.ends_with(".cfg")
        })
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .find_map(|config| {
            let (_, value) =
                config.lines().filter_map(|l| l.split_once('=')).find(|(key, _)| key.trim() == "BeatmapDirectory")?;
            Some(value.trim().to_owned())
        });
    let songs = folder.join(configured.unwrap_or_else(|| "Songs".into()));
    // A Windows path means nothing when the game runs through Wine.
    if songs.exists() { songs } else { folder.join("Songs") }
}

impl Client for Stable {
    fn name(&self) -> &str {
        &self.name
    }

    fn kind(&self) -> ClientKind {
        ClientKind::Stable
    }

    fn folder(&self) -> &Path {
        &self.folder
    }

    fn exports(&self) -> PathBuf {
        self.folder.join("Replays")
    }

    fn watched(&self) -> Vec<PathBuf> {
        vec![self.folder.join("scores.db"), self.folder.join("Data/r")]
    }

    fn scores(&self) -> Result<Vec<Score>, LibraryError> {
        let beatmaps = self.beatmaps()?;
        let Ok(bytes) = std::fs::read(self.folder.join("scores.db")) else { return Ok(Vec::new()) };
        let mut scores = Vec::new();
        // An incomplete file still gives every score before the damage.
        read_scores(&bytes, &mut |raw| {
            let replay = self.folder.join("Data/r").join(format!(
                "{}-{}.osr",
                raw.beatmap_md5,
                raw.ticks - FILE_TIME_EPOCH_TICKS
            ));
            let Some(map) = beatmaps.get(&raw.beatmap_md5) else { return };
            if raw.mode != 0 || !replay.exists() {
                return;
            }
            let [great, ok, meh, miss] = raw.counts.map(f64::from);
            let total = (great + ok + meh + miss).max(1.0);
            scores.push(Score {
                client: ClientKind::Stable,
                source: self.name.clone(),
                replay,
                beatmap_md5: raw.beatmap_md5,
                title: map.title.clone(),
                artist: map.artist.clone(),
                difficulty: map.difficulty.clone(),
                player: raw.player,
                stars: map.stars,
                mods: Mods::from_legacy(raw.mods),
                accuracy: (great * 300.0 + ok * 100.0 + meh * 50.0) / (total * 300.0),
                misses: raw.counts[3] as u32,
                max_combo: raw.max_combo as u32,
                // It does not keep failed plays.
                failed: false,
                date: (raw.ticks - UNIX_EPOCH_TICKS) / 10_000_000,
                background: Some(map.osu.clone()),
            });
        });
        scores.sort_by_key(|s| std::cmp::Reverse(s.date));
        Ok(scores)
    }

    fn find_beatmap(&self, md5: &str) -> Result<Option<MapFiles>, LibraryError> {
        Ok(self.beatmaps()?.get(md5).filter(|e| e.osu.exists()).map(|e| MapFiles::in_folder(e.osu.clone())))
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.0 = self.0.get(n..)?;
        Some(())
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.take::<1>()?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }

    fn i64(&mut self) -> Option<i64> {
        self.take().map(i64::from_le_bytes)
    }

    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.i32()?).ok()
    }

    fn string(&mut self) -> Option<String> {
        if self.u8()? != 0x0b {
            return Some(String::new());
        }
        let (mut len, mut shift) = (0usize, 0);
        loop {
            let byte = self.u8()?;
            len |= ((byte & 0x7f) as usize) << shift;
            if byte & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 28 {
                return None;
            }
        }
        let text = String::from_utf8_lossy(self.0.get(..len)?).into_owned();
        self.skip(len)?;
        Some(text)
    }
}

fn read_beatmaps(bytes: &[u8], songs: &Path) -> Option<Beatmaps> {
    let mut r = Reader(bytes);
    let version = r.i32()?;
    r.skip(4 + 1 + 8)?;
    r.string()?;
    let count = r.count()?;
    let mut out = HashMap::with_capacity(count.min(200_000));
    for _ in 0..count {
        if version < 20_191_106 {
            r.skip(4)?;
        }
        let artist = r.string()?;
        r.string()?;
        let title = r.string()?;
        r.string()?;
        r.string()?;
        let difficulty = r.string()?;
        r.string()?;
        let md5 = r.string()?;
        let file = r.string()?;
        r.skip(1 + 2 * 3 + 8)?;
        r.skip(if version < 20_140_609 { 4 } else { 16 })?;
        r.skip(8)?;
        let mut stars = None;
        if version >= 20_140_609 {
            // Star ratings per mod combination; they became floats in 2025.
            let floats = version >= 20_250_107;
            for mode in 0..4 {
                for _ in 0..r.count()? {
                    r.skip(1)?;
                    let mods = r.i32()?;
                    r.skip(1)?;
                    let value =
                        if floats { r.take().map(f32::from_le_bytes)? as f64 } else { f64::from_le_bytes(r.take()?) };
                    if mode == 0 && mods == 0 {
                        stars = Some(value);
                    }
                }
            }
        }
        r.skip(4 * 3)?;
        let points = r.count()?;
        r.skip(points.checked_mul(17)?)?;
        r.skip(4 * 3 + 4 + 2 + 4)?;
        let mode = r.u8()?;
        r.string()?;
        r.string()?;
        r.skip(2)?;
        r.string()?;
        r.skip(1 + 8 + 1)?;
        let folder = r.string()?;
        r.skip(8 + 5)?;
        if version < 20_140_609 {
            r.skip(2)?;
        }
        r.skip(4 + 1)?;
        if mode == 0 {
            let osu = songs.join(folder.trim_end().replace('\\', "/")).join(file);
            out.insert(md5, Entry { title, artist, difficulty, stars, osu });
        }
    }
    Some(out)
}

struct RawScore {
    mode: u8,
    beatmap_md5: String,
    player: String,
    counts: [u16; 4],
    max_combo: u16,
    mods: u32,
    ticks: i64,
}

fn read_scores(bytes: &[u8], found: &mut dyn FnMut(RawScore)) -> Option<()> {
    const TARGET_PRACTICE: u32 = 1 << 23;
    let mut r = Reader(bytes);
    r.i32()?;
    for _ in 0..r.count()? {
        r.string()?;
        for _ in 0..r.count()? {
            let mode = r.u8()?;
            r.i32()?;
            let beatmap_md5 = r.string()?;
            let player = r.string()?;
            r.string()?;
            let (great, ok, meh) = (r.u16()?, r.u16()?, r.u16()?);
            r.skip(4)?;
            let miss = r.u16()?;
            r.i32()?;
            let max_combo = r.u16()?;
            r.u8()?;
            let mods = r.i32()? as u32;
            r.string()?;
            let ticks = r.i64()?;
            r.skip(4 + 8)?;
            if mods & TARGET_PRACTICE != 0 {
                r.skip(8)?;
            }
            found(RawScore { mode, beatmap_md5, player, counts: [great, ok, meh, miss], max_combo, mods, ticks });
        }
    }
    Some(())
}
