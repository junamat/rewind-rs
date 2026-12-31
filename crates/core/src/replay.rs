//! Reader for `.osr` replays from both osu!stable and osu!lazer.

use crate::math::{Vec2, vec2};
use crate::mods::{Mod, Mods};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;

const FIRST_LAZER_VERSION: i32 = 30_000_000;

/// Buttons held in a frame. osu!stable also sets the mouse bit when a key is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons(pub u8);

impl Buttons {
    pub const M1: u8 = 1;
    pub const M2: u8 = 2;
    pub const K1: u8 = 4;
    pub const K2: u8 = 8;

    pub fn left(self) -> bool {
        self.0 & (Self::M1 | Self::K1) != 0
    }

    pub fn right(self) -> bool {
        self.0 & (Self::M2 | Self::K2) != 0
    }

    pub fn any(self) -> bool {
        self.left() || self.right()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub time: f64,
    pub pos: Vec2,
    pub buttons: Buttons,
}

/// Counts stored in the replay, keyed by osu!lazer's result names (`great`, `miss`, …).
pub type Statistics = HashMap<String, i64>;

#[derive(Clone, Debug)]
pub struct Replay {
    pub version: i32,
    pub mode: u8,
    pub beatmap_md5: String,
    pub player: String,
    pub score: i64,
    pub max_combo: u16,
    pub mods: Mods,
    /// .NET ticks, UTC.
    pub date: i64,
    pub statistics: Statistics,
    /// Empty unless the replay was made in osu!lazer.
    pub client_version: String,
    pub frames: Vec<Frame>,
}

impl Replay {
    /// Whether the play was made in osu!lazer. The website also re-exports osu!stable plays with a
    /// lazer version number, but those have the Classic mod and no client version.
    pub fn is_lazer(&self) -> bool {
        self.version >= FIRST_LAZER_VERSION && (!self.client_version.is_empty() || !self.mods.has("CL"))
    }

    /// Replays store times without the offset that old beatmaps have, so it has to be added back.
    pub fn shift(&mut self, offset: f64) {
        for frame in &mut self.frames {
            frame.time += offset;
        }
    }

    pub fn count(&self, result: &str) -> i64 {
        self.statistics.get(result).copied().unwrap_or(0)
    }

    pub fn end_time(&self) -> f64 {
        self.frames.last().map_or(0.0, |f| f.time)
    }

    /// Index of the last frame at or before `time`.
    pub fn frame_at(&self, time: f64) -> Option<usize> {
        self.frames.partition_point(|f| f.time <= time).checked_sub(1)
    }

    /// Cursor position, interpolated between frames like osu! does during playback.
    pub fn cursor_at(&self, time: f64) -> Option<Vec2> {
        let Some(i) = self.frame_at(time) else { return self.frames.first().map(|f| f.pos) };
        let a = self.frames[i];
        let Some(b) = self.frames.get(i + 1) else { return Some(a.pos) };
        if b.time <= a.time {
            return Some(a.pos);
        }
        Some(a.pos.lerp(b.pos, ((time - a.time) / (b.time - a.time)) as f32))
    }

    pub fn parse(bytes: &[u8]) -> Result<Replay, ReplayError> {
        let mut r = Reader { bytes, at: 0 };
        let mode = r.u8()?;
        let version = r.i32()?;
        let beatmap_md5 = r.string()?;
        let player = r.string()?;
        let _replay_md5 = r.string()?;
        let counts = [r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?, r.u16()?];
        let score = r.i32()? as i64;
        let max_combo = r.u16()?;
        let _perfect = r.u8()?;
        let mod_bits = r.i32()? as u32;
        let _life = r.string()?;
        let date = r.i64()?;
        let frames = r.blob()?;
        // The online id was 32 bits wide in old versions.
        if version >= 20_140_721 {
            r.i64()?;
        } else if version >= 20_121_008 {
            r.i32()?;
        }

        let mut replay = Replay {
            version,
            mode,
            beatmap_md5,
            player,
            score,
            max_combo,
            mods: Mods::from_legacy(mod_bits),
            date,
            statistics: [("great", 0), ("ok", 1), ("meh", 2), ("miss", 5)]
                .into_iter()
                .map(|(name, i)| (name.to_owned(), counts[i] as i64))
                .collect(),
            client_version: String::new(),
            frames: parse_frames(&decompress(frames)?),
        };

        if version >= FIRST_LAZER_VERSION {
            if version > FIRST_LAZER_VERSION {
                let info = decompress(r.blob()?)?;
                let info: ScoreInfo = serde_json::from_slice(&info).map_err(|_| ReplayError::Corrupt)?;
                replay.mods = Mods(info.mods);
                if !info.statistics.is_empty() {
                    replay.statistics = info.statistics;
                }
                replay.client_version = info.client_version;
            }
        } else {
            replay.mods = replay.mods.with_classic();
        }
        Ok(replay)
    }
}

/// Extra data that osu!lazer appends to the replay as compressed JSON.
#[derive(Deserialize)]
struct ScoreInfo {
    #[serde(default)]
    mods: Vec<Mod>,
    #[serde(default)]
    statistics: Statistics,
    #[serde(default)]
    client_version: String,
}

#[derive(Debug, PartialEq)]
pub enum ReplayError {
    Truncated,
    Corrupt,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "the replay file is incomplete"),
            Self::Corrupt => write!(f, "the replay file is damaged"),
        }
    }
}

