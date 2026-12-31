//! Panels over the playfield that explain what is happening in the replay.

use super::theme::*;
use crate::render::playfield::{GREAT, LEFT, MEH, MISS, OK, RIGHT, outcome_colour};
use crate::session::Session;
use crate::viewer::Viewer;
use egui::{
    Align2, Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};
use rewind_core::analysis::{Cause, Miss};
use rewind_core::sim::{Outcome, Ruleset, Side};

pub const PANEL_WIDTH: f32 = 232.0;
const PAD: f32 = 14.0;

fn heading(painter: &Painter, at: Pos2, text: &str) {
    painter.text(at, Align2::LEFT_CENTER, text, medium(11.0), DISABLED);
}

fn signed(value: f64) -> String {
    let rounded = value.round() as i64;
    if rounded > 0 {
        format!("+{rounded}")
    } else if rounded < 0 {
        format!("−{}", -rounded)
    } else {
        "0".into()
    }
}

/// Song, player and running totals. Returns the height it used.
pub fn stats(ui: &mut Ui, at: Pos2, viewer: &Viewer) -> f32 {
    let session = &viewer.session;
    let time = viewer.clock.now();
    let now = session.timeline.at(time);
    let last = session.timeline.last();
    let replay = &session.replay;
    let lazer = session.ruleset == Ruleset::Lazer;
    let unsupported = replay.mods.unsupported();

    let mut notes: Vec<(String, Color32)> = Vec::new();
    if session.is_unfinished() {
        notes.push(("The replay ends before the beatmap".into(), Color32::from_rgb(255, 183, 77)));
    }
    if !unsupported.is_empty() {
        let text = format!("{} is not simulated, so results differ", unsupported.join(", "));
        notes.push((text, Color32::from_rgb(255, 183, 77)));
    }
    let height = 334.0 + notes.len() as f32 * 18.0 + if notes.is_empty() { 0.0 } else { 6.0 };
    let rect = Rect::from_min_size(at, vec2(PANEL_WIDTH, height));
    glass(ui.painter(), rect);
    let painter = ui.painter();
    let (left, right) = (rect.left() + PAD, rect.right() - PAD);
    let width = right - left;

    let mut y = rect.top() + 12.0;
    painter.galley(pos2(left, y), elided(painter, &session.title, medium(15.0), TEXT, width), TEXT);
    y += 20.0;
    let subtitle = format!("[{}]  {}", session.difficulty_name, session.artist);
    painter.galley(pos2(left, y), elided(painter, &subtitle, regular(12.0), SECONDARY, width), SECONDARY);
    y += 29.0;
    let badges = mod_text(painter, &replay.mods, left, y, 13.0);
    let x = if badges > left { badges + 8.0 } else { left };
    let player = elided(painter, &replay.player, medium(13.0), PRIMARY, right - x);
    painter.galley(pos2(x, y - player.size().y * 0.5), player, PRIMARY);

    y += 34.0;
    let accuracy = if lazer { now.accuracy() } else { now.stable_accuracy() };
    painter.text(pos2(left, y), Align2::LEFT_CENTER, format!("{:.2}%", accuracy * 100.0), medium(28.0), TEXT);
    let combo = painter.text(pos2(right, y - 7.0), Align2::RIGHT_CENTER, format!("{}x", now.combo), medium(17.0), TEXT);
    painter.text(
        pos2(right, combo.bottom() + 7.0),
        Align2::RIGHT_CENTER,
        format!("max {}x", now.max_combo),
        regular(11.0),
        DISABLED,
    );

    // Counts so far, at the end, and as stored in the replay.
    y += 32.0;
    let column = |i: usize| left + 66.0 + (width - 66.0) / 4.0 * (i as f32 + 0.5);
    for (i, (name, tint)) in [("300", GREAT), ("100", OK), ("50", MEH), ("miss", MISS)].into_iter().enumerate() {
        painter.text(pos2(column(i), y), Align2::CENTER_CENTER, name, medium(11.0), colour(tint));
    }
    let stored = ["great", "ok", "meh", "miss"].map(|name| replay.count(name) as u32);
    let simulated = [last.great, last.ok, last.meh, last.miss];
    let simulation = match (session.is_original(), session.ruleset) {
        (true, _) => "Simulation",
        (false, Ruleset::Lazer) => "In lazer",
        (false, Ruleset::Stable) => "In stable",
    };
    let rows = [
        ("Now", [now.great, now.ok, now.meh, now.miss], TEXT),
        (simulation, simulated, SECONDARY),
        ("Replay", stored, SECONDARY),
    ];
    for (name, counts, tint) in rows {
        y += 18.0;
        painter.text(pos2(left, y), Align2::LEFT_CENTER, name, regular(12.0), DISABLED);
        for (i, count) in counts.into_iter().enumerate() {
            let differs = name == simulation && count != stored[i];
            let tint = if differs { Color32::from_rgb(255, 183, 77) } else { tint };
            painter.text(pos2(column(i), y), Align2::CENTER_CENTER, count, medium(12.0), tint);
        }
    }

    y += 16.0;
    painter.hline(left..=right, y, Stroke::new(1.0, Color32::from_white_alpha(18)));
    let rate = now.unstable_rate().map_or("–".into(), |v| format!("{v:.1}"));
    let mean = now.mean_error().map_or("–".into(), |v| {
        let side = if v > 0.0 { "late" } else { "early" };
        format!("{:.1} ms {side}", v.abs())
    });
    let d = session.map.difficulty;
    let pairs = [
        ("Unstable rate", rate),
        ("Mean hit", mean),
        ("Slider breaks", now.slider_breaks.to_string()),
        ("Missed ticks", now.ticks_missed.to_string()),
        ("Missed slider ends", now.tails_missed.to_string()),
        ("CS / AR / OD", format!("{} / {} / {}", short(d.cs), short(d.ar), short(d.od))),
        ("Note lock", if session.rules.classic_note_lock { "stable".into() } else { "lazer".into() }),
    ];
    y -= 2.0;
    for (name, value) in pairs {
        y += 18.0;
        painter.text(pos2(left, y), Align2::LEFT_CENTER, name, regular(12.0), SECONDARY);
        painter.text(pos2(right, y), Align2::RIGHT_CENTER, value, medium(12.0), TEXT);
    }
    y += 6.0;
    for (text, tint) in notes {
        y += 18.0;
        let text = elided(painter, &text, regular(11.5), tint, width);
        painter.galley(pos2(left, y - text.size().y * 0.5), text, tint);
    }
    height
}

