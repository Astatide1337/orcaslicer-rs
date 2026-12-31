//! The editor of `filament_ramming_parameters`: RammingDialog in WipeTowerDialog.cpp.
mod chart;
use crate::controls::Modal;
use crate::look::{self, Look};
use crate::release_dialogs::{confirmation_buttons, dialog_buttons, message_dialog, message_text};
use crate::{App, fields::Change, widgets::Edit};
use chart::{BOTTOM, Chart, HEIGHT, LEFT, SIDE, WIDTH};
use eframe::egui::*;

const WARNING: &str = "Ramming denotes the rapid extrusion just before a tool change in a single-extruder MM printer. Its purpose is to properly shape the end of the unloaded filament so it does not prevent insertion of the new filament and can itself be reinserted later. This phase is important and different materials can require different extrusion speeds to get the good shape. For this reason, the extrusion rates during ramming are adjustable.\n\nThis is an expert-level setting, incorrect adjustment will likely lead to jams, extruder wheel grinding into filament etc.";

pub struct Editor {
    change: Change,
    chart: Chart,
    warned: bool,
}
impl Editor {
    pub fn new(change: Change, text: &str) -> Self {
        Self { change, chart: Chart::new(text), warned: false }
    }
}
/// The original draws the chart with `em_unit` 12; its samples stay on the pixels of the unscaled chart.
const SCALE: f32 = 1.2;
/// Steps of the time in milliseconds.
const STEP: i32 = 250;

