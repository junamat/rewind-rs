//! Compares the computed score with the one stored in each local replay.
//!
//! `cargo run --release --example score -- [lazer|stable] [-v]`

use rewind_core::score::{Balance, ScoreTimeline};
use rewind_core::{beatmap::Beatmap, playable::Playable, replay::Replay, sim, stats::Timeline};
use rewind_library::{Client, Score, open_clients};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Leaves cores free, since the game is often running at the same time.
const THREADS: usize = 6;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verbose = args.iter().any(|a| a == "-v");
    for client in open_clients(None, None) {
        let kind = client.kind().to_string();
        if args.iter().any(|a| a == "lazer" || a == "stable") && !args.contains(&kind) {
            continue;
        }
        let scores = client.scores().unwrap_or_default();
        let next = AtomicUsize::new(0);
        // Relative error of every play whose judgements were reproduced exactly.
        let errors: Mutex<BTreeMap<String, Vec<f64>>> = Mutex::default();
        std::thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    while let Some(score) = scores.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if let Some((group, error)) = check(&*client, score, verbose) {
                            errors.lock().unwrap().entry(group).or_default().push(error);
                        }
                    }
                });
            }
        });
        println!("== {kind}\n{:<24}{:>6}{:>8}{:>12}{:>12}", "group", "plays", "exact", "median", "worst");
        for (group, mut list) in errors.into_inner().unwrap() {
            list.sort_by(f64::total_cmp);
            println!(
                "{group:<24}{:>6}{:>7.1}%{:>11.4}%{:>11.4}%",
                list.len(),
                100.0 * list.iter().filter(|e| **e == 0.0).count() as f64 / list.len() as f64,
                100.0 * list[list.len() / 2],
                100.0 * list[list.len() - 1]
            );
        }
    }
}

fn check(client: &dyn Client, score: &Score, verbose: bool) -> Option<(String, f64)> {
    let files = client.find_beatmap(&score.beatmap_md5).ok()??;
    let beatmap = Beatmap::parse(&std::fs::read(files.osu).ok()?).ok()?;
    let mut replay = Replay::parse(&std::fs::read(&score.replay).ok()?).ok()?;
    // Plays from osu!stable exported by osu!lazer carry its estimate of V3, not a real result.
    let estimated = !replay.is_lazer() && replay.version >= 30_000_000;
    if replay.score == 0 || replay.frames.is_empty() || estimated {
        return None;
    }
    replay.shift(beatmap.time_offset());
    let map = Playable::new(&beatmap, &replay.mods);
    let rules = sim::Rules::new(&map, &replay.mods, &replay);
    let result = sim::simulate(&map, &replay, rules);
    let totals = Timeline::new(&map, &result, &rules).last();
    let counts = [("great", totals.great), ("ok", totals.ok), ("meh", totals.meh), ("miss", totals.miss)];
    let mut exact = replay.max_combo as u32 == totals.max_combo;
    exact &= counts.iter().all(|&(name, n)| replay.count(name) == n as i64);
    if replay.is_lazer() && !rules.classic_sliders {
        exact &= replay.count("slider_tail_hit") == totals.tails_hit as i64;
        exact &= replay.count("large_tick_hit") == totals.ticks_hit as i64;
    }
    if !exact {
        return None;
    }

    let balance = Balance::at_version(replay.version);
    let points = ScoreTimeline::new(&beatmap, &map, &replay, &result, &rules, &replay.mods, balance).last();
    let spinners = if map.objects.iter().any(|o| o.is_spinner()) { " spinners" } else { "" };
    let (name, computed) = if replay.is_lazer() {
        (format!("V3 {balance:?}"), points.v3)
    } else if replay.mods.has("SV2") {
        ("V2".into(), points.v2)
    } else {
        ("V1".into(), points.v1)
    };
    let error = (computed as f64 - replay.score as f64).abs() / replay.score as f64;
    if verbose && error != 0.0 {
        let mods: String = replay.mods.0.iter().map(|m| m.acronym.as_str()).collect();
        println!(
            "{name}{spinners} v{} +{mods} {} [{}] {}→{computed} ({:+}) {counts:?} combo {}",
            replay.version,
            score.title,
            score.difficulty,
            replay.score,
            computed as i64 - replay.score,
            replay.max_combo
        );
    }
    Some((format!("{name}{spinners}"), error))
}
