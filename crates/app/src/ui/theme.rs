//! Colours, fonts and controls. Everything is flat, and colour is only used where it means something.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Painter,
    Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Response, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use rewind_core::sim::Ruleset;
use std::ops::RangeInclusive;
use std::sync::Arc;

pub use egui_phosphor::fill as icon;

pub const BACKGROUND: Color32 = Color32::from_rgb(20, 22, 28);
pub const PANEL: Color32 = Color32::from_rgb(27, 30, 39);
pub const SELECTED: Color32 = Color32::from_rgb(51, 57, 75);
pub const BAR: Color32 = Color32::from_rgb(15, 17, 22);
pub const LINE: Color32 = Color32::from_rgb(44, 49, 64);
/// Menus, and controls that hold several choices.
pub const RAISED: Color32 = Color32::from_rgb(38, 43, 56);
/// The outline of what is off, and scroll bars.
/// How far lists move with each step of the wheel, which is about two plays.
pub const WHEEL_STEP: f32 = 120.0;
pub const OUTLINE: Color32 = Color32::from_rgb(107, 114, 136);
/// The choice of a menu, and controls that are off.
pub const OFF: Color32 = Color32::from_rgb(58, 65, 83);
/// Parts of a graph or a picture that are not there yet.
pub const EMPTY: Color32 = Color32::from_rgb(52, 58, 74);
pub const TEXT: Color32 = Color32::from_rgb(236, 238, 244);
pub const SECONDARY: Color32 = Color32::from_rgb(163, 169, 187);
/// Secondary text of the analyzer.
pub const MUTED: Color32 = Color32::from_rgb(148, 155, 176);
pub const ACCENT: Color32 = Color32::from_rgb(255, 102, 171);
pub const ACCENT_INK: Color32 = Color32::from_rgb(43, 7, 25);
pub const WARNING: Color32 = Color32::from_rgb(255, 139, 61);

/// The lettering of osu!lazer and osu!stable.
const QUICKSAND_BOLD: &[u8] = include_bytes!("../../fonts/Quicksand-Bold.ttf");
const UBUNTU_BOLD: &[u8] = include_bytes!("../../fonts/Ubuntu-Bold.ttf");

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
    add("quicksand", QUICKSAND_BOLD);
    add("ubuntu", UBUNTU_BOLD);
    fonts.font_data.insert("phosphor".into(), Arc::new(egui_phosphor::Variant::Fill.font_data()));
    // The built-in fonts stay as a fallback for characters that Roboto lacks.
    let mut fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.push("phosphor".into());
    let family = |first: &str| std::iter::once(first.to_owned()).chain(fallback.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, family("roboto"));
    fonts.families.insert(FontFamily::Name("medium".into()), family("roboto-medium"));
    fonts.families.insert(FontFamily::Name("bold".into()), family("roboto-bold"));
    fonts.families.insert(FontFamily::Name("lazer".into()), family("quicksand"));
    fonts.families.insert(FontFamily::Name("stable".into()), family("ubuntu"));
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["phosphor".into()]);
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.input_options.line_scroll_speed = WHEEL_STEP);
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

/// How much of a side panel is in sight, from 0 to 1. It slows down as it arrives, and leaves faster and
/// faster. It has to be asked on every frame, also while the panel is closed.
pub fn slide(ctx: &egui::Context, panel: &str, open: bool) -> f32 {
    let time = if open { 0.18 } else { 0.14 };
    let left = 1.0 - ctx.animate_bool_with_time(egui::Id::unique("slide").with(panel), open, time);
    1.0 - left.powi(3)
}

/// For lists where nothing else says that there is more.
pub fn always_show_scroll_bar(ui: &mut Ui) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        foreground_color: false,
        bar_width: 5.0,
        floating_width: 5.0,
        bar_outer_margin: 4.0,
        dormant_handle_opacity: 1.0,
        active_handle_opacity: 1.0,
        interact_handle_opacity: 1.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
        ..egui::style::ScrollStyle::floating()
    };
    let widgets = &mut ui.visuals_mut().widgets;
    (widgets.inactive.bg_fill, widgets.hovered.bg_fill, widgets.active.bg_fill) = (OUTLINE, SECONDARY, TEXT);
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

