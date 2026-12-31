//! Dialog frames, lists and boxes in the style of `Widgets/`, under the names egui has for them.
use crate::look::{self, Look, TEAL, TEXT};
use eframe::egui::{self, *};

const BAR: f32 = 30.;
/// What is left free around the content of a dialog.
const MARGIN: i8 = 20;

fn title_key() -> Id {
    Id::new("dialog title")
}
/// Names the dialog that is being drawn.
pub fn title(ui: &Ui, text: impl AsRef<str>) {
    ui.data_mut(|d| d.insert_temp(title_key(), text.as_ref().to_owned()));
}

/// A dialog over the window with a title bar that moves it, which leaves the rest as bright as it is.
pub struct Modal {
    inner: egui::Modal,
    id: Id,
    margin: i8,
    fixed: bool,
    /// Without a title bar.
    plain: bool,
}
pub struct Shown<T> {
    pub inner: T,
    pub backdrop_response: Response,
    close: bool,
}
impl<T> Shown<T> {
    /// The cross in the title bar, Escape, or `Ui::close`.
    pub fn should_close(&self) -> bool {
        self.close
    }
}
impl Modal {
    pub fn new(id: Id) -> Self {
        Self {
            inner: egui::Modal::new(id).backdrop_color(Color32::TRANSPARENT),
            id,
            margin: MARGIN,
            fixed: false,
            plain: false,
        }
    }
    pub fn default_area(id: Id) -> Area {
        egui::Modal::default_area(id)
    }
    /// For a question that must be answered: without a cross.
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }
    pub fn margin(mut self, margin: i8) -> Self {
        self.margin = margin;
        self
    }
    /// A panel at a place of its own.
    pub fn area(mut self, area: Area) -> Self {
        self.inner = self.inner.area(area);
        self.plain = true;
        self
    }
    pub fn frame(mut self, frame: Frame) -> Self {
        self.inner = self.inner.frame(frame);
        self.plain = true;
        self
    }
    pub fn show<T>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> T) -> Shown<T> {
        let look = Look::new(ctx.style().visuals.dark_mode);
        if self.plain {
            let r = self.inner.show(ctx, add);
            let close = !r.backdrop_response.clicked() && r.should_close();
            return Shown { close, inner: r.inner, backdrop_response: r.backdrop_response };
        }
        let place = self.id.with("moved");
        let moved = ctx.data(|d| d.get_temp::<Vec2>(place)).unwrap_or_default();
        let area = egui::Modal::default_area(self.id).anchor(Align2::CENTER_CENTER, moved);
        let frame = Frame::new()
            .fill(look.panel)
            .stroke(Stroke::new(1., look.line))
            .inner_margin(Margin { top: self.margin + BAR as i8, ..Margin::same(self.margin) });
        let outer = ctx.data_mut(|d| d.remove_temp::<String>(title_key()));
        let reach = ctx.data(|d| d.get_temp::<f32>(reach_key())).unwrap_or_default();
        ctx.data_mut(|d| d.insert_temp(reach_key(), f32::from(self.margin) - 10.));
        let r = self.inner.area(area).frame(frame).show(ctx, |ui| {
            let inner = add(ui);
            let name = ui.data_mut(|d| d.remove_temp::<String>(title_key()));
            let content = ui.min_rect().expand(f32::from(self.margin));
            let bar = Rect::from_min_max(content.min - vec2(0., BAR), pos2(content.right(), content.top()));
            let (crossed, dragged) = title_bar(ui, bar, name.as_deref().unwrap_or("OrcaSlicer"), self.fixed);
            if dragged != Vec2::ZERO {
                ui.data_mut(|d| d.insert_temp(place, moved + dragged));
            }
            (inner, crossed)
        });
        ctx.data_mut(|d| d.insert_temp(reach_key(), reach));
        if let Some(outer) = outer {
            ctx.data_mut(|d| d.insert_temp(title_key(), outer));
        }
        let close = r.inner.1 || !r.backdrop_response.clicked() && r.should_close();
        if close {
            ctx.data_mut(|d| d.remove::<Vec2>(place));
        }
        Shown { close, inner: r.inner.0, backdrop_response: r.backdrop_response }
    }
}
pub fn title_bar(ui: &Ui, bar: Rect, name: &str, fixed: bool) -> (bool, Vec2) {
    let look = Look::of(ui);
    let id = ui.id().with("title bar");
    let drag = ui.interact(bar, id, Sense::drag());
    drag.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
    ui.painter().rect_filled(bar, 0., look.header);
    let font = FontId::proportional(TEXT);
    let text = ui.painter().layout_no_wrap(name.into(), font, look.text);
    let clip = ui.painter().with_clip_rect(Rect::from_min_max(bar.min, bar.max - vec2(BAR, 0.)));
    clip.galley(pos2(bar.left() + 10., bar.center().y - text.size().y / 2.), text, look.text);
    if fixed {
        return (false, drag.drag_delta());
    }
    let corner = Rect::from_min_max(bar.right_top() - vec2(BAR + 10., 0.), bar.max);
    let cross = ui.interact(corner, id.with("close"), Sense::click());
    cross.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close"));
    let ink = if cross.hovered() {
        ui.painter().rect_filled(corner, 0., look::TOPBAR_CLOSE_HOVER);
        Color32::WHITE
    } else {
        look.text
    };
    for x in [-5., 5.] {
        ui.painter().line_segment([corner.center() + vec2(x, -5.), corner.center() + vec2(-x, 5.)], (1.2, ink));
    }
    (cross.clicked(), drag.drag_delta())
}

