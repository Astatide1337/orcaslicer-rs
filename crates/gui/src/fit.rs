//! `Selection::scale_to_fit_print_volume`, `free_print_volumes` in Plater.cpp.
use super::*;
use orca_geometry::{BoundingBoxf3 as Box3, Transformation};
use orca_plates::BuildVolumeType;
use scene::Scene;

const EPSILON: f64 = 1e-4;

/// Rectangles between the edges of the bed and of the excluded areas that touch no excluded area.
fn free(bed: Box3, excluded: &[Box3]) -> Vec<Box3> {
    let edges = |axis: usize| {
        let mut v = vec![bed.min[axis], bed.max[axis]];
        v.extend(
            excluded
                .iter()
                .flat_map(|e| [e.min[axis], e.max[axis]])
                .filter(|x| *x > bed.min[axis] && *x < bed.max[axis]),
        );
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let spans = |v: Vec<f64>| {
        let mut out = vec![];
        for (i, &a) in v.iter().enumerate() {
            out.extend(v[i + 1..].iter().filter(|b| *b - a > 2. * EPSILON).map(|&b| [a, b]));
        }
        out
    };
    let ys = spans(edges(1));
    let mut out = vec![];
    for x in spans(edges(0)) {
        for y in &ys {
            let blocked = |e: &Box3| x[0] < e.max[0] && x[1] > e.min[0] && y[0] < e.max[1] && y[1] > e.min[1];
            if !excluded.iter().any(blocked) {
                let mut b = bed;
                (b.min[0], b.max[0], b.min[1], b.max[1]) = (x[0], x[1], y[0], y[1]);
                out.push(b);
            }
        }
    }
    out
}

impl Scene {
    /// The instances the selection moves as a whole. A selected part or a part of a cut leaves none.
    fn whole_instances(&self) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for &i in &self.selected {
            let o = &self.model.objects[i];
            if o.cut_id.is_some() || o.volumes.iter().any(|v| self.picks(v.id)) {
                return vec![];
            }
            let some = o.instances.iter().any(|v| self.picks(v.id));
            out.extend((0..o.instances.len()).filter(|&j| !some || self.picks(o.instances[j].id)).map(|j| (i, j)));
        }
        out
    }
    pub fn can_fit(&self) -> bool {
        matches!(self.plates.plates[self.current].volume.kind, BuildVolumeType::Rectangle | BuildVolumeType::Circle)
            && !self.whole_instances().is_empty()
    }
    /// The mesh of every volume of the instances, in plate coordinates.
    fn meshes<'a>(
        &'a self,
        keys: &'a [(usize, usize)],
    ) -> impl Iterator<Item = (Transformation, &'a orca_model::ModelVolume)> {
        keys.iter().flat_map(|&(i, j)| {
            let o = &self.model.objects[i];
            o.volumes.iter().map(move |v| (o.instances[j].transform.compose(v.transform), v))
        })
    }
    fn bounds(&self, keys: &[(usize, usize)]) -> Box3 {
        let mut all = Box3::default();
        for (t, v) in self.meshes(keys) {
            let b = orca_mesh::TriangleMesh::new((*v.mesh).clone()).transformed_bounding_box(t);
            all.merge(b.min);
            all.merge(b.max);
        }
        all
    }
    pub fn fit_print_volume(&mut self) -> Result<(), String> {
        let keys = self.whole_instances();
        if keys.is_empty() {
            return Err("Select an object first.".into());
        }
        let selection = self.bounds(&keys);
        let center = |b: Box3| -> [f64; 3] { std::array::from_fn(|i| 0.5 * (b.min[i] + b.max[i])) };
        let middle = center(selection);
        let plate = &self.plates.plates[self.current];
        let (factor, target) = match plate.volume.kind {
            BuildVolumeType::Rectangle => {
                let bed = plate.get_build_volume(true);
                let excluded: Vec<_> = self
                    .plates
                    .shapes
                    .excluded
                    .chunks_exact(4)
                    .map(|area| {
                        let mut b = Box3::default();
                        area.iter().for_each(|p| b.merge([p[0] + plate.origin[0], p[1] + plate.origin[1], 0.]));
                        b
                    })
                    .collect();
                let places = if excluded.is_empty() { vec![bed] } else { free(bed, &excluded) };
                let mut best = (0., middle);
                for place in places {
                    // A little less than the place: rounding must not put the result outside.
                    let s = (0..3)
                        .map(|i| (place.max[i] - place.min[i]) / (selection.max[i] - selection.min[i] + 0.02))
                        .fold(f64::INFINITY, f64::min);
                    if s > best.0 {
                        best = (s, center(place));
                    }
                }
                best
            }
            BuildVolumeType::Circle => {
                let (Some(bed), scale) = (plate.volume.circle, plate.scale) else { return Ok(()) };
                let (mut points, mut height) = (vec![], 0f64);
                for (t, v) in self.meshes(&keys) {
                    let mut hull =
                        v.convex_hull().map(Arc::unwrap_or_clone).map_err(|_| "Unable to generate convex hull")?;
                    hull.transform(t, false);
                    let hull = orca_mesh::TriangleMesh::new(hull);
                    let b = hull.transformed_bounding_box(Transformation::default());
                    height = height.max(b.max[2] - b.min[2]);
                    points.extend(hull.convex_hull(scale).points);
                }
                let Some(circle) = orca_plates::enclosing(&points, scale.scaled_epsilon()) else { return Ok(()) };
                let unscaled = |x: f64| x * scale.unscaled(1);
                let radius = unscaled(circle.radius) + 0.01;
                if height == 0. {
                    return Ok(());
                }
                let s = (unscaled(bed.radius) / radius).min(self.plates.size[2] / height);
                let at = circle.center.map(unscaled);
                let to = bed.center.map(unscaled);
                (s, [to[0] - s * (at[0] - middle[0]), to[1] - s * (at[1] - middle[1]), 0.])
            }
            _ => return Ok(()),
        };
        if factor <= 0. || factor == 1. {
            return Ok(());
        }
        let mut grow = Transformation::default();
        for (i, m) in middle.into_iter().enumerate() {
            grow.matrix[i][i] = factor;
            grow.matrix[i][3] = m - factor * m;
        }
        for &(i, j) in &keys {
            let o = &mut self.model.objects[i];
            let (old, new) = (o.instances[j].transform, grow.compose(o.instances[j].transform));
            for (k, other) in o.instances.iter_mut().enumerate() {
                if k == j {
                    other.transform = new;
                } else if !keys.contains(&(i, k)) {
                    // The instances that are not selected keep their place and their turn to this one.
                    let mut offset = other.transform.offset();
                    offset[2] = new.offset()[2];
                    let turn = other.transform.without_offset().compose(old.without_offset().inverse());
                    other.transform = turn.compose(new.without_offset());
                    other.transform.set_offset(offset);
                }
            }
        }
        // `do_scale` without a snapshot puts everything on the bed, also what was below it before.
        for o in self.model.objects.iter_mut().filter(|o| o.auto_drop) {
            for j in 0..o.instances.len() {
                let z = o.instance_bounding_box(&o.instances[j], false).min[2];
                o.instances[j].translate([0., 0., -z]);
            }
        }
        let now = self.bounds(&keys);
        let shift = [target[0] - middle[0], target[1] - middle[1], -now.min[2]];
        for (i, j) in keys {
            self.model.objects[i].instances[j].translate(shift);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(x: [f64; 2], y: [f64; 2]) -> Box3 {
        let mut b = Box3::default();
        b.merge([x[0], y[0], 0.]);
        b.merge([x[1], y[1], 10.]);
        b
    }
    #[test]
    fn places_beside_an_excluded_corner() {
        let places = free(at([0., 100.], [0., 100.]), &[at([0., 20.], [0., 30.])]);
        let sides: Vec<_> = places.iter().map(|b| [b.min[0], b.max[0], b.min[1], b.max[1]]).collect();
        assert!(sides.contains(&[20., 100., 0., 100.]) && sides.contains(&[0., 100., 30., 100.]), "{sides:?}");
        assert!(sides.iter().all(|s| s[0] >= 20. || s[2] >= 30.));
    }
    #[test]
    fn cube_fills_the_plate() {
        for round in [false, true] {
            let mut editor = Editor::default();
            editor
                .load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s3913_29/20mm_cube.obj"))
                .unwrap();
            let bed: Vec<[f64; 2]> = if round {
                (0..72).map(|i| (f64::from(i) * 5f64).to_radians()).map(|a| [100. * a.cos(), 100. * a.sin()]).collect()
            } else {
                vec![[0., 0.], [200., 0.], [200., 150.], [0., 150.]]
            };
            editor
                .edit(|s| {
                    s.config.set("printable_area", orca_config::Value::Points(bed)).unwrap();
                    s.config.set("printable_height", orca_config::Value::Float(300.)).unwrap();
                    s.refresh_bed()?;
                    s.selected = [0].into();
                    assert!(s.can_fit());
                    s.fit_print_volume()
                })
                .unwrap();
            let s = &editor.scene;
            let b = s.bounds(&[(0, 0)]);
            // The cube's corners touch the round plate, its sides the short sides of the other one.
            let (side, center) = if round { (200. / 2f64.sqrt(), [0., 0.]) } else { (150., [100., 75.]) };
            for (i, center) in center.into_iter().enumerate() {
                assert!((b.max[i] - b.min[i] - side).abs() < 0.2 && b.max[i] - b.min[i] < side, "{b:?}");
                assert!(((b.max[i] + b.min[i]) / 2. - center).abs() < 1e-3, "{b:?}");
            }
            assert!(b.min[2].abs() < 1e-6, "{b:?}");
        }
    }
}
