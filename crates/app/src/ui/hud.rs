//! What surrounds the playfield and explains what is happening in the replay.

use super::corner;
use super::theme::*;
use crate::render::playfield::{GREAT, LEFT, MEH, MISS, OK, RIGHT, outcome_colour};
use crate::session::Session;
use crate::viewer::Viewer;
use egui::{
    Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
    UiBuilder, pos2, vec2,
};
use rewind_core::analysis::{Cause, Detail, Miss};
use rewind_core::sim::{Ruleset, Side};

pub const PANEL_WIDTH: f32 = 300.0;
pub const LANES_HEIGHT: f32 = 60.0;
const PAD: f32 = 20.0;
const MISS_ROW: f32 = 34.0;

pub fn signed(value: f64) -> String {
    let rounded = value.round() as i64;
    if rounded > 0 {
        format!("+{rounded}")
    } else if rounded < 0 {
        format!("−{}", -rounded)
    } else {
        "0".into()
    }
}

fn short(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    format!("{rounded}")
}

/// Accuracy, results and combo, straight on the background.
pub fn totals(painter: &Painter, stage: Rect, viewer: &Viewer) {
    let session = &viewer.session;
    let time = viewer.clock.now();
    let now = session.timeline.at(time);
    let left = stage.left() + 28.0;
    let quiet = faded(TEXT, 0.62);
    // Small windows get smaller numbers.
    let k = (stage.height() / 808.0).clamp(0.6, 1.0);

    let accuracy = if session.ruleset == Ruleset::Lazer { now.accuracy() } else { now.stable_accuracy() };
    let y = stage.top() + LANES_HEIGHT + 50.0 * k;
    let text = format!("{:.2}", accuracy * 100.0);
    let end = painter.text(pos2(left, y), Align2::LEFT_CENTER, text, medium(52.0 * k), TEXT);
    painter.text(pos2(end.right() + 5.0, y + 8.0 * k), Align2::LEFT_CENTER, "%", medium(28.0 * k), quiet);
    let y = y + 37.0 * k;
    let rate = now.unstable_rate().map_or("–".into(), |v| format!("{v:.1}"));
    let end = painter.text(pos2(left, y), Align2::LEFT_CENTER, format!("max {}x", now.max_combo), regular(14.0), quiet);
    painter.text(pos2(end.right() + 14.0, y), Align2::LEFT_CENTER, format!("UR {rate}"), regular(14.0), quiet);

    let counts = [(now.great, GREAT, "300"), (now.ok, OK, "100"), (now.meh, MEH, "50"), (now.miss, MISS, "miss")];
    // The names go in a column, next to the widest number.
    let digits = counts.iter().map(|c| c.0.to_string().len()).max().unwrap_or(1) as f32;
    let x = left + (digits * 13.0 * k).max(42.0 * k) + 10.0;
    for (i, (count, tint, name)) in counts.into_iter().enumerate() {
        let y = y + 51.0 * k + i as f32 * 30.0 * k;
        painter.text(pos2(left, y), Align2::LEFT_CENTER, count, bold(22.0 * k), colour(tint));
        painter.text(pos2(x, y + 2.0), Align2::LEFT_CENTER, name, regular(13.0), quiet);
    }

    let y = stage.bottom() - 54.0 * k;
    let text = now.combo.to_string();
    let end = painter.text(pos2(left - 2.0, y), Align2::LEFT_CENTER, text, medium(72.0 * k), TEXT);
    let end = painter.text(pos2(end.right() + 1.0, y + 12.0 * k), Align2::LEFT_CENTER, "x", medium(40.0 * k), quiet);
    if let Some(lost) = session.timeline.lost_combo(time) {
        let at = pos2(end.right() + 32.0 * k, y + 18.0 * k);
        painter.text(at, Align2::LEFT_CENTER, format!("was {lost}x"), medium(18.0 * k), colour(MISS));
    }
}

