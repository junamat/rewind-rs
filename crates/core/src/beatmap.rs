//! Parser for the parts of the `.osu` format that matter to osu!standard gameplay.

use crate::math::{Vec2, vec2};
use crate::path::{ControlPoint, PathType};
use std::fmt;

/// First beatmap version written by osu!lazer, which allows fractional coordinates.
const FIRST_LAZER_VERSION: i32 = 128;
const EARLY_VERSION_OFFSET: f64 = 24.0;

#[derive(Clone, Copy, Debug)]
pub struct Difficulty {
    pub hp: f32,
    pub cs: f32,
    pub od: f32,
    pub ar: f32,
    pub slider_multiplier: f64,
    pub slider_tick_rate: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct TimingPoint {
    pub time: f64,
    pub beat_length: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct VelocityPoint {
    pub time: f64,
    pub multiplier: f64,
    pub generate_ticks: bool,
}

#[derive(Clone, Debug)]
pub enum RawKind {
    Circle,
    Slider { control: Vec<ControlPoint>, length: Option<f64>, repeats: usize },
    Spinner { end_time: f64 },
}

#[derive(Clone, Debug)]
pub struct RawObject {
    pub time: f64,
    pub pos: Vec2,
    pub new_combo: bool,
    pub combo_offset: usize,
    pub kind: RawKind,
}

#[derive(Clone, Debug)]
pub struct Beatmap {
    pub version: i32,
    pub mode: i32,
    pub title: String,
    pub artist: String,
    pub creator: String,
    pub difficulty_name: String,
    pub audio_file: String,
    pub background_file: String,
    /// Where the song starts in the menus of osu!, if the mapper chose it.
    pub preview_time: Option<f64>,
    pub stack_leniency: f32,
    pub difficulty: Difficulty,
    pub timing: Vec<TimingPoint>,
    pub velocity: Vec<VelocityPoint>,
    pub combo_colours: Vec<[u8; 3]>,
    pub objects: Vec<RawObject>,
    /// Start and end of each break.
    pub breaks: Vec<(f64, f64)>,
}

#[derive(Debug)]
pub enum BeatmapError {
    /// The file does not start with `osu file format v…`.
    MissingHeader,
    /// The beatmap belongs to another game mode.
    UnsupportedMode(i32),
    NoObjects,
}

impl fmt::Display for BeatmapError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::MissingHeader => write!(f, "this is not an .osu file"),
            Self::UnsupportedMode(_) => write!(f, "only osu!standard beatmaps are supported"),
            Self::NoObjects => write!(f, "the beatmap has no hit objects"),
        }
    }
}

impl std::error::Error for BeatmapError {}

impl Beatmap {
    pub fn parse(bytes: &[u8]) -> Result<Beatmap, BeatmapError> {
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        let version = lines
            .by_ref()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .and_then(|l| l.strip_prefix("osu file format v"))
            .and_then(|v| v.trim().parse::<i32>().ok())
            .ok_or(BeatmapError::MissingHeader)?;

        let mut parser = Parser::new(version);
        parser.offset = parser.map.time_offset();
        for line in lines {
            parser.line(line);
        }
        parser.finish()
    }

    /// Offset that osu! adds to every time in maps older than version 5.
    pub fn time_offset(&self) -> f64 {
        if self.version < 5 { EARLY_VERSION_OFFSET } else { 0.0 }
    }

    /// Beat length in effect at `time`. The first point also covers everything before it.
    pub fn beat_length_at(&self, time: f64) -> f64 {
        let i = self.timing.partition_point(|p| p.time <= time);
        self.timing.get(i.saturating_sub(1)).map_or(1000.0, |p| p.beat_length)
    }

    pub fn velocity_at(&self, time: f64) -> (f64, bool) {
        let i = self.velocity.partition_point(|p| p.time <= time);
        i.checked_sub(1).map_or((1.0, true), |i| (self.velocity[i].multiplier, self.velocity[i].generate_ticks))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Metadata,
    Difficulty,
    Events,
    TimingPoints,
    Colours,
    HitObjects,
    Other,
}

struct Parser {
    section: Section,
    offset: f64,
    has_ar: bool,
    /// Green or red line already seen at a given time, so that green lines win over red ones.
    velocity_is_inherited: Vec<bool>,
    colours: Vec<(usize, [u8; 3])>,
    map: Beatmap,
}

impl Parser {
    fn new(version: i32) -> Self {
        Parser {
            section: Section::Other,
            offset: 0.0,
            has_ar: false,
            velocity_is_inherited: Vec::new(),
            colours: Vec::new(),
            map: Beatmap {
                version,
                mode: 0,
                title: String::new(),
                artist: String::new(),
                creator: String::new(),
                difficulty_name: String::new(),
                audio_file: String::new(),
                background_file: String::new(),
                preview_time: None,
                stack_leniency: 0.7,
                difficulty: Difficulty {
                    hp: 5.0,
                    cs: 5.0,
                    od: 5.0,
                    ar: 5.0,
                    slider_multiplier: 1.4,
                    slider_tick_rate: 1.0,
                },
                timing: Vec::new(),
                velocity: Vec::new(),
                combo_colours: Vec::new(),
                objects: Vec::new(),
                breaks: Vec::new(),
            },
        }
    }

