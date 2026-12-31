//! rewind's look: Material's dark theme with Roboto and a light blue accent.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Painter, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

pub use egui_phosphor::fill as icon;

pub const BACKGROUND: Color32 = Color32::from_rgb(18, 18, 18);
pub const PAPER: Color32 = Color32::from_rgb(30, 30, 30);
pub const RAISED: Color32 = Color32::from_rgb(44, 44, 44);
pub const PRIMARY: Color32 = Color32::from_rgb(144, 202, 249);
pub const TEXT: Color32 = Color32::WHITE;
pub const SECONDARY: Color32 = Color32::from_rgb(179, 179, 179);
pub const DISABLED: Color32 = Color32::from_rgb(120, 120, 120);
pub const DIVIDER: Color32 = Color32::from_rgb(48, 48, 48);
pub const RADIUS: u8 = 8;

/// Animation time of hover effects, in seconds.
const HOVER: f32 = 0.12;

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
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
    fonts.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Fill.font_data()));
    // The built-in fonts stay as a fallback for characters that Roboto lacks.
    let mut fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.push("phosphor".into());
    let family = |first: &str| std::iter::once(first.to_owned()).chain(fallback.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, family("roboto"));
    fonts.families.insert(FontFamily::Name("medium".into()), family("roboto-medium"));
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
        visuals.window_fill = Color32::from_rgb(36, 36, 36);
        visuals.window_stroke = Stroke::NONE;
        visuals.window_corner_radius = CornerRadius::same(RADIUS);
        visuals.menu_corner_radius = CornerRadius::same(RADIUS);
        visuals.extreme_bg_color = Color32::from_rgb(24, 24, 24);
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = faded(PRIMARY, 0.35);
        visuals.selection.stroke = Stroke::new(1.0, PRIMARY);
        let widgets = &mut visuals.widgets;
        for w in [&mut widgets.inactive, &mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
            w.corner_radius = CornerRadius::same(4);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        widgets.inactive.weak_bg_fill = Color32::from_rgb(52, 52, 52);
        widgets.inactive.bg_fill = Color32::from_rgb(70, 70, 70);
        widgets.hovered.weak_bg_fill = Color32::from_rgb(64, 64, 64);
        widgets.hovered.bg_fill = Color32::from_rgb(84, 84, 84);
        widgets.active.weak_bg_fill = Color32::from_rgb(76, 76, 76);
        widgets.active.bg_fill = PRIMARY;
    });
}

pub fn paper(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, RADIUS, PAPER);
}

/// A translucent card over the playfield.
pub fn glass(painter: &Painter, rect: Rect) {
    painter.rect(
        rect,
        RADIUS,
        Color32::from_rgba_unmultiplied(20, 20, 22, 190),
        Stroke::new(1.0, Color32::from_white_alpha(14)),
        StrokeKind::Inside,
    );
}

/// Material's round icon button.
pub fn icon_button(ui: &mut Ui, glyph: &str, size: f32, tint: Color32, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 14.0), Sense::click());
    paint_icon_button(ui, rect, &response, glyph, size, tint);
    response.on_hover_text(tooltip)
}

pub fn paint_icon_button(ui: &Ui, rect: Rect, response: &Response, glyph: &str, size: f32, tint: Color32) {
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), HOVER);
    let painter = ui.painter();
    if hover > 0.0 {
        painter.circle_filled(rect.center(), rect.width() * 0.5, Color32::from_white_alpha((22.0 * hover) as u8));
    }
    painter.text(rect.center(), Align2::CENTER_CENTER, glyph, icons(size), tint);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// Material's contained button.
pub fn button(ui: &mut Ui, glyph: &str, label: &str) -> Response {
    let text = ui.painter().layout_no_wrap(label.into(), medium(14.0), Color32::from_rgb(16, 24, 32));
    let size = vec2(text.size().x + 50.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hover = ui.ctx().animate_bool_with_time(response.id, response.hovered(), HOVER);
    let fill = PRIMARY.lerp_to_gamma(Color32::from_rgb(100, 181, 246), hover);
    let ink = Color32::from_rgb(16, 24, 32);
    ui.painter().rect_filled(rect, 4, fill);
    ui.painter().text(pos2(rect.left() + 22.0, rect.center().y), Align2::CENTER_CENTER, glyph, icons(18.0), ink);
    ui.painter().galley(pos2(rect.left() + 36.0, rect.center().y - text.size().y * 0.5), text, ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// A pill that can be switched on and off.
pub fn chip(ui: &mut Ui, label: &str, tint: Color32, on: bool) -> Response {
    let text = ui.painter().layout_no_wrap(label.into(), medium(12.0), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(text.size() + vec2(18.0, 10.0), Sense::click());
    let state = ui.ctx().animate_bool_with_time(response.id, on, HOVER);
    let hover = if response.hovered() { 0.08 } else { 0.0 };
    ui.painter().rect(
        rect,
        (rect.height() * 0.5) as u8,
        faded(tint, 0.20 * state + hover),
        Stroke::new(1.0, faded(tint, 0.25 + 0.45 * state)),
        StrokeKind::Inside,
    );
    let ink = DISABLED.lerp_to_gamma(TEXT, state);
    ui.painter().galley_with_override_text_color(rect.center() - text.size() * 0.5, text, ink);
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// Material's switch.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(response.id, *on, HOVER);
    let track = Rect::from_center_size(rect.center(), vec2(34.0, 14.0));
    let off = Color32::from_rgb(90, 90, 90);
    ui.painter().rect_filled(track, 7, off.lerp_to_gamma(faded(PRIMARY, 0.5), t));
    let x = egui::lerp(track.left() + 7.0..=track.right() - 7.0, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 10.0, Color32::from_rgb(224, 224, 224).lerp_to_gamma(PRIMARY, t));
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

/// Shortens a line of text so that it fits a width.
pub fn elided(painter: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(text.into(), egui::TextFormat::simple(font, colour));
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    painter.layout_job(job)
}

/// Colour that osu! gives to each group of mods.
pub fn mod_colour(acronym: &str) -> Color32 {
    match acronym {
        "HR" | "HD" | "DT" | "NC" | "FL" | "SD" | "PF" | "BL" | "ST" | "AC" => Color32::from_rgb(255, 102, 102),
        "EZ" | "NF" | "HT" | "DC" => Color32::from_rgb(178, 255, 102),
        "RX" | "AP" | "SO" | "AT" | "CN" => Color32::from_rgb(102, 204, 255),
        _ => Color32::from_rgb(140, 102, 255),
    }
}

/// Draws mod badges from left to right and returns where they end.
pub fn mod_badges(painter: &Painter, mods: &rewind_core::mods::Mods, left: f32, y: f32) -> f32 {
    let mut x = left;
    for m in &mods.0 {
        let tint = mod_colour(&m.acronym);
        let text = painter.layout_no_wrap(m.acronym.clone(), medium(11.0), Color32::from_rgb(20, 20, 24));
        let rect = Rect::from_min_size(pos2(x, y - 8.0), vec2(text.size().x + 10.0, 16.0));
        painter.rect_filled(rect, 4, tint);
        painter.galley(rect.center() - text.size() * 0.5, text, Color32::BLACK);
        x = rect.right() + 4.0;
    }
    x
}