fn short(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    format!("{rounded}")
}

/// Where the cursor was at each note, turned so that the movement always goes up.
pub fn aim(ui: &mut Ui, at: Pos2, viewer: &Viewer) -> f32 {
    /// Circle radii between the centre and the edge of the meter.
    const REACH: f32 = 1.75;
    const RECENT: usize = 120;
    let session = &viewer.session;
    let time = viewer.clock.now();
    let height = 238.0;
    let rect = Rect::from_min_size(at, vec2(PANEL_WIDTH, height));
    glass(ui.painter(), rect);
    let painter = ui.painter().clone();
    heading(&painter, pos2(rect.left() + PAD, rect.top() + 17.0), "AIM");

    let center = pos2(rect.center().x, rect.top() + 114.0);
    let radius = 82.0 / REACH;
    painter.circle_filled(center, radius, Color32::from_white_alpha(10));
    painter.circle_stroke(center, radius, Stroke::new(1.5, Color32::from_white_alpha(130)));
    painter.circle_stroke(center, radius * 0.5, Stroke::new(1.0, Color32::from_white_alpha(26)));
    let axis = Stroke::new(1.0, Color32::from_white_alpha(22));
    painter.hline(center.x - 82.0..=center.x + 82.0, center.y, axis);
    painter.vline(center.x, center.y - 82.0..=center.y + 82.0, axis);
    painter.text(pos2(center.x + 5.0, center.y - 78.0), Align2::LEFT_CENTER, "over", regular(10.0), DISABLED);
    painter.text(pos2(center.x + 5.0, center.y + 78.0), Align2::LEFT_CENTER, "under", regular(10.0), DISABLED);

    let points = &session.analysis.aim;
    let seen = points.partition_point(|p| p.time <= time);
    let response = ui.interact(rect, ui.scope_id().with("aim"), Sense::click());
    let mut nearest: Option<(f32, usize)> = None;
    for (n, p) in points[..seen].iter().enumerate().skip(seen.saturating_sub(RECENT)) {
        let age = (seen - n) as f32 / RECENT as f32;
        let mut offset = vec2(p.error.across, -p.error.along);
        if offset.length() > REACH {
            offset *= REACH / offset.length();
        }
        let position = center + offset * radius;
        let tint = faded(colour(outcome_colour(p.outcome)), (1.0 - age).powf(1.5) * 0.85 + 0.15);
        if p.outcome.is_hit() {
            painter.circle_filled(position, 2.2, tint);
        } else {
            cross(&painter, position, 4.0, Stroke::new(2.0, faded(colour(MISS), 1.0 - age * 0.5)));
        }
        if let Some(pointer) = response.hover_pos() {
            let distance = pointer.distance(position);
            if distance < 8.0 && nearest.is_none_or(|(d, _)| distance < d) {
                nearest = Some((distance, p.object));
            }
        }
    }
    if let Some((_, object)) = nearest {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() {
            viewer.stop_at(session.map.objects[object].time);
        }
    }

    let mean = session.analysis.mean_aim(time);
    let text = mean.map_or("no notes yet".into(), |m| {
        let along = if m.along >= 0.0 { "overaim" } else { "underaim" };
        format!("{along} {:.0}%   sideways {:.0}%", m.along.abs() * 100.0, m.across.abs() * 100.0)
    });
    if let Some(m) = mean {
        let position = center + vec2(m.across, -m.along) * radius;
        painter.circle(position, 4.0, PRIMARY, Stroke::new(1.5, Color32::BLACK));
    }
    painter.text(pos2(center.x, rect.bottom() - 18.0), Align2::CENTER_CENTER, text, medium(12.0), TEXT);
    height
}

