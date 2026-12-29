//! DesignPanel and DesignSketchTool. The scene owns the recipe so project
//! saves, backup and editor history all see the same committed changes.
use super::*;
use orca_cad::{Body, CadFeatureType as Kind, Document, EntityType, Feature, SketchEntity, SketchShape};
pub const RECIPE: &str = "Metadata/orca_cad.bin";
#[derive(Default)]
pub struct Design {
    pub enabled: bool,
    pub draft: Option<Feature>,
    #[cfg(unix)]
    pub selection: std::collections::BTreeSet<usize>,
    mode: usize,
    start: Option<Pos2>,
    selected: Option<usize>,
    distance: Option<f64>,
    zoom: Option<f32>,
    selected_body: Option<usize>,
}
#[cfg(unix)]
impl Design {
    pub fn dragging(&self) -> bool {
        self.start.is_some()
    }
}
impl Editor {
    pub fn design_doc(&self) -> Result<Document, String> {
        self.scene.cad.as_ref().map_or_else(|| Ok(Document::default()), |v| Document::decode(v).map_err(String::from))
    }
    pub fn commit_design(&mut self, d: &Document) -> Result<(), String> {
        d.recompute()?;
        let mut evaluated = d.clone();
        evaluated.recipe.features = d.recipe.evaluated()?;
        self.edit(|s| {
            s.cad = Some(Arc::new(evaluated.encode()));
            Ok(())
        })
    }
    fn send_body(&mut self, b: &Body) -> Result<(), String> {
        let mesh = orca_mesh::IndexedTriangleSet::new(
            b.vertices.iter().map(|v| v.map(|x| x as f32)).collect(),
            b.triangles.iter().map(|t| t.map(|i| i as usize)).collect(),
        )
        .map_err(|_| "Invalid CAD mesh")?;
        self.edit(|s| {
            if s.calibration.is_some() {
                return Err("Start a new project before importing into a calibration print".into());
            }
            let [x, y, _] = s.center();
            let index = s.model.objects.len();
            let obj = s.model.add_object();
            obj.name = "Design".into();
            obj.add_volume(mesh, orca_model::ModelVolumeType::ModelPart);
            obj.center_around_origin(true);
            obj.add_instance(Default::default());
            let [cx, cy, _] = obj.bounding_box_exact().center();
            obj.translate_instances([x - cx, y - cy, 0.]);
            obj.ensure_on_bed(false);
            s.selected = [index].into();
            Ok(())
        })
    }
}
// Use the same tie direction on both sides of zero so translating an
// integer-length drag across the origin cannot add a millimetre.
fn snap(v: Vec2) -> [f64; 2] {
    [(v.x as f64 + 0.5).floor(), (-v.y as f64 + 0.5).floor()]
}
fn sketch(mode: usize, a: [f64; 2], b: [f64; 2]) -> Option<Feature> {
    let [x, y] = a;
    let [u, v] = b;
    let mut f = Feature { name: "Sketch".into(), ..Default::default() };
    if a == b {
        return None;
    }
    match mode {
        0 => {
            if x == u || y == v {
                return None;
            }
            f.profile.closed = true;
            f.profile.points = vec![a, [u, y], b, [x, v]]
        }
        1 => {
            f.shape = SketchShape::Circle;
            f.radius = (u - x).hypot(v - y);
            f.entities.push(SketchEntity {
                kind: EntityType::Circle,
                center: a,
                radius: f.radius,
                ..Default::default()
            })
        }
        _ => f.entities.push(SketchEntity { p0: a, p1: b, ..Default::default() }),
    }
    Some(f)
}
fn draw(p: &Painter, origin: Pos2, scale: f32, f: &Feature, color: Color32) {
    let pos = |[x, y]: [f64; 2]| origin + vec2(x as f32, -y as f32) * scale;
    let stroke = Stroke::new(2., color);
    if !f.entities.is_empty() {
        for e in &f.entities {
            match e.kind {
                EntityType::Line => {
                    p.line_segment([pos(e.p0), pos(e.p1)], stroke);
                }
                EntityType::Circle => {
                    p.circle_stroke(pos(e.center), e.radius as f32 * scale, stroke);
                }
                _ => {}
            }
        }
    } else if !f.profile.points.is_empty() {
        p.add(Shape::closed_line(f.profile.points.iter().copied().map(pos).collect(), stroke));
    } else if f.shape == SketchShape::Circle {
        p.circle_stroke(origin, f.radius as f32 * scale, stroke);
    } else {
        let (x, y) = (f.width / 2., f.height / 2.);
        p.add(Shape::closed_line([[-x, -y], [x, -y], [x, y], [-x, y]].map(pos).to_vec(), stroke));
    }
}
fn preview(ui: &mut Ui, body: &Body) {
    let (response, p) = ui.allocate_painter(vec2(176., 150.), Sense::hover());
    let project = |[x, y, z]: [f64; 3]| vec2((x - y) as f32, ((x + y) * 0.5 - z) as f32);
    let bounds = Rect::from_points(&body.vertices.iter().copied().map(|v| project(v).to_pos2()).collect::<Vec<_>>());
    let scale = (response.rect.width() / bounds.width()).min(response.rect.height() / bounds.height()) * 0.86;
    let mut faces = Vec::new();
    for t in &body.triangles {
        let [a, b, c] = t.map(|i| Vec3::from_array(body.vertices[i as usize].map(|v| v as f32)));
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if normal.dot(Vec3::ONE) <= 0. {
            continue;
        }
        let light = (normal.dot(Vec3::new(0.2, 0.5, 0.84)).max(0.) * 90.) as u8;
        faces.push((
            (a + b + c).dot(Vec3::ONE),
            t.map(|i| {
                response.rect.center() + (project(body.vertices[i as usize]) - bounds.center().to_vec2()) * scale
            }),
            Color32::from_rgb(30 + light, 97 + light, 125 + light),
        ));
    }
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mesh = Mesh::default();
    for (_, points, color) in faces {
        let i = mesh.vertices.len() as u32;
        for pos in points {
            mesh.colored_vertex(pos, color)
        }
        mesh.add_triangle(i, i + 1, i + 2);
    }
    p.add(Shape::mesh(mesh));
}
impl App {
    pub fn design_page(&mut self, ui: &mut Ui) {
        if let Err(e) = self.design_ui(ui) {
            self.message = e;
        }
    }
    fn design_ui(&mut self, ui: &mut Ui) -> Result<(), String> {
        let mut d = match self.editor.design_doc() {
            Ok(d) => d,
            Err(error) => {
                ui.colored_label(Color32::RED, self.tr(&error));
                return Ok(());
            }
        };
        if self.design.draft.is_some() {
            ui.horizontal(|ui| {
                ui.label(self.tr("Sketch"));
                if ui.button(self.tr("Cancel")).clicked() {
                    self.design.draft = None;
                }
            });
            let Some(draft) = self.design.draft.as_ref() else { return Ok(()) };
            let (response, p) = ui.allocate_painter(ui.available_size(), Sense::hover());
            draw(&p, response.rect.center(), 5., draft, Color32::from_rgb(22, 152, 203));
            return Ok(());
        }
        let mut changed = false;
        let sketches = &d.recipe.features;
        let source = self
            .design
            .selected
            .filter(|&i| sketches.get(i).is_some_and(|f| f.kind == Kind::Sketch))
            .or_else(|| sketches.iter().rposition(|f| f.kind == Kind::Sketch));
        let bodies = d.recompute();
        let body_index = bodies
            .as_ref()
            .ok()
            .and_then(|v| v.len().checked_sub(1))
            .map(|last| self.design.selected_body.unwrap_or(last).min(last));
        ui.horizontal_wrapped(|ui| -> Result<(), String> {
            for (i, name) in ["Rectangle", "Circle", "Line"].into_iter().enumerate() {
                let label = self.tr(name);
                ui.selectable_value(&mut self.design.mode, i, label);
            }
            ui.separator();
            let distance = self.design.distance.get_or_insert(10.);
            ui.add(DragValue::new(distance).range(0.01..=10000.).speed(0.1).suffix(" mm"));
            let dist = *distance;
            for (name, kind) in [("Extrude", Kind::Extrude), ("Revolve", Kind::Revolve)] {
                if ui.add_enabled(source.is_some(), Button::new(self.tr(name))).clicked() {
                    d.recipe.features.push(Feature {
                        name: name.into(),
                        kind,
                        sketch_ref: source.unwrap() as i32,
                        distance: dist,
                        ..Default::default()
                    });
                    changed = true;
                }
            }
            for (id, name) in [("undo", "Undo"), ("redo", "Redo")] {
                if ui.add_enabled(self.editor.enabled(id), Button::new(self.tr(name))).clicked() {
                    self.editor.command(id)?;
                    self.message.clear();
                }
            }
            if ui.button(self.tr("Open")).clicked()
                && let Some(path) = dialog::pick("*.bin")?
            {
                d = Document::decode(&std::fs::read(path).map_err(|e| e.to_string())?)?;
                changed = true;
            }
            if ui.button(self.tr("Save As")).clicked()
                && let Some(path) = dialog::save("Design.bin", "bin")?
            {
                files::replace(&path, &d.encode())?;
            }
            if ui
                .add_enabled(bodies.as_ref().is_ok_and(|b| !b.is_empty()), Button::new(self.tr("Send to Prepare")))
                .clicked()
            {
                self.editor.send_body(&bodies.as_ref().unwrap()[body_index.unwrap()])?;
                self.home = false;
                self.preview.leave_file();
                self.fit = true;
                self.message.clear();
            }
            Ok(())
        })
        .inner?;
        ui.separator();
        let mut pick = None;
        SidePanel::left("features").resizable(false).exact_width(202.).show_inside(ui, |ui| {
            ui.heading(self.tr("Features"));
            for (i, f) in d.recipe.features.iter().enumerate() {
                let label = format!("{} {}", self.tr(&f.name), i + 1);
                if f.kind == Kind::Sketch {
                    if ui.selectable_label(source == Some(i), label).clicked() {
                        pick = Some(i)
                    }
                } else {
                    ui.label(label);
                }
            }
            ui.separator();
            if let Some(i) = source
                && let Some(sk) = d.recipe.features.get_mut(i)
            {
                if sk.entities.len() == 1
                    && sk.entities[0].kind == EntityType::Circle
                    && sk.entity_constraints.is_empty()
                {
                    ui.label(self.tr("Radius"));
                    let mut radius = sk.entities[0].radius;
                    if ui.add(DragValue::new(&mut radius).range(0.01..=10000.).suffix(" mm")).changed() {
                        sk.radius = radius;
                        sk.entities[0].radius = radius;
                        changed = true;
                    }
                }
                if let [a, b, c, e] = sk.profile.points.as_mut_slice()
                    && a[1] == b[1]
                    && b[0] == c[0]
                    && c[1] == e[1]
                    && e[0] == a[0]
                    && sk.constraints.is_empty()
                {
                    let mut w = (b[0] - a[0]).abs();
                    let mut h = (e[1] - a[1]).abs();
                    for (label, value) in [("Width", &mut w), ("Height", &mut h)] {
                        ui.horizontal(|ui| {
                            ui.label(self.tr(label));
                            changed |=
                                ui.add(DragValue::new(value).range(0.01..=10000.).speed(0.1).suffix(" mm")).changed();
                        });
                    }
                    if changed {
                        b[0] = a[0] + (b[0] - a[0]).signum() * w;
                        c[0] = b[0];
                        e[1] = a[1] + (e[1] - a[1]).signum() * h;
                        c[1] = e[1];
                    }
                }
            }
            if let Some(i) = body_index
                && let Some(op) = d
                    .recipe
                    .features
                    .iter_mut()
                    .filter(|f| f.enabled && matches!(f.kind, Kind::Extrude | Kind::Revolve))
                    .nth(i)
            {
                ui.horizontal(|ui| {
                    let key = if op.kind == Kind::Extrude { "distance" } else { "revolve_angle" };
                    if let Some(expr) = op.expr.get(key) {
                        ui.label(format!("{key} = {expr}"));
                    } else if op.kind == Kind::Extrude {
                        ui.label(self.tr("Distance"));
                        changed |= ui
                            .add(DragValue::new(&mut op.distance).range(0.01..=10000.).speed(0.1).suffix(" mm"))
                            .changed();
                    } else {
                        ui.label(self.tr("Angle"));
                        changed |=
                            ui.add(DragValue::new(&mut op.revolve_angle).range(0.01..=360.).suffix("°")).changed();
                    }
                });
                changed |= ui.checkbox(&mut op.flip, self.tr("Flip")).changed();
            }
            match &bodies {
                Ok(b) => {
                    for (i, body) in b.iter().enumerate() {
                        if ui
                            .selectable_label(
                                body_index == Some(i),
                                format!("{} {} · {:.3} mm³", self.tr("Body"), i + 1, body.volume),
                            )
                            .clicked()
                        {
                            self.design.selected_body = Some(i);
                        }
                        if body_index == Some(i) {
                            preview(ui, body);
                        }
                    }
                }
                Err(e) => {
                    ui.colored_label(Color32::RED, self.tr(e));
                }
            }
            if !self.message.is_empty() {
                ui.colored_label(Color32::RED, self.tr(&self.message));
            }
        });
        if let Some(i) = pick {
            self.design.selected = Some(i);
        }
        let (response, p) = ui.allocate_painter(ui.available_size(), Sense::drag());
        let rect = response.rect;
        let origin = rect.center();
        let zoom = self.design.zoom.get_or_insert(5.);
        if response.hovered() {
            *zoom = (*zoom * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp()).clamp(1., 40.);
        }
        let scale = *zoom;
        let grid = Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color);
        for i in -((rect.width().max(rect.height()) / (20. * scale)) as i32 + 1)
            ..=((rect.width().max(rect.height()) / (20. * scale)) as i32 + 1)
        {
            let offset = 10. * scale * i as f32;
            p.hline(rect.x_range(), origin.y + offset, grid);
            p.vline(origin.x + offset, rect.y_range(), grid);
        }
        p.hline(rect.x_range(), origin.y, Stroke::new(1., Color32::from_rgb(205, 83, 72)));
        p.vline(origin.x, rect.y_range(), Stroke::new(1., Color32::from_rgb(73, 164, 107)));
        for (i, f) in d.recipe.features.iter().enumerate().filter(|(_, f)| f.kind == Kind::Sketch) {
            draw(&p, origin, scale, f, if source == Some(i) { Color32::from_rgb(22, 152, 203) } else { Color32::GRAY });
        }
        if response.drag_started() {
            self.design.start = ui.input(|i| i.pointer.press_origin())
        }
        if let (Some(start), Some(end)) = (self.design.start, response.interact_pointer_pos()) {
            let coord = |pt: Pos2| {
                let v = (pt - origin) / scale;
                snap(v)
            };
            if let Some(f) = sketch(self.design.mode, coord(start), coord(end)) {
                draw(&p, origin, scale, &f, Color32::ORANGE);
                if response.drag_stopped() {
                    if self.design.mode == 2
                        && let Some(i) = source
                        && d.recipe.features[i]
                            .entities
                            .last()
                            .is_some_and(|e| e.kind == EntityType::Line && e.p1 == f.entities[0].p0)
                    {
                        d.recipe.features[i].entities.extend(f.entities);
                    } else {
                        self.design.selected = Some(d.recipe.features.len());
                        d.recipe.features.push(f);
                    }
                    changed = true;
                }
            }
        }
        if response.drag_stopped() {
            self.design.start = None;
        }
        if changed {
            self.editor.commit_design(&d)?;
            if body_index.is_none_or(|i| bodies.as_ref().is_ok_and(|v| i + 1 == v.len())) {
                self.design.selected_body = None;
            }
            self.message.clear();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_spacing_across_the_origin() {
        for k in -100..100 {
            let start = vec2(k as f32 + 0.5, k as f32 + 0.5);
            let a = snap(start);
            let b = snap(start + vec2(40., 30.));
            assert_eq!([b[0] - a[0], b[1] - a[1]], [40., -30.]);
        }
    }
    #[test]
    fn sketch_through_prepare_and_project_archive() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::default();
        let mut d = Document::default();
        d.recipe.features.push(sketch(0, [-10., -10.], [10., 10.]).unwrap());
        e.commit_design(&d)?;
        d.recipe.features.push(Feature {
            kind: Kind::Extrude,
            name: "Extrude".into(),
            sketch_ref: 0,
            distance: 5.,
            ..Default::default()
        });
        e.commit_design(&d)?;
        e.command("undo")?;
        assert_eq!(e.design_doc()?.recipe.features.len(), 1);
        e.command("redo")?;
        e.send_body(&d.recompute()?[0])?;
        let path = temp.path().join("design.3mf");
        std::fs::write(&path, e.scene.project()?).unwrap();
        let mut fresh = Editor::default();
        fresh.load(&path)?;
        assert_eq!(fresh.scene.model.objects.len(), 1);
        assert_eq!(fresh.design_doc()?.encode(), d.encode());
        assert_eq!(fresh.design_doc()?.recompute()?[0].volume, 2000.);
        Ok(())
    }
}