/// Everything about the replay as a whole: the song, the aim, the misses and more figures.
pub fn panel(ui: &mut Ui, rect: Rect, viewer: &mut Viewer) {
    ui.painter().rect_filled(rect, 0, PANEL);
    let session = viewer.session.clone();
    let (left, right) = (rect.left() + PAD, rect.right() - PAD);
    let line = Stroke::new(1.0, LINE);

    let block = Rect::from_min_size(pos2(rect.right() - 68.0, rect.top()), vec2(68.0, 68.0));
    client_block(ui.painter(), block, Ruleset::of(&session.replay), 42.0);
    names(ui, Rect::from_min_max(rect.min, pos2(block.left(), block.bottom())), &session);
    let small = rect.height() < 640.0;
    let meter = Rect::from_min_size(rect.min + vec2(0.0, 78.0), vec2(rect.width(), if small { 190.0 } else { 240.0 }));
    aim(ui, meter, viewer);

    let time = viewer.clock.now();
    let y = meter.bottom() + 21.0;
    average(ui.painter(), pos2(left, y), &session, time);
    let top = y + 22.0;
    ui.painter().hline(rect.x_range(), top, line);

    let figures = figures(viewer);
    let notes = notes(&session);
    let row = 25.0;
    let below = 16.0 + (figures.len() + 1) as f32 * row + notes.len() as f32 * 20.0;
    // Only whole lines, and always at least one.
    let rows = ((rect.bottom() - below - top - 17.0) / MISS_ROW).floor().max(1.0);
    let rows = rows.min(session.analysis.misses.len().max(1) as f32);
    let list = Rect::from_min_size(pos2(rect.left(), top + 1.0), vec2(rect.width(), rows * MISS_ROW + 16.0));
    miss_list(ui, list, viewer);

    let painter = ui.painter().with_clip_rect(rect);
    painter.hline(left..=right, list.bottom(), line);
    let mut y = list.bottom() + 8.0 + row * 0.5;
    for (name, value) in figures {
        if y + 14.0 > rect.bottom() {
            return;
        }
        painter.text(pos2(left, y), Align2::LEFT_CENTER, name, regular(14.0), MUTED);
        painter.text(pos2(right, y), Align2::RIGHT_CENTER, value, medium(14.0), TEXT);
        y += row;
    }
    if y + 14.0 > rect.bottom() {
        return;
    }
    painter.text(pos2(left, y), Align2::LEFT_CENTER, "Rules", regular(14.0), MUTED);
    rules(ui, pos2(right, y), viewer);
    for note in notes {
        y += 22.0;
        let text = elided(&painter, &note, regular(12.0), WARNING, right - left);
        painter.galley(pos2(left, y - text.size().y * 0.5), text, WARNING);
    }
}

fn names(ui: &mut Ui, rect: Rect, session: &Session) {
    let painter = ui.painter();
    let left = rect.left() + PAD;
    let width = rect.right() - left - 8.0;
    let title = elided(painter, &session.title, bold(17.0), TEXT, width);
    painter.galley(pos2(left, rect.top() + 28.0 - title.size().y * 0.5), title, TEXT);
    let mut mods = session.replay.mods.clone();
    if Ruleset::of(&session.replay) == Ruleset::Stable {
        // It is how the simulation works, not something that the player chose.
        mods.0.retain(|m| m.acronym != "CL");
    }
    // The name of the difficulty gives way to the mods.
    let room = if mods.0.is_empty() { 0.0 } else { 14.0 + mods.0.len() as f32 * 19.0 };
    let y = rect.top() + 50.0;
    let name = elided(painter, &format!("[{}]", session.difficulty_name), regular(13.0), MUTED, width - room);
    let end = left + name.size().x;
    painter.galley(pos2(left, y - name.size().y * 0.5), name, MUTED);
    mod_text(painter, &mods, end + 8.0, y, 13.0);
    let about = format!(
        "{} – {} [{}]\nPlayed by {}",
        session.artist, session.title, session.difficulty_name, session.replay.player
    );
    ui.interact(rect, ui.scope_id().with("names"), Sense::hover()).on_hover_text(about);
}

