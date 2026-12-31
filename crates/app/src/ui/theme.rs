//! Colours, fonts and controls. Everything is flat, and colour is only used where it means something.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect,
    Response, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use rewind_core::sim::Ruleset;
use std::sync::Arc;

pub use egui_phosphor::fill as icon;

pub const BACKGROUND: Color32 = Color32::from_rgb(20, 22, 28);
pub const PANEL: Color32 = Color32::from_rgb(27, 30, 39);
pub const SELECTED: Color32 = Color32::from_rgb(51, 57, 75);
pub const BAR: Color32 = Color32::from_rgb(15, 17, 22);
pub const LINE: Color32 = Color32::from_rgb(44, 49, 64);
/// Parts of a graph or a picture that are not there yet.
pub const EMPTY: Color32 = Color32::from_rgb(52, 58, 74);
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 244);
pub const SECONDARY: Color32 = Color32::from_rgb(163, 169, 187);
/// Secondary text of the analyzer.
pub const MUTED: Color32 = Color32::from_rgb(148, 155, 176);
pub const ACCENT: Color32 = Color32::from_rgb(255, 102, 171);
pub const ACCENT_INK: Color32 = Color32::from_rgb(43, 7, 25);
pub const WARNING: Color32 = Color32::from_rgb(255, 183, 77);

/// Animation time of hover effects, in seconds.
const HOVER: f32 = 0.12;

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// The lettering of each client.
pub fn brand(ruleset: Ruleset, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ruleset.name().into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn colour(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn faded(c: Color32, alpha: f32) -> Color32 {
    c.gamma_multiply(alpha.clamp(0.0, 1.0))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add("roboto", damascene_fonts_roboto::ROBOTO_REGULAR);
    add("roboto-medium", damascene_fonts_roboto::ROBOTO_MEDIUM);
    add("roboto-bold", damascene_fonts_roboto::ROBOTO_BOLD);
    fonts.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Fill.font_data()));
    // The built-in fonts stay as a fallback for characters that Roboto lacks.
    let mut fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.push("phosphor".into());
    let family = |first: &str| std::iter::once(first.to_owned()).chain(fallback.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, family("roboto"));
    fonts.families.insert(FontFamily::Name("medium".into()), family("roboto-medium"));
    for name in ["bold", "lazer", "stable"] {
        fonts.families.insert(FontFamily::Name(name.into()), family("roboto-bold"));
    }
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["phosphor".into()]);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        use egui::TextStyle;
        style.text_styles = [
            (TextStyle::Heading, medium(20.0)),
            (TextStyle::Body, regular(14.0)),
            (TextStyle::Button, medium(14.0)),
            (TextStyle::Small, regular(12.0)),
            (TextStyle::Monospace, regular(14.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.interact_size.y = 30.0;
        style.interaction.selectable_labels = false;

        let visuals = &mut style.visuals;
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = PANEL;
        visuals.window_stroke = Stroke::new(1.0, LINE);
        visuals.window_corner_radius = CornerRadius::ZERO;
        visuals.menu_corner_radius = CornerRadius::ZERO;
        visuals.window_shadow = egui::Shadow::NONE;
        visuals.popup_shadow = egui::Shadow::NONE;
        visuals.extreme_bg_color = BAR;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = SELECTED;
        visuals.selection.stroke = Stroke::new(1.0, TEXT);
        visuals.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.4 };
        visuals.slider_trailing_fill = true;
        let widgets = &mut visuals.widgets;
        for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            w.corner_radius = CornerRadius::ZERO;
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        widgets.inactive.weak_bg_fill = LINE;
        widgets.inactive.bg_fill = EMPTY;
        widgets.hovered.weak_bg_fill = SELECTED;
        widgets.hovered.bg_fill = Color32::from_rgb(74, 82, 105);
        widgets.active.weak_bg_fill = SELECTED;
        widgets.active.bg_fill = TEXT;
        widgets.open.weak_bg_fill = SELECTED;
    });
}

/// An icon without a frame, which gets a square behind it under the pointer.
pub fn icon_button(ui: &mut Ui, glyph: &str, size: f32, tint: Color32, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 14.0), Sense::click());
    hover_square(ui, rect, &response);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icons(size), tint);
    response.on_hover_text(tooltip)
}