/// Something that opens a menu, and looks like a part of it while it is open.
pub fn menu_button(ui: &Ui, rect: Rect, name: &str) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(name), Sense::click());
    if Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response)) {
        ui.painter().rect_filled(rect, 0, RAISED);
    }
    hover_square(ui, rect, &response);
    response
}

/// Three dots that open a menu.
pub fn dots_button(ui: &Ui, rect: Rect, middle: f32) -> Response {
    let response = menu_button(ui, rect, "menu");
    for i in -1..=1 {
        ui.painter().circle_filled(pos2(rect.center().x, middle + i as f32 * 8.0), 2.0, TEXT);
    }
    response.on_hover_text("Menu")
}

/// A menu that touches its button, above or below it.
pub fn menu(
    button: &Response,
    align: RectAlign,
    width: f32,
    close: PopupCloseBehavior,
    contents: impl FnOnce(&mut Ui),
) {
    show_menu(Popup::menu(button).close_behavior(close), button, align, width, contents);
}

/// The same menu while nobody has opened it, only to look at it.
pub fn menu_peek(button: &Response, align: RectAlign, width: f32, contents: impl FnOnce(&mut Ui)) {
    // Not a menu for egui, or it would take the arrow keys. With its own id, or a click would close the real one.
    let id = button.id.with("peek");
    let popup = Popup::menu(button).id(id).kind(egui::PopupKind::Popup).open(true).interactable(false);
    show_menu(popup, button, align, width, contents);
}

fn show_menu(popup: Popup, button: &Response, align: RectAlign, width: f32, contents: impl FnOnce(&mut Ui)) {
    let screen = button.ctx.content_rect();
    let room = (button.rect.top() - screen.top()).max(screen.bottom() - button.rect.bottom());
    popup
        .align(align)
        .align_alternatives(&[])
        .gap(0.0)
        .frame(Frame::new().fill(RAISED).inner_margin(Margin::symmetric(0, 8)))
        .show(|ui| {
            ui.set_width(width);
            ui.set_max_height(room - 16.0);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.spacing_mut().scroll = egui::style::ScrollStyle::floating();
            egui::ScrollArea::vertical().show(ui, contents);
        });
}

fn menu_row(ui: &mut Ui, height: f32, fill: Color32) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    ui.painter().rect_filled(rect, 0, fill);
    hover_square(ui, rect, &response);
    (rect, response)
}

const MENU_PAD: f32 = 20.0;

/// A line of a menu, with the key that does the same. What can be turned on has a box.
pub fn menu_item(ui: &mut Ui, on: Option<bool>, label: &str, shortcut: &str) -> bool {
    menu_entry(ui, on.map(|on| (on, if on { TEXT } else { OUTLINE })), label, TEXT, shortcut)
}

/// A line of a menu for something that is drawn in a colour, with how many there are.
pub fn menu_mark(ui: &mut Ui, on: bool, tint: Color32, label: &str, count: usize) -> bool {
    menu_entry(ui, Some((on, tint)), label, if on { TEXT } else { SECONDARY }, &count.to_string())
}

fn menu_entry(ui: &mut Ui, mark: Option<(bool, Color32)>, label: &str, ink: Color32, note: &str) -> bool {
    let (rect, response) = menu_row(ui, 40.0, Color32::TRANSPARENT);
    let painter = ui.painter();
    let mut x = rect.left() + MENU_PAD;
    if let Some((on, tint)) = mark {
        let place = Rect::from_center_size(pos2(x + 8.0, rect.center().y), Vec2::splat(16.0));
        if on {
            painter.rect_filled(place, 0, tint);
        } else {
            painter.rect_stroke(place, 0, Stroke::new(2.0, tint), egui::StrokeKind::Inside);
        }
        x += 28.0;
    }
    painter.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, label, regular(15.0), ink);
    let end = pos2(rect.right() - MENU_PAD, rect.center().y);
    painter.text(end, Align2::RIGHT_CENTER, note, regular(13.0), SECONDARY);
    response.clicked()
}

