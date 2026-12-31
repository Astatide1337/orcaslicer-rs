//! The faces, edges and corners of a body, read back from its triangles.
//! OCCT keeps them in the shape; here a face is a set of triangles that lie
//! flat, or a band of equal narrow facets that turn gently (a round wall).
use super::*;
use glam::DVec3 as W;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug)]
pub struct Face {
    pub triangles: Vec<usize>,
    /// The outward normal of a flat face; a round one has none.
    pub normal: Option<[f64; 3]>,
    pub centroid: [f64; 3],
}

#[derive(Clone, Debug)]
pub struct Edge {
    /// The corners of the body it runs through.
    pub points: Vec<[f64; 3]>,
    pub faces: [usize; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Topology {
    pub faces: Vec<Face>,
    pub edges: Vec<Edge>,
    /// The face of each triangle.
    pub face_of: Vec<usize>,
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// The same place gets the same number.
fn weld(vertices: &[[f64; 3]]) -> (Vec<usize>, Vec<[f64; 3]>) {
    let mut seen = HashMap::new();
    let mut points = vec![];
    let ids = vertices
        .iter()
        .map(|&p| {
            *seen.entry(p.map(|v| (v * 1e6).round() as i64)).or_insert_with(|| {
                points.push(p);
                points.len() - 1
            })
        })
        .collect();
    (ids, points)
}

impl Body {
    pub fn topology(&self) -> Topology {
        let (ids, points) = weld(&self.vertices);
        let triangles: Vec<[usize; 3]> = self.triangles.iter().map(|t| t.map(|i| ids[i as usize])).collect();
        let areas: Vec<W> = triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| W::from(points[i]));
                (b - a).cross(c - a) / 2.
            })
            .collect();
        let normals: Vec<W> = areas.iter().map(|a| a.normalize_or_zero()).collect();
        let mut sides = BTreeMap::<[usize; 2], Vec<usize>>::new();
        for (n, t) in triangles.iter().enumerate() {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if a != b {
                    sides.entry([a.min(b), a.max(b)]).or_default().push(n);
                }
            }
        }
        // First the flat pieces.
        let mut parent: Vec<usize> = (0..triangles.len()).collect();
        for found in sides.values() {
            if let [a, b] = found[..]
                && normals[a].dot(normals[b]) > 1. - 1e-7
            {
                let (a, b) = (root(&mut parent, a), root(&mut parent, b));
                parent[a] = b;
            }
        }
        let flat: Vec<usize> = (0..triangles.len()).map(|i| root(&mut parent, i)).collect();
        // Then the facets of a round wall: they turn a little, and are as wide as
        // each other, which a flat face beside a rounding is not.
        let mut area = vec![0.; triangles.len()];
        for (n, &f) in flat.iter().enumerate() {
            area[f] += areas[n].length();
        }
        for (side, found) in &sides {
            let [a, b] = found[..] else { continue };
            let (fa, fb) = (flat[a], flat[b]);
            let turn = normals[a].dot(normals[b]);
            let length = W::from(points[side[0]]).distance(points[side[1]].into()).max(1e-12);
            let widths = [area[fa] / length, area[fb] / length];
            if fa != fb && turn > 0.97 && widths[0].max(widths[1]) < 1.6 * widths[0].min(widths[1]) {
                let (a, b) = (root(&mut parent, a), root(&mut parent, b));
                parent[a] = b;
            }
        }
        // Number them: walls first in the order of their triangles, then the ends.
        let mut groups = BTreeMap::<usize, Vec<usize>>::new();
        for i in 0..triangles.len() {
            groups.entry(root(&mut parent, i)).or_default().push(i);
        }
        let mut faces: Vec<Face> = groups
            .into_values()
            .map(|members| {
                let first = normals[members[0]];
                let flat = members.iter().all(|&i| normals[i].dot(first) > 1. - 1e-6);
                let (mut sum, mut total) = (W::ZERO, 0.);
                for &i in &members {
                    let a = areas[i].length();
                    sum += triangles[i].map(|k| W::from(points[k])).into_iter().sum::<W>() / 3. * a;
                    total += a;
                }
                Face {
                    normal: flat.then(|| first.to_array()),
                    centroid: (sum / f64::max(total, 1e-12)).to_array(),
                    triangles: members,
                }
            })
            .collect();
        faces.sort_by_key(|f| {
            let end = f.normal.map_or(0, |n| if n[2] < -0.999 { 1 } else { u8::from(n[2] > 0.999) * 2 });
            (end, f.triangles.first().copied())
        });
        let mut face_of = vec![0; triangles.len()];
        for (f, face) in faces.iter().enumerate() {
            for &i in &face.triangles {
                face_of[i] = f;
            }
        }
        // The sides between two faces, chained into edges.
        let mut between = BTreeMap::<[usize; 2], Vec<[usize; 2]>>::new();
        for (side, found) in &sides {
            if let [a, b] = found[..] {
                let (a, b) = (face_of[a], face_of[b]);
                if a != b {
                    between.entry([a.min(b), a.max(b)]).or_default().push(*side);
                }
            }
        }
        let mut edges = vec![];
        for (pair, mut left) in between {
            while let Some([a, b]) = left.pop() {
                let mut chain = std::collections::VecDeque::from([a, b]);
                loop {
                    let (head, tail) = (chain[0], chain[chain.len() - 1]);
                    let Some(k) = left.iter().position(|s| s.contains(&head) || s.contains(&tail)) else { break };
                    let [a, b] = left.swap_remove(k);
                    if a == tail {
                        chain.push_back(b);
                    } else if b == tail {
                        chain.push_back(a);
                    } else if a == head {
                        chain.push_front(b);
                    } else {
                        chain.push_front(a);
                    }
                }
                edges.push(Edge { points: chain.into_iter().map(|i| points[i]).collect(), faces: pair });
            }
        }
        // `TopExp` numbers the upright edges of a prism 0, 1, 4, 7, …: put those there.
        let edges = number_uprights(edges, self);
        Topology { faces, edges, face_of }
    }
}

