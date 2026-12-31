//! GCodeViewer::render_legend and SequentialView::GCodeWindow.
use super::*;
use egui::{FontFamily, FontId, Id, Pos2, Sense, Stroke, StrokeKind, Vec2, WidgetInfo, WidgetType};

const PANEL: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 204);
const INK: Color32 = Color32::from_gray(242);
/// An 18 pixel font of ImGui, which counts from the ascent to the descent of the letters.
pub(super) const TEXT: f32 = 18. / 1.172;
const ROW: f32 = 24.;
const TEAL: Color32 = Color32::from_rgb(0, 150, 136);
const OPTION_NAMES: [&str; 9] = [
    "Travel",
    "Wipe",
    "Retract",
    "Unretract",
    "Seams",
    "Filament changes",
    "Color Change",
    "Pause Print",
    "Custom G-code",
];

/// The width that the choice of views needs.
const NARROWEST: f32 = 312.;

fn overlay() -> egui::Frame {
    egui::Frame::new().fill(PANEL).corner_radius(8)
}

fn style(ui: &mut Ui) {
    ui.style_mut().override_font_id = Some(FontId::proportional(TEXT));
    ui.visuals_mut().override_text_color = Some(INK);
    ui.visuals_mut().widgets.active.fg_stroke.color = INK;
    ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::from_black_alpha(76);
    ui.visuals_mut().widgets.hovered.weak_bg_fill = Color32::from_gray(84);
    ui.visuals_mut().widgets.active.weak_bg_fill = TEAL;
    ui.visuals_mut().indent_has_left_vline = false;
    ui.visuals_mut().window_fill = Color32::from_gray(42);
    ui.visuals_mut().extreme_bg_color = Color32::from_black_alpha(122);
    let widgets = &mut ui.visuals_mut().widgets;
    (widgets.inactive.bg_fill, widgets.inactive.corner_radius) = (Color32::from_gray(107), 5.into());
    for state in [&mut widgets.hovered, &mut widgets.active] {
        (state.bg_fill, state.corner_radius) = (Color32::from_gray(237), 5.into());
    }
    ui.spacing_mut().item_spacing = vec2(8., 4.);
    ui.spacing_mut().indent = 12.;
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.foreground_color = false;
    scroll.bar_width = 9.;
    scroll.bar_inner_margin = 3.;
    scroll.bar_outer_margin = 3.;
}

fn bold(ui: &Ui) -> FontId {
    let family = FontFamily::Name("bold".into());
    let known = ui.fonts(|f| f.definitions().families.contains_key(&family));
    FontId::new(TEXT, if known { family } else { FontFamily::Proportional })
}

pub fn duration(seconds: f32) -> String {
    if seconds > 0. && seconds < 1. {
        return "<1s".into();
    }
    let seconds = seconds as u64;
    let seconds = if seconds >= 3600 { seconds + 30 } else { seconds };
    let [d, h, m, s] = [seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60];
    match (d, h, m) {
        (1.., _, _) => format!("{d}d{h}h{m}m"),
        (_, 1.., _) => format!("{h}h{m}m"),
        (_, _, 1..) => format!("{m}m{s}s"),
        _ => format!("{s}s"),
    }
}

fn percent(t: f32, total: f32) -> String {
    let ratio = t / total.max(f32::EPSILON);
    if ratio == 0. {
        "0".into()
    } else if ratio <= 0.001 {
        "<0.1".into()
    } else {
        format!("{:.1}", 100. * ratio)
    }
}

fn count(mut n: usize) -> String {
    for suffix in ["K", "M", "B", "T", "P", "E"] {
        if n < 1_000 {
            break;
        }
        if n < 1_000_000 || suffix == "E" {
            let tenths = n / 100 % 10;
            return if tenths == 0 {
                format!("{}{suffix}", n / 1000)
            } else {
                format!("{}.{tenths}{suffix}", n / 1000)
            };
        }
        n /= 1000;
    }
    n.to_string()
}

