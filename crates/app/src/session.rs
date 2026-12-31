//! A replay loaded together with its beatmap and everything derived from both.

use rewind_core::analysis::{Analysis, Miss};
use rewind_core::beatmap::Beatmap;
use rewind_core::playable::Playable;
use rewind_core::replay::Replay;
use rewind_core::sim::{self, Outcome, Part, Rules, Ruleset, Simulation};
use rewind_core::stats::Timeline;
use rewind_library::{Client, MapFiles};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Things worth jumping to, in order of severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EventKind {
    Miss,
    SliderBreak,
    Meh,
    Ok,
}

impl EventKind {
    pub const ALL: [EventKind; 4] = [EventKind::Miss, EventKind::SliderBreak, EventKind::Meh, EventKind::Ok];
}

#[derive(Clone, Copy, Debug)]
pub struct Event {
    /// The moment to look at: the tap or the note itself, not when the game registered it.
    pub time: f64,
    pub kind: EventKind,
}

/// What happened to an object, for drawing it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Fate {
    /// When the circle or the slider head was judged, and whether it was hit.
    pub head: Option<(f64, bool)>,
    /// The 300, 100, 50 or miss that the object got.
    pub result: Option<(f64, Outcome)>,
}

/// osu!'s colours for beatmaps that do not choose any.
const DEFAULT_COLOURS: [[u8; 3]; 4] = [[255, 192, 0], [0, 202, 0], [18, 124, 255], [242, 24, 57]];

#[derive(Clone)]
pub struct Session {
    pub replay: Replay,
    pub title: String,
    pub artist: String,
    pub difficulty_name: String,
    pub map: Playable,
    pub combo_colours: Vec<[u8; 3]>,
    /// Whose rules judge the replay. It starts as the client it was made in.
    pub ruleset: Ruleset,
    pub rules: Rules,
    pub sim: Simulation,
    pub timeline: Timeline,
    pub analysis: Analysis,
    pub events: Vec<Event>,
    pub fates: Vec<Fate>,
    /// Relative difficulty along the map, between 0 and 1, evenly spaced from start to end.
    pub strain: Vec<f32>,
    /// Longest object, which bounds how far back to look for visible ones.
    pub longest: f64,
    pub audio: Option<PathBuf>,
    pub background: Option<PathBuf>,
    preview_time: Option<f64>,
}

