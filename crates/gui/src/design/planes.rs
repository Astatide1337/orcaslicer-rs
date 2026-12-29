//! Reference squares are offset into the (+X,-Y,+Z) octant.
use super::*;
use glam::DVec3 as W;
use orca_cad::SketchPlane;
pub(super) fn plane(i: usize) -> SketchPlane {
    let (n, u, v) = match i {
        1 => (W::Y, W::X, W::Z),
        2 => (W::X, W::Y, W::Z),
        _ => (W::Z, W::X, W::Y),
    };
    SketchPlane { normal: n.to_array(), x_axis: u.to_array(), y_axis: v.to_array(), ..Default::default() }
}
fn square(mut p: SketchPlane, base: usize, h: f64) -> SketchPlane {
    if base < 3 {
        let o = W::new(1., -1., 1.);
        let [u, v] = [p.x_axis, p.y_axis].map(W::from);
        p.origin = (W::from(p.origin) + 1.25 * h * (u * u.dot(o) + v * v.dot(o))).to_array();
    }
    p
}
fn pick(squares: &[SketchPlane], h: f64, from: W, dir: W) -> Option<usize> {
    squares
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let [o, u, v] = [p.origin, p.x_axis, p.y_axis].map(W::from);
            let n = u.cross(v);
            if n.dot(dir).abs() < 1e-12 {
                return None;
            }
            let t = n.dot(o - from) / n.dot(dir);
            let d = from + t * dir - o;
            (t > 0. && d.dot(u).abs() <= h && d.dot(v).abs() <= h).then_some((i, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|v| v.0)
}
struct Piece {
    index: usize,
    corners: Vec<W>,
}
// A centre-depth sort fails when two planes cross. Recursively clip the other
// polygons to each splitter before emitting far side, splitter and near side.
fn ordered(planes: &[SketchPlane], h: f64, eye: Option<W>, forward: W) -> Vec<Piece> {
    fn visit(mut pieces: Vec<Piece>, planes: &[SketchPlane], eye: Option<W>, forward: W, out: &mut Vec<Piece>) {
        let Some(pivot) = pieces.pop() else { return };
        let s = &planes[pivot.index];
        let n = W::from(s.x_axis).cross(s.y_axis.into());
        let origin = W::from(s.origin);
        let normal = if eye.map_or(-forward, |p| p - origin).dot(n) < 0. { -n } else { n };
        let mut sides: [Vec<Piece>; 2] = Default::default();
        for piece in pieces {
            let mut split: [Vec<W>; 2] = Default::default();
            for (&a, &b) in piece.corners.iter().zip(piece.corners.iter().cycle().skip(1)) {
                let da = (a - origin).dot(normal);
                let db = (b - origin).dot(normal);
                if da <= 1e-8 {
                    split[0].push(a)
                }
                if da >= -1e-8 {
                    split[1].push(a)
                }
                if (da > 1e-8 && db < -1e-8) || (db > 1e-8 && da < -1e-8) {
                    let p = a + (b - a) * (da / (da - db));
                    for side in &mut split {
                        side.push(p)
                    }
                }
            }
            if split[0] == split[1] {
                split[0].clear()
            }
            for (side, corners) in sides.iter_mut().zip(split) {
                if corners.len() >= 3 {
                    side.push(Piece { index: piece.index, corners })
                }
            }
        }
        let [far, near] = sides;
        visit(far, planes, eye, forward, out);
        out.push(pivot);
        visit(near, planes, eye, forward, out);
    }
    let pieces = planes
        .iter()
        .enumerate()
        .map(|(index, s)| {
            let [o, u, v] = [s.origin, s.x_axis, s.y_axis].map(W::from);
            Piece { index, corners: [-u - v, u - v, u + v, -u + v].map(|w| o + h * w).to_vec() }
        })
        .collect();
    let mut out = vec![];
    visit(pieces, planes, eye, forward, &mut out);
    out
}
fn label_box(p: &SketchPlane, h: f64) -> [W; 4] {
    let [o, u, v] = [p.origin, p.x_axis, p.y_axis].map(W::from);
    [-u - v, u - v, u + v, -u + v].map(|d| o + d * h * 0.48)
}
const NAMES: [&str; 3] = ["XY", "XZ", "YZ"];
pub(super) fn choose(ui: &mut Ui, active: &mut usize) {
    ui.menu_button(NAMES[*active], |ui| {
        let (resp, p) = ui.allocate_painter(vec2(220., 190.), Sense::click());
        let squares = [0, 1, 2].map(|i| square(plane(i), i, 32.));
        let eye = W::new(1., -1., 1.).normalize();
        let right = W::new(1., 1., 0.).normalize();
        let up = eye.cross(right);
        let pos = |q: W| resp.rect.center() + vec2(q.dot(right) as f32, -q.dot(up) as f32) * 1.5;
        for piece in ordered(&squares, 32., None, -eye) {
            let i = piece.index;
            let label = Rect::from_points(&label_box(&squares[i], 32.).map(pos));
            let pts = piece.corners.into_iter().map(pos).collect();
            p.add(Shape::convex_polygon(
                pts,
                if *active == i { Color32::from_rgb(24, 124, 173) } else { Color32::DARK_GRAY },
                Stroke::new(1., Color32::LIGHT_BLUE),
            ));
            p.text(label.center(), Align2::CENTER_CENTER, NAMES[i], FontId::proportional(13.), Color32::WHITE);
        }
        if resp.clicked()
            && let Some(pt) = resp.interact_pointer_pos()
        {
            let q = (pt - resp.rect.center()) / 1.5;
            if let Some(i) = pick(&squares, 32., right * q.x as f64 - up * q.y as f64 + 500. * eye, -eye) {
                *active = i;
                ui.close();
            }
        }
    });
}
#[cfg(test)]
pub(super) fn check(id: usize) {
    let s = [0, 1, 2].map(|i| square(plane(i), i, 32.));
    match id {
        9..=11 | 13 | 15 => verify_order(id),
        12 => {
            assert_eq!(s[0].origin, [40., -40., 0.]);
            assert_eq!(s[1].origin, [40., 0., 40.]);
            assert_eq!(s[2].origin, [0., -40., 40.]);
        }
        14 => {
            let p = SketchPlane { origin: [10., 20., 30.], ..Default::default() };
            assert_eq!(square(p.clone(), 3, 32.), p);
        }
        17 => {
            for p in s {
                for corner in label_box(&p, 32.) {
                    let v = corner - W::from(p.origin);
                    assert!(v.dot(p.normal.into()).abs() < 1e-9);
                    assert!(v.dot(p.x_axis.into()).abs() < 32.);
                    assert!(v.dot(p.y_axis.into()).abs() < 32.);
                }
            }
        }
        16 => {
            let dir = W::new(1., 1., 0.);
            for (from, d, expected) in [
                ([-40., -60., 40.], dir, Some(2)),
                ([60., 40., 40.], -dir, Some(1)),
                ([40., -40., 100.], -W::Z, Some(0)),
                ([4., -40., 100.], -W::Z, None),
                ([40., -40., 100.], W::Z, None),
            ] {
                assert_eq!(pick(&s, 32., W::from(from), d), expected)
            }
        }
        _ => unreachable!(),
    }
}
#[cfg(test)]
fn verify_order(id: usize) {
    let h = if id >= 13 { 32. } else { 75. };
    let mut planes: Vec<_> = (0..3).map(|i| if id >= 13 { square(plane(i), i, h) } else { plane(i) }).collect();
    if id == 10 {
        planes.push(SketchPlane { origin: [0., 0., 30.], ..plane(0) });
        planes.push(SketchPlane {
            origin: [0., 0., 10.],
            y_axis: [0., 3_f64.sqrt() / 2., 0.5],
            normal: [0., -0.5, 3_f64.sqrt() / 2.],
            ..plane(0)
        });
    }
    let mut views = vec![];
    if id == 13 {
        for angle in [20_f64, 45., 70.] {
            let (s, c) = angle.to_radians().sin_cos();
            views.push((None, W::new(0., c, -s)));
        }
    } else {
        for eye in [[300., -400., 250.], [-350., -200., 300.], [250., 300., -200.], [-300., 350., -250.]].map(W::from) {
            views.push((Some(eye), -eye.normalize()));
        }
        for dir in [[-0.5, 0.7, -0.5], [0.3, 0.4, 0.85]] {
            views.push((None, W::from(dir).normalize()))
        }
    }
    let mut total = 0;
    for (eye, forward) in views {
        let pieces = ordered(&planes, h, eye, forward);
        if id == 15 {
            assert_eq!(pieces.len(), 3);
            assert!(pieces.iter().all(|p| p.corners.len() == 4))
        }
        let mut areas = vec![0.; planes.len()];
        for p in &pieces {
            areas[p.index] +=
                p.corners.iter().zip(p.corners.iter().cycle().skip(1)).map(|(a, b)| a.cross(*b)).sum::<W>().length()
                    * 0.5;
        }
        for area in areas {
            assert!((area / (4. * h * h) - 1.).abs() < 1e-9)
        }
        let mut seed = 7_u64;
        let mut rnd = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 11) as f64 / (1_u64 << 53) as f64
        };
        let mut seen = 0;
        for _ in 0..500 {
            let q = W::new(rnd(), rnd(), rnd());
            let target = if id >= 13 { q * W::new(1., -1., 1.) * (2.25 * h) } else { (q * 2. - W::ONE) * (0.95 * h) };
            let start = eye.unwrap_or(target - forward * 10. * h);
            let dir = (target - start).normalize();
            let mut last = f64::INFINITY;
            let mut hits = 0;
            for p in &pieces {
                let s = &planes[p.index];
                let normal = W::from(s.x_axis).cross(s.y_axis.into());
                if normal.dot(dir).abs() < 1e-9 {
                    continue;
                }
                let t = (W::from(s.origin) - start).dot(normal) / normal.dot(dir);
                let hit = start + t * dir;
                if t > 0.
                    && p.corners
                        .iter()
                        .zip(p.corners.iter().cycle().skip(1))
                        .all(|(a, b)| (*b - *a).cross(hit - *a).dot(normal) >= -1e-7)
                {
                    assert!(t <= last + 1e-6 * h);
                    last = t;
                    hits += 1;
                }
            }
            seen += usize::from(hits >= 2);
        }
        if id == 9 || id == 10 {
            assert!(seen >= 200)
        }
        total += seen;
    }
    if id == 13 {
        assert_eq!(total, 0)
    }
    if id == 15 {
        assert!(total >= 50)
    }
}
