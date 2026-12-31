//! GLCanvas3D plate toolbar and GCodeViewer::render_all_plates_stats.
use super::*;
use orca_gcode_viewer::FilamentUsage;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub struct Card {
    paths: Vec<[Pos2; 2]>,
    model: Option<ColorImage>,
    texture: Option<TextureHandle>,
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
        Self {
            paths,
            usage: data.usage.clone(),
            seconds: data.estimated,
            cost: data.total_cost(),
            sliced: true,
            ..Default::default()
        }
    }
    pub fn with_model(mut self, scene: &scene::Scene, id: usize) -> Self {
        use orca_project::thumbnails::{Scene, View};
        let mut objects = Scene::default();
        let plate = &scene.plates.plates[id - 1];
        for (o, i) in plate.instances() {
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
        let dark = ui.visuals().dark_mode;
        let panel =
            if dark { Color32::from_rgba_unmultiplied(33, 33, 38, 128) } else { Color32::from_white_alpha(179) };
        Area::new("Select Plate".into()).fixed_pos(rect.left_top() + vec2(5., 24.)).movable(false).show(
            ui.ctx(),
            |ui| {
                Frame::new().fill(panel).inner_margin(8.).corner_radius(14).show(ui, |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    ScrollArea::vertical().max_height((rect.height() - 101.).max(100.)).show(ui, |ui| {
                        let ready = self.cards.len() == self.plates.len() && self.cards.values().all(|v| v.sliced);
                        if self.plates.len() > 1
                            && ui
                                .add_enabled(
                                    ready || self.source.is_none(),
                                    Button::new(if ready { tr("All Plates") } else { tr("Slice all") })
                                        .selected(self.all),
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
                            let (r, response) = ui.allocate_exact_size(vec2(110., 110.), Sense::click());
                            let selected = !self.all && id == *plate;
                            let border = if selected {
                                crate::look::TEAL
                            } else if response.hovered() {
                                Color32::from_gray(135)
                            } else {
                                Color32::TRANSPARENT
                            };
                            let base = if dark { Color32::from_white_alpha(10) } else { Color32::from_black_alpha(10) };
                            ui.painter().rect(r, 6., base, Stroke::new(2., border), StrokeKind::Inside);
                            if let Some(card) = self.cards.get_mut(&id) {
                                card.paint(ui, r.shrink(5.));
                            }
                            ui.painter().text(
                                r.left_top() + vec2(9., 6.),
                                Align2::LEFT_TOP,
                                id,
                                FontId::proportional(16.),
                                Color32::from_gray(if dark { 230 } else { 77 }),
                            );
                            response.widget_info(|| {
                                WidgetInfo::selected(
                                    WidgetType::SelectableLabel,
                                    enabled,
                                    selected,
                                    format!("{} {id}", tr("Select Plate")),
                                )
                            });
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
