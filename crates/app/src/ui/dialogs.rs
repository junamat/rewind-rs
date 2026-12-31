//! Settings and help.

use super::corner;
use super::theme::*;
use crate::settings::{PreviewStart, Reaction, Settings};
use egui::{
    Align, Align2, Color32, Key, Layout, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2, pos2,
    vec2,
};
use rewind_core::sim::Ruleset;
use rewind_library::ClientKind;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::Path;

fn dialog(ctx: &egui::Context, title: &str, width: f32, contents: impl FnOnce(&mut Ui)) -> bool {
    let frame = egui::Frame::new().fill(PANEL).inner_margin(24);
    let modal = egui::Modal::new(egui::Id::unique(title)).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(bold(20.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = close_button(ui, 18.0, "Close").clicked();
            });
        });
        ui.add_space(8.0);
        always_show_scroll_bar(ui);
        // Low windows cannot show everything at once.
        let room = ctx.content_rect().height() - 120.0;
        let area = egui::ScrollArea::vertical().max_height(room).min_scrolled_height(room).auto_shrink([false, true]);
        area.show(ui, |ui| {
            // Beside the scroll bar, not under it.
            ui.set_max_width(width - 16.0);
            contents(ui);
        });
        close
    });
    modal.inner || modal.should_close()
}

fn line(ui: &mut Ui, name: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(30.0);
        ui.label(name);
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

/// What the user wants to choose a folder for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// A new folder in the list.
    Add,
    /// Another place for the folder at this position.
    Change(usize),
}

/// How wide the settings are, unless the window is even narrower.
pub const WIDTH: f32 = 580.0;
const PAD: f32 = 24.0;

