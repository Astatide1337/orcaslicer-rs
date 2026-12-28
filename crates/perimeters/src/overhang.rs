//! PerimeterGenerator.cpp support checks and deferred wall ordering.
use crate::PerimeterGenerator;
use orca_geometry::*;
use orca_toolpath::*;

pub(crate) struct Support<'a> {
    pub fuzzy: crate::fuzzy::FuzzyLayer<'a>,
    pub lower: &'a [ExPolygon],
    pub grown: Option<Vec<Polygon>>,
    pub steep: [bool; 2],
}
impl PerimeterGenerator<'_> {
    pub(crate) fn support(&self) -> Support<'_> {
        let lower = self.lower.unwrap_or_default();
        let grown = if self.region.detect_overhang_wall && self.layer > self.object.raft_layers {
            let nozzle = &self.print.nozzle_diameter;
            let id = (self.region.outer_wall_filament_id - 1) as usize;
            let diameter = nozzle.get(id).or(nozzle.first()).copied().unwrap_or_default() as f32;
            Some(offset(lower, self.scale.scale((0.5 * diameter) as f64) as f32, Join::MITER))
        } else {
            None
        };
        Support { fuzzy: crate::fuzzy::FuzzyLayer::new(self), lower, grown, steep: [false; 2] }
    }
    pub(crate) fn segments(
        &self,
        polygon: &Polygon,
        hole: bool,
        attr: ExtrusionAttributes,
        support: &mut Support<'_>,
    ) -> Result<Vec<ExtrusionPath>, FlowError> {
        let reverse = self.region.overhang_reverse && self.layer % 2 == 1 && self.layer > self.object.raft_layers;
        let Some(grown) = &support.grown else {
            if reverse {
                support.steep = [true; 2]
            }
            return Ok(vec![attr.path(&polygon.split_at_index(0).unwrap())]);
        };
        let mut bbox = BoundingBox::from_points(&polygon.points, false);
        bbox.offset(self.scale.scaled_epsilon());
        let subject = std::slice::from_ref(polygon);
        if reverse && support.fuzzy.contour && (!hole || support.fuzzy.hole) {
            support.steep[hole as usize] = true
        }
        if reverse && !support.steep[hole as usize] {
            let threshold = self.region.overhang_reverse_threshold.abs_value(attr.width as f64);
            let lower = clip_all_to_bbox(support.lower, bbox, true);
            let delta = self.scale.scale(threshold - 0.5 * attr.width as f64);
            support.steep[hole as usize] =
                threshold < EPSILON || !diff_outlines(subject, &offset(&lower, delta as f32, Join::MITER)).is_empty();
        }
        let clip = clip_all_to_bbox(grown, bbox, false);
        let mut paths: Vec<_> = intersection_outlines(subject, &clip).iter().map(|p| attr.path(p)).collect();
        let flow = self.overhang;
        let bridge = ExtrusionAttributes {
            role: ExtrusionRole::OverhangPerimeter,
            width: flow.width,
            height: flow.height,
            mm3_per_mm: flow.mm3_per_mm()?,
        };
        paths.extend(diff_outlines(subject, &clip).iter().map(|p| bridge.path(p)));
        let start = paths.first().map(|p| p.polyline.points[0].xy());
        chain_and_reorder_extrusion_paths(&mut paths, start, self.scale);
        Ok(paths)
    }
    pub(crate) fn reorient(&self, entities: &mut [ExtrusionEntity], steep: [bool; 2]) {
        for e in entities {
            if let ExtrusionEntity::Loop(l) = e
                && steep[usize::from(l.loop_role & ExtrusionLoop::HOLE != 0)]
                && (!self.region.overhang_reverse_internal_only
                    || !l.paths.iter().any(|p| p.role == ExtrusionRole::ExternalPerimeter))
            {
                e.reverse()
            }
        }
    }
    pub(crate) fn defer(&self, entities: &mut [ExtrusionEntity]) {
        if !self.region.unsupported_wall_last {
            return;
        }
        let unsupported = |e: &ExtrusionEntity| matches!(e,ExtrusionEntity::Loop(l) if !l.paths.is_empty()&&l.paths.iter().all(|p|p.role==ExtrusionRole::OverhangPerimeter));
        entities.sort_by_key(|e| match e {
            ExtrusionEntity::Loop(l) if unsupported(e) => Some(std::cmp::Reverse(l.inset_idx)),
            _ => None,
        });
        let i = entities.partition_point(|e| !unsupported(e));
        if i == entities.len() {
            return;
        }
        let (anchors, loops) = entities.split_at_mut(i);
        let limit = 1.5 * self.outer.scaled_spacing(self.scale).max(self.inner.scaled_spacing(self.scale)) as f64;
        let mut lines = vec![];
        for e in anchors {
            e.collect_polylines(&mut lines)
        }
        let mut pending: Vec<_> = loops.iter_mut().collect();
        while !lines.is_empty() && !pending.is_empty() {
            let mut next = vec![];
            pending.retain(|e| {
                let p = e.as_polyline().unwrap();
                if p.points.iter().any(|&q| lines.iter().flat_map(MultiPoint::lines).any(|l| l.distance_to(q) < limit))
                {
                    next.push(p);
                    false
                } else {
                    true
                }
            });
            lines = next;
        }
        for e in pending {
            if let ExtrusionEntity::Loop(l) = e {
                l.print_after_infill = true
            }
        }
    }
}