/// Where the cursor was at each note, turned so that the movement always goes up.
fn aim(ui: &mut Ui, rect: Rect, viewer: &Viewer) {
    /// Circle radii between the centre and the edge of the meter.
    const REACH: f32 = 1.46;
    let session = &viewer.session;
    let time = viewer.clock.now();
    let painter = ui.painter();
    let center = pos2(rect.center().x, rect.center().y - 2.0);
    let arm = rect.height() * 0.483;
    let radius = arm / REACH;
    painter.circle_filled(center, radius, Color32::from_rgb(38, 43, 56));
    let axis = Stroke::new(1.0, Color32::from_white_alpha(33));
    painter.hline(center.x - arm..=center.x + arm, center.y, axis);
    painter.vline(center.x, center.y - arm..=center.y + arm, axis);
    painter.circle_stroke(center, radius, Stroke::new(2.0, Color32::WHITE));
    let quiet = faded(TEXT, 0.55);
    let left = rect.left() + PAD;
    painter.text(pos2(left, rect.top() + 10.0), Align2::LEFT_CENTER, "past the note", regular(12.0), quiet);
    painter.text(pos2(left, rect.bottom() - 13.0), Align2::LEFT_CENTER, "short of it", regular(12.0), quiet);

    let place = |along: f32, across: f32| {
        let offset = vec2(across, -along);
        let reach = REACH - 0.06;
        center + offset * (reach / offset.length().max(reach)) * radius
    };
    let response = ui.interact(rect, ui.scope_id().with("aim"), Sense::click());
    let mut nearest: Option<(f32, f64)> = None;
    let mut consider = |position: Pos2, moment: f64| {
        let distance = response.hover_pos().map_or(f32::INFINITY, |p| p.distance(position));
        if distance < 8.0 && nearest.is_none_or(|(d, _)| distance < d) {
            nearest = Some((distance, moment));
        }
    };
    let points = &session.analysis.aim;
    let seen = &points[..points.partition_point(|p| p.time <= time)];
    // The latest ones. All of them would only be a blot at the end of a long map.
    for p in seen.iter().rev().filter(|p| p.outcome.is_hit()).take(300) {
        let position = place(p.error.along, p.error.across);
        painter.circle_filled(position, 2.0, faded(colour(outcome_colour(p.outcome)), 0.75));
        consider(position, session.map.objects[p.object].time);
    }
    let current = session.miss_at(time).map(|m| m.object);
    for miss in &session.analysis.misses {
        let position = place(miss.aim.along, miss.aim.across);
        let width = if current == Some(miss.object) { 5.0 } else { 3.0 };
        cross(painter, position, 5.0, Stroke::new(width, colour(MISS)));
        consider(position, session.moment(miss));
    }
    if let Some((_, moment)) = nearest {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() {
            viewer.stop_at(moment);
        }
    }
}

fn average(painter: &Painter, at: Pos2, session: &Session, time: f64) {
    let (start, strong) = match session.analysis.mean_aim(time) {
        None => ("No notes yet", String::new()),
        Some(mean) => match (mean.along * 100.0).round() {
            0.0 => ("Average aim is ", "centered".into()),
            v if v > 0.0 => ("Average aim is ", format!("{v:.0}% too far")),
            v => ("Average aim is ", format!("{:.0}% short", -v)),
        },
    };
    let end = painter.text(at, Align2::LEFT_CENTER, start, regular(16.0), TEXT);
    painter.text(pos2(end.right(), at.y), Align2::LEFT_CENTER, strong, bold(16.0), TEXT);
}

