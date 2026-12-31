//! Simulates every replay in the local libraries and compares the result with what the game stored.
//!
//! `cargo run --release --example check -- [lazer|stable] [limit] [-v]`

use rewind_core::{beatmap::Beatmap, mods::Mods, playable::Playable, replay::Replay, sim, stats::Timeline};
use rewind_library::{Client, ClientKind, Score, open_clients};
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.iter().any(|a| a == "-v");
    let limit = args.iter().find_map(|a| a.parse().ok()).unwrap_or(usize::MAX);
    let only =
        |kind: ClientKind| !args.iter().any(|a| a == "lazer" || a == "stable") || args.contains(&kind.to_string());

    for client in open_clients(None, None) {
        if !only(client.kind()) {
            continue;
        }
        println!("== {} ({})", client.kind(), client.folder().display());
        let scores = match client.scores() {
            Ok(scores) => scores,
            Err(e) => {
                println!("{e}");
                continue;
            }
        };
        report(&*client, &scores[..scores.len().min(limit)], verbose);
    }
}

#[derive(Default)]
struct Group {
    total: usize,
    exact: usize,
    /// Sum of differences in the number of 300s, 100s, 50s and misses.
    wrong: i64,
    objects: i64,
}

/// Leaves cores free, since the game is often running at the same time.
const THREADS: usize = 6;

fn report(client: &dyn Client, scores: &[Score], verbose: bool) {
    let started = std::time::Instant::now();
    let next = AtomicUsize::new(0);
    let groups: Mutex<BTreeMap<String, Group>> = Mutex::default();
    // Scores of the same beatmap go together so that it is only parsed once.
    let mut by_map: HashMap<&str, Vec<&Score>> = HashMap::new();
    for score in scores {
        by_map.entry(&score.beatmap_md5).or_default().push(score);
    }
    let batches: Vec<_> = by_map.into_iter().collect();
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                while let Some((md5, scores)) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let map = client
                        .find_beatmap(md5)
                        .ok()
                        .flatten()
                        .and_then(|f| Beatmap::parse(&std::fs::read(f.osu).ok()?).ok());
                    for score in scores {
                        let (name, result) = check(map.as_ref(), score, verbose);
                        let mut groups = groups.lock().unwrap();
                        let group = groups.entry(name).or_default();
                        group.total += 1;
                        if let Some((wrong, exact, objects)) = result {
                            group.exact += usize::from(exact);
                            group.wrong += wrong;
                            group.objects += objects;
                        }
                    }
                }
            });
        }
    });

    println!("{:<28}{:>7}{:>7}{:>8}{:>10}", "group", "plays", "exact", "", "wrong/1k");
    for (name, g) in groups.lock().unwrap().iter() {
        println!(
            "{name:<28}{:>7}{:>7}{:>7.1}%{:>10.2}",
            g.total,
            g.exact,
            100.0 * g.exact as f64 / g.total as f64,
            1000.0 * g.wrong as f64 / g.objects.max(1) as f64
        );
    }
    println!("{:.1?}", started.elapsed());
}

fn check(map: Option<&Beatmap>, score: &Score, verbose: bool) -> (String, Option<(i64, bool, i64)>) {
    let Some(map) = map else { return ("(no beatmap)".into(), None) };
    let mut replay = match std::fs::read(&score.replay).map(|b| Replay::parse(&b)) {
        Ok(Ok(replay)) if !replay.frames.is_empty() => replay,
        _ => return ("(unreadable or empty)".into(), None),
    };
    replay.shift(map.time_offset());
    let mods: &Mods = &replay.mods;
    let playable = Playable::new(map, mods);
    let rules = sim::Rules::new(&playable, mods, &replay);
    let result = sim::simulate(&playable, &replay, rules);
    let totals = Timeline::new(&playable, &result, &rules).last();

    let mut pairs = vec![("great", totals.great), ("ok", totals.ok), ("meh", totals.meh), ("miss", totals.miss)];
    if replay.is_lazer() && !rules.classic_sliders {
        pairs.push(("slider_tail_hit", totals.tails_hit));
        pairs.push(("large_tick_hit", totals.ticks_hit));
        pairs.push(("large_tick_miss", totals.ticks_missed));
    }
    let wrong: i64 = pairs.iter().map(|(name, n)| (replay.count(name) - *n as i64).abs()).sum();
    let combo = replay.max_combo as i64 - totals.max_combo as i64;

    let kind = match mods.unsupported()[..] {
        [] if mods.has("CL") => "classic",
        [] => "normal",
        _ => "unsupported mods",
    };
    let version = replay.client_version.split('.').take(2).collect::<Vec<_>>().join(".");
    if verbose && (wrong != 0 || combo != 0) {
        let diff: Vec<String> = pairs
            .iter()
            .filter(|(name, n)| replay.count(name) != *n as i64)
            .map(|(name, n)| format!("{name} {}→{n}", replay.count(name)))
            .collect();
        let acronyms: String = mods.0.iter().map(|m| m.acronym.as_str()).collect();
        println!(
            "{kind} {version} v{} +{acronyms} {} [{}] {} | combo {}→{} | reached {}/{} | {}",
            replay.version,
            score.title,
            score.difficulty,
            diff.join(", "),
            replay.max_combo,
            totals.max_combo,
            result.reached,
            playable.objects.len(),
            score.replay.display()
        );
    }
    (format!("{kind:<17}{version}"), Some((wrong, wrong == 0 && combo == 0, result.reached as i64)))
}
