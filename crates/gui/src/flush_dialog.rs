//! "Flushing volumes for filament change" (`WipingDialog` and `resources/web/flush/WipingDialog.html`).
//! The table shows the stored volumes times the multiplier of the nozzle.
use crate::App;
use crate::controls::{self, ComboBox, Modal};
use crate::filaments::recalculate;
use crate::look::{self, Look};
use eframe::egui::*;
use orca_config::Value;
use orca_config::flush::{FlushVolumes, MAX_FLUSH_VOLUME, parse_color4};

/// The page calls the text of 12 pixels.
const SMALL: f32 = 12.3;
const ROW: f32 = 27.;
/// The largest multiplier of `WipingDialog`.
const MOST: f64 = 3.;

/// What the dialog edits: the physical filaments only, since mixed ones are never flushed.
#[derive(Clone, Default)]
struct Draft {
    slots: Vec<usize>,
    /// One square matrix for each nozzle, as stored.
    raw: Vec<Vec<f64>>,
    shown: Vec<Vec<f64>>,
    usual: Vec<Vec<f64>>,
    multipliers: Vec<f64>,
    multiplier: String,
    least: Vec<i32>,
    nozzle: usize,
}

fn shown(raw: f64, multiplier: f64) -> f64 {
    (raw * multiplier).round().clamp(0., f64::from(MAX_FLUSH_VOLUME))
}

impl Draft {
    fn part(full: &[f64], n: usize, slots: &[usize]) -> Vec<f64> {
        slots.iter().flat_map(|&i| slots.iter().map(move |&j| full.get(i * n + j).copied().unwrap_or(0.))).collect()
    }
    fn show_nozzle(&mut self) {
        let k = self.multipliers[self.nozzle];
        let n = self.slots.len();
        let raw = &self.raw[self.nozzle];
        self.shown[self.nozzle] = (0..n * n).map(|i| if i / n == i % n { 0. } else { shown(raw[i], k) }).collect();
        self.multiplier = k.to_string();
    }
    /// A typed cell: the volume it stands for is stored.
    fn set(&mut self, cell: usize, text: &str) {
        let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
        let value = digits.parse().map_or(0., |v: f64| v.min(f64::from(MAX_FLUSH_VOLUME)));
        let k = self.multipliers[self.nozzle];
        self.raw[self.nozzle][cell] = if k == 0. { 0. } else { (value / k).round() };
        self.shown[self.nozzle][cell] = value;
    }
    fn set_multiplier(&mut self, value: f64) {
        let value = if value.is_nan() { 1. } else { value.clamp(0., MOST) };
        self.multipliers[self.nozzle] = value;
        let typed = std::mem::take(&mut self.multiplier);
        self.show_nozzle();
        if typed.parse() == Ok(value) || typed.is_empty() || typed.ends_with('.') && value.fract() == 0. {
            self.multiplier = typed;
        }
    }
    /// The full matrices with the edited volumes, none above what its multiplier allows.
    fn stored(&self, mut full: Vec<f64>) -> Vec<f64> {
        let n = (full.len() / self.raw.len().max(1)).isqrt();
        for (nozzle, raw) in self.raw.iter().enumerate() {
            let most = f64::from(MAX_FLUSH_VOLUME) / self.multipliers[nozzle];
            for (i, &from) in self.slots.iter().enumerate() {
                for (j, &to) in self.slots.iter().enumerate() {
                    if let Some(v) = full.get_mut(nozzle * n * n + from * n + to) {
                        *v = raw[i * self.slots.len() + j].clamp(0., most);
                    }
                }
            }
        }
        full
    }
}