/// One of several lines of a menu of which only one is chosen. The arrow tells the order of a list.
pub fn menu_choice(ui: &mut Ui, on: bool, label: &str, note: &str, descending: Option<bool>) -> bool {
    let (rect, response) = menu_row(ui, 36.0, if on { OFF } else { Color32::TRANSPARENT });
    let painter = ui.painter();
    let font = if on { bold(15.0) } else { regular(15.0) };
    painter.text(pos2(rect.left() + MENU_PAD, rect.center().y), Align2::LEFT_CENTER, label, font, TEXT);
    let end = pos2(rect.right() - MENU_PAD, rect.center().y);
    painter.text(end, Align2::RIGHT_CENTER, note, regular(13.0), SECONDARY);
    if let Some(descending) = descending.filter(|_| on) {
        let stroke = Stroke::new(1.6, TEXT);
        let down = if descending { 1.0 } else { -1.0 };
        let c = end - vec2(8.0, 0.0);
        let tip = c + vec2(0.0, 5.0 * down);
        painter.line_segment([c - vec2(0.0, 5.6 * down), tip], stroke);
        painter.line_segment([tip + vec2(-4.8, -4.8 * down), tip], stroke);
        painter.line_segment([tip + vec2(4.8, -4.8 * down), tip], stroke);
    }
    response.clicked()
}

pub fn menu_title(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let place = pos2(rect.left() + MENU_PAD, rect.bottom() - 4.0);
    ui.painter().text(place, Align2::LEFT_BOTTOM, text, regular(13.0), SECONDARY);
}

pub fn menu_line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, LINE));
}

/// A thin cross, which the icon font only has inside of a box.
pub fn close_button(ui: &mut Ui, size: f32, tooltip: &str) -> Response {
    let response = icon_button(ui, "", size, SECONDARY, tooltip);
    cross(ui.painter(), response.rect.center(), size * 0.32, Stroke::new(1.8, TEXT));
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

/// Several choices next to each other, of which one is always chosen.
pub fn choices<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, &str)]) {
    let texts: Vec<_> = options
        .iter()
        .map(|(_, label, _)| ui.painter().layout_no_wrap((*label).into(), medium(14.0), Color32::PLACEHOLDER))
        .collect();
    let width = texts.iter().map(|t| t.size().x + 28.0).sum();
    let (rect, whole) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, RAISED);
    let mut left = rect.left();
    for (n, ((option, label, tip), text)) in options.iter().zip(texts).enumerate() {
        let part = Rect::from_min_size(pos2(left, rect.top()), vec2(text.size().x + 28.0, rect.height()));
        left = part.right();
        let response = ui.interact(part, whole.id.with(n), Sense::click());
        let on = value == option;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
        let ink = match (on, response.hovered()) {
            (true, _) => BACKGROUND,
            (false, true) => TEXT,
            (false, false) => SECONDARY,
        };
        if on {
            ui.painter().rect_filled(part, 0, TEXT);
        }
        ui.painter().galley_with_override_text_color(part.center() - text.size() * 0.5, text, ink);
        if response.on_hover_text(*tip).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *value = *option;
        }
    }
}

