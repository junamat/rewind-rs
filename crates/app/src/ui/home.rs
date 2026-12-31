//! The list of plays that can be opened.

use super::theme::*;
use crate::library::Thumbnails;
use crate::render::playfield::MISS;
use egui::{Align, Align2, Color32, CursorIcon, Layout, Rect, Sense, TextureHandle, Ui, UiBuilder, pos2, vec2};
use rewind_library::{ClientKind, Score};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const ROW: f32 = 76.0;
const GAP: f32 = 8.0;
/// Thumbnails kept in memory, a few screens' worth.
const CACHE: usize = 160;

pub enum Action {
    Open(PathBuf),
    Browse,
}

pub struct Home {
    scores: Option<Vec<Score>>,
    search: String,
    client: Option<ClientKind>,
    /// Indices of the plays that match the search.
    shown: Vec<usize>,
    thumbnails: Thumbnails,
    textures: HashMap<PathBuf, Texture>,
    frame: u64,
}

struct Texture {
    /// Missing while it loads, or when the image is broken.
    handle: Option<TextureHandle>,
    last_used: u64,
}

impl Home {
    pub fn new(ctx: egui::Context) -> Home {
        Home {
            scores: None,
            search: String::new(),
            client: None,
            shown: Vec::new(),
            thumbnails: Thumbnails::new(ctx),
            textures: HashMap::new(),
            frame: 0,
        }
    }

    pub fn set_scores(&mut self, scores: Vec<Score>) {
        self.scores = Some(scores);
        self.filter();
    }

    #[cfg(test)]
    pub fn has_scores(&self) -> bool {
        self.scores.is_some()
    }