impl App {
    fn flush_draft(&self) -> Option<Draft> {
        let b = self.settings.bundle.as_ref()?;
        let c = &self.editor.scene.config;
        let n = b.filament_names.len();
        let matrix = b.project_config.floats("flush_volumes_matrix")?;
        if n == 0 || matrix.is_empty() || matrix.len() % (n * n) != 0 {
            return None;
        }
        let nozzles = matrix.len() / (n * n);
        let mut multipliers = b.project_config.floats("flush_multiplier").unwrap_or_default().to_vec();
        multipliers.resize(nozzles, 1.);
        let mut usual = matrix.to_vec();
        recalculate(&self.root, c, b.project_config.strings("filament_colour").unwrap_or_default(), &mut usual);
        let slots: Vec<usize> = (0..n).filter(|&i| !b.is_mixed_filament(i)).collect();
        let parts = |full: &[f64]| full.chunks_exact(n * n).map(|m| Draft::part(m, n, &slots)).collect::<Vec<_>>();
        let least = |nozzle: usize| {
            let dataset = c.ints("nozzle_flush_dataset").and_then(|v| v.get(nozzle)).copied().unwrap_or_default();
            let measured = FlushVolumes::new(&self.root, dataset).measured_min().unwrap_or(i32::MAX);
            c.min_flush_volumes(nozzle).into_iter().min().unwrap_or(0).min(measured)
        };
        let mut draft = Draft {
            raw: parts(matrix),
            usual: parts(&usual),
            shown: vec![Vec::new(); nozzles],
            least: (0..nozzles).map(least).collect(),
            slots,
            multipliers,
            multiplier: String::new(),
            nozzle: 0,
        };
        for nozzle in (0..nozzles).rev() {
            draft.nozzle = nozzle;
            draft.show_nozzle();
        }
        Some(draft)
    }

    pub fn flush_dialog(&mut self, ctx: &Context) {
        let id = Id::new("pending flush");
        if !self.settings.profiles.flush {
            return;
        }
        let Some(mut d) = ctx.data_mut(|d| d.get_temp::<Draft>(id)).or_else(|| self.flush_draft()) else {
            self.settings.profiles.flush = false;
            return;
        };
        let mut answer = None;
        let modal = Modal::new(Id::new("flush")).margin(0).show(ctx, |ui| {
            controls::title(ui, self.cat.tr("Flushing volumes for filament change"));
            self.flush_page(ui, &mut d, &mut answer);
        });
        if modal.should_close() {
            answer = Some(false);
        }
        let Some(save) = answer else {
            ctx.data_mut(|data| data.insert_temp(id, d));
            return;
        };
        self.settings.profiles.flush = false;
        ctx.data_mut(|data| data.remove::<Draft>(id));
        let Some(b) = self.settings.bundle.as_mut().filter(|_| save) else { return };
        let full = b.project_config.floats("flush_volumes_matrix").unwrap_or_default().to_vec();
        b.project_config.insert("flush_volumes_matrix", Value::Floats(d.stored(full)));
        b.project_config.insert("flush_multiplier", Value::Floats(d.multipliers));
        if let Err(e) = self.refresh_profiles() {
            self.message = e.to_string();
        }
    }

    fn flush_page(&mut self, ui: &mut Ui, d: &mut Draft, answer: &mut Option<bool>) {
        let look = Look::of(ui);
        let n = d.slots.len();
        let screen = ui.ctx().content_rect().size();
        let side = |cell: f32, most: f32| ((n as f32 + 1.) * cell + 2.).min(most);
        let size = vec2(
            (side(60., 1000.) + 98.).min(screen.x - 40.).max(350.),
            (side(25., 500.) + 325.).min(screen.y - 60.).max(450.),
        );
        let (page, _) = ui.allocate_exact_size(size, Sense::hover());
        let (left, right) = (page.left() + 21., page.right() - 21.);
        let line = |ui: &Ui, words: &str, size: f32, colour: Color32| {
            ui.painter().layout(words.into(), FontId::proportional(size), colour, right - left - 20.)
        };
        let at = |ui: &Ui, y: f32, words: &str, colour: Color32| {
            let galley = line(ui, words, SMALL, colour);
            let place = pos2(left, page.top() + y - galley.size().y / 2.);
            let rect = Rect::from_min_size(place, galley.size());
            ui.painter().galley(place, galley, colour);
            ui.interact(rect, ui.id().with(words), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, words));
        };