impl Topology {
    /// `SketchPlane::from_face`: the plane of a flat face, at its middle.
    pub fn plane(&self, face: usize) -> Option<SketchPlane> {
        let face = self.faces.get(face)?;
        let n = W::from(face.normal?);
        let x = W::Z.cross(n).try_normalize().unwrap_or(W::X);
        Some(SketchPlane {
            origin: face.centroid,
            normal: n.to_array(),
            x_axis: x.to_array(),
            y_axis: n.cross(x).to_array(),
        })
    }

    /// The outline of a face that has no hole.
    fn ring(&self, face: usize) -> Option<Vec<[f64; 3]>> {
        let near = |a: [f64; 3], b: [f64; 3]| W::from(a).distance(b.into()) < 1e-6;
        let mut left: Vec<&Edge> = self.edges.iter().filter(|e| e.faces.contains(&face)).collect();
        let mut ring = left.pop()?.points.clone();
        while !left.is_empty() {
            let end = *ring.last()?;
            let k = left.iter().position(|e| {
                e.points.first().is_some_and(|&p| near(p, end)) || e.points.last().is_some_and(|&p| near(p, end))
            })?;
            let mut points = left.swap_remove(k).points.clone();
            if !near(points[0], end) {
                points.reverse();
            }
            ring.extend(points.into_iter().skip(1));
        }
        let closed = near(*ring.first()?, *ring.last()?);
        ring.pop();
        closed.then_some(ring)
    }
}

