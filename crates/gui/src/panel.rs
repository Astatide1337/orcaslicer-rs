//! The panels of the tools in the 3D view: ImGui windows without a title in
//! `ImGuiWrapper::push_toolbar_style`, under the icon of their tool.
use crate::look::{self, Look, TEAL};
use eframe::egui::*;

pub(crate) mod im;

/// The text of ImGui's panels.
pub(crate) const TEXT: f32 = look::CANVAS;

/// Shows a panel whose left edge is at `anchor`, moved left as far as the canvas needs.
pub(crate) fn show<R>(ctx: &Context, id: &str, anchor: Pos2, canvas: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let area = Area::new(Id::new(id)).order(Order::Middle).fixed_pos(anchor).constrain_to(canvas);
    area.show(ctx, |ui| {
        let look = Look::of(ui);
        let frame = Frame::new().fill(look.panel).corner_radius(3).inner_margin(Margin::symmetric(20, 10));
        frame
            .show(ui, |ui| {
                style(ui);
                add(ui)
            })
            .inner
    })
    .inner
}

fn style(ui: &mut Ui) {
    let look = Look::of(ui);
    let style = ui.style_mut();
    style.override_font_id = Some(FontId::proportional(TEXT));
    style.spacing.item_spacing = vec2(10., 14.);
    style.spacing.button_padding = vec2(6., 3.);
    style.spacing.interact_size = vec2(40., 24.);
    style.wrap_mode = Some(TextWrapMode::Extend);
    let w = &mut style.visuals.widgets;
    // `ImGuiCol_Button` and its hovered colour
    let (fill, over) = (look.pick(0xFFFFFF, 0x3E3E45), look.pick(0xEEEEEE, 0x49494E));
    for (w, fill) in [(&mut w.inactive, fill), (&mut w.hovered, over), (&mut w.active, over)] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1., border());
        w.fg_stroke.color = ink(look);
        w.corner_radius = CornerRadius::same(2);
        w.expansion = 0.;
    }
    w.noninteractive.fg_stroke.color = ink(look);
    // `COL_GREEN_LIGHT`
    style.visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 156, 136, 64);
    style.visuals.selection.stroke.color = ink(look);
}
pub(crate) fn ink(look: Look) -> Color32 {
    look.pick(0x323A3D, 0xE6E6E7)
}
/// `ImGuiCol_Border` of ImGui's dark colours, which no style replaces.
fn border() -> Color32 {
    Color32::from_rgba_unmultiplied(110, 110, 128, 128)
}
/// The width of a text in the panels as `ImGui::CalcTextSize` gives it, rounded up to whole pixels.
pub(crate) fn width(ui: &Ui, text: &str) -> f32 {
    let font = FontId::proportional(TEXT);
    ui.fonts_mut(|f| text.chars().map(|c| f.glyph_width(&font, c)).sum::<f32>() + 0.999).floor()
}
/// ImGui rounds the height above the base line up.
const LOWER: f32 = 1.;
/// Writes at the left end of a row of 24.
pub(crate) fn write(ui: &Ui, row: Pos2, text: &str) {
    let colour = ink(Look::of(ui));
    ui.painter().text(row + vec2(0., 12. + LOWER), Align2::LEFT_CENTER, text, FontId::proportional(TEXT), colour);
}

