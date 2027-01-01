//! The first screen: every play that can be opened, day by day, and the details of the chosen one.

use super::corner;
use super::hud;
use super::preview::{Contents, Preview};
use super::theme::*;
use crate::library::{self, Clients, Thumbnails};
use crate::plays::{self, Column, Filter};
use crate::render::playfield::{GREAT, MEH, MISS, OK};
use crate::render::shapes::Picture;
use crate::session::Session;
use crate::settings::Settings;
use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Key, Layout, Modifiers, Rect, Sense, Stroke, TextureHandle, Ui,
    UiBuilder, pos2, vec2,
};
use egui_wgpu::wgpu::TextureFormat;
use rewind_core::analysis::Miss;
use rewind_core::sim::Ruleset;
use rewind_library::{ClientKind, Folder, Score};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

const BAR_HEIGHT: f32 = corner::BUTTON;
const ROW: f32 = 58.0;
const DAY: f32 = 34.0;
/// Thumbnails kept in memory, a few screens' worth.
const CACHE: usize = 160;
/// Texture coordinates of a complete image.
const WHOLE: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

pub enum Action {
    Open(PathBuf),
    Browse,
    Help,
}

/// What is over the library, and keeps it from using the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    Nothing,
    /// The selected play is still in sight.
    Panel,
    Everything,
}

/// A line of the list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    /// The date of the plays below. It holds the first one of them.
    Day(usize),
    /// The first play of a group, which stands for the rest.
    Group(usize),
    /// Another play of the same group.
    Try { group: usize, play: usize },
}

pub struct Home {
    /// Sorted by date, most recent first.
    scores: Option<Vec<Score>>,
    filter: Filter,
    column: Column,
    descending: bool,
    groups: Vec<Vec<usize>>,
    /// First plays of the groups whose plays are all visible.
    expanded: HashSet<PathBuf>,
    lines: Vec<Line>,
    /// Where each line starts, and at the end, where the last one ends.
    tops: Vec<f32>,
    selected: usize,
    focus_search: bool,
    scroll_to_selected: bool,
    scroll_to_top: bool,
    /// How far the list has been scrolled.
    scroll: f32,
    details: Option<Details>,
    preview: Option<Preview>,
    thumbnails: Thumbnails,
    textures: HashMap<PathBuf, Texture>,
    frame: u64,
}

struct Texture {
    /// Missing while it loads, or when the image is broken.
    handle: Option<TextureHandle>,
    last_used: u64,
}

/// What is known about the selected play. It arrives little by little.
struct Details {
    replay: PathBuf,
    news: Receiver<library::Preview>,
    session: Option<Box<Session>>,
    still: Option<TextureHandle>,
    picture: Option<Arc<Picture>>,
    /// Nothing else is coming.
    is_complete: bool,
    problem: Option<String>,
}

