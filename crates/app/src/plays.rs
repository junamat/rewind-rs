//! Which plays the library shows, and in which order.

use chrono::{DateTime, Local};
use rewind_core::replay::Replay;
use rewind_library::Score;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Map,
    Stars,
    Mods,
    Accuracy,
    Misses,
    Combo,
    Date,
}

impl Column {
    /// Whether the interesting plays are the ones with the highest value.
    pub fn starts_descending(self) -> bool {
        !matches!(self, Column::Map | Column::Mods | Column::Misses)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub search: String,
    pub today: bool,
    pub with_misses: bool,
    /// Only the plays of the folder with this name.
    pub source: Option<String>,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Filter::default()
    }

    /// Every word has to be in the names, or be mods like `+HDDT`.
    fn matches(&self, score: &Score, words: &[String], today: impl Fn(i64) -> bool) -> bool {
        let mods = |word: &str| {
            let Some(mods) = word.strip_prefix('+') else { return false };
            let mods = mods.to_uppercase();
            let mut pairs = mods.as_bytes().chunks(2);
            pairs.all(|m| std::str::from_utf8(m).is_ok_and(|m| m.len() < 2 || score.mods.has(m)))
        };
        if self.source.as_ref().is_some_and(|s| **s != *score.source)
            || (self.with_misses && score.misses == 0)
            || (self.today && !today(score.date))
        {
            return false;
        }
        let names = [&score.title, &score.artist, &score.difficulty, &score.player].map(|t| t.to_lowercase());
        words
            .iter()
            .all(|w| names.iter().any(|n| n.contains(w.as_str())) || mods(w) || score.mods.has(&w.to_uppercase()))
    }
}

/// The play of a replay file, which may be a copy that was exported from the client.
pub fn find<'a>(scores: &'a [Score], path: &Path, replay: Option<&Replay>) -> Option<&'a Score> {
    // From .NET ticks to seconds since the Unix epoch.
    let seconds = |ticks: i64| (ticks - 621_355_968_000_000_000) / 10_000_000;
    let is_copy = |s: &&Score, r: &Replay| s.beatmap_md5 == r.beatmap_md5 && (s.date - seconds(r.date)).abs() <= 1;
    let stored = scores.iter().find(|s| s.replay == path);
    stored.or_else(|| replay.and_then(|r| scores.iter().find(|s| is_copy(s, r))))
}

pub fn local(date: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp(date, 0).map(|d| d.with_timezone(&Local))
}

/// Groups the plays that pass the filter. By date, only the plays of a beatmap that were made in a
/// row go together. In any other order, all the plays of a beatmap do: both the groups and the plays inside of them
/// are sorted, so the first play of each group is the one that decides its place.
pub fn arrange(scores: &[Score], filter: &Filter, column: Column, descending: bool) -> Vec<Vec<usize>> {
    let words: Vec<String> = filter.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let now = Local::now().date_naive();
    let today = |date: i64| local(date).is_some_and(|d| d.date_naive() == now);
    let mut shown: Vec<usize> = (0..scores.len()).filter(|&i| filter.matches(&scores[i], &words, today)).collect();
    shown.sort_by(|&a, &b| {
        let (a, b) = (&scores[a], &scores[b]);
        let order = compare(a, b, column);
        // Among equals, the most recent goes first in both directions.
        if descending { order.reverse() } else { order }.then(b.date.cmp(&a.date))
    });

    if column == Column::Date {
        let day = |i: usize| local(scores[i].date).map(|d| d.date_naive());
        let is_retry = |a: &usize, b: &usize| {
            let (a_score, b_score) = (&scores[*a], &scores[*b]);
            a_score.beatmap_md5 == b_score.beatmap_md5 && a_score.client == b_score.client && day(*a) == day(*b)
        };
        return shown.chunk_by(is_retry).map(<[usize]>::to_vec).collect();
    }

    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut position: HashMap<&str, usize> = HashMap::new();
    for i in shown {
        let group = *position.entry(&scores[i].beatmap_md5).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[group].push(i);
    }
    groups
}

fn compare(a: &Score, b: &Score, column: Column) -> Ordering {
    let mods = |s: &Score| s.mods.0.iter().map(|m| m.acronym.clone()).collect::<String>();
    match column {
        Column::Map => (a.title.to_lowercase(), &a.difficulty).cmp(&(b.title.to_lowercase(), &b.difficulty)),
        Column::Stars => a.stars.unwrap_or(0.0).total_cmp(&b.stars.unwrap_or(0.0)),
        Column::Mods => mods(a).cmp(&mods(b)),
        Column::Accuracy => a.accuracy.total_cmp(&b.accuracy),
        Column::Misses => a.misses.cmp(&b.misses),
        Column::Combo => a.max_combo.cmp(&b.max_combo),
        Column::Date => a.date.cmp(&b.date),
    }
}