/// Every miss and its cause, in order. Clicking one goes there.
fn miss_list(ui: &mut Ui, rect: Rect, viewer: &Viewer) {
    const ROW: f32 = MISS_ROW;
    let session = &viewer.session;
    let mut misses: Vec<&Miss> = session.analysis.misses.iter().collect();
    if misses.is_empty() {
        let at = pos2(rect.left() + PAD, rect.top() + 8.0 + ROW * 0.5);
        ui.painter().text(at, Align2::LEFT_CENTER, "No misses", regular(15.0), MUTED);
        return;
    }
    misses.sort_by(|a, b| session.moment(a).total_cmp(&session.moment(b)));
    let current = session.miss_at(viewer.clock.now()).map(|m| m.object);

    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(0.0, 8.0))));
    child.spacing_mut().item_spacing.y = 0.0;
    child.spacing_mut().scroll = egui::style::ScrollStyle::floating();
    // It can be a single line high.
    let mut area = egui::ScrollArea::vertical().id_salt("misses").auto_shrink(false).min_scrolled_height(0.0);
    // Follows the replay, but leaves the list alone while nothing changes.
    let memory = ui.scope_id().with("listed miss");
    if ui.data(|d| d.get_temp::<Option<usize>>(memory)) != Some(current) {
        ui.data_mut(|d| d.insert_temp(memory, current));
        if let Some(row) = misses.iter().position(|m| Some(m.object) == current) {
            let above = ((rect.height() - 16.0) / ROW * 0.5).floor();
            area = area.vertical_scroll_offset((row as f32 - above).max(0.0) * ROW);
        }
    }
    area.show_rows(&mut child, ROW, misses.len(), |ui, range| {
        for miss in &misses[range] {
            let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
            let is_current = current == Some(miss.object);
            let quiet = if is_current { Color32::WHITE } else { MUTED };
            if is_current {
                ui.painter().rect_filled(row, 0, colour(MISS));
            } else {
                hover_square(ui, row, &response);
            }
            let painter = ui.painter();
            let (left, y) = (row.left() + PAD, row.center().y);
            let moment = session.moment(miss);
            painter.text(pos2(left, y), Align2::LEFT_CENTER, clock(moment), regular(14.0), quiet);
            let ink = if is_current { Color32::WHITE } else { TEXT };
            painter.text(pos2(left + 48.0, y), Align2::LEFT_CENTER, miss.cause.label(), medium(14.0), ink);
            let figure = miss.figure(&session.map, &session.sim);
            painter.text(pos2(rect.right() - PAD, y), Align2::RIGHT_CENTER, figure, regular(14.0), quiet);
            if response.clicked() {
                viewer.stop_at(moment);
            }
        }
    });
}