/// `StaticLine` with a title.
fn heading(ui: &Ui, at: Pos2, right: f32, text: &str) {
    let look = Look::of(ui);
    let font = look::bold(ui, look::TEXT);
    let shown = ui.painter().text(at, Align2::LEFT_CENTER, text, font, look.text);
    ui.painter().hline(shown.right() + 6.0..=right, at.y, Stroke::new(1., look.line));
}
/// `SpinInput`: the arrows, the number and its unit. Returns the arrow clicked and the number typed.
fn spin(ui: &mut Ui, place: Rect, id: Id, value: i32, unit: &str, typed: bool) -> (i32, Option<i32>) {
    let look = Look::of(ui);
    let enabled = ui.is_enabled();
    let (fill, ink) = if enabled { (look.panel, look.text) } else { (look.disabled(), look.soft) };
    let active = enabled && ui.rect_contains_pointer(place);
    let line = if active { look::TEAL } else { look.line };
    ui.painter().rect(place, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
    let step = look::arrows(ui, place, id);
    let corner = place.right_center() - vec2(5., 0.);
    let font = FontId::proportional(12.);
    let unit = ui.painter().text(corner, Align2::RIGHT_CENTER, unit, font, look.soft);
    let entry = Rect::from_min_max(place.min + vec2(25., 0.), pos2(unit.left() - 2., place.max.y));
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_string());
    let input = TextEdit::singleline(&mut text).id(id).frame(false).font(FontId::proportional(look::TEXT));
    let response = ui.put(entry, input.text_color(ink).interactive(typed).vertical_align(Align::Center));
    if response.changed() {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    let number = response.lost_focus().then(|| ui.data_mut(|d| d.remove_temp::<String>(id))).flatten();
    (step, number.and_then(|n| n.trim().parse().ok()))
}

impl App {
    pub fn ramming_dialog(&mut self, ctx: &Context) {
        let Some(mut e) = self.settings.ramming.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("ramming")).margin(10).show(ctx, |ui| {
            crate::controls::title(ui, self.tr("Ramming customization"));
            ui.spacing_mut().item_spacing.y = 0.;
            let (all, _) = ui.allocate_exact_size(vec2(840., 485.), Sense::hover());
            let place = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(all.min + vec2(x, y), vec2(w, h));
            self.ramming_chart(ui, all.min + vec2(5., 5.), &mut e.chart);
            let hint = self.tr("For constant flow rate, hold %1% while dragging.");
            let hint = hint.replace("%1%", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" });
            let (font, ink) = (FontId::proportional(look::TEXT), Look::of(ui).text);
            ui.painter().text(all.min + vec2(5., 456.), Align2::LEFT_CENTER, hint, font.clone(), ink);
            let right = all.min.x + 835.;
            heading(ui, all.min + vec2(601., 14.), right, &self.tr("Total ramming"));
            heading(ui, all.min + vec2(601., 109.), right, &self.tr("Ramming line"));
            for (label, y) in [("Time", 45.), ("Volume", 74.), ("Width", 140.), ("Spacing", 169.)] {
                let at = all.min + vec2(601., y);
                ui.painter().text(at, Align2::LEFT_CENTER, self.tr(label), font.clone(), ink);
            }
            let field = |y: f32| place(691., y - 13., 144., 26.);
            let time = (e.chart.time * 1000.) as i32;
            // The time changes by its arrows alone.
            let (step, _) = spin(ui, field(45.), Id::new("ramming time"), time, &self.tr("ms"), false);
            if step != 0 {
                let next = (time + step * STEP).clamp(0, 5000);
                e.chart.set_time((f64::from(next) * 0.001) as f32);
            }
            ui.add_enabled_ui(false, |ui| {
                let volume = e.chart.volume as i32;
                spin(ui, field(74.), Id::new("ramming volume"), volume, &self.tr("mm³"), false);
            });
            for (i, y) in [140., 169.].into_iter().enumerate() {
                let now = e.chart.multipliers[i] as i32;
                let (step, typed) = spin(ui, field(y), Id::new(("ramming line", i)), now, "%", true);
                let next = typed.unwrap_or_else(|| now.saturating_add(step)).clamp(10, 300);
                if typed.is_some() || step != 0 {
                    e.chart.multipliers[i] = next as f32;
                }
            }
            // The controls put above took the cursor back.
            ui.advance_cursor_after_rect(all);
            answer = confirmation_buttons(ui, &self.tr("OK"), &self.tr("Cancel"));
        });
        if !e.warned {
            let modal = message_dialog(ctx, "ramming warning", 915.).show(ctx, |ui| {
                ui.set_width(915.);
                let logo = self.icon("exclamation");
                message_text(ui, &self.tr("Warning"), &self.tr(WARNING), logo);
                e.warned = dialog_buttons(ui, &[(&self.tr("OK"), true)], 0).is_some();
            });
            if modal.should_close() {
                e.warned = true;
            }
        } else if answer == Some(true) {
            return self.apply_field(e.change, Edit::Text(e.chart.text()));
        } else if answer.is_some() || modal.should_close() {
            return;
        }
        self.settings.ramming = Some(e);
    }
    fn ramming_chart(&self, ui: &mut Ui, at: Pos2, chart: &mut Chart) {
        let size = vec2((LEFT + WIDTH) as f32, (HEIGHT + LEFT) as f32) * SCALE;
        let rect = Rect::from_min_size(at, size);
        let response = ui.interact(rect, Id::new("ramming chart"), Sense::drag());
        let place = |x: i32, y: i32| rect.min + vec2(x as f32, y as f32) * SCALE;
        let local = |at: Pos2| {
            let [x, y] = [at.x - rect.min.x, at.y - rect.min.y].map(|v| (v / SCALE).round() as i32);
            [x, y]
        };
        if let Some(at) = response.interact_pointer_pos().map(local) {
            if ui.input(|i| i.pointer.primary_pressed()) {
                chart.press(at, ui.input(|i| i.modifiers.command_only()));
            } else {
                chart.drag(at);
            }
        }
        if ui.input(|i| !i.pointer.primary_down()) {
            chart.release();
        }
        if response.hover_pos().is_some_and(|at| chart.hit(local(at)).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        let paint = ui.painter().with_clip_rect(rect.expand(1.));
        let (ink, border) = (ui.visuals().text_color(), ui.visuals().window_stroke);
        let font = FontId::proportional(look::TEXT);
        let plot = Rect::from_min_size(place(LEFT, 0), vec2(WIDTH as f32, HEIGHT as f32) * SCALE);
        let back = if ui.visuals().dark_mode { ui.visuals().extreme_bg_color } else { Color32::from_gray(240) };
        paint.rect(plot, 0., back, border, StrokeKind::Inside);
        if chart.time < 0.499 {
            let warning = Color32::from_rgb(0xff, 0x6f, 0);
            paint.text(plot.center(), Align2::CENTER_CENTER, self.tr("NO RAMMING AT ALL"), font, warning);
            return;
        }
        // Green for slow and red for fast. A mesh has no soft edges to show between the columns.
        let mut fill = Mesh::default();
        for (i, y) in chart.line.iter().enumerate() {
            let x = LEFT + 1 + i as i32;
            let share = (444. * f64::from(BOTTOM - y) / f64::from(HEIGHT)) as i32;
            let colour = Color32::from_rgb(share.clamp(0, 222) as u8, (222 - (share - 222).clamp(0, 222)) as u8, 60);
            fill.add_colored_rect(Rect::from_min_max(place(x, *y), place(x + 1, BOTTOM)), colour);
        }
        paint.add(fill);
        let curve = chart.line.iter().enumerate().map(|(i, y)| place(LEFT + i as i32, *y)).collect();
        paint.add(Shape::line(curve, Stroke::new(1., ink)));
        let tick = (SIDE / 2) as f32;
        let (step, mut last) = (chart.time / 0.1, i32::MIN / 2);
        for i in 0..step.ceil() as i32 {
            let x = chart.screen([f64::from(i) * 0.1, 0.])[0];
            if x - last < LEFT {
                continue;
            }
            last = x;
            let at = place(x, BOTTOM);
            paint.line_segment([at - vec2(0., tick), at + vec2(0., tick)], Stroke::new(1., ink));
            let label = if i == 0 { "0".into() } else { format!("{:.1}", f64::from(i) * 0.1) };
            paint.text(at + vec2(0., 8.), Align2::CENTER_TOP, label, font.clone(), ink);
        }
        for speed in (0..60).step_by(10) {
            let at = place(LEFT, chart.screen([0., speed.into()])[1]);
            paint.line_segment([at - vec2(tick, 0.), at + vec2(tick, 0.)], Stroke::new(1., ink));
            paint.text(at - vec2(10., 0.), Align2::RIGHT_CENTER, speed, font.clone(), ink);
        }
        let label = format!("{} ({})", self.tr("Time"), self.tr("s"));
        paint.text(plot.center_bottom() + vec2(0., 34.), Align2::CENTER_TOP, label, font.clone(), ink);
        let label = format!("{} ({})", self.tr("Volumetric speed"), self.tr("mm³/s"));
        let text = paint.layout_no_wrap(label, font.clone(), ink);
        let at = pos2(rect.left(), plot.center().y + text.size().x / 2.);
        paint.add(epaint::TextShape::new(at, text, ink).with_angle(-std::f32::consts::FRAC_PI_2));
        for point in &chart.points {
            let [x, y] = chart.screen(*point);
            let teal = Color32::from_rgb(0, 0x96, 0x88);
            paint.circle(place(x, y), SIDE as f32 * SCALE / 2., teal, Stroke::new(1., ink));
            if !(0. ..=chart.time).contains(&point[0]) || !(0. ..=60.).contains(&point[1]) {
                continue;
            }
            // Above of the point, or below when there is no space
            let text = paint.layout_no_wrap(format!("{:.1}", point[1]), font.clone(), ink);
            let (size, half) = (text.size(), SIDE as f32 * SCALE / 2.);
            let left = (place(x, y).x - size.x / 2.).clamp(plot.left() + 8., plot.right() - size.x - 8.);
            let mut top = place(x, y).y - half - size.y - 8.;
            if top - 8. < plot.top() {
                top = place(x, y).y + half + 8.;
            }
            let label = Rect::from_min_size(pos2(left, top), size);
            let back = ui.visuals().panel_fill.gamma_multiply(0.8);
            paint.rect(label.expand(4.), 2., back, border, StrokeKind::Inside);
            paint.galley(label.min, text, ink);
        }
    }
}
