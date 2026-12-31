//! Picking on the solids: `resolve_solid_pick` and `handle_solid_click`.
use super::*;
use glam::{DVec3 as W, Vec3};
use orca_cad::Topology;

/// `SolidSel`
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) enum Solid {
    #[default]
    None,
    Body(usize),
    Face(usize, usize),
    /// The edges of one body; the last one is the current one.
    Edge(usize, Vec<usize>),
    Vertex(usize, [f64; 3]),
}

impl Solid {
    pub fn body(&self) -> Option<usize> {
        match *self {
            Self::None => None,
            Self::Body(b) | Self::Face(b, _) | Self::Edge(b, _) | Self::Vertex(b, _) => Some(b),
        }
    }

    /// The new selection after a click that found `hit`. A second click on the
    /// same thing takes the whole body; Shift and Ctrl build a set of edges.
    pub fn click(&self, hit: Self, add: bool) -> Self {
        match (self, hit) {
            (Self::Edge(a, set), Self::Edge(b, one)) if add && *a == b => {
                let mut set = set.clone();
                for e in one {
                    match set.iter().position(|&x| x == e) {
                        Some(i) => {
                            set.remove(i);
                        }
                        None => set.push(e),
                    }
                }
                if set.is_empty() { Self::None } else { Self::Edge(b, set) }
            }
            (Self::Edge(a, set), Self::Edge(b, one)) if *a == b && set.last() == one.last() => Self::Body(b),
            (old, hit) if *old == hit && hit != Self::None => hit.body().map_or(Self::None, Self::Body),
            (_, hit) => hit,
        }
    }
}

/// Where a ray from `from` meets a triangle, as a part of the way to `to`.
fn crossing(from: W, dir: W, [a, b, c]: [W; 3]) -> Option<f64> {
    let (u, v) = (b - a, c - a);
    let p = dir.cross(v);
    let det = u.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let t = from - a;
    let x = t.dot(p) / det;
    let q = t.cross(u);
    let y = dir.dot(q) / det;
    let along = v.dot(q) / det;
    (x >= -1e-9 && y >= -1e-9 && x + y <= 1. + 1e-9).then_some(along)
}

/// The smallest thing under the pointer: a corner, else an edge, else the face.
/// Distances are on the screen, and shrink with a narrow face.
pub(super) fn resolve(
    bodies: &[(Body, Topology)],
    visible: &[bool],
    (from, to): (Vec3, Vec3),
    pointer: Pos2,
    screen: impl Fn(Vec3) -> Pos2,
) -> Solid {
    let (from, dir) = (from.as_dvec3(), (to - from).as_dvec3());
    let mut best: Option<(f64, usize, usize)> = None;
    for (b, (body, _)) in bodies.iter().enumerate() {
        if !visible.get(b).copied().unwrap_or(true) {
            continue;
        }
        for (i, t) in body.triangles.iter().enumerate() {
            if let Some(at) = crossing(from, dir, t.map(|k| body.vertices[k as usize].into()))
                && best.is_none_or(|(d, _, _)| at < d)
            {
                best = Some((at, b, i));
            }
        }
    }
    let Some((_, b, triangle)) = best else { return Solid::None };
    let topology = &bodies[b].1;
    let face = topology.face_of[triangle];
    let at = |p: [f64; 3]| screen(W::from(p).as_vec3());
    let (mut low, mut high) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
    let mut corner: Option<(f32, [f64; 3])> = None;
    let mut edge: Option<(f32, usize)> = None;
    for (n, e) in topology.edges.iter().enumerate().filter(|(_, e)| e.faces.contains(&face)) {
        let points: Vec<Pos2> = e.points.iter().map(|&p| at(p)).collect();
        for p in &points {
            low = low.min(*p);
            high = high.max(*p);
        }
        // A closed edge has no ends.
        if e.points.first() != e.points.last() {
            for p in [e.points.first(), e.points.last()].into_iter().flatten() {
                let d = at(*p).distance(pointer);
                if corner.is_none_or(|(best, _)| d < best) {
                    corner = Some((d, *p));
                }
            }
        }
        let d = points
            .windows(2)
            .map(|w| {
                let v = w[1] - w[0];
                let t = if v.length_sq() > 1e-9 { ((pointer - w[0]).dot(v) / v.length_sq()).clamp(0., 1.) } else { 0. };
                pointer.distance(w[0] + v * t)
            })
            .fold(f32::MAX, f32::min);
        if edge.is_none_or(|(best, _)| d < best) {
            edge = Some((d, n));
        }
    }
    let narrow = (high.x - low.x).min(high.y - low.y) / 3.;
    let within = |tolerance: f32| if narrow > 0. { tolerance.min(narrow) } else { tolerance };
    if let Some((d, p)) = corner
        && d <= within(11.)
    {
        Solid::Vertex(b, p)
    } else if let Some((d, n)) = edge
        && d <= within(8.)
    {
        Solid::Edge(b, vec![n])
    } else {
        Solid::Face(b, face)
    }
}

/// Whether an edge is one circle or a part of one, and not straight.
pub(super) fn is_straight(points: &[[f64; 3]]) -> bool {
    let Some((a, b)) = points.first().zip(points.last()) else { return true };
    let (a, along) = (W::from(*a), W::from(*b) - W::from(*a));
    along.length() > 1e-9 && points.iter().all(|&p| (W::from(p) - a).cross(along).length() / along.length() < 1e-6)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube() -> Vec<(Body, Topology)> {
        let mut d = Document::default();
        d.recipe.features = vec![
            Feature { width: 10., height: 10., ..Default::default() },
            Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 10., ..Default::default() },
        ];
        d.recompute()
            .unwrap()
            .into_iter()
            .map(|b| {
                let t = b.topology();
                (b, t)
            })
            .collect()
    }

    // Seen from above, ten pixels to the millimetre.
    fn at(bodies: &[(Body, Topology)], x: f32, y: f32) -> Solid {
        resolve(bodies, &[true], (Vec3::new(x, y, 100.), Vec3::new(x, y, -100.)), pos2(10. * x, 10. * y), |p| {
            pos2(10. * p.x, 10. * p.y)
        })
    }

    #[test]
    fn a_corner_beats_an_edge_and_an_edge_beats_the_face() {
        let bodies = cube();
        assert!(matches!(at(&bodies, 0., 0.), Solid::Face(0, _)));
        assert!(matches!(at(&bodies, 4.5, 0.), Solid::Edge(0, _)));
        assert!(matches!(at(&bodies, 4.5, 4.5), Solid::Vertex(0, [5., 5., _])));
        assert_eq!(at(&bodies, 9., 0.), Solid::None);
    }

    #[test]
    fn a_second_click_takes_the_body_and_shift_collects_edges() {
        let face = Solid::Face(0, 5);
        assert_eq!(Solid::None.click(face.clone(), false), face);
        assert_eq!(face.click(face.clone(), false), Solid::Body(0));
        assert_eq!(Solid::Body(0).click(face.clone(), false), face);
        let one = Solid::Edge(0, vec![1]);
        let two = one.click(Solid::Edge(0, vec![4]), true);
        assert_eq!(two, Solid::Edge(0, vec![1, 4]));
        assert_eq!(two.click(Solid::Edge(0, vec![1]), true), Solid::Edge(0, vec![4]));
        assert_eq!(one.click(one.clone(), true), Solid::None);
        assert_eq!(one.click(one.clone(), false), Solid::Body(0));
        assert_eq!(face.click(Solid::None, false), Solid::None);
    }
}
