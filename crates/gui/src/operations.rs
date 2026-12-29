//! Prepare tools. Apply the completed operation in one undo record.
use super::*;

use scene::Scene;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}
impl Side {
    fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
    const ALL: [Self; 6] = [Self::Top, Self::Bottom, Self::Front, Self::Back, Self::Left, Self::Right];
    fn frame(self) -> orca_geometry::Transformation {
        orca_geometry::Transformation::from_linear(match self {
            Self::Top => [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            Self::Bottom => [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            Self::Front => [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
            Self::Back => [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
            Self::Left => [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
            Self::Right => [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
        })
    }
    fn from_frame(t: orca_geometry::Transformation) -> Self {
        let m = t.linear();
        Self::ALL
            .into_iter()
            .max_by(|a, b| {
                let score = |s: Self| s.frame().linear().iter().zip(m).map(|(row, r)| row[2] * r[2]).sum::<f64>();
                score(*a).total_cmp(&score(*b))
            })
            .unwrap()
    }
}

#[derive(Default)]
pub(super) struct Layout {
    properties: orca_model::FontProperties,
    spacing: Option<i32>,
}
impl Layout {
    fn controls(&mut self, ui: &mut Ui, font: &Path, multiline: bool) {
        use orca_model::{HorizontalAlign as H, VerticalAlign as V};
        let limit = *self.spacing.get_or_insert_with(|| {
            std::fs::read(font).ok().and_then(|bytes| orca_edit::emboss::spacing_limit(&bytes)).unwrap_or(0)
        });
        let props = &mut self.properties;
        ui.label("Alignment");
        ui.horizontal(|ui| {
            for (a, label) in [(H::Left, "Left"), (H::Center, "Center"), (H::Right, "Right")] {
                ui.selectable_value(&mut props.align.0, a, label);
            }
        });
        ui.horizontal(|ui| {
            for (a, label) in [(V::Top, "Top"), (V::Center, "Center"), (V::Bottom, "Bottom")] {
                ui.selectable_value(&mut props.align.1, a, label);
            }
        });
        for (label, field, enabled) in
            [("Char gap", &mut props.char_gap, true), ("Line gap", &mut props.line_gap, multiline)]
        {
            let mut value = field.unwrap_or(0);
            if ui
                .add_enabled(
                    enabled && limit > 0,
                    Slider::new(&mut value, -limit..=limit).text(label).suffix(" points"),
                )
                .changed()
            {
                *field = (value != 0).then_some(value);
            }
        }
    }
}

pub(super) enum Operation {
    Face(Vec<orca_edit::Plane>),
    Boolean,
    Assemble {
        planes: [Vec<orca_edit::Plane>; 2],
        selected: [usize; 2],
    },
    Text {
        target: Option<usize>,
        layout: Box<Layout>,
        side: Side,
        surface: bool,
        value: String,
        font: PathBuf,
        size: f32,
        depth: f64,
        negative: bool,
    },
    Window(Box<gizmo::Gizmo>),
    Ears {
        radius: f32,
        detection: f32,
        angle: f32,
        xy: [f64; 2],
    },
    Svg {
        file: PathBuf,
        depth: f64,
        negative: bool,
        scale: f64,
    },
}

impl Operation {
    fn new(id: &'static str, s: &Scene, i: usize) -> Result<Self, String> {
        let obj = &s.model.objects[i];
        Ok(match id {
            "gizmo_assembly" => {
                let planes = |idx: usize| {
                    let faces = orca_edit::lay_on_face_planes(&s.model.objects[idx])
                        .map_err(|_| "Unable to generate convex hull")?;
                    if faces.is_empty() {
                        return Err("No flat faces found");
                    }
                    Ok(faces)
                };
                Self::Assemble { planes: [planes(i)?, planes(*s.selected.last().unwrap())?], selected: [0, 0] }
            }
            "gizmo_mesh_boolean" => Self::Boolean,
            "gizmo_flatten" => {
                let faces = orca_edit::lay_on_face_planes(obj).map_err(|_| "Unable to generate convex hull")?;
                if faces.is_empty() {
                    return Err("No flat faces found".into());
                }
                Self::Face(faces)
            }
            id if gizmo::window(id) => Self::Window(Box::new(gizmo::Gizmo::new(id, s, i).ok_or("No editable volume")?)),
            "svg" => Self::Svg { file: PathBuf::new(), depth: 1., negative: false, scale: 100. },
            "gizmo_brim_ears" => {
                let nozzle = s
                    .config
                    .floats("nozzle_diameter")
                    .and_then(|v| v.first())
                    .copied()
                    .ok_or("Missing nozzle diameter")?;
                let Some(orca_config::Value::FloatOrPercent(width)) =
                    s.config.get("initial_layer_line_width").map(|o| &o.value)
                else {
                    return Err("Missing first layer width".into());
                };
                let width = if width.percent { width.value * nozzle / 100. } else { width.value };
                Self::Ears {
                    radius: ((8. * width) as f32).clamp(0.1, 100.),
                    detection: 1.,
                    angle: 125.,
                    xy: obj.bounding_box_exact().center()[..2].try_into().unwrap(),
                }
            }
            _ => return Err("Unknown tool".into()),
        })
    }
    fn apply(&self, s: &mut Scene, i: usize, choice: usize) -> Result<(), String> {
        if let Self::Assemble { planes, selected } = self {
            use glam::{DMat3, DQuat, DVec3};
            let j = *s.selected.last().unwrap();
            let plane = |side: usize, index: usize| {
                let p = planes[side][selected[side]];
                let t = s.model.objects[index].instances[0].transform;
                // The inverse rows become columns for the normal transform.
                let n = DMat3::from_cols_array_2d(&t.block_inverse()) * DVec3::from(p.normal);
                (DVec3::from(t.transform_point(p.center)), n.normalize())
            };
            let (target, normal) = plane(0, i);
            let (start, moving) = plane(1, j);
            if !normal.is_finite() || !moving.is_finite() {
                return Err("Invalid face normal".into());
            }
            let rotation = DQuat::from_rotation_arc(moving, -normal);
            let rows = DMat3::from_quat(rotation).transpose().to_cols_array_2d();
            let mut delta = orca_geometry::Transformation::from_linear(rows);
            delta.set_offset((target - rotation * start).to_array());
            let t = &mut s.model.objects[j].instances[0].transform;
            *t = delta.compose(*t);
            return Ok(());
        }
        if matches!(self, Self::Boolean) {
            let j = *s.selected.last().unwrap();
            let (kind, name) = match choice {
                0 => (orca_edit::BooleanOp::Union, "Union"),
                1 => (orca_edit::BooleanOp::Difference, "Difference"),
                _ => (orca_edit::BooleanOp::Intersection, "Intersection"),
            };
            let mesh = orca_edit::boolean_mesh(
                &s.model.objects[i].mesh(),
                &s.model.objects[j].mesh(),
                kind,
                orca_edit::BooleanBackend::Cgal,
                crate::edit_worker::progress,
            )?;
            if mesh.indices().is_empty() {
                return Err("Empty result".into());
            }
            s.model.objects.remove(j);
            let obj = &mut s.model.objects[i];
            let mut mesh = mesh;
            mesh.transform(obj.instances[0].transform.inverse(), true);
            obj.volumes.clear();
            obj.add_volume(mesh, orca_model::ModelVolumeType::ModelPart).name = name.into();
            obj.input_file.clear();
            s.selected = [i].into();
            return Ok(());
        }
        let obj = &mut s.model.objects[i];
        match self {
            Self::Assemble { .. } | Self::Boolean => unreachable!(),
            Self::Text { target, layout, side, surface, value, font, size, depth, negative } => {
                let bytes = std::fs::read(font).map_err(|e| e.to_string())?;
                let shapes = orca_edit::emboss::layout_text(
                    &bytes,
                    value,
                    *size,
                    &layout.properties,
                    crate::edit_worker::progress,
                )?;
                let paths = shapes.into_iter().flat_map(|g| g.shape).collect::<Vec<_>>();
                if paths.is_empty() {
                    return Err("No printable characters".into());
                }
                let scale = orca_edit::emboss::text_scale(&bytes, *size)?;
                let previous = target.map(|index| obj.volumes.remove(index));
                let instance = obj.instances[0].transform;
                let frame = if *surface { side.frame() } else { Side::Top.frame() };
                let local = frame.inverse().compose(instance);
                let mut base = obj.raw_mesh();
                base.transform(local, true);
                let (lo, hi) = base.bounds();
                let center = previous
                    .as_ref()
                    .map(|v| local.compose(v.transform))
                    .filter(|t| Side::from_frame(*t) == Side::Top)
                    .map_or_else(
                        || std::array::from_fn(|j| (f64::from(lo[j]) + f64::from(hi[j])) * 0.5),
                        |t| t.offset(),
                    );
                let [x, y, _] = center;
                let mut mesh = if *surface {
                    orca_edit::emboss::surface::cut_surface(&paths, scale, [x, y], &base, crate::edit_worker::progress)?
                        .model(*depth as f32, *negative)?
                } else {
                    let mut t = orca_geometry::Transformation::default();
                    t.set_scaling_factor([scale, scale, 1.]);
                    t.set_offset([x, y, f64::from(hi[2]) - if *negative { *depth } else { 0. }]);
                    orca_edit::emboss::polygons_to_model(&paths, t, [0., 0., *depth], crate::edit_worker::progress)?
                };
                let kind = if *negative {
                    orca_model::ModelVolumeType::NegativeVolume
                } else {
                    orca_model::ModelVolumeType::ModelPart
                };
                // Keep the alignment origin stable when the text width changes.
                let anchor = [x, y, f64::from(hi[2])];
                mesh.translate(anchor.map(|v| -(v as f32)));
                let v = obj.add_shared_volume(Arc::new(mesh), kind);
                v.transform.set_offset(anchor);
                v.transform = local.inverse().compose(v.transform);
                v.name.clone_from(value);
                v.text_configuration = Some(orca_model::TextConfiguration {
                    properties: layout.properties.clone(),
                    text: value.clone(),
                    size_in_mm: *size,
                    source: orca_model::FontSource::FilePath,
                    path: font.to_string_lossy().into_owned(),
                    ..Default::default()
                });
                v.emboss_shape = Some(orca_model::EmbossShape {
                    scale,
                    depth: *depth,
                    use_surface: *surface,
                    final_shape: paths,
                    ..Default::default()
                });
                if let (Some(index), Some(old)) = (*target, previous) {
                    v.id = old.id;
                    v.config = old.config;
                    v.material_id = old.material_id;
                    let replacement = obj.volumes.pop().unwrap();
                    obj.volumes.insert(index, replacement);
                }
            }
            Self::Face(planes) => orca_edit::lay_on_face(obj, 0, planes[choice].normal)?,
            Self::Window(g) => return g.apply(s),
            Self::Svg { file, depth, negative, scale } => {
                use orca_edit::emboss;
                let data = std::fs::read(file).map_err(|e| e.to_string())?;
                let paths = orca_geometry::union_ex(&emboss::svg_polygons(&data, 1000., 0.1, |_| {
                    crate::edit_worker::progress(0, 0)
                })?);
                if paths.is_empty() {
                    return Err("No filled outlines".into());
                }
                let factor = scale * 25.4 / 9600000.;
                let matrix =
                    orca_geometry::Transformation::from_linear([[factor, 0., 0.], [0., factor, 0.], [0., 0., 1.]]);
                let mut mesh =
                    emboss::polygons_to_model(&paths, matrix, [0., 0., depth + 0.01], crate::edit_worker::progress)?;
                let (lo, hi) = mesh.bounds();
                let bounds = obj.bounding_box_exact();
                let [x, y, _] = bounds.center();
                let mut t = orca_geometry::Transformation::default();
                t.set_offset([
                    x - f64::from(lo[0] + hi[0]) * 0.5,
                    y - f64::from(lo[1] + hi[1]) * 0.5,
                    bounds.max[2] - if *negative { *depth } else { 0.01 },
                ]);
                mesh.transform(obj.instances[0].transform.inverse().compose(t), true);
                let kind = if *negative {
                    orca_model::ModelVolumeType::NegativeVolume
                } else {
                    orca_model::ModelVolumeType::ModelPart
                };
                obj.add_volume(mesh, kind).name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            }
            Self::Ears { radius, detection, angle, xy } => {
                if choice == 2 {
                    let pos =
                        obj.instances[0].transform.inverse().transform_point([xy[0], xy[1], 0.]).map(|x| x as f32);
                    if !orca_edit::add_brim_ear(obj, orca_model::BrimPoint { pos, head_front_radius: *radius }) {
                        return Err("Point already exists".into());
                    }
                    return Ok(());
                }
                if choice >= 3 {
                    obj.brim_points.remove(choice - 3);
                    return Ok(());
                }
                if choice == 0 {
                    obj.brim_points.clear();
                } else {
                    orca_edit::auto_brim_ears(obj, 0, *detection, *angle, *radius, crate::edit_worker::progress)?;
                }
            }
        }
        Ok(())
    }
}

impl App {
    pub(super) fn begin_operation(&mut self, id: &'static str) {
        self.prepare.ear_drag = None;
        let Some(&i) = self.editor.scene.selected.first() else {
            return;
        };
        if id == "gizmo_emboss" {
            let font = self.root.join("fonts/HarmonyOS_Sans_SC_Regular.ttf");
            self.prepare.operation = Some((
                i,
                self.editor.revision,
                Operation::Text {
                    layout: Default::default(),
                    side: Side::Top,
                    target: None,
                    surface: false,
                    value: String::new(),
                    font,
                    size: 10.,
                    depth: 1.,
                    negative: false,
                },
            ));
            return;
        }
        if self.prepare.window().is_some_and(|g| g.id == id) {
            self.prepare.operation = None;
            return;
        }
        if gizmo::window(id) {
            self.prepare.operation = gizmo::Gizmo::new(id, &self.editor.scene, i)
                .map(|g| (i, self.editor.revision, Operation::Window(Box::new(g.with_zoom(self.camera.zoom)))));
            return;
        }
        match Operation::new(id, &self.editor.scene, i) {
            Ok(op) => self.prepare.operation = Some((i, self.editor.revision, op)),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn operation_dialog(&mut self, ctx: &Context) {
        if self.prepare.window().is_some() {
            return;
        }
        let Some((i, revision, mut op)) = self.prepare.operation.take() else {
            return;
        };
        if revision != self.editor.revision {
            return;
        }
        let mut selected = None;
        let mut closed = false;
        let tr = |label| self.cat.tr(label).to_owned();
        let ears = matches!(op, Operation::Ears { .. });
        let controls = |ui: &mut Ui| {
            match &mut op {
                Operation::Assemble { planes, selected: indices } => {
                    ui.heading(tr("Assemble"));
                    for (side, faces) in planes.iter().enumerate() {
                        ui.label(
                            &self.editor.scene.model.objects
                                [if side == 0 { i } else { *self.editor.scene.selected.last().unwrap() }]
                            .name,
                        );
                        ScrollArea::vertical().id_salt(side).max_height(145.).show(ui, |ui| {
                            for (index, face) in faces.iter().enumerate() {
                                let [x, y, z] = face.normal;
                                ui.selectable_value(
                                    &mut indices[side],
                                    index,
                                    format!("{:.2} mm²    ({x:.2}, {y:.2}, {z:.2})", face.area),
                                );
                            }
                        });
                    }
                    if ui.button(tr("Coincide")).clicked() {
                        selected = Some(0);
                    }
                }
                Operation::Boolean => {
                    ui.heading(tr("Mesh boolean"));
                    for (index, label) in ["Union", "Difference", "Intersection"].iter().enumerate() {
                        if ui.button(tr(label)).clicked() {
                            selected = Some(index);
                        }
                    }
                }
                Operation::Text { target, layout, side, surface, value, font, size, depth, negative } => {
                    ui.heading(tr("Text"));
                    let o = &self.editor.scene.model.objects[i];
                    let old = *target;
                    ComboBox::from_id_salt("text target")
                        .selected_text(target.map_or("New text", |j| o.volumes[j].name.as_str()))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(target, None, "New text");
                            for (j, v) in o.volumes.iter().enumerate().filter(|(_, v)| v.text_configuration.is_some()) {
                                ui.selectable_value(target, Some(j), &v.name);
                            }
                        });
                    if old != *target
                        && let Some(j) = *target
                    {
                        let v = &o.volumes[j];
                        let tc = v.text_configuration.as_ref().unwrap();
                        layout.properties.clone_from(&tc.properties);
                        layout.spacing = None;
                        value.clone_from(&tc.text);
                        *side = Side::from_frame(o.instances[0].transform.compose(v.transform));
                        *size = tc.size_in_mm;
                        *font = PathBuf::from(&tc.path);
                        *depth = v.emboss_shape.as_ref().map_or(1., |e| e.depth);
                        *surface = v.emboss_shape.as_ref().is_some_and(|e| e.use_surface);
                        *negative = !v.is_model_part();
                    }
                    ui.text_edit_multiline(value);
                    ui.checkbox(surface, tr("Use surface"));
                    if *surface {
                        ComboBox::from_id_salt("text surface").selected_text(tr(side.label())).show_ui(ui, |ui| {
                            for s in Side::ALL {
                                ui.selectable_value(side, s, tr(s.label()));
                            }
                        });
                    }
                    if ui.button(font.file_name().unwrap_or_default().to_string_lossy()).clicked() {
                        match dialog::pick("*.ttf *.TTF *.otf *.OTF") {
                            Ok(Some(path)) => {
                                *font = path;
                                layout.spacing = None;
                                layout.properties.collection_number = None;
                            }
                            Err(e) => self.message = e,
                            _ => {}
                        }
                    }
                    layout.controls(ui, font, value.contains('\n'));
                    ui.add(Slider::new(size, 1.0..=100.).text(tr("Height")).suffix(" mm"));
                    ui.add(Slider::new(depth, 0.1..=20.).text(tr("Depth")).suffix(" mm"));
                    ui.checkbox(negative, tr("Engrave"));
                    if ui.add_enabled(!value.trim().is_empty() && font.is_file(), Button::new(tr("Apply"))).clicked() {
                        selected = Some(0);
                    }
                }
                Operation::Face(planes) => {
                    ui.heading(tr("Place on face"));
                    ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                        for (j, p) in planes.iter().enumerate() {
                            let [x, y, z] = p.normal;
                            if ui.button(format!("{:.2} mm²    ({x:.2}, {y:.2}, {z:.2})", p.area)).clicked() {
                                selected = Some(j);
                            }
                        }
                    });
                }
                Operation::Window(_) => unreachable!(),
                Operation::Svg { file, depth, negative, scale } => {
                    ui.heading(tr("SVG"));
                    if ui.button(if file.is_file() { file.display().to_string() } else { tr("Load SVG") }).clicked() {
                        match dialog::pick("*.svg *.SVG") {
                            Ok(Some(path)) => *file = path,
                            Err(e) => self.message = e,
                            _ => {}
                        }
                    }
                    ui.add(DragValue::new(scale).range(0.01..=10000.).prefix(tr("Scale")).suffix("%"));
                    ui.add(DragValue::new(depth).speed(0.1).range(0.01..=100.).prefix(tr("Depth")).suffix(" mm"));
                    ui.checkbox(negative, tr("Engrave"));
                    if ui.add_enabled(file.is_file(), Button::new(tr("Apply"))).clicked() {
                        selected = Some(0);
                    }
                }
                Operation::Ears { radius, detection, angle, xy } => {
                    ui.heading(tr("Brim ears"));
                    ui.add(Slider::new(radius, 0.1..=100.).text(tr("Radius")).suffix(" mm"));
                    ui.add(Slider::new(detection, 0.0..=100.).text(tr("Detection radius")).suffix(" mm"));
                    ui.add(Slider::new(angle, 0.0..=180.).text(tr("Max angle")).suffix("°"));
                    ui.horizontal(|ui| {
                        for (v, label) in xy.iter_mut().zip(["X ", "Y "]) {
                            ui.add(DragValue::new(v).speed(0.1).prefix(label).suffix(" mm"));
                        }
                        if ui.button(tr("Add point")).clicked() {
                            selected = Some(2);
                        }
                    });
                    let obj = &self.editor.scene.model.objects[i];
                    ScrollArea::vertical().max_height(140.).show(ui, |ui| {
                        for (j, p) in obj.brim_points.iter().enumerate() {
                            let [x, y, _] = obj.instances[0].transform.transform_point_f32(p.pos);
                            if ui.button(format!("{} ({x:.2}, {y:.2})", tr("Remove"))).clicked() {
                                selected = Some(j + 3);
                            }
                        }
                    });
                    if ui.button(tr("Auto-generate points")).clicked() {
                        selected = Some(1);
                    }
                    if ui.button(tr("Remove all points")).clicked() {
                        selected = Some(0);
                    }
                }
            }
            closed = ui.button(tr(if ears { "Done" } else { "Cancel" })).clicked();
        };
        let dismiss = if ears {
            Window::new(tr("Brim ears")).default_pos(pos2(8., 110.)).show(ctx, controls);
            ctx.input(|i| i.key_pressed(Key::Escape))
        } else {
            Modal::new(Id::new("object tool")).show(ctx, controls).should_close()
        };
        if let Some(choice) = selected {
            if matches!(op, Operation::Text { .. } | Operation::Svg { .. } | Operation::Boolean)
                || (ears && choice == 1)
            {
                self.run_edit(ctx, move |s| op.apply(s, i, choice));
            } else if let Err(e) = self.editor.edit(|s| op.apply(s, i, choice)) {
                self.message = e;
            }
        } else if !closed && !dismiss {
            self.prepare.operation = Some((i, revision, op));
        }
    }
    pub(super) fn speed_dial(&mut self, ctx: &Context) {
        let Some(mut query) = self.prepare.search.take() else {
            return;
        };
        let mut choice = None;
        let modal = Modal::new(Id::new("speed dial")).show(ctx, |ui| {
            ui.heading(self.tr("Speed Dial"));
            let search =
                ui.add(TextEdit::singleline(&mut query).hint_text(self.tr("Search actions")).desired_width(380.));
            search.request_focus();
            let lower = query.to_lowercase();
            let mut first = true;
            ScrollArea::vertical().max_height(360.).show(ui, |ui| {
                let mut items =
                    shortcuts().filter(|(id, _, _)| *id != "speed_dial" && self.enabled(id)).collect::<Vec<_>>();
                let recent = self
                    .desktop
                    .text("speed_dial_recent")
                    .split(';')
                    .take(self.desktop.number("speed_dial_recent_count", 5) as usize)
                    .collect::<Vec<_>>();
                items.sort_by_key(|(id, _, _)| recent.iter().position(|name| name == id).unwrap_or(usize::MAX));
                for (id, label, key) in items {
                    let label = self.tr(label);
                    if !label.to_lowercase().contains(&lower) {
                        continue;
                    }
                    if ui.add(Button::new(label).shortcut_text(key)).clicked()
                        || (first && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        choice = Some(id);
                    }
                    first = false;
                }
            });
            if first {
                ui.label(self.tr("No actions yet"));
            }
        });
        if let Some(id) = choice {
            let recent = std::iter::once(id)
                .chain(self.desktop.text("speed_dial_recent").split(';').filter(|s| !s.is_empty() && *s != id))
                .take(20)
                .collect::<Vec<_>>()
                .join(";");
            self.desktop.config.settings["app"]["speed_dial_recent"] = recent.into();
            self.desktop.dirty = true;
            self.action(id, ctx);
        } else if !modal.should_close() {
            self.prepare.search = Some(query);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boolean_two_disjoint_meshes() -> Result<(), String> {
        let mut e = Editor::default();
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(path)?;
        e.load(path)?;
        e.transform(scene::Tool::Move, 0, 50., false)?;
        e.command("select_all")?;
        let before = e.scene.model.bounding_box_exact();
        let op = Operation::new("gizmo_assembly", &e.scene, 0)?;
        e.edit(|s| op.apply(s, 0, 0))?;
        let a = e.scene.model.objects[0].bounding_box_exact();
        let b = e.scene.model.objects[1].bounding_box_exact();
        let delta = glam::DVec3::from(a.center()) - glam::DVec3::from(b.center());
        assert!((delta.length() - a.size()[0]).abs() < 1e-5);
        e.command("undo")?;
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        e.edit(|s| Operation::Boolean.apply(s, 0, 0))?;
        assert_eq!(e.scene.model.objects.len(), 1);
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects.len(), 2);
        Ok(())
    }
    #[test]
    fn multiline_font_matches_cpp() {
        use std::fmt::Write;
        let fonts = FontDefinitions::default();
        let font = &fonts.font_data[&fonts.families[&FontFamily::Monospace][0]];
        for (mode, properties, expected) in [
            (
                "text",
                orca_model::FontProperties::default(),
                include_str!("../../../oracle/edit/multiline_expected.txt"),
            ),
            (
                "align",
                orca_model::FontProperties {
                    char_gap: Some(31),
                    line_gap: Some(-81),
                    align: (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top),
                    ..Default::default()
                },
                include_str!("../../../oracle/edit/aligned_expected.txt"),
            ),
        ] {
            let mut out = String::from(mode);
            for glyph in
                orca_edit::emboss::layout_text(font.font.as_ref(), "Hi\nII", 5., &properties, |_, _| true).unwrap()
            {
                write!(out, " g{}", glyph.letter as u32).unwrap();
                for poly in glyph.shape {
                    for ring in std::iter::once(poly.contour).chain(poly.holes) {
                        out.push_str(" p");
                        for p in ring.points {
                            write!(out, " {} {}", p.x, p.y).unwrap();
                        }
                    }
                }
            }
            out.push('\n');
            assert_eq!(out, expected);
        }
    }
    #[test]
    fn surface_text_edit_and_reopen() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let obj = &mut e.scene.model.objects[0];
        obj.volumes[0].mesh = Arc::new(orca_mesh::its_make_sphere(15., 0.1));
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), fonts.font_data[&fonts.families[&FontFamily::Monospace][0]].font.as_ref()).unwrap();
        let op = |target, value: &str| Operation::Text {
            layout: Box::new(Layout {
                properties: orca_model::FontProperties {
                    char_gap: Some(31),
                    line_gap: Some(-81),
                    align: (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top),
                    ..Default::default()
                },
                spacing: None,
            }),
            side: Side::Top,
            target,
            surface: true,
            font: file.path().into(),
            value: value.into(),
            size: 4.,
            depth: 1.,
            negative: false,
        };
        e.edit(|s| op(None, "Hi").apply(s, 0, 0))?;
        let id = e.scene.model.objects[0].volumes[1].id;
        e.edit(|s| op(Some(1), "Hi\nII").apply(s, 0, 0))?;
        let obj = &e.scene.model.objects[0];
        assert_eq!(obj.volumes.len(), 2);
        let v = &obj.volumes[1];
        assert_eq!(v.id, id);
        let (lo, hi) = v.mesh.bounds();
        assert!(hi[2] - lo[2] > 1.05);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text.3mf");
        job::save_new(&path, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&path)?;
        let v = &copy.scene.model.objects[0].volumes[1];
        assert_eq!(v.text_configuration.as_ref().unwrap().text, "Hi\nII");
        let props = &v.text_configuration.as_ref().unwrap().properties;
        assert_eq!(props.char_gap, Some(31));
        assert_eq!(props.line_gap, Some(-81));
        assert_eq!(props.align, (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top));
        assert!(v.emboss_shape.as_ref().unwrap().use_surface);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[1].text_configuration.as_ref().unwrap().text, "Hi");
        Ok(())
    }
    #[test]
    fn surface_sides_round_trip() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let font = dir.path().join("Hack.ttf");
        std::fs::write(&font, FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
        for side in Side::ALL {
            for negative in [false, true] {
                let mut e = Editor::default();
                e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
                let o = &e.scene.model.objects[0];
                let mut base = o.raw_mesh();
                base.transform(side.frame().inverse().compose(o.instances[0].transform), true);
                let z = base.bounds().1[2];
                let op = Operation::Text {
                    layout: Default::default(),
                    target: None,
                    side,
                    surface: true,
                    font: font.clone(),
                    value: "O".into(),
                    size: 5.,
                    depth: 1.,
                    negative,
                };
                e.edit(|s| op.apply(s, 0, 0))?;
                let path = dir.path().join(format!("{side:?}-{negative}.3mf"));
                job::save_new(&path, &e.scene.project()?)?;
                let mut copy = Editor::default();
                copy.load(&path)?;
                let o = &copy.scene.model.objects[0];
                let v = &o.volumes[1];
                let world = o.instances[0].transform.compose(v.transform);
                assert_eq!(Side::from_frame(world), side);
                let mut mesh = (*v.mesh).clone();
                mesh.transform(side.frame().inverse().compose(world), true);
                let (lo, hi) = mesh.bounds();
                let (back, front) = if negative { (-1., 0.015) } else { (-0.015, 1.) };
                assert!(
                    (lo[2] - z - back).abs() < 1e-4 && (hi[2] - z - front).abs() < 1e-4,
                    "{side:?} {negative} {lo:?} {hi:?} {z}"
                );
                let mut edges = std::collections::HashSet::new();
                for &[a, b, c] in mesh.indices() {
                    for (i, j) in [(a, b), (b, c), (c, a)] {
                        assert!(edges.remove(&(j, i)) || edges.insert((i, j)));
                    }
                }
                assert!(edges.is_empty());
                e.command("undo")?;
                assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
            }
        }
        Ok(())
    }
    #[test]
    fn raised_text_on_cube() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        let font = &fonts.font_data[&fonts.families[&FontFamily::Monospace][0]];
        std::fs::write(file.path(), font.font.as_ref()).unwrap();
        let op = Operation::Text {
            layout: Default::default(),
            side: Side::Top,
            target: None,
            surface: false,
            font: file.path().into(),
            value: "Hi".into(),
            size: 5.,
            depth: 1.,
            negative: false,
        };
        let before = e.scene.model.bounding_box_exact();
        e.edit(|s| op.apply(s, 0, 0))?;
        assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
        assert!((e.scene.model.bounding_box_exact().max[2] - before.max[2] - 1.).abs() < 1e-4);
        e.command("undo")?;
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        Ok(())
    }
    #[test]
    fn apply_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let bounds = e.scene.model.bounding_box_exact();
        for (tool, choice) in [("gizmo_cut", 0), ("gizmo_flatten", 0), ("gizmo_brim_ears", 1)] {
            let op = Operation::new(tool, &e.scene, 0)?;
            e.edit(|s| op.apply(s, 0, choice))?;
            let objects = &e.scene.model.objects;
            match tool {
                "gizmo_cut" => {
                    assert_eq!(objects.len(), 2);
                    for obj in objects {
                        assert!((obj.bounding_box_exact().size()[2] - bounds.size()[2] / 2.).abs() < 1e-4);
                    }
                }
                "gizmo_flatten" => assert!(objects[0].bounding_box_exact().min[2].abs() < 1e-5),
                _ => assert!(!objects[0].brim_points.is_empty()),
            }
            e.command("undo")?;
            assert_eq!(e.scene.model.bounding_box_exact(), bounds);
            assert!(e.scene.model.objects[0].brim_points.is_empty());
        }
        Ok(())
    }

    #[test]
    fn svg_and_manual_ears() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(),br#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><path d="M0 0L96 0L96 96L0 96Z"/></svg>"#).unwrap();
        for negative in [false, true] {
            let op = Operation::Svg { file: file.path().into(), scale: 50., depth: 1., negative };
            e.edit(|s| op.apply(s, 0, 0))?;
            let part = &e.scene.model.objects[0].volumes[1];
            assert_eq!(part.is_model_part(), !negative);
            let (min, max) = part.mesh.bounds();
            assert!((max[0] - min[0] - 12.7).abs() < 0.001);
            e.command("undo")?;
            assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
        }
        let op = Operation::new("gizmo_brim_ears", &e.scene, 0)?;
        e.edit(|s| op.apply(s, 0, 2))?;
        assert!(e.edit(|s| op.apply(s, 0, 2)).is_err());
        e.edit(|s| op.apply(s, 0, 3))?;
        assert!(e.scene.model.objects[0].brim_points.is_empty());
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].brim_points.len(), 1);
        e.command("undo")?;
        assert!(e.scene.model.objects[0].brim_points.is_empty());
        Ok(())
    }

    #[test]
    fn text_from_font_creates_engraving() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let font = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(font.path(), FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
        let op = Operation::Text {
            layout: Default::default(),
            side: Side::Top,
            target: None,
            surface: false,
            font: font.path().into(),
            value: "A".into(),
            size: 5.,
            depth: 1.,
            negative: true,
        };
        let top = e.scene.model.objects[0].raw_mesh_bounding_box().max[2];
        e.edit(|s| op.apply(s, 0, 0))?;
        let v = &e.scene.model.objects[0].volumes[1];
        assert_eq!(v.kind, orca_model::ModelVolumeType::NegativeVolume);
        assert!(!v.mesh.indices().is_empty());
        assert!((v.transform.offset()[2] + f64::from(v.mesh.bounds().0[2]) - (top - 1.)).abs() < 0.0001);
        Ok(())
    }
}