/// The plays made between two versions of the list, most recent first.
pub fn added<'a>(before: &[Score], now: &'a [Score]) -> Vec<&'a Score> {
    let newest = before.iter().map(|s| s.date).max().unwrap_or(i64::MAX);
    now.iter().filter(|s| s.date > newest).collect()
}

/// The play before or after another one in time. The list has to be sorted by date.
pub fn neighbour<'a>(scores: &'a [Score], replay: &Path, older: bool) -> Option<&'a Score> {
    let at = scores.iter().position(|s| s.replay == replay)?;
    if older { scores.get(at + 1) } else { scores.get(at.checked_sub(1)?) }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use rewind_core::mods::Mods;
    use rewind_library::ClientKind;

    fn play(map: &str, date: i64, accuracy: f64, misses: u32, mods: &str) -> Score {
        Score {
            client: ClientKind::Lazer,
            source: "lazer".into(),
            replay: format!("/{map}-{date}").into(),
            beatmap_md5: map.into(),
            title: format!("Song {map}"),
            artist: "Someone".into(),
            difficulty: "Insane".into(),
            player: "me".into(),
            stars: Some(5.0),
            mods: Mods::from_json(mods),
            accuracy,
            misses,
            max_combo: 100,
            failed: false,
            date,
            background: None,
        }
    }

    pub fn plays() -> Vec<Score> {
        let hddt = r#"[{"acronym":"HD"},{"acronym":"DT"}]"#;
        vec![
            play("a", 50, 0.90, 3, hddt),
            play("b", 40, 0.99, 0, "[]"),
            play("a", 30, 0.95, 1, r#"[{"acronym":"HD"}]"#),
            play("c", 20, 0.80, 9, "[]"),
        ]
    }

    #[test]
    fn plays_of_a_map_go_together() {
        let all = Filter::default();
        assert_eq!(arrange(&plays(), &all, Column::Accuracy, false), [vec![3], vec![0, 2], vec![1]]);
        assert_eq!(arrange(&plays(), &all, Column::Accuracy, true), [vec![1], vec![2, 0], vec![3]]);
        assert_eq!(arrange(&plays(), &all, Column::Misses, false), [vec![1], vec![2, 0], vec![3]]);
    }

    #[test]
    fn by_date_only_retries_go_together() {
        let all = Filter::default();
        let mut plays = plays();
        assert_eq!(arrange(&plays, &all, Column::Date, true), [[0], [1], [2], [3]]);
        plays.swap(1, 2);
        (plays[1].date, plays[2].date) = (45, 40);
        assert_eq!(arrange(&plays, &all, Column::Date, true), [vec![0, 1], vec![2], vec![3]]);
        plays[1].client = ClientKind::Stable;
        assert_eq!(arrange(&plays, &all, Column::Date, true), [[0], [1], [2], [3]]);
        plays[1].client = ClientKind::Lazer;
        plays[0].date += 3 * 24 * 60 * 60;
        assert_eq!(arrange(&plays, &all, Column::Date, true), [[0], [1], [2], [3]]);
    }

    #[test]
    fn filters_combine() {
        let find = |search: &str, with_misses| {
            let filter = Filter { search: search.into(), with_misses, ..Default::default() };
            arrange(&plays(), &filter, Column::Misses, true)
        };
        assert_eq!(find("+hddt", false), [[0]]);
        assert_eq!(find("+hd", false), [[0, 2]]);
        assert_eq!(find("HD song", false), [[0, 2]]);
        assert_eq!(find("insane", true), [vec![3], vec![0, 2]]);
        assert_eq!(find("song b", true), [[0; 0]; 0]);
        let other = Filter { source: Some("stable".into()), ..Default::default() };
        assert!(arrange(&plays(), &other, Column::Date, true).is_empty());
        let today = Filter { today: true, ..Default::default() };
        assert!(arrange(&plays(), &today, Column::Date, true).is_empty());
    }

    #[test]
    fn new_plays_and_neighbours() {
        let now = plays();
        assert_eq!(added(&now[2..], &now).iter().map(|s| s.date).collect::<Vec<_>>(), [50, 40]);
        // Nothing is new the first time.
        assert!(added(&[], &now).is_empty());
        assert_eq!(neighbour(&now, &now[1].replay, true).map(|s| s.date), Some(30));
        assert_eq!(neighbour(&now, &now[0].replay, false).map(|s| s.date), None);
    }
}