fn distance(mm: f64, inches: bool) -> String {
    if inches {
        format!("{:.2}in", mm / 25.4)
    } else if mm >= 1000. {
        format!("{:.2}m", mm / 1000.)
    } else {
        format!("{mm:.0}mm")
    }
}

fn icon_button(ui: &mut Ui, image: Option<&egui::Image<'static>>, glyph: &str, label: String) -> bool {
    let button = image.map_or_else(|| Button::new(glyph), |image| Button::image(image.clone()));
    let r = ui.add_sized(vec2(20., 24.), button.frame(false));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
    r.on_hover_text(label).clicked()
}

struct Row {
    cells: [String; 5],
    color: Rgb,
    slot: usize,
    option: bool,
}

impl Row {
    fn paint(&self, ui: &mut Ui, x: [f32; 6], on: &mut bool, icon: Option<&egui::Image<'static>>) {
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW - 4.), Sense::click());
        let p = ui.painter();
        let [red, green, blue] = self.color;
        if response.hovered() {
            let frame =
                Rect::from_x_y_ranges(r.left() + 10.0..=r.left() + x[5] + 20., r.y_range()).expand2(vec2(0., 1.));
            p.rect_stroke(frame, 0., Stroke::new(1., TEAL), egui::StrokeKind::Inside);
        }
        if x[0] > 12. {
            let square = Rect::from_center_size(r.left_center() + vec2(18., 0.), Vec2::splat(10.));
            p.rect_filled(square, 0., Color32::from_rgb(red, green, blue));
        }
        for (col, text) in self.cells.iter().enumerate() {
            p.text(r.left_center() + vec2(x[col], 0.), Align2::LEFT_CENTER, text, FontId::proportional(TEXT), INK);
        }
        let center = r.left_center() + vec2(x[5] + 9., 0.);
        if let Some(icon) = icon {
            icon.paint_at(ui, Rect::from_center_size(center, vec2(18., 16.)));
        } else {
            let color = if *on { TEAL } else { Color32::from_gray(130) };
            p.add(egui::Shape::ellipse_stroke(center, vec2(8., 5.), Stroke::new(1., color)));
            p.circle_filled(center, 2.5, color);
            if !*on {
                p.line_segment([center - vec2(7., 6.), center + vec2(7., 6.)], Stroke::new(1., color));
            }
        }
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), *on, &self.cells[0]));
        if response.clicked() {
            *on = !*on;
        }
    }
}

fn line_rows(p: &Preview, mode: usize, inches: bool, tr: &dyn Fn(&str) -> String) -> Vec<Row> {
    let total = p.estimated_seconds(mode);
    let mut rows = Vec::new();
    for (i, role) in ROLE_NAMES.iter().enumerate() {
        if p.used_roles[i] {
            let t = p.roles[i][mode];
            let (m, g) = p.material[i];
            rows.push(Row {
                cells: [
                    tr(role),
                    if t > 0. { duration(t) } else { String::new() },
                    percent(t, total),
                    metres(m, inches, ""),
                    weight(g, inches),
                ],
                color: ROLE_COLORS[i],
                slot: i,
                option: false,
            });
        }
    }
    rows.extend(option_rows(p, mode, inches, tr));
    rows
}

fn option_rows<'a>(
    p: &'a Preview,
    mode: usize,
    inches: bool,
    tr: &'a dyn Fn(&str) -> String,
) -> impl Iterator<Item = Row> + 'a {
    let total = p.estimated_seconds(mode);
    (0..OPTIONS.len()).filter(|&i| p.used_options[i]).map(move |i| {
        let stats = p.option_stats[i];
        let t = if i == 0 { p.travel[mode] } else { stats.time[mode] };
        let [usage, moves] = if matches!(i, 5..=8) {
            [count(stats.count), String::new()]
        } else {
            [distance(stats.distance.into(), inches), count(stats.count)]
        };
        Row {
            cells: [
                tr(OPTION_NAMES[i]),
                if t > 0. { duration(t) } else { String::new() },
                percent(t, total),
                usage,
                moves,
            ],
            color: OPTION_COLORS[i],
            slot: i,
            option: true,
        }
    })
}

