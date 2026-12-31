//! Shows how the reasons for misses are distributed over the plays stored on this computer.
//!
//! Usage: `causes [lazer|stable] [plays]`

use rewind_core::{analysis::*, beatmap::Beatmap, playable::Playable, replay::Replay, sim};
use rewind_library::ClientKind;
use std::collections::BTreeMap;

fn main() {
    let mut args = std::env::args().skip(1);
    let kind = if args.next().as_deref() == Some("stable") { ClientKind::Stable } else { ClientKind::Lazer };
    let limit = args.next().and_then(|a| a.parse().ok()).unwrap_or(300);

    let clients = rewind_library::open_clients(None, None);
    let Some(client) = clients.iter().find(|c| c.kind() == kind) else { return eprintln!("osu!{kind} not found") };
    let mut causes: BTreeMap<Cause, usize> = BTreeMap::new();
    let mut plays = 0;
    for score in client.scores().unwrap_or_default().iter().take(limit) {
        let Some(files) = client.find_beatmap(&score.beatmap_md5).ok().flatten() else { continue };
        let Some(map) = std::fs::read(files.osu).ok().and_then(|b| Beatmap::parse(&b).ok()) else { continue };
        let Some(mut replay) = std::fs::read(&score.replay).ok().and_then(|b| Replay::parse(&b).ok()) else { continue };
        replay.shift(map.time_offset());
        let map = Playable::new(&map, &replay.mods);
        let rules = sim::Rules::new(&map, &replay.mods, &replay);
        let result = sim::simulate(&map, &replay, rules);
        for miss in Analysis::new(&map, &replay, &result, &rules).misses {
            *causes.entry(miss.cause).or_default() += 1;
        }
        plays += 1;
    }
    let total: usize = causes.values().sum();
    println!("{total} misses in {plays} plays");
    for cause in Cause::ALL {
        let count = causes.get(&cause).copied().unwrap_or(0);
        println!("{:>10}  {count:>6}  {:>5.1}%", cause.label(), count as f64 * 100.0 / total.max(1) as f64);
    }
}