impl Details {
    /// Whether the replay has already been read, for better or worse.
    fn is_ready(&self) -> bool {
        self.session.is_some() || self.problem.is_some()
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
            tops: vec![0.0],
            selected: 0,
            focus_search: false,
            scroll_to_selected: false,
            scroll_to_top: false,
            scroll: 0.0,
            details: None,
            preview: None,
            thumbnails: Thumbnails::new(ctx),
            textures: HashMap::new(),
            frame: 0,
        }
    }

    pub fn set_scores(&mut self, scores: Vec<Score>) {
        // New plays push the rest down, but the selected one stays unless it was the first.
        let kept = self.selected_play().filter(|_| self.selected > 1).map(|s| s.replay.clone());
        self.scores = Some(scores);
        self.arrange();
        let place = kept.and_then(|k| self.lines.iter().position(|&l| self.play(l).is_some_and(|s| s.replay == k)));
        self.selected = place.unwrap_or_else(|| self.first());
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

    pub fn go_to_top(&mut self) {
        self.scroll_to_top = true;
    }

    /// Returns whether the search was hiding every play, so there was no selected one to keep.
    pub fn clear_search(&mut self) -> bool {
        if self.filter.search.is_empty() {
            return false;
        }
        let was_empty = self.lines.is_empty();
        self.filter.search.clear();
        self.filter_again();
        was_empty
    }

    /// After a change in the filter. The selected play stays while it passes, and otherwise the first one takes over.
    fn filter_again(&mut self) {
        let selected = self.selected_play().map(|s| s.replay.clone());
        self.arrange();
        self.scroll_to_top = true;
        if let Some(replay) = selected {
            self.choose(&replay);
        }
    }

    /// Selects a play and scrolls to it, unless the search or the filters hide it.
    pub fn choose(&mut self, replay: &Path) {
        let is_it = |&play: &usize| self.scores()[play].replay == replay;
        let place = self.groups.iter().enumerate().find_map(|(g, plays)| Some((g, plays.iter().position(is_it)?)));
        let Some((group, n)) = place else { return };
        let mut line = Line::Group(group);
        if n > 0 {
            self.expand(line, Some(true));
            line = Line::Try { group, play: self.groups[group][n] };
        }
        if let Some(place) = self.lines.iter().position(|l| *l == line) {
            self.selected = place;
            self.scroll_to_selected = true;
            self.scroll_to_top = false;
        }
    }

    fn arrange(&mut self) {
        self.groups = plays::arrange(self.scores(), &self.filter, self.column, self.descending);
        self.list_lines();
        self.selected = self.first();
    }

    /// The first line with a play.
    fn first(&self) -> usize {
        self.lines.iter().position(|l| !matches!(l, Line::Day(_))).unwrap_or(0)
    }

    fn list_lines(&mut self) {
        let scores = self.scores.as_deref().unwrap_or_default();
        let day = |play: usize| plays::local(scores[play].date).map(|d| d.date_naive());
        self.lines.clear();
        let mut last = None;
        for (group, plays) in self.groups.iter().enumerate() {
            if self.column == Column::Date && last != Some(day(plays[0])) {
                last = Some(day(plays[0]));
                self.lines.push(Line::Day(plays[0]));
            }
            self.lines.push(Line::Group(group));
            if self.expanded.contains(&scores[plays[0]].replay) {
                self.lines.extend(plays[1..].iter().map(|&play| Line::Try { group, play }));
            }
        }
        self.tops = vec![0.0];
        for line in &self.lines {
            let height = if matches!(line, Line::Day(_)) { DAY } else { ROW };
            self.tops.push(self.tops[self.tops.len() - 1] + height);
        }
        self.selected = self.selected.min(self.lines.len().saturating_sub(1));
    }

    fn play(&self, line: Line) -> Option<&Score> {
        let play = match line {
            Line::Day(_) => return None,
            Line::Group(group) => self.groups[group][0],
            Line::Try { play, .. } => play,
        };
        self.scores().get(play)
    }

    fn selected_play(&self) -> Option<&Score> {
        self.play(*self.lines.get(self.selected)?)
    }

    fn expand(&mut self, line: Line, open: Option<bool>) {
        let (Line::Group(group) | Line::Try { group, .. }) = line else { return };
        let first = self.scores()[self.groups[group][0]].replay.clone();
        let open = open.unwrap_or(!self.expanded.contains(&first));
        if open {
            self.expanded.insert(first);
        } else {
            self.expanded.remove(&first);
        }
        self.list_lines();
        self.selected = self.lines.iter().position(|l| *l == line).unwrap_or_else(|| {
            // It was one of the plays that are now hidden.
            self.lines.iter().position(|l| *l == Line::Group(group)).unwrap_or(0)
        });
    }

    /// Where to click, in a window of 900 points, to see the tries of a map.
    #[cfg(test)]
    pub fn searched(&self) -> &str {
        &self.filter.search
    }

    #[cfg(test)]
    pub fn filter_everything(&mut self, on: bool) {
        (self.filter.with_misses, self.filter.today) = (on, on);
        self.arrange();
    }

    #[cfg(test)]
    pub fn scrolled(&self) -> f32 {
        self.scroll
    }

    #[cfg(test)]
    pub fn is_preview_ready(&self) -> bool {
        let chosen = self.chosen();
        self.details.as_ref().is_some_and(|d| d.is_complete && Some(d.replay.as_path()) == chosen)
    }

    /// Where the preview is in its replay, while there is one.
    #[cfg(test)]
    pub fn preview_position(&self) -> Option<f64> {
        self.preview.as_ref()?.position()
    }

    #[cfg(test)]
    pub fn place_of_tries(&self) -> Option<egui::Pos2> {
        let is_closed =
            |g: usize| self.groups[g].len() > 1 && !self.expanded.contains(&self.scores()[self.groups[g][0]].replay);
        let closed = (0..self.lines.len()).filter(|&n| matches!(self.lines[n], Line::Group(g) if is_closed(g)));
        let mut places = closed.map(|n| pos2(300.0, BAR_HEIGHT + self.tops[n] - self.scroll + ROW * 0.5));
        places.find(|p| (100.0..860.0).contains(&p.y))
    }

    /// A play that is only in sight when its group is open.
    #[cfg(test)]
    pub fn some_try(&self) -> Option<PathBuf> {
        let group = self.groups.iter().rev().find(|g| g.len() > 1)?;
        Some(self.scores()[group[1]].replay.clone())
    }

    #[cfg(test)]
    pub fn chosen(&self) -> Option<&Path> {
        self.selected_play().map(|s| s.replay.as_path())
    }

    #[cfg(test)]
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        settings: &Settings,
        clients: &Clients,
        cover: Cover,
        target: TextureFormat,
    ) -> Option<Action> {
        self.frame += 1;
        let folders = &settings.folders;
        for (path, image) in self.thumbnails.finished() {
            let handle = image.map(|i| ui.ctx().load_texture("thumbnail", i, Default::default()));
            self.textures.insert(path, Texture { handle, last_used: self.frame });
        }
        let mut action = None;
        if cover == Cover::Nothing {
            action = self.keyboard(ui);
            self.focus_search |= is_typing(ui.ctx());
        }
        // Narrow windows open plays directly, without showing their details first.
        let side = match rect.width() {
            w if w >= 1240.0 => 440.0,
            // Less than this does not leave enough room for the search.
            w if w >= 1080.0 => 340.0,
            _ => 0.0,
        };
        let main = rect.with_max_x(rect.right() - side);
        let bar = Rect::from_min_size(main.min, vec2(main.width(), BAR_HEIGHT));
        let list = main.with_min_y(bar.bottom());
        if self.lines.is_empty() {
            self.empty(ui, list, folders.iter().any(|f| f.enabled));
        } else {
            action = self.list(ui, list, side == 0.0).or(action);
        }
        if side > 0.0 {
            self.follow_selection(ui.ctx(), clients);
            let is_active = cover != Cover::Everything && ui.input(|i| i.focused);
            action = self.panel(ui, rect.with_min_x(main.right()), settings, is_active, target).or(action);
        }
        // Last, because the search field asks to be scrolled into view, and any list after it obeys.
        let filter = self.filter.clone();
        let order = (self.column, self.descending);
        action = self.bar(ui, bar, folders).or(action);
        if self.filter != filter {
            self.filter_again();
            ui.ctx().request_repaint();
        } else if (self.column, self.descending) != order {
            self.arrange();
            self.scroll_to_top = true;
            ui.ctx().request_repaint();
        }
        action
    }

    fn bar(&mut self, ui: &mut Ui, rect: Rect, folders: &[Folder]) -> Option<Action> {
        ui.painter().rect_filled(rect, 0, BAR);
        let mut action = None;
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::right_to_left(Align::Center)));
        row.spacing_mut().item_spacing.x = 0.0;
        let (dots, _) = row.allocate_exact_size(vec2(52.0, BAR_HEIGHT), Sense::hover());
        action = self.menu(&mut row, dots).or(action);
        let enabled: Vec<&Folder> = folders.iter().filter(|f| f.enabled).collect();
        if self.filter.source.as_ref().is_some_and(|s| !enabled.iter().any(|f| f.name == *s)) {
            self.filter.source = None;
        }
        let is_narrow = rect.width() < 900.0;
        row.spacing_mut().button_padding.x = if is_narrow { 12.0 } else { 20.0 };
        // It also has a shortcut, so it leaves its place to the search when many filters are on.
        if !(is_narrow && self.filter.with_misses && self.filter.today)
            && tab(&mut row, "Open .osr", medium(15.0), None).clicked()
        {
            action = Some(Action::Browse);
        }
        // With a single folder there is nothing to choose. The layout goes from right to left.
        if enabled.len() > 1 {
            for folder in enabled.iter().rev() {
                let on = self.filter.source.as_ref() == Some(&folder.name);
                if tab(&mut row, &folder.name, brand(ruleset(folder.kind), 15.0), Some(on)).clicked() {
                    self.filter.source = Some(folder.name.clone());
                }
            }
            if tab(&mut row, "All", medium(15.0), Some(self.filter.source.is_none())).clicked() {
                self.filter.source = None;
            }
        }
        // These come from the menu, and are only here while they hide something.
        for (on, name) in [(&mut self.filter.with_misses, "With misses"), (&mut self.filter.today, "Today")] {
            if *on && tab(&mut row, name, medium(15.0), Some(true)).on_hover_text("Click to see every play").clicked() {
                *on = false;
            }
        }
        let field = rect.with_min_x(rect.left() + corner::IN_LIBRARY).with_max_x(row.min_rect().left());
        self.search_field(ui, field);
        action
    }

    fn search_field(&mut self, ui: &mut Ui, rect: Rect) {
        let painter = ui.painter();
        let glass = pos2(rect.left() + 20.5, rect.center().y - 1.5);
        let stroke = Stroke::new(2.0, TEXT);
        painter.circle_stroke(glass, 6.0, stroke);
        painter.line_segment([glass + vec2(4.5, 4.5), glass + vec2(9.5, 9.5)], stroke);
        let inner = Rect::from_min_max(
            pos2(rect.left() + 44.0, rect.center().y - 13.0),
            pos2(rect.right() - 8.0, rect.center().y + 13.0),
        );
        let hint = if inner.width() < 290.0 { "Search" } else { "Search a title, difficulty or +mods" };
        let hint = egui::RichText::new(hint).font(regular(17.0)).color(SECONDARY);
        let id = ui.scope_id().with("search");
        if std::mem::take(&mut self.focus_search) && !ui.memory(|m| m.has_focus(id)) {
            // Before the field, which then reads what is being typed in this same frame.
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let end = CCursor::new(self.filter.search.chars().count());
            state.cursor.set_char_range(Some(CCursorRange::one(end)));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let edit = egui::TextEdit::singleline(&mut self.filter.search)
            .id(id)
            .font(regular(17.0))
            .hint_text(hint)
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .frame(egui::Frame::NONE);
        ui.put(inner, edit);
    }

    fn menu(&mut self, ui: &mut Ui, rect: Rect) -> Option<Action> {
        let mut action = None;
        let button = dots_button(ui, rect, rect.center().y);
        menu(&button, egui::RectAlign::BOTTOM_END, 280.0, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            menu_title(ui, "Show only");
            if menu_item(ui, Some(self.filter.with_misses), "With misses", "") {
                self.filter.with_misses = !self.filter.with_misses;
            }
            if menu_item(ui, Some(self.filter.today), "Today", "") {
                self.filter.today = !self.filter.today;
            }
            menu_line(ui);
            menu_title(ui, "Sort by");
            let columns = [
                (Column::Date, "Date"),
                (Column::Map, "Title"),
                (Column::Stars, "Stars"),
                (Column::Mods, "Mods"),
                (Column::Accuracy, "Accuracy"),
                (Column::Misses, "Misses"),
                (Column::Combo, "Combo"),
            ];
            for (column, name) in columns {
                let on = self.column == column;
                if menu_choice(ui, on, name, "", Some(self.descending)) {
                    // Choosing the same one again turns the list around.
                    self.descending = if on { !self.descending } else { column.starts_descending() };
                    self.column = column;
                }
            }
            menu_line(ui);
            if menu_item(ui, None, "Shortcuts", "") {
                action = Some(Action::Help);
            }
        });
        action
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect, opens: bool) -> Option<Action> {
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        child.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        let mut area = egui::ScrollArea::vertical().id_salt("plays").auto_shrink(false);
        if std::mem::take(&mut self.scroll_to_top) {
            area = area.vertical_scroll_offset(0.0);
        } else if std::mem::take(&mut self.scroll_to_selected) {
            // Moves only as far as needed to see the selected line, with the date above it.
            let (top, bottom) = (self.tops[self.selected], self.tops[self.selected + 1]);
            let above =
                if self.selected > 0 && matches!(self.lines[self.selected - 1], Line::Day(_)) { DAY } else { 0.0 };
            // The list may have become shorter.
            let end = (self.tops[self.lines.len()] - rect.height()).max(0.0);
            area =
                area.vertical_scroll_offset(self.scroll.min(end).clamp((bottom - rect.height()).max(0.0), top - above));
        }
        let mut action = None;
        let mut toggled = None;
        let output = area.show_viewport(&mut child, |ui, view| {
            let total = self.tops[self.lines.len()];
            let (space, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
            let first = self.tops.partition_point(|&t| t <= view.top()).saturating_sub(1);
            for n in first..self.lines.len() {
                if self.tops[n] > view.bottom() {
                    break;
                }
                let place =
                    Rect::from_x_y_ranges(space.x_range(), space.top() + self.tops[n]..=space.top() + self.tops[n + 1]);
                match self.row(ui, place, n) {
                    Some(Click::Tries) => toggled = Some((self.lines[n], None)),
                    Some(Click::Select) if !opens => {
                        self.selected = n;
                        // A second click does not hide them again, because it may be the one that opens the play.
                        if matches!(self.lines[n], Line::Group(group) if self.groups[group].len() > 1) {
                            toggled = Some((self.lines[n], Some(true)));
                        }
                    }
                    Some(Click::Select | Click::Open) => {
                        self.selected = n;
                        action = self.selected_play().map(|s| Action::Open(s.replay.clone()));
                    }
                    None => {}
                }
            }
        });
        self.scroll = output.state.clamped_offset().y;
        if let Some((line, open)) = toggled {
            self.expand(line, open);
        }
        self.forget_old_textures();
        action
    }

    /// The arrows and Enter work even while typing in the search field.
    fn keyboard(&mut self, ui: &Ui) -> Option<Action> {
        if egui::Popup::is_any_open(ui.ctx()) {
            return None;
        }
        let last = self.lines.len().checked_sub(1)?;
        let pressed = |modifiers, key| ui.input_mut(|i| i.consume_key(modifiers, key));
        let is_day = |n: usize| matches!(self.lines[n], Line::Day(_));
        let mut to = self.selected;
        for (key, step) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, 8), (Key::PageUp, -8)] {
            if pressed(Modifiers::NONE, key) {
                to = to.saturating_add_signed(step).min(last);
                if is_day(to) {
                    // There is always a play below a date, and above it too, except for the first.
                    to = if step < 0 && to > 0 { to - 1 } else { to + 1 };
                }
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
        let opened = pressed(Modifiers::NONE, Key::Enter);
        self.selected_play().filter(|_| opened).map(|s| Action::Open(s.replay.clone()))
    }

    fn empty(&self, ui: &Ui, rect: Rect, found_osu: bool) {
        let (text, detail) = if self.scores.is_none() {
            ("Reading your plays…", "")
        } else if !found_osu {
            ("osu! was not found", "Add its folder in the settings, or drop a replay here")
        } else if self.filter.is_empty() {
            ("No plays yet", "Finish a map in osu!, or drop a replay here")
        } else {
            ("No plays match", "Try another search or remove the filters")
        };
        let center = rect.center();
        ui.painter().text(center, Align2::CENTER_CENTER, text, bold(20.0), TEXT);
        ui.painter().text(center + vec2(0.0, 28.0), Align2::CENTER_CENTER, detail, regular(15.0), SECONDARY);
    }

    fn row(&mut self, ui: &mut Ui, rect: Rect, n: usize) -> Option<Click> {
        let line = self.lines[n];
        if let Line::Day(play) = line {
            let at = pos2(rect.left() + 16.0, rect.center().y + 1.0);
            let day = day_name(self.scores()[play].date);
            ui.painter().text(at, Align2::LEFT_CENTER, day, medium(13.0), SECONDARY);
            return None;
        }
        let response = ui.interact(rect, ui.scope_id().with(("play", n)), Sense::click());
        let selected = n == self.selected;
        let body = rect.with_max_y(rect.bottom() - 2.0);
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
        let fill = if selected { SELECTED } else { PANEL.lerp_to_gamma(SELECTED, 0.45 * hover) };
        ui.painter().rect_filled(body, 0, fill);
        let score = self.play(line)?.clone();
        let (tries, is_try) = match line {
            Line::Group(group) => (self.groups[group].len(), false),
            _ => (1, true),
        };
        let mut left = rect.left();
        if is_try {
            left += 42.0;
        }
        let block = Rect::from_min_size(pos2(left, body.top()), vec2(42.0, body.height()));
        client_block(ui.painter(), block, ruleset(score.client), 22.0);
        left = block.right();
        if !is_try {
            let picture = Rect::from_min_size(block.right_top(), vec2(112.0, body.height()));
            self.thumbnail(ui, picture, score.background.as_ref(), selected);
            left = picture.right();
        }
        left += 16.0;

        // Where each column ends. Narrow windows leave out the combo.
        let y = body.center().y;
        let time = rect.right() - 20.0;
        let combo = (rect.width() > 700.0).then_some(time - 73.0);
        let misses_end = combo.unwrap_or(time + 20.0) - 93.0;
        let accuracy = misses_end - 104.0;
        let mut names = accuracy - 92.0;

        let mut click = None;
        let note = match (self.column, score.stars) {
            (Column::Stars, Some(stars)) => format!("{stars:.2} {}", icon::STAR),
            _ if tries > 1 => format!("{tries} tries"),
            _ => String::new(),
        };
        if !note.is_empty() {
            let galley = ui.painter().layout_no_wrap(note, regular(13.0), Color32::PLACEHOLDER);
            let place = Align2::RIGHT_CENTER.anchor_size(pos2(accuracy - 116.0, y), galley.size());
            names = place.left() - 16.0;
            let mut ink = SECONDARY;
            if tries > 1 {
                let toggle = ui.interact(place.expand2(vec2(10.0, 14.0)), response.id.with("tries"), Sense::click());
                if toggle.hovered() {
                    ink = TEXT;
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if toggle.on_hover_text("See them all").clicked() {
                    click = Some(Click::Tries);
                }
            }
            ui.painter().galley_with_override_text_color(place.min, galley, ink);
        }

        let painter = ui.painter();
        let title = elided(painter, &score.title, medium(16.0), TEXT, names - left);
        painter.galley(pos2(left, y - 11.0 - title.size().y * 0.5), title, TEXT);
        let below = y + 11.0;
        let room = names - left - 14.0 - score.mods.0.len() as f32 * 20.0;
        let name = elided(painter, &format!("[{}]", score.difficulty), regular(13.0), SECONDARY, room);
        let end = left + name.size().x;
        painter.galley(pos2(left, below - name.size().y * 0.5), name, SECONDARY);
        let end = mod_text(painter, &score.mods, end + 9.0, below, 13.0);
        if score.failed {
            painter.text(pos2(end + 9.0, below), Align2::LEFT_CENTER, "failed", regular(13.0), SECONDARY);
        }

        let unit = painter.text(pos2(accuracy, y + 2.5), Align2::RIGHT_CENTER, "%", regular(13.0), SECONDARY);
        let text = format!("{:.2}", score.accuracy * 100.0);
        painter.text(pos2(unit.left(), y), Align2::RIGHT_CENTER, text, medium(20.0), TEXT);
        let (count, tint) = misses(&score);
        let unit = painter.text(pos2(misses_end, y + 1.5), Align2::RIGHT_CENTER, " miss", regular(12.0), tint);
        painter.text(pos2(unit.left(), y), Align2::RIGHT_CENTER, count, bold(16.0), tint);
        if let Some(x) = combo {
            painter.text(pos2(x, y), Align2::RIGHT_CENTER, format!("{}x", score.max_combo), regular(15.0), TEXT);
        }
        // Without the date above, the hour alone would say nothing.
        let format = if self.column == Column::Date { "%H:%M" } else { "%d/%m/%y" };
        let when = plays::local(score.date).map(|d| d.format(format).to_string()).unwrap_or_default();
        painter.text(pos2(time, y), Align2::RIGHT_CENTER, when, regular(13.0), SECONDARY);

        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        click.or_else(|| match () {
            () if response.double_clicked() => Some(Click::Open),
            () if response.clicked() => Some(Click::Select),
            () => None,
        })
    }

    /// Reads the selected play in the background, one at a time while the selection moves quickly.
    fn follow_selection(&mut self, ctx: &egui::Context, clients: &Clients) {
        if let Some(details) = &mut self.details {
            loop {
                let news = match details.news.try_recv() {
                    Ok(news) => news,
                    Err(e) => {
                        details.is_complete = e == TryRecvError::Disconnected;
                        break;
                    }
                };
                match news {
                    library::Preview::Session(session) => details.session = Some(session),
                    library::Preview::Failed(problem) => details.problem = Some(problem),
                    library::Preview::Picture(image, picture) => {
                        details.still = Some(ctx.load_texture("background", image, Default::default()));
                        details.picture = Some(picture);
                    }
                }
            }
        }
        let Some(replay) = self.selected_play().map(|s| s.replay.clone()) else { return };
        if self.details.as_ref().is_none_or(|d| d.is_ready() && d.replay != replay) {
            let news = library::preview(replay.clone(), clients.clone(), ctx.clone());
            self.details = Some(Details {
                replay,
                news,
                session: None,
                still: None,
                picture: None,
                is_complete: false,
                problem: None,
            });
        }
    }

    /// Where and why each miss of the selected play happened.
    fn panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        settings: &Settings,
        is_active: bool,
        target: TextureFormat,
    ) -> Option<Action> {
        ui.painter().rect_filled(rect, 0, PANEL);
        let score = self.selected_play()?.clone();
        let details = self.details.as_ref().filter(|d| d.replay == score.replay);
        let painter = ui.painter().with_clip_rect(rect);
        let (left, right) = (rect.left() + 24.0, rect.right() - 24.0);
        let width = right - left;

        // Low windows keep the figures and give up part of the picture.
        let height = (rect.width() * 248.0 / 440.0).min(rect.height() * 0.28).round();
        let picture = Rect::from_min_size(rect.min, vec2(rect.width(), height));
        let shown = height / (rect.width() * 248.0 / 440.0);
        let uv = Rect::from_min_max(pos2(0.0, 0.5 - shown * 0.5), pos2(1.0, 0.5 + shown * 0.5));
        let contents = Contents {
            session: details.and_then(|d| d.session.as_deref()),
            still: details.and_then(|d| d.still.as_ref()).map(|t| (t.id(), uv)),
            picture: details.and_then(|d| d.picture.as_ref()),
            is_complete: details.is_some_and(|d| d.is_complete),
        };
        if self.preview.as_ref().is_none_or(|p| p.replay != score.replay) {
            self.preview = Some(Preview::new(score.replay.clone()));
        }
        if let Some(preview) = &mut self.preview {
            preview.show(ui, picture, &contents, settings, is_active, target);
        }
        let block = Rect::from_min_size(pos2(rect.right() - 68.0, rect.top()), vec2(68.0, 68.0));
        client_block(&painter, block, ruleset(score.client), 42.0);

        let mut y = picture.bottom() + 20.0;
        let mut job = egui::text::LayoutJob::simple(score.title.clone(), bold(22.0), TEXT, width);
        job.wrap.max_rows = 2;
        let title = painter.layout_job(job);
        y += title.size().y + 16.0;
        painter.galley(pos2(left, picture.bottom() + 20.0), title, TEXT);
        let room = width - 14.0 - score.mods.0.len() as f32 * 23.0;
        let name = elided(&painter, &format!("[{}]", score.difficulty), regular(15.0), SECONDARY, room);
        let end = left + name.size().x;
        painter.galley(pos2(left, y - name.size().y * 0.5), name, SECONDARY);
        mod_text(&painter, &score.mods, end + 10.0, y, 15.0);

        y += 54.0;
        let text = format!("{:.2}", score.accuracy * 100.0);
        let end = painter.text(pos2(left - 2.0, y), Align2::LEFT_CENTER, text, medium(56.0), TEXT).right();
        painter.text(pos2(end + 2.0, y + 9.0), Align2::LEFT_CENTER, "%", medium(26.0), SECONDARY);
        painter.text(pos2(right, y - 1.0), Align2::RIGHT_CENTER, format!("{}x", score.max_combo), regular(15.0), TEXT);
        let session = details.and_then(|d| d.session.as_deref());
        if let Some(rate) = session.and_then(|s| s.timeline.last().unstable_rate()) {
            painter.text(
                pos2(right, y + 21.0),
                Align2::RIGHT_CENTER,
                format!("UR {rate:.1}"),
                regular(15.0),
                SECONDARY,
            );
        }

        y += 58.0;
        let names = [("300", "great", GREAT), ("100", "ok", OK), ("50", "meh", MEH), ("miss", "miss", MISS)];
        for (i, (label, key, tint)) in names.into_iter().enumerate() {
            let x = left + width / 4.0 * i as f32;
            if let Some(session) = session {
                let count = session.replay.count(key);
                painter.text(pos2(x, y), Align2::LEFT_CENTER, count, bold(24.0), colour(tint));
                painter.text(pos2(x, y + 22.0), Align2::LEFT_CENTER, label, regular(13.0), SECONDARY);
            }
        }
        y += 50.0;
        painter.hline(rect.x_range(), y, Stroke::new(1.0, LINE));

        let button = rect.with_min_y(rect.bottom() - 64.0);
        let rest = Rect::from_min_max(pos2(rect.left(), y + 1.0), pos2(rect.right(), button.top()));
        if let Some(session) = session {
            misses_of(ui, rest, session);
        } else if let Some(problem) = details.and_then(|d| d.problem.as_ref()) {
            let text = painter.layout(problem.clone(), regular(15.0), WARNING, width);
            painter.galley(pos2(left, y + 20.0), text, WARNING);
        }
        main_button(ui, button, "Analyze", 19.0).clicked().then_some(Action::Open(score.replay))
    }

    fn thumbnail(&mut self, ui: &Ui, rect: Rect, image: Option<&PathBuf>, selected: bool) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0, if selected { EMPTY } else { Color32::from_rgb(38, 43, 56) });
        let Some(path) = image else { return };
        let Some(texture) = self.textures.get_mut(path) else {
            self.textures.insert(path.clone(), Texture { handle: None, last_used: self.frame });
            self.thumbnails.request(path.clone());
            return;
        };
        texture.last_used = self.frame;
        if let Some(handle) = &texture.handle {
            painter.image(handle.id(), rect, WHOLE, Color32::WHITE);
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

enum Click {
    Select,
    Open,
    Tries,
}

/// Whether some text arrives that no field is waiting for.
fn is_typing(ctx: &egui::Context) -> bool {
    if ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
        return false;
    }
    // With a button chosen with the Tab key, the space bar presses it.
    let on_button = ctx.egui_wants_keyboard_input();
    ctx.input(|i| {
        let mut is_held = false;
        !i.modifiers.alt
            && i.events.iter().any(|event| match event {
                // A key that was already down before coming here was not meant for the search.
                egui::Event::Key { pressed: true, repeat, .. } => {
                    is_held = *repeat;
                    false
                }
                egui::Event::Text(text) => !is_held && !(on_button && text == " "),
                _ => false,
            })
    })
}