/// Whether a field of a panel had the cursor in this frame or the one before, so that Escape is for the field.
pub(crate) fn typing(ctx: &Context) -> bool {
    let last: Option<u64> = ctx.data(|d| d.get_temp(Id::new("panel typing")));
    last.is_some_and(|last| last + 1 >= ctx.cumulative_pass_nr())
}
/// `ImGui::BBLInputDouble` in a box of 24. Gives the number once it is typed.
pub(crate) fn number(ui: &mut Ui, rect: Rect, id: Id, value: f64) -> (Response, Option<f64>) {
    number_in(ui, rect, id, value, Format { decimals: 2, unit: "", centred: false })
}
#[derive(Clone, Copy)]
pub(crate) struct Format<'a> {
    pub decimals: usize,
    /// Written behind the number.
    pub unit: &'a str,
    pub centred: bool,
}
fn number_in(ui: &mut Ui, rect: Rect, id: Id, value: f64, format: Format<'_>) -> (Response, Option<f64>) {
    let Format { decimals, unit, centred } = format;
    let shown = if value.is_nan() { String::new() } else { format!("{value:.decimals$}{unit}") };
    let frame = ui.ctx().cumulative_pass_nr();
    // What the field holds since it took the cursor, and what it said then. It is left when another field is clicked.
    let kept = ui.data_mut(|d| d.remove_temp::<(String, String, u64)>(id)).filter(|k| k.2 + 1 >= frame);
    let open = kept.is_some();
    let (mut text, first, _) = kept.unwrap_or_else(|| (shown.clone(), shown, frame));
    if ui.memory(|m| m.has_focus(id)) {
        ui.data_mut(|d| d.insert_temp(Id::new("panel typing"), frame));
        // `ImGuiInputTextFlags_CharsScientific`
        ui.input_mut(|i| {
            i.events.retain_mut(|e| match e {
                Event::Text(t) | Event::Paste(t) => {
                    t.retain(|c| c.is_ascii_digit() || ".-+*/eE".contains(c));
                    !t.is_empty()
                }
                _ => true,
            });
        });
    }
    let edit =
        TextEdit::singleline(&mut text).id(id).frame(false).margin(Margin { left: 4, right: 4, top: 4, bottom: 2 });
    let edit = edit.font(FontId::proportional(TEXT)).vertical_align(Align::Center);
    let edit = if centred { edit.horizontal_align(Align::Center) } else { edit };
    let r = ui.put(rect, edit.desired_width(rect.width()));
    if r.gained_focus() {
        crate::controls::select_all(ui, &r, &text);
    }
    let line = if r.has_focus() || r.hovered() { TEAL } else { border() };
    ui.painter().rect_stroke(rect, 2., Stroke::new(1., line), StrokeKind::Inside);
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, (text, first, frame)));
        return (r, None);
    }
    let typed = open && text != first && !ui.input(|i| i.key_pressed(Key::Escape));
    let next = if typed { calculate(text.trim_end().trim_end_matches(unit), value) } else { None };
    (r, next)
}
/// `ImGui::DataTypeApplyOpFromText`: a sign in front adds to, multiplies or divides what was there.
fn calculate(text: &str, now: f64) -> Option<f64> {
    let text = text.trim();
    let (sign, rest) = match text.chars().next()? {
        c @ ('+' | '*' | '/') => (c, text[1..].trim_start()),
        _ => (' ', text),
    };
    let v: f64 = rest.parse().ok()?;
    let v = match sign {
        '+' => now + v,
        '*' => now * v,
        '/' if v == 0. => return None,
        '/' => now / v,
        _ => v,
    };
    v.is_finite().then_some(v)
}

