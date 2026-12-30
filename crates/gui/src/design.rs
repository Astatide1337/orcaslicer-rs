//! DesignPanel and DesignSketchTool. The scene owns the recipe so project
//! saves, backup and editor history all see the same committed changes.
use super::*;
mod arrow;
mod planes;
mod tools;
use orca_cad::{Body, CadFeatureType as Kind, Document, EntityType, ExtrudeEnd, Feature, SketchEntity, SketchShape};
pub const RECIPE: &str = "Metadata/orca_cad.bin";
#[derive(Default)]
pub struct Design {
    pub enabled: bool,
    pub draft: Option<Feature>,
    #[cfg(unix)]
    pub selection: std::collections::BTreeSet<usize>,
    tools: tools::Tools,
    mode: usize,
    start: Option<Pos2>,
    selected: Option<usize>,
    distance: Option<f64>,
    zoom: Option<f32>,
    selected_body: Option<usize>,
    body_visible: Vec<bool>,
}
fn body_operation(d: &mut Document, i: usize) -> Option<&mut Feature> {
    let index = *d.body_features().get(i)?;
    d.recipe.features.get_mut(index).filter(|f| matches!(f.kind, Kind::Extrude | Kind::Revolve))
}

impl Design {
    pub(super) fn reset_body_view(&mut self) {
        self.body_visible.clear();
        self.selected_body = None;
    }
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
    fn send_bodies(&mut self, bodies: &[(&Body, String)], assembly: Option<String>) -> Result<(), String> {
        self.edit(|s| {
            if s.calibration.is_some() {
                return Err("Start a new project before importing into a calibration print".into());
            }
            let first = s.model.objects.len();
            for (i, (body, label)) in bodies.iter().enumerate() {
                let mesh = orca_mesh::IndexedTriangleSet::new(
                    body.vertices.iter().map(|v| v.map(|x| x as f32)).collect(),
                    body.triangles.iter().map(|t| t.map(|i| i as usize)).collect(),
                )
                .map_err(|_| "Invalid CAD mesh")?;
                if i == 0 || assembly.is_none() {
                    let obj = s.model.add_object();
                    obj.name = assembly.as_ref().unwrap_or(label).clone();
                    obj.add_instance(Default::default());
                    obj.config.insert("extruder", orca_config::Value::Int(1));
                }
                let obj = s.model.objects.last_mut().unwrap();
                obj.add_volume(mesh, orca_model::ModelVolumeType::ModelPart).name = label.clone();
                if assembly.is_some() && i + 1 < bodies.len() {
                    continue;
                }
                // ObjectList::load_mesh_object centers the assembly once,
                // after each volume has retained its own placement.
                obj.sort_volumes(true);
                obj.translate(obj.bounding_box_exact().center().map(|x| -x));
                let [x, y] = s.design_cell()?;
                let obj = s.model.objects.last_mut().unwrap();
                obj.translate_instances([x.into(), y.into(), 0.]);
                obj.ensure_on_bed(false);
                let inst = &mut obj.instances[0];
                inst.assemble = Some((inst.transform, [0.; 3]));
            }
            s.selected = (first..s.model.objects.len()).collect();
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
        3.. => return tools::extra(mode, a, b),
        _ => f.entities.push(SketchEntity { p0: a, p1: b, ..Default::default() }),
    }
    Some(f)
}
fn draw(p: &Painter, origin: Pos2, scale: f32, f: &Feature, color: Color32) {
    let pos = |[x, y]: [f64; 2]| origin + vec2(x as f32, -y as f32) * scale;
    let stroke = Stroke::new(2., color);
    if !f.imported_regions.is_empty() {
        for ring in
            orca_cad::import::transform(&f.imported_regions, f.import_offset, [f.import_scale_x, f.import_scale_y])
                .into_iter()
                .flatten()
        {
            p.add(Shape::closed_line(ring.into_iter().map(pos).collect(), stroke));
        }
    } else if !f.entities.is_empty() {
        for e in &f.entities {
            let stroke = if e.construction { Stroke::new(1., Color32::GRAY) } else { stroke };
            match e.kind {
                EntityType::Arc | EntityType::Ellipse | EntityType::EllipseArc => {
                    p.add(Shape::line(tools::curve(e).into_iter().map(pos).collect(), stroke));
                }
                EntityType::Point => {
                    p.circle_filled(pos(e.p0), 3., stroke.color);
                }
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
fn preview(ui: &mut Ui, body: &Body, movable: bool) -> Option<[f64; 3]> {
    let (response, p) = ui.allocate_painter(vec2(176., 150.), if movable { Sense::drag() } else { Sense::hover() });
    let project = |[x, y, z]: [f64; 3]| vec2((x - y) as f32, ((x + y) * 0.5 - z) as f32);
    let bounds = Rect::from_points(&body.vertices.iter().copied().map(|v| project(v).to_pos2()).collect::<Vec<_>>());
    let scale = (response.rect.width() / bounds.width()).min(response.rect.height() / bounds.height()) * 0.86;
    let mut faces = Vec::new();
    for (index, t) in body.triangles.iter().enumerate() {
        let [a, b, c] = t.map(|i| Vec3::from_array(body.vertices[i as usize].map(|v| v as f32)));
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if normal.dot(Vec3::ONE) <= 0. {
            continue;
        }
        let light = (normal.dot(Vec3::new(0.2, 0.5, 0.84)).max(0.) * 90.) as u8;
        faces.push((
            (a + b + c).dot(Vec3::ONE),
            index,
            t.map(|i| {
                response.rect.center() + (project(body.vertices[i as usize]) - bounds.center().to_vec2()) * scale
            }),
            Color32::from_rgb(30 + light, 97 + light, 125 + light),
        ));
    }
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mesh = Mesh::default();
    let mut hit = None;
    for (_, index, points, color) in faces {
        if movable && let Some(pt) = response.hover_pos() {
            let [a, b, c] = points;
            let side = |a: Pos2, b: Pos2| (b - a).rot90().dot(pt - a);
            let signs = [side(a, b), side(b, c), side(c, a)];
            if signs.iter().all(|&v| v >= 0.) || signs.iter().all(|&v| v <= 0.) {
                hit = Some((index, points))
            }
        }
        let i = mesh.vertices.len() as u32;
        for pos in points {
            mesh.colored_vertex(pos, color)
        }
        mesh.add_triangle(i, i + 1, i + 2);
    }
    p.add(Shape::mesh(mesh));
    if let Some((i, pts)) = hit
        && let Some([a, b]) = arrow::faces_box(std::slice::from_ref(body), &[(0, i)])
    {
        let size = b - a;
        p.add(Shape::closed_line(pts.to_vec(), Stroke::new(1., Color32::WHITE)));
        p.text(
            response.rect.left_bottom(),
            Align2::LEFT_BOTTOM,
            format!("{:.2} × {:.2} × {:.2} mm", size.x, size.y, size.z),
            FontId::proportional(11.),
            ui.visuals().text_color(),
        );
    }
    if movable { arrow::arrows(ui, &response, &p, scale) } else { None }
}
impl App {
    fn set_commit_mode(&mut self, separate: bool) {
        self.desktop.config.settings["app"]["design_commit_mode"] = if separate { "bodies" } else { "assembly" }.into();
        self.desktop.dirty = true;
    }
    fn commit_bodies(&mut self, bodies: &[Body]) -> Result<(), String> {
        if bodies.is_empty() {
            return Err(self.tr("Nothing to commit — add a feature first"));
        }
        // DesignPanel::on_commit uses the pick mesh for one body and
        // filters the per-body meshes only for multi-body documents.
        self.design.body_visible.resize(bodies.len(), true);
        let parts: Vec<_> = bodies
            .iter()
            .enumerate()
            .filter(|(i, _)| bodies.len() == 1 || self.design.body_visible[*i])
            .map(|(i, body)| {
                let name = if bodies.len() == 1 {
                    self.tr("Design Body")
                } else {
                    self.tr("Design Body %d").replace("%d", &(i + 1).to_string())
                };
                (body, name)
            })
            .collect();
        if parts.is_empty() {
            return Err(self.tr("All bodies hidden — show one before committing"));
        }
        let assembly = (parts.len() > 1 && self.desktop.text("design_commit_mode") != "bodies")
            .then(|| self.tr("Design Assembly"));
        self.editor.send_bodies(&parts, assembly)
    }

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
                if ui.selectable_label(self.design.mode == i, label).clicked() {
                    self.design.tool(i);
                }
            }
            ui.separator();
            let distance = self.design.distance.get_or_insert(10.);
            ui.add(DragValue::new(distance).range(-1000.0..=1000.).speed(0.1).suffix(" mm"));
            let dist = *distance;
            for (name, kind) in [("Extrude", Kind::Extrude), ("Revolve", Kind::Revolve)] {
                if ui.add_enabled(source.is_some(), Button::new(self.tr(name))).clicked() {
                    d.recipe.features.push(Feature {
                        name: name.into(),
                        kind,
                        sketch_ref: source.unwrap() as i32,
                        distance: dist,
                        distance2: if kind == Kind::Extrude { 5. } else { 0. },
                        ..Default::default()
                    });
                    changed = true;
                }
            }
            for (id, name) in [("undo", "Undo"), ("redo", "Redo")] {
                if ui.add_enabled(self.editor.enabled(id), Button::new(self.tr(name))).clicked() {
                    self.design.history(&mut self.editor, id)?;
                    self.message.clear();
                }
            }
            if ui.button(self.tr("Open")).clicked()
                && let Some(path) = dialog::pick("*.bin")?
            {
                d = Document::decode(&std::fs::read(path).map_err(|e| e.to_string())?)?;
                self.design.tools.selection.clear();
                self.design.reset_body_view();
                self.design.selected = None;
                self.design.tools.fit = true;
                changed = true;
            }
            if ui.button(self.tr("Save as")).clicked()
                && let Some(path) = dialog::save("Design.bin", "bin")?
            {
                files::replace(&path, &d.encode())?;
            }
            let separate = self.desktop.text("design_commit_mode") == "bodies";
            let modes = ["Commit to Plate", "Commit to Plate (as bodies)"];
            if ui
                .add_enabled(
                    bodies.as_ref().is_ok_and(|b| !b.is_empty()),
                    Button::new(self.tr(modes[separate as usize])),
                )
                .clicked()
            {
                self.commit_bodies(bodies.as_ref().unwrap())?;
                self.pages.selected = None;
                self.home = false;
                self.preview.leave_file();
                self.fit = true;
                self.message.clear();
            }
            let arrow = self
                .icon("drop_down")
                .map_or_else(|| Button::new("⏷"), |im| Button::image(im.fit_to_exact_size(Vec2::splat(16.))));
            containers::menu::MenuButton::from_button(arrow)
                .ui(ui, |ui| {
                    for (i, mode) in modes.iter().enumerate() {
                        if ui.selectable_label(i == separate as usize, self.tr(mode)).clicked() {
                            self.set_commit_mode(i == 1);
                            ui.close();
                        }
                    }
                })
                .0
                .on_hover_text(self.tr("Choose how Commit to Plate sends the bodies"));
            Ok(())
        })
        .inner?;
        ui.separator();
        changed |= self.sketch_bar(ui, &mut d, source)?;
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
                    if ui
                        .add(
                            DragValue::new(&mut radius)
                                .range(0.01..=10000.)
                                .clamp_existing_to_range(false)
                                .suffix(" mm"),
                        )
                        .changed()
                    {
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
                            changed |= ui
                                .add(
                                    DragValue::new(value)
                                        .range(0.01..=10000.)
                                        .clamp_existing_to_range(false)
                                        .speed(0.1)
                                        .suffix(" mm"),
                                )
                                .changed();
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
                && let Some(op) = body_operation(&mut d, i)
            {
                ui.horizontal(|ui| {
                    let key = if op.kind == Kind::Extrude { "distance" } else { "revolve_angle" };
                    if let Some(expr) = op.expr.get(key) {
                        ui.label(format!("{key} = {expr}"));
                    } else if op.kind == Kind::Extrude {
                        ui.label(self.tr("Extrude dist"));
                        changed |= ui
                            .add(
                                DragValue::new(&mut op.distance)
                                    .range(-1000.0..=1000.)
                                    .clamp_existing_to_range(false)
                                    .speed(0.1)
                                    .suffix(" mm"),
                            )
                            .changed();
                    } else {
                        ui.label(self.tr("Angle"));
                        changed |= ui
                            .add(
                                DragValue::new(&mut op.revolve_angle)
                                    .range(0.01..=360.)
                                    .clamp_existing_to_range(false)
                                    .suffix("°"),
                            )
                            .changed();
                    }
                });
                if op.kind == Kind::Extrude {
                    let ends = [
                        (ExtrudeEnd::Blind, "Blind"),
                        (ExtrudeEnd::Symmetric, "Symmetric"),
                        (ExtrudeEnd::TwoSided, "Two-sided"),
                        (ExtrudeEnd::ThroughAll, "Through all"),
                        (ExtrudeEnd::UpToFace, "Up to face"),
                        (ExtrudeEnd::UpToVertex, "Up to vertex"),
                    ];
                    ui.horizontal(|ui| {
                        ui.label(self.tr("End"));
                        ComboBox::from_id_salt(("extrude_end", i))
                            .selected_text(self.tr(ends[op.extrude_end as usize].1))
                            .show_ui(ui, |ui| {
                                for (end, name) in ends {
                                    // Target selection needs solid face and vertex picking.
                                    let supported = !matches!(end, ExtrudeEnd::UpToFace | ExtrudeEnd::UpToVertex);
                                    ui.add_enabled_ui(supported, |ui| {
                                        changed |=
                                            ui.selectable_value(&mut op.extrude_end, end, self.tr(name)).changed();
                                    });
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if let Some(expr) = op.expr.get("distance2") {
                            ui.label(format!("distance2 = {expr}"));
                        } else {
                            ui.label(self.tr("2nd dist"));
                            changed |= ui
                                .add(
                                    DragValue::new(&mut op.distance2)
                                        .range(0.0..=100000.)
                                        .clamp_existing_to_range(false)
                                        .speed(0.1)
                                        .suffix(" mm"),
                                )
                                .changed();
                        }
                    });
                }
                changed |= ui.checkbox(&mut op.flip, self.tr("Flip")).changed();
            }
            match &bodies {
                Ok(b) => {
                    self.design.body_visible.resize(b.len(), true);
                    for (i, body) in b.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let visible = self.design.body_visible[i];
                            let (icon, action) =
                                if visible { ("design_eye", "Hide") } else { ("design_eye_off", "Show") };
                            let title = self.tr(action);
                            let button = self.icon(icon).map_or_else(
                                || Button::new(title.clone()),
                                |image| Button::image(image.fit_to_exact_size(Vec2::splat(16.))).frame(false),
                            );
                            if ui.add(button).on_hover_text(title).clicked() {
                                self.design.body_visible[i] = !visible;
                                self.design.selected_body = Some(i);
                                self.message.clear();
                            }
                            let label = RichText::new(format!(
                                "{} {} · {:.3} mm³",
                                self.tr("Body"),
                                i + 1,
                                body.reported_volume()
                            ));
                            if ui
                                .selectable_label(body_index == Some(i), if visible { label } else { label.weak() })
                                .clicked()
                            {
                                self.design.selected_body = Some(i);
                            }
                        });
                        if body_index == Some(i)
                            && self.design.body_visible[i]
                            && let Some(xf_translate) = preview(ui, body, true)
                        {
                            d.recipe.features.push(Feature {
                                kind: Kind::Transform,
                                name: "Move".into(),
                                target_body: i as i32,
                                xf_translate,
                                ..Default::default()
                            });
                            changed = true;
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
            self.design.tools.selection.clear();
        }
        let (response, p) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        if std::mem::take(&mut self.design.tools.fit)
            && let Some((scale, pan)) = tools::fit(&d, self.design.selected, self.design.draft.as_ref(), rect)
        {
            self.design.zoom = Some(scale);
            self.design.tools.pan = pan;
        }
        let origin = rect.center() + self.design.tools.pan;
        let zoom = self.design.zoom.get_or_insert(5.);
        if response.hovered() && ui.input(|i| i.smooth_scroll_delta.y != 0.) {
            *zoom = (*zoom * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp()).clamp(0.01, 40.);
        }
        let scale = *zoom;
        let grid = Stroke::new(1., ui.visuals().widgets.noninteractive.bg_stroke.color);
        let spacing = (10. * scale).max(10.);
        for i in 0..=(rect.width().max(rect.height()) / spacing) as usize {
            let offset = i as f32 * spacing;
            p.hline(rect.x_range(), rect.top() + (origin.y - rect.top()).rem_euclid(spacing) + offset, grid);
            p.vline(rect.left() + (origin.x - rect.left()).rem_euclid(spacing) + offset, rect.y_range(), grid);
        }
        p.hline(rect.x_range(), origin.y, Stroke::new(1., Color32::from_rgb(205, 83, 72)));
        p.vline(origin.x, rect.y_range(), Stroke::new(1., Color32::from_rgb(73, 164, 107)));
        for (i, f) in d.recipe.features.iter().enumerate().filter(|(_, f)| f.kind == Kind::Sketch) {
            draw(&p, origin, scale, f, if source == Some(i) { Color32::from_rgb(22, 152, 203) } else { Color32::GRAY });
        }
        if let Some(i) = source
            && let Some(f) = d.recipe.features.get_mut(i)
        {
            changed |= self.design.tools.interact(ui, &response, &p, f, origin, scale);
        }
        if response.drag_started() {
            self.design.tools.selection.clear();
            self.design.start = ui.input(|i| i.pointer.press_origin())
        }
        if let (Some(start), Some(end)) = (self.design.start, response.interact_pointer_pos()) {
            let coord = |pt: Pos2| {
                let v = (pt - origin) / scale;
                if self.design.mode == 2
                    && !ui.input(|i| i.modifiers.alt)
                    && let Some(f) = source.and_then(|i| d.recipe.features.get(i))
                    && let Some(hit) =
                        orca_cad::inference::snap(&f.entities, [v.x as f64, -v.y as f64], 6. / scale as f64, true)
                {
                    p.circle_stroke(
                        origin + vec2(hit.point[0] as f32, -hit.point[1] as f32) * scale,
                        5.,
                        Stroke::new(1., Color32::ORANGE),
                    );
                    return hit.point;
                }
                snap(v)
            };
            let a = coord(start);
            let mut b = coord(end);
            let axis = if self.design.mode == 2 && !ui.input(|i| i.modifiers.alt) {
                orca_cad::inference::axis(a, b)
            } else {
                None
            };
            if let Some(k) = axis {
                let j = usize::from(k == orca_cad::SketchConstraintType::Horizontal);
                b[j] = a[j];
            }
            if let Some(mut f) = sketch(self.design.mode, a, b) {
                f.plane = planes::plane(self.design.tools.base);
                for e in &mut f.entities {
                    e.construction = self.design.tools.construction;
                }
                draw(&p, origin, scale, &f, Color32::ORANGE);
                if response.drag_stopped() {
                    if self.design.mode == 2
                        && let Some(i) = source
                        && d.recipe.features[i].plane == f.plane
                        && d.recipe.features[i]
                            .entities
                            .last()
                            .is_some_and(|e| e.kind == EntityType::Line && e.p1 == f.entities[0].p0)
                    {
                        let orig = &mut d.recipe.features[i];
                        let n = orig.entities.len();
                        orig.entities.extend(f.entities);
                        let idx = n as i32;
                        orig.entity_constraints.push(orca_cad::SketchEntityConstraintDef {
                            kind: orca_cad::SketchConstraintType::Coincident,
                            ea: idx - 1,
                            ra: orca_cad::SketchPointRole::P1,
                            eb: idx,
                            ..Default::default()
                        });
                        if let Some(kind) = axis {
                            orig.entity_constraints.push(orca_cad::SketchEntityConstraintDef {
                                kind,
                                ea: idx,
                                eb: idx,
                                rb: orca_cad::SketchPointRole::P1,
                                ..Default::default()
                            });
                        } else {
                            orig.entity_constraints.extend(orca_cad::inference::relations(&orig.entities, n, 1e-7));
                        }
                    } else {
                        self.design.selected = Some(d.recipe.features.len());
                        if let Some(kind) = axis {
                            f.entity_constraints.push(orca_cad::SketchEntityConstraintDef {
                                kind,
                                ea: 0,
                                eb: 0,
                                rb: orca_cad::SketchPointRole::P1,
                                ..Default::default()
                            });
                        }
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
    fn copied_bodies_do_not_redirect_depth_edits() -> Result<(), String> {
        let mut d = Document::default();
        let pad = Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 5., ..Default::default() };
        d.recipe.features = vec![
            sketch(0, [-10., -10.], [10., 10.]).unwrap(),
            pad.clone(),
            Feature { kind: Kind::Transform, xf_copy: true, xf_translate: [30., 0., 0.], ..Default::default() },
            Feature { kind: Kind::Mirror, mirror_keep_original: true, ..Default::default() },
            Feature { kind: Kind::Transform, xf_copy: true, enabled: false, ..Default::default() },
            pad,
        ];
        assert_eq!(d.recompute()?.len(), 4);
        assert!(body_operation(&mut d, 1).is_none());
        assert!(body_operation(&mut d, 2).is_none());
        body_operation(&mut d, 3).unwrap().distance = 7.;
        assert_eq!(d.recompute()?.iter().map(|b| b.volume).collect::<Vec<_>>(), [2000., 2000., 2000., 2800.]);
        Ok(())
    }

    #[test]
    fn replacing_first_body_moves_the_second_depth_control() {
        let mut d = Document::default();
        d.recipe.features = vec![
            sketch(0, [-10., -10.], [10., 10.]).unwrap(),
            Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 5., ..Default::default() },
            Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 8., ..Default::default() },
            Feature { kind: Kind::Mirror, target_body: 0, mirror_keep_original: false, ..Default::default() },
        ];
        assert_eq!(body_operation(&mut d, 0).unwrap().distance, 8.);
        assert!(body_operation(&mut d, 1).is_none());
        assert_eq!(d.recompute().unwrap().iter().map(|b| b.volume).collect::<Vec<_>>(), [3200., 2000.]);
    }

    #[test]
    fn viewing_an_extrusion_keeps_signed_and_expression_depths() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let ctx = Context::default();
        let mut d = Document::default();
        d.recipe.features.push(sketch(0, [-10., -10.], [10., 10.]).unwrap());
        let mut op = Feature {
            kind: Kind::Extrude,
            sketch_ref: 0,
            distance: -5.,
            extrude_end: ExtrudeEnd::TwoSided,
            ..Default::default()
        };
        op.expr.insert("distance2".into(), "2+1".into());
        d.recipe.features.push(op);
        app.editor.commit_design(&d)?;
        let original = app.editor.design_doc()?;
        assert_eq!(original.recipe.features[1].distance2, 3.);
        let revision = app.editor.revision;
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| app.design_ui(ui).unwrap());
        });
        assert_eq!(app.editor.design_doc()?.recipe.features[1].distance, -5.);
        assert_eq!(app.editor.design_doc()?.encode(), original.encode());
        assert_eq!(app.editor.revision, revision);
        Ok(())
    }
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
        e.send_bodies(&[(&d.recompute()?[0], "Design Body".into())], None)?;
        let path = temp.path().join("design.3mf");
        std::fs::write(&path, e.scene.project()?).unwrap();
        let mut fresh = Editor::default();
        fresh.load(&path)?;
        assert_eq!(fresh.scene.model.objects.len(), 1);
        assert_eq!(fresh.design_doc()?.encode(), d.encode());
        assert_eq!(fresh.design_doc()?.recompute()?[0].volume, 2000.);
        Ok(())
    }
    #[test]
    fn commit_to_plate_preserves_all_design_bodies() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut doc = Document::default();
        for x in [0., 35.] {
            let mut base = Feature::default();
            base.plane.origin = [x, 0., 0.];
            let sketch_ref = doc.recipe.features.len() as i32;
            doc.recipe.features.push(base);
            doc.recipe.features.push(Feature { kind: Kind::Extrude, sketch_ref, distance: 5., ..Default::default() });
        }
        app.editor.commit_design(&doc)?;
        let bodies = doc.recompute()?;
        app.commit_bodies(&bodies)?;
        let objects = &app.editor.scene.model.objects;
        assert_eq!(objects.len(), 1);
        let assembly = &objects[0];
        assert_eq!(assembly.volumes.len(), 2);
        assert_eq!(assembly.name, "Design Assembly");
        assert_eq!(assembly.volumes[0].name, "Design Body 1");
        assert_eq!(assembly.volumes[1].name, "Design Body 2");
        let bounds = assembly.bounding_box_exact();
        assert_eq!(bounds.max[0] - bounds.min[0], 55.);
        assert_eq!(bounds.min[2], 0.);
        assert!(assembly.instances[0].assemble.is_some());
        let path = temp.path().join("assembly.3mf");
        std::fs::write(&path, app.editor.scene.project()?).unwrap();
        let mut reopened = Editor::default();
        reopened.load(&path)?;
        let saved = &reopened.scene.model.objects[0];
        assert_eq!(saved.volumes.len(), 2);
        assert_eq!(saved.volumes[1].name, "Design Body 2");
        assert_eq!(saved.bounding_box_exact().size()[0], 55.);
        assert_eq!(reopened.design_doc()?.encode(), doc.encode());
        app.editor.command("undo")?;
        assert!(app.editor.scene.model.objects.is_empty());
        app.desktop.dirty = false;
        app.set_commit_mode(true);
        assert!(app.desktop.dirty);
        assert_eq!(app.desktop.text("design_commit_mode"), "bodies");
        app.commit_bodies(&bodies)?;
        let objects = &app.editor.scene.model.objects;
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[1].name, "Design Body 2");
        assert!(objects.iter().all(|o| o.volumes.len() == 1));
        Ok(())
    }

    #[test]
    fn commit_filters_hidden_bodies_without_renumbering() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut d = Document::default();
        d.recipe.features.push(Feature::default());
        for distance in [3., 4., 5.] {
            d.recipe.features.push(Feature { kind: Kind::Extrude, sketch_ref: 0, distance, ..Default::default() });
        }
        app.editor.commit_design(&d)?;
        let bodies = d.recompute()?;
        app.design.body_visible = vec![false, true];
        app.commit_bodies(&bodies)?;
        let assembly = &app.editor.scene.model.objects[0];
        assert_eq!(assembly.volumes.len(), 2);
        assert_eq!(assembly.volumes[0].name, "Design Body 2");
        assert_eq!(assembly.volumes[1].name, "Design Body 3");
        app.design.body_visible = vec![false, true, false];
        app.commit_bodies(&bodies)?;
        assert_eq!(app.editor.scene.model.objects[1].name, "Design Body 2");
        app.design.body_visible.fill(false);
        let revision = app.editor.revision;
        assert_eq!(app.commit_bodies(&bodies).unwrap_err(), "All bodies hidden — show one before committing");
        assert_eq!(revision, app.editor.revision);
        assert_eq!(app.editor.design_doc()?.encode(), d.encode());
        Ok(())
    }
}