    fn line(&mut self, line: &str) {
        let line = line.trim_end();
        if line.trim().is_empty() || line.starts_with("//") {
            return;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            self.section = match name {
                "General" => Section::General,
                "Metadata" => Section::Metadata,
                "Difficulty" => Section::Difficulty,
                "Events" => Section::Events,
                "TimingPoints" => Section::TimingPoints,
                "Colours" => Section::Colours,
                "HitObjects" => Section::HitObjects,
                _ => Section::Other,
            };
            return;
        }
        // Malformed lines are skipped, which is what both clients do.
        let _ = match self.section {
            Section::General => self.general(line),
            Section::Metadata => self.metadata(line),
            Section::Difficulty => self.difficulty(line),
            Section::Events => self.event(line),
            Section::TimingPoints => self.timing_point(line),
            Section::Colours => self.colour(line),
            Section::HitObjects => self.hit_object(line),
            Section::Other => Some(()),
        };
    }

    fn general(&mut self, line: &str) -> Option<()> {
        let (key, value) = key_value(line)?;
        match key {
            "AudioFilename" => self.map.audio_file = value.replace('\\', "/"),
            "StackLeniency" => self.map.stack_leniency = value.parse().ok()?,
            "PreviewTime" => {
                let time = value.parse::<f64>().ok()?;
                self.map.preview_time = (time >= 0.0).then_some(time + self.offset);
            }
            "Mode" => self.map.mode = value.parse().ok()?,
            _ => {}
        }
        Some(())
    }

    fn metadata(&mut self, line: &str) -> Option<()> {
        let (key, value) = key_value(line)?;
        let field = match key {
            "Title" => &mut self.map.title,
            "Artist" => &mut self.map.artist,
            "Creator" => &mut self.map.creator,
            "Version" => &mut self.map.difficulty_name,
            _ => return Some(()),
        };
        *field = value.to_owned();
        Some(())
    }

    fn difficulty(&mut self, line: &str) -> Option<()> {
        let (key, value) = key_value(line)?;
        let d = &mut self.map.difficulty;
        match key {
            "HPDrainRate" => d.hp = value.parse::<f32>().ok()?.clamp(0.0, 10.0),
            "CircleSize" => d.cs = value.parse::<f32>().ok()?.clamp(0.0, 10.0),
            "OverallDifficulty" => {
                d.od = value.parse::<f32>().ok()?.clamp(0.0, 10.0);
                if !self.has_ar {
                    d.ar = d.od;
                }
            }
            "ApproachRate" => {
                d.ar = value.parse::<f32>().ok()?.clamp(0.0, 10.0);
                self.has_ar = true;
            }
            "SliderMultiplier" => d.slider_multiplier = value.parse::<f64>().ok()?.clamp(0.4, 3.6),
            "SliderTickRate" => d.slider_tick_rate = value.parse::<f64>().ok()?.clamp(0.5, 8.0),
            _ => {}
        }
        Some(())
    }

    fn event(&mut self, line: &str) -> Option<()> {
        let mut parts = line.split(',');
        match parts.next()? {
            "0" | "Background" => {
                self.map.background_file = parts.nth(1)?.trim_matches('"').replace('\\', "/");
            }
            "2" | "Break" => {
                let mut time = || Some(parts.next()?.trim().parse::<f64>().ok()? + self.offset);
                let (start, end) = (time()?, time()?);
                self.map.breaks.push((start, end.max(start)));
            }
            _ => {}
        }
        Some(())
    }

