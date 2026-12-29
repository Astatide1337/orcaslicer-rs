//! Single-object tools. Apply the completed operation in one undo record.
use super::*;
use orca_edit::{Cut, CutSide};
use scene::Scene;

pub(super) enum Operation {
    Face(Vec<orca_edit::Plane>),
    Cut { z: f64, limits: [f64; 2], upper: bool, lower: bool },
    Ears { radius: f32, detection: f32, angle: f32 },
}

impl Operation {
    fn new(id: &str, s: &Scene, i: usize) -> Result<Self, String> {
        let obj = &s.model.objects[i];
        Ok(match id {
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
        let obj = &mut s.model.objects[i];
        match self {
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