/// Rows under titles, their cells one or two lines high, with a rule below the titles.
struct Table {
    titles: Vec<String>,
    rows: Vec<(Option<Rgb>, Vec<String>)>,
    /// More words that the first column has room for.
    names: Vec<String>,
    /// The last row adds up the others.
    total: bool,
    layout: Layout,
}
#[derive(PartialEq)]
enum Layout {
    Filaments,
    Tools,
    Commands,
}
impl Table {
    fn columns(&self, ui: &Ui) -> Vec<f32> {
        // The original measures bold titles as if they were not.
        let size = |text: &str| regular(ui, text);
        let mut x = vec![32.];
        if self.layout == Layout::Commands {
            let words = self.titles.iter().take(1).chain(&self.names);
            let wide = words.map(|t| size(t)).fold(0., f32::max) + 20.;
            return vec![12., wide, wide * 1.5, wide * 1.5 + 60.];
        }
        for col in 0..self.titles.len() {
            let cells = self.rows.iter().filter_map(|(_, cells)| cells.get(col));
            let name = col == 0 && self.layout == Layout::Filaments;
            let width = cells.filter(|_| !name).chain([&self.titles[col]]).map(|text| size(text)).fold(0., f32::max);
            let next = if name { width + 30. } else { x[col] + width + 12. };
            // `calculate_offsets` spreads few columns over the window. One more holds the eyes.
            let even = (col + 1) as f32 * NARROWEST / (self.titles.len() + 1) as f32;
            x.push(if self.layout == Layout::Filaments { next.max(even) } else { next });
        }
        x
    }
    fn width(&self, ui: &Ui) -> f32 {
        self.columns(ui).last().copied().unwrap_or_default()
    }
    fn show(&self, ui: &mut Ui) {
        let x = self.columns(ui);
        title(
            ui,
            self.titles.iter().zip(&x).enumerate().map(|(i, (t, &x))| (t.as_str(), if i == 0 { 12. } else { x })),
        );
        for (i, (color, cells)) in self.rows.iter().enumerate() {
            if self.total && i + 1 == self.rows.len() {
                let y = ui.cursor().top() - 2.;
                let line = ui.max_rect().x_range().shrink(12.);
                ui.painter().hline(line, y, ui.visuals().widgets.noninteractive.bg_stroke);
                ui.add_space(2.);
            }
            let lines = cells.iter().map(|text| text.lines().count()).max().unwrap_or(1);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), (ROW - 4.) * lines as f32), Sense::hover());
            if let &Some([red, green, blue]) = color {
                let place = Rect::from_center_size(r.left_top() + vec2(18., (ROW - 4.) / 2.), Vec2::splat(10.));
                ui.painter().rect_filled(place, 0., Color32::from_rgb(red, green, blue));
            }
            for (col, text) in cells.iter().enumerate() {
                let left = if col == 0 && color.is_none() { 12. } else { x[col] };
                let at = r.left_top() + vec2(left, 1.);
                ui.painter().text(at, Align2::LEFT_TOP, text, FontId::proportional(TEXT), INK);
            }
        }
    }
}

fn regular(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(TEXT), INK).size().x
}

/// Titles at their places over a rule.
fn title<'a>(ui: &mut Ui, texts: impl Iterator<Item = (&'a str, f32)>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 17.), Sense::hover());
    for (text, x) in texts {
        ui.painter().text(r.left_center() + vec2(x, 0.), Align2::LEFT_CENTER, text, bold(ui), INK);
    }
    ui.add(egui::Separator::default().spacing(0.));
    ui.add_space(-1.);
}

/// `format_compact_weight`
pub fn weight(grams: f64, inches: bool) -> String {
    match grams.abs() {
        _ if inches => format!("{:.2} oz", grams / 28.34952),
        1e6.. => format!("{:.2}t", grams / 1e6),
        1e3.. => format!("{:.2}kg", grams / 1e3),
        _ => format!("{grams:.2}g"),
    }
}
fn metres(m: f64, inches: bool, gap: &str) -> String {
    if inches { format!("{:.2}{gap}in", m * 1000. / 25.4) } else { format!("{m:.2}{gap}m") }
}