/// `ImGui::BBLBeginCombo` in `push_combo_style`. Gives the row that was picked.
pub(crate) fn combo(ui: &mut Ui, rect: Rect, id: &str, rows: &[String], now: usize) -> (Response, Option<usize>) {
    combo_in(ui, rect, id, rows, now, false)
}
fn combo_in(ui: &mut Ui, rect: Rect, id: &str, rows: &[String], now: usize, plain: bool) -> (Response, Option<usize>) {
    let r = ui.interact(rect, ui.id().with(id), Sense::click());
    // The boxes of 24 have a padding of 4 beside the text, those of 26 one of 6.
    let (high, pad) = (rect.height(), if rect.height() > 25. { 6. } else { 4. });
    let text = if plain { pad } else { high + pad };
    closed(ui, rect, &r, rows.get(now).map_or("", |s| s), (text, plain));
    let look = Look::of(ui);
    let mut picked = None;
    let frame = Frame::new().fill(look.panel).stroke(Stroke::new(1., border())).inner_margin(Margin::symmetric(3, 6));
    Popup::menu(&r).gap(0.).width(rect.width() - 8.).frame(frame).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let wide = rows.iter().map(|s| width(ui, s)).fold(rect.width() - 8., f32::max);
        for (i, text) in rows.iter().enumerate() {
            let (row, item) = ui.allocate_exact_size(vec2(wide, 24.), Sense::click());
            choice(ui, row, &item, i == now);
            write(ui, row.min, text);
            item.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, i == now, text));
            if item.clicked() {
                picked = Some(i);
            }
        }
    });
    (r, picked)
}
/// `ImGuiCol_BorderActive` of `push_combo_style`
fn over() -> Color32 {
    Color32::from_rgba_unmultiplied(0, 150, 136, 153)
}
/// `ImGui::BBLSelectable` without its text
pub(crate) fn choice(ui: &Ui, row: Rect, r: &Response, selected: bool) {
    if selected {
        ui.painter().rect_filled(row, 0., Color32::from_rgba_unmultiplied(0, 150, 136, 64));
    }
    if r.hovered() {
        ui.painter().rect_stroke(row, 0., Stroke::new(1., over()), StrokeKind::Inside);
    }
}
/// The box of a list. A plain one has its arrow at the right end.
fn closed(ui: &Ui, rect: Rect, r: &Response, shown: &str, (text, plain): (f32, bool)) {
    let look = Look::of(ui);
    let high = rect.height();
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(r));
    let hovered = r.hovered() && !open;
    if hovered {
        ui.painter().rect_filled(rect, 1., look.hover);
    } else if open {
        ui.painter().rect_filled(rect.with_max_x(rect.left() + high), 1., look.hover);
    }
    ui.painter().rect_stroke(rect, 1., Stroke::new(1., if hovered { over() } else { border() }), StrokeKind::Inside);
    if plain {
        // `ImGui::RenderArrow`, 0.4 of the font in size
        let middle = pos2(rect.right() - 0.5 * high, rect.center().y);
        let corners = [vec2(0., 5.4), vec2(-6.24, -5.4), vec2(6.24, -5.4)].map(|v| middle + v).to_vec();
        ui.painter().add(Shape::convex_polygon(corners, ink(look), Stroke::NONE));
    } else {
        // `ImGui::BBLRenderArrow`
        let middle = rect.left_center() + vec2(0.5 * high, 0.);
        let corners = [vec2(-6.24, -1.8), vec2(0., 1.8), vec2(6.24, -1.8)].map(|v| middle + v).to_vec();
        ui.painter().add(Shape::line(corners, Stroke::new(1., ink(look))));
    }
    write(ui, rect.min + vec2(text, 0.5 * high - 12.), shown);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, shown));
}

/// `ImGui::BBLCheckbox` with its text.
pub(crate) fn tick(ui: &mut Ui, at: Pos2, on: &mut bool, text: &str) -> Response {
    let square = 18.72;
    let size = vec2(square + 4. + width(ui, text), 24.);
    tick_in(ui, Rect::from_min_size(at, size), square, on, text)
}
fn tick_in(ui: &mut Ui, place: Rect, square: f32, on: &mut bool, text: &str) -> Response {
    let at = place.min;
    let mut r = ui.allocate_rect(place, Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let mark = Rect::from_min_size(at + vec2(0., 2.), Vec2::splat(square));
    let look = Look::of(ui);
    let fill = if *on {
        TEAL
    } else if r.hovered() {
        look.pick(0xEEEEEE, 0x54545A)
    } else {
        look.panel
    };
    ui.painter().rect(mark, 2., fill, Stroke::new(1., border()), StrokeKind::Inside);
    if *on {
        // `RenderCheckMark` with a margin of 3.
        let size = square - 6.;
        let thick = size / 5.;
        let (size, start) = (size - thick / 2., mark.min + Vec2::splat(3. + thick / 4.));
        let bottom = start + vec2(size / 3., size - size / 6.);
        let line = vec![bottom - Vec2::splat(size / 3.), bottom, bottom + vec2(2. * size / 3., -2. * size / 3.)];
        ui.painter().add(Shape::line(line, Stroke::new(thick, Color32::WHITE)));
    }
    write(ui, pos2(mark.right() + 4., mark.top() - 3.), text);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, text));
    r
}

