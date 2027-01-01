//! Lays a panel out line by line as ImGui does, so that the code of a tool can follow that of the original.
//! The panels here push a `FramePadding` of 6 by 4 on top of `push_toolbar_style`.
use super::*;

pub(crate) const PAD: Vec2 = vec2(6., 4.);
/// `FramePadding` where a panel does not push its own
pub(crate) const PLAIN: Vec2 = vec2(4., 3.);
const SPACE: Vec2 = vec2(10., 10.);
pub(crate) const MARGIN: Vec2 = vec2(20., 10.);
/// `ImGui::GetFontSize`
pub(crate) const FONT: f32 = 18.;
/// `1.5 * slider_icon_width`: the box behind a slider.
pub(crate) const NUMBER: f32 = 52.;
/// The side of an icon glyph: 16 at a font of 15, and 3 more behind it.
pub(crate) const ICON: f32 = 19.;
/// `ImGuiWrapper::COL_WARNING`
pub(crate) const WARNING: Color32 = Color32::from_rgb(241, 117, 78);

pub(crate) struct Im<'a> {
    pub ui: &'a mut Ui,
    /// The left top corner of the window. Offsets count from here.
    window: Pos2,
    /// `CursorPos` and `CursorPosPrevLine`
    pub at: Pos2,
    before: Pos2,
    /// The height and the base line of the row so far, and those of the last one.
    row: [f32; 2],
    last: [f32; 2],
    far: Pos2,
    /// The right end of the content in the last frame.
    right: f32,
    rules: Vec<f32>,
    /// `ImGuiStyleVar_ItemSpacing`
    pub space: Vec2,
    /// `ImGuiStyleVar_FramePadding`
    pub pad: Vec2,
    /// `ImGui::Indent`, which counts from the next row
    pub indent: f32,
    /// `ImGuiCol_Text`
    pub ink: Color32,
    /// Without a window of its own: nothing is rounded, and tooltips have hardly a margin.
    bare: bool,
}

/// What a slider has to tell: `get_last_slider_status`.
pub(crate) struct Slide {
    pub r: Response,
    pub changed: bool,
    pub stopped: bool,
}