fn sum(p: &Preview, columns: std::ops::Range<usize>) -> [f64; 2] {
    let amounts = p.usage.values().flat_map(|row| &row.amounts[columns.clone()]);
    amounts.fold([0., 0.], |[m, g], [a, b]| [m + a, g + b])
}

/// What each filament is used for, in the Filament view.
fn filament_table(p: &Preview, inches: bool, tr: &dyn Fn(&str) -> String) -> Table {
    let used = [0, 1, 2, 3].map(|i| p.usage.values().any(|row| row.amounts[i][0] != 0.));
    let more = used[1..].contains(&true);
    let amount = |[m, g]: [f64; 2], gap: &str| format!("{}{gap}{}", metres(m, inches, " "), weight(g, inches));
    let line = |amounts: [[f64; 2]; 4]| {
        let mut cells = vec![];
        for (amounts, _) in amounts.into_iter().zip(used).filter(|(_, used)| *used) {
            cells.push(amount(amounts, if more { "\n" } else { "    " }));
        }
        if more {
            cells.push(amount(amounts.into_iter().fold([0., 0.], |[m, g], [a, b]| [m + a, g + b]), "\n"));
        }
        cells
    };
    let mut titles = vec![tr("Filament")];
    titles.extend(
        ["Model", "Support", "Flushed", "Tower"].iter().zip(used).filter(|(_, used)| *used).map(|(t, _)| tr(t)),
    );
    if more {
        titles.push(tr("Total"));
    }
    let mut rows = vec![];
    for (&tool, row) in &p.usage {
        let color = p.colors.get(tool).map(|&[r, g, b, _]| [r, g, b]);
        rows.push((color.or(Some([0; 3])), [vec![(tool + 1).to_string()], line(row.amounts)].concat()));
    }
    let total = rows.len() > 1;
    if total {
        rows.push((None, [vec![tr("Total")], line([0, 1, 2, 3].map(|i| sum(p, i..i + 1)))].concat()));
    }
    Table { titles, rows, names: vec![], total, layout: Layout::Filaments }
}

fn tool_table(p: &Preview, inches: bool, tr: &dyn Fn(&str) -> String) -> Table {
    let row = |(&tool, row): (&usize, &FilamentUsage)| {
        let color = p.tools.get(tool).map(|&[r, g, b, _]| [r, g, b]);
        let [m, g] = row.amounts[0];
        let amount = format!("{} {}", metres(m, inches, " "), weight(g, inches));
        (color.or(Some([0; 3])), vec![format!("{} {}", tr("Extruder"), tool + 1), amount])
    };
    Table {
        titles: vec![tr("Filament"), tr("Usage")],
        rows: p.usage.iter().map(row).collect(),
        names: vec![],
        total: false,
        layout: Layout::Tools,
    }
}

/// The commands at layers of this plate.
fn command_table(p: &Preview, tr: &dyn Fn(&str) -> String) -> Table {
    let row = |(&layer, tick): (&usize, &Tick)| {
        let kind = match tick.kind {
            Command::PausePrint => "Pause",
            Command::Template => "Template",
            Command::ToolChange => "Tool Change",
            Command::Custom => "Custom",
            _ => "Unknown",
        };
        let before = p.layers.get(..layer).unwrap_or_default().iter().map(|l| l.time[0]).sum();
        (None, vec![tr(kind), (layer + 1).to_string(), duration(before)])
    };
    let titles = ["Custom G-code", "Layer", "Time"].map(tr).to_vec();
    let names = ["Pause", "Template", "Tool Change", "Custom", "Unknown"].map(tr).to_vec();
    Table { titles, rows: p.ticks.iter().map(row).collect(), names, total: false, layout: Layout::Commands }
}

fn pairs(ui: &mut Ui, id: &str, rows: &[(String, String)]) {
    ui.indent(id, |ui| {
        for (label, value) in rows {
            ui.horizontal(|ui| {
                ui.label(format!("{label}:"));
                ui.label(value);
            });
        }
    });
}

