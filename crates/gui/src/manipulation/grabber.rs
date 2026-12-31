//! The handles of the tools: `GLGizmoBase::Grabber`, lit like `gouraud_light.vs`.
use eframe::egui::*;
use glam::{DVec3, Mat4, Vec3};

/// `FixedGrabberSize`
const SIZE: f64 = 16.;
/// `extension_size`
const PART: f64 = 0.75 * SIZE;

/// A flat side, seen from outside.
pub(super) struct Side {
    corners: Vec<DVec3>,
}

/// A cube along three axes.
pub(super) fn cube(center: DVec3, axes: [DVec3; 3], zoom: f64) -> Vec<Side> {
    let half = axes.map(|a| a * SIZE / zoom / 2.);
    let mut out = vec![];
    for k in 0..3 {
        let (u, v) = (half[(k + 1) % 3], half[(k + 2) % 3]);
        for (n, u, v) in [(half[k], u, v), (-half[k], v, u)] {
            let center = center + n;
            out.push(Side { corners: vec![center - u - v, center + u - v, center + u + v, center - u + v] });
        }
    }
    out
}
/// The cone at the end of an arrow. `long` is in parts of the size of a handle.
pub(super) fn cone(base: DVec3, along: DVec3, long: f64, zoom: f64) -> Vec<Side> {
    const N: usize = 36;
    let along = along.normalize_or_zero();
    let u = along.any_orthonormal_vector();
    let v = along.cross(u);
    let tip = base + along * long * PART / zoom;
    let on = |i: usize| {
        let (s, c) = (std::f64::consts::TAU * i as f64 / N as f64).sin_cos();
        base + (u * c + v * s) * 0.75 * PART / zoom
    };
    let mut out: Vec<_> = (0..N).map(|i| Side { corners: vec![on(i), on(i + 1), tip] }).collect();
    out.push(Side { corners: (0..N).rev().map(on).collect() });
    out
}
/// The two arrows of a handle that turns.
pub(super) fn arrows(center: DVec3, along: DVec3, zoom: f64) -> [Vec<Side>; 2] {
    [along, -along].map(|a| cone(center + a * 2. * PART / zoom, a, 3., zoom))
}

/// `AXES_HOVER_COLOR` and `GRABBER_UNIFORM_HOVER_COL`
pub(super) fn hovered(axis: Option<usize>) -> Color32 {
    match axis {
        Some(0) => Color32::from_rgb(255, 84, 127),
        Some(1) => Color32::from_rgb(120, 240, 29),
        Some(_) => Color32::from_rgb(56, 163, 255),
        None => Color32::from_rgb(179, 255, 255),
    }
}

/// How the lights fall on a side with this normal in the space of the camera.
fn light(n: Vec3) -> [f32; 2] {
    let top = Vec3::new(-0.457_495_7, 0.457_495_7, 0.762_492_9);
    let front = Vec3::new(0.698_507_4, 0.139_701_5, 0.698_507_4);
    let shown = 0.4 + 0.48 * n.dot(top).max(0.) + 0.18 * n.dot(front).max(0.);
    let mirrored = 2. * n.dot(top) * n - top;
    [shown, 0.075 * mirrored.z.max(0.).powi(20)]
}

/// The convex outline of some points.
fn outline(mut points: Vec<Pos2>) -> Vec<Pos2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let mut out: Vec<Pos2> = vec![];
    for back in [false, true] {
        let from = out.len();
        for i in 0..points.len() {
            let p = points[if back { points.len() - 1 - i } else { i }];
            while let &[.., a, b] = &out[from..]
                && (b - a).rot90().dot(p - b) <= 0.01
            {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
    }
    out
}

/// The box around some sides on the screen.
pub(super) fn area<'a>(sides: impl Iterator<Item = &'a Side>, place: &impl Fn(DVec3) -> Pos2) -> Rect {
    let mut area = Rect::NOTHING;
    sides.flat_map(|s| &s.corners).for_each(|&p| area.extend_with(place(p)));
    area
}

/// Draws the sides that face the camera.
pub(super) fn paint(painter: &Painter, sides: &[Side], colour: Color32, turn: Mat4, place: &impl Fn(DVec3) -> Pos2) {
    let mut mesh = Mesh::default();
    let (mut around, mut middle) = (vec![], [0u32; 3]);
    let mut count = 0;
    for side in sides {
        let at: Vec<Pos2> = side.corners.iter().map(|&p| place(p)).collect();
        let turned: f32 =
            (0..at.len()).map(|i| (at[i], at[(i + 1) % at.len()])).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
        // The corners go against the clock, and y goes down on the screen.
        if turned >= 0. {
            continue;
        }
        let c = &side.corners;
        let normal = (c[1] - c[0]).cross(c[2] - c[1]).as_vec3();
        let [shown, shine] = light(turn.transform_vector3(normal).normalize_or_zero());
        let [r, g, b, _] = colour.to_array().map(|v| (f32::from(v) * shown + 255. * shine).round() as u8);
        let first = mesh.vertices.len() as u32;
        for &p in &at {
            mesh.colored_vertex(p, Color32::from_rgb(r, g, b));
            around.push(p);
        }
        for i in 1..at.len() as u32 - 1 {
            mesh.add_triangle(first, first + i, first + i + 1);
        }
        middle = [middle[0] + u32::from(r), middle[1] + u32::from(g), middle[2] + u32::from(b)];
        count += 1;
    }
    // The mesh has hard edges. The outline below it has soft ones.
    let [r, g, b] = middle.map(|v| (v / count.max(1)) as u8);
    painter.add(Shape::convex_polygon(outline(around), Color32::from_rgb(r, g, b), Stroke::NONE));
    painter.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_shows_the_sides_that_face_the_camera() {
        let volume = |sides: &[Side]| -> f64 {
            let of = |c: &[DVec3]| (1..c.len() - 1).map(|i| c[0].dot(c[i].cross(c[i + 1])) / 6.).sum::<f64>();
            sides.iter().map(|s| of(&s.corners)).sum()
        };
        // All sides look outwards, so the volume comes out with its sign.
        assert!((volume(&cube(DVec3::ONE, DVec3::AXES, 1.)) - 4096.).abs() < 1e-6);
        let cone = volume(&cone(DVec3::ONE, DVec3::new(0., 1., 1.), 2., 1.));
        let square = [(0., 0.), (9., 0.), (4., 4.), (9., 9.), (0., 9.), (0., 5.)].map(|(x, y)| pos2(x, y));
        assert_eq!(outline(square.to_vec()).len(), 4);
        let ideal = std::f64::consts::PI * 81. * 24. / 3.;
        assert!((cone / ideal - 1.).abs() < 0.01, "{cone} {ideal}");
    }
}
