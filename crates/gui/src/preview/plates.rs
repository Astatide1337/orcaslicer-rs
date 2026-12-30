//! GLCanvas3D plate toolbar and GCodeViewer::render_all_plates_stats.
use super::*;
use orca_gcode_viewer::FilamentUsage;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Card {
    paths: Vec<[Pos2; 2]>,
    usage: BTreeMap<usize, FilamentUsage>,
    seconds: [f64; 2],
    cost: f64,
    sliced: bool,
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
        Self { paths, usage: data.usage.clone(), seconds: data.estimated, cost: data.total_cost(), sliced: true }
    }
    pub fn from_plate(scene: &scene::Scene, id: usize) -> Self {
        let mut paths = Vec::new();
        for (o, i) in scene.plates.plates[id - 1].instances() {
            let obj = &scene.model.objects[o];
            let mut mesh = obj.raw_mesh();
            obj.instances[i].transform_mesh(&mut mesh, false);
            for face in mesh.indices().iter().step_by((mesh.indices().len() / 500).max(1)) {
                let [a, b, c] = face.map(|i| {
                    let [x, y, _] = mesh.vertices()[i];
                    pos2(x, -y)
                });
                paths.extend([[a, b], [b, c], [c, a]]);
            }
        }
        Self { paths, ..Default::default() }
    }
    fn paint(&self, ui: &Ui, r: Rect) {
        let mut bounds = Rect::NOTHING;
        for &p in self.paths.iter().flatten() {
            bounds.extend_with(p);
        }
        let scale = (r.width() - 18.) / bounds.width().max(bounds.height()).max(1.);
        let color = if self.sliced { Color32::from_rgb(0, 150, 136) } else { ui.visuals().text_color() };
        for path in &self.paths {
            ui.painter().line_segment(path.map(|p| r.center() + (p - bounds.center()) * scale), Stroke::new(1., color));
        }
    }
}
impl Tab {
    pub fn plate_list(
        &mut self,
        ui: &Ui,
        rect: Rect,
        plate: &mut usize,
        enabled: bool,
        cat: &orca_i18n::Language,
    ) -> bool {
        let tr = |s: &str| cat.tr(s).to_owned();
        let mut slice = false;
        Area::new("Select Plate".into()).fixed_pos(rect.left_top() + vec2(5., 0.)).movable(false).show(
            ui.ctx(),
            |ui| {
                Frame::window(ui.style()).inner_margin(8.).show(ui, |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    ScrollArea::vertical().max_height((rect.height() - 101.).max(100.)).show(ui, |ui| {
                        let ready = self.cards.len() == self.plates.len() && self.cards.values().all(|v| v.sliced);
                        if ui
                            .add_enabled(
                                ready || self.source.is_none(),
                                Button::new(if ready { tr("All Plates") } else { tr("Slice all") }).selected(self.all),
                            )
                            .clicked()
                        {
                            if ready {
                                self.all = !self.all;
                            } else {
                                slice = true
                            }
                        }
                        for &id in &self.plates {
                            let (r, response) = ui.allocate_exact_size(vec2(100., 100.), Sense::click());
                            let selected = !self.all && id == *plate;
                            let color = if selected {
                                ui.visuals().selection.bg_fill
                            } else {
                                ui.style().interact(&response).bg_stroke.color
                            };
                            ui.painter().rect_stroke(r, 4., Stroke::new(2., color), StrokeKind::Inside);
                            if let Some(card) = self.cards.get(&id) {
                                card.paint(ui, r.shrink(6.));
                            }
                            ui.painter().text(
                                r.left_top() + vec2(4., 1.),
                                Align2::LEFT_TOP,
                                id,
                                FontId::proportional(13.),
                                ui.visuals().text_color(),
                            );
                            if response.clicked() {
                                *plate = id;
                                self.all = false;
                            }
                        }
                    });
                });
            },
        );
        if self.all {
            let mut open = true;
            Window::new(tr("Statistics of All Plates")).open(&mut open).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(
                ui.ctx(),
                |ui| {
                    let mut total = BTreeMap::<usize, FilamentUsage>::new();
                    let mut seconds = 0.;
                    for card in self.cards.values() {
                        seconds = (f64::from(seconds) + card.seconds[self.controls.settings.stealth as usize]) as f32;
                        for (&tool, row) in &card.usage {
                            let sum = total.entry(tool).or_default();
                            sum.cost += row.cost;
                            for (pair, amount) in sum.amounts.iter_mut().zip(row.amounts) {
                                pair[0] += amount[0];
                                pair[1] += amount[1];
                            }
                        }
                    }
                    let grand = orca_gcode_viewer::widget::usage_table(ui, &total, &tr);
                    ui.separator();
                    ui.strong(tr("Total estimation"));
                    ui.label(format!("{}   {:.2} m   {:.2} g", tr("Filament"), grand[0], grand[1]));
                    let t = seconds as u64;
                    ui.label(format!("{}   {}:{:02}:{:02}", tr("Total time"), t / 3600, t / 60 % 60, t % 60));
                    ui.label(format!("{}   {:.2}", tr("Total cost"), self.cards.values().map(|v| v.cost).sum::<f64>()));
                },
            );
            self.all = open;
        }
        slice
    }
}