/// `ImGuiWrapper::tooltip` while a panel is drawn: beside the pointer, or below it if there is no room.
pub(crate) fn tip(r: &Response, canvas: Rect, text: &str) {
    tip_in(r, canvas, text, im::MARGIN);
}
/// A tooltip takes the margins of the window it belongs to.
fn tip_in(r: &Response, canvas: Rect, text: &str, margin: Vec2) {
    // An open list keeps the pointer to itself.
    if !Popup::is_any_open(&r.ctx) {
        tip_at(r, canvas, text, margin);
    }
}
/// The same for a row of an open list
pub(crate) fn tip_over(r: &Response, canvas: Rect, text: &str) {
    tip_at(r, canvas, text, im::MARGIN);
}
fn tip_at(r: &Response, canvas: Rect, text: &str, margin: Vec2) {
    let over = r.enabled() && r.contains_pointer();
    let (Some(at), false) = (r.ctx.pointer_hover_pos().filter(|_| over), text.is_empty()) else {
        return;
    };
    let painter = r.ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("panel tip")));
    let galley = painter.layout(text.into(), FontId::proportional(TEXT), Color32::WHITE, 20. * im::FONT);
    let size = galley.size() + 2. * margin;
    let most = canvas.max - size - vec2(3., 3.);
    let place = if at.x + 24. <= most.x { vec2(24., 0.) } else { vec2(0., 24.) };
    let rect = Rect::from_min_size((at + place).min(most).max(canvas.min), size);
    let stroke = Stroke::new(1., border());
    painter.rect(rect, 3., Color32::from_rgba_unmultiplied(20, 20, 20, 240), stroke, StrokeKind::Inside);
    painter.galley(rect.min + margin, galley, Color32::WHITE);
}

/// The line of a separator, which reaches into the margins of the window.
pub(crate) fn rule(ui: &Ui, x: Rangef, y: f32) {
    let line = Rect::from_x_y_ranges(x.min - 10.0..=x.max + 10., y..=y + 1.);
    ui.painter().rect_filled(line, 0., Look::of(ui).pick(0xEDEDED, 0x3D3D45));
}

/// The round button that lists what keys and pointer do, in `render_tooltip_button`.
pub(crate) fn help(ui: &mut Ui, icon: Option<Image<'static>>, rows: &[(String, String)]) {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(21.), Sense::hover());
    help_at(ui, (rect, ui.min_rect().left()), r, icon, rows);
}
fn help_at(ui: &Ui, (rect, left): (Rect, f32), r: Response, icon: Option<Image<'static>>, rows: &[(String, String)]) {
    ui.painter().circle_filled(rect.center(), 10.5, Look::of(ui).accent());
    if let Some(icon) = icon {
        icon.paint_at(ui, rect.shrink(3.));
    }
    if rows.is_empty() {
        return;
    }
    if !r.contains_pointer() {
        return;
    }
    // `BeginTooltip2` at the left of the panel, one row below its content
    let keys: Vec<String> = rows.iter().map(|(key, _)| format!("{key}: ")).collect();
    let second = rows.iter().map(|(key, _)| width(ui, key)).fold(0., f32::max) + width(ui, ": ") + 35.;
    let wide = second + rows.iter().map(|(_, what)| width(ui, what)).fold(0., f32::max) + im::MARGIN.x;
    let size = vec2(wide, 28. * rows.len() as f32 - 10. + 2. * im::MARGIN.y);
    let most = ui.ctx().content_rect().max - size - vec2(3., 3.);
    let at = pos2(left - im::MARGIN.x, rect.top() + 52.).min(most);
    let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::new("panel help")));
    let place = Rect::from_min_size(at, size);
    painter.rect_filled(place, 3., Color32::from_rgba_unmultiplied(20, 20, 20, 240));
    for (i, (key, (_, what))) in keys.iter().zip(rows).enumerate() {
        let y = place.top() + im::MARGIN.y + 28. * i as f32 + 9. + LOWER;
        for (x, text, gray) in [(im::MARGIN.x, key, 172), (second, what, 255)] {
            let at = pos2(place.left() + x, y);
            painter.text(at, Align2::LEFT_CENTER, text, FontId::proportional(TEXT), Color32::from_gray(gray));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_field_calculates_with_a_sign_in_front() {
        let typed = |text| super::calculate(text, 8.);
        assert_eq!(
            [typed("+2"), typed("* 2"), typed("/4"), typed("-3"), typed("1e1")],
            [10., 16., 2., -3., 10.].map(Some)
        );
        assert_eq!([typed("/0"), typed("a"), typed(""), typed("inf")], [None; 4]);
    }
}