    fn filter(&mut self) {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let matches = |s: &Score| {
            let text = format!("{} {} {} {}", s.title, s.artist, s.difficulty, s.player).to_lowercase();
            let mods = |w: &str| w.strip_prefix('+').is_some_and(|m| s.mods.has(&m.to_uppercase()));
            self.client.is_none_or(|c| c == s.client) && words.iter().all(|w| text.contains(w.as_str()) || mods(w))
        };
        let scores = self.scores.as_deref().unwrap_or_default();
        self.shown = scores.iter().enumerate().filter(|(_, s)| matches(s)).map(|(i, _)| i).collect();
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect, found_osu: bool) -> Option<Action> {
        self.frame += 1;
        for (path, image) in self.thumbnails.finished() {
            let handle = image.map(|i| ui.ctx().load_texture("thumbnail", i, Default::default()));
            self.textures.insert(path, Texture { handle, last_used: self.frame });
        }
        let mut action = None;
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 48.0));
        let mut row = ui.new_child(UiBuilder::new().max_rect(header).layout(Layout::right_to_left(Align::Center)));
        if button(&mut row, icon::FOLDER_OPEN, "Open replay").clicked() {
            action = Some(Action::Browse);
        }
        row.add_space(6.0);
        let mut changed = false;
        for (kind, name) in [(Some(ClientKind::Stable), "stable"), (Some(ClientKind::Lazer), "lazer"), (None, "all")] {
            if chip(&mut row, name, PRIMARY, self.client == kind).clicked() {
                self.client = kind;
                changed = true;
            }
        }
        row.add_space(6.0);
        changed |= self.search_field(&mut row);
        let title = row.painter().text(header.left_center(), Align2::LEFT_CENTER, "Recent plays", medium(24.0), TEXT);
        if self.scores.is_some() {
            let count = format!("{}", self.shown.len());
            let at = pos2(title.right() + 10.0, title.center().y + 3.0);
            row.painter().text(at, Align2::LEFT_CENTER, count, regular(14.0), DISABLED);
        }
        if changed {
            self.filter();
        }

        let list = Rect::from_min_max(pos2(rect.left(), header.bottom() + 12.0), rect.max);
        if self.shown.is_empty() {
            self.empty(ui, list, found_osu);
            return action;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        child.spacing_mut().item_spacing.y = GAP;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if changed {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_rows(&mut child, ROW, self.shown.len(), |ui, range| {
            for i in range {
                if self.row(ui, self.shown[i]) {
                    let score = &self.scores.as_ref().expect("there are rows")[self.shown[i]];
                    action = Some(Action::Open(score.replay.clone()));
                }
            }
        });
        self.forget_old_textures();
        action
    }

    fn search_field(&mut self, ui: &mut Ui) -> bool {
        let (rect, _) = ui.allocate_exact_size(vec2(260.0, 36.0), Sense::hover());
        ui.painter().rect_filled(rect, 18, PAPER);
        let glyph = pos2(rect.left() + 20.0, rect.center().y);
        ui.painter().text(glyph, Align2::CENTER_CENTER, icon::MAGNIFYING_GLASS, icons(16.0), DISABLED);
        let inner = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top() + 8.0), rect.max - vec2(14.0, 6.0));
        let hint = egui::RichText::new("Search, or +HD").color(DISABLED);
        let edit = egui::TextEdit::singleline(&mut self.search).hint_text(hint).frame(egui::Frame::NONE);
        ui.put(inner, edit).changed()
    }

    fn empty(&self, ui: &Ui, rect: Rect, found_osu: bool) {
        let (glyph, text, detail) = if self.scores.is_none() {
            (icon::HOURGLASS, "Reading your plays…", "")
        } else if !found_osu {
            (icon::FOLDER_OPEN, "osu! was not found", "Set its folder in the settings, or drop a replay here")
        } else if self.search.is_empty() {
            (icon::REWIND, "No plays yet", "Finish a map in osu!, or drop a replay here")
        } else {
            (icon::MAGNIFYING_GLASS, "Nothing matches the search", "")
        };
        let center = rect.center() - vec2(0.0, 30.0);
        ui.painter().text(center - vec2(0.0, 40.0), Align2::CENTER_CENTER, glyph, icons(48.0), DIVIDER);
        ui.painter().text(center + vec2(0.0, 8.0), Align2::CENTER_CENTER, text, medium(18.0), SECONDARY);
        ui.painter().text(center + vec2(0.0, 34.0), Align2::CENTER_CENTER, detail, regular(14.0), DISABLED);
    }

    fn row(&mut self, ui: &mut Ui, index: usize) -> bool {
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width() - 10.0, ROW), Sense::click());
        let score = &self.scores.as_ref().expect("there are rows")[index];
        let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), 0.12);
        let painter = ui.painter();
        painter.rect_filled(rect, RADIUS, PAPER.lerp_to_gamma(RAISED, hover));

        let picture = Rect::from_min_size(rect.min, vec2(ROW * 2.0, ROW));
        let corners = egui::CornerRadius { nw: RADIUS, sw: RADIUS, ne: 0, se: 0 };
        painter.rect_filled(picture, corners, Color32::from_rgb(38, 38, 42));
        painter.text(picture.center(), Align2::CENTER_CENTER, icon::MUSIC_NOTES, icons(24.0), Color32::from_gray(74));
        if let Some(path) = &score.background {
            match self.textures.get_mut(path) {
                Some(texture) => {
                    texture.last_used = self.frame;
                    if let Some(handle) = &texture.handle {
                        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        let tint = Color32::from_gray((165.0 + 60.0 * hover) as u8);
                        painter
                            .add(egui::epaint::RectShape::filled(picture, corners, tint).with_texture(handle.id(), uv));
                    }
                }
                None => {
                    self.textures.insert(path.clone(), Texture { handle: None, last_used: self.frame });
                    self.thumbnails.request(path.clone());
                }
            }
        }

        let left = rect.left() + ROW * 2.0 + 16.0;
        let right = rect.right() - 20.0;
        let numbers = right - 290.0;
        let width = numbers - left - 16.0;
        let title = elided(painter, &score.title, medium(16.0), TEXT, width);
        painter.galley(pos2(left, rect.top() + 11.0), title, TEXT);
        let stars = score.stars.map_or(String::new(), |s| format!("{} {s:.2}   ", icon::STAR));
        let detail = elided(
            painter,
            &format!("{stars}[{}]   {}", score.difficulty, score.artist),
            regular(13.0),
            SECONDARY,
            width,
        );
        painter.galley(pos2(left, rect.top() + 32.0), detail, SECONDARY);
        let detail = format!("{}   {}   osu!{}", score.player, ago(score.date), score.client);
        let detail = elided(painter, &detail, regular(12.0), DISABLED, width);
        painter.galley(pos2(left, rect.top() + 51.0), detail, DISABLED);

        let y = rect.center().y;
        let accuracy = format!("{:.2}%", score.accuracy * 100.0);
        painter.text(pos2(right, y - 9.0), Align2::RIGHT_CENTER, accuracy, medium(20.0), TEXT);
        painter.text(
            pos2(right, y + 13.0),
            Align2::RIGHT_CENTER,
            format!("{}x", score.max_combo),
            regular(13.0),
            SECONDARY,
        );
        let (text, tint) = match score.misses {
            0 => ("no miss".to_owned(), Color32::from_rgb(129, 199, 132)),
            1 => ("1 miss".to_owned(), colour(MISS)),
            n => (format!("{n} misses"), colour(MISS)),
        };
        painter.text(pos2(right - 96.0, y), Align2::RIGHT_CENTER, text, medium(14.0), tint);
        mod_text(painter, &score.mods, numbers, y, 15.0);

        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        response.clicked()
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

fn ago(date: i64) -> String {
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