fn cross(painter: &Painter, at: Pos2, arm: f32, stroke: Stroke) {
    painter.line_segment([at - vec2(arm, arm), at + vec2(arm, arm)], stroke);
    painter.line_segment([at - vec2(arm, -arm), at + vec2(arm, -arm)], stroke);
}

/// How many misses each cause explains. Clicking one goes to the next miss of that kind.
pub fn causes(ui: &mut Ui, at: Pos2, viewer: &Viewer) -> f32 {
    let session = &viewer.session;
    let mut counts: Vec<(Cause, usize)> = Cause::ALL
        .into_iter()
        .map(|c| (c, session.analysis.misses.iter().filter(|m| m.cause == c).count()))
        .filter(|(_, n)| *n > 0)
        .collect();
    counts.sort_by_key(|(_, n)| std::cmp::Reverse(*n));

    let mut chips = Vec::new();
    let (mut x, mut y) = (0.0, 0.0);
    let width = PANEL_WIDTH - PAD * 2.0;
    for (cause, count) in &counts {
        let number = ui.painter().layout_no_wrap(count.to_string(), medium(12.0), cause_colour(*cause));
        let label = ui.painter().layout_no_wrap(cause.label().into(), regular(12.0), TEXT);
        let size = vec2(number.size().x + label.size().x + 23.0, 24.0);
        if x > 0.0 && x + size.x > width {
            (x, y) = (0.0, y + 29.0);
        }
        chips.push((*cause, vec2(x, y), size, number, label));
        x += size.x + 5.0;
    }
    let height = if chips.is_empty() { 60.0 } else { 34.0 + y + 24.0 + 12.0 };
    let rect = Rect::from_min_size(at, vec2(PANEL_WIDTH, height));
    glass(ui.painter(), rect);
    heading(ui.painter(), pos2(rect.left() + PAD, rect.top() + 17.0), "MISS CAUSES");
    if chips.is_empty() {
        let at = pos2(rect.left() + PAD, rect.top() + 40.0);
        ui.painter().text(at, Align2::LEFT_CENTER, "No misses", regular(13.0), SECONDARY);
    }
    for (cause, offset, size, number, label) in chips {
        let chip = Rect::from_min_size(rect.min + vec2(PAD, 34.0) + offset, size);
        let response = ui.interact(chip, ui.scope_id().with(("cause", cause)), Sense::click());
        let tint = cause_colour(cause);
        let strength = if response.hovered() { 0.30 } else { 0.14 };
        let stroke = Stroke::new(1.0, faded(tint, 0.45));
        ui.painter().rect(chip, 12, faded(tint, strength), stroke, StrokeKind::Inside);
        let start = pos2(chip.left() + 9.0, chip.center().y - number.size().y * 0.5);
        let next = start + vec2(number.size().x + 5.0, 0.0);
        ui.painter().galley(start, number, tint);
        ui.painter().galley(next, label, TEXT);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.on_hover_text(format!("{}. Click to see the next one.", cause.explanation())).clicked() {
            viewer.jump_to_cause(cause);
        }
    }
    height
}

