//! Colours, sizes and small controls of the original window: StateColor.cpp, Widgets/*, Label.cpp.
use crate::App;
use crate::controls::Tip;
use eframe::egui::*;
use orca_config::defs::Mode;

/// The colours of `StateColor.cpp`, light and dark.
#[derive(Clone, Copy)]
pub struct Look {
    pub text: Color32,
    pub soft: Color32,
    pub line: Color32,
    pub panel: Color32,
    pub header: Color32,
    pub pane: Color32,
    /// The caption of a dockable pane and the gap beside it.
    pub strip: Color32,
    /// The line around a dockable pane.
    pub edge: Color32,
    pub canvas: Color32,
    pub hover: Color32,
    pub track: Color32,
    pub dark: bool,
}
/// The text of the sidebar: 11 points.
pub const TEXT: f32 = 44. / 3.;
/// The text on the canvas: an 18 pixel font of ImGui, which counts from the ascent to the descent of the letters.
pub const CANVAS: f32 = 18. / 1.172;
pub const TEAL: Color32 = Color32::from_rgb(0, 150, 136);
pub const TITLE: Color32 = Color32::from_rgb(38, 46, 48);
const GREY: Color32 = Color32::from_rgb(107, 107, 107);
pub const TOPBAR_HOVER: Color32 = GREY;
pub const TOPBAR_DISABLED: Color32 = Color32::from_gray(129);
pub const TOPBAR_DIVIDER: Color32 = Color32::from_gray(200);
pub const TOPBAR_CLOSE_HOVER: Color32 = Color32::RED;
impl Look {
    pub fn new(dark: bool) -> Self {
        let pick = |light, dark_colour| choose(dark, light, dark_colour);
        Self {
            text: pick(0x262E30, 0xEFEFF0),
            soft: pick(0x6B6B6B, 0x818183),
            line: pick(0xDBDBDB, 0x4A4A51),
            panel: pick(0xFFFFFF, 0x2D2D31),
            header: pick(0xF5F5F5, 0x36363B),
            pane: pick(0xCECECE, 0x54545B),
            strip: pick(0xCECECE, 0x262E30),
            edge: pick(0xA5A5A5, 0),
            canvas: pick(0xE7E7E7, 0x54545A),
            hover: pick(0xEEEEEE, 0x4C4C55),
            track: pick(0xCECECE, 0x818183),
            dark,
        }
    }
    pub fn pick(self, light: u32, dark: u32) -> Color32 {
        choose(self.dark, light, dark)
    }
    pub fn tabs(self) -> Color32 {
        self.pick(0x3B4446, 0x2D2D30)
    }
    pub fn accent(self) -> Color32 {
        self.pick(0x009688, 0x00675B)
    }
    pub fn toolbar(self) -> Color32 {
        // toolbar_background.png
        if self.dark { Color32::from_rgb(0x36, 0x36, 0x3B) } else { Color32::from_white_alpha(204) }
    }
    pub fn toolbar_icon(self, enabled: bool) -> Color32 {
        if enabled { self.pick(0x2B3436, 0xB6B6B6) } else { self.pick(0xC8C8C8, 0x4C4C55) }
    }
    pub fn cube_face(self) -> Color32 {
        self.pick(0xC4C4C4, 0x3B3B3B)
    }
    pub fn cube_text(self) -> Color32 {
        self.pick(0x333333, 0xE0E0E0)
    }
    pub fn table_selection(self) -> Color32 {
        // wxDataViewCtrl's GTK row highlight.
        self.pick(0x3584E4, 0x1B6ACB)
    }
    // GTK's Adwaita menu surfaces at 1×.
    pub fn menu_fill(self) -> Color32 {
        self.pick(0xFFFFFF, 0x2F2F2F)
    }
    pub fn menu_border(self) -> Color32 {
        self.pick(0xCDC7C2, 0x1B1B1B)
    }
    pub fn menu_separator(self) -> Color32 {
        self.pick(0xE6E6E6, 0x2A2A2A)
    }
    pub fn menu_disabled(self) -> Color32 {
        self.pick(0x919596, 0x818183)
    }
    // web/include/global.css and web/homepage/css/home.css.
    pub fn home_surface(self) -> Color32 {
        self.pick(0xFEFFFF, 0x242428)
    }
    pub fn home_label(self) -> Color32 {
        self.pick(0x363636, 0xB2B3B5)
    }
    pub fn home_disabled(self) -> Color32 {
        self.pick(0xACACAC, 0x65656A)
    }
    pub fn home_selected(self) -> Color32 {
        self.pick(0xBFE1DE, 0x223C3C)
    }
    pub fn home_focus(self) -> Color32 {
        self.pick(0xE5F0EE, 0x283232)
    }
    pub fn home_accent(self) -> Color32 {
        self.accent()
    }
    pub fn home_accent_hover(self) -> Color32 {
        self.pick(0x26A69A, 0x008172)
    }
    pub fn home_button(self) -> Color32 {
        self.pick(0xDFDFDF, 0x3E3E45)
    }
    pub fn home_button_hover(self) -> Color32 {
        self.pick(0xD4D4D4, 0x4D4D54)
    }
    pub fn home_alert(self) -> Color32 {
        self.pick(0xE14747, 0xE14747)
    }
    pub fn home_avatar(self) -> (Color32, Color32) {
        (Color32::from_rgb(230, 235, 234), Color32::from_rgb(154, 165, 163))
    }
    // Widgets/Button.cpp, ButtonType::Choice.
    pub fn choice_button(self, enabled: bool, primary: bool, hover: bool, focus: bool) -> (Color32, Color32, Color32) {
        let (fill, text) = match (enabled, primary, hover) {
            (false, _, _) => (self.home_button(), self.pick(0x6B6A6A, 0x909090)),
            (_, true, true) => (self.home_accent_hover(), Color32::from_gray(254)),
            (_, true, _) => (self.accent(), Color32::from_gray(254)),
            (_, _, true) => (self.home_button_hover(), self.text),
            _ => (self.home_button(), self.text),
        };
        let border = match (focus, primary) {
            (true, true) => self.pick(0x00FFD4, 0x22BFB0),
            (true, false) => self.accent(),
            _ => fill,
        };
        (fill, text, border)
    }
    /// The fill of a field that can't be used.
    pub fn disabled(self) -> Color32 {
        self.pick(0xF0F0F1, 0x333337)
    }
    pub fn of(ui: &Ui) -> Self {
        Self::new(ui.visuals().dark_mode)
    }
    /// The controls of egui in the style of the original.
    pub fn visuals(self) -> Visuals {
        let mut v = if self.dark { Visuals::dark() } else { Visuals::light() };
        // GTK and ImGui blend the letters without a correction for dark backgrounds.
        v.text_alpha_from_coverage = epaint::AlphaFromCoverage::Linear;
        v.selection.bg_fill = self.accent();
        v.selection.stroke.color = Color32::WHITE;
        v.panel_fill = self.panel;
        v.window_fill = self.panel;
        v.window_stroke.color = self.line;
        v.extreme_bg_color = self.panel;
        v.faint_bg_color = self.pick(0xF8F8F8, 0x36363C);
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_corner_radius = CornerRadius::ZERO;
        v.window_shadow = eframe::egui::epaint::Shadow::NONE;
        v.popup_shadow = eframe::egui::epaint::Shadow::NONE;
        for (w, fill) in [
            (&mut v.widgets.inactive, self.home_button()),
            (&mut v.widgets.hovered, self.home_button_hover()),
            (&mut v.widgets.active, self.home_button()),
            (&mut v.widgets.open, self.home_button_hover()),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke.color = self.line;
            w.fg_stroke.color = self.text;
            w.corner_radius = CornerRadius::same(3);
        }
        v.widgets.noninteractive.bg_fill = self.panel;
        v.widgets.noninteractive.weak_bg_fill = self.panel;
        v.widgets.noninteractive.bg_stroke.color = self.line;
        v.widgets.noninteractive.fg_stroke.color = self.text;
        v.hyperlink_color = self.pick(0x1F8EEA, 0x2778D2);
        v.error_fg_color = self.pick(0xD01B1B, 0xBB2A3A);
        v.warn_fg_color = self.pick(0xFF6F00, 0xD15B00);
        v
    }
}