fn reach_key() -> Id {
    Id::new("dialog reach")
}
/// For a dialog whose buttons stay as far from its edges as the rest.
pub fn keep_margin(ui: &Ui) {
    ui.data_mut(|d| d.insert_temp(reach_key(), 0_f32));
}
/// The row of `DialogButtons`, which keeps only 10 from the edges of a dialog.
pub fn footer<T>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> T) -> T {
    let reach = ui.data(|d| d.get_temp::<f32>(reach_key())).unwrap_or_default();
    ui.add_space(10.);
    let start = ui.cursor().min;
    let width = if ui.is_sizing_pass() { 0. } else { ui.available_width() };
    let place = Rect::from_min_size(start - vec2(reach, 0.), vec2(width + 2. * reach, 32.));
    let layout = Layout::left_to_right(Align::Center);
    let mut child = ui.new_child(UiBuilder::new().max_rect(place).layout(layout));
    let result = add(&mut child);
    let used = vec2((child.min_rect().width() - 2. * reach).max(0.), child.min_rect().height().max(32.) - reach);
    ui.allocate_rect(Rect::from_min_size(start, used), Sense::hover());
    result
}
/// The buttons that end a dialog, at the right. The first one goes in with [`main`].
pub fn answers<T>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> T) -> T {
    let id = ui.id().with(ui.next_auto_id()).with("answers");
    footer(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        let known = ui.data(|d| d.get_temp::<f32>(id));
        ui.add_space((ui.available_width() - known.unwrap_or_default()).max(0.));
        ui.spacing_mut().item_spacing.x = 10.;
        let start = ui.cursor().left();
        let result = add(ui);
        let width = ui.min_rect().right() - start;
        if known != Some(width) {
            ui.data_mut(|d| d.insert_temp(id, width));
            ui.ctx().request_repaint();
        }
        result
    })
}
/// The button of [`answers`] that Enter presses.
pub fn main(ui: &mut Ui, enabled: bool, text: impl AsRef<str>) -> Response {
    answer(ui, enabled, true, text.as_ref())
}
/// Any other button of [`answers`].
pub fn other(ui: &mut Ui, enabled: bool, text: impl AsRef<str>) -> Response {
    answer(ui, enabled, false, text.as_ref())
}
/// `ButtonStyle::Alert`: like any other until the pointer is on it.
pub fn alert(ui: &mut Ui, text: &str) -> Response {
    let r = answer(ui, true, false, text);
    if r.hovered() {
        let label =
            ui.painter().layout_no_wrap(text.into(), FontId::proportional(TEXT), Color32::from_rgb(0xFF, 0xFF, 0xFD));
        ui.painter().rect_filled(r.rect, 4., Color32::from_rgb(0xE1, 0x47, 0x47));
        ui.painter().galley(r.rect.center() - label.size() / 2., label, Color32::WHITE);
    }
    r
}
/// `ButtonType::Choice`.
pub fn answer(ui: &mut Ui, enabled: bool, first: bool, text: &str) -> Response {
    let label = ui.painter().layout_no_wrap(text.into(), FontId::proportional(TEXT), Color32::PLACEHOLDER);
    let size = vec2((label.size().x + 24.).max(100.), 32.);
    button(ui, enabled, first, text, size)
}
/// `ButtonStyle::Regular` of the size given, as an expanded button has it.
pub fn button(ui: &mut Ui, enabled: bool, first: bool, text: &str, size: Vec2) -> Response {
    let look = Look::of(ui);
    let label = ui.painter().layout_no_wrap(text.into(), FontId::proportional(TEXT), Color32::PLACEHOLDER);
    let enabled = enabled && ui.is_enabled();
    let (rect, r) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let (fill, ink, edge) = look.choice_button(enabled, first, r.hovered(), r.has_focus());
    ui.painter().rect(rect, 4., fill, Stroke::new(1., edge), StrokeKind::Inside);
    ui.painter().galley(rect.center() - label.size() / 2., label, ink);
    r
}

