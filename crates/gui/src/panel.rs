//! The panels of the tools in the 3D view: ImGui windows without a title in
//! `ImGuiWrapper::push_toolbar_style`, under the icon of their tool.
use crate::look::{self, Look, TEAL};
use eframe::egui::*;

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
    for (w, fill) in [(&mut w.inactive, look.panel), (&mut w.hovered, look.hover), (&mut w.active, look.hover)] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1., look.line);
        w.corner_radius = CornerRadius::same(2);
        w.expansion = 0.;
    }
}

/// `ImGui::Separator` with the spacing around it.
pub(crate) fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.min_rect().width(), 1.), Sense::hover());
    let x = rect.x_range();
    ui.painter().hline(x, rect.center().y, Stroke::new(1., Look::of(ui).line));
}

/// A button in the teal of `GLGizmoUtils::push_orca_button_style`.
pub(crate) fn primary(ui: &mut Ui, text: String, on: bool) -> Response {
    let fill = if on { TEAL } else { Look::of(ui).track };
    let button = Button::new(RichText::new(text).color(Color32::WHITE)).fill(fill).stroke(Stroke::NONE);
    ui.add_enabled(on, button)
}

/// The buttons at the right end of the last row.
pub(crate) fn right<R>(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    // `width` is that of the panel before this row.
    let left = ui.cursor().left() - ui.min_rect().left();
    let size = vec2((width - left).max(0.), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add).inner
}

/// `bbl_slider_float_style` with the `BBLDragFloat` behind it.
pub(crate) fn slider(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, decimals: usize) -> bool {
    gauge(ui, value, range, decimals, [130., 52.], "")
}

/// A slider and its field of the given widths, with a unit behind the number.
pub(crate) fn gauge(
    ui: &mut Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    decimals: usize,
    [track, field]: [f32; 2],
    unit: &str,
) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(track, 24.), Sense::click_and_drag());
    let (low, high) = (*range.start(), *range.end());
    let before = *value;
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged() || r.clicked()) {
        *value = low + ((at.x - rect.left()) / rect.width()).clamp(0., 1.) * (high - low);
    }
    let x = rect.left() + ((*value - low) / (high - low).max(f32::EPSILON)).clamp(0., 1.) * rect.width();
    let y = rect.center().y;
    let look = Look::of(ui);
    ui.painter().hline(rect.x_range(), y, Stroke::new(2., look.track));
    ui.painter().hline(rect.left()..=x, y, Stroke::new(2., TEAL));
    let handle = vec![pos2(x, y + 1.), pos2(x + 5., y + 11.), pos2(x - 5., y + 11.)];
    ui.painter().add(Shape::convex_polygon(handle, TEAL, Stroke::NONE));
    let number = DragValue::new(value).speed(0.).range(range).fixed_decimals(decimals).suffix(unit);
    ui.add_sized([field, 24.], number);
    *value != before
}

/// The round button that lists what keys and pointer do, in `render_tooltip_button`.
pub(crate) fn help(ui: &mut Ui, icon: Option<Image<'static>>, rows: &[(String, String)]) {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(21.), Sense::hover());
    ui.painter().circle_filled(rect.center(), 10.5, TEAL);
    if let Some(icon) = icon {
        icon.paint_at(ui, rect.shrink(3.));
    }
    if rows.is_empty() {
        return;
    }
    r.on_hover_ui(|ui| {
        ui.style_mut().override_font_id = Some(FontId::proportional(TEXT));
        Grid::new("panel_help").num_columns(2).show(ui, |ui| {
            for (keys, what) in rows {
                ui.colored_label(TEAL, format!("{keys}: "));
                ui.label(what);
                ui.end_row();
            }
        });
    });
}
