//! GLCanvas3D plate toolbar and GCodeViewer::render_all_plates_stats.
use super::*;
use orca_gcode_viewer::widget::{duration, weight};
use std::collections::BTreeMap;

/// `IMToolbarItem::SliceState`, with the percentage of a plate that is being sliced.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Unsliced,
    Slicing(u32),
    Sliced,
    Failed,
}
impl State {
    /// `fits`: no object hangs over the edge and no check refuses the plate. `valid`: it has a result.
    pub fn of(empty: bool, fits: bool, valid: bool, percent: Option<u32>) -> Self {
        match (valid, empty, fits) {
            (true, false, true) => Self::Sliced,
            (true, ..) | (false, false, false) => Self::Failed,
            _ => percent.map_or(Self::Unsliced, Self::Slicing),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    pub id: usize,
    pub empty: bool,
    pub state: State,
}
/// The item for all plates.
#[derive(Debug, PartialEq)]
pub struct All {
    pub state: State,
    done: usize,
    of: usize,
    /// The number that "Slicing" names, and how much of the bar is filled.
    current: usize,
    bar: f32,
}
impl All {
    /// The item appears when more than one plate has objects.
    pub fn new(items: &[Item]) -> Option<Self> {
        let used = || items.iter().filter(|item| !item.empty);
        let of = used().count();
        if of < 2 {
            return None;
        }
        let done = used().filter(|item| item.state == State::Sliced).count();
        let state = if items.iter().any(|item| item.state == State::Failed) {
            State::Failed
        } else if done == 0 {
            State::Unsliced
        } else if done == of {
            State::Sliced
        } else {
            State::Slicing(0)
        };
        let slicing = items.iter().rev().find_map(|item| match item.state {
            State::Slicing(percent) => Some((item.id, percent)),
            _ => None,
        });
        let (current, percent) = slicing.unwrap_or((1, 0));
        let bar = (done as f32 + percent.min(100) as f32 / 100.) / of as f32;
        Some(Self { state, done, of, current, bar })
    }
    /// The two lines under the icon.
    pub fn texts(&self, running: bool, tr: &dyn Fn(&str) -> String) -> [String; 2] {
        let count = || format!("{} / {}", self.done, self.of);
        match self.state {
            State::Failed => [tr("Failed"), count()],
            State::Sliced => [tr("All Plates"), tr("Stats")],
            _ if running => [format!("{}: {}", tr("Slicing"), self.current), count()],
            _ => [tr("Slice all"), count()],
        }
    }
}
/// `GCodeViewer::render_all_plates_stats`
#[derive(Debug, PartialEq)]
pub struct Statistics {
    pub titles: Vec<&'static str>,
    /// Filaments by number from zero, with the cells after their number.
    pub rows: Vec<(usize, Vec<String>)>,
    pub time: String,
    pub cost: String,
}
impl Statistics {
    pub fn new<'a>(cards: impl Iterator<Item = &'a Card>, mode: usize, inches: bool, time_cost: f64) -> Self {
        let mut cards = cards.peekable();
        let properties = cards.peek().map(|card| card.properties.as_slice()).unwrap_or_default();
        let mut total = BTreeMap::<usize, [f64; 4]>::new();
        let (mut seconds, mut cost) = (0_f32, 0_f32);
        for card in cards {
            seconds += card.seconds[mode];
            let plate_cost = card.cost + time_cost * f64::from(card.seconds[0]) / 3600.;
            cost = (f64::from(cost) + plate_cost) as f32;
            for (&tool, volumes) in &card.volumes {
                for (sum, volume) in total.entry(tool).or_default().iter_mut().zip(volumes) {
                    *sum += volume;
                }
            }
        }
        // The original converts summed tool volumes using the first plate's material properties.
        let length = if inches { 1. / 25.4 } else { 0.001 };
        let amounts: Vec<_> = total
            .into_iter()
            .filter_map(|(tool, volumes)| {
                let [diameter, density] = *properties.get(tool)?;
                let area = std::f64::consts::PI * (0.5 * f64::from(diameter)).powi(2);
                (area > 0.).then(|| {
                    (tool, volumes.map(|volume| [length * volume / area, volume * f64::from(density) * 0.001]))
                })
            })
            .collect();
        let used = [0, 1, 2, 3].map(|i| amounts.iter().any(|(_, row)| row[i] != [0., 0.]));
        let more = used[1..].contains(&true);
        let mut titles = vec!["Filament"];
        titles
            .extend(["Model", "Support", "Flushed", "Tower"].into_iter().zip(used).filter_map(|(t, u)| u.then_some(t)));
        if more {
            titles.push("Total");
        }
        let gap = if more { "\n" } else { "    " };
        let unit = if inches { "in" } else { "m" };
        let cell = |[m, g]: [f64; 2]| format!("{m:.2} {unit}{gap}{}", weight(g, inches));
        let rows = amounts
            .into_iter()
            .map(|(tool, row)| {
                let mut cells: Vec<_> = row.into_iter().zip(used).filter(|(_, u)| *u).map(|(a, _)| cell(a)).collect();
                if more {
                    cells.push(cell(
                        row.into_iter()
                            .fold([0_f32, 0_f32], |[m, g], [a, b]| {
                                [(f64::from(m) + a) as f32, (f64::from(g) + b) as f32]
                            })
                            .map(f64::from),
                    ));
                }
                (tool, cells)
            })
            .collect();
        Self { titles, rows, time: duration(seconds), cost: format!("{cost:.2}") }
    }
}

#[derive(Clone, Default)]
pub struct Card {
    paths: Vec<[Pos2; 2]>,
    model: Option<ColorImage>,
    texture: Option<TextureHandle>,
    volumes: BTreeMap<usize, [f64; 4]>,
    properties: Vec<[f32; 2]>,
    colors: Vec<[u8; 4]>,
    pub has_moves: bool,
    seconds: [f32; 2],
    cost: f64,
}
impl Card {
    pub fn from_preview(data: &Preview) -> Self {
        let paths = data
            .vertices
            .windows(2)
            .step_by((data.vertices.len() / 1600).max(1))
            .filter(|v| v[0].kind == Kind::Extrude && v[1].kind == Kind::Extrude)
            .map(|v| [0, 1].map(|i| pos2(v[i].position[0], -v[i].position[1])))
            .collect();
        Self {
            paths,
            volumes: data.usage.iter().map(|(&tool, usage)| (tool, usage.volumes)).collect(),
            properties: data.filament_properties.clone(),
            colors: data.colors.clone(),
            has_moves: !data.vertices.is_empty(),
            seconds: [0, 1].map(|mode| data.estimated_seconds(mode)),
            cost: data.material_cost.unwrap_or_else(|| data.total_cost()),
            ..Default::default()
        }
    }
    pub fn with_model(mut self, scene: &scene::Scene, id: usize) -> Self {
        use orca_project::thumbnails::{Scene, View};
        let mut objects = Scene::default();
        let plate = &scene.plates.plates[id - 1];
        for (o, i) in plate.instances().filter(|&instance| plate.contain_instance_totally(instance)) {
            objects.add(&scene.model.objects[o], i, &scene.config, false);
        }
        let bed = plate.get_build_volume(false);
        let picture = objects.render(128, 128, View::Plate, [bed.min, bed.max]);
        let rgba: Vec<_> = picture.pixels.chunks_exact(128 * 4).rev().flatten().copied().collect();
        self.model = Some(ColorImage::from_rgba_unmultiplied([128, 128], &rgba));
        self.paths.clear();
        self
    }
    fn paint(&mut self, ui: &Ui, r: Rect) {
        if let Some(image) = self.model.take() {
            self.texture = Some(ui.ctx().load_texture("Plate thumbnail", image, TextureOptions::LINEAR));
        }
        if let Some(tex) = &self.texture {
            Image::new(tex).paint_at(ui, r);
            return;
        }
        if self.paths.is_empty() {
            return;
        }
        let mut bounds = Rect::NOTHING;
        for &p in self.paths.iter().flatten() {
            bounds.extend_with(p);
        }
        let scale = (r.width() - 18.) / bounds.width().max(bounds.height()).max(1.);
        for path in &self.paths {
            ui.painter().line_segment(path.map(|p| r.center() + (p - bounds.center()) * scale), Stroke::new(1., TEAL));
        }
    }
}
const TEAL: Color32 = Color32::from_rgb(0, 150, 136);
const TEAL_HOVER: Color32 = Color32::from_rgb(38, 166, 154);
const RED: Color32 = Color32::from_rgb(225, 74, 74);
/// The side of a picture and of the whole button around it.
const PICTURE: f32 = 100.;
const BUTTON: f32 = 110.;

struct Colors {
    dark: bool,
    window: Color32,
    text: Color32,
    hover: Color32,
    orca: Color32,
    orca_hover: Color32,
    background: Color32,
    dim: Color32,
}
impl Colors {
    fn new(dark: bool) -> Self {
        let pick = |a, b| if dark { a } else { b };
        Self {
            dark,
            window: pick(Color32::from_rgba_unmultiplied(33, 33, 38, 128), Color32::from_white_alpha(179)),
            text: Color32::from_gray(if dark { 230 } else { 77 }),
            hover: Color32::from_rgba_unmultiplied(171, 171, 171, if dark { 153 } else { 255 }),
            orca: pick(Color32::from_rgb(0, 103, 91), TEAL),
            orca_hover: pick(Color32::from_rgb(0, 129, 114), TEAL_HOVER),
            background: pick(Color32::from_white_alpha(10), Color32::from_black_alpha(10)),
            dim: pick(Color32::from_rgba_unmultiplied(30, 30, 30, 100), Color32::from_black_alpha(50)),
        }
    }
}
/// What the strip is drawn from.
pub struct Strip<'a> {
    pub items: &'a [Item],
    /// The number of the selected plate.
    pub plate: usize,
    pub running: bool,
    pub navigator: bool,
    /// Stats, idle, slicing and failed.
    pub icons: &'a [Option<Image<'static>>; 4],
    pub cat: &'a orca_i18n::Language,
}
impl Strip<'_> {
    fn tr(&self, text: &str) -> String {
        self.cat.tr(text).to_owned()
    }
    fn all_button(&self, ui: &mut Ui, all: &All, selected: bool, c: &Colors) -> Response {
        let (r, response) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
        let failed = all.state == State::Failed;
        let border = match (selected, response.hovered()) {
            (true, true) => TEAL_HOVER,
            (true, false) => TEAL,
            (false, true) if !failed => c.hover,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_stroke(r, 5., Stroke::new(2., border), StrokeKind::Inside);
        let picture = r.shrink(5.);
        let icon = match all.state {
            State::Sliced => 0,
            State::Failed => 3,
            _ if self.running => 2,
            _ => 1,
        };
        if let Some(icon) = &self.icons[icon] {
            icon.clone().fit_to_exact_size(picture.size()).paint_at(ui, picture);
        }
        ui.painter().rect_filled(picture, 1., c.background);
        let bar = Rect::from_min_size(picture.min + vec2(4., PICTURE - 9.), vec2(PICTURE - 8., 5.));
        match all.state {
            State::Sliced => {}
            State::Failed => {
                ui.painter().rect_filled(bar, 2.5, RED);
            }
            _ => {
                ui.painter().rect_filled(bar, 2.5, Color32::from_gray(128));
                let done = Rect::from_min_size(bar.min, vec2(bar.width() * all.bar, bar.height()));
                ui.painter().rect_filled(done, 2.5, TEAL);
            }
        }
        let [top, bottom] = all.texts(self.running, &|s| self.tr(s));
        let at = pos2(picture.center().x, picture.min.y + 0.6 * PICTURE);
        for (i, text) in [&top, &bottom].into_iter().enumerate() {
            let at = at + vec2(0., 15. * i as f32);
            ui.painter().text(at, Align2::CENTER_TOP, text, FontId::proportional(13.), c.text);
        }
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, format!("{top} {bottom}"))
        });
        response
    }
    fn plate_button(&self, ui: &mut Ui, item: Item, card: Option<&mut Card>, selected: bool, c: &Colors) -> Response {
        let (r, response) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
        let picture = r.shrink(5.);
        if let Some(card) = card {
            card.paint(ui, picture);
        }
        let hovered = response.hovered();
        let border = match (selected, hovered) {
            (true, true) => TEAL_HOVER,
            (true, false) => TEAL,
            (false, true) => c.hover,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_stroke(r, 5., Stroke::new(2., border), StrokeKind::Inside);
        let painter = ui.painter();
        let white = |light: Color32| if c.dark { c.text } else { light };
        match item.state {
            _ if item.empty => {
                painter.rect_filled(picture, 1., c.dim);
            }
            State::Unsliced => {
                painter.rect_filled(picture, 1., c.dim);
                let (fill, color) = if self.running {
                    (c.window, white(Color32::from_gray(77)))
                } else {
                    (if hovered { c.orca_hover } else { c.orca }, white(Color32::WHITE))
                };
                badge(ui, picture, self.tr("Slice"), fill, color);
            }
            State::Slicing(percent) => {
                painter.rect_filled(picture, 1., c.background);
                // The shade uncovers the plate from the bottom to the top, as it is printed.
                let mut rest = picture;
                rest.max.y -= picture.height() * percent.min(100) as f32 / 100.;
                painter.rect_filled(rest, 1., c.dim);
                badge(ui, picture, format!("{percent}%"), c.window, c.text);
            }
            State::Failed => {
                painter.rect_filled(picture, 1., Color32::from_rgba_unmultiplied(64, 1, 1, 64));
                let center = picture.center() - vec2(0., 9.);
                let mark = if c.dark { Color32::from_rgb(60, 44, 48) } else { Color32::from_rgb(202, 186, 186) };
                painter.circle_filled(center, 14., RED);
                painter.rect_filled(Rect::from_min_max(center - vec2(2., 10.), center + vec2(2., 4.)), 2., mark);
                painter.circle_filled(center + vec2(0., 8.), 2., mark);
                let fill = if hovered { Color32::from_rgb(239, 88, 88) } else { RED };
                badge(ui, picture, self.tr("Review"), fill, white(Color32::WHITE));
            }
            State::Sliced => {
                painter.rect_filled(picture, 1., c.background);
            }
        }
        ui.painter().text(picture.min + vec2(4., 2.), Align2::LEFT_TOP, item.id, FontId::proportional(16.), c.text);
        response.widget_info(|| {
            let name = format!("{} {}", self.tr("Select Plate"), item.id);
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, name)
        });
        response
    }
}
/// The label in the lower right corner of a plate.
fn badge(ui: &Ui, picture: Rect, text: String, fill: Color32, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text, FontId::proportional(13.), color);
    let pad = vec2(8., 1.);
    let end = picture.max - Vec2::splat(4.);
    let r = Rect::from_min_max(end - galley.size() - pad * 2., end);
    ui.painter().rect_filled(r, r.height() / 2., fill);
    ui.painter().galley(r.min + pad, galley, color);
}