fn beside(ui: &mut Ui, text: WidgetText, draw: impl FnOnce(&Ui, Rect, &Response)) -> Response {
    let gap = if text.is_empty() { 0. } else { 7. };
    let wrap = (ui.available_width() - 18. - gap).max(20.);
    let text = text.into_galley(ui, None, wrap, TextStyle::Body);
    let size = vec2(18. + gap + text.size().x, text.size().y.max(18.));
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let first = text.rows.first().map_or(18., |row| row.height()).max(18.);
    draw(ui, Rect::from_min_size(rect.min, vec2(18., first)), &r);
    let ink = if ui.is_enabled() { Look::of(ui).text } else { Look::of(ui).soft };
    let top = if text.size().y < 18. { (rect.height() - text.size().y) / 2. } else { 0. };
    ui.painter().galley(rect.min + vec2(18. + gap, top), text, ink);
    r
}
/// `CheckBox` and the words behind it.
pub struct Checkbox<'a> {
    on: &'a mut bool,
    text: WidgetText,
    some: bool,
}
impl<'a> Checkbox<'a> {
    pub fn new(on: &'a mut bool, text: impl Into<WidgetText>) -> Self {
        Self { on, text: text.into(), some: false }
    }
    pub fn without_text(on: &'a mut bool) -> Self {
        Self::new(on, "")
    }
    pub fn indeterminate(mut self, some: bool) -> Self {
        self.some = some;
        self
    }
}
impl Widget for Checkbox<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let name = self.text.text().to_owned();
        let state = if self.some { None } else { Some(*self.on) };
        let mut r = beside(ui, self.text, |ui, rect, r| look::draw_check(ui, rect, state, r.hovered()));
        if r.clicked() {
            *self.on = !*self.on;
            r.mark_changed();
        }
        let on = *self.on;
        r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, &name));
        r
    }
}
/// `RadioBox` and the words behind it.
pub struct RadioButton {
    on: bool,
    text: WidgetText,
}
impl RadioButton {
    pub fn new(on: bool, text: impl Into<WidgetText>) -> Self {
        Self { on, text: text.into() }
    }
}
impl Widget for RadioButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let name = self.text.text().to_owned();
        let r = beside(ui, self.text, |ui, rect, r| {
            let (p, c) = (ui.painter(), rect.center() - vec2(0.5, 0.5));
            let line = if r.hovered() { TEAL } else { Color32::from_gray(0x94) };
            p.circle_stroke(c, 7., Stroke::new(1., line));
            if self.on {
                p.circle_filled(c, 5.5, if ui.is_enabled() { TEAL } else { Look::of(ui).track });
            }
        });
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, ui.is_enabled(), self.on, &name));
        r
    }
}
pub fn tick(ui: &mut Ui, on: &mut bool, text: impl Into<WidgetText>) -> Response {
    ui.add(Checkbox::new(on, text))
}
pub fn radio(ui: &mut Ui, on: bool, text: impl Into<WidgetText>) -> Response {
    ui.add(RadioButton::new(on, text))
}
pub fn radio_value<V: PartialEq>(ui: &mut Ui, now: &mut V, value: V, text: impl Into<WidgetText>) -> Response {
    let mut r = radio(ui, *now == value, text);
    if r.clicked() && *now != value {
        *now = value;
        r.mark_changed();
    }
    r
}