/// A part of the bar at the top. The current one of a set has a line below.
fn tab(ui: &mut Ui, label: &str, font: FontId, on: Option<bool>) -> egui::Response {
    let text = ui.painter().layout_no_wrap(label.into(), font, Color32::PLACEHOLDER);
    let (rect, response) =
        ui.allocate_exact_size(vec2(text.size().x + ui.spacing().button_padding.x * 2.0, BAR_HEIGHT), Sense::click());
    let ink = if on == Some(false) && !response.hovered() { SECONDARY } else { TEXT };
    hover_square(ui, rect, &response);
    ui.painter().galley_with_override_text_color(rect.center() - text.size() * 0.5, text, ink);
    if on == Some(true) {
        ui.painter().rect_filled(rect.with_min_y(rect.bottom() - 4.0), 0, TEXT);
    }
    response
}

/// The misses of a play along the map, and the cause of each one.
fn misses_of(ui: &mut Ui, rect: Rect, session: &Session) {
    const LINE_HEIGHT: f32 = 40.0;
    let (left, right) = (rect.left() + 24.0, rect.right() - 24.0);
    let mut misses: Vec<&Miss> = session.analysis.misses.iter().collect();
    misses.sort_by(|a, b| session.moment(a).total_cmp(&session.moment(b)));
    let rail = Rect::from_min_max(pos2(left, rect.top() + 25.0), pos2(right, rect.top() + 29.0));
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rail, 0, EMPTY);
    let length = session.map.end_time().max(1.0) as f32;
    for miss in &misses {
        let x = egui::remap_clamp(session.moment(miss) as f32, 0.0..=length, left..=right - 4.0);
        let mark = Rect::from_min_size(pos2(x, rect.top() + 16.0), vec2(4.0, 22.0));
        painter.rect_filled(mark, 0, colour(MISS));
    }
    let list = rect.with_min_y(rect.top() + 46.0);
    if misses.is_empty() {
        let at = pos2(left, list.top() + LINE_HEIGHT * 0.5);
        painter.text(at, Align2::LEFT_CENTER, "No misses", regular(15.0), SECONDARY);
        return;
    }
    if list.height() < LINE_HEIGHT {
        return;
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(list));
    child.spacing_mut().item_spacing.y = 0.0;
    child.spacing_mut().scroll = egui::style::ScrollStyle::floating();
    // Each play starts at the top of its own list.
    let area = egui::ScrollArea::vertical().auto_shrink(false).id_salt((
        &session.replay.beatmap_md5,
        session.replay.end_time() as i64,
        misses.len(),
    ));
    area.show_rows(&mut child, LINE_HEIGHT, misses.len(), |ui, range| {
        for miss in &misses[range] {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE_HEIGHT), Sense::hover());
            let (painter, y) = (ui.painter(), row.center().y);
            let time = hud::clock(session.moment(miss));
            painter.text(pos2(left, y), Align2::LEFT_CENTER, time, regular(15.0), SECONDARY);
            painter.text(pos2(left + 52.0, y), Align2::LEFT_CENTER, miss.cause.label(), medium(15.0), TEXT);
            let mut figure = miss.figure(&session.map, &session.sim);
            if figure.ends_with('%') {
                figure += " off";
            }
            painter.text(pos2(right, y), Align2::RIGHT_CENTER, figure, regular(15.0), SECONDARY);
        }
    });
}