fn choose(dark: bool, light: u32, dark_colour: u32) -> Color32 {
    let [_, r, g, b] = if dark { dark_colour } else { light }.to_be_bytes();
    Color32::from_rgb(r, g, b)
}
/// The bold face if the program has loaded it.
pub fn bold(ui: &Ui, size: f32) -> FontId {
    let family = FontFamily::Name("bold".into());
    let known = ui.fonts(|f| f.definitions().families.contains_key(&family));
    FontId::new(size, if known { family } else { FontFamily::Proportional })
}

/// The typefaces of `Label.cpp`: HarmonyOS Sans first, and its bold cut as the family "bold".
pub fn fonts(root: &std::path::Path) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let usual = fonts.families[&FontFamily::Proportional].clone();
    let mut load = |name: &str| {
        let bytes = std::fs::read(root.join(format!("fonts/{name}.ttf"))).ok()?;
        fonts.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(bytes)));
        Some(name.to_owned())
    };
    let first = load("HarmonyOS_Sans_SC_Regular");
    let bold = load("HarmonyOS_Sans_SC_Bold");
    let rest: Vec<_> = ["NanumGothic-Regular", "Sarabun-Medium"].into_iter().filter_map(load).collect();
    let family = |head: Option<String>| head.into_iter().chain(usual.clone()).chain(rest.clone()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Name("bold".into()), family(bold));
    fonts.families.insert(FontFamily::Proportional, family(first));
    fonts
}