        let tip = self.cat.tr("Orca would re-calculate your flushing volumes everytime the filaments color changed or filaments changed. You could disable the auto-calculate in Orca Slicer > Preferences");
        let mut job = text::LayoutJob::single_section(
            tip.to_owned(),
            TextFormat { line_height: Some(17.), ..TextFormat::simple(FontId::proportional(SMALL), look.text) },
        );
        job.wrap.max_width = right - left - 20.;
        let tip = ui.painter().layout_job(job);
        let back = Rect::from_min_max(pos2(left, page.top() + 20.), pos2(right, page.top() + 40. + tip.size().y));
        ui.painter().rect_filled(back, 0., look.pick(0xEEEEEE, 0x4C4C55));
        ui.painter().galley(back.min + vec2(10., 9.), tip, look.text);

        let words = self.cat.tr("Re-calculate");
        let font = FontId::proportional(TEXT_13);
        let width = ui.painter().layout_no_wrap(words.into(), font.clone(), Color32::WHITE).size().x + 22.;
        let pill = Rect::from_min_size(pos2(left, back.bottom() + 10.), vec2(width, 24.));
        let again = ui.interact(pill, ui.id().with("again"), Sense::click());
        again.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words));
        let (fill, ink, _) = look.choice_button(true, true, again.hovered(), false);
        ui.painter().rect_filled(pill, 12., fill);
        ui.painter().text(pill.center(), Align2::CENTER_CENTER, words, font, ink);
        if again.clicked() {
            self.flush_again(d);
        }
        // The page keeps the arrow of the nozzle choice when there is one nozzle only.
        let beside = pos2(pill.right() + 23., pill.center().y);
        if d.raw.len() < 2 {
            look::chevron(ui.painter(), beside, Color32::from_rgb(0x7C, 0x82, 0x82));
        } else {
            let names = self.tool_heads(&self.editor.scene.config).map_or_else(
                || ["Left Nozzle", "Right Nozzle"].map(|n| self.cat.tr(n).to_owned()),
                |names| names.map(|n| self.cat.tr(&n).to_owned()),
            );
            let place = Rect::from_min_size(pos2(pill.right() + 10., pill.top() - 2.), vec2(130., 28.));
            let mut now = d.nozzle.min(1);
            let chosen = ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                ComboBox::from_id_salt("flush nozzle").width(120.).show_index(ui, &mut now, 2, |i| names[i].clone())
            });
            if chosen.inner.changed() {
                d.nozzle = now;
                d.show_nozzle();
            }
        }

        let table = Rect::from_min_max(pos2(left, pill.bottom() + 10.), pos2(right, page.bottom() - 151.));
        let red = self.flush_table(ui, table, d);

        let ink = look.text;
        at(ui, size.y - 132., self.cat.tr("Flushing volume (mm³) for each filament pair."), ink);
        let range = self.cat.tr("Suggestion: Flushing Volume in range [%d, %d]");
        let range = range.replacen("%d", &d.least[d.nozzle].to_string(), 1).replacen("%d", "900", 1);
        at(ui, size.y - 111., &range, if red { look.pick(0xFF0000, 0xF44336) } else { ink });

        let label = line(ui, self.cat.tr("Multiplier"), SMALL, ink);
        let y = page.bottom() - 82.;
        let field = Rect::from_min_size(pos2(left + label.size().x + 4., y - 11.), vec2(60., 22.));
        ui.painter().galley(pos2(left, y - label.size().y / 2.), label, ink);
        ui.painter().rect_stroke(field, 4., Stroke::new(1., look.line), StrokeKind::Inside);
        let k = d.multipliers[d.nozzle];
        let colour = if k == 1. { ink } else { ORANGE };
        let edit = TextEdit::singleline(&mut d.multiplier).frame(false).text_color(colour);
        let typed = ui.put(field.with_max_x(field.right() - 18.).shrink2(vec2(4., 1.)), edit);
        typed.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, self.cat.tr("Multiplier")));
        let step = arrows(ui, field);
        if step != 0 {
            d.multiplier.clear();
            d.set_multiplier(((k + 0.1 * f64::from(step)) * 100.).round() / 100.);
        } else if typed.changed() {
            d.set_multiplier(d.multiplier.parse().unwrap_or(f64::NAN));
        }
        let note = self.cat.tr("The multiplier should be in range [%.2f, %.2f].");
        let note = note.replacen("%.2f", "0", 1).replacen("%.2f", "3", 1);
        at(ui, size.y - 58., &note, look.pick(0x666666, 0x818183));

        for (i, (words, save)) in [("OK", true), ("Cancel", false)].into_iter().enumerate() {
            let words = self.cat.tr(words);
            let x = page.center().x + if i == 0 { -81.5 } else { 7.5 };
            let rect = Rect::from_min_size(pos2(x, page.bottom() - 44.), vec2(74., 32.));
            let r = ui.interact(rect, ui.id().with(("answer", i)), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, words));
            let (fill, ink, _) = look.choice_button(true, save, r.hovered(), r.has_focus());
            ui.painter().rect_filled(rect, 4., fill);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, FontId::proportional(look::TEXT), ink);
            if r.clicked() {
                *answer = Some(save);
            }
        }
    }

    /// "Re-calculate": the usual volumes for the nozzle that is shown.
    fn flush_again(&mut self, d: &mut Draft) {
        d.raw[d.nozzle].clone_from(&d.usual[d.nozzle]);
        d.show_nozzle();
    }

    /// The square of volumes. True if one is outside the range.
    fn flush_table(&mut self, ui: &mut Ui, place: Rect, d: &mut Draft) -> bool {
        let look = Look::of(ui);
        let n = d.slots.len();
        let grid = Stroke::new(1., look.pick(0xCCCCCC, 0x555555));
        let shade = look.pick(0xEEEEEE, 0x4C4C55);
        ui.painter().rect_stroke(place, 0., grid, StrokeKind::Inside);
        let inner = place.shrink(1.);
        let first = (inner.width() * 4. / (4. + 3. * n as f32)).max(55.).floor();
        let other = ((inner.width() - first) / n.max(1) as f32).max(42.);
        let colours = self.settings.bundle.as_ref().and_then(|b| b.project_config.strings("filament_colour"));
        let colours: Vec<[u8; 4]> =
            d.slots.iter().map(|&i| parse_color4(colours.and_then(|c| c.get(i)).map_or("", String::as_str))).collect();
        let corner = self.cat.tr("from/to").to_owned();
        let mut red = false;
        let mut typed = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
        ScrollArea::both().id_salt("flush table").auto_shrink(false).show(&mut child, |ui| {
            let size = vec2(first + n as f32 * other, (n as f32 + 1.) * ROW);
            let (all, _) = ui.allocate_exact_size(size, Sense::hover());
            let cell = |row: usize, column: usize| {
                let x = if column == 0 { 0. } else { first + (column - 1) as f32 * other };
                let width = if column == 0 { first } else { other };
                Rect::from_min_size(all.min + vec2(x, row as f32 * ROW), vec2(width, ROW))
            };
            let chip = |ui: &Ui, at: Rect, slot: usize| {
                let [r, g, b, _] = colours[slot];
                let back = Rect::from_center_size(at.center(), Vec2::splat(16.));
                let edge = Stroke::new(1., Color32::from_gray(0x99));
                ui.painter().rect(back, 4., Color32::from_rgb(r, g, b), edge, StrokeKind::Inside);
                let light = 0.299 * f32::from(r) + 0.587 * f32::from(g) + 0.114 * f32::from(b) > 127.5;
                let ink = if light { Color32::BLACK } else { Color32::WHITE };
                let number = (slot + 1).to_string();
                ui.painter().text(back.center(), Align2::CENTER_CENTER, number, look::bold(ui, 10.), ink);
            };
            for row in 0..=n {
                for column in 0..=n {
                    let at = cell(row, column);
                    let fill = if row == 0 || column == 0 || row % 2 == 1 { shade } else { look.panel };
                    ui.painter().rect_filled(at, 0., fill);
                    ui.painter().rect_stroke(at.expand(0.5), 0., grid, StrokeKind::Middle);
                    match (row, column) {
                        (0, 0) => {
                            let font = look::bold(ui, SMALL);
                            ui.painter().text(at.center(), Align2::CENTER_CENTER, &corner, font, look.text);
                        }
                        (0, j) => chip(ui, at, j - 1),
                        (i, 0) => chip(ui, at, i - 1),
                        (i, j) => {
                            let k = (i - 1) * n + (j - 1);
                            let value = d.shown[d.nozzle][k];
                            let usual = (d.usual[d.nozzle][k] * d.multipliers[d.nozzle]).round();
                            let off = value < f64::from(d.least[d.nozzle]) || value > f64::from(MAX_FLUSH_VOLUME);
                            let colour = if i == j {
                                look.text
                            } else if off {
                                red = true;
                                Color32::RED
                            } else if value != usual {
                                ORANGE
                            } else {
                                look.text
                            };
                            let mut words = value.to_string();
                            let edit = TextEdit::singleline(&mut words)
                                .id_salt(("flush cell", d.nozzle, k))
                                .frame(false)
                                .horizontal_align(Align::Center)
                                .vertical_align(Align::Center)
                                .text_color(colour)
                                .interactive(i != j);
                            let r = ui.put(at.shrink(3.), edit);
                            let name = format!("{i} → {j}");
                            r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, i != j, &name));
                            if r.changed() {
                                typed = Some((k, words));
                            }
                        }
                    }
                }
            }
        });
        if let Some((cell, words)) = typed {
            d.set(cell, &words);
        }
        red
    }
}

