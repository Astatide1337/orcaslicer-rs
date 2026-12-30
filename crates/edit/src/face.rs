//! LayOnFace.cpp and GLGizmoFlatten.cpp. Uses the same Eigen rounding as CLI inspection.
use orca_geometry::{BoundingBoxf3, Scale, Transformation, Vec3d, convex_hull_xy, libstdcxx_sort};
use orca_mesh::{HullMergeRequired, IndexedTriangleSet, its_convex_hull};
use orca_model::ModelObject;
fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: Vec3d) -> Vec3d {
    let n = dot(a, a).sqrt();
    a.map(|v| v / n)
}

/// An axis at right angles to two vectors that point in opposite directions, but for rounding. Eigen takes the third
/// column of V of the singular value decomposition, which its `ColPivHouseholderQR` finds alone.
pub(crate) fn common_normal(a: Vec3d, b: Vec3d) -> Vec3d {
    let mut columns = [a, b];
    if dot(b, b).sqrt() > dot(a, a).sqrt() {
        columns.swap(0, 1);
    }
    // Reflects the rows from `k` on. The first number of `essential` is 1 and not stored.
    let reflect = |v: &mut Vec3d, k: usize, essential: [f64; 2], tau: f64| {
        let tail = 2 - k;
        let sum = (0..tail).map(|i| essential[i] * v[k + 1 + i]).reduce(|a, b| a + b).unwrap_or_default() + v[k];
        v[k] -= tau * sum;
        (0..tail).for_each(|i| v[k + 1 + i] -= tau * essential[i] * sum);
    };
    let mut reflections = [([0.; 2], 0.); 2];
    for k in 0..2 {
        let v = columns[k];
        let tail: f64 = v[k + 1..].iter().map(|x| x * x).sum();
        if tail > f64::MIN_POSITIVE {
            let length = (v[k] * v[k] + tail).sqrt();
            let beta = if v[k] >= 0. { -length } else { length };
            let essential = std::array::from_fn(|i| v.get(k + 1 + i).map_or(0., |x| x / (v[k] - beta)));
            reflections[k] = (essential, (beta - v[k]) / beta);
        }
        let (essential, tau) = reflections[k];
        columns[k + 1..].iter_mut().for_each(|c| reflect(c, k, essential, tau));
    }
    let mut axis = [0., 0., 1.];
    for k in [1, 0] {
        reflect(&mut axis, k, reflections[k].0, reflections[k].1);
    }
    axis
}

/// Eigen's `setFromTwoVectors(normal, UnitZ)` and `toRotationMatrix`.
pub(crate) fn flatten(normal: Vec3d) -> Transformation {
    let n = unit(normal);
    let c = n[2];
    let ([x, y, z], w) = if c < -1. + 1e-12 {
        let half = (1. + c.max(-1.)) * 0.5;
        (common_normal(n, [0., 0., 1.]).map(|v| v * (1. - half).sqrt()), half.sqrt())
    } else {
        let s = ((1. + c) * 2.).sqrt();
        ([n[1] * (1. / s), -n[0] * (1. / s), 0.], s * 0.5)
    };
    let (tx, ty, tz) = (2. * x, 2. * y, 2. * z);
    let (twx, twy, twz) = (tx * w, ty * w, tz * w);
    let (txx, txy, txz) = (tx * x, ty * x, tz * x);
    let (tyy, tyz, tzz) = (ty * y, tz * y, tz * z);
    Transformation::from_linear([
        [1. - (tyy + tzz), txy - twz, txz + twy],
        [txy + twz, 1. - (txx + tzz), tyz - twx],
        [txz - twy, tyz + twx, 1. - (txx + tyy)],
    ])
}
#[derive(Clone)]
pub struct Plane {
    pub normal: Vec3d,
    pub center: Vec3d,
    pub area: f32,
    frame: Transformation,
    outline: Vec<Vec3d>,
}

