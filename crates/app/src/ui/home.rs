//! The library: every play that can be opened, grouped by beatmap.

use super::theme::*;
use crate::library::Thumbnails;
use crate::plays::{self, Column, Filter};
use crate::render::playfield::MISS;
use egui::{
    Align, Align2, Color32, CursorIcon, Key, Layout, Modifiers, Painter, Rect, Response, Sense, TextureHandle, Ui,
    UiBuilder, pos2, vec2,
};
use rewind_core::sim::Ruleset;
use rewind_library::{ClientKind, Folder, Score};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const ROW: f32 = 64.0;
const GAP: f32 = 4.0;
/// Thumbnails kept in memory, a few screens' worth.
const CACHE: usize = 160;

pub enum Action {
    Open(PathBuf),
    Browse,
}

/// A line of the list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    /// The first play of a group, which stands for its beatmap.
    Map(usize),
    /// Another play of the same beatmap.
    Try { group: usize, play: usize },
}

pub struct Home {
    /// Sorted by date, most recent first.
    scores: Option<Vec<Score>>,
    filter: Filter,
    column: Column,
    descending: bool,
    groups: Vec<Vec<usize>>,
    /// Beatmaps whose plays are all visible.
    expanded: HashSet<String>,
    lines: Vec<Line>,
    selected: usize,
    focus_search: bool,
    scroll_to_selected: bool,
    /// How far the list has been scrolled.
    scroll: f32,
    thumbnails: Thumbnails,
    textures: HashMap<PathBuf, Texture>,
    frame: u64,
}

struct Texture {
    /// Missing while it loads, or when the image is broken.
    handle: Option<TextureHandle>,
    last_used: u64,
}

/// Where each column ends, from the right edge. Narrow windows leave some out.
struct Columns {
    date: f32,
    combo: f32,
    misses: f32,
    accuracy: f32,
    mods: Option<f32>,
    stars: Option<f32>,
    /// Where the names have to stop.
    names: f32,
}

impl Columns {
    fn new(rect: Rect) -> Columns {
        let date = rect.right() - 16.0;
        let (combo, misses) = (date - 104.0, date - 170.0);
        let accuracy = misses - 86.0;
        let mods = (rect.width() > 860.0).then_some(accuracy - 186.0);
        let stars = mods.map(|m| m - 24.0);
        Columns { date, combo, misses, accuracy, mods, stars, names: stars.map_or(accuracy - 76.0, |s| s - 60.0) }
    }
}

impl Home {
    pub fn new(ctx: egui::Context) -> Home {
        Home {
            scores: None,
            filter: Filter::default(),
            column: Column::Date,
            descending: true,
            groups: Vec::new(),
            expanded: HashSet::new(),
            lines: Vec::new(),
            selected: 0,
            focus_search: true,
            scroll_to_selected: false,
            scroll: 0.0,
            thumbnails: Thumbnails::new(ctx),
            textures: HashMap::new(),
            frame: 0,
        }
    }

    pub fn set_scores(&mut self, scores: Vec<Score>) {
        self.scores = Some(scores);
        self.arrange();
    }

    pub fn scores(&self) -> &[Score] {
        self.scores.as_deref().unwrap_or_default()
    }

    pub fn has_scores(&self) -> bool {
        self.scores.is_some()
    }

    /// Puts the cursor in the search field.
    pub fn search(&mut self) {
        self.focus_search = true;
    }

    fn arrange(&mut self) {
        self.groups = plays::arrange(self.scores(), &self.filter, self.column, self.descending);
        self.list_lines();
    }

    fn list_lines(&mut self) {
        let scores = self.scores.as_deref().unwrap_or_default();
        self.lines.clear();
        for (group, plays) in self.groups.iter().enumerate() {
            self.lines.push(Line::Map(group));
            if self.expanded.contains(&scores[plays[0]].beatmap_md5) {
                self.lines.extend(plays[1..].iter().map(|&play| Line::Try { group, play }));
            }
        }
        self.selected = self.selected.min(self.lines.len().saturating_sub(1));
    }