impl Body {
    /// The face of this body pushed or pulled: a body of its own, or this one grown.
    pub(crate) fn push_pull(&self, f: &Feature) -> Result<Self> {
        let topology = self.topology();
        let face = f.extrude_src_face as usize;
        let plane = topology.plane(face).ok_or("Extrude: pick a flat face")?;
        let ring = topology.ring(face).ok_or("A face with a hole cannot be extruded")?;
        let [o, u, v, n] = [plane.origin, plane.x_axis, plane.y_axis, plane.normal].map(W::from);
        let flat = |p: [f64; 3]| [(W::from(p) - o).dot(u), (W::from(p) - o).dot(v)];
        let mut sketch = Feature { plane: plane.clone(), ..Default::default() };
        // A boolean may leave points in the middle of a side.
        let points: Vec<_> = ring.into_iter().map(|p| glam::DVec2::from(flat(p))).collect();
        let count = points.len();
        let turns = |i: usize| {
            let (back, ahead) = (points[(i + count - 1) % count] - points[i], points[(i + 1) % count] - points[i]);
            back.perp_dot(ahead).abs() > 1e-6 * back.length() * ahead.length()
        };
        sketch.profile.points = (0..count).filter(|&i| turns(i)).map(|i| points[i].to_array()).collect();
        sketch.profile.closed = true;
        let mut op = f.clone();
        op.extrude_src_face = -1;
        match f.mode {
            BooleanMode::New => Body::build(&sketch, &op),
            // Joining or cutting at an end of a prism only moves that end.
            BooleanMode::Add | BooleanMode::Cut if n.z.abs() > 0.999 && !self.corners().is_empty() => {
                let [[_, _, lo], [_, _, hi]] = self.bounds();
                let cut = f.mode == BooleanMode::Cut;
                let length = if cut { hi - lo - f.distance } else { hi - lo + f.distance };
                if f.extrude_end != ExtrudeEnd::Blind || f.flip != cut || length <= 1e-9 {
                    return Err("Boolean operations require the solid kernel");
                }
                // From the other end, out through this face.
                sketch.plane.origin = (o - n * (hi - lo)).to_array();
                op.distance = length;
                op.flip = false;
                op.mode = BooleanMode::New;
                Body::build(&sketch, &op)
            }
            // With a hole or a step in it, the rest of the body has to stay as it is.
            BooleanMode::Add | BooleanMode::Cut if n.z.abs() > 0.999 => {
                op.mode = BooleanMode::New;
                crate::combine::combine(self, &Body::build(&sketch, &op)?, f.mode)
            }
            _ => Err("Boolean operations require the solid kernel"),
        }
    }
}

/// The number that the edge above corner `k` of a prism has.
pub(crate) fn upright_id(k: usize) -> usize {
    if k < 2 { k } else { 4 + 3 * (k - 2) }
}