    fn timing_point(&mut self, line: &str) -> Option<()> {
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let time = parts.first()?.parse::<f64>().ok()? + self.offset;
        let beat_length = parts.get(1)?.parse::<f64>().ok()?;
        let uninherited = parts.get(6).is_none_or(|v| v.starts_with('1'));

        if uninherited {
            if beat_length.is_nan() {
                return None;
            }
            let point = TimingPoint { time, beat_length: beat_length.clamp(6.0, 60000.0) };
            // Only the first red line at a given time counts.
            if self.map.timing.last().is_none_or(|p| p.time != time) {
                self.map.timing.push(point);
            }
        }

        let multiplier = if beat_length < 0.0 { 100.0 / -beat_length } else { 1.0 };
        let point =
            VelocityPoint { time, multiplier: multiplier.clamp(0.1, 10.0), generate_ticks: !beat_length.is_nan() };
        match self.map.velocity.last_mut() {
            Some(last) if last.time == time => {
                let inherited = self.velocity_is_inherited.last_mut()?;
                if !uninherited {
                    *last = point;
                    *inherited = true;
                }
            }
            _ => {
                self.map.velocity.push(point);
                self.velocity_is_inherited.push(!uninherited);
            }
        }
        Some(())
    }

    fn colour(&mut self, line: &str) -> Option<()> {
        let (key, value) = key_value(line)?;
        let index = key.strip_prefix("Combo")?.parse().ok()?;
        let mut rgb = value.split(',').map(|v| v.trim().parse::<u8>().ok());
        self.colours.push((index, [rgb.next()??, rgb.next()??, rgb.next()??]));
        Some(())
    }

    fn hit_object(&mut self, line: &str) -> Option<()> {
        let parts: Vec<&str> = line.split(',').collect();
        let coordinate = |s: &str| {
            let v = s.trim().parse::<f32>().ok()?;
            Some(if self.map.version >= FIRST_LAZER_VERSION { v } else { v.trunc() })
        };
        let pos = vec2(coordinate(parts.first()?)?, coordinate(parts.get(1)?)?);
        let time = parts.get(2)?.trim().parse::<f64>().ok()? + self.offset;
        let flags = parts.get(3)?.trim().parse::<i32>().ok()?;

        let kind = if flags & 1 != 0 {
            RawKind::Circle
        } else if flags & 2 != 0 {
            let repeats = parts.get(6)?.trim().parse::<i64>().ok()?;
            if repeats > 9000 {
                return None;
            }
            let length = parts.get(7).and_then(|v| v.trim().parse::<f64>().ok()).filter(|&l| l > 0.0);
            RawKind::Slider {
                control: parse_path(parts.get(5)?, pos, self.map.version)?,
                length,
                repeats: (repeats - 1).max(0) as usize,
            }
        } else if flags & 8 != 0 {
            let end = parts.get(5)?.trim().parse::<f64>().ok()? + self.offset;
            RawKind::Spinner { end_time: end.max(time) }
        } else {
            return None;
        };

        self.map.objects.push(RawObject {
            time,
            pos: if matches!(kind, RawKind::Spinner { .. }) { vec2(256.0, 192.0) } else { pos },
            new_combo: flags & 4 != 0,
            combo_offset: ((flags >> 4) & 7) as usize,
            kind,
        });
        Some(())
    }