const TEXT_13: f32 = 13.3;
const ORANGE: Color32 = Color32::from_rgb(255, 165, 0);

/// The two small arrows of a number field, at its right. The step that was clicked.
fn arrows(ui: &mut Ui, field: Rect) -> i32 {
    let look = Look::of(ui);
    let mut clicked = 0;
    for (step, name) in [(1, "+"), (-1, "-")] {
        let center = pos2(field.right() - 9., field.center().y - 4.5 * step as f32);
        let r = ui.interact(Rect::from_center_size(center, vec2(16., 9.)), ui.id().with(name), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        let ink = if r.hovered() { look::TEAL } else { look.text };
        let points = [vec2(-3.5, 1.5), vec2(0., -2.), vec2(3.5, 1.5)].map(|v| center + v * vec2(1., step as f32));
        ui.painter().add(Shape::convex_polygon(points.to_vec(), ink, Stroke::NONE));
        if r.clicked() {
            clicked = step;
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::Draft;

    fn draft(multiplier: f64) -> Draft {
        let mut d = Draft {
            slots: vec![0, 2],
            raw: vec![vec![0., 280., 300., 0.]],
            shown: vec![Vec::new()],
            usual: vec![vec![0., 280., 300., 0.]],
            multipliers: vec![multiplier],
            least: vec![26],
            ..Draft::default()
        };
        d.show_nozzle();
        d
    }

    #[test]
    fn the_table_shows_volumes_times_the_multiplier_and_stores_them_without_it() {
        let mut d = draft(0.3);
        assert_eq!((d.shown[0].clone(), d.multiplier.as_str()), (vec![0., 84., 90., 0.], "0.3"));
        d.set(1, "30");
        assert_eq!((d.raw[0][1], d.shown[0][1]), (100., 30.));
        d.set(2, "abc");
        assert_eq!(d.raw[0][2], 0.);
        d.set_multiplier(5.);
        assert_eq!((d.multipliers[0], d.shown[0][1]), (3., 300.));
    }

    #[test]
    fn ok_stores_the_physical_volumes_and_keeps_those_of_mixed_filaments() {
        let mut d = draft(2.);
        d.raw[0][1] = 15_000.;
        let full = d.stored((1..=9).map(f64::from).collect());
        // Filament 2 of 3 is mixed; nothing is above 20000 after the multiplier.
        assert_eq!(full, [0., 2., 10_000., 4., 5., 6., 300., 8., 0.]);
    }
}