fn cause_colour(cause: Cause) -> Color32 {
    if cause.is_aim() { Color32::from_rgb(255, 110, 118) } else { Color32::from_rgb(255, 183, 77) }
}

/// Details of the miss on screen.
pub fn miss_details(ui: &Ui, at: Pos2, session: &Session, miss: &Miss) -> f32 {
    let painter = ui.painter();
    let height = 112.0;
    let rect = Rect::from_min_size(at, vec2(PANEL_WIDTH, height));
    glass(painter, rect);
    let bar = Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(3.0, height - 24.0));
    painter.rect_filled(bar, 1, cause_colour(miss.cause));
    let left = rect.left() + PAD;
    let right = rect.right() - PAD;
    let mut y = rect.top() + 20.0;
    painter.text(pos2(left, y), Align2::LEFT_CENTER, miss.cause.label(), medium(16.0), cause_colour(miss.cause));
    y += 21.0;
    let text = elided(painter, miss.cause.explanation(), regular(11.5), SECONDARY, right - left);
    painter.galley(pos2(left, y - text.size().y * 0.5), text, SECONDARY);

    let along = if miss.aim.along >= 0.0 { "over" } else { "under" };
    let across = if miss.aim.across >= 0.0 { "right" } else { "left" };
    let aim = format!("{:.0}% {along}, {:.0}% {across}", miss.aim.along.abs() * 100.0, miss.aim.across.abs() * 100.0);
    let tap = miss.press.map_or("none".into(), |p| {
        let error = session.sim.presses[p].time - session.map.objects[miss.object].time;
        format!("{} ms", signed(error / session.rules.rate))
    });
    y += 6.0;
    for (name, value) in [("Cursor", aim), ("Tap", tap)] {
        y += 20.0;
        painter.text(pos2(left, y), Align2::LEFT_CENTER, name, regular(12.0), DISABLED);
        painter.text(pos2(right, y), Align2::RIGHT_CENTER, value, medium(12.0), TEXT);
    }
    height
}

/// The name of the miss next to the cursor.
/// It goes to the side that is further from the note.
pub fn miss_label(painter: &Painter, at: Pos2, note: Pos2, bounds: Rect, miss: &Miss, opacity: f32) {
    let text = painter.layout_no_wrap(miss.cause.label().into(), medium(15.0), faded(TEXT, opacity));
    let size = text.size() + vec2(20.0, 10.0);
    let right = Rect::from_min_size(at + vec2(18.0, -size.y * 0.5), size);
    let left = Rect::from_min_size(at - vec2(18.0 + size.x, size.y * 0.5), size);
    let wants_left = at.x < note.x - 4.0;
    let rect = if (wants_left && left.left() > bounds.left()) || right.right() > bounds.right() { left } else { right };
    let tint = colour(MISS);
    let fill = Color32::from_rgb(58, 18, 22).gamma_multiply(0.92 * opacity);
    painter.rect(rect, 6, fill, Stroke::new(1.0, faded(tint, 0.8 * opacity)), StrokeKind::Inside);
    painter.galley(rect.center() - text.size() * 0.5, text, TEXT);
}