fn instance_normal(instance: Transformation, normal: Vec3d) -> Vec3d {
    let m = instance.block_inverse();
    // Match Eigen's reduction order in the last row. A one-bit difference
    // here changes the reported center when inspecting a rotated face.
    let matrix = Transformation::from_linear(std::array::from_fn(|i| [m[0][i], m[1][i], m[2][i]]));
    let mut transformed = [normal];
    matrix.transform_points(&mut transformed);
    transformed[0]
}

fn plane(normal: Vec3d, mut points: Vec<Vec3d>, instance: Transformation) -> Option<Plane> {
    let inverse = instance.inverse();
    let frame = flatten(instance_normal(instance, normal));
    frame.transform_points(&mut points);
    let [x, y, _] = BoundingBoxf3::from_points(&points)?.size();
    let sf = (1. / x.max(y)) as f32 as f64;
    let scale = Transformation::from_linear([[sf, 0., 0.], [0., sf, 0.], [0., 0., 1.]]);
    for p in &mut points {
        *p = scale.transform_point(*p);
    }
    let mut hull = convex_hull_xy(points, Scale::Standard);
    let undo = scale.inverse();
    for p in &mut hull {
        *p = undo.transform_point(*p);
    }
    let mut area = 0f32;
    let mut center = [0.; 3];
    let n = hull.len();
    for (i, &p) in hull.iter().enumerate() {
        let next = hull[(i + 1) % n];
        let prev = hull[(i + n - 1) % n];
        if dot(unit(sub(prev, p)), unit(sub(next, p))) > 1f64.to_radians().cos() {
            return None;
        }
        area = (area as f64 + (p[0] * next[1] - next[0] * p[1])) as f32;
        for k in 0..3 {
            center[k] += p[k];
        }
    }
    let area = area.abs() * 0.5;
    if area < 5. {
        return None;
    }
    let center = inverse.transform_point(frame.inverse().transform_point(center.map(|x| x / n as f64)));
    Some(Plane { normal, center, area, frame, outline: hull })
}

pub fn lay_on_face_planes(o: &ModelObject) -> Result<Vec<Plane>, HullMergeRequired> {
    let Some(first) = o.instances.first() else { return Ok(vec![]) };
    let mut faces = instance_planes(o, first.matrix(true))?;
    faces.truncate(254);
    Ok(faces)
}

/// The CLI considers all faces on each instance, without the gizmo's picking limit.
pub fn instance_planes(o: &ModelObject, instance: Transformation) -> Result<Vec<Plane>, HullMergeRequired> {
    let mut parts = IndexedTriangleSet::default();
    for v in o.volumes.iter().filter(|v| v.is_model_part()) {
        let mut part = v.convex_hull().map(std::sync::Arc::unwrap_or_clone)?;
        part.transform(v.transform, false);
        parts.merge(&part);
    }
    let mesh = its_convex_hull(parts.vertices())?;
    let neighbors = mesh.face_neighbors();
    let mut seen = vec![false; neighbors.len()];
    let mut faces = vec![];
    for start in 0..seen.len() {
        if seen[start] {
            continue;
        }
        let normal = mesh.face_normal(start);
        let mut stack = vec![start];
        let mut points = vec![];
        while let Some(f) = stack.pop() {
            let other = mesh.face_normal(f);
            if (0..3).any(|i| (normal[i] - other[i]).abs() >= 0.001) {
                continue;
            }
            seen[f] = true;
            points.extend(mesh.triangle(f).map(|p| p.map(f64::from)));
            stack.extend(neighbors[f].into_iter().flatten().filter(|&j| !seen[j]));
        }
        instance.transform_points(&mut points);
        if points.len() == 3
            && (0..3).any(|i| {
                let d = sub(points[i], points[(i + 1) % 3]);
                dot(d, d).sqrt() < 1.
            })
        {
            continue;
        }
        faces.push(plane(normal.map(f64::from), points, instance));
    }
    // LayOnFace removes rejected faces by swapping with the tail, then sorts reverse iterators.
    let mut i = 0;
    while i < faces.len() {
        if faces[i].is_none() {
            faces.swap_remove(i);
        } else {
            i += 1;
        }
    }
    let mut order: Vec<_> = (0..faces.len()).rev().collect();
    libstdcxx_sort::sort(&mut order, |&i| faces[i].as_ref().unwrap().area.to_bits());
    Ok(order.into_iter().rev().map(|i| faces[i].take().unwrap()).collect())
}