fn day_name(date: i64) -> String {
    use chrono::Datelike;
    let Some(date) = plays::local(date) else { return String::new() };
    let this_year = date.year() == chrono::Local::now().year();
    date.format(if this_year { "%-d %B" } else { "%-d %B %Y" }).to_string()
}

/// The number of misses, in red if there are any.
pub fn misses(score: &Score) -> (String, Color32) {
    (score.misses.to_string(), if score.misses == 0 { SECONDARY } else { colour(MISS) })
}

pub fn ruleset(kind: ClientKind) -> Ruleset {
    match kind {
        ClientKind::Lazer => Ruleset::Lazer,
        ClientKind::Stable => Ruleset::Stable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_keeps_the_selected_play() {
        let mut home = Home::new(egui::Context::default());
        home.set_scores(plays::tests::plays());
        let search = |home: &mut Home, text: &str| {
            home.filter.search = text.into();
            home.filter_again();
            home.chosen().map(|p| p.display().to_string())
        };
        home.choose(Path::new("/a-30"));
        assert_eq!(search(&mut home, "song").as_deref(), Some("/a-30"));
        assert_eq!(search(&mut home, "song a").as_deref(), Some("/a-30"));
        // It no longer matches, so the most recent one that does takes its place.
        assert_eq!(search(&mut home, "song a +dt").as_deref(), Some("/a-50"));
        assert_eq!(search(&mut home, "song c").as_deref(), Some("/c-20"));
        assert!(!home.clear_search());
        assert_eq!(home.chosen(), Some(Path::new("/c-20")));
        assert_eq!(search(&mut home, "nothing"), None);
        assert!(home.clear_search());
        assert_eq!(home.chosen(), Some(Path::new("/a-50")));
    }
}
