//! GLGizmoCut3D::PartSelection. Only build a split preview on the first
//! successful secondary pick. The source scene remains intact until Apply.
use super::*;

pub(super) struct Parts {
    plane: Transformation,
    preview: orca_model::ModelObject,
    pub(super) scene: Scene,
    upper: Vec<bool>,
}

impl Parts {
    fn new(g: &Gizmo, scene: &Scene) -> Result<Self, String> {
        let o = &scene.model.objects[g.selected];
        let plane = g.cut_plane();
        let side = CutSide { keep: true, flip: false, place: false };
        let cut = Cut { upper: side, lower: side, plane, as_parts: true, keep_paint: false, ..g.cut };
        let mut preview =
            cut.perform_with_plane(o, crate::edit_worker::progress)?.into_iter().next().ok_or("No cut preview")?;
        for index in (0..preview.volumes.len()).rev() {
            preview.split_volume_with_paint(index, false).map_err(|_| "Cannot split cut preview")?;
        }
        let mut scene = scene.clone();
        scene.selected.clear();
        scene.focus = None;
        scene.model.objects.clear();
        let mut upper = vec![];
        let inverse = plane.inverse();
        for (index, v) in preview.volumes.iter().enumerate() {
            let local = inverse.compose(v.transform);
            let above = v
                .mesh
                .vertices()
                .iter()
                .map(|&p| local.transform_point_f32(p)[2])
                .find(|z| z.abs() > 1e-4)
                .is_none_or(|z| z > 0.);
            upper.push(above);
            if above {
                scene.selected.insert(index);
            }
            let mut part = orca_model::ModelObject::default();
            part.instances.push(preview.instances[0].clone());
            part.volumes.push(v.clone());
            scene.model.objects.push(part);
        }
        Ok(Self { plane, preview, scene, upper })
    }

    pub(super) fn turn_over(&mut self, plane: Transformation) {
        self.plane = plane;
        self.scene.selected.clear();
        for (index, upper) in self.upper.iter_mut().enumerate() {
            *upper = !*upper;
            if *upper {
                self.scene.selected.insert(index);
            }
        }
    }
    pub(super) fn valid(&self, g: &Gizmo) -> bool {
        self.plane == g.cut_plane() && g.joinery.mode == Joint::Plane && !g.cut.as_parts && g.joinery.placed.is_empty()
    }

    pub(super) fn both_sides(&self) -> bool {
        [true, false]
            .into_iter()
            .all(|side| self.preview.volumes.iter().zip(&self.upper).any(|(v, &s)| v.is_model_part() && s == side))
    }

    pub(super) fn perform(
        &self,
        cut: Cut,
        source: &orca_model::ModelObject,
    ) -> Result<Vec<orca_model::ModelObject>, String> {
        if !self.both_sides() {
            return Err("All parts are on the same side".into());
        }
        Ok(cut.perform_by_contour(source, &self.preview, &self.upper, crate::edit_worker::progress)?)
    }
}
impl Gizmo {
    pub(super) fn contour_pick(&mut self, scene: &Scene, m: Mat4, p: V2) -> Result<bool, String> {
        if self.joinery.mode != Joint::Plane || self.cut.as_parts {
            return Ok(false);
        }
        let first = self.parts.is_none();
        if first {
            if pick(scene, m, p).is_none_or(|h| h.object != self.selected) {
                return Ok(false);
            }
            self.parts = Some(Box::new(Parts::new(self, scene)?));
        }
        let parts = self.parts.as_mut().unwrap();
        let Some(hit) = pick(&parts.scene, m, p) else {
            if first {
                self.parts = None;
            }
            return Ok(false);
        };
        let side = &mut parts.upper[hit.object];
        *side = !*side;
        if *side {
            parts.scene.selected.insert(hit.object);
        } else {
            parts.scene.selected.remove(&hit.object);
        }
        Ok(true)
    }
    pub(crate) fn preview(&self) -> Option<&Scene> {
        self.parts.as_ref().map(|p| &p.scene).or(self.simplifier.scene.as_deref())
    }
}
