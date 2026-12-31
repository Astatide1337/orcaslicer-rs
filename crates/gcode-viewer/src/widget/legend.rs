//! GCodeViewer::render_legend and SequentialView::GCodeWindow.
use super::*;
use egui::{FontFamily, FontId, Pos2, RichText, Sense, Stroke, StrokeKind, Vec2, WidgetInfo, WidgetType};

const PANEL: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 204);
const INK: Color32 = Color32::from_gray(242);
const TEXT: f32 = 16.;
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
    ui.visuals_mut().popup_shadow = egui::epaint::Shadow::NONE;
    ui.visuals_mut().window_fill = Color32::from_gray(42);
    ui.visuals_mut().extreme_bg_color = Color32::from_gray(31);
    ui.spacing_mut().item_spacing = vec2(8., 4.);
    ui.spacing_mut().indent = 12.;
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_width = 10.;
    scroll.bar_inner_margin = 2.;
    scroll.bar_outer_margin = 2.;
}

fn bold(ui: &Ui) -> FontId {
    let family = FontFamily::Name("bold".into());
    let known = ui.fonts(|f| f.definitions().families.contains_key(&family));
    FontId::new(TEXT, if known { family } else { FontFamily::Proportional })
}

fn duration(seconds: f32) -> String {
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

fn distance(mm: f64) -> String {
    if mm >= 1000. { format!("{:.2}m", mm / 1000.) } else { format!("{mm:.0}mm") }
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
        p.rect_filled(
            Rect::from_center_size(r.left_center() + vec2(18., 0.), Vec2::splat(10.)),
            0.,
            Color32::from_rgb(red, green, blue),
        );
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

fn line_rows(p: &Preview, mode: usize, tr: &dyn Fn(&str) -> String) -> Vec<Row> {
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
                    format!("{m:.2}m"),
                    format!("{g:.2}g"),
                ],
                color: ROLE_COLORS[i],
                slot: i,
                option: false,
            });
        }
    }
    rows.extend(option_rows(p, mode, tr));
    rows
}