impl Session {
    pub fn load(path: &Path, clients: &[Box<dyn Client>]) -> Result<Session, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("Could not read the replay: {e}"))?;
        let replay = Replay::parse(&bytes).map_err(|e| format!("Could not open the replay: {e}"))?;
        if replay.mode != 0 {
            return Err("Only osu!standard replays are supported".into());
        }
        if replay.frames.is_empty() {
            return Err("This replay has no cursor data".into());
        }
        let files = find_beatmap(&replay, path, clients)?;
        let bytes = std::fs::read(&files.osu).map_err(|e| format!("Could not read the beatmap: {e}"))?;
        let map = Beatmap::parse(&bytes).map_err(|e| format!("Could not open the beatmap: {e}"))?;
        Ok(Session::new(replay, &map, &files))
    }

    pub fn new(mut replay: Replay, beatmap: &Beatmap, files: &MapFiles) -> Session {
        replay.shift(beatmap.time_offset());
        let map = Playable::new(beatmap, &replay.mods);
        let rules = Rules::new(&map, &replay.mods, &replay);
        let sim = sim::simulate(&map, &replay, rules);
        let timeline = Timeline::new(&map, &sim, &rules);
        let analysis = Analysis::new(&map, &replay, &sim, &rules);
        Session {
            events: events(&sim, &analysis, &map),
            fates: fates(&map, &sim),
            strain: strain(&map),
            longest: map.objects.iter().map(|o| o.duration()).fold(0.0, f64::max),
            audio: files.resolve(&beatmap.audio_file),
            background: files.resolve(&beatmap.background_file),
            preview_time: beatmap.preview_time,
            title: beatmap.title.clone(),
            artist: beatmap.artist.clone(),
            difficulty_name: beatmap.difficulty_name.clone(),
            combo_colours: if beatmap.combo_colours.is_empty() {
                DEFAULT_COLOURS.to_vec()
            } else {
                beatmap.combo_colours.clone()
            },
            ruleset: Ruleset::of(&replay),
            replay,
            map,
            rules,
            sim,
            timeline,
            analysis,
        }
    }

    /// The same input judged with the rules of the given client.
    pub fn under(&self, ruleset: Ruleset) -> Session {
        let mut session = self.clone();
        let (map, replay) = (&self.map, &self.replay);
        session.ruleset = ruleset;
        session.rules = Rules::under(ruleset, map, &replay.mods, replay);
        session.sim = sim::simulate(map, replay, session.rules);
        session.timeline = Timeline::new(map, &session.sim, &session.rules);
        session.analysis = Analysis::new(map, replay, &session.sim, &session.rules);
        session.events = events(&session.sim, &session.analysis, map);
        session.fates = fates(map, &session.sim);
        session
    }

    pub fn end_time(&self) -> f64 {
        self.map.end_time().max(self.replay.end_time()) + 500.0
    }

    /// The part to show in the library: from the preview point of the map to the end of the play.
    pub fn preview(&self) -> (f64, f64) {
        let first = self.map.objects.first().map_or(0.0, |o| o.time) - self.map.preempt;
        let end = if self.is_unfinished() { self.replay.end_time() } else { self.map.end_time() };
        preview_part(self.preview_time, first, end + 500.0 * self.rules.rate)
    }

    /// Whether the play was failed or quit before the last note.
    pub fn is_unfinished(&self) -> bool {
        self.sim.reached < self.map.objects.len()
    }

    pub fn colour(&self, object: usize) -> [u8; 3] {
        self.combo_colours[self.map.objects[object].combo_index % self.combo_colours.len()]
    }

    /// The moment that explains a miss: its tap, or the note itself when there was none.
    pub fn moment(&self, miss: &Miss) -> f64 {
        miss.press.map_or(self.map.objects[miss.object].time, |p| self.sim.presses[p].time)
    }

    /// How visible the marks of a miss are, which stay for a moment and then fade.
    pub fn miss_opacity(&self, miss: &Miss, time: f64) -> f32 {
        let since = (time - self.moment(miss)) / self.rules.rate;
        1.0 - ((since - 450.0) / 250.0).clamp(0.0, 1.0) as f32
    }

    /// The miss to explain at `time`, if one has just happened.
    pub fn miss_at(&self, time: f64) -> Option<&Miss> {
        let linger = 700.0 * self.rules.rate;
        let shown = |m: &&Miss| (0.0..linger).contains(&(time - self.moment(m) + 0.5));
        self.analysis.misses.iter().filter(shown).max_by(|a, b| self.moment(a).total_cmp(&self.moment(b)))
    }

    /// Objects that may be visible at `time`.
    pub fn around(&self, time: f64, linger: f64) -> std::ops::Range<usize> {
        let objects = &self.map.objects;
        let first = objects.partition_point(|o| o.time < time - self.longest - linger);
        let end = objects.partition_point(|o| o.time - self.map.preempt <= time);
        first.min(end)..end
    }
}

/// `first` is when the first note appears.
fn preview_part(point: Option<f64>, first: f64, end: f64) -> (f64, f64) {
    // A play that was failed earlier never gets to the preview point.
    let start = point.filter(|p| *p < end).map_or(first, |p| p.max(first));
    (start, end.max(start + 1000.0))
}

fn find_beatmap(replay: &Replay, path: &Path, clients: &[Box<dyn Client>]) -> Result<MapFiles, String> {
    let mut problem = None;
    // The client of the replay is the most likely to have its beatmap.
    let mut clients: Vec<_> = clients.iter().collect();
    clients.sort_by_key(|c| !path.starts_with(c.folder()));
    for client in &clients {
        match client.find_beatmap(&replay.beatmap_md5) {
            Ok(Some(files)) => return Ok(files),
            Ok(None) => {}
            Err(e) => problem = Some(format!("Could not read {}: {e}", client.name())),
        }
    }
    // A beatmap next to the replay also works, even without osu! installed.
    let folder = path.parent().unwrap_or(Path::new("."));
    let beatmaps = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    for osu in beatmaps.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("osu"))).take(500) {
        if std::fs::read(&osu).is_ok_and(|b| rewind_library::md5_hex(&b) == replay.beatmap_md5) {
            return Ok(MapFiles::in_folder(osu));
        }
    }
    Err(problem.unwrap_or_else(|| {
        if clients.is_empty() {
            "osu! was not found on this computer. Add its folder in the settings.".into()
        } else {
            "You do not have the beatmap of this replay, or it was updated since then".into()
        }
    }))
}

