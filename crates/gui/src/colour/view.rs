//! The page of `ColorPickerDialog` (`resources/web/dialog/ColorPickerDialog`), at its sizes.
use super::channels::{Rgba, contrast, hex, hsl, rgb};
use super::{Entry, FAVORITE_SLOTS, Picker, Swatch, apply, edit_hex, paint, promote, save};
use crate::controls::{ComboBox, Modal, Tip};
use crate::desktop::Desktop;
use crate::look::{self, Look, TEAL};
use eframe::egui::*;
use orca_config::DynamicConfig;
use orca_i18n::Language;

const NAMES: [&str; 4] = ["Basic Colors", "Orca Palette", "RAL Classic", "Gradients"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Field {
    Hex,
    Alpha,
    Hsl(usize),
    Rgb(usize),
}

impl Field {
    fn most(self) -> u32 {
        match self {
            Self::Hex => 0,
            Self::Alpha => 100,
            Self::Hsl(i) => [360, 100, 100][i],
            Self::Rgb(_) => 255,
        }
    }
}

/// Whether OK may take what is typed.
pub(super) fn accepts(field: Field, text: &str) -> bool {
    match field {
        Field::Hex => edit_hex(text, 255).is_some(),
        _ => text.parse::<u32>().is_ok_and(|v| v <= field.most()),
    }
}

/// What a click on the page asks for.
#[derive(Default)]
struct Asked {
    confirm: bool,
    cancel: bool,
    save_current: bool,
    choose: Option<Swatch>,
}

/// Transparency shows as squares behind the colour.
pub(super) fn checker(ui: &Ui, rect: Rect) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0., Color32::from_gray(0xEE));
    let cell = 6.;
    for y in 0..(rect.height() / cell).ceil() as usize {
        for x in (y % 2..(rect.width() / cell).ceil() as usize).step_by(2) {
            let at = rect.min + vec2(x as f32, y as f32) * cell;
            painter.rect_filled(Rect::from_min_size(at, Vec2::splat(cell)), 0., Color32::from_gray(0xAA));
        }
    }
}
fn colour([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}
/// The white ring with a shadow around it that marks a chosen colour.
fn marker(ui: &Ui, at: Pos2, fill: Color32) {
    ui.painter().circle_stroke(at, 11., Stroke::new(2., Color32::from_black_alpha(178)));
    ui.painter().circle(at, 9., fill, Stroke::new(2., Color32::WHITE));
}
fn click(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str) -> Response {
    let r = ui.interact(rect, ui.id().with(id), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    r
}
/// A square button of the page with a drawn picture.
fn icon_button(ui: &mut Ui, rect: Rect, name: &str, on: bool) -> (Response, Color32) {
    let look = Look::of(ui);
    let r = click(ui, rect, name, name);
    let (fill, ink) = match (on, r.hovered()) {
        (true, false) => (look.accent(), Color32::WHITE),
        (true, true) => (look.home_accent_hover(), Color32::WHITE),
        (false, false) => (look.home_button(), look.text),
        (false, true) => (look.home_button_hover(), look.text),
    };
    ui.painter().rect_filled(rect, 4., fill);
    (r, ink)
}

impl Picker {
    fn channels(&self) -> [f64; 3] {
        let color = self.color();
        if rgb(self.memory, color[3])[..3] == color[..3] { self.memory } else { hsl(color) }
    }
    fn color(&self) -> Rgba {
        if self.multi { self.gradient[self.active] } else { self.solid }
    }
    fn set_color(&mut self, color: Rgba) {
        if self.multi {
            self.gradient[self.active] = color;
        } else {
            self.solid = color;
        }
    }
    fn set_hsl(&mut self, values: [f64; 3]) {
        self.memory = values;
        self.set_color(rgb(values, self.color()[3]));
    }
    fn set_multi(&mut self, multi: bool) {
        if multi && self.gradient.is_empty() {
            self.gradient = vec![self.solid, contrast(self.solid)];
        }
        (self.multi, self.draft) = (multi, None);
    }
    fn typed(&mut self, field: Field, text: &str) {
        let color = self.color();
        match field {
            Field::Hex => {
                if let Some(next) = edit_hex(text, color[3]) {
                    self.set_color(next);
                }
            }
            _ => {
                let Ok(value) = text.parse::<u32>() else { return };
                let value = value.min(field.most());
                match field {
                    Field::Alpha => {
                        self.set_color([color[0], color[1], color[2], ((value * 255 + 50) / 100) as u8]);
                    }
                    Field::Hsl(i) => {
                        let mut values = self.channels();
                        values[i] = value.into();
                        self.set_hsl(values);
                    }
                    Field::Rgb(i) => {
                        let mut next = color;
                        next[i] = value as u8;
                        self.set_color(next);
                    }
                    Field::Hex => {}
                }
            }
        }
    }
    fn text_of(&self, field: Field) -> String {
        let color = self.color();
        match field {
            Field::Hex => hex(color, self.plain)[1..].into(),
            Field::Alpha => format!("{:.0}", f64::from(color[3]) * 100. / 255.),
            Field::Hsl(i) => format!("{:.0}", self.channels()[i]),
            Field::Rgb(i) => color[i].to_string(),
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        d: &mut Desktop,
        c: &mut DynamicConfig,
        rev: u64,
    ) -> orca_presets::Result<Option<bool>> {
        if rev != self.revision {
            return Err("Project changed while editing settings".into());
        }
        Ok(self.run(ctx, cat, d)?.map(|chosen| {
            let changed = chosen.filter(|colors| *colors != self.original);
            if let Some(colors) = &changed {
                apply(c, self.slot, colors);
            }
            changed.is_some()
        }))
    }

    /// The dialog: nothing while it stays open, then the colours of OK or nothing for Cancel.
    pub(crate) fn run(
        &mut self,
        ctx: &Context,
        cat: &Language,
        d: &mut Desktop,
    ) -> orca_presets::Result<Option<Option<Swatch>>> {
        let previous = (self.sidebar, self.group);
        let mut asked = Asked::default();
        let r = Modal::new(Id::new("filament-picker")).margin(0).show(ctx, |ui| {
            crate::controls::title(ui, cat.tr("Color Picker"));
            self.page(ui, cat, &mut asked);
        });
        if previous != (self.sidebar, self.group)
            && let Err(err) = self.store_palette(d)
        {
            (self.sidebar, self.group) = previous;
            return Err(err);
        }
        if let Some(colors) = asked.choose {
            self.choose(colors);
        }
        if let Some(list) = self.favorites.as_ref().filter(|_| asked.save_current && self.valid()) {
            let list = promote(list, self.colors());
            save(d, &list)?;
            self.favorites = Some(list);
        }
        if asked.confirm && self.valid() {
            return Ok(Some(Some(self.colors().to_vec())));
        }
        Ok((asked.cancel || r.should_close()).then_some(None))
    }

    fn page(&mut self, ui: &mut Ui, cat: &Language, asked: &mut Asked) {
        let look = Look::of(ui);
        let side = if self.sidebar { 170. } else { 0. };
        let notice = self.fallback.then(|| {
            let text = cat.tr("The current multi-color selection is kept until you choose a different color.");
            ui.painter().layout(text.into(), FontId::proportional(look::TEXT), look.home_label(), 330. + side)
        });
        let above = notice.as_ref().map_or(0., |n| n.size().y + 8.);
        let (page, _) = ui.allocate_exact_size(vec2(350. + side, 380. + above), Sense::hover());
        if let Some(notice) = notice {
            ui.painter().galley(page.min + vec2(10., 10.), notice, look.home_label());
        }
        let main = Rect::from_min_size(page.min + vec2(10., 10. + above), vec2(330. + side, 360.));
        if self.sidebar {
            let panel = Rect::from_min_size(main.min, vec2(160., 360.));
            ui.painter().vline(panel.right(), panel.y_range(), Stroke::new(1., look.line));
            self.sidebar_panel(ui, panel, cat, asked);
        }
        let at = |x: f32, y: f32| main.min + vec2(side + x, y);
        self.spectrum(ui, Rect::from_min_size(at(0., 0.), vec2(330., 150.)), cat);
        self.editors(ui, at(0., 158.), cat);
        self.previews(ui, at(0., 262.), cat, asked);

        let toggle = Rect::from_min_size(at(0., 326.), Vec2::splat(32.));
        let (r, ink) = icon_button(ui, toggle, cat.tr("Palettes"), self.sidebar);
        let frame = Rect::from_center_size(toggle.center(), vec2(15., 13.));
        ui.painter().rect_stroke(frame, 2., Stroke::new(1., ink), StrokeKind::Middle);
        ui.painter().vline(frame.left() + 4., frame.y_range(), Stroke::new(1., ink));
        if r.tip(cat.tr("Palettes")).clicked() {
            self.sidebar = !self.sidebar;
        }
        for (x, first, text) in [(330. - 156., true, "OK"), (330. - 74., false, "Cancel")] {
            let text = cat.tr(text);
            let rect = Rect::from_min_size(at(x, 326.), vec2(74., 32.));
            let enabled = !first || self.valid();
            let r = click(ui, rect, text, text);
            let (fill, ink, _) = look.choice_button(enabled, first, r.hovered(), r.has_focus());
            ui.painter().rect_filled(rect, 4., fill);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), ink);
            if enabled && r.clicked() {
                *(if first { &mut asked.confirm } else { &mut asked.cancel }) = true;
            }
        }
    }

    fn sidebar_panel(&mut self, ui: &mut Ui, panel: Rect, cat: &Language, asked: &mut Asked) {
        let look = Look::of(ui);
        let bar = Rect::from_min_size(panel.left_bottom() - vec2(0., 25.), vec2(155., 25.));
        let search_id = ui.id().with("palette search");
        let searching = ui.data(|d| d.get_temp::<bool>(search_id)).unwrap_or_default();
        let toggle = Rect::from_min_size(bar.right_top() - vec2(25., 0.), Vec2::splat(25.));
        let r = click(ui, toggle, "search", cat.tr("Search colors"));
        let fill = if r.hovered() { look.home_button_hover() } else { look.home_button() };
        ui.painter().rect(toggle, 0., fill, Stroke::new(1., look.line), StrokeKind::Inside);
        let c = toggle.center();
        let pen = Stroke::new(1.2, Color32::from_rgb(0x7C, 0x82, 0x82));
        if searching {
            for x in [-4.5, 4.5] {
                ui.painter().line_segment([c + vec2(x, -4.5), c + vec2(-x, 4.5)], pen);
            }
        } else {
            ui.painter().circle_stroke(c - vec2(1.5, 1.5), 4.5, pen);
            ui.painter().line_segment([c + vec2(2., 2.), c + vec2(6., 6.)], pen);
        }
        let mut searching_next = searching ^ r.tip(cat.tr("Search colors")).clicked();
        let choice = Rect::from_min_max(bar.min, pos2(toggle.left(), bar.bottom()));
        if searching {
            let edit = TextEdit::singleline(&mut self.filter)
                .id(search_id.with("field"))
                .hint_text(cat.tr("Filter colors"))
                .font(FontId::proportional(13.));
            let field = ui.put(choice, edit);
            field.request_focus();
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                searching_next = false;
            }
        } else {
            let count = if self.plain { 3 } else { 4 };
            let group = &mut self.group;
            ui.scope_builder(UiBuilder::new().max_rect(choice), |ui| {
                ComboBox::from_id_salt("palettes").width(130.).selected_text(cat.tr(NAMES[*group])).show_ui(ui, |ui| {
                    for (i, name) in NAMES.iter().enumerate().take(count) {
                        crate::controls::row_value(ui, group, i, cat.tr(name));
                    }
                });
            });
        }
        if !searching_next {
            self.filter.clear();
        }
        ui.data_mut(|d| d.insert_temp(search_id, searching_next));

        let list = Rect::from_min_max(panel.min, pos2(panel.right() - 1., bar.top() - 5.));
        let filter = self.filter.to_lowercase();
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        ScrollArea::vertical().id_salt(("palette", self.group)).auto_shrink(false).show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut none = true;
            let fits = |e: &&Entry| e.group == self.group && !(self.plain && e.colors.len() > 1);
            for entry in self.palette.iter().filter(fits) {
                let label = entry.label(|s| cat.tr(s).to_owned());
                if !entry.matches(&label, &filter) {
                    continue;
                }
                none = false;
                if palette_row(ui, entry, &label).clicked() {
                    asked.choose = Some(self.palette_selection(entry));
                }
            }
            if none {
                ui.label(RichText::new(cat.tr("No matching colors")).size(13.));
            }
        });
    }

    /// The saturation slider and the field of hues by lightness.
    fn spectrum(&mut self, ui: &mut Ui, place: Rect, cat: &Language) {
        let look = Look::of(ui);
        let [h, s, l] = self.channels();
        let track = Rect::from_min_size(place.min + vec2(3., 0.), vec2(14., 150.));
        gradient_bar(ui, track, 7, &[rgb([h, 100., l], 255), rgb([h, 0., l], 255)], true);
        ui.painter().rect_stroke(track, 7., Stroke::new(1., look.line), StrokeKind::Outside);
        let slider = ui.interact(track.expand(3.), ui.id().with("saturation"), Sense::click_and_drag());
        slider.widget_info(|| WidgetInfo::slider(true, s, cat.tr("Saturation")));
        if let Some(at) = slider.interact_pointer_pos().filter(|_| slider.clicked() || slider.dragged()) {
            let s = f64::from(((track.bottom() - 10. - at.y) / (track.height() - 20.)).clamp(0., 1.)) * 100.;
            self.draft = None;
            self.set_hsl([h, s, l]);
        }
        let thumb = track.bottom() - 10. - (s as f32 / 100.) * (track.height() - 20.);
        marker(ui, pos2(track.center().x, thumb), colour(rgb([h, s, l], 255)));

        let field = Rect::from_min_max(place.min + vec2(28., 0.), place.max);
        let (columns, rows) = (36, 16);
        let mut mesh = Mesh::default();
        for y in 0..=rows {
            for x in 0..=columns {
                let (fx, fy) = (x as f32 / columns as f32, y as f32 / rows as f32);
                let value = [f64::from(fx) * 360., s, f64::from(1. - fy) * 100.];
                let at = field.min + vec2(fx, fy) * field.size();
                mesh.colored_vertex(at, colour(rgb(value, 255)));
            }
        }
        for y in 0..rows {
            for x in 0..columns {
                let a = (y * (columns + 1) + x) as u32;
                let below = a + columns as u32 + 1;
                mesh.add_triangle(a, a + 1, below);
                mesh.add_triangle(below, a + 1, below + 1);
            }
        }
        ui.painter().add(mesh);
        let pick = ui.interact(field, ui.id().with("spectrum"), Sense::click_and_drag());
        if let Some(at) = pick.interact_pointer_pos().filter(|_| pick.clicked() || pick.dragged()) {
            let f = ((at - field.min) / (field.size() - Vec2::splat(1.))).clamp(Vec2::ZERO, Vec2::splat(1.));
            let tenth = |v: f32| (f64::from(v) * 10.).round() / 10.;
            self.draft = None;
            self.set_hsl([tenth(f.x * 360.), s, tenth((1. - f.y) * 100.)]);
        }
        let [h, _, l] = self.channels();
        let at = field.min + vec2(h as f32 / 360., 1. - l as f32 / 100.) * (field.size() - Vec2::splat(1.));
        let inside = ui.clip_rect().intersect(field);
        ui.scope(|ui| {
            ui.set_clip_rect(inside);
            marker(ui, at, colour(self.color()));
        });
    }

    /// A box with a letter and what can be typed into it.
    fn input(&mut self, ui: &mut Ui, rect: Rect, field: Field, letter: &str, tip: &str) {
        let look = Look::of(ui);
        let id = ui.id().with(("picker field", letter));
        let focused = ui.memory(|m| m.has_focus(id));
        let mut text = match &self.draft {
            Some((of, text)) if *of == field && focused => text.clone(),
            _ => self.text_of(field),
        };
        if focused && field != Field::Hex {
            let step = ui.input_mut(|i| {
                let up = i32::from(i.consume_key(Modifiers::NONE, Key::ArrowUp));
                up - i32::from(i.consume_key(Modifiers::NONE, Key::ArrowDown))
            });
            if let Some(value) = text.parse::<i32>().ok().filter(|_| step != 0) {
                text = (value + step).clamp(0, field.most() as i32).to_string();
                self.typed(field, &text);
                self.draft = Some((field, text.clone()));
            }
        }
        let fill = if focused { look.home_focus() } else { look.panel };
        let line = if focused { TEAL } else { look.line };
        ui.painter().rect(rect, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
        let faded = look.text.gamma_multiply(0.6);
        if field == Field::Alpha {
            let mark = Rect::from_center_size(pos2(rect.left() + 11., rect.center().y), Vec2::splat(12.));
            ui.painter().rect_filled(mark, 1., Color32::from_gray(0x99));
            for part in [vec2(1., 1.), vec2(6., 6.)] {
                ui.painter().rect_filled(Rect::from_min_size(mark.min + part, Vec2::splat(5.)), 0., fill);
            }
        } else {
            let at = pos2(rect.left() + 5., rect.center().y);
            ui.painter().text(at, Align2::LEFT_CENTER, letter, FontId::proportional(12.), faded);
        }
        let room = if field == Field::Alpha { 21. } else { 17. };
        let inside = Rect::from_min_max(pos2(rect.left() + room, rect.top() + 2.), rect.max - vec2(2., 2.));
        let edit = TextEdit::singleline(&mut text)
            .id(id)
            .frame(false)
            .font(FontId::proportional(look::TEXT * 15. / 14.))
            .char_limit(match field {
                Field::Hex if self.plain => 7,
                Field::Hex => 9,
                _ => 3,
            })
            .vertical_align(Align::Center);
        let r = ui.put(inside, edit);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, tip));
        if r.changed() {
            self.typed(field, &text);
            self.draft = Some((field, text));
        }
        if field == Field::Hex && self.fresh {
            // The click that opened the dialog takes the focus away again.
            if ui.is_sizing_pass() || ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                ui.ctx().request_repaint();
            } else {
                self.fresh = false;
                r.request_focus();
                ui.ctx().request_repaint();
            }
        }
        r.tip(tip);
    }

    fn editors(&mut self, ui: &mut Ui, origin: Pos2, cat: &Language) {
        let row =
            |x: f32, i: usize, width: f32| Rect::from_min_size(origin + vec2(x, 33. * i as f32), vec2(width, 28.));
        if !self.plain {
            self.mode_switch(ui, Rect::from_min_size(origin, vec2(216., 26.)), cat);
            self.input(ui, row(162., 1, 54.), Field::Alpha, "%", cat.tr("Opacity percent"));
        }
        // Without the mode switch the hex field moves up to its row.
        let (line, width) = if self.plain { (0, 216.) } else { (1, 157.) };
        self.input(ui, row(0., line, width), Field::Hex, "#", cat.tr("Hex color"));
        // While the opacity is in use, its slider takes the row of the gradient.
        let slider_id = ui.id().with("opacity open");
        let field_id = ui.id().with(("picker field", "%"));
        let slider = Rect::from_min_size(origin + vec2(0., 73.), vec2(216., 14.));
        let mut open = ui.data(|d| d.get_temp::<bool>(slider_id)).unwrap_or_default();
        open |= ui.memory(|m| m.has_focus(field_id));
        if let Some(at) = ui.input(|i| i.pointer.press_origin()) {
            open &= row(162., 1, 54.).contains(at) || slider.expand(5.).contains(at);
        }
        ui.data_mut(|d| d.insert_temp(slider_id, open));
        if open {
            self.opacity(ui, slider, cat);
        } else if self.multi {
            self.stops(ui, row(0., 2, 216.), cat);
        }
        for (i, (letter, name)) in [("H", "Hue"), ("S", "Saturation"), ("L", "Lightness")].into_iter().enumerate() {
            self.input(ui, row(221., i, 52.), Field::Hsl(i), letter, cat.tr(name));
        }
        for (i, (letter, name)) in [("R", "Red"), ("G", "Green"), ("B", "Blue")].into_iter().enumerate() {
            self.input(ui, row(278., i, 52.), Field::Rgb(i), letter, cat.tr(name));
        }
    }

    fn mode_switch(&mut self, ui: &mut Ui, rect: Rect, cat: &Language) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 13., look.pick(0xF0F0F0, 0x242428));
        let half = rect.shrink(2.);
        let width = half.width() / 2.;
        for (i, name) in ["Solid", "Gradient"].into_iter().enumerate() {
            let text = cat.tr(name);
            let part = Rect::from_min_size(half.min + vec2(width * i as f32, 0.), vec2(width, half.height()));
            let r = click(ui, part, name, text);
            let on = self.multi == (i == 1);
            if on {
                ui.painter().rect_filled(part, 11., look.accent());
            }
            let ink = if on { Color32::from_gray(254) } else { look.home_label() };
            ui.painter().text(part.center(), Align2::CENTER_CENTER, text, FontId::proportional(13.), ink);
            if r.clicked() && !on {
                self.set_multi(i == 1);
            }
        }
    }

    fn opacity(&mut self, ui: &mut Ui, track: Rect, cat: &Language) {
        let color = self.color();
        checker(ui, track);
        gradient_bar(ui, track, 7, &[[color[0], color[1], color[2], 0], [color[0], color[1], color[2], 255]], false);
        let r = ui.interact(track.expand(3.), ui.id().with("opacity"), Sense::click_and_drag());
        r.widget_info(|| WidgetInfo::slider(true, f64::from(color[3]), cat.tr("Opacity")));
        let span = track.width() - 20.;
        if let Some(at) = r.interact_pointer_pos().filter(|_| r.clicked() || r.dragged()) {
            let a = ((at.x - track.left() - 10.) / span).clamp(0., 1.);
            self.draft = None;
            self.set_color([color[0], color[1], color[2], (a * 255.).round() as u8]);
        }
        let x = track.left() + 10. + f32::from(self.color()[3]) / 255. * span;
        marker(ui, pos2(x, track.center().y), colour(self.color()));
    }

    /// The colours of a gradient as thumbs on it, and the buttons that add and remove one.
    fn stops(&mut self, ui: &mut Ui, row: Rect, cat: &Language) {
        let look = Look::of(ui);
        let count = self.gradient.len();
        let taken = if count > 2 { 60. } else { 34. };
        let bar = Rect::from_min_max(row.min + vec2(0., 4.), pos2(row.right() - taken, row.top() + 24.));
        paint(ui, bar, &self.gradient);
        ui.painter().rect_stroke(bar, 4., Stroke::new(1., look.line), StrokeKind::Inside);
        let span = bar.width() - 20.;
        let at = |i: usize| pos2(bar.left() + 10. + span * i as f32 / (count - 1) as f32, bar.center().y);
        let track = ui.interact(bar, ui.id().with("stops"), Sense::click());
        if let Some(p) = track.interact_pointer_pos().filter(|_| track.clicked()) {
            let f = ((p.x - bar.left() - 10.) / span).clamp(0., 1.);
            (self.active, self.draft) = ((f * (count - 1) as f32).round() as usize, None);
        }
        for i in 0..count {
            let on = i == self.active;
            let thumb = Rect::from_center_size(at(i), Vec2::splat(if on { 20. } else { 10. }));
            let name = format!("{} {}", cat.tr("Gradient color"), i + 1);
            let r = click(ui, thumb, ("stop", i), &name);
            let shadow = Stroke::new(if on { 2. } else { 1. }, Color32::from_black_alpha(178));
            ui.painter().rect_stroke(thumb, 3., shadow, StrokeKind::Outside);
            let edge = Stroke::new(if on { 2. } else { 1. }, Color32::WHITE);
            ui.painter().rect(thumb, if on { 4. } else { 1. }, colour(self.gradient[i]), edge, StrokeKind::Inside);
            if r.clicked() {
                (self.active, self.draft) = (i, None);
            }
        }
        let button = |ui: &mut Ui, x: f32, name: &str, enabled: bool, plus: bool| {
            let rect = Rect::from_min_size(pos2(x, row.top() + 4.), Vec2::splat(20.));
            let r = click(ui, rect, name, cat.tr(name));
            let fill = if r.hovered() && enabled { look.home_button_hover() } else { look.home_button() };
            let fade = if enabled { 1. } else { 0.4 };
            ui.painter().rect_filled(rect, 4., fill.gamma_multiply(fade));
            let ink = Color32::from_rgb(0x7C, 0x82, 0x82).gamma_multiply(fade);
            ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(10., 2.)), 0., ink);
            if plus {
                ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(2., 10.)), 0., ink);
            }
            enabled && r.tip(cat.tr(name)).clicked()
        };
        if button(ui, row.right() - 24., "Add color", count < 7, true) {
            let next = contrast(self.gradient[self.active]);
            self.active += 1;
            self.gradient.insert(self.active, next);
            self.draft = None;
        }
        if count > 2 && button(ui, row.right() - 50., "Remove color", true, false) {
            self.gradient.remove(self.active);
            (self.active, self.draft) = (self.active.min(self.gradient.len() - 1), None);
        }
    }

    /// The colour from before, the colour now, and the saved ones.
    fn previews(&mut self, ui: &mut Ui, origin: Pos2, cat: &Language, asked: &mut Asked) {
        let look = Look::of(ui);
        let edge = Stroke::new(1., look.line);
        for (i, name) in ["Original color", "Save current color"].into_iter().enumerate() {
            let rect = Rect::from_min_size(origin + vec2(56. * i as f32, 0.), Vec2::splat(52.));
            let enabled = i == 0 || self.favorites.is_some();
            let r = click(ui, rect, name, cat.tr(name));
            let colors = if i == 0 { &self.original } else { self.colors() };
            paint(ui, rect, colors);
            ui.painter().rect_stroke(rect, 4., edge, StrokeKind::Inside);
            if r.hovered() && enabled {
                let c = rect.center();
                let fill = if i == 0 { Color32::from_rgb(0xFF, 0x6F, 0) } else { TEAL };
                ui.painter().circle_filled(c, 11.5, fill);
                let pen = Stroke::new(1., Color32::WHITE);
                let line = |points: Vec<Pos2>| {
                    ui.painter().add(Shape::line(points, pen));
                };
                if i == 0 {
                    // An arrow that turns back.
                    let turn = |k: i32| c + 6. * Vec2::angled(std::f32::consts::PI * (1.1 + 0.25 * k as f32));
                    line((0..=6).map(turn).collect());
                    line(vec![turn(0) + vec2(0., -4.), turn(0), turn(0) + vec2(4., 0.)]);
                } else {
                    let point = |k: i32| {
                        let radius = if k % 2 == 0 { 7. } else { 3. };
                        c + radius * Vec2::angled(std::f32::consts::PI * (k as f32 / 5. - 0.5))
                    };
                    line((0..=10).map(point).collect());
                }
            }
            let tip = format!("{}\n{}", cat.tr(name), joined(colors));
            if enabled && r.tip(tip).clicked() {
                if i == 0 {
                    asked.choose = Some(self.original.clone());
                } else {
                    asked.save_current = true;
                }
            }
        }
        let saved = self.favorites.iter().flatten().filter(|s| !(self.plain && s.len() > 1));
        let list: Vec<_> = saved.collect();
        for i in 0..FAVORITE_SLOTS {
            let at = vec2(112. + 28. * (i % 8) as f32, 28. * (i / 8) as f32);
            let rect = Rect::from_min_size(origin + at, Vec2::splat(24.));
            ui.painter().rect_filled(rect, 4., look.panel);
            if let Some(&colors) = list.get(i) {
                paint(ui, rect, colors);
                let tip = joined(colors);
                if click(ui, rect, ("saved", i), &tip).tip(tip.clone()).clicked() {
                    asked.choose = Some(colors.clone());
                }
            }
            ui.painter().rect_stroke(rect, 4., edge, StrokeKind::Inside);
        }
        // Enter in a field confirms.
        let typing = ui.memory(|m| m.focused()).is_some_and(|f| {
            ["#", "%", "H", "S", "L", "R", "G", "B"].iter().any(|l| f == ui.id().with(("picker field", l)))
        });
        asked.confirm |= typing && ui.input(|i| i.key_pressed(Key::Enter));
    }
}

