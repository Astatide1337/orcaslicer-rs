//! GLGizmoCut3D::PartSelection. Only build a split preview on the first
//! successful secondary pick. The source scene remains intact until Apply.
use super::*;

pub(super) struct Parts {
    plane: Transformation,
    /// The dovetails that were cut, which are not for choosing.
    groove: Option<Groove>,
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
        let groove = (g.joinery.mode == Joint::Groove).then_some(g.joinery.groove);
        let pieces = match groove {
            Some(groove) => cut.perform_with_groove(o, groove, crate::edit_worker::progress),
            None => cut.perform_with_plane(o, crate::edit_worker::progress),
        };
        let mut preview = pieces?.into_iter().next().ok_or("No cut preview")?;
        for index in (0..preview.volumes.len()).rev().filter(|_| groove.is_none()) {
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
            let side = || {
                let corners = v.mesh.vertices().iter();
                let mut heights = corners.map(|&p| local.transform_point_f32(p)[2]);
                heights.find(|z| z.abs() > 1e-4).is_none_or(|z| z > 0.)
            };
            let above = if groove.is_some() { v.from_upper } else { side() };
            upper.push(above);
            if above {
                scene.selected.insert(index);
            }
            let mut part = orca_model::ModelObject::default();
            part.instances.push(preview.instances[0].clone());
            part.volumes.push(v.clone());
            scene.model.objects.push(part);
        }
        Ok(Self { plane, groove, preview, scene, upper })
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
        let groove = (g.joinery.mode == Joint::Groove).then_some(g.joinery.groove);
        self.plane == g.cut_plane()
            && self.groove == groove
            && !g.cut.as_parts
            && (groove.is_some() || g.joinery.placed.is_empty())
    }

    /// Whether the parts go to the sides that were chosen for them.
    pub(super) fn chosen(&self) -> bool {
        self.groove.is_none()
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
    /// `reset_cut_by_contours`: a cut with dovetails shows its pieces while nothing is being moved.
    pub(super) fn show_dovetails(&mut self, scene: &Scene) -> bool {
        let o = &scene.model.objects[self.selected];
        let (mode, groove) = (self.joinery.mode, self.joinery.groove);
        if mode != Joint::Groove || self.parts.is_some() || !connectors::groove_fits(o, self.cut_plane(), groove) {
            return false;
        }
        self.parts = Parts::new(self, scene).ok().map(Box::new);
        self.parts.is_some()
    }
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