fn events(sim: &Simulation, analysis: &Analysis, map: &Playable) -> Vec<Event> {
    // The moment of a missed circle or slider head is the tap that was meant for it.
    let explained: HashMap<usize, f64> = analysis
        .misses
        .iter()
        .map(|m| (m.object, m.press.map_or(map.objects[m.object].time, |p| sim.presses[p].time)))
        .collect();
    let breaks = sim.slider_breaks();
    let mut events: Vec<Event> = Vec::new();
    for (n, j) in sim.judgements.iter().enumerate() {
        let kind = match j.outcome {
            Outcome::Miss => EventKind::Miss,
            Outcome::TickMiss if breaks.binary_search(&n).is_ok() => EventKind::SliderBreak,
            Outcome::Meh => EventKind::Meh,
            Outcome::Ok => EventKind::Ok,
            _ => continue,
        };
        let is_tick = matches!(j.part, Part::Checkpoint(_));
        let time = explained.get(&j.object).copied().filter(|_| !j.outcome.is_hit() && !is_tick).unwrap_or(j.time);
        events.push(Event { time, kind });
    }
    events.sort_by(|a, b| a.time.total_cmp(&b.time));
    events
}

fn fates(map: &Playable, sim: &Simulation) -> Vec<Fate> {
    let mut fates = vec![Fate::default(); map.objects.len()];
    for j in &sim.judgements {
        let fate = &mut fates[j.object];
        let is_slider = map.objects[j.object].slider().is_some();
        if j.part == Part::SliderHead || (j.part == Part::Whole && !is_slider) {
            fate.head = Some((j.time, j.outcome.is_hit()));
        }
        if j.is_basic() {
            fate.result = Some((j.time, j.outcome));
        }
    }
    fates
}

/// A rough picture of where a map is hard, from how fast the cursor and the fingers have to move.
fn strain(map: &Playable) -> Vec<f32> {
    const POINTS: usize = 240;
    let (Some(first), Some(last)) = (map.objects.first(), map.objects.last()) else { return Vec::new() };
    let span = (last.end_time - first.time).max(1.0);
    let mut points = vec![0.0f32; POINTS];
    for pair in map.objects.windows(2) {
        let gap = (pair[1].time - pair[0].time).max(25.0) as f32;
        let jump = pair[0].end_pos().distance(pair[1].pos) / map.radius;
        let effort = (jump + 1.5) / gap;
        let at = ((pair[1].time - first.time) / span * (POINTS - 1) as f64) as usize;
        points[at.min(POINTS - 1)] += effort * effort.sqrt() * gap;
    }
    // Two passes of a small blur, so that single notes do not become spikes.
    for _ in 0..2 {
        let source = points.clone();
        for (i, p) in points.iter_mut().enumerate() {
            let near = &source[i.saturating_sub(1)..(i + 2).min(POINTS)];
            *p = near.iter().sum::<f32>() / near.len() as f32;
        }
    }
    let highest = points.iter().copied().fold(f32::MIN_POSITIVE, f32::max);
    points.iter().map(|p| p / highest).collect()
}

#[cfg(test)]
mod tests {
    use super::preview_part;

    #[test]
    fn the_preview_starts_at_its_point_if_the_play_got_there() {
        assert_eq!(preview_part(Some(60_000.0), 1000.0, 90_000.0), (60_000.0, 90_000.0));
        assert_eq!(preview_part(None, 1000.0, 90_000.0), (1000.0, 90_000.0));
        assert_eq!(preview_part(Some(0.0), 1000.0, 90_000.0), (1000.0, 90_000.0));
        assert_eq!(preview_part(Some(60_000.0), 1000.0, 30_000.0), (1000.0, 30_000.0));
    }
}