fn joined(colors: &[Rgba]) -> String {
    colors.iter().map(|&c| hex(c, false)).collect::<Vec<_>>().join(" → ")
}

/// A bar that fades between colours, with round ends.
fn gradient_bar(ui: &Ui, rect: Rect, radius: u8, colors: &[Rgba; 2], down: bool) {
    let r = f32::from(radius);
    let [first, last] = colors.map(colour);
    let (a, b, middle) = if down {
        let mid = Rect::from_min_max(rect.min + vec2(0., r), rect.max - vec2(0., r));
        let a = Rect::from_min_max(rect.min, pos2(rect.right(), mid.top()));
        let b = Rect::from_min_max(pos2(rect.left(), mid.bottom()), rect.max);
        (a, b, mid)
    } else {
        let mid = Rect::from_min_max(rect.min + vec2(r, 0.), rect.max - vec2(r, 0.));
        let a = Rect::from_min_max(rect.min, pos2(mid.left(), rect.bottom()));
        let b = Rect::from_min_max(pos2(mid.right(), rect.top()), rect.max);
        (a, b, mid)
    };
    let [top, bottom] = if down {
        [
            CornerRadius { nw: radius, ne: radius, ..Default::default() },
            CornerRadius { sw: radius, se: radius, ..Default::default() },
        ]
    } else {
        [
            CornerRadius { nw: radius, sw: radius, ..Default::default() },
            CornerRadius { ne: radius, se: radius, ..Default::default() },
        ]
    };
    ui.painter().rect_filled(a, top, first);
    ui.painter().rect_filled(b, bottom, last);
    let mut mesh = Mesh::default();
    let corners = [middle.left_top(), middle.right_top(), middle.left_bottom(), middle.right_bottom()];
    for (i, corner) in corners.into_iter().enumerate() {
        let far = if down { i >= 2 } else { i % 2 == 1 };
        mesh.colored_vertex(corner, if far { last } else { first });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    ui.painter().add(mesh);
}

fn palette_row(ui: &mut Ui, entry: &Entry, label: &str) -> Response {
    let look = Look::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if r.hovered() {
        ui.painter().rect_stroke(rect, 0., Stroke::new(1., TEAL), StrokeKind::Inside);
    }
    let square = Rect::from_min_size(rect.min + vec2(2., 2.), Vec2::splat(18.));
    paint(ui, square, &entry.colors);
    ui.painter().rect_stroke(square, 3., Stroke::new(1., look.line), StrokeKind::Inside);
    let clip = ui.painter().with_clip_rect(rect);
    let at = pos2(square.right() + 5., rect.center().y);
    clip.text(at, Align2::LEFT_CENTER, label, FontId::proportional(13.), look.text);
    r.on_hover_text(label)
}

#[cfg(test)]
mod tests {
    use super::{Field, accepts};

    #[test]
    fn ok_waits_for_a_complete_value_in_every_field() {
        assert!(accepts(Field::Hex, "26A69AFF") && accepts(Field::Rgb(0), "255") && accepts(Field::Hsl(0), "360"));
        for (field, text) in [(Field::Hex, "26A6"), (Field::Alpha, "101"), (Field::Rgb(1), ""), (Field::Hsl(1), "x")] {
            assert!(!accepts(field, text), "{field:?} {text}");
        }
    }
}