impl std::error::Error for ReplayError {}

fn decompress(bytes: &[u8]) -> Result<Vec<u8>, ReplayError> {
    let mut out = Vec::new();
    if !bytes.is_empty() {
        lzma_rs::lzma_decompress(&mut &bytes[..], &mut out).map_err(|_| ReplayError::Corrupt)?;
    }
    Ok(out)
}

fn parse_frames(data: &[u8]) -> Vec<Frame> {
    let text = String::from_utf8_lossy(data);
    let mut time = 0i64;
    let mut frames: Vec<Frame> = Vec::new();
    for entry in text.split(',') {
        let mut parts = entry.split('|');
        let (Some(delta), Some(x), Some(y), Some(buttons)) = (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // The random seed is stored as a fake frame.
        if delta == "-12345" {
            continue;
        }
        let delta = delta.parse::<i64>().ok().or_else(|| delta.parse::<f64>().ok().map(|d| d.round() as i64));
        let (Some(delta), Ok(x), Ok(y), Ok(buttons)) =
            (delta, x.parse::<f32>(), y.parse::<f32>(), buttons.parse::<i32>())
        else {
            continue;
        };
        time += delta;
        frames.push(Frame { time: time as f64, pos: vec2(x, y), buttons: Buttons(buttons as u8) });
    }

    // Quirks of how osu!stable writes the first frames, handled the same way osu!lazer does.
    if frames.len() >= 2 && frames[1].time < frames[0].time {
        frames[1].time = frames[0].time;
        frames[0].time = 0.0;
    }
    if frames.len() >= 3 && frames[0].time > frames[2].time {
        frames[0].time = frames[2].time;
        frames[1].time = frames[2].time;
    }
    for i in [1, 0] {
        if frames.get(i).is_some_and(|f| f.pos == vec2(256.0, -500.0)) {
            frames.remove(i);
        }
    }
    let mut last = f64::NEG_INFINITY;
    frames.retain(|f| {
        let keep = f.time >= last;
        if keep {
            last = f.time;
        }
        keep
    });
    frames
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ReplayError> {
        let end = self.at.checked_add(n).ok_or(ReplayError::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(ReplayError::Truncated)?;
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ReplayError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, ReplayError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, ReplayError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, ReplayError> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    fn i64(&mut self) -> Result<i64, ReplayError> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    fn blob(&mut self) -> Result<&'a [u8], ReplayError> {
        let len = self.i32()?;
        self.take(len.max(0) as usize)
    }

    fn string(&mut self) -> Result<String, ReplayError> {
        if self.u8()? != 0x0b {
            return Ok(String::new());
        }
        let (mut len, mut shift) = (0usize, 0);
        loop {
            let byte = self.u8()?;
            len |= ((byte & 0x7f) as usize) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
            if shift > 28 {
                return Err(ReplayError::Corrupt);
            }
        }
        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_cumulative_and_skip_the_seed() {
        let frames = parse_frames(b"0|256|-500|0,-1|256|-500|0,100|10|20|0,16|11|21|5,-12345|0|0|123");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].time, 99.0);
        assert_eq!(frames[1].time, 115.0);
        assert!(frames[1].buttons.left() && !frames[1].buttons.right());
    }

    #[test]
    fn truncated_files_are_an_error() {
        assert_eq!(Replay::parse(&[0, 1, 2]).unwrap_err(), ReplayError::Truncated);
    }
}