pub fn hover_square(ui: &Ui, rect: Rect, response: &Response) {
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), HOVER);
    if hover > 0.0 {
        ui.painter().rect_filled(rect, 0, Color32::from_white_alpha((20.0 * hover) as u8));
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// Three dots that open a menu.
pub fn dots_button(ui: &mut Ui, rect: Rect) -> Response {
    let response = ui.interact(rect, ui.scope_id().with("menu"), Sense::click());
    hover_square(ui, rect, &response);
    for i in -1..=1 {
        ui.painter().circle_filled(rect.center() + vec2(0.0, i as f32 * 7.0), 2.0, TEXT);
    }
    response.on_hover_text("Menu")
}

/// A line of a menu, with the key that does the same.
pub fn menu_item(ui: &mut Ui, on: bool, label: &str, shortcut: &str) -> bool {
    ui.add(egui::Button::selectable(on, label).shortcut_text(shortcut)).clicked()
}

/// A thin cross, which the icon font only has inside of a box.
pub fn close_button(ui: &mut Ui, size: f32, tooltip: &str) -> Response {
    let response = icon_button(ui, "", size, SECONDARY, tooltip);
    cross(ui.painter(), response.rect.center(), size * 0.32, Stroke::new(1.8, SECONDARY));
    response
}

pub fn cross(painter: &Painter, at: Pos2, arm: f32, stroke: Stroke) {
    painter.line_segment([at - vec2(arm, arm), at + vec2(arm, arm)], stroke);
    painter.line_segment([at - vec2(arm, -arm), at + vec2(arm, -arm)], stroke);
}

/// The main thing to do on a screen.
pub fn main_button(ui: &Ui, rect: Rect, label: &str, size: f32) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(label), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), HOVER);
    ui.painter().rect_filled(rect, 0, ACCENT.lerp_to_gamma(Color32::WHITE, 0.18 * hover));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, bold(size), ACCENT_INK);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// One of several choices next to each other.
pub fn choice(ui: &mut Ui, label: &str, font: FontId, on: bool) -> Response {
    let text = ui.painter().layout_no_wrap(label.into(), font, Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 20.0, 28.0), Sense::click());
    ui.painter().rect_filled(rect, 0, if on { SELECTED } else { Color32::TRANSPARENT });
    let ink = if on || response.hovered() { TEXT } else { SECONDARY };
    ui.painter().galley_with_override_text_color(rect.center() - text.size() * 0.5, text, ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(36.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(response.id, *on, HOVER);
    let track = Rect::from_center_size(rect.center(), vec2(36.0, 18.0));
    ui.painter().rect_filled(track, 0, EMPTY.lerp_to_gamma(TEXT, t));
    let x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, t);
    let knob = Rect::from_center_size(pos2(x, rect.center().y), vec2(12.0, 12.0));
    ui.painter().rect_filled(knob, 0, SECONDARY.lerp_to_gamma(BACKGROUND, t));
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// The letter of a client on its colour.
pub fn client_block(painter: &Painter, rect: Rect, ruleset: Ruleset, size: f32) {
    let (letter, ink, size) = match ruleset {
        Ruleset::Lazer => ("L", ACCENT_INK, size),
        Ruleset::Stable => ("S", Color32::from_rgb(4, 28, 48), size * 0.88),
    };
    painter.rect_filled(rect, 0, client_colour(ruleset));
    // Centred by its shape, because fonts leave room below for letters that go under the line.
    let text = painter.layout_no_wrap(letter.into(), brand(ruleset, size), ink);
    let place = rect.center() - text.mesh_bounds.center().to_vec2();
    painter.galley(place, text, ink);
}

/// Shortens a line of text so that it fits a width.
pub fn elided(painter: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(text.into(), egui::TextFormat::simple(font, colour));
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

/// Pink for osu!lazer and blue for osu!stable.
pub fn client_colour(ruleset: Ruleset) -> Color32 {
    match ruleset {
        Ruleset::Lazer => Color32::from_rgb(255, 102, 171),
        Ruleset::Stable => Color32::from_rgb(63, 169, 245),
    }
}

/// Colour of the mod that changes the play the most.
fn mods_colour(mods: &rewind_core::mods::Mods) -> Color32 {
    let colours = [
        ("EZ", Color32::from_rgb(126, 217, 87)),
        ("DT", Color32::from_rgb(169, 139, 255)),
        ("NC", Color32::from_rgb(169, 139, 255)),
        ("HT", Color32::from_rgb(159, 179, 200)),
        ("DC", Color32::from_rgb(159, 179, 200)),
        ("HR", Color32::from_rgb(255, 90, 90)),
        ("HD", Color32::from_rgb(255, 204, 34)),
    ];
    colours.into_iter().find(|(acronym, _)| mods.has(acronym)).map_or(TEXT, |(_, c)| c)
}

/// Writes mods like osu! does, as in `+HDDT`, and returns where the text ends.
pub fn mod_text(painter: &Painter, mods: &rewind_core::mods::Mods, left: f32, y: f32, size: f32) -> f32 {
    if mods.0.is_empty() {
        return left;
    }
    let text = mods.0.iter().fold("+".to_owned(), |text, m| text + &m.acronym);
    painter.text(pos2(left, y), Align2::LEFT_CENTER, text, bold(size), mods_colour(mods)).right()
}