/// A straight slider. What is filled starts at `origin`.
pub fn slider(ui: &mut Ui, width: f32, value: &mut f32, range: RangeInclusive<f32>, origin: f32) -> Response {
    const HANDLE: f32 = 8.0;
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let travel = rect.shrink2(vec2(HANDLE * 0.5, 0.0)).x_range();
    if let Some(pointer) = response.interact_pointer_pos() {
        let new = egui::remap_clamp(pointer.x, travel, range.clone());
        if new != *value {
            *value = new;
            response.mark_changed();
        }
    }
    response.widget_info(|| egui::WidgetInfo::slider(true, *value as f64, ""));
    let x_of = |v: f32| egui::remap_clamp(v, range.clone(), travel);
    let y = rect.center().y;
    let rail = Rect::from_x_y_ranges(rect.x_range(), y - 2.0..=y + 2.0);
    let (at, from) = (x_of(*value), if origin <= *range.start() { rect.left() } else { x_of(origin) });
    ui.painter().rect_filled(rail, 0, OFF);
    ui.painter().rect_filled(Rect::from_x_y_ranges(at.min(from)..=at.max(from), rail.y_range()), 0, TEXT);
    ui.painter().rect_filled(Rect::from_center_size(pos2(at, y), vec2(HANDLE, 20.0)), 0, TEXT);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(44.0, 24.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(response.id, *on, HOVER);
    ui.painter().rect_filled(rect, 0, OFF.lerp_to_gamma(TEXT, t));
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    let knob = Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(16.0));
    ui.painter().rect_filled(knob, 0, SECONDARY.lerp_to_gamma(BACKGROUND, t));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The letter of a client on its colour. Both letters are as tall for the same `height`.
pub fn client_block(painter: &Painter, rect: Rect, ruleset: Ruleset, height: f32) {
    let ink = match ruleset {
        Ruleset::Lazer => ACCENT_INK,
        Ruleset::Stable => Color32::from_rgb(4, 28, 48),
    };
    painter.rect_filled(rect, 0, client_colour(ruleset));
    // Text in egui is made bolder to be read on dark colours, which leaves jagged edges on these ones. A
    // picture with exactly the pixels that it takes on the screen has none.
    let ppp = painter.pixels_per_point();
    let pixels = (height * ppp).round().max(1.0) as u32;
    let id = egui::Id::unique("letter").with((ruleset.name(), pixels));
    let known = painter.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id));
    let texture = known.unwrap_or_else(|| {
        let texture = painter.ctx().load_texture("letter", letter(ruleset, pixels), egui::TextureOptions::NEAREST);
        painter.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
        texture
    });
    let size = texture.resolution_vec2();
    let corner = ((rect.center().to_vec2() * ppp - size * 0.5).round() / ppp).to_pos2();
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(texture.id(), Rect::from_min_size(corner, size / ppp), whole, ink);
}

/// Draws the letter of a client in white, `height` pixels tall from its highest to its lowest point.
fn letter(ruleset: Ruleset, height: u32) -> egui::ColorImage {
    use ab_glyph::{Font, FontRef, point};
    let (bytes, letter) = match ruleset {
        Ruleset::Lazer => (QUICKSAND_BOLD, 'L'),
        Ruleset::Stable => (UBUNTU_BOLD, 'S'),
    };
    let font = FontRef::try_from_slice(bytes).expect("the font is built in");
    let id = font.glyph_id(letter);
    let bounds = font.outline(id).expect("every font has capital letters").bounds;
    let (left, right) = (bounds.min.x.min(bounds.max.x), bounds.min.x.max(bounds.max.x));
    let (low, high) = (bounds.min.y.min(bounds.max.y), bounds.min.y.max(bounds.max.y));
    let scale = height as f32 / (high - low);
    let size = [((right - left) * scale).ceil() as usize, height as usize];
    let glyph = id.with_scale_and_position(scale * font.height_unscaled(), point(-left * scale, high * scale));
    let mut pixels = vec![Color32::TRANSPARENT; size[0] * size[1]];
    let outline = font.outline_glyph(glyph).expect("it has an outline");
    let start = outline.px_bounds().min;
    outline.draw(|x, y, coverage| {
        let (x, y) = (start.x as i32 + x as i32, start.y as i32 + y as i32);
        if (0..size[0] as i32).contains(&x) && (0..size[1] as i32).contains(&y) {
            let alpha = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[y as usize * size[0] + x as usize] = Color32::from_white_alpha(alpha);
        }
    });
    egui::ColorImage::new(size, pixels)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_letters_are_as_tall() {
        for height in [22, 42, 61] {
            for ruleset in [Ruleset::Lazer, Ruleset::Stable] {
                let image = letter(ruleset, height);
                let [width, rows] = image.resolution();
                let has_ink = |row: usize| image.pixels()[row * width..][..width].iter().any(|p| p.a() > 60);
                assert_eq!(rows, height as usize);
                assert!(has_ink(0) && has_ink(rows - 1), "{} at {height}", ruleset.name());
            }
        }
    }
}