    fn finish(mut self) -> Result<Beatmap, BeatmapError> {
        if self.map.mode != 0 {
            return Err(BeatmapError::UnsupportedMode(self.map.mode));
        }
        if self.map.objects.is_empty() {
            return Err(BeatmapError::NoObjects);
        }
        self.map.timing.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.map.velocity.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.map.objects.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.colours.sort_by_key(|c| c.0);
        self.map.combo_colours = self.colours.into_iter().map(|c| c.1).collect();
        Ok(self.map)
    }
}

fn key_value(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    Some((key.trim(), value.trim()))
}

fn parse_path(text: &str, origin: Vec2, version: i32) -> Option<Vec<ControlPoint>> {
    let mut points: Vec<Vec2> = Vec::new();
    let mut segments: Vec<(PathType, usize)> = Vec::new();
    for part in text.split('|') {
        if part.starts_with(|c: char| c.is_alphabetic()) {
            segments.push((path_type(part), points.len()));
            if points.is_empty() {
                points.push(Vec2::ZERO);
            }
        } else {
            let (x, y) = part.split_once(':')?;
            let (mut x, mut y) = (x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?);
            if version < FIRST_LAZER_VERSION {
                (x, y) = (x.trunc(), y.trunc());
            }
            points.push(vec2(x, y) - origin);
        }
    }

    let mut out = Vec::new();
    for (i, &(kind, start)) in segments.iter().enumerate() {
        let next = segments.get(i + 1).map(|s| s.1);
        let end_point = next.and_then(|n| points.get(n)).copied();
        convert_segment(kind, &points[start..next.unwrap_or(points.len())], end_point, version, &mut out);
    }
    (!out.is_empty()).then_some(out)
}

fn path_type(text: &str) -> PathType {
    match text.as_bytes()[0] {
        b'B' => match text[1..].parse::<usize>() {
            Ok(degree) if degree > 0 => PathType::BSpline(degree),
            _ => PathType::Bezier,
        },
        b'L' => PathType::Linear,
        b'P' => PathType::PerfectCurve,
        _ => PathType::Catmull,
    }
}

/// Applies osu!stable's edge cases and splits the segment wherever a point is repeated.
fn convert_segment(
    mut kind: PathType,
    points: &[Vec2],
    end_point: Option<Vec2>,
    version: i32,
    out: &mut Vec<ControlPoint>,
) {
    if points.is_empty() {
        return;
    }
    let legacy = version < FIRST_LAZER_VERSION;
    if kind == PathType::PerfectCurve {
        let count = points.len() + usize::from(end_point.is_some());
        if legacy {
            if count != 3 {
                kind = PathType::Bezier;
            } else {
                let (a, b, c) = (points[0], points[1], end_point.unwrap_or_else(|| points[2]));
                if ((b.y - a.y) * (c.x - a.x) - (b.x - a.x) * (c.y - a.y)).abs() <= 1e-3 {
                    kind = PathType::Linear;
                }
            }
        } else if count > 3 {
            kind = PathType::Bezier;
        }
    }

    let base = out.len();
    let mut kinds: Vec<Option<PathType>> = vec![None; points.len()];
    let mut keep = vec![true; points.len()];
    kinds[0] = Some(kind);
    let mut end = 0;
    while end + 1 < points.len() {
        end += 1;
        if points[end] != points[end - 1] || (kind == PathType::Catmull && end > 1 && legacy) || end == points.len() - 1
        {
            continue;
        }
        kinds[end - 1] = Some(kind);
        keep[end] = false;
    }
    out.extend(
        points
            .iter()
            .zip(kinds)
            .zip(keep)
            .filter(|(_, keep)| *keep)
            .map(|((&pos, kind), _)| ControlPoint { pos, kind }),
    );
    debug_assert!(out[base].kind.is_some());
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "osu file format v14

[General]
AudioFilename: audio.mp3
PreviewTime: 61500
StackLeniency: 0.5
Mode: 0

[Metadata]
Title:Test
Artist:Someone
Version:Insane

[Difficulty]
CircleSize:4
OverallDifficulty:8
SliderMultiplier:1.8

[Events]
0,0,\"bg.jpg\",0,0

[TimingPoints]
1000,500,4,2,1,60,1,0
1000,-50,4,2,1,60,0,0

[Colours]
Combo1 : 255,128,0

[HitObjects]
100,100,1000,5,0,0:0:0:0:
200,100,1500,2,0,B|300:100|300:100|400:200,1,180
256,192,3000,12,0,5000,0:0:0:0:
";

    #[test]
    fn parses_the_basics() {
        let map = Beatmap::parse(MAP.as_bytes()).unwrap();
        assert_eq!(map.audio_file, "audio.mp3");
        assert_eq!(map.background_file, "bg.jpg");
        assert_eq!(map.preview_time, Some(61500.0));
        let unset = Beatmap::parse(MAP.replace("61500", "-1").as_bytes()).unwrap();
        assert_eq!(unset.preview_time, None);
        assert_eq!(map.difficulty.ar, 8.0, "AR falls back to OD");
        assert_eq!(map.combo_colours, vec![[255, 128, 0]]);
        assert_eq!(map.objects.len(), 3);
        assert_eq!(map.beat_length_at(0.0), 500.0);
        assert_eq!(map.velocity_at(1000.0), (2.0, true));
        assert_eq!(map.velocity_at(999.0), (1.0, true));
    }

    #[test]
    fn repeated_points_split_the_path() {
        let map = Beatmap::parse(MAP.as_bytes()).unwrap();
        let RawKind::Slider { control, .. } = &map.objects[1].kind else { panic!("not a slider") };
        assert_eq!(control.len(), 3);
        assert_eq!(control[1].pos, vec2(100.0, 0.0));
        assert_eq!(control[1].kind, Some(PathType::Bezier));
    }

    #[test]
    fn rejects_other_modes_and_garbage() {
        let mania = MAP.replace("Mode: 0", "Mode: 3");
        assert!(matches!(Beatmap::parse(mania.as_bytes()), Err(BeatmapError::UnsupportedMode(3))));
        assert!(matches!(Beatmap::parse(b"hello"), Err(BeatmapError::MissingHeader)));
    }
}