/// Shows a panel with its left edge at `anchor`, moved left as far as the canvas needs.
pub(crate) fn show<R>(ctx: &Context, id: &str, anchor: Pos2, canvas: Rect, add: impl FnOnce(&mut Im<'_>) -> R) -> R {
    super::show(ctx, id, anchor, canvas, |ui| lay(ui, id, add))
}

/// Shows items on the canvas without a window around them, with the spacing of ImGui's own style.
pub(crate) fn bare<R>(ctx: &Context, id: &str, at: Pos2, add: impl FnOnce(&mut Im<'_>) -> R) -> R {
    let area = Area::new(Id::new(id)).order(Order::Foreground).fixed_pos(at);
    area.show(ctx, |ui| {
        style(ui);
        lay(ui, id, |im| {
            (im.pad, im.space, im.bare) = (PLAIN, Vec2::splat(4.), true);
            add(im)
        })
    })
    .inner
}

/// The same for a panel that can be taller than the canvas. It stays at the toolbar, and its rows can be scrolled.
pub(crate) fn show_tall<R>(ctx: &Context, id: &str, at: (Pos2, Rect), add: impl FnOnce(&mut Im<'_>) -> R) -> R {
    let (anchor, mut canvas) = at;
    canvas.min.y = canvas.min.y.max(anchor.y);
    super::show(ctx, id, anchor, canvas, |ui| {
        thin_bars(ui);
        // At the edge of the window, which is a margin away.
        let scroll = &mut ui.spacing_mut().scroll;
        (scroll.bar_inner_margin, scroll.bar_outer_margin) = (MARGIN.x - scroll.bar_width, -MARGIN.x);
        let high = canvas.height() - 2. * MARGIN.y;
        // An area offers no more room than it had before.
        ScrollArea::vertical().max_height(high).min_scrolled_height(high).show(ui, |ui| lay(ui, id, add)).inner
    })
}
/// Bars as wide as `ImGuiStyleVar_ScrollbarSize` of the Text and SVG panels
pub(crate) fn thin_bars(ui: &mut Ui) {
    // `ImGuiCol_ScrollbarGrab` and `ScrollbarGrabHovered`
    let all = &mut ui.visuals_mut().widgets;
    for (state, gray) in [(&mut all.inactive, 107), (&mut all.hovered, 237), (&mut all.active, 237)] {
        state.bg_fill = Color32::from_gray(gray);
    }
    ui.spacing_mut().scroll = style::ScrollStyle {
        bar_width: 4.,
        handle_min_length: 10.,
        bar_inner_margin: 0.,
        bar_outer_margin: 0.,
        dormant_handle_opacity: 1.,
        active_handle_opacity: 1.,
        ..style::ScrollStyle::solid()
    };
}

/// Lays out what is within the margins of a window.
fn lay<R>(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Im<'_>) -> R) -> R {
    let start = ui.cursor().min;
    let key = Id::new(id).with("width");
    let width: Option<f32> = ui.data(|d| d.get_temp(key));
    let mut im = Im {
        window: start - MARGIN,
        at: start,
        before: start,
        row: [0.; 2],
        last: [0.; 2],
        far: start,
        right: start.x + width.unwrap_or_default(),
        rules: vec![],
        space: SPACE,
        pad: PAD,
        indent: 0.,
        ink: ink(Look::of(ui)),
        bare: false,
        ui,
    };
    let out = add(&mut im);
    let (far, rules) = (im.far, im.rules);
    for y in rules {
        rule(ui, Rangef::new(start.x, far.x), y);
    }
    ui.allocate_rect(Rect::from_min_max(start, far), Sense::hover());
    if width != Some(far.x - start.x) {
        ui.data_mut(|d| d.insert_temp(key, far.x - start.x));
        ui.ctx().request_repaint();
    }
    out
}

impl Im<'_> {
    fn frame(&self) -> f32 {
        FONT + 2. * self.pad.y
    }
    /// An empty `BeginTable` and `EndTable` is an item without a height.
    pub fn nothing(&mut self) {
        self.item(Vec2::ZERO, None);
    }
    /// `ImGuiWrapper::image_button` with the glyph of an icon
    pub fn glyph(&mut self, id: impl std::hash::Hash, icon: Option<Image<'static>>, tip: &str) -> Response {
        let size = Vec2::splat(ICON) + 2. * self.pad;
        let r = self.icon_button(id, icon, tip, size);
        self.ui.painter().rect_stroke(r.rect, self.round(), Stroke::new(1., border()), StrokeKind::Inside);
        r
    }
    fn round(&self) -> f32 {
        if self.bare { 0. } else { 2. }
    }
    /// `push_confirm_button_style`, or `push_cancel_button_style`
    pub fn answer(&mut self, text: &str, confirm: bool) -> Response {
        self.answer_in(text, confirm, true, self.round() as u8)
    }
    /// The same with round ends. One that is off is half clear.
    pub fn action(&mut self, text: &str, on: bool, confirm: bool) -> Response {
        let pad = std::mem::replace(&mut self.pad, vec2(10., 3.));
        let r = self.answer_in(text, confirm, on, 12);
        self.pad = pad;
        r
    }
    fn answer_in(&mut self, text: &str, confirm: bool, on: bool, round: u8) -> Response {
        let place = self.item(vec2(self.width(text), FONT) + 2. * self.pad, Some(self.pad.y));
        let sense = if on { Sense::click() } else { Sense::hover() };
        let r = self.ui.interact(place, self.ui.id().with((text, "answer")), sense);
        let look = Look::of(self.ui);
        let share = if on { 1. } else { 0.5 };
        let state = if r.is_pointer_button_down_on() { 2 } else { usize::from(on && r.hovered()) };
        let (fills, line) = if confirm {
            ([(0x009688, 0x00675B), (0x26A69A, 0x008172), (0x009688, 0x00675B)], TEAL)
        } else {
            let faint = Color32::from_white_alpha(163);
            let line = if look.dark { faint } else { look.pick(0x262E30, 0) };
            ([(0xFFFFFF, 0), (0xEEEEEE, 0x49494E), (0xCECECE, 0x818183)], line)
        };
        let fill = if look.dark && !confirm && state == 0 {
            Color32::TRANSPARENT
        } else {
            look.pick(fills[state].0, fills[state].1)
        };
        let edge = Stroke::new(1., line.gamma_multiply(share));
        self.ui.painter().rect(place, round, fill.gamma_multiply(share), edge, StrokeKind::Inside);
        let ink = match (confirm, look.dark) {
            (false, _) => line,
            (true, false) => Color32::WHITE,
            (true, true) => Color32::from_white_alpha(224),
        };
        self.paint(place.shrink2(self.pad), text, ink.gamma_multiply(share));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, text));
        r
    }
    /// `ImGui::ItemSize`: puts an item at the cursor and goes on to the next row.
    fn item(&mut self, size: Vec2, base: Option<f32>) -> Rect {
        let rect = Rect::from_min_size(self.at, size);
        let lower = base.map_or(0., |base| (self.row[1] - base).max(0.));
        let height = self.row[0].max(size.y + lower);
        self.before = pos2(self.at.x + size.x, self.at.y);
        self.at = pos2(self.window.x + MARGIN.x + self.indent, (self.at.y + height + self.space.y).floor());
        self.far = self.far.max(pos2(self.before.x, self.at.y - self.space.y));
        self.last = [height, self.row[1].max(base.unwrap_or_default())];
        self.row = [0.; 2];
        rect
    }
    /// `ImGui::SameLine`: back to the row before, at an offset from the window or behind the last item.
    pub fn same_line(&mut self, offset: f32) {
        let x = if offset == 0. { self.before.x + self.space.x } else { self.window.x + offset };
        self.at = pos2(x, self.before.y);
        self.row = self.last;
    }
    /// `ImGui::SameLine` with a gap of its own
    pub fn same_line_after(&mut self, gap: f32) {
        self.at = pos2(self.before.x + gap, self.before.y);
        self.row = self.last;
    }
    /// `ImGui::AlignTextToFramePadding`
    pub fn align(&mut self) {
        self.row = [self.row[0].max(self.frame()), self.row[1].max(self.pad.y)];
    }
    pub fn dummy(&mut self, size: Vec2) -> Rect {
        self.item(size, None)
    }
    pub fn width(&self, text: &str) -> f32 {
        width(self.ui, text)
    }
    /// `ImGuiWrapper::disabled_begin` and `disabled_end` around what `add` draws.
    pub fn disabled<R>(&mut self, off: bool, add: impl FnOnce(&mut Im<'_>) -> R) -> R {
        // The items are named after their place in the panel, whether they are off or not.
        let place = self.at - self.window;
        let id = self.ui.id().with((place.x as i32, place.y as i32));
        let mut ui = self.ui.new_child(UiBuilder::new().id(id));
        ui.visuals_mut().disabled_alpha = 0.5;
        if off {
            ui.disable();
        }
        let mut im = Im { ui: &mut ui, rules: std::mem::take(&mut self.rules), ..*self };
        let out = add(&mut im);
        let Im { at, before, row, last, far, rules, .. } = im;
        (self.at, self.before, self.row, self.last, self.far, self.rules) = (at, before, row, last, far, rules);
        out
    }
    /// The widest of some texts.
    pub fn widest<'t>(&self, texts: impl IntoIterator<Item = &'t str>) -> f32 {
        texts.into_iter().map(|t| self.width(t)).fold(0., f32::max)
    }
    /// What is left of the row, by the width of the last frame.
    pub fn available(&self) -> f32 {
        (self.right - self.at.x).max(0.)
    }
    pub fn text(&mut self, text: &str) -> Response {
        let ink = self.ink;
        self.coloured(text, ink)
    }
    /// Lines of text. An empty one still takes its place.
    pub fn coloured(&mut self, text: &str, colour: Color32) -> Response {
        let size = vec2(self.widest(text.split('\n')), FONT * text.split('\n').count() as f32);
        let base = self.row[1];
        let place = self.item(size, Some(0.)).translate(vec2(0., base));
        let place = Rect::from_min_size(place.min, size);
        for (i, line) in text.split('\n').enumerate() {
            let row = Rect::from_min_size(place.min + vec2(0., FONT * i as f32), vec2(size.x, FONT));
            self.paint(row, line, colour);
        }
        self.ui.interact(place, self.ui.id().with((text, "text")), Sense::hover())
    }
    fn paint(&self, place: Rect, text: &str, colour: Color32) {
        let font = FontId::proportional(TEXT);
        self.ui.painter().text(place.left_center() + vec2(0., LOWER), Align2::LEFT_CENTER, text, font, colour);
    }
    /// `ImGuiWrapper::text_wrapped`
    pub fn wrapped(&mut self, text: &str, wide: f32, colour: Color32) {
        let galley = self.ui.fonts_mut(|f| f.layout(text.into(), FontId::proportional(TEXT), colour, wide.max(1.)));
        let rows = galley.rows.len() as f32;
        let place = self.item(vec2(galley.size().x.round(), FONT * rows), Some(0.));
        self.ui.painter().galley(place.min, galley, colour);
    }
    /// A line of bold text in the colour of a link, with a line under it.
    pub fn link(&mut self, text: &str) -> Response {
        let teal = TEAL;
        let font = FontId::new(TEXT, FontFamily::Name("bold".into()));
        let known = self.ui.fonts_mut(|f| f.definitions().families.contains_key(&font.family));
        let font = if known { font } else { FontId::proportional(TEXT) };
        let galley = self.ui.painter().layout_no_wrap(text.into(), font, teal);
        let place = self.item(vec2(galley.size().x.round(), FONT), Some(0.));
        self.ui.painter().galley(place.left_top(), galley, teal);
        self.ui.painter().hline(place.x_range(), place.bottom() - 2., Stroke::new(1., teal));
        let r = self.ui.interact(place, self.ui.id().with(text), Sense::click());
        r.on_hover_cursor(CursorIcon::PointingHand)
    }
    pub fn separator(&mut self) {
        self.rules.push(self.at.y);
        self.item(Vec2::ZERO, None);
    }
    /// A warning over a row of a height that offers to put it right. True once that is clicked.
    pub fn repair(&mut self, warning: &str, high: f32, offer: &str) -> bool {
        self.wrapped(warning, self.available(), WARNING);
        self.dummy(vec2(FONT * 1.8, high));
        self.same_line(0.);
        self.link(offer).clicked()
    }
    /// `ImGui::TreeNodeEx` with `SpanAvailWidth` and `FramePadding`. Tells whether it is open.
    pub fn tree(&mut self, text: &str) -> bool {
        let row = self.item(vec2(FONT + self.width(text) + 2. * self.pad.x, self.frame()), Some(self.pad.y));
        let place = row.with_max_x(self.right.max(row.right()));
        let id = self.ui.id().with((text, "tree"));
        let r = self.ui.interact(place, id, Sense::click());
        let mut open: bool = self.ui.data(|d| d.get_temp(id)).unwrap_or_default();
        if r.clicked() {
            open = !open;
            self.ui.data_mut(|d| d.insert_temp(id, open));
        }
        if r.hovered() {
            // `ImGuiCol_HeaderHovered` of ImGui's dark colours, which no style replaces
            let blue = Color32::from_rgba_unmultiplied(66, 150, 250, 204);
            self.ui.painter().rect_filled(place, 2., blue);
        }
        // `RenderArrow` at 0.7 of its size
        let tip = 0.28 * FONT * vec2(0.75, 0.866);
        let middle = row.min + self.pad + vec2(FONT * 0.5, FONT * 0.5);
        let arrow = if open {
            [vec2(0., tip.x), vec2(-tip.y, -tip.x), vec2(tip.y, -tip.x)]
        } else {
            [vec2(tip.x, 0.), vec2(-tip.x, tip.y), vec2(-tip.x, -tip.y)]
        };
        let ink = self.ink;
        self.ui.painter().add(Shape::convex_polygon(arrow.map(|v| middle + v).into(), ink, Stroke::NONE));
        self.paint(Rect::from_min_size(row.min + vec2(FONT + 2. * self.pad.x, self.pad.y), vec2(0., FONT)), text, ink);
        r.widget_info(|| WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, text));
        open
    }
    /// `GLGizmoMmuSegmentation::draw_color_button`: the number of a filament on its colour, and at the corner the
    /// colour that takes its place.
    pub fn swatch(&mut self, id: &str, number: u8, colour: Color32, other: Color32, active: bool) -> Response {
        let place = self.item(Vec2::splat(27.), Some(0.));
        let r = self.ui.interact(place, self.ui.id().with((id, number)), Sense::click());
        let line = if active { TEAL } else { Look::of(self.ui).pick(0xD9D9D9, 0x595959) };
        let painter = self.ui.painter();
        painter.rect_filled(place.shrink(4.), 1., colour);
        let (inset, round, wide) = if active { (0., 5., 2.) } else { (3., 3., 1.) };
        painter.rect_stroke(place.shrink(inset), round, Stroke::new(wide, line), StrokeKind::Inside);
        let light = 0.299 * f32::from(colour.r()) + 0.587 * f32::from(colour.g()) + 0.114 * f32::from(colour.b());
        let ink = if light < 0.51 * 255. { Color32::WHITE } else { Color32::BLACK };
        painter.text(place.center(), Align2::CENTER_CENTER, number, FontId::proportional(TEXT), ink);
        if colour != other {
            let corner = place.right_top() + vec2(-3., 3.);
            painter.circle_filled(corner, 6., line);
            painter.circle_filled(corner, 5., other);
        }
        r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, number.to_string()));
        r
    }
    /// A popup that a click on `r` opens below its middle.
    pub fn popup(&self, r: &Response, add: impl FnOnce(&mut Im<'_>)) {
        let frame = Frame::new().fill(Look::of(self.ui).panel).corner_radius(8).stroke(Stroke::new(2., TEAL));
        let frame = frame.inner_margin(Margin::symmetric(MARGIN.x as i8 - 2, MARGIN.y as i8 - 2));
        let below = Popup::menu(r).align(RectAlign::BOTTOM).gap(8.).frame(frame);
        below.show(|ui| {
            style(ui);
            lay(ui, "popup", |im| {
                add(im);
                // ImGui still keeps the spacing below the last row when a popup comes up.
                im.far.y += SPACE.y;
            });
        });
    }
    pub fn icon_button(
        &mut self,
        id: impl std::hash::Hash,
        icon: Option<Image<'static>>,
        tip: &str,
        size: Vec2,
    ) -> Response {
        let place = self.item(size, None);
        let r = self.ui.interact(place, self.ui.id().with(id), Sense::click());
        if !tip.is_empty() && r.hovered() {
            let gray = if r.is_pointer_button_down_on() { 64 } else { 102 };
            self.ui.painter().rect_filled(place, self.round(), Color32::from_gray(gray));
        }
        if let Some(icon) = icon {
            icon.paint_at(self.ui, Rect::from_center_size(place.center(), Vec2::splat(FONT)));
        }
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
        let margin = if self.bare { Vec2::splat(1.) } else { MARGIN };
        tip_in(&r, r.ctx.content_rect(), tip, margin);
        r
    }
    pub fn tab(&mut self, id: impl std::hash::Hash, text: &str, wide: f32, selected: bool, round: u8) -> Response {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let r = self.ui.interact(place, self.ui.id().with(id), Sense::click());
        let look = Look::of(self.ui);
        let hot = selected || r.hovered();
        let fill = if hot { TEAL } else { look.pick(0xFFFFFF, 0x3E3E45) };
        self.ui.painter().rect(place, round, fill, Stroke::new(1., border()), StrokeKind::Inside);
        let text_rect = Rect::from_center_size(place.center(), vec2(self.width(text), FONT));
        self.paint(text_rect, text, if hot { Color32::WHITE } else { self.ink });
        r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, text));
        r
    }
    /// `ImGui::BBLRadioButton`, without a text
    pub fn dot(&mut self, id: &str, selected: bool) -> Response {
        let place = self.item(Vec2::splat(self.frame()), Some(self.pad.y));
        let r = self.ui.interact(place, self.ui.id().with(id), Sense::click());
        let center = place.center() - vec2(2., 0.);
        let look = Look::of(self.ui);
        let fill = if selected {
            TEAL
        } else if r.hovered() {
            look.hover
        } else {
            Color32::TRANSPARENT
        };
        let radius = (self.frame() - 2.5) / 2.;
        self.ui.painter().circle(center, radius, fill, Stroke::new(1., border()));
        if selected {
            self.ui.painter().circle_filled(center, radius - (self.frame() / 3.5).floor(), Color32::WHITE);
        }
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, id));
        r
    }
    pub fn input(&mut self, id: &str, value: f64, wide: f32, enabled: bool) -> Option<f64> {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let id = self.ui.id().with((id, "number"));
        self.ui.add_enabled_ui(enabled, |ui| number(ui, place, id, value).1).inner.filter(|_| enabled)
    }
    pub fn percent(&mut self, id: &str, value: f32, wide: f32, enabled: bool) -> Option<f32> {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let id = self.ui.id().with((id, "number"));
        let format = Format { decimals: 2, unit: "%", centred: true };
        self.ui
            .add_enabled_ui(enabled, |ui| number_in(ui, place, id, f64::from(value), format).1)
            .inner
            .filter(|_| enabled)
            .map(|v| v as f32)
    }
    /// The bar with the name of a window, `RenderWindowTitleBarContents`
    pub fn title(&mut self, text: &str) -> Response {
        let wide = self.width(text);
        let right = self.right.max(self.at.x + wide) + MARGIN.x;
        let header = Rect::from_min_max(self.window, pos2(right, self.window.y + self.frame()));
        self.at.y = header.bottom() + MARGIN.y;
        // `WindowTitleAlign` of 0.05
        let start = header.left() + self.pad.x + 0.05 * (header.width() - 2. * self.pad.x - wide);
        let place = Rect::from_min_max(pos2(start, header.top()), header.max);
        let look = Look::of(self.ui);
        self.ui.painter().rect_filled(header, CornerRadius { nw: 3, ne: 3, ..CornerRadius::ZERO }, look.header);
        self.ui.painter().hline(header.x_range(), header.bottom() - 0.5, Stroke::new(1., border()));
        self.paint(place, text, self.ink);
        self.ui.interact(header, self.ui.id().with("title"), Sense::drag())
    }
    pub fn label(&mut self, text: &str, enabled: bool) {
        let color = self.ink.gamma_multiply(if enabled { 1. } else { 0.5 });
        self.coloured(text, color);
    }
    pub fn progress(&mut self, value: f32, wide: f32) {
        let high = FONT / 2.5;
        let place = self.item(vec2(wide, high), Some(0.)).translate(vec2(0., high));
        let painter = self.ui.painter();
        painter.rect_stroke(place, 12., Stroke::new(1., border()), StrokeKind::Inside);
        let inner = place.shrink(1.);
        painter.rect_filled(inner.with_max_x(inner.left() + inner.width() * value), 12., TEAL);
    }
    pub fn operate(&mut self, text: &str, on: bool) -> Response {
        if on {
            return self.button(text, true);
        }
        let size = vec2(self.width(text), FONT);
        let place = self.item(size + 2. * self.pad, Some(self.pad.y));
        let look = Look::of(self.ui);
        self.ui.painter().rect(place, 2., look.pick(0xE6E6E6, 0x272727), Stroke::new(1., border()), StrokeKind::Inside);
        self.paint(Rect::from_center_size(place.center(), size), text, look.pick(0xA3A3A3, 0x6C6C6C));
        self.ui.interact(place, self.ui.id().with((text, "button")), Sense::hover())
    }
    pub fn button(&mut self, text: &str, on: bool) -> Response {
        let place = self.item(vec2(self.width(text), FONT) + 2. * self.pad, Some(self.pad.y));
        self.button_in(place, text, on, false)
    }
    /// A button in the teal of `GLGizmoUtils::push_orca_button_style`.
    pub fn primary(&mut self, text: &str, on: bool) -> Response {
        let place = self.item(vec2(self.width(text), FONT) + 2. * self.pad, Some(self.pad.y));
        self.button_in(place, text, on, true)
    }
    fn button_in(&mut self, place: Rect, text: &str, on: bool, teal: bool) -> Response {
        let look = Look::of(self.ui);
        let sense = if on { Sense::click() } else { Sense::hover() };
        // Buttons can have the same text.
        let at = place.min - self.window;
        let r = self.ui.interact(place, self.ui.id().with((text, at.x as i32, at.y as i32)), sense);
        let (over, down) = (on && r.hovered(), r.is_pointer_button_down_on());
        let (fill, ink) = if teal {
            let fill = match (down, over) {
                (true, _) => 0x00776C,
                (_, true) => 0x00B5A4,
                _ => 0x009688,
            };
            (look.pick(fill, fill), Color32::WHITE)
        } else {
            let fill = match (down, over) {
                (true, _) => look.pick(0xACACAC, 0x49494E),
                (_, true) => look.pick(0xEEEEEE, 0x49494E),
                _ => look.pick(0xFFFFFF, 0x3E3E45),
            };
            (fill, self.ink)
        };
        // `disabled_begin` halves what is drawn.
        let share = if on { 1. } else { 0.5 };
        let painter = self.ui.painter();
        painter.rect_filled(place, 2., fill.gamma_multiply(share));
        if !teal {
            let line = Stroke::new(1., border().gamma_multiply(share));
            painter.rect_stroke(place, 2., line, StrokeKind::Inside);
        }
        let width = self.width(text);
        let inner = Rect::from_center_size(place.center(), vec2(width, FONT));
        self.paint(inner, text, ink.gamma_multiply(share));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, text));
        r
    }
    /// `ImGuiWrapper::glyph_button`, for the tools that a panel offers.
    pub fn choice(&mut self, icon: Option<Image<'static>>, name: &str, active: bool) -> Response {
        let place = self.item(Vec2::splat(self.frame()), None);
        let r = self.ui.interact(place, self.ui.id().with((name, "choice")), Sense::click());
        let teal = |share| TEAL.gamma_multiply(share);
        let painter = self.ui.painter();
        if active {
            painter.rect(place, 3., teal(0.25), Stroke::new(1., TEAL), StrokeKind::Inside);
        } else if r.hovered() {
            painter.rect_filled(place, 3., Color32::from_gray(153).gamma_multiply(0.2));
        }
        if let Some(icon) = icon {
            icon.paint_at(self.ui, Rect::from_center_size(place.center(), Vec2::splat(FONT)));
        }
        r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, name));
        r
    }
    /// `ImGuiWrapper::bbl_checkbox`
    pub fn check(&mut self, text: &str, on: &mut bool) -> Response {
        let square = self.frame() * 0.78;
        let place = self.item(vec2(square + 4. + self.width(text), self.frame()), Some(self.pad.y));
        tick_in(self.ui, place, square, on, text)
    }
    /// `ImGui::RadioButton` in `push_radio_style`
    pub fn radio(&mut self, text: &str, active: bool) -> Response {
        let round = FONT + 3.;
        let place = self.item(vec2(round + 4. + self.width(text), round), Some(1.5));
        let r = self.ui.interact(place, self.ui.id().with((text, "radio")), Sense::click());
        let look = Look::of(self.ui);
        let fill = if r.hovered() { look.pick(0xEEEEEE, 0x54545A) } else { look.panel };
        let middle = (place.min + Vec2::splat(0.5 * round)).round();
        let painter = self.ui.painter();
        painter.circle(middle, 9.5, fill, Stroke::new(1., look.pick(0x7C8282, 0x949494)));
        if active {
            painter.circle_filled(middle, 7., TEAL);
        }
        let label = place.min + vec2(round + 4., 1.5);
        self.paint(Rect::from_min_size(label, vec2(0., FONT)), text, self.ink);
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, active, text));
        r
    }
    /// `render_reset_button` of the tools: an icon that puts a value back.
    pub fn reset(&mut self, id: &str, icon: Option<Image<'static>>, on: bool) -> Response {
        self.disabled(!on, |im| {
            let place = im.item(vec2(ICON + 3.6 + 2. * im.pad.x, im.frame()), Some(im.pad.y));
            if let Some(icon) = icon {
                let icon = icon.tint(im.ink);
                icon.paint_at(im.ui, Rect::from_min_size(place.min + im.pad, Vec2::splat(ICON)));
            }
            let r = im.ui.interact(place, im.ui.id().with((id, "reset")), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, id));
            r
        })
    }
    /// `ImGui::InputDouble` without steps. Gives the number once it is typed.
    pub fn field(&mut self, id: &str, value: f64, wide: f32) -> Option<f64> {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        number(self.ui, place, self.ui.id().with((id, "field")), value).1
    }
    /// The same with a format, and with what the pointer does.
    pub fn field_in(&mut self, id: &str, value: f64, wide: f32, format: Format<'_>) -> (Response, Option<f64>) {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        number_in(self.ui, place, self.ui.id().with((id, "field")), value, format)
    }
    /// `ImGui::BeginCombo` with `NoPreview`: an arrow that opens a list of `add`.
    pub fn arrow_list<R>(&mut self, id: &str, add: impl FnOnce(&mut Ui) -> Option<R>) -> Option<R> {
        let place = self.item(Vec2::splat(self.frame()), Some(self.pad.y));
        let r = self.ui.interact(place, self.ui.id().with(id), Sense::click());
        closed(self.ui, place, &r, "", (0., true));
        let frame = Frame::new().fill(Look::of(self.ui).panel).stroke(Stroke::new(1., border()));
        let frame = frame.inner_margin(Margin::symmetric(MARGIN.x as i8, MARGIN.y as i8));
        let shown = Popup::menu(&r).gap(0.).frame(frame).show(|ui| {
            ui.spacing_mut().item_spacing = SPACE;
            add(ui)
        });
        shown.and_then(|s| s.inner)
    }
    /// A field that has the cursor, with all of it selected at first
    pub fn entry(&mut self, id: &str, text: &mut String, wide: f32) -> Response {
        let frame = self.ui.ctx().cumulative_pass_nr();
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        self.ui.painter().rect_stroke(place, self.round(), Stroke::new(1., border()), StrokeKind::Inside);
        let id = self.ui.id().with((id, "entry"));
        let edit = TextEdit::singleline(text)
            .id(id)
            .frame(false)
            .margin(Margin { top: 1, bottom: -1, ..Margin::ZERO })
            .font(FontId::proportional(TEXT));
        let r = self.ui.put(place.shrink2(self.pad), edit.text_color(self.ink));
        if self.ui.data(|d| d.get_temp::<u64>(id)).is_none_or(|last| last + 2 < frame) {
            r.request_focus();
            let all = text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(text.chars().count()));
            let mut state = text_edit::TextEditState::load(self.ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(all));
            state.store(self.ui.ctx(), id);
        }
        self.ui.data_mut(|d| d.insert_temp(id, frame));
        r
    }
    /// `GUI::draw` and `GUI::clickable` of `IconManager`: an icon in the middle of its row. What comes below an icon at
    /// the end of a row is as much lower as the icon is.
    pub fn symbol(&mut self, id: impl std::hash::Hash, icon: Option<Image<'static>>, size: f32, on: bool) -> Response {
        let top = self.at.y;
        self.at.y += ((self.frame() - size) / 2.).floor();
        let place = self.item(Vec2::splat(size), None);
        self.before.y = top;
        if let Some(icon) = icon {
            icon.paint_at(self.ui, place);
        }
        let at = (place.min - self.window).round();
        let id = self.ui.id().with((id, at.x as i32, at.y as i32));
        self.ui.interact(place, id, if on { Sense::click() } else { Sense::hover() })
    }
    /// `ImGui::InputInt` with steps of 1, or 5 with Ctrl.
    pub fn steps(&mut self, id: &str, value: i32, wide: f32) -> Option<i32> {
        let whole = Format { decimals: 0, unit: "", centred: false };
        let next = self.stepped(id, f64::from(value), wide, whole, [1., 5.])?;
        Some(next as i32).filter(|n| *n != value)
    }
    /// `ImGui::InputDouble` with a step, and another one with Ctrl. The unit is written behind the number.
    pub fn stepped(&mut self, id: &str, value: f64, wide: f32, whole: Format<'_>, by: [f64; 2]) -> Option<f64> {
        let row = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let place = row.with_max_x(row.right() - 2. * (self.frame() + 4.));
        let id = self.ui.id().with((id, "steps"));
        let mut next = number_in(self.ui, place, id, value, whole).1;
        for (sign, way, x) in [("-", -1., place.right() + 4.), ("+", 1., row.right() - self.frame())] {
            let r =
                self.button_in(Rect::from_min_size(pos2(x, row.top()), Vec2::splat(self.frame())), sign, true, false);
            // `ImGuiButtonFlags_Repeat`: at once, and after a while again and again.
            let (held, now, ctrl) =
                (r.is_pointer_button_down_on(), self.ui.input(|i| i.time), self.ui.input(|i| i.modifiers.command));
            let due: Option<f64> = self.ui.data_mut(|d| d.remove_temp(r.id));
            if held {
                if due.is_none_or(|due| now >= due) {
                    next = Some(value + way * by[usize::from(ctrl)]);
                }
                let wait = if due.is_none() { 0.275 } else { 0.05 };
                let due = due.filter(|due| now < *due).unwrap_or(now + wait);
                self.ui.data_mut(|d| d.insert_temp(r.id, due));
                self.ui.ctx().request_repaint();
            }
        }
        next.filter(|n| *n != value)
    }
    /// `ImGuiWrapper::slider_float` that does not clamp: the value in the middle of a box, and a button to type it.
    /// It has `stopped` when a number was typed.
    pub fn grab(
        &mut self,
        id: &str,
        value: &mut f32,
        range: std::ops::RangeInclusive<f32>,
        wide: f32,
        (format, shown): (Format<'_>, Option<&str>),
        (icon, edit): (Option<Image<'static>>, &str),
    ) -> Slide {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let id = self.ui.id().with((id, "grab"));
        let field = id.with("field");
        let (before, decimals) = (*value, format.decimals);
        let text = shown.map_or_else(|| format!("{before:.decimals$}{}", format.unit), str::to_owned);
        let on = self.ui.is_enabled();
        let typed: bool = self.ui.data(|d| d.get_temp(field.with("open"))).unwrap_or_default();
        let (r, held, stopped) = if typed && on {
            let (r, next) = number_in(self.ui, place, field, f64::from(before), format);
            if r.lost_focus() {
                self.ui.data_mut(|d| d.insert_temp(field.with("open"), false));
            }
            if let Some(next) = next {
                *value = next as f32;
            }
            (r, false, next.is_some())
        } else {
            let r = self.ui.interact(place, id, Sense::click_and_drag());
            let (low, high) = (*range.start(), *range.end());
            // The handle is 10 wide and stays 2 from the edges.
            let track = Rangef::new(place.left() + 7., place.right() - 7.);
            // The pointer can still move in the frame that lets it go.
            let held = r.is_pointer_button_down_on() || r.drag_stopped() || r.clicked();
            if let (true, Some(at)) = (held, self.ui.input(|i| i.pointer.latest_pos())) {
                let now = low + ((at.x - track.min) / track.span()).clamp(0., 1.) * (high - low);
                let parts = 10f32.powi(decimals as i32);
                *value = (now * parts).round() / parts;
            }
            let look = Look::of(self.ui);
            let fill = if held || r.hovered() { look.pick(0xEEEEEE, 0x54545A) } else { look.panel };
            let painter = self.ui.painter();
            painter.rect(place, self.round(), fill, Stroke::new(1., border()), StrokeKind::Inside);
            let share = ((*value - low) / (high - low).max(f32::EPSILON)).clamp(0., 1.);
            let middle = pos2(track.min + share * track.span(), place.center().y);
            let handle = Rect::from_center_size(middle, vec2(10., place.height() - 4.));
            painter.rect_filled(handle, 0., TEAL.gamma_multiply(if held { 0.75 } else { 0.5 }));
            let inner = Rect::from_center_size(place.center(), vec2(self.width(&text), FONT));
            self.paint(inner, &text, self.ink);
            r.widget_info(|| WidgetInfo::slider(on, f64::from(*value), &text));
            (r, held, false)
        };
        self.same_line_after(1.);
        let button = self.item(vec2(ICON + 3.6 + 2. * self.pad.x, self.frame()), Some(self.pad.y));
        if let Some(icon) = icon {
            let icon = icon.tint(self.ink);
            icon.paint_at(self.ui, Rect::from_min_size(button.min + self.pad, Vec2::splat(ICON)));
        }
        let e = self.ui.interact(button, id.with("edit"), Sense::click());
        e.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, edit));
        if e.clicked() || r.clicked() && self.ui.input(|i| i.modifiers.command) {
            self.ui.data_mut(|d| d.insert_temp(field.with("open"), true));
            self.ui.memory_mut(|m| m.request_focus(field));
        }
        tip_in(&e, e.ctx.content_rect(), edit, MARGIN);
        let changed = *value != before;
        Slide { r, changed: changed && (held || stopped), stopped }
    }
    /// `ImGuiWrapper::bbl_slider_float_style`, which keeps the value within its range.
    pub fn slider(&mut self, id: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>, wide: f32) -> Slide {
        self.slider_enabled(id, value, range, wide, true)
    }
    pub fn slider_enabled(
        &mut self,
        id: &str,
        value: &mut f32,
        range: std::ops::RangeInclusive<f32>,
        wide: f32,
        enabled: bool,
    ) -> Slide {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let id = self.ui.id().with((id, "slider"));
        let r = self.ui.interact(place, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
        let (low, high) = (*range.start(), *range.end());
        // The handle is 10 wide and stays 2 from the ends.
        let track = Rangef::new(place.left() + 7., place.right() - 7.);
        let before = *value;
        let held = r.is_pointer_button_down_on();
        if let (true, Some(at)) = (held, r.interact_pointer_pos()) {
            *value = low + ((at.x - track.min) / track.span()).clamp(0., 1.) * (high - low);
        }
        // `ImClamp`, which also takes ends that are the wrong way round
        *value = if *value < low { low } else { value.min(high) };
        let share = ((*value - low) / (high - low).max(f32::EPSILON)).clamp(0., 1.);
        let x = track.min + share * track.span();
        let y = place.center().y;
        let painter = self.ui.painter();
        let foot = vec![pos2(x, y + 2.), pos2(x + 5., place.bottom()), pos2(x - 5., place.bottom())];
        let teal = TEAL.gamma_multiply(if enabled { 1. } else { 0.5 });
        painter.add(Shape::convex_polygon(foot, teal, Stroke::NONE));
        let line = |to| Rect::from_min_max(pos2(place.left(), y - 2.), pos2(to, y));
        let gray = Color32::from_gray(207).gamma_multiply(if enabled { 1. } else { 0.5 });
        painter.rect_filled(line(place.right()), 0., gray);
        painter.rect_filled(line(x), 0., teal);
        let was: bool = self.ui.data(|d| d.get_temp(id)).unwrap_or_default();
        self.ui.data_mut(|d| d.insert_temp(id, held));
        r.widget_info(|| WidgetInfo::slider(enabled, f64::from(*value), ""));
        Slide { r, changed: *value != before, stopped: was && !held }
    }
    /// `ImGui::BBLSliderScalarIn`, with its step markers and caption to the right.
    pub fn levels(&mut self, id: &str, value: &mut usize, labels: &[String; 5], wide: f32, enabled: bool) -> bool {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let r = self.ui.interact(
            place,
            self.ui.id().with(id),
            if enabled { Sense::click_and_drag() } else { Sense::hover() },
        );
        let old = *value;
        // `SliderBehavior` shares the width among the five values.
        let step = (wide - 4.) / 5.;
        if let Some(pos) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.clicked()) {
            *value = ((pos.x - place.left() - 2.) / step - 0.5).round().clamp(0., 4.) as usize;
        }
        let markers = std::array::from_fn::<_, 5, _>(|i| {
            pos2(place.left() + if i == 0 { 2. } else { wide * i as f32 / 5. }, place.center().y)
        });
        let share = if enabled { 1. } else { 0.5 };
        let gray = Color32::from_gray(207).gamma_multiply(share);
        let teal = TEAL.gamma_multiply(share);
        let painter = self.ui.painter();
        let radius = (self.frame() - 10.) / 2.;
        let pad = (self.frame() / 5.5).floor();
        painter.line_segment([markers[0], markers[4]], Stroke::new(1., gray));
        for p in markers {
            painter.circle_filled(p, radius - pad, gray);
        }
        let p = pos2(place.left() + 2. + step * *value as f32, place.center().y);
        painter.circle_filled(p, radius, teal);
        painter.circle_filled(p, radius - pad - 1., Color32::WHITE.gamma_multiply(share));
        let text = &labels[*value];
        let start = place.left() + 0.9 * wide + 4.;
        let text = Rect::from_min_size(pos2(start, place.center().y - FONT / 2.), vec2(self.width(text), FONT));
        self.far.x = self.far.x.max(text.right());
        self.paint(text, &labels[*value], teal);
        r.widget_info(|| WidgetInfo::slider(enabled, *value as f64, &labels[*value]));
        *value != old
    }
    /// `ImGui::BBLDragFloat`: a click opens the number for typing. What is not a number is left empty.
    pub fn drag(&mut self, id: &str, value: &mut f32, wide: f32, decimals: usize, unit: &str) -> bool {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        let id = self.ui.id().with((id, "number"));
        let (_, next) = number_in(self.ui, place, id, f64::from(*value), Format { decimals, unit, centred: true });
        if let Some(v) = next {
            *value = v as f32;
        }
        next.is_some()
    }
    /// `GLGizmoBase::render_combo`: a list in `push_combo_style`, narrower than asked for.
    pub fn combo(&mut self, id: &str, wide: f32, rows: &[String], now: usize) -> Option<usize> {
        let place = self.item(vec2(wide - 2. * self.frame(), self.frame()), Some(self.pad.y));
        combo(self.ui, place, id, rows, now).1
    }
    /// The box of `ImGui::BBLBeginCombo`, `wide` with the two frames that it leaves out, or that of
    /// `bbl_combo_with_filter`, whose text begins at the arrow. The list is up to the caller.
    pub fn combo_box(&mut self, id: &str, wide: f32, text: &str, filter: bool) -> Response {
        let less = if filter { 0. } else { 2. * self.frame() };
        let place = self.item(vec2(wide - less, self.frame()), Some(self.pad.y));
        let r = self.ui.interact(place, self.ui.id().with(id), Sense::click());
        let start = self.frame() + if filter { 0. } else { self.pad.x };
        closed(self.ui, place, &r, text, (start, false));
        r
    }
    /// `ImGuiWrapper::combo`: a list with the arrow at the right end.
    pub fn plain_combo(&mut self, id: &str, wide: f32, rows: &[String], now: usize) -> Option<usize> {
        let place = self.item(vec2(wide, self.frame()), Some(self.pad.y));
        combo_in(self.ui, place, id, rows, now, true).1
    }
    /// `GLGizmoUtils::render_tooltip_button`
    pub fn help(&mut self, icon: Option<Image<'static>>, rows: &[(String, String)]) {
        let place = self.item(Vec2::splat(21.), None);
        let r = self.ui.interact(place, self.ui.id().with("help"), Sense::hover());
        help_at(self.ui, (place, self.window.x + MARGIN.x), r, icon, rows);
    }
    /// `GLGizmoUtils::begin_right_aligned_buttons`
    pub fn right_aligned<'t>(&mut self, texts: impl IntoIterator<Item = &'t str>) {
        let sizes: Vec<f32> = texts.into_iter().map(|t| self.width(t) + 2. * self.pad.x).collect();
        let total = sizes.iter().sum::<f32>() + self.space.x * sizes.len().saturating_sub(1) as f32;
        self.at.x += (self.available() - total).max(0.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_placed_as_imgui_places_them() {
        let ctx = Context::default();
        let mut got = vec![];
        for _ in 0..3 {
            got.clear();
            let _ = ctx.run(RawInput::default(), |ctx| {
                show(ctx, "test", pos2(10., 30.), ctx.content_rect(), |im| {
                    let start = im.at;
                    im.align();
                    im.text("Name");
                    im.same_line(120.);
                    got.push(im.at - start);
                    im.drag("number", &mut 1., 60., 2, "");
                    got.push(im.at - start);
                    im.separator();
                    got.push(im.at - start);
                    im.help(None, &[]);
                    im.same_line(0.);
                    got.push(im.at - start);
                    im.right_aligned(["Done"]);
                    let left = im.at.x;
                    im.button("Done", true);
                    // The button ends where the widest row does.
                    assert!(im.before.x - start.x <= 160.01 && im.before.x > left, "{:?}", im.before - start);
                    got.push(im.at - start);
                });
            });
        }
        let near = [vec2(100., 0.), vec2(0., 36.), vec2(0., 46.), vec2(31., 46.), vec2(0., 82.)];
        assert_eq!(got, near);
    }
}