impl Controls {
    pub(super) fn legend(
        &mut self,
        ui: &Ui,
        p: &Preview,
        rect: Rect,
        anchor: Pos2,
        range: &ColorRange,
        tr: &dyn Fn(&str) -> String,
    ) -> Rect {
        if p.estimated_seconds(1) <= 0. {
            self.settings.stealth = false;
        }
        let view = self.settings.view;
        let feature = view == View::FeatureType;
        let mode = usize::from(self.settings.stealth);
        let rows = match view {
            View::FeatureType => line_rows(p, mode, self.inches, tr),
            View::ColorPrint => option_rows(p, mode, self.inches, tr).collect(),
            // The other views color travel too.
            View::Speed | View::ActualSpeed | View::Acceleration | View::Jerk => {
                option_rows(p, mode, self.inches, tr).filter(|row| row.slot == 0).collect()
            }
            _ => vec![],
        };
        let headers = [tr("Line Type"), tr("Time"), "%".into(), tr("Usage")];
        let mut x = [32., 0., 0., 0., 0., 0.];
        let table = match view {
            View::ColorPrint => Some(filament_table(p, self.inches, tr)),
            View::Tool => Some(tool_table(p, self.inches, tr)),
            _ => None,
        };
        let commands = command_table(p, tr);
        // The width of the choice of views, or of the widest row.
        let mut width = NARROWEST;
        if feature {
            // The rows of the options have no say in the width of the first columns, except the travel.
            let wide = |col: usize| {
                let shown = |r: &&Row| !r.option || r.slot == 0 && col > 1;
                let cells = rows.iter().filter(shown).map(|r| r.cells[col].as_str());
                let title = [headers[0].as_str(), &headers[1], &headers[2], "", ""][col];
                cells.chain([title]).map(|text| regular(ui, text)).fold(0., f32::max)
            };
            let mut at = wide(0) + 14. + 30.;
            for (col, x) in x.iter_mut().enumerate().skip(1) {
                *x = at.max(col as f32 * width / 6.);
                if col < 5 {
                    at += wide(col) + if col == 4 { 9. } else { 12. };
                }
            }
            width = x[5] + 28.;
        } else {
            width = table.iter().chain([&commands]).map(|t| t.width(ui) - 3.).fold(width, f32::max);
            // The eyes stand below the end of the choice.
            x[5] = if width == NARROWEST { width - 29. } else { width - 22. };
        }
        let height = (0.75 * rect.height()).max(80.);
        // The bar for scrolling makes the panel wider.
        let bar = Id::new("the legend scrolls");
        let scrolls = ui.data(|d| d.get_temp(bar).unwrap_or(false));
        let mut beside = if scrolls { 15. } else { 0. };
        if scrolls && !feature && width == NARROWEST {
            // Nothing but the choice of views sets the width, and it leaves room for the bar on its side too.
            beside -= 1.;
        }
        width = width.min((anchor.x - rect.left() - 6.).max(255.) - beside);
        x[5] = x[5].min(width - 22.);
        let result = Area::new("Legend".into())
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(anchor)
            .default_size(vec2(width + beside, height))
            .movable(false)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                style(ui);
                overlay().show(ui, |ui| {
                    ui.set_width(width + beside);
                    ui.set_max_height(height);
                    let visibility = egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded;
                    let area = egui::ScrollArea::vertical().scroll_bar_visibility(visibility).max_height(height);
                    let area = area.show(ui, |ui| {
                        ui.set_width(width);
                        ui.add_space(8.);
                        ui.horizontal(|ui| {
                            ui.add_space(8.);
                            let fold = usize::from(self.collapsed);
                            if icon_button(
                                ui,
                                self.icons[fold].as_ref(),
                                if self.collapsed { "⌄" } else { "⌃" },
                                "Legend".into(),
                            ) {
                                self.collapsed = !self.collapsed;
                            }
                            if icon_button(ui, self.icons[2].as_ref(), "‹/›", tr("G-code")) {
                                self.show_text = !self.show_text;
                            }
                            self.view_choice(ui, (width - 57.).min(240.), tr);
                        });
                        if self.collapsed {
                            return;
                        }
                        ui.add_space(8.5);
                        if feature {
                            title(ui, headers.iter().map(String::as_str).zip([12., x[1], x[2], x[3]]));
                            self.rows(ui, &rows, x);
                        } else if let Some(table) = &table {
                            table.show(ui);
                        } else if view != View::Summary {
                            let (name, digits) = range_style(view);
                            title(ui, std::iter::once((tr(name).as_str(), 12.)));
                            ui.add_space(1.);
                            for (value, [red, green, blue]) in range.legend().into_iter().rev() {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(ui.available_width(), ROW - 4.), Sense::hover());
                                let square = Rect::from_center_size(r.left_center() + vec2(18., 0.), Vec2::splat(10.));
                                ui.painter().rect_filled(square, 0., Color32::from_rgb(red, green, blue));
                                let (at, text) = (r.left_center() + vec2(32., 0.), format!("{value:.digits$}"));
                                ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(TEXT), INK);
                            }
                        }
                        let cost = (tr("Cost"), format!("{:.2}", p.total_cost()));
                        if view == View::ColorPrint {
                            let changes = [
                                (tr("Filament change times"), count(p.changes[0] as usize)),
                                (tr("Tool changes"), count(p.changes[1] as usize)),
                                cost,
                            ];
                            pairs(ui, "changes", &changes);
                        } else if view == View::Summary {
                            let [m, g] = sum(p, 0..4);
                            let total = format!("{} / {}", metres(m, self.inches, " "), weight(g, self.inches));
                            let time = duration(p.estimated_seconds(mode));
                            pairs(ui, "summary", &[(tr("Total"), total), cost, (tr("Total time"), time)]);
                        } else if !feature && !rows.is_empty() {
                            self.options(ui, &rows, x, tr);
                        }
                        if let Some(ids) = self.ids.as_ref().filter(|_| matches!(view, View::FeatureType | View::Tool))
                        {
                            ui.add_space(8.);
                            title(ui, std::iter::once((tr("Settings").as_str(), 12.)));
                            let rows: Vec<_> = ids.iter().map(|(label, name)| (tr(label), name.clone())).collect();
                            pairs(ui, "settings", &rows);
                        }
                        if !commands.rows.is_empty() {
                            ui.add_space(10.);
                            commands.show(ui);
                        }
                        self.estimation(ui, p, mode, feature, tr);
                        if view == View::ColorPrint {
                            self.options(ui, &rows, x, tr);
                        }
                        ui.add_space(3.);
                    });
                    let needed = area.content_size.y > area.inner_rect.height() + 0.5;
                    if needed != scrolls {
                        ui.data_mut(|d| d.insert_temp(bar, needed));
                        ui.ctx().request_repaint();
                    }
                });
            });
        result.response.rect
    }

    /// The options of a view that shows no numbers for them.
    fn options(&mut self, ui: &mut Ui, rows: &[Row], x: [f32; 6], tr: &dyn Fn(&str) -> String) {
        // The views of speeds have no colour beside their one option.
        let plain = self.settings.view != View::ColorPrint;
        ui.add_space(5.5);
        title(ui, std::iter::once((tr("Options").as_str(), 12.)));
        for row in rows {
            let row = Row { cells: [row.cells[0].clone(), "".into(), "".into(), "".into(), "".into()], ..*row };
            let x = if plain { [12., x[1], x[2], x[3], x[4], x[5]] } else { x };
            self.rows(ui, &[row], x);
        }
    }

    fn view_choice(&mut self, ui: &mut Ui, width: f32, tr: &dyn Fn(&str) -> String) {
        let label = tr(VIEWS_MENU.iter().find(|x| x.0 == self.settings.view).map_or("Tool", |x| x.1));
        let (r, response) = ui.allocate_exact_size(vec2(width, 24.), Sense::click());
        let p = ui.painter().with_clip_rect(r);
        p.rect_filled(r, 3., Color32::from_black_alpha(76));
        let center = r.left_center() + vec2(12., 0.);
        let chevron = [vec2(-5., -2.), vec2(0., 1.5), vec2(5., -2.)].map(|d| center + d);
        p.add(egui::Shape::line(chevron.to_vec(), Stroke::new(1., INK)));
        p.text(r.left_center() + vec2(27., 0.), Align2::LEFT_CENTER, &label, FontId::proportional(TEXT), INK);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), &label));
        let frame =
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(10, 10, 10, 240)).inner_margin(vec2(8., 6.));
        egui::Popup::menu(&response).gap(0.).width(width).frame(frame).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for &(view, label) in VIEWS_MENU {
                let (r, item) = ui.allocate_exact_size(vec2(width - 16., 22.), Sense::click());
                let on = self.settings.view == view;
                let border = if item.hovered() { Stroke::new(1., TEAL) } else { Stroke::NONE };
                let fill = if on { TEAL } else { Color32::TRANSPARENT };
                ui.painter().rect(r, 0., fill, border, egui::StrokeKind::Inside);
                let label = tr(label);
                ui.painter().text(
                    r.left_center() + vec2(20., 0.),
                    Align2::LEFT_CENTER,
                    &label,
                    FontId::proportional(TEXT),
                    INK,
                );
                item.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, &label));
                if item.clicked() {
                    self.settings.view = view;
                    self.collapsed = false;
                    if view == View::FeatureType {
                        self.settings.roles = [true; 20];
                    }
                    ui.close();
                }
            }
        });
    }

    fn rows(&mut self, ui: &mut Ui, rows: &[Row], x: [f32; 6]) {
        for row in rows {
            let on = if row.option { &mut self.settings.options[row.slot] } else { &mut self.settings.roles[row.slot] };
            row.paint(ui, x, on, self.icons[if *on { 3 } else { 4 }].as_ref());
        }
    }

    fn estimation(&mut self, ui: &mut Ui, p: &Preview, mode: usize, feature: bool, tr: &dyn Fn(&str) -> String) {
        let total = p.estimated_seconds(mode);
        let prepare = p.prepare[mode];
        let mut name = tr(if feature { "Total estimation" } else { "Time Estimation" });
        // One time is enough when both modes take equally long.
        let both = p.estimated_seconds(1) > 0. && duration(p.estimated_seconds(0)) != duration(p.estimated_seconds(1));
        if mode == 0 && both {
            name.push_str(&format!(" [{}]", tr("Normal mode")));
        }
        ui.add_space(match self.settings.view {
            View::Summary => 10.,
            View::ColorPrint if p.ticks.is_empty() => 10.,
            View::ColorPrint => 9.,
            _ => 11.,
        });
        title(ui, std::iter::once((name.as_str(), 12.)));
        ui.add_space(1.);
        let mut rows = vec![];
        if feature {
            let amount = |[m, g]: [f64; 2]| [metres(m, self.inches, " "), format!("  {}", weight(g, self.inches))];
            rows.push(("Total Filament", amount(sum(p, 0..4))));
            rows.push(("Model Filament", amount(sum(p, 0..1))));
            rows.push(("Cost", [format!("{:.2}", p.total_cost()), String::new()]));
        }
        if prepare != 0. {
            rows.push(("Prepare time", [duration(prepare), String::new()]));
        }
        rows.push(("Model printing time", [duration(total - prepare), String::new()]));
        rows.push(("Total time", [duration(total), String::new()]));
        let size = |text: String| ui.painter().layout_no_wrap(text, FontId::proportional(TEXT), INK).size().x;
        // The original leaves the colons out here.
        let values = 22. + rows.iter().map(|row| size(tr(row.0))).fold(0., f32::max);
        for (label, [value, more]) in rows {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
            let text = |x: f32, text: String| {
                let at = r.left_center() + vec2(x, 0.);
                ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(TEXT), INK)
            };
            text(12., format!("{}:", tr(label)));
            let end = text(values, value).right();
            text(end - r.left() + 8., more);
        }
        if both {
            ui.indent("totals", |ui| {
                if ui.button(tr(if mode == 0 { "Show stealth mode" } else { "Show normal mode" })).clicked() {
                    self.settings.stealth = !self.settings.stealth;
                }
            });
        }
    }
}

