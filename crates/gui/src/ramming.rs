//! The editor of `filament_ramming_parameters`: RammingDialog in WipeTowerDialog.cpp.
mod chart;
use crate::controls::Modal;
use crate::{App, fields::Change, release_dialogs::confirmation_buttons, widgets::Edit};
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
impl App {
    pub fn ramming_dialog(&mut self, ctx: &Context) {
        let Some(mut e) = self.settings.ramming.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("ramming")).show(ctx, |ui| {
            crate::controls::title(ui, self.tr("Ramming customization"));
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    self.ramming_chart(ui, &mut e.chart);
                    let hint = self.tr("For constant flow rate, hold %1% while dragging.");
                    ui.label(hint.replace("%1%", if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }));
                });
                ui.vertical(|ui| {
                    ui.set_width(200.);
                    let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui)| {
                        ui.horizontal(|ui| {
                            ui.add_sized([70., 20.], Label::new(self.tr(label)));
                            add(ui);
                        });
                    };
                    ui.strong(self.tr("Total ramming"));
                    row(ui, "Time", &mut |ui| {
                        let mut time = (e.chart.time * 1000.) as i32;
                        for (text, step) in [("−", -250), ("+", 250)] {
                            if ui.small_button(text).clicked() {
                                time = (time + step).clamp(0, 5000);
                                e.chart.set_time((f64::from(time) * 0.001) as f32);
                            }
                        }
                        ui.label(format!("{time} {}", self.tr("ms")));
                    });
                    row(ui, "Volume", &mut |ui| {
                        ui.label(format!("{} {}", e.chart.volume as i32, self.tr("mm³")));
                    });
                    ui.add_space(10.);
                    ui.strong(self.tr("Ramming line"));
                    for (i, label) in ["Width", "Spacing"].into_iter().enumerate() {
                        row(ui, label, &mut |ui| {
                            let mut percent = e.chart.multipliers[i] as i32;
                            let input = DragValue::new(&mut percent).range(10..=300).suffix(" %");
                            if ui.add(input).changed() {
                                e.chart.multipliers[i] = percent as f32;
                            }
                        });
                    }
                });
            });
            ui.separator();
            answer = confirmation_buttons(ui, &self.tr("OK"), &self.tr("Cancel"));
        });
        if !e.warned {
            let modal = Modal::new(Id::new("ramming warning")).show(ctx, |ui| {
                ui.set_width(440.);
                crate::controls::title(ui, self.tr("Warning"));
                ui.label(self.tr(WARNING));
                e.warned = ui.button(self.tr("OK")).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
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
    fn ramming_chart(&self, ui: &mut Ui, chart: &mut Chart) {
        let size = vec2((LEFT + WIDTH) as f32, (HEIGHT + LEFT) as f32);
        let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
        let place = |x: i32, y: i32| rect.min + vec2(x as f32, y as f32);
        let local = |at: Pos2| [(at.x - rect.min.x).round() as i32, (at.y - rect.min.y).round() as i32];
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
        let font = FontId::proportional(12.);
        let plot = Rect::from_min_size(place(LEFT, 0), vec2(WIDTH as f32, HEIGHT as f32));
        paint.rect(plot, 0., ui.visuals().extreme_bg_color, border, StrokeKind::Inside);
        if chart.time < 0.499 {
            let warning = Color32::from_rgb(0xff, 0x6f, 0);
            paint.text(plot.center(), Align2::CENTER_CENTER, self.tr("NO RAMMING AT ALL"), font, warning);
            return;
        }
        // Green for slow and red for fast
        for (i, y) in chart.line.iter().enumerate() {
            let x = LEFT + 1 + i as i32;
            let share = (444. * f64::from(BOTTOM - y) / f64::from(HEIGHT)) as i32;
            let colour = Color32::from_rgb(share.clamp(0, 222) as u8, (222 - (share - 222).clamp(0, 222)) as u8, 60);
            paint.line_segment([place(x, *y), place(x, BOTTOM)], Stroke::new(1., colour));
        }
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
        paint.text(plot.center_bottom() + vec2(0., 28.), Align2::CENTER_TOP, label, font.clone(), ink);
        let label = format!("{} ({})", self.tr("Volumetric speed"), self.tr("mm³/s"));
        let text = paint.layout_no_wrap(label, font.clone(), ink);
        let at = pos2(rect.left(), plot.center().y + text.size().x / 2.);
        paint.add(epaint::TextShape::new(at, text, ink).with_angle(-std::f32::consts::FRAC_PI_2));
        for point in &chart.points {
            let [x, y] = chart.screen(*point);
            let teal = Color32::from_rgb(0, 0x96, 0x88);
            paint.circle(place(x, y), SIDE as f32 / 2., teal, Stroke::new(1., ink));
            if !(0. ..=chart.time).contains(&point[0]) || !(0. ..=60.).contains(&point[1]) {
                continue;
            }
            // Above of the point, or below when there is no space
            let text = paint.layout_no_wrap(format!("{:.1}", point[1]), font.clone(), ink);
            let (size, half) = (text.size(), SIDE as f32 / 2.);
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