/// Minutes and seconds.
pub fn clock(time: f64) -> String {
    let seconds = (time.max(0.0) / 1000.0) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn figures(viewer: &Viewer) -> Vec<(&'static str, String)> {
    let session = &viewer.session;
    let time = viewer.clock.now();
    let now = session.timeline.at(time);
    let d = session.map.difficulty;
    let mean = now.mean_error().map_or("–".into(), |v| {
        let sign = if v < -0.05 { "−" } else { "+" };
        format!("{sign}{:.1} ms", v.abs())
    });
    let keys = |left: bool| viewer.keys.iter().filter(|k| k.left == left).map(|k| k.count(time)).sum::<usize>();
    vec![
        ("Mean offset", mean),
        ("Slider breaks", now.slider_breaks.to_string()),
        ("Missed ticks / ends", format!("{} / {}", now.ticks_missed, now.tails_missed)),
        ("OD / AR / CS", format!("{} / {} / {}", short(d.od), short(d.ar), short(d.cs))),
        ("Note lock", if session.rules.classic_note_lock { "stable".into() } else { "lazer".into() }),
        ("Keys K1 / K2", format!("{} / {}", keys(true), keys(false))),
        ("Replay vs simulation", difference(session)),
    ]
}

/// How the results stored in the replay compare to those of the simulation.
fn difference(session: &Session) -> String {
    let last = session.timeline.last();
    let stored = ["great", "ok", "meh", "miss"].map(|name| session.replay.count(name));
    let simulated = [last.great, last.ok, last.meh, last.miss].map(|n| n as i64);
    let changed: i64 = stored.iter().zip(simulated).map(|(a, b)| (a - b).abs()).sum();
    match (changed, simulated[3] - stored[3]) {
        (0, _) => "identical".into(),
        (_, misses) if misses != 0 => format!("{} miss", signed(misses as f64)),
        (n, _) => match (n + 1) / 2 {
            1 => "1 note differs".into(),
            n => format!("{n} notes differ"),
        },
    }
}

fn notes(session: &Session) -> Vec<String> {
    let mut notes = Vec::new();
    if session.is_unfinished() {
        notes.push("The replay ends before the beatmap".to_owned());
    }
    let unsupported = session.replay.mods.unsupported();
    if !unsupported.is_empty() {
        notes.push(format!("{} is not simulated, so results differ", unsupported.join(", ")));
    }
    notes
}

/// Chooses which client's rules judge the replay.
fn rules(ui: &mut Ui, right: Pos2, viewer: &mut Viewer) {
    let original = Ruleset::of(&viewer.session.replay);
    let mut x = right.x;
    for ruleset in [Ruleset::Lazer, Ruleset::Stable] {
        let on = viewer.session.ruleset == ruleset;
        let text = ui.painter().layout_no_wrap(ruleset.name().into(), brand(ruleset, 14.0), Color32::PLACEHOLDER);
        let place = Align2::RIGHT_CENTER.anchor_size(pos2(x, right.y), text.size());
        let response = ui.interact(place.expand(4.0), ui.scope_id().with(ruleset.name()), Sense::click());
        let ink = if on || response.hovered() { TEXT } else { MUTED };
        ui.painter().galley_with_override_text_color(place.min, text, ink);
        if on {
            ui.painter().hline(place.x_range(), place.bottom() + 1.0, Stroke::new(2.0, TEXT));
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let tip = if ruleset == original {
            format!("Judge with the rules of osu!{}, where it was played (R)", ruleset.name())
        } else {
            format!("Judge the same input with the rules of osu!{} (R)", ruleset.name())
        };
        if response.on_hover_text(tip).clicked() {
            viewer.set_ruleset(ruleset);
        }
        x = place.left() - 14.0;
    }
}

/// Text that can be read over anything.
fn outlined(painter: &Painter, at: Pos2, align: Align2, text: &str, font: FontId, tint: Color32, opacity: f32) {
    let dark = faded(Color32::from_rgb(11, 12, 16), opacity);
    let text = painter.layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    let place = align.anchor_size(at, text.size()).min;
    for i in 0..12 {
        let angle = i as f32 / 12.0 * std::f32::consts::TAU;
        let offset = vec2(angle.cos(), angle.sin()) * 2.2;
        painter.galley_with_override_text_color(place + offset, text.clone(), dark);
    }
    painter.galley_with_override_text_color(place, text, faded(tint, opacity));
}

/// Where things of the playfield are on the screen.
pub struct Places {
    pub cursor: Pos2,
    pub note: Pos2,
    /// The note that blocked it, if that was the problem.
    pub pending: Option<Pos2>,
    /// Radius of the notes.
    pub radius: f32,
}

/// The name of the miss and its numbers, next to what went wrong.
pub fn miss_label(painter: &Painter, places: &Places, bounds: Rect, session: &Session, miss: &Miss, opacity: f32) {
    let k = (places.radius / 54.7).clamp(0.75, 1.3);
    let (name, sentence) = (miss.cause.label(), miss.sentence(&session.map, &session.sim, &session.rules));
    let width = |text: &str, font: FontId| painter.layout_no_wrap(text.into(), font, TEXT).size().x;
    let width = width(name, bold(24.0 * k)).max(width(&sentence, regular(14.0)));
    // Aim is explained at the cursor, and tapping at the note.
    let (from, gap) = if miss.cause.is_aim() { (places.cursor, 28.0 * k) } else { (places.note, places.radius + 14.0) };
    let fits_right = from.x + gap + width < bounds.right();
    let fits_left = from.x - gap - width > bounds.left();
    let blocked = places.pending.is_some_and(|p| p.x > places.note.x);
    let came_short = miss.cause.is_aim() && places.cursor.x < places.note.x;
    let goes_left = ((blocked || came_short) && fits_left) || !fits_right;
    let (x, align) = if goes_left { (from.x - gap, Align2::RIGHT_CENTER) } else { (from.x + gap, Align2::LEFT_CENTER) };
    outlined(painter, pos2(x, from.y - 7.0 * k), align, name, bold(24.0 * k), colour(MISS), opacity);
    outlined(painter, pos2(x, from.y + 14.0 * k), align, &sentence, regular(14.0), TEXT, opacity);
    if let Some(pending) = places.pending {
        let middle = pending + (places.note - pending) * 0.5;
        outlined(painter, middle, Align2::CENTER_CENTER, icon::LOCK, icons(34.0 * k), Color32::WHITE, opacity);
    }
}

/// Which keys were held around this moment, with the notes they were meant for.
pub fn lanes(ui: &mut Ui, rect: Rect, viewer: &mut Viewer) -> Response {
    let session = viewer.session.clone();
    let time = viewer.clock.now();
    let rate = session.rules.rate;
    // What is hit now stays in the middle of the stage, with the buttons of the corner on the left.
    let (center, reach) = (rect.center().x, rect.width() * 0.5);
    let rect = rect.with_min_x(rect.left() + corner::IN_ANALYZER);
    let response = ui.interact(rect, ui.scope_id().with("keys"), Sense::click_and_drag());
    ui.painter().rect_filled(rect, 0, Color32::from_rgba_unmultiplied(13, 15, 20, 209));
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, Color32::from_white_alpha(18)));
    let half = rect.height() * 0.5;
    let y_of = |side: Side| rect.top() + half * if side == Side::Left { 0.5 } else { 1.5 };
    for (name, side) in [("K1", Side::Left), ("K2", Side::Right)] {
        let at = pos2(rect.left() + 12.0, y_of(side));
        ui.painter().text(at, Align2::LEFT_CENTER, name, bold(12.0), side_colour(side));
    }

    let names = pos2(rect.left() + 40.0, rect.top());
    let painter = ui.painter().with_clip_rect(Rect::from_min_max(names, rect.max));
    let span = viewer.key_window * rate;
    let x_of = |t: f64| center + ((t - time) / span) as f32 * reach;
    let bar = |from: f64, to: f64, side: Side| {
        let (left, y) = (x_of(from), y_of(side));
        Rect::from_x_y_ranges(left..=x_of(to).max(left + 2.0), y - 11.5..=y + 11.5)
    };

    let presses = &session.sim.presses;
    let last = presses.partition_point(|p| p.time < time + span);
    // Few presses overlap, so looking a little further back catches the long ones.
    let first = presses[..last].partition_point(|p| p.time < time - span).saturating_sub(8);
    for press in presses[first..last].iter().filter(|p| p.release > time - span) {
        let (bar, tint) = (bar(press.time, press.release, press.side), side_colour(press.side));
        painter.rect_filled(bar, 0, faded(tint, 0.28));
        let past = Rect::from_x_y_ranges(bar.left()..=bar.right().min(center), bar.y_range());
        if past.is_positive() {
            painter.rect_filled(past, 0, tint);
        }
    }

    let current = session.miss_at(time);
    let pending = current.and_then(|m| if let Detail::Pending(n) = m.detail { Some(n) } else { None });
    let objects = &session.map.objects;
    let from = objects.partition_point(|o| o.time < time - span * 1.1);
    for (i, object) in objects.iter().enumerate().skip(from).take_while(|(_, o)| o.time < time + span * 1.1) {
        if object.is_spinner() {
            continue;
        }
        let x = x_of(object.time);
        if pending == Some(i) {
            let line = [pos2(x, rect.top()), pos2(x, rect.bottom())];
            painter.extend(Shape::dashed_line(&line, Stroke::new(2.0, Color32::WHITE), 5.0, 4.0));
            continue;
        }
        let judgement = session.sim.judgements.iter().find(|j| j.object == i && j.offset.is_some());
        let point = session.analysis.aim.iter().find(|p| p.object == i);
        let tint = point.map_or(TEXT, |p| colour(outcome_colour(p.outcome)));
        let is_past = object.time <= time || current.is_some_and(|m| m.object == i);
        let tint = faded(tint, if is_past { 1.0 } else { 0.28 });
        painter.vline(x, rect.y_range(), Stroke::new(2.0, tint));
        if let Some(j) = judgement.filter(|j| is_past && j.outcome.is_hit())
            && !matches!(point.map(|p| colour(outcome_colour(p.outcome))), Some(c) if c == colour(GREAT))
        {
            // In the lane that the tap left free.
            let side = j.press.map_or(Side::Right, |p| presses[p].side);
            let free = if side == Side::Left { Side::Right } else { Side::Left };
            let error = signed(j.offset.unwrap_or_default() / rate);
            painter.text(pos2(x + 6.0, y_of(free)), Align2::LEFT_CENTER, error, bold(12.0), Color32::WHITE);
        }
    }

    for miss in session.analysis.misses.iter().filter(|m| !m.cause.is_aim()) {
        let moment = session.moment(miss);
        if moment > time + 0.5 || moment < time - span * 1.5 {
            continue;
        }
        // The mistake may have been at an earlier note.
        let (pressed, moment) = match miss.detail {
            Detail::Held(p) | Detail::Mistimed { press: p, .. } | Detail::Started { press: p, .. } => (Some(p), moment),
            Detail::Untapped(object) => (None, objects[object].time),
            _ => (miss.press, moment),
        };
        let red = colour(MISS);
        if let Some(press) = pressed.map(|p| &presses[p]) {
            let bar = bar(press.time, press.release, press.side);
            painter.rect_filled(bar, 0, side_colour(press.side));
            painter.rect_stroke(bar, 0, Stroke::new(3.0, red), StrokeKind::Middle);
            // On the visible part of the press.
            let x = bar.left().max(names.x) * 0.5 + bar.right().min(rect.right()) * 0.5;
            let mark = pos2(x, bar.center().y);
            cross(&painter, mark, 6.0, Stroke::new(5.0, Color32::from_rgb(20, 6, 10)));
        } else if miss.cause == Cause::NoTap {
            // The other key was the likely one.
            let before = presses.partition_point(|p| p.time < moment);
            let side = match before.checked_sub(1).map(|p| presses[p].side) {
                Some(Side::Left) => Side::Right,
                _ => Side::Left,
            };
            let left = x_of(moment) + 3.0;
            let hole = Rect::from_x_y_ranges(left..=left + 36.0, y_of(side) - 10.5..=y_of(side) + 10.5);
            let corners = [hole.left_top(), hole.right_top(), hole.right_bottom(), hole.left_bottom(), hole.left_top()];
            painter.extend(Shape::dashed_line(&corners, Stroke::new(2.0, red), 4.0, 4.0));
            cross(&painter, hole.center(), 6.0, Stroke::new(5.0, red));
        }
    }
    painter.vline(center, rect.y_range(), Stroke::new(2.0, Color32::WHITE));

    if response.dragged() {
        let moved = response.drag_delta().x as f64;
        viewer.clock.pause();
        viewer.nudge(-moved / reach as f64 * span);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    response
}

fn side_colour(side: Side) -> Color32 {
    colour(if side == Side::Left { LEFT } else { RIGHT })
}

/// Timing of the latest hits against the hit windows.
pub fn hit_error(ui: &Ui, center: Pos2, viewer: &Viewer) {
    const WIDTH: f32 = 320.0;
    const RECENT: usize = 34;
    let session = &viewer.session;
    let time = viewer.clock.now();
    let painter = ui.painter();
    let windows = session.rules.windows;
    let x_of = |offset: f64| center.x + (offset / windows.meh).clamp(-1.0, 1.0) as f32 * WIDTH * 0.5;
    for (window, tint) in [(windows.meh, MEH), (windows.ok, OK), (windows.great, GREAT)] {
        let bar = Rect::from_x_y_ranges(x_of(-window)..=x_of(window), center.y - 2.0..=center.y + 2.0);
        painter.rect_filled(bar, 0, colour(tint));
    }
    let judged = &session.sim.judgements;
    let end = judged.partition_point(|j| j.time <= time);
    let recent = judged[..end].iter().rev().filter(|j| j.outcome.is_hit()).filter_map(|j| j.offset).take(RECENT);
    for (n, offset) in recent.enumerate() {
        let strength = 1.0 - n as f32 / RECENT as f32;
        let tint = match offset.abs() {
            o if o <= windows.great => Color32::WHITE,
            o if o <= windows.ok => colour(OK),
            _ => colour(MEH),
        };
        let stroke = Stroke::new(2.0, faded(tint, 0.2 + 0.7 * strength));
        painter.vline(x_of(offset), center.y - 12.0..=center.y + 12.0, stroke);
    }
    if let Some(mean) = session.timeline.at(time).mean_error() {
        let x = ui.ctx().animate_value_with_time(ui.scope_id().with("mean"), x_of(mean * session.rules.rate), 0.15);
        let y = center.y - 15.0;
        let arrow = vec![pos2(x - 6.0, y - 8.0), pos2(x + 6.0, y - 8.0), pos2(x, y)];
        painter.add(Shape::convex_polygon(arrow, Color32::WHITE, Stroke::NONE));
    }
    let edge = WIDTH * 0.5 + 10.0;
    let quiet = faded(TEXT, 0.7);
    painter.text(pos2(center.x - edge, center.y), Align2::RIGHT_CENTER, "early", regular(13.0), quiet);
    painter.text(pos2(center.x + edge, center.y), Align2::LEFT_CENTER, "late", regular(13.0), quiet);
}