#[derive(Clone, Copy)]
pub enum GroundFace {
    Largest,
    Normal(Vec3d),
    Point(Vec3d),
}

impl GroundFace {
    pub fn select(self, faces: &[Plane], instance: Transformation) -> Option<&Plane> {
        let first = faces.first()?;
        match self {
            Self::Largest => {
                let mut best = first;
                for face in faces.iter().skip(1) {
                    if f64::from(face.area) < f64::from(first.area) * (1. - 1e-3) {
                        break;
                    }
                    if face.frame.matrix[2][2] < best.frame.matrix[2][2] {
                        best = face;
                    }
                }
                Some(best)
            }
            Self::Normal(n) => {
                let direction = unit(n);
                // Retain the first face on a tie.
                faces.iter().reduce(|a, b| if dot(a.normal, direction) < dot(b.normal, direction) { b } else { a })
            }
            Self::Point(p) => {
                let point = instance.transform_point(p);
                faces.iter().find(|f| f.contains(point, 0.01))
            }
        }
    }
}

impl Plane {
    fn contains(&self, point: Vec3d, tolerance: f64) -> bool {
        let p = self.frame.transform_point(point);
        let points = &self.outline;
        let z = points.iter().map(|v| v[2]).sum::<f64>() / points.len() as f64;
        if (p[2] - z).abs() > tolerance {
            return false;
        }
        let (mut left, mut right) = (false, false);
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let (x, y) = (b[0] - a[0], b[1] - a[1]);
            let len = (x * x + y * y).sqrt();
            if len < orca_geometry::EPSILON {
                continue;
            }
            let side = (x * (p[1] - a[1]) - y * (p[0] - a[0])) / len;
            left |= side > tolerance;
            right |= side < -tolerance;
        }
        !(left && right)
    }
}

pub fn lay_on_face(obj: &mut ModelObject, index: usize, normal: Vec3d) -> Result<(), &'static str> {
    let instance = obj.instances.get_mut(index).ok_or("missing instance")?;
    let t = instance.matrix(true);
    let n = unit(instance_normal(t, normal));
    if n.iter().any(|a| !a.is_finite()) {
        return Err("invalid face normal");
    }
    let rot = if n[2] > 1. - 1e-9 {
        let (s, c) = std::f64::consts::PI.sin_cos();
        Transformation::from_linear([[1., 0., 0.], [0., c, -s], [0., s, c]])
    } else {
        flatten(n.map(|x| -x))
    };
    let mut offset = Transformation::default();
    offset.set_offset(instance.transform.offset());
    instance.transform = offset.compose(rot).compose(t);
    let bottom = obj.instance_bounding_box(&obj.instances[index], false).min[2];
    obj.instances[index].transform.matrix[2][3] -= bottom;
    Ok(())
}

#[test]
fn rotated_face_normal_matches_eigen() {
    // extruder_idler.obj after --ground-face-normal 1,3,-2, then --inspect-mesh.
    let instance = Transformation {
        matrix: [
            [0.9943678294812781, 0.05416113823491697, -0.09109989460910461, 0.0],
            [0.05416113823491697, 0.47916546824163153, 0.8760519534536044, 0.0],
            [0.09109989460910461, -0.8760519534536044, 0.47353329772290964, 0.0],
        ],
    };
    assert_eq!(
        instance_normal(instance, [-0.06125745549798012, 0.9459706544876099, -0.31841325759887695])[2],
        -0.9850792674230336
    );
}
