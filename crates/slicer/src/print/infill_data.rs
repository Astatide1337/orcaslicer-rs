//! PrintObject.cpp: assign connected mesh components to the closest sliced bodies.
use super::{InfillData, Layer, PrintObject, PrintSettings};
use orca_config::enums::InfillPattern::SupportCubic;
use orca_fill::adaptive::{Octree, adaptive_fill_line_spacing, to_octree, to_world};
use orca_geometry::*;
use orca_mesh::IndexedTriangleSet;
use std::{array::from_fn, sync::Arc};

impl Layer {
    pub fn separated_body_at(&self, q: Point, scale: Scale) -> Option<usize> {
        let mut best = scale.scale(1.);
        let mut found = None;
        for ((s, &id), &bounds) in
            self.lslices.iter().zip(&self.lslices_separated_component_ids).zip(&self.lslices_bboxes)
        {
            let mut b = bounds;
            b.offset(best.trunc());
            if !b.contains(q) {
                continue;
            }
            if s.contains(q, true) {
                return Some(id);
            }
            let d = s.point_projection(q).distance_to(q);
            if d < best {
                best = d;
                found = Some(id)
            }
        }
        found
    }
}
impl PrintObject {
    fn split_mesh_by_body(&self, mesh: &IndexedTriangleSet, scale: Scale) -> Vec<IndexedTriangleSet> {
        let count = self.separated_body_bboxes.len();
        let mut bodies = vec![IndexedTriangleSet::default(); count];
        for part in mesh.split() {
            let mut votes = vec![0; count];
            for i in (0..part.indices().len()).step_by((part.indices().len() / 8).max(1)) {
                let [a, b, d] = part.triangle(i).map(|v| v.map(f64::from));
                let normal: Vec3d = from_fn(|k| {
                    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
                    (b[i] - a[i]) * (d[j] - a[j]) - (b[j] - a[j]) * (d[i] - a[i])
                });
                let [x, y, z] = normal;
                let area = ((x * x + z * z) + y * y).sqrt();
                let inset = if area > 0. { self.config.layer_height / area } else { 0. };
                let c = to_world(from_fn(|k| (a[k] + b[k] + d[k]) / 3. - normal[k] * inset));
                let mut i = self.layers.partition_point(|l| l.slice_z < c[2]);
                if i == self.layers.len() || i > 0 && c[2] - self.layers[i - 1].slice_z < self.layers[i].slice_z - c[2]
                {
                    i -= 1
                }
                if let Some(b) =
                    self.layers[i].separated_body_at(Point::new(scale.scaled(c[0]), scale.scaled(c[1])), scale)
                {
                    votes[b] += 1
                }
            }
            if let Some((id, _)) = votes.iter().enumerate().rev().filter(|(_, n)| **n > 0).max_by_key(|(_, n)| **n) {
                bodies[id].merge(&part)
            }
        }
        bodies
    }
    pub fn prepare_adaptive_infill_data(
        &self,
        p: &PrintSettings,
        bridges: &[(&Surface, &Layer)],
        data: &mut InfillData,
    ) -> super::Result<()> {
        let scale = p.scale;
        let nozzle = p.config.nozzle_diameter.iter().copied().fold(0., f64::max);
        let settings: Vec<_> = self
            .regions
            .all
            .iter()
            .enumerate()
            .map(|(id, r)| {
                let filled =
                    self.layers.iter().any(|l| l.regions.get(id).is_some_and(|r| !r.fill_surfaces.surfaces.is_empty()));
                (adaptive_fill_line_spacing(&r.config, nozzle, filled), r.config.sparse_infill_pattern == SupportCubic)
            })
            .collect();
        data.octrees.clear();
        if self.layers.is_empty() || !settings.iter().any(|s| s.0 > 0.) {
            return Ok(());
        }
        let mut mesh = self.model.raw_indexed_triangle_set();
        if mesh.vertices().is_empty() {
            return Ok(());
        }
        let axes: [Vec3d; 3] = from_fn(|i| to_octree(from_fn(|j| if i == j { 1. } else { 0. })));
        let rotation = Transformation { matrix: from_fn(|i| [axes[0][i], axes[1][i], axes[2][i], 0.]) };
        mesh.transform(rotation.compose(self.trafo_centered(scale)), true);
        let bodies = if self.separated_body_bboxes.len() > 1 { self.split_mesh_by_body(&mesh, scale) } else { vec![] };
        let mut overhangs = vec![vec![]; bodies.len() + 1];
        for &(s, l) in bridges {
            let points = triangulate_expolygons_3d(
                std::slice::from_ref(&s.expolygon),
                (l.print_z - l.height) as f32 as f64,
                false,
                scale,
            )
            .map_err(|_| super::Error::Slicing("Could not triangulate a bridge for adaptive infill".into()))?;
            let body = l.separated_body_at(s.expolygon.contour.points[0], scale);
            for tri in points.chunks_exact(3) {
                let t = from_fn(|i| to_octree(tri[i]));
                overhangs[bodies.len()].push(t);
                if let Some(i) = body.filter(|&i| i < bodies.len()) {
                    overhangs[i].push(t)
                }
            }
        }
        for (id, &(spacing, support)) in settings.iter().enumerate() {
            if let Some(prev) = settings[..id].iter().position(|v| *v == (spacing, support)) {
                data.octrees.push(data.octrees[prev].clone());
                continue;
            }
            let mut trees = vec![];
            if spacing > 0. {
                let mut used = vec![false; bodies.len() + 1];
                if bodies.is_empty() {
                    used[0] = true
                } else {
                    for l in &self.layers {
                        for (_, reg) in l.regions.iter().enumerate().filter(|(r, _)| settings[*r] == settings[id]) {
                            for s in &reg.fill_surfaces.surfaces {
                                let b = l
                                    .separated_body_at(s.expolygon.contour.points[0], scale)
                                    .filter(|&i| !bodies[i].indices().is_empty())
                                    .unwrap_or(bodies.len());
                                used[b] = true;
                            }
                        }
                    }
                }
                for (i, needed) in used.into_iter().enumerate() {
                    if needed {
                        let part = bodies.get(i).unwrap_or(&mesh);
                        let tree = Octree::build(part.vertices(), part.indices(), &overhangs[i], spacing, support);
                        trees.push(((i < bodies.len()).then_some(i), Arc::new(tree)));
                    }
                }
            }
            data.octrees.push(trees)
        }
        Ok(())
    }
}