    fn play(&self, line: Line) -> &Score {
        let play = match line {
            Line::Map(group) => self.groups[group][0],
            Line::Try { play, .. } => play,
        };
        &self.scores()[play]
    }

    fn expand(&mut self, line: Line, open: Option<bool>) {
        let (Line::Map(group) | Line::Try { group, .. }) = line;
        let map = self.scores()[self.groups[group][0]].beatmap_md5.clone();
        let open = open.unwrap_or(!self.expanded.contains(&map));
        if open {
            self.expanded.insert(map);
        } else {
            self.expanded.remove(&map);
        }
        self.list_lines();
        self.selected = self.lines.iter().position(|l| *l == line).unwrap_or_else(|| {
            // It was one of the plays that are now hidden.
            self.lines.iter().position(|l| *l == Line::Map(group)).unwrap_or(0)
        });
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, folders: &[Folder], keyboard: bool) -> Option<Action> {
        self.frame += 1;
        for (path, image) in self.thumbnails.finished() {
            let handle = image.map(|i| ui.ctx().load_texture("thumbnail", i, Default::default()));
            self.textures.insert(path, Texture { handle, last_used: self.frame });
        }
        let mut action = if keyboard { self.keyboard(ui) } else { None };
        let before = self.filter.clone();
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 40.0));
        if self.header(ui, header) {
            action = Some(Action::Browse);
        }
        let filters = Rect::from_min_size(header.left_bottom() + vec2(0.0, 12.0), vec2(rect.width(), 28.0));
        self.filters(ui, filters, folders);
        let changed = self.filter != before;
        if changed {
            self.selected = 0;
            self.arrange();
        }

        let list = Rect::from_min_max(pos2(rect.left(), filters.bottom() + 8.0), rect.max);
        if self.lines.is_empty() {
            self.empty(ui, list, folders.iter().any(|f| f.enabled));
            return action;
        }
        let titles = Rect::from_min_size(list.min, vec2(list.width() - 10.0, 26.0));
        let reordered = self.column_titles(ui, titles);
        let list = Rect::from_min_max(pos2(list.left(), titles.bottom() + 4.0), list.max);
        self.list(ui, list, changed || reordered).or(action)
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect, to_top: bool) -> Option<Action> {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        child.spacing_mut().item_spacing.y = GAP;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if to_top {
            area = area.vertical_scroll_offset(0.0);
        } else if std::mem::take(&mut self.scroll_to_selected) {
            // Moves only as far as needed to see the selected line.
            let top = self.selected as f32 * (ROW + GAP);
            area = area.vertical_scroll_offset(self.scroll.clamp((top + ROW - rect.height()).max(0.0), top));
        }
        let mut action = None;
        let mut toggled = None;
        let output = area.show_rows(&mut child, ROW, self.lines.len(), |ui, range| {
            for n in range {
                let line = self.lines[n];
                let (response, toggle) = self.row(ui, line, n == self.selected);
                if toggle {
                    toggled = Some(line);
                } else if response.clicked() {
                    self.selected = n;
                    action = Some(Action::Open(self.play(line).replay.clone()));
                }
            }
        });
        self.scroll = output.state.clamped_offset().y;
        if let Some(line) = toggled {
            self.expand(line, None);
        }
        self.forget_old_textures();
        action
    }

    /// The arrows and Enter work even while typing in the search field.
    fn keyboard(&mut self, ui: &Ui) -> Option<Action> {
        let page = 8;
        let last = self.lines.len().checked_sub(1)?;
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        let mut to = self.selected;
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, page), (Key::PageUp, -page)] {
            if pressed(Modifiers::NONE, key) {
                to = to.saturating_add_signed(step).min(last);
            }
        }
        if to != self.selected {
            self.selected = to;
            self.scroll_to_selected = true;
        }
        let line = self.lines[self.selected];
        for (key, open) in [(Key::ArrowRight, true), (Key::ArrowLeft, false)] {
            // In the search field these move through the text.
            if (self.filter.search.is_empty() || !ui.ctx().egui_wants_keyboard_input()) && pressed(Modifiers::NONE, key)
            {
                self.expand(line, Some(open));
                self.scroll_to_selected = true;
            }
        }
        pressed(Modifiers::NONE, Key::Enter).then(|| Action::Open(self.play(self.lines[self.selected]).replay.clone()))
    }

    fn header(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
        let browse = button(&mut row, icon::FOLDER_OPEN, "Open replay").clicked();
        row.add_space(6.0);
        self.search_field(&mut row);
        let title = row.painter().text(rect.left_center(), Align2::LEFT_CENTER, "Library", medium(24.0), TEXT);
        if self.scores.is_some() {
            let plays: usize = self.groups.iter().map(Vec::len).sum();
            let count = format!("{plays} plays   {} maps", self.groups.len());
            let at = pos2(title.right() + 12.0, title.center().y + 3.0);
            row.painter().text(at, Align2::LEFT_CENTER, count, regular(14.0), DISABLED);
        }
        browse
    }

    fn search_field(&mut self, ui: &mut Ui) {
        let (rect, _) = ui.allocate_exact_size(vec2(260.0, 36.0), Sense::hover());
        ui.painter().rect_filled(rect, 18, PAPER);
        let glyph = pos2(rect.left() + 20.0, rect.center().y);
        ui.painter().text(glyph, Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, icons(16.0), DISABLED);
        let inner = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top() + 8.0), rect.max - vec2(14.0, 6.0));
        let hint = egui::RichText::new("Search, or +HD").color(DISABLED);
        let edit = egui::TextEdit::singleline(&mut self.filter.search).hint_text(hint).frame(egui::Frame::NONE);
        let response = ui.put(inner, edit);
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
    }

    fn filters(&mut self, ui: &mut Ui, rect: Rect, folders: &[Folder]) {
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        row.spacing_mut().item_spacing.x = 6.0;
        if chip(&mut row, "today", PRIMARY, self.filter.today).clicked() {
            self.filter.today = !self.filter.today;
        }
        if chip(&mut row, "with misses", colour(MISS), self.filter.with_misses).clicked() {
            self.filter.with_misses = !self.filter.with_misses;
        }
        row.add_space(10.0);
        let enabled = || folders.iter().filter(|f| f.enabled);
        if self.filter.source.as_ref().is_some_and(|s| !enabled().any(|f| f.name == *s)) {
            self.filter.source = None;
        }
        // With a single folder there is nothing to choose.
        for folder in enabled().filter(|_| enabled().count() > 1) {
            let on = self.filter.source.as_ref() == Some(&folder.name);
            if chip(&mut row, &folder.name, kind_colour(folder.kind), on).clicked() {
                self.filter.source = (!on).then(|| folder.name.clone());
            }
        }
    }

    fn column_titles(&mut self, ui: &mut Ui, rect: Rect) -> bool {
        let at = Columns::new(rect);
        let titles = [
            (Column::Map, "Map", Some(rect.left() + 4.0), Align2::LEFT_CENTER),
            (Column::Stars, "Stars", at.stars, Align2::RIGHT_CENTER),
            (Column::Mods, "Mods", at.mods, Align2::LEFT_CENTER),
            (Column::Accuracy, "Accuracy", Some(at.accuracy), Align2::RIGHT_CENTER),
            (Column::Misses, "Misses", Some(at.misses), Align2::RIGHT_CENTER),
            (Column::Combo, "Combo", Some(at.combo), Align2::RIGHT_CENTER),
            (Column::Date, "Date", Some(at.date), Align2::RIGHT_CENTER),
        ];
        let mut changed = false;
        for (column, name, x, align) in titles {
            let Some(x) = x else { continue };
            let on = self.column == column;
            let arrow = if self.descending { icon::CARET_DOWN } else { icon::CARET_UP };
            let text = if on { format!("{arrow} {name}") } else { name.to_owned() };
            let galley = ui.painter().layout_no_wrap(text, medium(12.0), Color32::PLACEHOLDER);
            let place = align.anchor_size(pos2(x, rect.center().y), galley.size());
            let response = ui.interact(place.expand(5.0), ui.scope_id().with(name), Sense::click());
            let tint = if on || response.hovered() { TEXT } else { DISABLED };
            ui.painter().galley_with_override_text_color(place.min, galley, tint);
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                self.descending = if on { !self.descending } else { column.starts_descending() };
                self.column = column;
                self.selected = 0;
                self.arrange();
                changed = true;
            }
        }
        changed
    }

    fn empty(&self, ui: &Ui, rect: Rect, found_osu: bool) {
        let (glyph, text, detail) = if self.scores.is_none() {
            (icon::HOURGLASS, "Reading your plays…", "")
        } else if !found_osu {
            (icon::FOLDER_OPEN, "osu! was not found", "Add its folder in the settings, or drop a replay here")
        } else if self.filter.is_empty() {
            (icon::REWIND, "No plays yet", "Finish a map in osu!, or drop a replay here")
        } else {
            (icon::MAGNIFYING_GLASS, "No plays match", "Try another search or remove the filters")
        };
        let center = rect.center() - vec2(0.0, 30.0);
        ui.painter().text(center - vec2(0.0, 40.0), Align2::CENTER_CENTER, glyph, icons(48.0), DIVIDER);
        ui.painter().text(center + vec2(0.0, 8.0), Align2::CENTER_CENTER, text, medium(18.0), SECONDARY);
        ui.painter().text(center + vec2(0.0, 34.0), Align2::CENTER_CENTER, detail, regular(14.0), DISABLED);
    }

    /// Returns the whole row, and whether the user wants to see or hide the other plays of the map.
    fn row(&mut self, ui: &mut Ui, line: Line, selected: bool) -> (Response, bool) {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width() - 10.0, ROW), Sense::click());
        let (group, is_try) = match line {
            Line::Map(group) => (group, false),
            Line::Try { group, .. } => (group, true),
        };
        let score = self.play(line).clone();
        let tries = self.groups[group].len();
        let at = Columns::new(rect);
        let body = if is_try { Rect::from_min_max(rect.min + vec2(36.0, 0.0), rect.max) } else { rect };
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered() || selected, 0.12);
        ui.painter().rect_filled(body, RADIUS, PAPER.lerp_to_gamma(RAISED, hover));
        ui.painter().rect_filled(
            Rect::from_min_size(body.min + vec2(0.0, 8.0), vec2(3.0, ROW - 16.0)),
            1,
            kind_colour(score.client),
        );

        let mut left = body.left() + 14.0;
        if !is_try {
            let picture = Rect::from_min_size(rect.min + vec2(3.0, 0.0), vec2(ROW * 1.8, ROW));
            self.thumbnail(ui, picture, score.background.as_ref(), hover);
            left = picture.right() + 14.0;
        }

        // The other plays of the map.
        let mut names = at.names;
        let mut toggled = false;
        if !is_try && tries > 1 {
            let caret = if self.expanded.contains(&score.beatmap_md5) { icon::CARET_UP } else { icon::CARET_DOWN };
            let text = format!("{tries} plays {caret}");
            let galley = ui.painter().layout_no_wrap(text, medium(12.0), Color32::PLACEHOLDER);
            let place = Align2::RIGHT_CENTER.anchor_size(pos2(names, rect.center().y), galley.size());
            let area = place.expand2(vec2(8.0, 14.0));
            let toggle = ui.interact(area, response.id.with("tries"), Sense::click());
            let tint = if toggle.hovered() { TEXT } else { SECONDARY };
            ui.painter().galley_with_override_text_color(place.min, galley, tint);
            toggled = toggle.clicked();
            names = area.left() - 6.0;
        }

        let painter = ui.painter();
        let width = names - left;
        let y = rect.center().y;
        if is_try {
            let player = elided(painter, &score.player, regular(14.0), SECONDARY, width);
            painter.galley(pos2(left, y - player.size().y * 0.5), player, SECONDARY);
        } else {
            let title = elided(painter, &score.title, medium(16.0), TEXT, width);
            painter.galley(pos2(left, rect.top() + 12.0), title, TEXT);
            let failed = if score.failed { "failed   " } else { "" };
            let detail = format!("{failed}[{}]   {}", score.difficulty, score.artist);
            let detail = elided(painter, &detail, regular(13.0), SECONDARY, width);
            painter.galley(pos2(left, rect.top() + 34.0), detail, SECONDARY);
        }
        if let (Some(x), Some(stars)) = (at.stars.filter(|_| !is_try), score.stars) {
            let stars = format!("{stars:.2} {}", icon::STAR);
            painter.text(pos2(x, y), Align2::RIGHT_CENTER, stars, regular(13.0), SECONDARY);
        }
        if let Some(x) = at.mods {
            mod_text(painter, &score.mods, x, y, 14.0);
        }
        numbers(painter, &score, &at, y);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        (response, toggled)
    }

    fn thumbnail(&mut self, ui: &Ui, rect: Rect, image: Option<&PathBuf>, hover: f32) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0, Color32::from_rgb(38, 38, 42));
        painter.text(rect.center(), Align2::CENTER_CENTER, icon::MUSIC_NOTES, icons(22.0), Color32::from_gray(74));
        let Some(path) = image else { return };
        let Some(texture) = self.textures.get_mut(path) else {
            self.textures.insert(path.clone(), Texture { handle: None, last_used: self.frame });
            self.thumbnails.request(path.clone());
            return;
        };
        texture.last_used = self.frame;
        if let Some(handle) = &texture.handle {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(handle.id(), rect, uv, Color32::from_gray((165.0 + 60.0 * hover) as u8));
        }
    }

    fn forget_old_textures(&mut self) {
        if self.textures.len() > CACHE {
            let mut used: Vec<u64> = self.textures.values().map(|t| t.last_used).collect();
            used.sort_unstable();
            let limit = used[used.len() - CACHE / 2];
            self.textures.retain(|_, t| t.last_used >= limit);
        }
    }
}

