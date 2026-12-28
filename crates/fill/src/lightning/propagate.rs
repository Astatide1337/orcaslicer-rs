//! Prune and straighten before clipping the tree against the lower layer.
use super::*;
fn normalized(v: Point, d: Coord) -> Point {
    let len = v.norm_squared().sqrt();
    if len == 0. {
        return v;
    }
    Point::new((v.x as f64 / len * d as f64) as Coord, (v.y as f64 / len * d as f64) as Coord)
}
fn ratio(v: Point, n: Coord, d: Coord) -> Point {
    Point::new(v.x * n / d, v.y * n / d)
}
fn inflated(mut b: BoundingBox, scale: Scale) -> BoundingBox {
    b.offset(scale.scaled_epsilon());
    b
}
pub(super) struct Boundary<'a> {
    paths: &'a [Polygon],
    pub outline: Vec<Line>,
    pub extents: BoundingBox,
    grid: EdgeGrid,
    resolution: Coord,
}
impl<'a> Boundary<'a> {
    /// `bounds` decides which cells a line visits, and a line misses an edge that it only touches in another cell.
    fn new(paths: &'a [Polygon], mut bounds: BoundingBox, scale: Scale) -> Self {
        let extents = paths.extents();
        bounds.merge_box(inflated(extents, scale));
        let resolution = scale.scaled(4.);
        let points: Vec<_> = paths.iter().map(|p| p.points.clone()).collect();
        let grid = EdgeGrid::with_bounds(&points, resolution, false, bounds).unwrap();
        Self { paths, outline: edges(paths), extents, grid, resolution }
    }
    /// Whether an edge crosses the line in the cells that the line visits.
    pub fn crosses(&self, a: Point, b: Point) -> bool {
        let line = Line::new(a, b);
        let mut hit = false;
        self.grid.visit_line(line, |row, col| {
            hit = self.grid.cell(row, col).unwrap().iter().any(|&(ring, i)| {
                let pts = &self.paths[ring].points;
                segments_intersect(Line::new(pts[i], pts[(i + 1) % pts.len()]), line)
            });
            !hit
        });
        hit
    }
    fn inside(&self, p: Point) -> bool {
        let mut inside = false;
        for ring in self.paths {
            if ring.contains(p, true) {
                if !ring.contains(p, false) {
                    return true;
                }
                inside = !inside
            }
        }
        inside
    }
    fn collision(&self, a: Point, b: Point) -> Option<Point> {
        let mut hit = [0., 0.];
        let mut best = f64::MAX;
        self.grid.visit_line(Line::new(a, b), |row, col| {
            for &(ring, i) in self.grid.cell(row, col).unwrap() {
                let pts = &self.paths[ring].points;
                let (p, v) = (pts[i], pts[(i + 1) % pts.len()]);
                // The reference interprets the endpoints as direction vectors here.
                let denom = v.cross(b);
                if denom.abs() < EPSILON {
                    continue;
                }
                let d = p - a;
                let s = v.cross(d) * denom.signum();
                let t = -b.cross(d) * denom.signum();
                if s < 0. || t < 0. || s > denom.abs() || t > denom.abs() {
                    continue;
                }
                let dx = hit[0] - b.x as f64;
                let dy = hit[1] - b.y as f64;
                let distance = dx * dx + dy * dy;
                if distance < best {
                    best = distance;
                    let f = t / denom.abs();
                    hit = [p.x as f64 + f * v.x as f64, p.y as f64 + f * v.y as f64]
                }
            }
            true
        });
        (best < (2. * self.resolution as f64).powi(2)).then(|| Point::rounded(hit[0], hit[1]))
    }
}
impl Layer {
    fn prune(&mut self, i: usize, d: Coord) -> Coord {
        if d <= 0 {
            return 0;
        }
        let a = self.nodes[i].p;
        let mut longest = 0;
        let mut children = std::mem::take(&mut self.nodes[i].children);
        children.retain(|&child| {
            let done = self.prune(child, d);
            if done >= d {
                longest = longest.max(done);
                return true;
            }
            let delta = a - self.nodes[child].p;
            let total = done + delta.norm_squared().sqrt() as Coord;
            longest = longest.max(total.min(d));
            if total <= d {
                return false;
            }
            self.nodes[child].p += normalized(delta, d - done);
            true
        });
        self.nodes[i].children = children;
        longest
    }
    fn straighten(&mut self, i: usize, above: Point, acc: Coord, settings: Settings) -> (Point, Coord) {
        let p = self.nodes[i].p;
        let m = settings.straighten;
        if self.nodes[i].children.len() == 1 {
            let child = self.nodes[i].children[0];
            let len = p.distance_to(self.nodes[child].p) as Coord;
            let (b, total) = self.straighten(child, above, acc + len, settings);
            if above != b {
                let dest = above + ratio(b - above, acc, total.max(1));
                self.nodes[i].p =
                    if (dest - p).norm_squared() <= (m * m) as f64 { dest } else { p + normalized(dest - p, m) }
            }
            let child = self.nodes[i].children[0];
            if let Some(parent) = self.nodes[i].parent {
                let a = self.nodes[parent].p;
                let b = self.nodes[child].p;
                if (b - a).norm_squared() < (settings.scale.scaled(4.) as f64 / 2.).powi(2)
                    && Line::new(a, b).distance_to_squared(self.nodes[i].p) < 100.
                {
                    self.nodes[child].parent = Some(parent);
                    if let Some(sibling) = self.nodes[parent].children.iter_mut().find(|k| **k == i) {
                        *sibling = child
                    }
                }
            }
            return (b, total);
        }
        let mut delta = normalized(above - p, 1000);
        let mut fixed = false;
        for j in 0..self.nodes[i].children.len() {
            let child = self.nodes[i].children[j];
            let len = p.distance_to(self.nodes[child].p) as Coord;
            let (q, total) = self.straighten(child, p, len, settings);
            delta += normalized(q - p, 1000);
            fixed |= total < m;
        }
        if !fixed && self.nodes[i].parent.is_some() && !self.nodes[i].children.is_empty() {
            let len = delta.norm_squared().sqrt() as Coord;
            let limit = m * 3 / 4;
            if len > limit {
                delta = ratio(delta, limit, len)
            }
            self.nodes[i].p += delta
        }
        (self.nodes[i].p, acc)
    }
    fn realign(&mut self, i: usize, boundary: &Boundary) {
        let p = self.nodes[i].p;
        let inside = boundary.inside(p);
        let children = std::mem::take(&mut self.nodes[i].children);
        for child in children {
            self.realign(child, boundary);
            let q = self.nodes[child].p;
            if !boundary.inside(q) {
                continue;
            }
            if inside && boundary.collision(q, p).is_none() {
                self.nodes[i].children.push(child)
            } else {
                if inside {
                    self.nodes[i].ground = None
                }
                self.nodes[child].parent = None;
                self.nodes[child].ground = (!inside).then_some(p);
                self.roots.push(child)
            }
        }
    }
    fn reroot(&mut self, i: usize, new_parent: Option<usize>) {
        if let Some(parent) = self.nodes[i].parent {
            self.reroot(parent, Some(i));
            self.nodes[i].children.push(parent)
        }
        if let Some(j) = new_parent {
            self.nodes[i].children.retain(|&child| child != j)
        }
        self.nodes[i].parent = new_parent
    }
    fn reconnect(&mut self, roots: Vec<usize>, boundary: &Boundary, settings: Settings) {
        let mut locator = self.order();
        for root in roots {
            let index = self.roots.iter().position(|&i| i == root).unwrap();
            let p = self.nodes[root].p;
            if let Some(q) = self.nodes[root].ground
                && q != p
                && let Some(hit) = boundary.collision(p, q)
            {
                let new = self.add(hit, None);
                self.nodes[root].parent = Some(new);
                self.nodes[new].children.push(root);
                locator.push(new);
                self.roots[index] = new;
                continue;
            }
            let attach = match self.ground(p, boundary, &locator, settings, Some(root)) {
                Ground::Wall(q) => {
                    if p == q {
                        continue;
                    }
                    let new = self.add(q, None);
                    self.roots[index] = new;
                    locator.push(new);
                    new
                }
                Ground::Branch(j) => {
                    self.roots.swap_remove(index);
                    j
                }
            };
            let mut ids = vec![];
            self.visit(root, &mut ids);
            let nearest =
                ids.into_iter().min_by_key(|&i| self.nodes[i].p.distance_to(self.nodes[attach].p) as Coord).unwrap();
            self.reroot(nearest, None);
            self.nodes[attach].children.push(nearest);
            self.nodes[nearest].parent = Some(attach)
        }
    }
    // Carry only live branches. Copying the whole arena retains pruned nodes
    // for every subsequent layer of a tall print.
    fn copy_branch(&self, i: usize, parent: Option<usize>, dst: &mut Self) -> usize {
        let node = &self.nodes[i];
        let id = dst.add(node.p, parent);
        dst.nodes[id].ground = node.ground;
        for &child in &node.children {
            self.copy_branch(child, Some(id), dst);
        }
        id
    }
    fn below(&self, boundary: &Boundary, overhang: &[Polygon], settings: Settings) -> Self {
        let mut layer = Self::default();
        if boundary.paths.is_empty() {
            return layer;
        }
        let roots: Vec<_> = self.roots.iter().map(|&i| self.copy_branch(i, None, &mut layer)).collect();
        for root in roots {
            let p = layer.nodes[root].p;
            layer.nodes[root].ground.get_or_insert(p);
            layer.prune(root, settings.prune);
            layer.straighten(root, p, 0, settings);
            layer.realign(root, boundary);
            if boundary.inside(layer.nodes[root].p) {
                layer.roots.push(root)
            }
        }
        let old = layer.roots.clone();
        if !overhang.is_empty() {
            layer.grow(boundary, overhang, settings)
        }
        layer.reconnect(old, boundary, settings);
        layer
    }
    fn extents(&self) -> BoundingBox {
        let mut bounds = BoundingBox::default();
        self.order().into_iter().for_each(|i| bounds.merge(self.nodes[i].p));
        bounds
    }
}
pub fn generate(slices: &[Vec<Polygon>], settings: Settings) -> Vec<Layer> {
    generate_layers(slices, None, settings)
}

