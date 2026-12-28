//! Connect adjacent scan lines in contour order. A vertical link turns
//! around a hole or a narrow neck without crossing the next stroke.
mod monotonic;
use super::*;
type Id = (usize, usize);
#[derive(Clone, Copy, PartialEq)]
enum Quality {
    Valid,
    Long,
    Invalid,
}
#[derive(Clone, Copy)]
struct Link {
    to: Id,
    quality: Quality,
}
#[derive(Clone, Copy)]
struct Node {
    hit: Hit,
    pt: Point,
    inner: bool,
    links: [Option<Link>; 2],
    up_used: bool,
    right_used: bool,
}
struct Graph {
    rings: Vec<Polygon>,
    cols: Vec<Vec<Node>>,
}
impl std::ops::Index<Id> for Graph {
    type Output = Node;
    fn index(&self, (x, i): Id) -> &Node {
        &self.cols[x][i]
    }
}
impl Graph {
    fn arc(&self, a: Id, b: Id, forward: bool, mut emit: impl FnMut(Point)) {
        let pts = &self.rings[self[a].hit.ring].points;
        let mut i = self[a].hit.segment;
        while i != self[b].hit.segment {
            if forward {
                emit(pts[i]);
                i = (i + 1) % pts.len()
            } else {
                i = (i + pts.len() - 1) % pts.len();
                emit(pts[i])
            }
        }
        emit(self[b].pt);
    }
    fn length(&self, a: Id, b: Id, forward: bool) -> f64 {
        let (start, end) = if forward { (a, b) } else { (b, a) };
        let mut prev = self[start].pt;
        let mut len = 0.;
        self.arc(start, end, true, |p| {
            len += prev.distance_to(p);
            prev = p
        });
        len
    }
    fn link(&self, id: Id, right: bool) -> Option<Id> {
        let (x, _) = id;
        let h = self[id].hit;
        let n = self.rings[h.ring].points.len();
        let adjacent = if right { x + 1 } else { x.wrapping_sub(1) };
        let mut result = None;
        let mut best = n;
        for col in [adjacent, x] {
            let Some(nodes) = self.cols.get(col) else { continue };
            for (j, v) in nodes.iter().enumerate() {
                if v.hit.ring != h.ring || (v.hit.low == h.low) != (col == adjacent) {
                    continue;
                }
                let k = v.hit.segment;
                // The same edge is an unbeatable continuation. Adjacent columns win ties.
                if k == h.segment {
                    return Some((col, j));
                }
                let (a, b) = if right == h.low { (k, h.segment) } else { (h.segment, k) };
                let distance = if a >= b { a - b } else { a + n - b };
                if distance < best {
                    best = distance;
                    result = Some((col, j))
                }
            }
        }
        result
    }
    fn connect(&mut self, max: Coord, disconnect: bool) {
        for x in 0..self.cols.len() {
            for i in 0..self.cols[x].len() {
                // Only inner intersections can continue along the perimeter.
                if !self.cols[x][i].inner {
                    continue;
                }
                let id = (x, i);
                let mut links =
                    [false, true].map(|right| self.link(id, right).map(|to| Link { to, quality: Quality::Valid }));
                let conflict = matches!(links,[Some(a),Some(b)] if a.to.0==x&&b.to.0==x&&(a.to.1>i)==(b.to.1>i));
                for (side, link) in links.iter_mut().enumerate() {
                    if let Some(link) = link {
                        let (y, j) = link.to;
                        if conflict || (x == y && self.cols[x][i.min(j) + 1..i.max(j)].iter().any(|v| v.inner)) {
                            link.quality = Quality::Invalid
                        } else if disconnect
                            || (max > 0 && self.length(id, link.to, self[id].hit.low == (side == 1)) > max as f64)
                        {
                            link.quality = Quality::Long
                        }
                    }
                }
                self.cols[x][i].links = links;
            }
            for i in 0..self.cols[x].len() {
                for (side, link) in self.cols[x][i].links.into_iter().enumerate() {
                    if let Some(Link { to: (y, j), quality: Quality::Invalid }) = link
                        && x == y
                        && let Some(back) = &mut self.cols[x][j].links[side]
                    {
                        back.quality = Quality::Invalid
                    }
                }
            }
        }
    }
    fn available(&self, a: Id, link: Link) -> bool {
        let (x, j) = link.to;
        let v = self[link.to];
        link.quality == Quality::Valid
            && x != a.0
            && !(if x > a.0 { self[a].right_used } else { v.right_used })
            && !self.cols[x][if v.hit.low { j - 1 } else { j + 1 }].inner
            && !self.cols[x][if v.hit.low { j } else { j - 1 }].up_used
    }
    fn trace(&mut self, consistent: bool, eps: f64) -> Vec<Polyline> {
        let mut out = vec![];
        for col in 0..self.cols.len() {
            let n = self.cols[col].len();
            for k in 0..n {
                let start = if consistent && col % 2 == 1 { n - 1 - k } else { k };
                let v = self.cols[col][start];
                if v.inner || self.cols[col][if v.hit.low { start } else { start - 1 }].up_used {
                    continue;
                }
                let mut path = vec![v.pt];
                let (mut x, mut i) = (col, start);
                loop {
                    let up = self.cols[x][i].hit.low;
                    let col = &mut self.cols[x];
                    if up {
                        if col[i].inner {
                            i -= 1
                        }
                        while col[i].inner || col[i].hit.low {
                            col[i].up_used = true;
                            i += 1
                        }
                    } else {
                        if col[i].inner {
                            col[i].up_used = true
                        }
                        while col[i].inner || !col[i].hit.low {
                            i -= 1;
                            col[i].up_used = true
                        }
                    }
                    let end = i;
                    i = if up { i - 1 } else { i + 1 };
                    if col[i].inner {
                        let a = (x, i);
                        let [left, right] = self[a].links;
                        let prev = left.filter(|&link| !consistent && self.available(a, link));
                        let next = right.filter(|&link| self.available(a, link));
                        if let Some(Link { to: (y, j), .. }) = left
                            && y != x
                        {
                            self.cols[y][j].right_used = true
                        }
                        if right.is_some_and(|l| l.to.0 != x) {
                            self.cols[x][i].right_used = true
                        }
                        let choice = match (prev, next) {
                            (Some(b), Some(c)) => {
                                if self.length(a, c.to, !up) < self.length(a, b.to, up) {
                                    Some(c)
                                } else {
                                    Some(b)
                                }
                            }
                            _ => prev.or(next),
                        };
                        if let Some(Link { to, .. }) = choice {
                            path.push(self[a].pt);
                            self.arc(a, to, (to.0 > x) != up, |pt| path.push(pt));
                            (x, i) = to;
                            continue;
                        }
                        if let Some((side, Link { to, quality })) = [left, right]
                            .into_iter()
                            .enumerate()
                            .find_map(|(side, l)| l.filter(|l| l.to.0 == x && (l.to.1 > i) == up).map(|l| (side, l)))
                            && quality != Quality::Invalid
                            && !self.cols[x][if up { to.1 } else { to.1 - 1 }].up_used
                        {
                            path.push(self[a].pt);
                            if quality == Quality::Valid {
                                self.arc(a, to, (side == 0) == up, |pt| path.push(pt))
                            } else {
                                out.push(Polyline::new(path));
                                path = vec![self[to].pt]
                            }
                            for v in &mut self.cols[x][i.min(to.1)..i.max(to.1)] {
                                v.up_used = true
                            }
                            self.cols[x][i].right_used = true;
                            self.cols[x][end].right_used = true;
                            i = to.1;
                            continue;
                        }
                    }
                    path.push(self.cols[x][end].pt);
                    path.dedup();
                    if path.len() > 2
                        || (path.len() == 2
                            && ((path[0].x - path[1].x).abs() as f64 >= eps
                                || (path[0].y - path[1].y).abs() as f64 >= eps))
                    {
                        out.push(Polyline::new(path))
                    }
                    break;
                }
            }
        }
        out
    }
}
impl Fill {
    pub(super) fn by_lines(
        &mut self,
        surface: &ExPolygon,
        params: FillParams,
        l: SweepLayer,
        skeleton: bool,
    ) -> Vec<Polyline> {
        let s = self.scale;
        let consistent = matches!(l.pattern, ZigZag | CrossZag | LockedZag);
        let a = (l.angle
            + if l.pattern != AlignedRectilinear && l.layer % 2 == 1 { FRAC_PI_2 } else { 0. }
            + FRAC_PI_2
            + if skeleton { FRAC_PI_2 } else { 0. }) as f64;
        let zero = Point::new(0, 0);
        let mut src = surface.clone();
        src.rotate(-a, zero);
        src.remove_sticks();
        let d1 = s.scale(self.overlap - (0.5 - 0.45f32 as f64) * self.spacing) as f32 as Coord;
        let d2 = s.scale(self.overlap - 0.5 * self.spacing) as f32 as Coord;
        if d2 >= 0 {
            return vec![];
        }
        let mut rings = if d1 == 0 {
            src.paths().map(|p| Polygon::new(p.to_vec())).collect()
        } else {
            offset(&src, d1 as f32, Join::MITER)
        };
        let mut inner = offset(&rings, -((d1 - d2) as f32), Join::MITER);
        let min = 0.01 * d2 as f64 * d2 as f64;
        for group in [&mut rings, &mut inner] {
            group.retain(|r| r.area().abs() >= min);
            for r in group {
                r.remove_sticks();
                r.remove_duplicate_points();
            }
        }
        if inner.is_empty() {
            return vec![];
        }
        let outer = rings.len();
        rings.extend(inner);
        let mut step = (s.scale(self.spacing) / params.density as f64) as Coord;
        let src_bb = src.extents();
        let mut bb = src_bb;
        let center = l.bounds.center();
        if consistent {
            bb = l.bounds;
            bb.translate(-center);
            bb.merge(Point::new(bb.min.y, bb.min.x));
            bb.merge(Point::new(bb.max.y, bb.max.x));
            bb = bb.scaled(std::f64::consts::SQRT_2);
            bb.translate(center.rotated(-a))
        }
        let full = params.density > 0.9999;
        if full && !params.dont_adjust {
            let original = step;
            step = adjust_solid_spacing(src_bb.size().x, step);
            if params.density != 1. || step != original {
                self.spacing = s.unscaled(step)
            }
        } else {
            bb.min.x = align_to_grid(bb.min.x, step, center.rotated(-a).x)
        }
        let mut count = ((bb.max.x - bb.min.x + step - 1) / step) as usize;
        let mut x0 = bb.min.x;
        if full {
            x0 += (step + s.scaled_epsilon() as Coord) / 2
        }
        let gap = (l.horizontal_move / step as f32) as Coord;
        if gap % 2 != 0 {
            count += 1
        }
        // The compound assignment rounds the whole coordinate to float even for zero move.
        x0 = (x0 as f32 + (l.horizontal_move - ((gap - gap.rem_euclid(2)) * step) as f32)) as Coord;
        let cols = slice(&rings, x0, step, count)
            .into_iter()
            .enumerate()
            .map(|(x, hits)| {
                hits.iter()
                    .enumerate()
                    .map(|(i, &hit)| Node {
                        hit,
                        pt: Point::new(x0 + x as Coord * step, hit.y()),
                        inner: hit.ring >= outer,
                        links: [None; 2],
                        up_used: hit.ring < outer
                            && hit.low
                            && hits.get(i + 1).is_some_and(|h| h.ring < outer && !h.low),
                        right_used: false,
                    })
                    .collect()
            })
            .collect();
        let mut graph = Graph { rings, cols };
        graph.connect(l.link_max_length, params.anchor_length_max < 0.05 || l.pattern == MonotonicLine);
        let mut out = if matches!(l.pattern, Monotonic | MonotonicLine) {
            graph.monotonic(s)
        } else {
            graph.trace(consistent, s.scaled_epsilon())
        };
        for p in &mut out {
            p.rotate(a, zero);
            p.remove_duplicate_points();
            if let Some(axis) = l.symmetry_axis {
                for q in &mut p.points {
                    q.x = 2 * axis - q.x
                }
            }
        }
        out
    }
}
