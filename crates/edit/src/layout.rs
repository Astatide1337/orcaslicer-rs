//! GLGizmoAlignment.cpp and GLGizmoBrimEars.cpp.
use orca_geometry::{BoundingBoxf3, Scale, Vec3d, diff_ex, douglas_peucker, libstdcxx_sort, union_ex_pair};
use orca_mesh::slicer::{MeshSlicingParams, MeshSlicingParamsEx, slice_mesh_ex};
use orca_model::{BrimPoint, Model, ModelObject, ModelVolumeType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Min,
    Max,
    Center,
    Distribute,
}

/// Bounds and parent are measured in the chosen reference frame.
pub fn alignment_offsets(
    boxes: &[BoundingBoxf3],
    axis: usize,
    mode: Alignment,
    parent: Option<BoundingBoxf3>,
    parts: bool,
) -> Result<Vec<Vec3d>, &'static str> {
    if axis >= 3 || boxes.is_empty() || boxes.iter().any(|b| !b.defined) {
        return Err("invalid alignment selection");
    }
    let mut all = BoundingBoxf3::default();
    for b in boxes {
        all.merge(b.min);
        all.merge(b.max);
    }
    let mut offsets = vec![[0.; 3]; boxes.len()];
    let coord = |b: BoundingBoxf3| match mode {
        Alignment::Min => b.min[axis],
        Alignment::Max => b.max[axis],
        _ => b.center()[axis],
    };
    if mode == Alignment::Distribute {
        let n = boxes.len();
        if n < 3 || parent.is_some() {
            return Err("distribution requires at least three items and no parent");
        }
        let mut order: Vec<_> = (0..n).collect();
        libstdcxx_sort::sort_by(&mut order, |&i, &j| coord(boxes[i]) < coord(boxes[j]));
        let (first, last) = (boxes[order[0]], boxes[order[n - 1]]);
        let (start, end) = if parts {
            (all.min[axis] + first.size()[axis] * 0.5, all.max[axis] - last.size()[axis] * 0.5)
        } else {
            (coord(first), coord(last))
        };
        let step = (end - start) / (n - 1) as f64;
        for (k, &i) in order.iter().enumerate().take(n - 1).skip(1) {
            let d = start + k as f64 * step - coord(boxes[i]);
            if d.abs() > 1e-6 {
                offsets[i][axis] = d;
            }
        }
    } else {
        for (offset, &b) in offsets.iter_mut().zip(boxes) {
            let d = parent.map_or_else(|| coord(all) - coord(b), |p| coord(p) - coord(all));
            if parent.is_some() || mode == Alignment::Center || d.abs() > 1e-6 {
                offset[axis] = d;
            }
        }
    }
    Ok(offsets)
}

pub fn align_instances(
    model: &mut Model,
    items: &[(usize, usize)],
    axis: usize,
    mode: Alignment,
    parent: Option<BoundingBoxf3>,
) -> Result<(), &'static str> {
    let boxes = items
        .iter()
        .map(|&(o, i)| {
            let obj = model.objects.get(o).ok_or("missing object")?;
            Ok(obj.instance_bounding_box(obj.instances.get(i).ok_or("missing instance")?, false))
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    for (&(o, i), d) in items.iter().zip(alignment_offsets(&boxes, axis, mode, parent, false)?) {
        model.objects[o].instances[i].translate(d);
    }
    Ok(())
}

pub fn add_brim_ear(obj: &mut ModelObject, point: BrimPoint) -> bool {
    if obj
        .brim_points
        .iter()
        .any(|p| p.pos == point.pos && (p.head_front_radius - point.head_front_radius).abs() < 1e-4)
    {
        return false;
    }
    obj.brim_points.push(point);
    true
}

pub fn auto_brim_ears(
    obj: &mut ModelObject,
    index: usize,
    detection: f32,
    max_angle: f32,
    radius: f32,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<usize, &'static str> {
    let instance = obj.instances.get(index).ok_or("missing instance")?.transform;
    let (mut solid, mut negative) = (vec![], vec![]);
    for (i, v) in obj.volumes.iter().enumerate() {
        if !progress(i, obj.volumes.len()) {
            return Err("brim ears cancelled");
        }
        let dst = match v.kind {
            ModelVolumeType::ModelPart => &mut solid,
            ModelVolumeType::NegativeVolume => &mut negative,
            _ => continue,
        };
        let trafo = instance.compose(v.transform);
        let params = MeshSlicingParamsEx {
            base: MeshSlicingParams { trafo, ..Default::default() },
            closing_radius: 0.1,
            extra_offset: 0.05,
            resolution: 0.01,
        };
        let layer = slice_mesh_ex(&v.mesh, &[0.1], params).remove(0);
        *dst = union_ex_pair(dst, &layer);
    }
    if !progress(obj.volumes.len(), obj.volumes.len()) {
        return Err("brim ears cancelled");
    }
    let inverse = instance.inverse();
    let threshold = (180. - max_angle) as f64 * std::f64::consts::PI / 180.;
    let before = obj.brim_points.len();
    let s = Scale::Standard;
    for ex in diff_ex(&solid, &negative) {
        for (i, mut poly) in std::iter::once(ex.contour).chain(ex.holes).enumerate() {
            if i > 0 {
                poly.points.reverse();
            }
            if detection > 0. && !poly.points.is_empty() {
                poly.points.push(poly.points[0]);
                poly.points = douglas_peucker(&poly.points, s.scale(detection as f64));
                if poly.points.len() > 4 {
                    poly.points.pop();
                }
            }
            for p in poly.angle_points(threshold, i == 0) {
                let world = [s.unscaled(p.x) as f32 as f64, s.unscaled(p.y) as f32 as f64, -0.0001];
                let pos = inverse.transform_point(world).map(|x| x as f32);
                add_brim_ear(obj, BrimPoint { pos, head_front_radius: radius });
            }
        }
    }
    Ok(obj.brim_points.len() - before)
}
