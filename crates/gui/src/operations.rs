//! Prepare tools. Apply the completed operation in one undo record.
use super::*;
use orca_edit::{Cut, CutSide};
use scene::Scene;

pub(super) enum Operation {
    Face(Vec<orca_edit::Plane>),
    Boolean,
    Assemble { planes: [Vec<orca_edit::Plane>; 2], selected: [usize; 2] },
    Text { value: String, font: PathBuf, size: f32, depth: f64, negative: bool },
    Cut { z: f64, limits: [f64; 2], upper: bool, lower: bool },
    Ears { radius: f32, detection: f32, angle: f32 },
}

impl Operation {
    fn new(id: &str, s: &Scene, i: usize) -> Result<Self, String> {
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
            "gizmo_cut" => {
                let b = obj.bounding_box_exact();
                Self::Cut { z: b.center()[2], limits: [b.min[2], b.max[2]], upper: true, lower: true }
            }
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
                Self::Ears { radius: ((8. * width) as f32).clamp(0.1, 100.), detection: 1., angle: 125. }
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
                |_, _| true,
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
            Self::Text { value, font, size, depth, negative } => {
                let bytes = std::fs::read(font).map_err(|e| e.to_string())?;
                let shapes = orca_edit::emboss::text_shapes(&bytes, value, *size, 0, |_, _| true)?;
                let paths = shapes.into_iter().flat_map(|g| g.shape).collect::<Vec<_>>();
                if paths.is_empty() {
                    return Err("No printable characters".into());
                }
                let mut mesh =
                    orca_edit::emboss::polygons_to_model(&paths, Default::default(), [0., 0., *depth], |_, _| true)?;
                let (lo, hi) = mesh.bounds();
                let scale = *size / (hi[1] - lo[1]);
                if !scale.is_finite() {
                    return Err("Invalid text size".into());
                }
                let mut t = orca_geometry::Transformation::default();
                t.set_scaling_factor([scale as f64, scale as f64, 1.]);
                let bounds = obj.bounding_box_exact();
                let [x, y, _] = bounds.center();
                t.set_offset([x, y, bounds.max[2] - if *negative { *depth } else { 0. }]);
                mesh.transform(obj.instances[0].transform.inverse().compose(t), true);
                let kind = if *negative {
                    orca_model::ModelVolumeType::NegativeVolume
                } else {
                    orca_model::ModelVolumeType::ModelPart
                };
                obj.add_volume(mesh, kind).name.clone_from(value);
            }
            Self::Face(planes) => orca_edit::lay_on_face(obj, 0, planes[choice].normal)?,
            Self::Cut { z, upper, lower, .. } => {
                let mut cut = Cut {
                    instance: 0,
                    plane: Default::default(),
                    upper: CutSide { keep: *upper, flip: false, place: true },
                    lower: CutSide { keep: *lower, flip: false, place: false },
                    as_parts: false,
                    keep_paint: true,
                    create_dowels: false,
                    connector_start: None,
                };
                cut.plane.set_offset([0., 0., z - obj.instances[0].transform.offset()[2]]);
                let parts = cut.perform_with_plane(obj, |_, _| true)?;
                if parts.is_empty() {
                    return Err("Cut failed".into());
                }
                s.selected = (i..i + parts.len()).collect();
                s.model.objects.splice(i..=i, parts);
            }
            Self::Ears { radius, detection, angle } => {
                if choice == 0 {
                    obj.brim_points.clear();
                } else {
                    orca_edit::auto_brim_ears(obj, 0, *detection, *angle, *radius, |_, _| true)?;
                }
            }
        }
        Ok(())
    }
}

impl App {
    pub(super) fn begin_operation(&mut self, id: &str) {
        let Some(&i) = self.editor.scene.selected.first() else {
            return;
        };
        if id == "gizmo_emboss" {
            let font = self.root.join("fonts/HarmonyOS_Sans_SC_Regular.ttf");
            self.prepare.operation = Some((
                i,
                self.editor.revision,
                Operation::Text { value: String::new(), font, size: 10., depth: 1., negative: false },
            ));
            return;
        }
        match Operation::new(id, &self.editor.scene, i) {
            Ok(op) => self.prepare.operation = Some((i, self.editor.revision, op)),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn operation_dialog(&mut self, ctx: &Context) {
        let Some((i, revision, mut op)) = self.prepare.operation.take() else {
            return;
        };
        if revision != self.editor.revision {
            return;
        }
        let mut selected = None;
        let mut closed = false;
        let tr = |label| self.cat.tr(label).to_owned();
        let response = Modal::new(Id::new("object tool")).show(ctx, |ui| {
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
                Operation::Text { value, font, size, depth, negative } => {
                    ui.heading(tr("Text"));
                    ui.text_edit_singleline(value);
                    if ui.button(font.file_name().unwrap_or_default().to_string_lossy()).clicked() {
                        match dialog::pick("*.ttf *.TTF") {
                            Ok(Some(path)) => *font = path,
                            Err(e) => self.message = e,
                            _ => {}
                        }
                    }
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
                Operation::Cut { z, limits, upper, lower } => {
                    ui.heading(tr("Cut"));
                    ui.add(Slider::new(z, limits[0]..=limits[1]).text(tr("Cut position")).suffix(" mm"));
                    ui.checkbox(upper, tr("Upper part"));
                    ui.checkbox(lower, tr("Lower part"));
                    if ui
                        .add_enabled(
                            (*upper || *lower) && *z > limits[0] && *z < limits[1],
                            Button::new(tr("Perform cut")),
                        )
                        .clicked()
                    {
                        selected = Some(0);
                    }
                }
                Operation::Ears { radius, detection, angle } => {
                    ui.heading(tr("Brim ears"));
                    ui.add(Slider::new(radius, 0.1..=100.).text(tr("Radius")).suffix(" mm"));
                    ui.add(Slider::new(detection, 0.0..=100.).text(tr("Detection radius")).suffix(" mm"));
                    ui.add(Slider::new(angle, 0.0..=180.).text(tr("Max angle")).suffix("°"));
                    if ui.button(tr("Auto-generate points")).clicked() {
                        selected = Some(1);
                    }
                    if ui.button(tr("Remove all points")).clicked() {
                        selected = Some(0);
                    }
                }
            }
            closed = ui.button(tr("Cancel")).clicked();
        });
        if let Some(choice) = selected {
            if let Err(e) = self.editor.edit(|s| op.apply(s, i, choice)) {
                self.message = e;
            }
        } else if !closed && !response.should_close() {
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
                for (id, label, key) in shortcuts().filter(|(id, _, _)| *id != "speed_dial" && self.enabled(id)) {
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
    fn raised_text_on_cube() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        let font = &fonts.font_data[&fonts.families[&FontFamily::Monospace][0]];
        std::fs::write(file.path(), font.font.as_ref()).unwrap();
        let op = Operation::Text { font: file.path().into(), value: "Hi".into(), size: 5., depth: 1., negative: false };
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
}
