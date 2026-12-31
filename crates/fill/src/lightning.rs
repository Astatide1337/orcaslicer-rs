//! Lightning trees use arena indices so that roots can change without
//! changing the order of siblings or invalidating locator entries.
use super::*;
use orca_cxx::random::{Engine, Mt19937_64 as Random};
mod distance;
mod propagate;
use propagate::Boundary;
pub use propagate::{generate, generate_with_overhangs};
fn hash(p: Point) -> u64 {
    ((89 * 31 + p.x) * 31 + p.y) as u64
}
fn edges(paths: &(impl PathSource + ?Sized)) -> Vec<Line> {
    let mut out = vec![];
    for ring in paths.paths() {
        if ring.len() > 2 {
            let mut a = *ring.last().unwrap();
            for &b in ring {
                out.push(Line::new(a, b));
                a = b
            }
        }
    }
    out
}
#[derive(Clone)]
struct Node {
    p: Point,
    children: Vec<usize>,
    parent: Option<usize>,
    ground: Option<Point>,
}
#[derive(Clone, Default)]
pub struct Layer {
    nodes: Vec<Node>,
    roots: Vec<usize>,
}
#[derive(Clone, Copy)]
pub struct Settings {
    pub radius: Coord,
    pub wall: Coord,
    pub prune: Coord,
    pub straighten: Coord,
    pub scale: Scale,
}
enum Ground {
    Wall(Point),
    Branch(usize),
}
impl Layer {
    fn add(&mut self, p: Point, parent: Option<usize>) -> usize {
        let i = self.nodes.len();
        self.nodes.push(Node { p, children: vec![], parent, ground: parent.is_none().then_some(p) });
        if let Some(j) = parent {
            self.nodes[j].children.push(i)
        }
        i
    }
    fn visit(&self, i: usize, out: &mut Vec<usize>) {
        out.push(i);
        for &child in &self.nodes[i].children {
            self.visit(child, out)
        }
    }
    fn order(&self) -> Vec<usize> {
        let mut v = vec![];
        for &root in &self.roots {
            self.visit(root, &mut v)
        }
        v
    }
    fn ground(
        &self,
        p: Point,
        boundary: &Boundary,
        locator: &[usize],
        settings: Settings,
        exclude: Option<usize>,
    ) -> Ground {
        let mut best = f64::MAX;
        let mut nearest = p;
        for &line in &boundary.outline {
            let (d, q) = line.closest(p, false);
            if d < best {
                best = d;
                nearest = q
            }
        }
        let mut dist = p.distance_to(nearest) as Coord;
        let mut found = Ground::Wall(nearest);
        if dist < settings.wall - if exclude.is_some() { 100 } else { 0 } {
            return found;
        }
        let cell = settings.scale.scaled(4.);
        let origin = boundary.extents.min;
        let grid = |q: Point| ((q.y - origin.y) / cell, (q.x - origin.x) / cell);
        let min = grid(p - Point::new(dist, dist));
        let max = grid(p + Point::new(dist + cell, dist + cell));
        let mut key = (Coord::MIN, Coord::MIN);
        for &i in locator.iter().rev() {
            let node = &self.nodes[i];
            let q = node.p;
            let k = grid(q);
            if k.0 < min.0 || k.0 >= max.0 || k.1 < min.1 || k.1 >= max.1 {
                continue;
            }
            let valence = usize::from(node.parent.is_some()) + node.children.len();
            let d = p.distance_to(q) as Coord - if (1..4).contains(&valence) { 4 * settings.radius } else { 0 };
            if d > dist || (d == dist && k >= key) {
                continue;
            }
            if let Some(root) = exclude {
                let mut j = i;
                while let Some(parent) = self.nodes[j].parent {
                    j = parent
                }
                if j == root {
                    continue;
                }
            }
            if boundary.crosses(p, q) {
                continue;
            }
            key = k;
            dist = d;
            found = Ground::Branch(i)
        }
        found
    }
    fn grow(&mut self, boundary: &Boundary, overhang: &[Polygon], settings: Settings) {
        if boundary.outline.is_empty() {
            return;
        }
        let mut locator = self.order();
        distance::DistanceField::new(overhang, boundary.extents, settings.radius).generate(|p| {
            let (parent, new) = match self.ground(p, boundary, &locator, settings, None) {
                Ground::Wall(q) => {
                    let id = self.add(q, None);
                    self.roots.push(id);
                    (id, true)
                }
                Ground::Branch(j) => (j, false),
            };
            let child = self.add(p, Some(parent));
            locator.push(child);
            if new {
                locator.push(parent)
            }
            self.nodes[parent].p
        });
    }
    fn emit(&self, node: usize, index: usize, lines: &mut Vec<Polyline>, rng: &mut Random) {
        let v = &self.nodes[node];
        if v.children.is_empty() {
            lines[index].points.push(v.p);
            return;
        }
        let first = rng.draw() as usize % v.children.len();
        for k in 0..v.children.len() {
            let j = if k == 0 {
                index
            } else {
                lines.push(Polyline::default());
                lines.len() - 1
            };
            self.emit(v.children[(first + k) % v.children.len()], j, lines, rng);
            lines[j].points.push(v.p)
        }
    }
    pub fn convert(&self, region: &ExPolygon, overlap: Coord) -> Vec<Polyline> {
        let mut out = vec![];
        for &root in &self.roots {
            let mut lines = vec![Polyline::default()];
            self.emit(root, 0, &mut lines, &mut Random::new(hash(self.nodes[root].p)));
            let mut i = 0;
            while i < lines.len() {
                let pts = &mut lines[i].points;
                let mut remaining = overlap;
                while pts.len() > 1 {
                    let n = pts.len();
                    let a = pts[n - 1];
                    let v = pts[n - 2] - a;
                    let len = v.norm_squared().sqrt() as Coord;
                    if len >= remaining {
                        pts[n - 1] = if len == 0 {
                            // Eigen casts a zero-length junction's NaN to INT_MIN on x86.
                            let shift = |x: Coord| x.wrapping_add(Coord::MIN);
                            Point::new(shift(a.x), shift(a.y))
                        } else {
                            a + v.mul_trunc(remaining as f64 / len as f64)
                        };
                        break;
                    }
                    remaining -= len;
                    pts.pop();
                }
                if pts.len() < 2 {
                    lines.swap_remove(i);
                } else {
                    i += 1
                }
            }
            out.extend(lines)
        }
        intersection_pl(&out, region)
    }
}
impl Fill {
    pub fn lightning(&self, surface: &ExPolygon, params: FillParams, trees: &Layer) -> Vec<Polyline> {
        let mut out = vec![];
        for region in self.regions(surface) {
            let mut lines = trees.convert(&region, self.scale.scaled(0.5 * self.spacing - self.overlap));
            let width = self.scale.scale(self.spacing) * params.multiline as f64;
            let reach = 0.5 * if params.multiline > 1 { width } else { width / (params.density as f64).max(EPSILON) };
            for line in &mut lines {
                smooth_corners(
                    &mut line.points,
                    false,
                    params.smooth_factor,
                    self.scale.scale(params.resolution.max(0.005)),
                    reach,
                    |_, _| true,
                )
            }
            multiline_fill(&mut lines, params.multiline, self.spacing as f32, self.scale);
            let mut lines = intersection_pl(&lines, &region);
            if params.multiline > 1 {
                join_close_ends(&mut lines, self.scale.scaled_epsilon(), true, self.scale)
            }
            out.extend(self.chain_or_connect(lines, &region, params))
        }
        out
    }
}