/// The space `DropDown` leaves for its tick before the text of a row.
pub const TICK: f32 = 26.;
/// The style of the rows of a `DropDown`.
pub fn rows(ui: &mut Ui) {
    let look = Look::of(ui);
    let s = ui.spacing_mut();
    (s.item_spacing, s.button_padding, s.interact_size.y) = (Vec2::ZERO, vec2(TICK, 5.5), 28.);
    let v = ui.visuals_mut();
    v.selection.bg_fill = look.home_selected();
    v.selection.stroke.color = look.text;
    for (w, edge) in
        [(&mut v.widgets.inactive, look.panel), (&mut v.widgets.hovered, TEAL), (&mut v.widgets.active, TEAL)]
    {
        (w.bg_fill, w.weak_bg_fill, w.expansion) = (look.panel, look.panel, 0.);
        w.corner_radius = CornerRadius::ZERO;
        w.bg_stroke = Stroke::new(1., edge);
    }
}
/// A row of a `DropDown`.
pub fn row(ui: &mut Ui, on: bool, text: impl Into<WidgetText>) -> Response {
    wide_row(ui, on, text, 0.)
}
/// A row with a picture before its text.
pub fn picture_row(ui: &mut Ui, on: bool, text: &str, picture: Option<Image<'_>>) -> Response {
    let r = wide_row(ui, on, text, if picture.is_some() { 29. } else { 0. });
    if let Some(picture) = picture {
        let at = pos2(r.rect.left() + TICK + 12., r.rect.center().y);
        picture.paint_at(ui, Rect::from_center_size(at, Vec2::splat(24.)));
    }
    r
}
/// The button of a setting that has its own dialog.
pub fn set(ui: &mut Ui, enabled: bool, cat: &orca_i18n::Language) -> Response {
    let look = Look::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(120., 26.), if enabled { Sense::click() } else { Sense::hover() });
    let text = format!("{} …", cat.tr("Set"));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &text));
    let (fill, ink, edge) = look.choice_button(enabled, false, r.hovered(), r.has_focus());
    ui.painter().rect(rect, 4., fill, Stroke::new(1., edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), ink);
    r
}
/// A row with room for something before its text.
pub fn wide_row(ui: &mut Ui, on: bool, text: impl Into<WidgetText>, room: f32) -> Response {
    let look = Look::of(ui);
    let text = text.into();
    let name = text.text().to_owned();
    let text = text.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Body);
    let natural = TICK + room + text.size().x + 10.;
    let width = if ui.is_sizing_pass() { natural } else { natural.max(ui.available_width()) };
    let height = (text.size().y.round() + 11.).max(if room > 0. { 34. } else { 0. });
    let (rect, r) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), on, &name));
    let fill = if on { look.home_selected() } else { look.panel };
    let edge = if r.hovered() || r.has_focus() { TEAL } else { fill };
    ui.painter().rect(rect.shrink2(vec2(4., 1.)), 0., fill, Stroke::new(1., edge), StrokeKind::Inside);
    if on {
        let at = pos2(rect.left() + 5., rect.center().y - 8.);
        let points = [vec2(14.5, 6.5), vec2(7.5, 11.5), vec2(4.5, 7.5)].map(|v| at + v * 16. / 18.);
        ui.painter().add(Shape::line(points.to_vec(), Stroke::new(1., Color32::from_gray(0x94))));
    }
    let ink = if ui.is_enabled() { look.home_label() } else { look.soft };
    ui.painter().galley(pos2(rect.left() + TICK + room, rect.center().y - text.size().y / 2.), text, ink);
    r
}
pub fn row_value<V: PartialEq>(ui: &mut Ui, now: &mut V, value: V, text: impl Into<WidgetText>) -> Response {
    let mut r = row(ui, *now == value, text);
    if r.clicked() && *now != value {
        *now = value;
        r.mark_changed();
    }
    r
}
/// The grey words above some rows, with a line behind them (`DD_ITEM_STYLE_SPLIT_ITEM`).
pub fn split(ui: &mut Ui, text: &str) {
    let font = FontId::proportional(TEXT - 4.);
    let text = ui.painter().layout_no_wrap(text.into(), font, Color32::from_gray(172));
    let natural = TICK + text.size().x + 40.;
    let width = if ui.is_sizing_pass() { natural } else { natural.max(ui.available_width()) };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.), Sense::hover());
    let at = pos2(rect.left() + TICK, rect.top() + 5.);
    let y = at.y + text.size().y / 2.;
    let line = at.x + text.size().x + 8.;
    ui.painter().galley(at, text, Color32::from_gray(172));
    ui.painter().hline(line..=(rect.right() - 8.).max(line), y, Stroke::new(1., Color32::from_rgb(166, 169, 170)));
}
/// A `DropDown` below the control that opened it.
pub fn list<R>(response: &Response, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let width = response.rect.width();
    let look = Look::new(response.ctx.style().visuals.dark_mode);
    let frame = Frame::new().fill(look.panel).stroke(Stroke::new(1., look.line));
    Popup::menu(response)
        .gap(6.)
        .frame(frame)
        .show(|ui| {
            rows(ui);
            ui.set_min_width(width - 2.);
            ScrollArea::vertical().max_height(28. * 15.5).show(ui, add).inner
        })
        .map(|r| r.inner)
}
/// `ComboBox`, with the calls of egui's.
pub struct ComboBox {
    salt: Id,
    label: Option<WidgetText>,
    text: String,
    width: Option<f32>,
}
impl ComboBox {
    pub fn from_id_salt(salt: impl std::hash::Hash) -> Self {
        Self { salt: Id::new(salt), label: None, text: String::new(), width: None }
    }
    pub fn from_label(label: impl Into<WidgetText>) -> Self {
        let label = label.into();
        Self { salt: Id::new(label.text()), label: Some(label), text: String::new(), width: None }
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn selected_text(mut self, text: impl Into<WidgetText>) -> Self {
        self.text = text.into().text().to_owned();
        self
    }
    pub fn show_ui<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        let name = self.label.as_ref().map(|l| l.text().to_owned());
        ui.horizontal(|ui| {
            let r = ui
                .push_id(self.salt, |ui| look::choice(ui, vec2(self.width.unwrap_or(120.), 27.), 0, &self.text, None))
                .inner;
            if let Some(name) = name {
                let on = ui.is_enabled();
                r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, on, &name));
            }
            let inner = list(&r, add);
            if let Some(label) = self.label {
                ui.label(label);
            }
            InnerResponse::new(inner, r)
        })
        .inner
    }
    pub fn show_index<T: Into<WidgetText>>(
        mut self,
        ui: &mut Ui,
        now: &mut usize,
        len: usize,
        get: impl Fn(usize) -> T,
    ) -> Response {
        self.text = get(*now).into().text().to_owned();
        let mut changed = false;
        let mut r = self
            .show_ui(ui, |ui| {
                for i in 0..len {
                    changed |= row_value(ui, now, i, get(i)).changed();
                }
            })
            .response;
        if changed {
            r.mark_changed();
        }
        r
    }
}
/// `TextInput`: a line of text in a box that turns teal.
pub fn field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let look = Look::of(ui);
    let edit = TextEdit::singleline(text).frame(false).font(FontId::proportional(TEXT)).margin(vec2(5., 5.));
    let r = ui.add_sized(vec2(width, 27.), edit.vertical_align(Align::Center));
    let line = if r.has_focus() || r.hovered() { TEAL } else { look.line };
    ui.painter().rect_stroke(r.rect, 0., Stroke::new(1., line), StrokeKind::Inside);
    r
}
/// Puts the cursor into a field and selects all of its text.
pub fn select_all(ui: &Ui, field: &Response, text: &str) {
    use egui::text::{CCursor, CCursorRange};
    field.request_focus();
    let mut state = TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), field.id);
}
/// The tooltips of the platform: white on black under GTK.
pub trait Tip: Sized {
    fn tip(self, text: impl Into<WidgetText>) -> Self;
    fn tip_disabled(self, text: impl Into<WidgetText>) -> Self;
}
impl Tip for Response {
    fn tip(self, text: impl Into<WidgetText>) -> Self {
        show_tip(Tooltip::for_enabled(&self), text.into());
        self
    }
    fn tip_disabled(self, text: impl Into<WidgetText>) -> Self {
        show_tip(Tooltip::for_disabled(&self), text.into());
        self
    }
}
fn show_tip(mut tip: Tooltip<'_>, text: WidgetText) {
    if text.is_empty() {
        return;
    }
    let (fill, ink) =
        if cfg!(windows) { (Color32::WHITE, Color32::from_gray(0x57)) } else { (Color32::BLACK, Color32::WHITE) };
    let margin = if cfg!(windows) { Margin::symmetric(6, 3) } else { Margin::symmetric(14, 14) };
    tip.popup =
        tip.popup.frame(Frame::new().fill(fill).stroke(Stroke::new(1., ink.gamma_multiply(0.4))).inner_margin(margin));
    tip.show(|ui| {
        // Otherwise a text that changes cannot grow again.
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.visuals_mut().override_text_color = Some(ink);
        ui.label(text);
    });
}
/// The sizes of `Label::Body_14` and `Head_16` for text without a size of its own.
pub fn text_sizes(ctx: &Context) {
    ctx.all_styles_mut(|style| {
        for (name, size) in [
            (TextStyle::Body, TEXT),
            (TextStyle::Button, TEXT),
            (TextStyle::Small, TEXT * 11. / 14.),
            (TextStyle::Heading, TEXT * 16. / 14.),
        ] {
            style.text_styles.insert(name, FontId::proportional(size));
        }
    });
}