/// Leaves the rest in sight, so that changes to the picture are seen at once. `buttons` is the room of those
/// at its top left. Returns whether to close it, and what to choose a folder for, if anything.
pub fn settings(
    ui: &mut Ui,
    rect: Rect,
    buttons: f32,
    settings: &mut Settings,
    problems: &HashMap<usize, String>,
) -> (bool, Option<Choose>) {
    let rest = corner::panel(ui, rect, buttons, "Settings");
    let place = Rect::from_center_size(pos2(rect.right() - 32.0, rect.top() + 30.0), Vec2::splat(36.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    let close = close_button(&mut child, 22.0, "Close (Esc)").clicked();

    let mut list = ui.new_child(UiBuilder::new().max_rect(rest));
    list.spacing_mut().item_spacing = Vec2::ZERO;
    // The menus and the fields of the list keep their own colours.
    let widgets = list.visuals().widgets.clone();
    always_show_scroll_bar(&mut list);
    let area = egui::ScrollArea::vertical().id_salt("settings").auto_shrink(false);
    let choose = area.show(&mut list, |ui| {
        ui.visuals_mut().widgets = widgets;
        options(ui, settings, problems)
    });
    (close, choose.inner)
}

fn options(ui: &mut Ui, settings: &mut Settings, problems: &HashMap<usize, String>) -> Option<Choose> {
    let percent = |v: f32| format!("{:.0}%", v * 100.0);
    section(ui, "Playfield");
    option(ui, "Background dim", |ui| measure(ui, &mut settings.background_dim, 0.0..=1.0, percent));
    option(ui, "Background blur", |ui| measure(ui, &mut settings.blur, 0.0..=1.0, percent));
    option(ui, "Playfield corners", |ui| _ = switch(ui, &mut settings.show_border));
    section(ui, "Notes");
    option(ui, "Fade circles in", |ui| _ = switch(ui, &mut settings.notes.fade_in));
    option(ui, "Fade circles out", |ui| _ = switch(ui, &mut settings.notes.fade_out));
    option(ui, "Snaking in sliders", |ui| _ = switch(ui, &mut settings.notes.snake_in));
    option(ui, "Snaking out sliders", |ui| _ = switch(ui, &mut settings.notes.snake_out));
    section(ui, "Library");
    let starts = [
        (PreviewStart::OnClick, "On click", "Click on the picture of the play"),
        (PreviewStart::AfterWait, "After a wait", "Leave the play selected for a moment"),
        (PreviewStart::Instantly, "Instantly", "As soon as the play is selected"),
    ];
    option(ui, "Preview the selected play", |ui| choices(ui, &mut settings.preview, &starts));
    if settings.preview == PreviewStart::AfterWait {
        option(ui, "Wait before the preview", |ui| {
            measure(ui, &mut settings.preview_wait, 0.5..=5.0, |v| format!("{} s", (v * 10.0).round() / 10.0));
            settings.preview_wait = (settings.preview_wait * 10.0).round() / 10.0;
        });
    }
    section(ui, "Sound");
    option(ui, "Volume", |ui| {
        let before = settings.volume;
        measure(ui, &mut settings.volume, 0.0..=1.0, percent);
        settings.muted &= settings.volume == before;
    });
    option(ui, "Delay the song", |ui| {
        let mut offset = settings.audio_offset as f32;
        measure(ui, &mut offset, -150.0..=150.0, |v| format!("{v:.0} ms").replace('-', "−"));
        settings.audio_offset = offset.round() as i32;
    });
    section(ui, "New plays");
    let reactions = [
        (Reaction::Nothing, "Nothing", "Do nothing"),
        (Reaction::Load, "Load it", "Have it ready without taking the focus"),
        (Reaction::Show, "Show it", "Bring the window to the front, at the last miss"),
    ];
    option(ui, "After saving a failed play", |ui| choices(ui, &mut settings.after_failing, &reactions));
    option(ui, "After finishing a map", |ui| choices(ui, &mut settings.after_finishing, &reactions));
    option(ui, "Open replays when they are exported", |ui| _ = switch(ui, &mut settings.open_exports));
    option(ui, "Stay in the tray when closed", |ui| _ = switch(ui, &mut settings.stay_in_tray));
    let title = section(ui, "osu! folders");
    let add = add_button(ui, pos2(title.right() - PAD, title.bottom() - 12.0));
    ui.add_space(8.0);
    folders(ui, settings, problems).or(add.then_some(Choose::Add))
}

fn section(ui: &mut Ui, name: &str) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let place = pos2(rect.left() + PAD, rect.bottom() - 4.0);
    ui.painter().text(place, Align2::LEFT_BOTTOM, name, medium(13.0), SECONDARY);
    rect
}

/// A line with a name on the left and its control on the right.
fn option(ui: &mut Ui, name: &str, control: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    ui.painter().text(pos2(rect.left() + PAD, rect.center().y), Align2::LEFT_CENTER, name, regular(15.0), TEXT);
    let place = rect.shrink2(vec2(PAD, 0.0));
    let layout = Layout::right_to_left(Align::Center);
    control(&mut ui.new_child(UiBuilder::new().max_rect(place).layout(layout).id_salt(name)));
}

/// A slider with its value. The filled part starts at zero.
fn measure(ui: &mut Ui, value: &mut f32, range: RangeInclusive<f32>, text: impl Fn(f32) -> String) {
    let (place, _) = ui.allocate_exact_size(vec2(64.0, 24.0), Sense::hover());
    slider(ui, 200.0, value, range, 0.0);
    ui.painter().text(place.right_center(), Align2::RIGHT_CENTER, text(*value), medium(15.0), TEXT);
}

fn add_button(ui: &Ui, right: Pos2) -> bool {
    let text = ui.painter().layout_no_wrap("+ Add a folder".into(), medium(14.0), TEXT);
    let rect = Align2::RIGHT_CENTER.anchor_size(right, vec2(text.size().x, 32.0));
    let response = ui.interact(rect.expand2(vec2(8.0, 0.0)), ui.scope_id().with("add"), Sense::click());
    hover_square(ui, response.rect, &response);
    ui.painter().galley(rect.center() - text.size() * 0.5, text, TEXT);
    response.clicked()
}

fn folders(ui: &mut Ui, settings: &mut Settings, problems: &HashMap<usize, String>) -> Option<Choose> {
    let mut choose = None;
    let mut remove = None;
    for (n, folder) in settings.folders.iter_mut().enumerate() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
        ui.painter().rect_filled(rect, 0, Color32::from_rgb(34, 38, 50));
        ui.add_space(2.0);

        let block = rect.with_max_x(rect.left() + 52.0);
        let (ruleset, other) = match folder.kind {
            ClientKind::Lazer => (Ruleset::Lazer, ClientKind::Stable),
            ClientKind::Stable => (Ruleset::Stable, ClientKind::Lazer),
        };
        client_block(ui.painter(), block, ruleset, 22.0);
        let client = ui.interact(block, ui.scope_id().with(("client", n)), Sense::click());
        hover_square(ui, block, &client);
        let tip = format!("It stores its data like osu!{}. Click if it is like osu!{other}", folder.kind);
        if client.on_hover_text(tip).clicked() {
            folder.kind = other;
        }

        let controls = rect.with_max_x(rect.right() - PAD);
        let layout = Layout::right_to_left(Align::Center);
        let mut row = ui.new_child(UiBuilder::new().max_rect(controls).layout(layout).id_salt(("folder", n)));
        switch(&mut row, &mut folder.enabled).on_hover_text("Use this folder");
        row.add_space(10.0);
        if close_button(&mut row, 22.0, "Remove from the list. Nothing is deleted").clicked() {
            remove = Some(n);
        }
        if folder_button(&mut row).clicked() {
            choose = Some(Choose::Change(n));
        }

        let text = Rect::from_min_max(
            pos2(block.right() + 16.0, rect.top()),
            pos2(row.min_rect().left() - 16.0, rect.bottom()),
        );
        let name = Rect::from_x_y_ranges(text.x_range(), rect.top() + 9.0..=rect.top() + 31.0);
        let edit = egui::TextEdit::singleline(&mut folder.name)
            .id_salt(("name", n))
            .font(medium(15.0))
            .char_limit(24)
            .margin(egui::Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .frame(egui::Frame::NONE);
        // In its own space, because placing it in the list would move the next line.
        let field = ui.new_child(UiBuilder::new().max_rect(name).id_salt(("field", n))).put(name, edit);
        if field.lost_focus() {
            // The key only leaves the field, instead of closing the settings too.
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
        if field.has_focus() || field.hovered() {
            let stroke = Stroke::new(1.0, if field.has_focus() { TEXT } else { OFF });
            ui.painter().hline(name.x_range(), name.bottom(), stroke);
        }
        let (line, tint) = match problems.get(&n).filter(|_| folder.enabled) {
            Some(problem) => (problem.clone(), WARNING),
            None => (short(&folder.path), SECONDARY),
        };
        let line = elided(ui.painter(), &line, regular(13.0), tint, text.width());
        let place = Rect::from_min_size(pos2(text.left(), rect.top() + 34.0), line.size());
        ui.painter().galley(place.min, line, tint);
        ui.interact(place, ui.scope_id().with(("path", n)), Sense::hover())
            .on_hover_text(folder.path.display().to_string());
    }
    if let Some(n) = remove {
        settings.remove_folder(n);
    }
    choose
}

/// The outline of a folder, because the icon font is all filled.
fn folder_button(ui: &mut Ui) -> Response {
    let response = icon_button(ui, "", 22.0, TEXT, "Choose another folder");
    let corner = response.rect.center() - vec2(10.0, 10.0);
    let outline = [(2.0, 16.0), (2.0, 4.0), (8.0, 4.0), (10.0, 7.0), (18.0, 7.0), (18.0, 16.0)];
    let points = outline.map(|(x, y)| corner + vec2(x, y)).to_vec();
    ui.painter().add(egui::Shape::closed_line(points, Stroke::new(1.8, TEXT)));
    response
}

/// A path with the user's own folder shortened.
fn short(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_owned)) {
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}

pub fn help(ctx: &egui::Context) -> bool {
    const SHORTCUTS: [(&str, &str); 19] = [
        ("Space", "Play or pause"),
        ("Q  /  E", "Previous or next miss"),
        ("A  /  D,  Left  /  Right", "One frame back or forward"),
        ("Ctrl + Left  /  Right", "1 ms back or forward"),
        ("Shift + Left  /  Right", "1 second back or forward"),
        ("W  /  S,  Up  /  Down", "Faster or slower"),
        ("Wheel", "Move through the replay"),
        ("Shift + wheel", "Zoom the keys"),
        ("Ctrl + wheel", "Speed"),
        ("Alt + wheel", "Volume"),
        ("F", "Hidden"),
        ("H", "Side panel"),
        ("R", "Rules of stable or lazer"),
        ("M", "Mute"),
        ("L", "Recent plays"),
        ("Esc", "Library, or clear its search"),
        ("Page Up  /  Page Down", "Newer or older play"),
        ("Ctrl + F", "Search in the library"),
        ("Ctrl + O", "Open a replay"),
    ];
    dialog(ctx, "Shortcuts", 430.0, |ui| {
        for (keys, what) in SHORTCUTS {
            line(ui, what, |ui| _ = ui.label(egui::RichText::new(keys).font(medium(13.0)).color(SECONDARY)));
        }
    })
}