fn range_style(view: View) -> (&'static str, usize) {
    match view {
        View::Speed => ("Speed (mm/s)", 0),
        View::ActualSpeed => ("Actual Speed (mm/s)", 0),
        View::Acceleration => ("Acceleration (mm/s²)", 0),
        View::Jerk => ("Jerk (mm/s)", 1),
        View::Height => ("Layer height (mm)", 2),
        View::Width => ("Line width (mm)", 2),
        View::VolumetricFlowRate => ("Volumetric flow rate (mm³/s)", 2),
        View::ActualVolumetricFlowRate => ("Actual volumetric flow rate (mm³/s)", 2),
        View::LayerTimeLinear => ("Layer Time", 1),
        View::LayerTimeLogarithmic => ("Layer Time (log)", 1),
        View::FanSpeed => ("Fan speed (%)", 0),
        View::Temperature => ("Temperature (℃)", 0),
        View::PressureAdvance => ("Pressure Advance", 3),
        _ => ("", 0),
    }
}

pub(super) fn gcode_window(ui: &Ui, p: &Preview, selected: usize, anchor: Pos2, canvas: Rect) {
    use egui::text::LayoutJob;
    const GAP: f32 = 22.;
    let top = anchor.y + 4.;
    let height = (canvas.bottom() - 72. - top).max(0.);
    let count = (((height - 12.) / GAP) as usize).min(p.lines.len());
    if count == 0 {
        return;
    }
    let start = selected.saturating_sub(1 + count / 2).min(p.lines.len() - count);
    let end = start + count;
    let digits = end.to_string().len();
    let mut lines = Vec::with_capacity(count);
    let mut width = 0_f32;
    for (i, raw) in p.lines[start..end].iter().enumerate() {
        let raw = if let Some((cut, _)) = raw.char_indices().nth(55) {
            format!("{}...", &raw[..raw.char_indices().nth(52).map_or(cut, |(i, _)| i)])
        } else {
            raw.to_owned()
        };
        let (code, comment) = raw.find(';').map_or((raw.as_str(), ""), |at| raw.split_at(at));
        let (command, parameters) = code.split_once(' ').map_or((code, ""), |(cmd, _)| (cmd, &code[cmd.len()..]));
        let mut job = LayoutJob::default();
        for (s, c) in [
            (&format!("{:>digits$}  ", start + i + 1)[..], Color32::from_rgb(255, 127, 0)),
            (command, Color32::from_rgb(204, 204, 0)),
            (parameters, Color32::WHITE),
            (comment, Color32::from_gray(179)),
        ] {
            job.append(s, 0., egui::TextFormat { font_id: FontId::proportional(TEXT), color: c, ..Default::default() });
        }
        let line = ui.fonts_mut(|f| f.layout_job(job));
        width = width.max(line.size().x + 16.);
        lines.push(line);
    }
    let width = width.min(canvas.width());
    Area::new("G-code".into()).fixed_pos(egui::pos2(anchor.x - width, top)).movable(false).constrain(false).show(
        ui.ctx(),
        |ui| {
            overlay().show(ui, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let paint = ui.painter().with_clip_rect(rect);
                let first = rect.center().y - lines.len() as f32 * GAP / 2.;
                for (i, line) in lines.into_iter().enumerate() {
                    let y = first + i as f32 * GAP;
                    let line_number = start + i + 1;
                    let r = Rect::from_min_size(egui::pos2(rect.left() + 4., y), vec2(rect.width() - 8., GAP));
                    let raw = &p.lines[line_number - 1];
                    let response = ui.interact(r, ui.id().with(line_number), Sense::hover());
                    response
                        .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{line_number} {raw}")));
                    response.on_hover_text(raw);
                    if line_number == selected {
                        paint.rect_stroke(r, 0., Stroke::new(1., Color32::from_rgb(193, 103, 55)), StrokeKind::Inside);
                    }
                    paint.galley(egui::pos2(rect.left() + 8., y + (GAP - line.size().y) / 2.), line, INK);
                }
            });
        },
    );
}