fn option_rows<'a>(p: &'a Preview, mode: usize, tr: &'a dyn Fn(&str) -> String) -> impl Iterator<Item = Row> + 'a {
    let total = p.estimated_seconds(mode);
    (0..OPTIONS.len()).filter(|&i| p.used_options[i]).map(move |i| {
        let stats = p.option_stats[i];
        let t = if i == 0 { p.travel[mode] } else { stats.time[mode] };
        let [usage, moves] = if matches!(i, 5..=8) {
            [count(stats.count), String::new()]
        } else {
            [distance(stats.distance.into()), count(stats.count)]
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
        let feature = self.settings.view == View::FeatureType;
        let mode = usize::from(self.settings.stealth);
        let mut rows = if feature { line_rows(p, mode, tr) } else { option_rows(p, mode, tr).collect() };
        let headers = [tr("Line Type"), tr("Time"), "%".into(), tr("Usage")];
        let font = FontId::proportional(TEXT);
        let mut widths = [122_f32, 47., 30., 52., 37.];
        if feature {
            for cells in rows.iter().map(|r| r.cells.as_slice()).chain(std::iter::once(headers.as_slice())) {
                for (w, text) in widths.iter_mut().zip(cells) {
                    *w = w.max(ui.painter().layout_no_wrap(text.clone(), font.clone(), INK).size().x);
                }
            }
        }
        let mut x = [32., 0., 0., 0., 0., 0.];
        for (i, (width, gap)) in widths.into_iter().zip([5., 12., 12., 10., 5.]).enumerate() {
            x[i + 1] = x[i] + width + gap;
        }
        let height = (0.75 * rect.height()).max(80.);
        let width = (x[5] + 43.).min((anchor.x - rect.left() - 6.).max(255.));
        x[5] = x[5].min(width - 37.);
        let result = Area::new("Legend".into())
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(anchor)
            .default_size(vec2(width, height))
            .movable(false)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                style(ui);
                overlay().show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_max_height(height);
                    ui.add_space(6.);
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
                        self.view_choice(ui, (width - 72.).min(240.), tr);
                    });
                    if self.collapsed {
                        return;
                    }
                    ui.add_space(6.);
                    egui::ScrollArea::vertical()
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                        .max_height(height - 42.)
                        .show(ui, |ui| {
                            ui.set_width(width - 14.);
                            if feature {
                                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
                                for (header, offset) in headers.iter().zip([12., x[1], x[2], x[3]]) {
                                    ui.painter().text(
                                        r.left_center() + vec2(offset, 0.),
                                        Align2::LEFT_CENTER,
                                        header,
                                        bold(ui),
                                        INK,
                                    );
                                }
                                ui.separator();
                                self.rows(ui, &rows, x);
                            } else {
                                let (title, digits) = range_style(self.settings.view);
                                if !title.is_empty() {
                                    ui.indent("scale", |ui| {
                                        ui.strong(tr(title));
                                        for (value, color) in range.legend().into_iter().rev() {
                                            ui.horizontal(|ui| {
                                                swatch(ui, color);
                                                ui.label(format!("{value:.digits$}"));
                                            });
                                        }
                                    });
                                }
                            }
                            if matches!(self.settings.view, View::Summary | View::ColorPrint | View::Tool) {
                                ui.indent("filaments", |ui| {
                                    usage_table(ui, &p.usage, tr);
                                    let colors = if self.settings.view == View::Tool { &p.tools } else { &p.colors };
                                    for (i, &[r, g, b, _]) in colors.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            swatch(ui, [r, g, b]);
                                            ui.label(format!("{} {}", tr("Filament"), i + 1));
                                        });
                                    }
                                    ui.checkbox(&mut self.settings.translucent, tr("Translucent filaments"));
                                });
                            }
                            self.estimation(ui, p, mode, feature, tr);
                            ui.add_space(6.);
                            ui.indent("options", |ui| ui.label(RichText::new(tr("Options")).font(bold(ui))));
                            ui.separator();
                            if !feature {
                                for row in &mut rows {
                                    row.cells[1..].fill(String::new());
                                }
                                self.rows(ui, &rows, x);
                            }
                            ui.indent("visibility", |ui| {
                                if p.belt_tilt > 0. {
                                    let mut designed = !self.raw_belt;
                                    ui.checkbox(&mut designed, tr("Show as designed (B)"));
                                    self.raw_belt = !designed;
                                }
                                ui.checkbox(&mut self.settings.top_layer_only, tr("Scrub top layer only"));
                                ui.checkbox(&mut self.show_shells, tr("Shells"));
                                ui.checkbox(&mut self.show_marker, tr("Tool position"));
                                ui.checkbox(&mut self.show_text, tr("G-code"));
                            });
                        });
                });
            });
        result.response.rect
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
        egui::Popup::menu(&response).width(width).show(|ui| {
            for &(view, label) in VIEWS_MENU {
                if ui.selectable_value(&mut self.settings.view, view, tr(label)).clicked() {
                    self.collapsed = false;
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
        let mut title = tr(if feature { "Total estimation" } else { "Time Estimation" });
        if mode == 0 && p.estimated_seconds(1) > 0. {
            title.push_str(&format!(" [{}]", tr("Normal mode")));
        }
        ui.add_space(8.);
        ui.indent("estimation", |ui| ui.label(RichText::new(title).font(bold(ui))));
        ui.separator();
        ui.indent("totals", |ui| {
            egui::Grid::new("estimation rows").spacing(vec2(16., 4.)).show(ui, |ui| {
                if feature {
                    let [m, g] =
                        p.usage.values().flat_map(|row| row.amounts).fold([0., 0.], |[m, g], [a, b]| [m + a, g + b]);
                    let [model_m, model_g] =
                        p.usage.values().map(|row| row.amounts[0]).fold([0., 0.], |[m, g], [a, b]| [m + a, g + b]);
                    for (label, value) in [
                        ("Total Filament", format!("{m:.2} m    {g:.2}g")),
                        ("Model Filament", format!("{model_m:.2} m    {model_g:.2}g")),
                        ("Cost", format!("{:.2}", p.total_cost())),
                    ] {
                        ui.label(format!("{}:", tr(label)));
                        ui.label(value);
                        ui.end_row();
                    }
                }
                for (label, seconds) in
                    [("Prepare time", prepare), ("Model printing time", total - prepare), ("Total time", total)]
                {
                    if label == "Prepare time" && prepare == 0. {
                        continue;
                    }
                    ui.label(format!("{}:", tr(label)));
                    ui.label(duration(seconds));
                    ui.end_row();
                }
            });
            if p.estimated_seconds(1) > 0.
                && ui.button(tr(if mode == 0 { "Show stealth mode" } else { "Show normal mode" })).clicked()
            {
                self.settings.stealth = !self.settings.stealth;
            }
        });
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
