# rewind-rs

A replay analyzer for osu!standard that tells you **why** you missed. It is a rebuild in Rust of
[abstrakt8/rewind](https://github.com/abstrakt8/rewind), and works with osu!lazer and osu!stable.

![A miss explained in the analyzer](docs/analyzer.png)

## What it does

- Reads your plays straight from osu!lazer's and osu!stable's own files, without exporting anything, and from
  any other client that stores them like one of those.
  It never writes to their files.
- Plays the replay with its song at any speed, frame by frame if you want.
- Names the cause of every miss:

  | Aim | | Tapping | |
  |---|---|---|---|
  | overaim | went past the note | no tap | no key was pressed for it |
  | underaim | stopped short of it | early tap | tapped too early |
  | sideways | off to one side | late tap | tapped too late |
  | early aim | left before the tap | notelock | an earlier note was still blocking it |
  | late aim | arrived after the tap | extra tap | a tap that no note asked for |
  | rebound | landed on it and bounced out | stuck key | a key was still held from before |
  | wrong note | tapped a later one and came back | | |

  In a stream, unless you stop at each note, early aim is called overaim and late aim is called underaim.

- Opens with your last play, and keeps every other one in a library that you can search, filter and sort,
  with a silent preview of the selected play, its misses and their causes at a glance.
- Judges the same replay with the rules of osu!stable or osu!lazer, starting with those of the client
  it was played in, to see what note lock or slider rules would have changed.
- Marks each miss where it happened: on the playfield when the aim was wrong, on the key that was pressed
  when the tapping was. It also says by how much, such as "21% short of the edge" or "38 ms before the note".
- Shows the keys around each note, aim relative to the direction of the movement, hit errors, slider
  breaks, missed ticks and slider ends, and jumps between misses.
- Marks misses, slider breaks, 50s and 100s under the timeline. The funnel of the playback bar chooses which.

## Download

Get the latest build from the [releases](https://github.com/junamat/rewind-rs/releases), or from the
artifacts of the last successful [build](https://github.com/junamat/rewind-rs/actions).

On Linux it is an AppImage: make it executable with `chmod +x rewind-rs-x86_64.AppImage` and run it. On Windows
it is a single `.exe`.

It needs a graphics card with Vulkan, or DirectX 12 on Windows.

## In the background

Closing the window leaves an icon in the system tray, which only checks once a second whether there is a
new play. When you save the replay of a failed play, the window comes back with it at the last miss.
Finished maps do not interrupt you: they are there the next time you look. All of this can be changed in
the settings. Note that osu!lazer only keeps a failed play if you save its replay before retrying.

`rewind-rs --latest` shows the last play in the window that is already open, or in a new one. Bind it to a
key in your desktop to have it at hand, for example in Hyprland:

```lua
hl.bind("SUPER + R", hl.dsp.exec_cmd("rewind-rs --latest"))
```

## Shortcuts

| | |
|---|---|
| `Space` | Play or pause |
| `Q` / `E` | Previous or next miss |
| `A` / `D`, `←` / `→` | One frame back or forward (`Ctrl`: 1 ms, `Shift`: 1 s) |
| `W` / `S`, `↑` / `↓` | Faster or slower |
| Wheel | Move through the replay (`Ctrl`: speed, `Alt`: volume, `Shift`: zoom the key overlay) |
| `R` | Switch between the rules of stable and lazer |
| `F` / `H` / `M` | Hidden / side panel / mute |
| `Esc` | Library (also at the top left), or clear its search |
| `L` | Recent plays (also at the top left) |
| `Page Up` / `Page Down` | Newer or older play |
| `Ctrl+F` | Search in the library, where you can also just start typing |
| `Ctrl+O` | Open a replay |

You can also drop an `.osr` on the window or pass it as an argument.

## How accurate it is

Replays only store the cursor and the keys, so the hits are simulated again with the rules of the
client. The analyzer shows the simulated counts next to the stored ones. Compared with the plays of
one player:

| | Wrong judgements per 1,000 |
|---|---|
| osu!lazer | under 0.6 in nearly every version, mostly slider ends |
| osu!stable plays | 1.6 to 3.6 |

osu!stable's rules are an approximation deduced from osu!lazer's Classic mod and from stored results.
Beatmaps that abuse the format (Aspire) can differ a lot, and mods that move objects at random or
change the controls, such as Random, Target Practice or Relax, are not simulated. The analyzer warns
about those. `cargo run --release -p rewind-library --example check` repeats the comparison with your
own plays.

## Building

You need a recent stable Rust. On Linux, also ALSA's headers (`libasound2-dev` or `alsa-lib`).

```sh
cargo run --release -p rewind-rs
```

The code is split in three crates: `core` has the parsers, the simulation and the analysis; `library`
finds plays and beatmaps on the computer; `app` is the interface, with egui and its own wgpu renderer.

## Credits

- [abstrakt8/rewind](https://github.com/abstrakt8/rewind) (MIT), whose design and ideas this follows.
- [ppy/osu](https://github.com/ppy/osu) (MIT), the source of the rules and formulas.
- [Quicksand](https://github.com/andrew-paglinawan/QuicksandFamily) (SIL Open Font License) and Ubuntu
  (Ubuntu Font Licence), the lettering of lazer and stable. Their licences are in `crates/app/fonts`.

This project is not affiliated with osu! or ppy. MIT licensed.
