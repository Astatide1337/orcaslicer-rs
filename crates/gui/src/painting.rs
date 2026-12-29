//! Mesh hit testing and editing in the volume's coordinate system.
use super::*;
use glam::Mat4;
use orca_edit::{PaintChannel, PaintStroke, PaintTool};
use orca_model::{FacetsAnnotation, ModelVolume};

pub(super) struct Brush {
    pub channel: PaintChannel,
    pub kind: &'static str,
    radius: f32,
    state: u8,
}

pub(super) fn facets(v: &ModelVolume, channel: PaintChannel) -> &FacetsAnnotation {
    match channel {
        PaintChannel::Support => &v.supported_facets,
        PaintChannel::Seam => &v.seam_facets,
        PaintChannel::Colour => &v.mmu_segmentation_facets,
        PaintChannel::FuzzySkin => &v.fuzzy_skin_facets,
    }
}
pub(super) struct Hit {
    pub object: usize,
    volume: usize,
    instance: usize,
    facet: usize,
    pub world: Vec3,
    eye: Vec3,
}
pub(super) fn hit(scene: &scene::Scene, m: Mat4, p: V2) -> Option<Hit> {
    let mut nearest = 1.;
    let mut found = None;
    let inverse = m.inverse();
    for (object, o) in scene.model.objects.iter().enumerate() {
        for (instance, inst) in o.instances.iter().enumerate() {
            for (volume, v) in o.volumes.iter().enumerate().filter(|(_, v)| v.is_model_part()) {
                let transform = inst.transform.compose(v.transform);
                for (facet, f) in v.mesh.indices().iter().enumerate() {
                    let [a, b, c] = f
                        .map(|idx| m.project_point3(Vec3::from(transform.transform_point_f32(v.mesh.vertices()[idx]))));
                    let (u, v, w) = ((b - a).truncate(), (c - a).truncate(), p - a.truncate());
                    let d = u.perp_dot(v);
                    let (s, t) = (w.perp_dot(v) / d, u.perp_dot(w) / d);
                    let z = a.z + s * (b.z - a.z) + t * (c.z - a.z);
                    if s >= 0. && t >= 0. && s + t <= 1. && (0.0..nearest).contains(&z) {
                        nearest = z;
                        found = Some(Hit {
                            object,
                            volume,
                            instance,
                            facet,
                            world: inverse.project_point3(p.extend(z)),
                            eye: inverse.project_point3(p.extend(0.)),
                        });
                    }
                }
            }
        }
    }
    found
}

impl Brush {
    pub fn new(id: &str) -> Self {
        let channel = match id {
            "gizmo_fdm_supports" => PaintChannel::Support,
            "gizmo_seam" => PaintChannel::Seam,
            "gizmo_mmu_segmentation" => PaintChannel::Colour,
            _ => PaintChannel::FuzzySkin,
        };
        Self { channel, kind: "paint_tool_circle", radius: 1., state: 1 }
    }
    pub fn apply(&self, s: &mut scene::Scene, h: Hit, erase: bool, secondary: bool) -> Result<(), String> {
        let o = &mut s.model.objects[h.object];
        let v = &mut o.volumes[h.volume];
        let transform = o.instances[h.instance].transform.compose(v.transform);
        let local = transform.inverse();
        let tool = match self.kind {
            "paint_tool_sphere" => PaintTool::Sphere(self.radius),
            "paint_tool_fill" => PaintTool::Bucket { angle: 0., propagate: true },
            "paint_tool_gap_fill" => PaintTool::GapFill(self.radius),
            "paint_tool_height_range" => PaintTool::HeightRange { z: h.world.z, height: self.radius },
            "paint_tool_triangle" => PaintTool::Bucket { angle: 0., propagate: false },
            _ => PaintTool::Circle(self.radius),
        };
        let state = if erase {
            0
        } else if secondary && !matches!(self.channel, PaintChannel::Colour) {
            2
        } else {
            self.state
        };
        let stroke = PaintStroke {
            tool,
            facet: h.facet,
            hit: local.transform_point_f32(h.world.to_array()),
            eye: local.transform_point_f32(h.eye.to_array()),
            transform,
            clip: None,
            state,
            split: true,
            partial: false,
            highlight_degrees: 0.,
            up: [0., 0., 1.],
        };
        orca_edit::paint(v, self.channel, stroke, |_, _| true).map_err(str::to_owned)
    }
}

impl App {
    pub(super) fn brush_bar(&mut self, ui: &mut Ui) {
        let Some(brush) = &mut self.prepare.brush else {
            return;
        };
        let mut done = ui.input(|i| i.key_pressed(Key::Escape)) || self.editor.scene.selected.len() != 1;
        ui.horizontal_wrapped(|ui| {
            for (id, name, _) in shortcuts().filter(|r| r.0.starts_with("paint_tool_")) {
                ui.selectable_value(&mut brush.kind, id, self.cat.tr(name));
            }
            ui.add(DragValue::new(&mut brush.radius).range(0.1..=100.).speed(0.1).suffix(" mm"));
            if matches!(brush.channel, PaintChannel::Colour) {
                let n = self.settings.bundle.as_ref().map_or(1, |b| b.filament_names.len()).clamp(1, 32) as u8;
                ui.add(DragValue::new(&mut brush.state).range(1..=n).prefix(self.cat.tr("Filament")));
            }
            done |= ui.button(self.cat.tr("Done")).clicked();
        });
        if done {
            self.prepare.brush = None;
            self.view = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paint_project_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let camera =
            camera::Camera { target: Vec3::from_array(e.scene.center().map(|x| x as f32)), ..Default::default() };
        let m = camera.matrix(V2::splat(500.));
        let center = Vec3::from_array(e.scene.model.bounding_box_exact().center().map(|x| x as f32));
        for tool in ["gizmo_fdm_supports", "gizmo_seam", "gizmo_fuzzy_skin", "gizmo_mmu_segmentation"] {
            let brush = Brush::new(tool);
            let p = hit(&e.scene, m, m.project_point3(center).truncate()).ok_or("no mesh hit")?;
            e.edit(|s| brush.apply(s, p, false, false))?;
            let painted = facets(&e.scene.model.objects[0].volumes[0], brush.channel);
            assert!(painted.uses_state(1), "{tool}");
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("paint.3mf");
            job::save_new(&file, &e.scene.project()?)?;
            let mut copy = Editor::default();
            copy.load(&file)?;
            assert_eq!(painted, facets(&copy.scene.model.objects[0].volumes[0], brush.channel), "{tool}");
            e.command("undo")?;
            assert!(facets(&e.scene.model.objects[0].volumes[0], brush.channel).is_empty());
        }
        Ok(())
    }
}