/// Which keys were held around this moment, with the notes they were meant for.
pub fn keys_overlay(ui: &mut Ui, rect: Rect, viewer: &mut Viewer) -> Response {
    let session = viewer.session.clone();
    let time = viewer.clock.now();
    let rate = session.rules.rate;
    glass(ui.painter(), rect);
    let response = ui.interact(rect, ui.scope_id().with("keys"), Sense::click_and_drag());

    let lanes = Rect::from_min_max(
        pos2(rect.left() + 34.0, rect.top() + 20.0),
        pos2(rect.right() - 10.0, rect.bottom() - 16.0),
    );
    let painter = ui.painter().with_clip_rect(Rect::from_x_y_ranges(lanes.x_range(), rect.y_range()));
    let span = viewer.key_window * rate;
    let x_of = |t: f64| lanes.center().x + ((t - time) / span) as f32 * lanes.width() * 0.5;
    let half = lanes.height() * 0.5;

    // Ruler, in real milliseconds.
    let step =
        [10.0, 20.0, 50.0, 100.0, 200.0, 500.0].into_iter().find(|s| viewer.key_window / s <= 8.0).unwrap_or(500.0);
    let marks = (viewer.key_window / step) as i32;
    for m in -marks..=marks {
        let x = x_of(time + m as f64 * step * rate);
        let strong = m == 0;
        let tint = Color32::from_white_alpha(if strong { 0 } else { 16 });
        painter.vline(x, lanes.y_range(), Stroke::new(1.0, tint));
        if m != 0 && m % 2 == 0 {
            let label = signed(m as f64 * step);
            painter.text(pos2(x, rect.bottom() - 8.0), Align2::CENTER_CENTER, label, regular(9.0), DISABLED);
        }
    }
    for (i, (name, tint)) in [("K1", LEFT), ("K2", RIGHT)].into_iter().enumerate() {
        let y = lanes.top() + half * (i as f32 + 0.5);
        ui.painter().text(pos2(rect.left() + 18.0, y), Align2::CENTER_CENTER, name, medium(12.0), colour(tint));
        let lane = Rect::from_center_size(pos2(lanes.center().x, y), vec2(lanes.width(), half - 5.0));
        painter.rect_filled(lane, 3, Color32::from_white_alpha(8));
    }

    let presses = &session.sim.presses;
    let last = presses.partition_point(|p| p.time < time + span);
    // Few presses overlap, so looking a little further back catches the long ones.
    let first = presses[..last].partition_point(|p| p.time < time - span).saturating_sub(8);
    for press in presses[first..last].iter().filter(|p| p.release > time - span) {
        let (row, tint) = if press.side == Side::Left { (0.5, colour(LEFT)) } else { (1.5, colour(RIGHT)) };
        let y = lanes.top() + half * row;
        let bar = Rect::from_x_y_ranges(
            x_of(press.time)..=x_of(press.release).max(x_of(press.time) + 2.0),
            y - half * 0.5 + 4.0..=y + half * 0.5 - 4.0,
        );
        let past = Rect::from_x_y_ranges(bar.left()..=bar.right().min(lanes.center().x), bar.y_range());
        painter.rect_filled(bar, 3, faded(tint, 0.28));
        if past.is_positive() {
            painter.rect_filled(past, 3, faded(tint, 0.85));
        }
    }

    let objects = &session.map.objects;
    let from = objects.partition_point(|o| o.time < time - span * 1.1);
    let misses = &session.analysis.misses;
    for (i, object) in objects.iter().enumerate().skip(from).take_while(|(_, o)| o.time < time + span * 1.1) {
        if object.is_spinner() {
            continue;
        }
        let x = x_of(object.time);
        let judged = session.fates[i].head;
        let miss = misses.iter().find(|m| m.object == i);
        let point = session.analysis.aim.iter().find(|p| p.object == i);
        let tint = point.map_or(TEXT, |p| match p.outcome {
            Outcome::TickHit => colour(GREAT),
            other => colour(outcome_colour(other)),
        });
        painter.vline(x, lanes.top() - 3.0..=lanes.bottom() + 1.0, Stroke::new(1.5, faded(tint, 0.9)));
        let top = pos2(x, lanes.top() - 10.0);
        if miss.is_some() {
            cross(&painter, top, 4.0, Stroke::new(2.2, colour(MISS)));
        } else if let (Some((at, true)), true) = (judged, viewer.key_window <= 700.0) {
            let error = signed((at - object.time) / rate);
            painter.text(top, Align2::CENTER_CENTER, error, medium(10.0), tint);
        }
    }

    let center = lanes.center().x;
    painter.vline(center, rect.top() + 5.0..=lanes.bottom() + 3.0, Stroke::new(2.0, TEXT));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(center - 5.0, rect.top() + 2.0),
            pos2(center + 5.0, rect.top() + 2.0),
            pos2(center, rect.top() + 8.0),
        ],
        TEXT,
        Stroke::NONE,
    ));

    if response.dragged() {
        let moved = response.drag_delta().x as f64;
        viewer.clock.pause();
        viewer.nudge(-moved / (lanes.width() as f64 * 0.5) * span);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    response
}