/// A chevron that points down.
pub fn chevron(painter: &Painter, center: Pos2, colour: Color32) {
    let points = [vec2(-4.5, -1.), vec2(0.5, 1.5), vec2(5.5, -1.)].map(|v| center + v).to_vec();
    painter.add(Shape::line(points, Stroke::new(1., colour)));
}
/// A box with a border that opens a list below it, like `ComboBox` and `DropDown`.
pub fn choice(ui: &mut Ui, size: Vec2, radius: u8, text: &str, icon: Option<Image<'_>>) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    draw_choice(ui, rect, response, radius, text, icon)
}
/// A small box at a fixed place with the font of the nozzle rows (`use_nozzle_row_font`).
pub fn small_choice(ui: &mut Ui, rect: Rect, id: Id, text: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    draw_choice(ui, rect, response, 0, text, None)
}
/// The text of a choice. A picture takes the place of its arrow: where to paint it.
pub fn choice_text(ui: &Ui, choice: &Response, text: &str, picture: bool) -> Rect {
    let look = Look::of(ui);
    let (rect, colour, fill) = match ui.is_enabled() {
        true => (choice.rect, look.text, look.panel),
        false => (choice.rect, look.soft, look.disabled()),
    };
    let at = Rect::from_center_size(rect.left_center() + vec2(17., 0.), Vec2::splat(24.));
    if picture {
        ui.painter().rect_filled(at, 0., fill);
    }
    let left = if picture { 33. } else { 24. };
    let mut job = text::LayoutJob::simple_singleline(text.into(), FontId::proportional(TEXT), colour);
    job.wrap = text::TextWrapping::truncate_at_width(rect.width() - left - 4.);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(rect.left() + left, rect.center().y - galley.size().y / 2.), galley, colour);
    choice.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, text));
    at
}
fn draw_choice(ui: &Ui, rect: Rect, response: Response, radius: u8, text: &str, icon: Option<Image<'_>>) -> Response {
    let look = Look::of(ui);
    let (line, colour, fill) = if !ui.is_enabled() {
        (look.line, look.soft, look.disabled())
    } else if response.hovered() {
        (TEAL, look.text, look.panel)
    } else {
        (look.line, look.text, look.panel)
    };
    ui.painter().rect(rect, radius, fill, Stroke::new(1., line), StrokeKind::Inside);
    chevron(ui.painter(), pos2(rect.left() + 11., rect.center().y), look.soft);
    let mut left = rect.left() + 24.;
    if let Some(icon) = icon {
        icon.paint_at(ui, Rect::from_center_size(pos2(left + 9., rect.center().y), Vec2::splat(12.)));
        left += 19.;
    }
    let room = (rect.right() - left - 4.).max(0.);
    let font = if rect.height() < 24. { TEXT * 13. / 14. } else { TEXT };
    let mut job = text::LayoutJob::simple_singleline(text.into(), FontId::proportional(font), colour);
    job.wrap = text::TextWrapping::truncate_at_width(room);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.), galley, colour);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, text));
    response
}
/// `CheckBox`: a square of 15 with a tick.
pub fn check(ui: &mut Ui, on: &mut bool) -> Response {
    let mut state = Some(*on);
    let response = check_all(ui, &mut state);
    *on = state == Some(true);
    response
}
/// A box for several others, with a dash while they differ. A click then ticks them all.
pub fn check_all(ui: &mut Ui, state: &mut Option<bool>) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(18.), Sense::click());
    if response.clicked() {
        *state = Some(*state != Some(true));
        response.mark_changed();
    }
    draw_check(ui, rect, *state, response.hovered());
    let on = *state != Some(false);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, ""));
    response
}
pub fn draw_check(ui: &Ui, rect: Rect, state: Option<bool>, hovered: bool) {
    let on = state != Some(false);
    let look = Look::of(ui);
    let rect = Rect::from_center_size(rect.center(), Vec2::splat(15.));
    let (fill, tick) = match (ui.is_enabled(), on) {
        (false, _) => (look.pick(0xF8F8F8, 0x36363C), look.pick(0xDFDFDF, 0x5A5A60)),
        (true, false) => (look.panel, look.panel),
        (true, true) => (TEAL, Color32::WHITE),
    };
    let line = if on || hovered { fill.lerp_to_gamma(TEAL, 0.5) } else { look.line };
    let line = if ui.is_enabled() { line } else { look.pick(0xEDEDED, 0x3E3E45) };
    ui.painter().rect(rect, 1., fill, Stroke::new(1., line), StrokeKind::Inside);
    if state.is_none() {
        let c = rect.center();
        ui.painter().hline(c.x - 3.5..=c.x + 3.5, c.y, Stroke::new(1.4, tick));
    } else if on {
        let c = rect.center();
        let points = vec![c + vec2(-5., -1.), c + vec2(-2., 3.), c + vec2(5., -2.)];
        ui.painter().add(Shape::line(points, Stroke::new(1.4, tick)));
    }
}
/// The arrow that takes a change back (`undo.svg`).
pub fn undo(ui: &Ui, place: Rect, id: Id) -> Response {
    let r = ui.interact(place, id, Sense::click());
    let at = place.center() - vec2(8., 8.);
    let stroke = Stroke::new(1., Color32::from_rgb(0xFF, 0x6F, 0x00));
    let corner = [vec2(1.5, 1.5), vec2(1.5, 5.5), vec2(5.5, 5.5)].map(|v| at + v).to_vec();
    ui.painter().add(Shape::line(corner, stroke));
    // From the corner over the top and round to its left end.
    let (from, to) = (199.5_f32.to_radians(), 530_f32.to_radians());
    let arc = (0..=24).map(|i| at + vec2(7.5, 7.5) + 6. * Vec2::angled(from + (to - from) * i as f32 / 24.));
    ui.painter().add(Shape::line(arc.collect(), stroke));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Reset"));
    r
}
/// `SwitchButton`: two words in a pill, one of them chosen.
pub fn switch(ui: &mut Ui, words: [&str; 2], second: &mut bool) -> Response {
    let look = Look::of(ui);
    let font = FontId::proportional(12.);
    let texts = words.map(|w| ui.painter().layout_no_wrap(w.into(), font.clone(), Color32::PLACEHOLDER));
    let widths = [texts[0].size().x + 17.5, texts[1].size().x + 8.5];
    let (rect, mut response) = ui.allocate_exact_size(vec2(widths[0] + widths[1], 22.), Sense::click());
    if response.clicked() {
        *second = !*second;
        response.mark_changed();
    }
    ui.painter().rect_filled(rect, 11., look.pick(0xD9D9D9, 0x27272A));
    let split = rect.left() + widths[0];
    let halves =
        [Rect::from_min_max(rect.min, pos2(split, rect.max.y)), Rect::from_min_max(pos2(split, rect.min.y), rect.max)];
    ui.painter().rect_filled(halves[usize::from(*second)], 11., look.accent());
    for (i, text) in texts.into_iter().enumerate() {
        let colour = if (i == 1) == *second { Color32::WHITE } else { look.soft };
        let center = halves[i].center() - vec2(2. * i as f32, 0.);
        ui.painter().galley(center - text.size() / 2., text, colour);
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words[usize::from(*second)]));
    response
}
/// A button of the style `ButtonType::Compact`; one that warns is grey with an orange edge.
pub fn compact(ui: &mut Ui, text: &str, warns: bool) -> Response {
    let text = ui.painter().layout_no_wrap(text.into(), FontId::proportional(TEXT * 10. / 14.), Color32::PLACEHOLDER);
    let (rect, response) = ui.allocate_exact_size(vec2(text.size().x + 17., 19.), Sense::click());
    let look = Look::of(ui);
    let (fill, edge, ink) = match (warns, response.hovered()) {
        (true, false) => (look.home_button(), look.pick(0xFF6F00, 0xD15B00), look.text),
        (true, true) => (look.home_button_hover(), look.pick(0xFF6F00, 0xD15B00), look.text),
        (false, false) => (look.accent(), look.accent(), Color32::WHITE),
        (false, true) => (look.home_accent_hover(), look.home_accent_hover(), Color32::WHITE),
    };
    ui.painter().rect(rect, 8., fill, Stroke::new(1., edge), StrokeKind::Inside);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, text.text()));
    ui.painter().galley(rect.center() - text.size() / 2., text, ink);
    response
}
/// `SpinInput`: two arrows at the left with a line between them, and the step that was clicked.
pub fn arrows(ui: &mut Ui, field: Rect, id: Id) -> i32 {
    let look = Look::of(ui);
    let middle = field.left_center() + vec2(12., 0.);
    ui.painter().hline(middle.x - 7.0..=middle.x + 7., middle.y, Stroke::new(1., look.line));
    let mut clicked = 0;
    for (step, name) in [(1, "up"), (-1, "down")] {
        let center = middle - vec2(0., 8. * step as f32);
        let r = ui.interact(Rect::from_center_size(center, vec2(20., 15.)), id.with(name), Sense::click());
        let ink = if r.hovered() { TEAL } else { look.soft };
        let points = [vec2(-4., 1.), vec2(0., -1.5), vec2(4., 1.)].map(|v| center + v * step as f32);
        ui.painter().add(Shape::line(points.to_vec(), Stroke::new(1.2, ink)));
        if r.clicked() {
            clicked = step;
        }
    }
    clicked
}
/// `ModeSwitchButton`: three stops for simple, advanced and expert.
pub fn modes(ui: &mut Ui, mode: &mut Mode) -> Response {
    let look = Look::of(ui);
    let (rect, mut response) = ui.allocate_exact_size(vec2(48., 18.), Sense::click());
    let stops = [Mode::Simple, Mode::Advanced, Mode::Expert];
    let place = |i: usize| pos2(rect.left() + 9. + 15. * i as f32, rect.center().y);
    if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
        let i = (0..3).min_by(|&a, &b| (place(a).x - at.x).abs().total_cmp(&(place(b).x - at.x).abs())).unwrap();
        *mode = stops[i];
        response.mark_changed();
    }
    let now = stops.iter().position(|m| m == mode).unwrap_or(2);
    ui.painter().rect_filled(rect, 9., look.pick(0xD9D9D9, 0x27272A));
    let done = Rect::from_min_max(rect.min, pos2(place(now).x + 9., rect.max.y));
    ui.painter().rect_filled(done, 9., TEAL);
    for i in 0..3 {
        if i != now {
            let dot = if i < now { look.pick(0xFFFEFE, 0xD8D9D9) } else { look.pick(0xEEEEEE, 0x4C4C55) };
            ui.painter().circle_filled(place(i), 2., dot);
        }
    }
    ui.painter().circle_filled(place(now), 5.5, look.pick(0xFFFEFE, 0xD8D9D9));
    response
}
/// `SideButton`: a rounded button in the tab bar.
pub fn pill(ui: &mut Ui, text: &str, width: f32, enabled: bool, round: [bool; 2]) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, 24.), sense);
    let radius = CornerRadius {
        nw: if round[0] { 12 } else { 0 },
        sw: if round[0] { 12 } else { 0 },
        ne: if round[1] { 12 } else { 0 },
        se: if round[1] { 12 } else { 0 },
    };
    let look = Look::of(ui);
    let fill = match (enabled, response.hovered()) {
        (false, _) => look.soft,
        (_, true) => look.home_accent_hover(),
        _ => look.accent(),
    };
    ui.painter().rect_filled(rect, radius, fill);
    let colour = if enabled { look.pick(0xFEFEFE, 0xC1C1CC) } else { look.pick(0xACACAC, 0xC1C1CC) };
    if text.is_empty() {
        chevron(ui.painter(), rect.center(), colour);
    } else {
        let at = rect.left_center() + vec2(15., 0.);
        ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(TEXT), colour);
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    response
}
/// The picture of a group of settings, from the calls of `new_optgroup`.
pub fn group_icon(group: &str) -> Option<&'static str> {
    include_str!("group_icons.tsv").lines().filter_map(|l| l.split_once('\t')).find(|l| l.0 == group).map(|l| l.1)
}