fn number_uprights(edges: Vec<Edge>, body: &Body) -> Vec<Edge> {
    let corners = body.corners();
    if corners.is_empty() {
        return edges;
    }
    let near = |a: [f64; 3], b: [f64; 3]| W::from(a).distance(b.into()) < 1e-6;
    let at = |e: &Edge| {
        let (a, b) = (*e.points.first()?, *e.points.last()?);
        corners.iter().position(|c| (near(c[0], a) && near(c[1], b)) || (near(c[0], b) && near(c[1], a)))
    };
    let mut uprights = BTreeMap::new();
    let mut others = vec![];
    for e in edges {
        match at(&e) {
            Some(k) => {
                uprights.insert(upright_id(k), e);
            }
            None => others.push(e),
        }
    }
    let total = uprights.len() + others.len();
    let mut others = others.into_iter();
    let mut out = vec![];
    for i in 0..total + uprights.keys().next_back().map_or(0, |&k| k + 1) {
        match uprights.remove(&i).or_else(|| others.next()) {
            Some(e) => out.push(e),
            None if uprights.is_empty() => break,
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(sketch: Feature) -> Body {
        let mut d = Document::default();
        d.recipe.features =
            vec![sketch, Feature { kind: CadFeatureType::Extrude, sketch_ref: 0, distance: 5., ..Default::default() }];
        d.recompute().unwrap().remove(0)
    }

    #[test]
    fn a_box_has_six_faces_and_twelve_edges_numbered_like_the_original() {
        let t = pad(Feature { width: 20., height: 10., ..Default::default() }).topology();
        assert_eq!((t.faces.len(), t.edges.len()), (6, 12));
        for id in [0, 1, 4, 7] {
            let p = &t.edges[id].points;
            assert_eq!((p[0][0], p[0][1]), (p[1][0], p[1][1]), "edge {id} is upright");
        }
        let top = t.faces.last().unwrap();
        assert_eq!((top.normal, top.centroid), (Some([0., 0., 1.]), [0., 0., 5.]));
    }

    #[test]
    fn one_picked_edge_is_rounded_or_bevelled() {
        let body = pad(Feature { width: 20., height: 10., ..Default::default() });
        for (kind, loss) in [(CadFeatureType::Fillet, 4. - std::f64::consts::PI), (CadFeatureType::Chamfer, 2.)] {
            let op = Feature { kind, dressup_size: 2., dressup_edges: vec![4], ..Default::default() };
            let next = body.dress(&op).unwrap();
            assert!((next.volume - (1000. - loss * 5.)).abs() < 1e-9, "{}", next.volume);
            assert!((next.signed_mesh_volume() - next.volume).abs() < 0.2);
        }
        let op = Feature { kind: CadFeatureType::Fillet, dressup_edges: vec![2], ..Default::default() };
        assert!(body.dress(&op).is_err());
    }

    #[test]
    fn lines_close_within_rounding_in_any_direction() {
        let line = |p0: [f64; 2], p1: [f64; 2]| SketchEntity { p0, p1, ..Default::default() };
        let mut d = Document::default();
        let entities = vec![
            line([0., 0.], [10., 0.]),
            line([10., 10.], [10., 1e-10]),
            line([10., 10.], [0., 10.]),
            line([0., 10.], [1e-10, 0.]),
        ];
        d.recipe.features = vec![
            Feature { entities, ..Default::default() },
            Feature { kind: CadFeatureType::Extrude, sketch_ref: 0, distance: 5., ..Default::default() },
        ];
        assert!((d.recompute().unwrap()[0].volume - 500.).abs() < 1e-6);
    }

    #[test]
    fn a_face_is_pushed_and_pulled() {
        let body = pad(Feature { width: 20., height: 10., ..Default::default() });
        let top = body.topology().faces.len() as i32 - 1;
        let op = |mode, flip, face| Feature {
            kind: CadFeatureType::Extrude,
            extrude_src_face: face,
            distance: 3.,
            mode,
            flip,
            ..Default::default()
        };
        let grown = body.push_pull(&op(BooleanMode::Add, false, top)).unwrap();
        assert_eq!(grown.bounds(), [[-10., -5., 0.], [10., 5., 8.]]);
        let cut = body.push_pull(&op(BooleanMode::Cut, true, top)).unwrap();
        assert_eq!(cut.bounds(), [[-10., -5., 0.], [10., 5., 2.]]);
        let side = body.push_pull(&op(BooleanMode::New, false, 0)).unwrap();
        assert!([300., 150.].iter().any(|v| (side.volume - v).abs() < 1e-6), "{}", side.volume);
        assert!(body.push_pull(&op(BooleanMode::Add, false, 0)).is_err());
    }

    #[test]
    fn a_pushed_face_leaves_the_holes_of_its_body() {
        let hole = |through, depth| Feature {
            kind: CadFeatureType::Hole,
            hole_diameter: 4.,
            hole_depth: depth,
            hole_through: through,
            ..Default::default()
        };
        let base = pad(Feature { width: 20., height: 10., ..Default::default() });
        let bored = base.bore(&hole(false, 3.)).unwrap();
        let blind = 1000. - 12. * std::f64::consts::PI;
        for (mode, flip, change) in [(BooleanMode::Add, false, 400_f64), (BooleanMode::Cut, true, -200.)] {
            let op = Feature {
                kind: CadFeatureType::Extrude,
                extrude_src_face: bored.topology().faces.len() as i32 - 1,
                distance: change.abs() / 200.,
                mode,
                flip,
                ..Default::default()
            };
            let next = bored.push_pull(&op).unwrap();
            assert!((next.volume - (blind + change)).abs() < 0.1, "{mode:?} {}", next.volume);
            // And once more, on the face that this left.
            let again = Feature { extrude_src_face: next.topology().faces.len() as i32 - 1, distance: 1., ..op };
            let next = next.push_pull(&again).unwrap();
            let change = change + 200. * change.signum();
            assert!((next.volume - (blind + change)).abs() < 0.2, "{mode:?} {}", next.volume);
        }
        // Its corners are not those of a plain prism either.
        let round =
            Feature { kind: CadFeatureType::Fillet, dressup_size: 2., dressup_edges: vec![4], ..hole(false, 3.) };
        assert!(bored.dress(&round).is_err());
    }

    #[test]
    fn a_round_wall_is_one_face() {
        let t = pad(Feature { shape: SketchShape::Circle, radius: 8., ..Default::default() }).topology();
        assert_eq!((t.faces.len(), t.edges.len()), (3, 2));
        assert_eq!(t.faces.iter().filter(|f| f.normal.is_none()).count(), 1);
    }
}
