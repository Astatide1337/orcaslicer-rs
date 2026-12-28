//! LineSplit.cpp: encode original vertices by index and intersections by -(edge + 1).
use orca_clipper2::{libstdcxx_sort::sort_by, z};
use orca_geometry::*;

#[derive(Clone, Copy)]
pub(super) struct Split {
    pub p: Point,
    pub clipped: bool,
    index: Coord,
}
impl Split {
    pub fn src(self) -> usize {
        if self.index < 0 { (-self.index - 1) as usize } else { self.index as usize }
    }
}
const CLIP: Coord = Coord::MAX;
fn resolve(points: &[Point], q: Point, eps: f64) -> Coord {
    let xy = |p: Point| [p.x as f64, p.y as f64];
    let lines: Vec<_> = points.windows(2).map(|p| Linef::new(xy(p[0]), xy(p[1]))).collect();
    let candidates = AabbTreeLines::new(&lines).all_in_radius_squared(xy(q), eps * eps);
    for &i in &candidates {
        let (a, b) = (points[i], points[i + 1]);
        if q == a {
            return i as Coord;
        }
        if q == b {
            return i as Coord + 1;
        }
        let u = b - a;
        let v = q - a;
        if u.x * v.y == u.y * v.x && if a.x != b.x { (q.x > a.x) == (q.x < b.x) } else { (q.y > a.y) == (q.y < b.y) } {
            return -(i as Coord) - 1;
        }
    }
    -(candidates[0] as Coord) - 1
}
pub(super) fn split(mut points: Vec<Point>, clip: &[ExPolygon], closed: bool, scale: Scale) -> Vec<Split> {
    if points.is_empty() || clip.is_empty() {
        return vec![];
    }
    if closed {
        points.push(points[0])
    }
    let mut engine = z::Clipper64::new();
    engine.set_preserve_collinear(true);
    engine.set_z_callback(|a, b, c, d, p| {
        let ends = [a, b, c, d];
        if !ends.iter().any(|q| q.x == p.x && q.y == p.y) {
            p.z = -ends.iter().map(|q| q.z).min().unwrap() - 1;
        }
    });
    engine.add_open_subject(&vec![
        points.iter().enumerate().map(|(i, p)| z::Point64::new_z(p.x, p.y, i as Coord)).collect(),
    ]);
    engine
        .add_clip(&clip.paths().map(|ring| ring.iter().map(|p| z::Point64::new_z(p.x, p.y, CLIP)).collect()).collect());
    let mut paths = vec![];
    engine.execute(z::ClipType::Intersection, z::FillRule::NonZero, &mut vec![], Some(&mut paths));
    if paths.is_empty() {
        return vec![];
    }
    let mut nodes = vec![Vec::<Vec<Split>>::new(); points.len()];
    let distance = |v: Split| {
        let d = v.p - points[v.src()];
        d.x * d.x + d.y * d.y
    };
    for path in paths {
        let mut segment: Vec<_> = path
            .into_iter()
            .map(|q| {
                let p = Point::new(q.x, q.y);
                Split {
                    p,
                    clipped: true,
                    index: if q.z == CLIP { resolve(&points, p, scale.scaled_epsilon()) } else { q.z },
                }
            })
            .collect();
        sort_by(&mut segment, |a, b| {
            a.src()
                .cmp(&b.src())
                .then_with(|| (a.index < 0).cmp(&(b.index < 0)))
                .then_with(|| distance(*a).cmp(&distance(*b)))
        });
        let front = segment[0];
        let list = &mut nodes[front.src()];
        let pos = if front.index >= 0 {
            0
        } else {
            list.iter().position(|s| s[0].index < 0 && distance(s[0]) > distance(front)).unwrap_or(list.len())
        };
        list.insert(pos, segment);
    }
    let mut result = Vec::<Split>::new();
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        let vertex = Split { p: points[i], clipped: false, index: i as Coord };
        if node.is_empty() {
            result.push(vertex);
            i += 1;
            continue;
        }
        if node[0][0].index < 0 && result.last().is_none_or(|q| q.src() != i) {
            result.push(vertex)
        }
        for segment in node {
            result.extend_from_slice(segment);
            result.last_mut().unwrap().clipped = false
        }
        let last = *result.last().unwrap();
        if last.index < 0 {
            let next = last.src();
            i = next + usize::from(next == i || nodes[next].is_empty());
        } else {
            result.pop();
            i = last.src();
        }
    }
    if closed {
        result.pop();
    }
    result
}