/// What a click on the strip asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    All,
    Plate(usize),
}
impl Tab {
    pub fn plate_list(&mut self, ui: &Ui, rect: Rect, strip: Strip) -> Option<Click> {
        if strip.items.is_empty() {
            return None;
        }
        let c = Colors::new(ui.visuals().dark_mode);
        let mut click = None;
        let all = All::new(strip.items);
        if all.as_ref().is_none_or(|all| all.state == State::Failed) {
            self.all = false;
        }
        let id = Id::new("Select Plate");
        let hovered = ui.ctx().memory(|m| m.area_rect(id)).is_some_and(|area| {
            ui.ctx().pointer_interact_pos().is_some_and(|pos| area.expand2(vec2(14., 0.)).contains(pos))
        });
        Area::new(id).fixed_pos(rect.left_top() + vec2(5., 24.)).movable(false).show(ui.ctx(), |ui| {
            Frame::new().fill(c.window).inner_margin(8.).corner_radius(14).show(ui, |ui| {
                let navigator_space = if strip.navigator { 133. } else { 101. };
                let height = (rect.height() - 24. - navigator_space - 16.).max(0.);
                ui.set_max_height(height);
                ui.set_max_width(BUTTON + 14.);
                ui.spacing_mut().item_spacing = Vec2::splat(4.);
                ui.spacing_mut().scroll = egui::style::ScrollStyle {
                    bar_width: 14.,
                    bar_inner_margin: 0.,
                    ..egui::style::ScrollStyle::solid()
                };
                let grab = Color32::from_rgba_unmultiplied(196, 196, 196, if c.dark { 153 } else { 255 });
                let visuals = ui.visuals_mut();
                visuals.extreme_bg_color = Color32::TRANSPARENT;
                visuals.widgets.inactive.bg_fill = grab;
                visuals.widgets.active.bg_fill = grab;
                visuals.widgets.hovered.bg_fill = grab;
                // The scroll bar shows only while the pointer is over the strip.
                let bar = if hovered {
                    egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                } else {
                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden
                };
                ScrollArea::vertical().max_height(height).scroll_bar_visibility(bar).show(ui, |ui| {
                    if let Some(all) = &all {
                        let failed = all.state == State::Failed;
                        if strip.all_button(ui, all, self.all && !failed, &c).clicked() && !failed && !strip.running {
                            click = Some(Click::All);
                        }
                    }
                    for &item in strip.items {
                        let selected = !(self.all && all.is_some()) && item.id == strip.plate;
                        let card = self.cards.get_mut(&item.id);
                        if strip.plate_button(ui, item, card, selected, &c).clicked() {
                            click = Some(Click::Plate(item.id));
                        }
                    }
                });
            });
        });
        click
    }
    /// The window of the original has no title bar: choosing a plate closes it.
    pub fn statistics(&self, ui: &Ui, rect: Rect, config: &orca_config::DynamicConfig, cat: &orca_i18n::Language) {
        let tr = |s: &str| cat.tr(s).to_owned();
        let stats = Statistics::new(
            self.cards.values().filter(|card| card.has_moves),
            usize::from(self.controls.settings.stealth),
            self.controls.inches,
            config.float("time_cost").unwrap_or_default(),
        );
        let colors = config.strings("filament_colour").unwrap_or_default();
        let preview_colors = self.cards.values().rfind(|card| card.has_moves).map(|card| card.colors.as_slice());
        // `WindowMinSize`, 340 at a font of 15, with the font of 18 of the original's canvas.
        const WIDTH: f32 = 408.;
        let ink = Color32::from_gray(242);
        let regular = FontId::proportional(15.);
        let bold = crate::look::bold(ui, 15.);
        egui::Window::new(tr("Statistics of All Plates"))
            .id(Id::new("Statistics of All Plates"))
            .title_bar(false)
            .resizable(false)
            .movable(false)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(rect.center())
            .frame(
                Frame::new()
                    .fill(Color32::from_rgba_premultiplied(20, 20, 20, 204))
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(0, 10)),
            )
            .show(ui.ctx(), |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let layout = |ui: &Ui, text: &str, font: &FontId| {
                    ui.painter().layout_no_wrap(text.to_owned(), font.clone(), ink)
                };
                let titles: Vec<_> = stats.titles.iter().map(|t| layout(ui, &tr(t), &bold)).collect();
                let rows: Vec<_> = stats
                    .rows
                    .iter()
                    .map(|(tool, cells)| {
                        let number = layout(ui, &(tool + 1).to_string(), &regular);
                        let cells: Vec<_> = cells.iter().map(|cell| layout(ui, cell, &regular)).collect();
                        (*tool, number, cells)
                    })
                    .collect();
                // `calculate_offsets`: every column has at least an equal share of the window.
                let share = WIDTH / titles.len() as f32;
                let mut columns = vec![12.];
                let mut after = 0.;
                let mut width = WIDTH;
                for i in 1..titles.len() {
                    after += if i == 1 {
                        titles[0].size().x + 3. * 8.
                    } else {
                        let widest = rows.iter().filter_map(|row| Some(row.2.get(i - 2)?.size().x));
                        widest.fold(titles[i - 1].size().x, f32::max) + 8.
                    };
                    columns.push(f32::max(after, i as f32 * share));
                }
                for (_, _, cells) in &rows {
                    for (cell, x) in cells.iter().zip(&columns[1..]) {
                        width = width.max(x + cell.size().x + 8.);
                    }
                }
                let line = |ui: &mut Ui, height: f32| ui.allocate_exact_size(vec2(width, height), Sense::hover()).0;
                let separator = |ui: &mut Ui| {
                    let r = line(ui, 7.);
                    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1., Color32::from_white_alpha(153)));
                };
                let r = line(ui, 18.);
                for (title, x) in titles.into_iter().zip(&columns) {
                    ui.painter().galley(r.min + vec2(*x, 0.), title, ink);
                }
                separator(ui);
                for (tool, number, cells) in rows {
                    let height = cells.iter().map(|c| c.size().y).fold(number.size().y, f32::max);
                    let r = line(ui, height + 2.);
                    let swatch = Rect::from_min_size(r.min + vec2(13., 4.), Vec2::splat(11.));
                    let rgba = colors
                        .get(tool)
                        .and_then(|c| Color32::from_hex(c).ok())
                        .map(|color| color.to_srgba_unmultiplied())
                        .or_else(|| preview_colors.and_then(|colors| colors.get(tool).copied()))
                        .unwrap_or([255; 4]);
                    paint_swatch(ui, swatch, rgba);
                    ui.painter().galley(r.min + vec2(32., 0.), number, ink);
                    for (cell, x) in cells.into_iter().zip(&columns[1..]) {
                        ui.painter().galley(r.min + vec2(*x, 0.), cell, ink);
                    }
                }
                let r = line(ui, 27.);
                ui.painter().galley(r.min + vec2(12., 9.), layout(ui, &tr("Total estimation"), &bold), ink);
                separator(ui);
                for (name, value) in [("Total time", &stats.time), ("Total cost", &stats.cost)] {
                    let r = line(ui, 21.);
                    let name = layout(ui, &format!("{}:", tr(name)), &regular);
                    let x = 12. + name.size().x + 8.;
                    ui.painter().galley(r.min + vec2(12., 0.), name, ink);
                    ui.painter().galley(r.min + vec2(x, 0.), layout(ui, value, &regular), ink);
                }
            });
    }
}
/// `add_swatch`
fn paint_swatch(ui: &Ui, r: Rect, rgba: [u8; 4]) {
    let [red, green, blue, alpha] = rendered(rgba);
    if alpha < 255 {
        ui.painter().rect_filled(r, 0., Color32::WHITE);
        let cell = r.size() / 4.;
        for (i, j) in (0..4u8).flat_map(|i| (0..4u8).map(move |j| (i, j))).filter(|(i, j)| (i + j) % 2 == 1) {
            let at = r.min + vec2(cell.x * f32::from(i), cell.y * f32::from(j));
            ui.painter().rect_filled(Rect::from_min_size(at, cell), 0., Color32::from_gray(217));
        }
    }
    ui.painter().rect_filled(r, 0., Color32::from_rgba_unmultiplied(red, green, blue, alpha));
}
/// `adjust_color_for_rendering`: clear colours keep their hue, and black is lifted so that it shows.
fn rendered([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let alpha = (f32::from(a) / 255.).max(0.1);
    let byte = |x: f32| (x * 255.).round() as u8;
    if [r, g, b].iter().all(|&c| f32::from(c) / 255. < 0.2) {
        let grey = byte(0.2 + 0.3 * (1. - alpha));
        [grey, grey, grey, byte(alpha)]
    } else {
        [r, g, b, byte(alpha)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plate_states_and_batch_progress() {
        let state = State::of;
        assert_eq!(state(true, false, false, None), State::Unsliced);
        assert_eq!(state(false, true, false, None), State::Unsliced);
        assert_eq!(state(false, true, false, Some(42)), State::Slicing(42));
        assert_eq!(state(false, true, true, Some(100)), State::Sliced);
        assert_eq!(state(false, false, false, None), State::Failed);
        assert_eq!(state(false, false, true, None), State::Failed);
        assert_eq!(state(true, true, true, None), State::Failed);

        let plate = |id, empty, state| Item { id, empty, state };
        let empty = plate(3, true, State::Unsliced);
        let first = plate(1, false, State::Sliced);
        let second = |state| plate(2, false, state);
        let tr = str::to_owned;
        assert!(All::new(&[first, empty]).is_none());
        let all = All::new(&[first, second(State::Unsliced), empty]).unwrap();
        assert_eq!(all.texts(false, &tr), ["Slice all", "1 / 2"]);
        assert_eq!(all.bar, 0.5);
        let all = All::new(&[first, second(State::Slicing(50)), empty]).unwrap();
        assert_eq!(all.texts(true, &tr), ["Slicing: 2", "1 / 2"]);
        assert_eq!(all.bar, 0.75);
        let all = All::new(&[first, second(State::Sliced), empty]).unwrap();
        assert_eq!(all.texts(false, &tr), ["All Plates", "Stats"]);
        let all = All::new(&[first, second(State::Failed), empty]).unwrap();
        assert_eq!(all.texts(false, &tr), ["Failed", "1 / 2"]);
    }

    #[test]
    fn statistics_add_up_two_plates() {
        // The original converts 1.75 mm filament with density 1.24 after summing the volumes.
        let row = |model, flushed| [model, 0., flushed, 0.];
        let card = |volumes: &[(usize, [f64; 4])], seconds, cost| Card {
            volumes: volumes.iter().copied().collect(),
            properties: vec![[1.75, 1.24]; 2],
            seconds: [seconds, 0.],
            cost,
            ..Default::default()
        };
        let one = card(&[(0, row(1000., 0.))], 3599.7, 1.25);
        let mut two = card(&[(0, row(2000., 0.))], 29_700., 0.5);
        two.properties[0] = [2.85, 1.1];
        let plain = Statistics::new([&one, &two].into_iter(), 0, false, 0.);
        assert_eq!(plain.titles, ["Filament", "Model"]);
        assert_eq!(plain.rows, [(0, vec!["1.25 m    3.72g".to_owned()])]);
        assert_eq!([plain.time, plain.cost], ["9h15m", "1.75"]);
        let with_time_cost = Statistics::new([&one, &two].into_iter(), 0, false, 36.);
        assert_eq!(with_time_cost.cost, "334.75");

        let two = card(&[(0, row(2000., 500.)), (1, row(900_000., 0.))], 29_700., 0.5);
        let inches = Statistics::new([&one, &two].into_iter(), 0, true, 0.);
        assert_eq!(inches.titles, ["Filament", "Model", "Flushed", "Total"]);
        assert_eq!(inches.rows[0].1, ["49.10 in\n0.13 oz", "8.18 in\n0.02 oz", "57.29 in\n0.15 oz"]);
        assert_eq!(inches.rows[1].1, ["14731.36 in\n39.37 oz", "0.00 in\n0.00 oz", "14731.36 in\n39.37 oz"]);
    }
}