impl App {
    /// The icon, or the one for the dark theme if there is one.
    pub fn themed(&mut self, name: &str) -> Option<Image<'static>> {
        let dark = if self.dark { self.icon(&format!("{name}_dark")) } else { None };
        dark.or_else(|| self.icon(name))
    }
    /// A picture that works as a button, like `ScalableButton`.
    pub fn picture(&mut self, ui: &mut Ui, name: &str, size: f32, tip: &str) -> Response {
        let image = self.themed(name);
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 8.), Sense::click());
        if let Some(image) = image {
            let tint = if ui.is_enabled() { Color32::WHITE } else { Color32::from_white_alpha(90) };
            image.tint(tint).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(size)));
        }
        let tip = self.tr(tip);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &tip));
        response.tip(tip)
    }
    /// The bar above a part of the sidebar: a picture, a title and buttons from the right.
    /// Says where the bar itself was clicked, which folds the part.
    pub fn section(
        &mut self,
        ui: &mut Ui,
        icon: &str,
        text: String,
        height: f32,
        add: impl FnOnce(&mut Self, &mut Ui),
    ) -> Option<Pos2> {
        let look = Look::of(ui);
        let (rect, bar) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let (top, bottom) = (look.pick(0xF8F8F8, 0x36363C), look.pick(0xF1F1F1, 0x36363B));
        let mut fill = Mesh::default();
        for (corner, colour) in [
            (rect.left_top(), top),
            (rect.right_top(), top),
            (rect.left_bottom(), bottom),
            (rect.right_bottom(), bottom),
        ] {
            fill.colored_vertex(corner, colour);
        }
        fill.add_triangle(0, 1, 2);
        fill.add_triangle(1, 2, 3);
        ui.painter().add(fill);
        let mut inner = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
        inner.spacing_mut().item_spacing.x = 10.;
        inner.add_space(9.);
        if let Some(image) = self.icon(icon) {
            inner.add(image.fit_to_exact_size(Vec2::splat(16.)));
            inner.add_space(-4.);
        }
        let galley = inner.painter().layout_no_wrap(text.clone(), FontId::proportional(TEXT), look.text);
        let (place, r) = inner.allocate_exact_size(galley.size(), Sense::hover());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
        inner.painter().galley(place.min - vec2(0., 1.), galley, look.text);
        add(self, &mut inner);
        bar.interact_pointer_pos().filter(|_| bar.clicked())
    }
}