/// Tree supports supply their own contact regions between successive layers.
pub fn generate_with_overhangs(slices: &[Vec<Polygon>], overhangs: &[Vec<Polygon>], settings: Settings) -> Vec<Layer> {
    assert_eq!(slices.len(), overhangs.len());
    generate_layers(slices, Some(overhangs), settings)
}

fn generate_layers(slices: &[Vec<Polygon>], overhangs: Option<&[Vec<Polygon>]>, settings: Settings) -> Vec<Layer> {
    let mut layers: Vec<Layer> = Vec::with_capacity(slices.len());
    let mut bounds = BoundingBox::default();
    for (i, outline) in slices.iter().enumerate().rev() {
        let computed;
        let overhang = if let Some(areas) = overhangs {
            &areas[i]
        } else {
            let above = slices.get(i + 1).map_or(&[][..], Vec::as_slice);
            computed = diff(&offset(outline, -(settings.wall as f32), Join::MITER), above);
            &computed
        };
        // The bounds of the layers above stay part of the grid.
        if let Some(trees) = layers.last().map(Layer::extents) {
            bounds.merge_box(inflated(trees, settings.scale));
        }
        let boundary = Boundary::new(outline, bounds, settings.scale);
        bounds = boundary.grid.bounds();
        let next = if let Some(layer) = layers.last() {
            layer.below(&boundary, overhang, settings)
        } else {
            let mut layer = Layer::default();
            layer.grow(&boundary, overhang, settings);
            layer
        };
        layers.push(next)
    }
    layers.reverse();
    layers
}