/// Timing of the latest hits against the hit windows.
pub fn hit_error(ui: &Ui, center: Pos2, viewer: &Viewer) {
    const WIDTH: f32 = 300.0;
    const RECENT: usize = 40;
    let session = &viewer.session;
    let time = viewer.clock.now();
    let painter = ui.painter();
    let windows = session.rules.windows;
    let x_of = |offset: f64| center.x + (offset / windows.meh).clamp(-1.0, 1.0) as f32 * WIDTH * 0.5;
    for (window, tint) in [(windows.meh, MEH), (windows.ok, OK), (windows.great, GREAT)] {
        let bar = Rect::from_x_y_ranges(x_of(-window)..=x_of(window), center.y - 3.0..=center.y + 3.0);
        painter.rect_filled(bar, 3, colour(tint));
    }
    let judged = &session.sim.judgements;
    let end = judged.partition_point(|j| j.time <= time);
    let recent = judged[..end].iter().rev().filter(|j| j.outcome.is_hit()).filter_map(|j| j.offset).take(RECENT);
    for (n, offset) in recent.enumerate() {
        let strength = (1.0 - n as f32 / RECENT as f32).powf(1.5);
        let x = x_of(offset);
        let reach = 11.0;
        let tint = Color32::from_rgb(214, 240, 255);
        painter.vline(x, center.y - reach..=center.y + reach, Stroke::new(2.0, faded(tint, 0.15 + 0.75 * strength)));
    }
    painter.vline(center.x, center.y - 13.0..=center.y + 13.0, Stroke::new(1.5, TEXT));
    if let Some(mean) = session.timeline.at(time).mean_error() {
        let x = ui.ctx().animate_value_with_time(ui.scope_id().with("mean"), x_of(mean * session.rules.rate), 0.15);
        let y = center.y - 16.0;
        let arrow = vec![pos2(x - 5.0, y - 6.0), pos2(x + 5.0, y - 6.0), pos2(x, y)];
        painter.add(Shape::convex_polygon(arrow, TEXT, Stroke::NONE));
    }
    let edge = WIDTH * 0.5 + 12.0;
    painter.text(pos2(center.x - edge, center.y), Align2::RIGHT_CENTER, "early", regular(11.0), DISABLED);
    painter.text(pos2(center.x + edge, center.y), Align2::LEFT_CENTER, "late", regular(11.0), DISABLED);
}

/// Boxes that light up with each key, with how many times it was pressed. `corner` is bottom right.
pub fn key_counters(ui: &Ui, corner: Pos2, viewer: &Viewer) {
    const SIZE: f32 = 46.0;
    let time = viewer.clock.now();
    let replay = &viewer.session.replay;
    let buttons = replay.frame_at(time).map(|i| replay.frames[i].buttons).unwrap_or_default();
    let painter = ui.painter();
    for (i, key) in viewer.keys.iter().rev().enumerate() {
        let min = corner - vec2((i + 1) as f32 * SIZE + i as f32 * 6.0, SIZE);
        let held = ui.ctx().animate_bool_with_time(ui.scope_id().with(("key", i)), key.is_held(buttons), 0.06);
        let rect = Rect::from_min_size(min, vec2(SIZE, SIZE)).shrink(held * 1.5);
        let tint = colour(if key.left { LEFT } else { RIGHT });
        glass(painter, rect);
        painter.rect(
            rect,
            RADIUS,
            faded(tint, held * 0.75),
            Stroke::new(1.5, faded(tint, 0.35 + held * 0.65)),
            StrokeKind::Inside,
        );
        let ink = tint.lerp_to_gamma(Color32::from_rgb(20, 20, 20), held);
        painter.text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, key.name, medium(13.0), ink);
        let ink = TEXT.lerp_to_gamma(Color32::from_rgb(20, 20, 20), held);
        painter.text(rect.center() + vec2(0.0, 9.0), Align2::CENTER_CENTER, key.count(time), medium(12.0), ink);
    }
}
