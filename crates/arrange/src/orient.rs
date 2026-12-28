//! Orient.cpp, including the different serial and parallel Euler outputs.
use orca_geometry::{Transformation, Vec3d, Vec3f, libstdcxx_sort};
use orca_mesh::{HullMergeRequired, IndexedTriangleSet, its_convex_hull};
use rayon::prelude::*;
use std::{array::from_fn, collections::HashMap, f32::consts::FRAC_1_SQRT_2 as Q};

#[derive(Clone, Copy, Debug)]
pub struct OrientParams {
    pub tar_a: f32,
    pub tar_b: f32,
    pub relative_f: f32,
    pub contour_f: f32,
    pub bottom_f: f32,
    pub bottom_hull_f: f32,
    pub tar_c: f32,
    pub tar_d: f32,
    pub tar_e: f32,
    pub laf_max: f32,
    pub laf_min: f32,
    pub tar_laf: f32,
    pub bottom_min: f32,
    pub appearance_face_support: f32,
    pub parallel: bool,
    pub min_volume: bool,
    pub use_low_angle_face: bool,
    pub overhang_angle: f64,
    pub first_layer_height: f32,
    pub fan: FanDirection,
}
impl Default for OrientParams {
    fn default() -> Self {
        Self {
            tar_a: 0.01,
            tar_b: 0.177,
            relative_f: 6.610621,
            contour_f: 0.23228623,
            bottom_f: 1.167152,
            bottom_hull_f: 0.1,
            tar_c: 0.2430807,
            tar_d: 0.6284515,
            tar_e: 0.,
            laf_max: 0.999,
            laf_min: 0.9703,
            tar_laf: 0.01,
            bottom_min: 0.1,
            appearance_face_support: 3.,
            parallel: false,
            min_volume: false,
            use_low_angle_face: true,
            overhang_angle: 30.,
            first_layer_height: 0.2,
            fan: FanDirection::Undefined,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Orientation {
    pub orientation: Vec3d,
    pub axis: Vec3d,
    pub angle: f64,
    pub rotation: Transformation,
    pub euler_angles: Vec3d,
    /// Additional rotation around Z, applied after the primary orientation.
    pub cooling_rotation: Option<Transformation>,
}
fn dot(a: Vec3f, b: Vec3f) -> f32 {
    a[0] * b[0] + (a[1] * b[1] + a[2] * b[2])
}
fn sub(a: Vec3f, b: Vec3f) -> Vec3f {
    from_fn(|i| a[i] - b[i])
}
struct Face {
    appearance: bool,
    vertices: [Vec3f; 3],
    normal: Vec3f,
    area: f32,
}
fn faces(m: &IndexedTriangleSet) -> Vec<Face> {
    (0..m.indices().len())
        .map(|i| Face {
            appearance: m.properties().get(i).is_some_and(|f| f.kind == orca_mesh::FaceType::ExteriorAppearance),
            vertices: m.triangle(i),
            normal: m.face_normal(i),
            area: m.facet_area(i),
        })
        .collect()
}
fn candidates(out: &mut Vec<Vec3f>, faces: &[Face], limit: usize) {
    let mut groups = HashMap::new();
    let mut values = Vec::new();
    for f in faces {
        let key = f.normal.map(|v| (v * 1000.).floor() as i32);
        let idx = *groups.entry(key).or_insert_with(|| {
            values.push((0f32, 0f32, [0.; 3], key.map(|x| x as f32 / 1000.)));
            values.len() - 1
        });
        let (total, max, n, _) = &mut values[idx];
        *total += f.area;
        if f.area > *max {
            *max = f.area;
            *n = f.normal;
        }
    }
    values = map_order(values, |v| v.3);
    libstdcxx_sort::sort(&mut values, |v| std::cmp::Reverse(v.0.to_bits()));
    out.extend(values.into_iter().take(limit).map(|v| v.2));
}
// Eigen sums two SSE packets at a time, then the final packet and scalar tail.
fn packet_sum(v: [f32; 15], len: usize) -> f32 {
    let mut lanes = std::array::from_fn::<_, 4, _>(|i| v[i] + v[i + 4]);
    if len % 8 >= 4 {
        for i in 0..4 {
            lanes[i] += v[8 + i];
        }
    }
    (0..len % 4).fold((lanes[0] + lanes[2]) + (lanes[1] + lanes[3]), |sum, i| sum + v[12 + i])
}
fn score(n: Vec3f, mesh: &[Face], hull: &[Face], p: OrientParams) -> f32 {
    let min = mesh.iter().flat_map(|f| f.vertices).map(|v| dot(v, n)).fold(f32::INFINITY, f32::min);
    let first = min + p.first_layer_height;
    let bottom_limit = (f64::from(first) - 1e-4) as f32;
    let half = (f64::from(min + p.first_layer_height / 2.) - 1e-4) as f32;
    let ascent = (std::f64::consts::PI - p.overhang_angle * std::f64::consts::PI / 180.).cos() as f32;
    let (mut bottom, mut second, mut over, mut low) = (0f32, 0., [0.; 15], [0.; 15]);
    let len = mesh.len();
    for (i, f) in mesh.iter().enumerate() {
        let lane = if i >= len / 4 * 4 {
            12 + i % 4
        } else if i >= len / 8 * 8 {
            8 + i % 4
        } else {
            i % 8
        };
        let z = f.vertices.map(|v| dot(v, n));
        let max = z[0].max(z[1]).max(z[2]);
        if max < bottom_limit {
            bottom += f.area;
        }
        let proj = dot(f.normal, n);
        if max < half {
            second += f.area;
        } else if proj < ascent {
            let weighted = f.area * if f.appearance { 1. + p.appearance_face_support } else { 1. };
            over[lane] +=
                if p.min_volume { ((z[0] + z[1] + z[2]) / 3. - min) * weighted * (ascent - proj) } else { weighted };
        }
        if p.use_low_angle_face && proj.abs() < p.laf_max && proj.abs() > p.laf_min && max > first {
            low[lane] += f.area;
        }
    }
    let mut over = packet_sum(over, len);
    let low = packet_sum(low, len);
    bottom = bottom * 0.5 + second;
    let contour = 4. * bottom.sqrt();
    let base: f32 = hull.iter().filter(|f| f.vertices.iter().all(|&v| dot(v, n) < bottom_limit)).map(|f| f.area).sum();
    let bias = if p.min_volume {
        over /= 25.;
        p.tar_a * (over + p.tar_b)
    } else {
        0.
    };
    bias + p.relative_f * (over * p.tar_c + p.tar_d + p.tar_laf * low)
        / (p.tar_d
            + p.contour_f * contour
            + p.bottom_f * bottom
            + p.bottom_hull_f * base
            + if p.min_volume { p.tar_e * over } else { 0. })
        + if bottom < p.bottom_min { 100. } else { 0. }
}
pub fn orient_mesh(mesh: &IndexedTriangleSet, p: OrientParams) -> Result<Orientation, HullMergeRequired> {
    let hull = its_convex_hull(mesh.vertices())?;
    let mut result = evaluate(mesh, &hull, p);
    // Orient.cpp computes vertical alignment only on the parallel path.
    if p.parallel && p.fan != FanDirection::Undefined {
        let n = result.orientation.map(|v| v as f32);
        let min = mesh.vertices().iter().map(|&v| dot(v, n)).fold(f32::INFINITY, f32::min);
        let limit = (f64::from(min + p.first_layer_height / 2.) - 1e-4) as f32;
        let mut rotated = orca_mesh::TriangleMesh::new(mesh.clone());
        use orca_geometry::Axis;
        for (angle, axis) in result.euler_angles.into_iter().zip([Axis::X, Axis::Y, Axis::Z]) {
            rotated.rotate(angle as f32, axis);
        }
        let (lo, hi) = rotated.its().bounds();
        rotated.translate([-(lo[0] + hi[0]) / 2., -(lo[1] + hi[1]) / 2., -lo[2]]);
        let active = (0..mesh.indices().len())
            .filter_map(|i| {
                let projection = dot(mesh.face_normal(i), n);
                (projection < -0.6427 && projection > -0.97 && mesh.triangle(i).iter().any(|&v| dot(v, n) >= limit))
                    .then(|| (rotated.its().face_normal(i), mesh.facet_area(i) * (1. - projection)))
            })
            .collect::<Vec<_>>();
        result.cooling_rotation = Some(cooling_rotation(&active, p.fan));
    }
    Ok(result)
}
fn evaluate(mesh: &IndexedTriangleSet, hull: &IndexedTriangleSet, p: OrientParams) -> Orientation {
    let hull = faces(hull);
    let mesh = faces(mesh);
    let mut normals = vec![[0., 0., -1.]];
    candidates(&mut normals, &mesh, 10);
    candidates(&mut normals, &hull, 14);
    normals.extend([
        [Q, 0., -Q],
        [0., Q, -Q],
        [-Q, 0., -Q],
        [0., -Q, -Q],
        [1., 0., 0.],
        [Q, Q, 0.],
        [0., 1., 0.],
        [-Q, Q, 0.],
        [-1., 0., 0.],
        [-Q, -Q, 0.],
        [0., -1., 0.],
        [Q, -Q, 0.],
        [Q, 0., Q],
        [0., Q, Q],
        [-Q, 0., Q],
        [0., -Q, Q],
        [0., 0., 1.],
    ]);
    let mut results: Vec<(Vec3f, f32)> = Vec::new();
    for v in normals {
        let n = v.map(|x| -x);
        if n == [0.; 3]
            || results.iter().any(|&(a, _)| {
                let d = sub(a, n);
                dot(d, d) <= 1e-14 * dot(a, a).min(dot(n, n))
            })
        {
            continue;
        }
        results.push((n, score(n, &mesh, &hull, p)));
    }
    results = map_order(results, |r| r.0);
    libstdcxx_sort::sort(&mut results, |r| r.1.to_bits());
    let (mut n, best) = results[0];
    if (n[2] - 1.).abs() > 1e-4
        && results[1..results.len() - 1].iter().any(|&(v, s)| v[2] == 1. && (s - best).abs() < 1e-4)
    {
        n = [0., 0., 1.];
    }
    rotation(n.map(f64::from), p.parallel)
}
pub fn orient(
    meshes: &[IndexedTriangleSet],
    p: OrientParams,
    progress: impl Fn(usize) + Sync,
) -> Result<Vec<Orientation>, HullMergeRequired> {
    let one = |(i, m)| {
        progress(i);
        orient_mesh(m, p)
    };
    if p.parallel {
        meshes.par_iter().enumerate().map(one).collect()
    } else {
        meshes.iter().enumerate().map(one).collect()
    }
}
fn quaternion_matrix(x: f64, y: f64, z: f64, w: f64) -> [[f64; 3]; 3] {
    [
        [1. - (2. * y * y + 2. * z * z), 2. * y * x - 2. * z * w, 2. * z * x + 2. * y * w],
        [2. * y * x + 2. * z * w, 1. - (2. * x * x + 2. * z * z), 2. * z * y - 2. * x * w],
        [2. * z * x - 2. * y * w, 2. * z * y + 2. * x * w, 1. - (2. * x * x + 2. * y * y)],
    ]
}

// Geometry::rotation_from_two_vectors. Eigen extracts AngleAxis from the
// rounded matrix, so using the original quaternion directly loses bits.
fn rotation(orientation: Vec3d, parallel: bool) -> Orientation {
    let norm = |[x, y, z]: Vec3d| (x * x + y * y + z * z).sqrt();
    let len = norm(orientation);
    let [a, b, c] = orientation.map(|v| v / len);
    let s = ((1. + c) * 2.).sqrt();
    let (x, y, z, w) = if a == 0. && b == 0. && c == -1. {
        (1., 0., 0., 0.)
    } else if c < -1. + 1e-12 {
        // Eigen takes the third column of V in the SVD of [from; to].
        // Only the two QR Householder reflections affect that column.
        let (mut first, mut second) = ([a, b, c], [0., 0., 1.]);
        if norm(first) < 1. {
            std::mem::swap(&mut first, &mut second);
        }
        let reflector = |[x, y, z]: Vec3d| {
            let tail = y * y + z * z;
            if tail <= f64::MIN_POSITIVE {
                return (0., 0., 0.);
            }
            let beta = (tail + x * x).sqrt() * if x >= 0. { -1. } else { 1. };
            ((beta - x) / beta, y / (x - beta), z / (x - beta))
        };
        let (tau, u, v) = reflector(first);
        let dot = second[0] + (u * second[1] + v * second[2]);
        let (t, d, _) = reflector([second[1] - tau * u * dot, second[2] - tau * v * dot, 0.]);
        let (y, z) = (-t * d, 1. - t * d * d);
        let dot = u * y + v * z;
        let w2 = (1. + c.max(-1.)) * 0.5;
        let scale = (1. - w2).sqrt();
        (-tau * dot * scale, (y - tau * u * dot) * scale, (z - tau * v * dot) * scale, w2.sqrt())
    } else {
        ((b - c * 0.) * (1. / s), (c * 0. - a) * (1. / s), (a * 0. - b * 0.) * (1. / s), s * 0.5)
    };
    let m = quaternion_matrix(x, y, z, w);
    let tr = m[0][0] + (m[1][1] + m[2][2]);
    let mut v = [0.; 3];
    let real = if tr > 0. {
        let t = (tr + 1.).sqrt();
        v = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]].map(|x| x * (0.5 / t));
        t * 0.5
    } else {
        let mut i = usize::from(m[1][1] > m[0][0]);
        if m[2][2] > m[i][i] {
            i = 2
        }
        let j = (i + 1) % 3;
        let k = (j + 1) % 3;
        let t = (m[i][i] - m[j][j] - m[k][k] + 1.).sqrt();
        v[i] = 0.5 * t;
        v[j] = (m[j][i] + m[i][j]) * (0.5 / t);
        v[k] = (m[k][i] + m[i][k]) * (0.5 / t);
        (m[k][j] - m[j][k]) * (0.5 / t)
    };
    let l = norm(v);
    let angle = 2. * l.atan2(real.abs());
    let axis = if l == 0. { [1., 0., 0.] } else { v.map(|x| x / if real < 0. { -l } else { l }) };
    let rotation = Transformation::from_linear(m);
    Orientation {
        orientation,
        axis,
        angle,
        rotation,
        cooling_rotation: None,
        euler_angles: if parallel { rotation.rotation_angles() } else { [0.; 3] },
    }
}

// VecHash and libstdc++ unordered_map iteration both affect equal-cost ties.
fn map_order<T: Copy>(mut entries: Vec<T>, normal: impl Fn(&T) -> Vec3f) -> Vec<T> {
    for size in [
        13, 29, 59, 127, 257, 541, 1109, 2357, 5087, 10273, 20753, 42043, 85229, 172933, 351061, 712697, 1447153,
        2938679,
    ] {
        let count = entries.len().min(size);
        let mut buckets = vec![Vec::new(); size];
        let mut order = vec![];
        for entry in &entries[..count] {
            let [x, y, z] = normal(entry).map(|v| (v * 100. + 100.) as usize);
            let id = (x + y * 101 + z * 10221) % size;
            if buckets[id].is_empty() {
                order.push(id);
            }
            buckets[id].push(*entry);
        }
        for (out, v) in entries.iter_mut().zip(order.iter().rev().flat_map(|&i| buckets[i].iter().rev())) {
            *out = *v;
        }
        if count == entries.len() {
            break;
        }
    }
    entries
}

// The ModelObject overload constructs AutoOrienter with only a TriangleMesh.
// It still builds the hull, but retains the default ASCENT = -0.5.
fn model_orientation(obj: &orca_model::ModelObject) -> Orientation {
    let mesh = obj.mesh();
    let hull = its_convex_hull(mesh.vertices()).unwrap_or_default();
    evaluate(&mesh, &hull, OrientParams { overhang_angle: 60., ..Default::default() })
}
pub fn orient_object(obj: &mut orca_model::ModelObject) {
    let result = model_orientation(obj);
    for volume in &mut obj.volumes {
        volume.rotate(result.angle, result.axis);
    }
    obj.center_around_origin(true);
    obj.ensure_on_bed(false);
}
pub fn orient_instance(obj: &mut orca_model::ModelObject, index: usize) {
    let result = model_orientation(obj);
    let t = &mut obj.instances[index].transform;
    if let Some(d) = t.decompose() {
        let next = result.rotation.compose(Transformation::from_linear(d.rotation));
        if let Some(d) = next.decompose() {
            t.set_rotation(d.angles());
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanDirection {
    Undefined,
    Left,
    Right,
    Both,
}
/// Orient.cpp orient_for_cooling. Sample the horizontal airflow every two degrees.
pub fn orient_for_cooling(mesh: &mut IndexedTriangleSet, fan: FanDirection) {
    if fan == FanDirection::Undefined {
        return;
    }
    let active: Vec<_> = (0..mesh.indices().len())
        .filter_map(|i| {
            let n = mesh.face_normal(i);
            (n[2] < -0.6427 && n[2] > -0.97).then(|| (n, mesh.facet_area(i) * (1. - n[2])))
        })
        .collect();
    let m = cooling_rotation(&active, fan).matrix;
    let angle = m[1][0].atan2(m[0][0]);
    if angle != 0. {
        mesh.transform(orca_geometry::rotation_z(angle as f32 as f64), false);
    }
}
fn cooling_rotation(active: &[(Vec3f, f32)], fan: FanDirection) -> Transformation {
    let x = match fan {
        FanDirection::Undefined => return Transformation::default(),
        FanDirection::Right => 1.,
        _ => -1.,
    };
    let (mut best, mut original, mut dir) = (0., 0., [0f32; 3]);
    for i in 0..180 {
        let angle = (i as f64 * 2. * (std::f64::consts::PI / 180.)) as f32;
        let d = [angle.cos(), angle.sin(), 0.];
        let mut score = 0.;
        for &(n, w) in active {
            let projection = dot(n, d);
            if projection > 0. {
                score += w * projection;
            }
        }
        if score > best {
            best = score;
            dir = d;
        }
        if d[0] * x > 0.999 {
            original = score;
        }
    }
    if (original - best).abs() < 1. {
        return Transformation::default();
    }
    // Eigen setFromTwoVectors normalizes both vectors before converting
    // their cross product to a quaternion. Keep zero signs in the product.
    let [a, b, c] = dir.map(f64::from);
    let norm = (a * a + b * b).sqrt();
    let (a, b, x) = (a / norm, b / norm, f64::from(x));
    let dot = a * x;
    if dot < -1. + 1e-12 {
        let w2 = (1. + dot.max(-1.)) * 0.5;
        return Transformation::from_linear(quaternion_matrix(0., 0., (1. - w2).sqrt(), w2.sqrt()));
    }
    let s = ((1. + dot) * 2.).sqrt();
    let inv = 1. / s;
    Transformation::from_linear(quaternion_matrix(
        (b * 0. - c * 0.) * inv,
        (c * x - a * 0.) * inv,
        (a * 0. - b * x) * inv,
        s * 0.5,
    ))
}