fn numbers(painter: &Painter, score: &Score, at: &Columns, y: f32) {
    let accuracy = format!("{:.2}%", score.accuracy * 100.0);
    painter.text(pos2(at.accuracy, y), Align2::RIGHT_CENTER, accuracy, medium(17.0), TEXT);
    let (text, tint) = misses(score);
    painter.text(pos2(at.misses, y), Align2::RIGHT_CENTER, text, medium(14.0), tint);
    let combo = format!("{}x", score.max_combo);
    painter.text(pos2(at.combo, y), Align2::RIGHT_CENTER, combo, regular(14.0), SECONDARY);
    painter.text(pos2(at.date, y), Align2::RIGHT_CENTER, ago(score.date), regular(13.0), DISABLED);
}

/// Text and colour for the number of misses.
pub fn misses(score: &Score) -> (String, Color32) {
    match score.misses {
        0 => ("no miss".into(), Color32::from_rgb(129, 199, 132)),
        1 => ("1 miss".into(), colour(MISS)),
        n => (format!("{n} miss"), colour(MISS)),
    }
}

fn kind_colour(kind: ClientKind) -> Color32 {
    client_colour(match kind {
        ClientKind::Lazer => Ruleset::Lazer,
        ClientKind::Stable => Ruleset::Stable,
    })
}

pub fn ago(date: i64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let minutes = (now - date).max(0) / 60;
    let (amount, unit) = match minutes {
        0 => return "just now".into(),
        m if m < 60 => (m, "minute"),
        m if m < 60 * 24 => (m / 60, "hour"),
        m if m < 60 * 24 * 30 => (m / (60 * 24), "day"),
        m if m < 60 * 24 * 365 => (m / (60 * 24 * 30), "month"),
        m => (m / (60 * 24 * 365), "year"),
    };
    format!("{amount} {unit}{} ago", if amount == 1 { "" } else { "s" })
}
