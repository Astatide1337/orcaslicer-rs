//! mcut/internal/cdt/triangulate.h and frontend.cpp::triangulate_face.
//! Insert points in input order, restore Delaunay edges, then cut out the
//! strip under each missing constraint and retriangulate both sides.
use super::{Face, Point, Result, cross, dot, edges, key, sub};
use robust::{Coord, incircle, orient2d};
use std::collections::{HashMap, HashSet};

type P = Coord<f64>;
const INVALID: &str = "invalid mcut constrained triangulation";
pub(super) fn projection(ring: &[usize], points: &[Point]) -> impl Fn(Point) -> P + use<> {
    let origin = points[ring[0]];
    let mut n = [0.; 3];
    for e in ring[1..].windows(2) {
        let v = cross(sub(points[e[0]], origin), sub(points[e[1]], origin));
        n = std::array::from_fn(|i| n[i] + v[i]);
    }
    let axis = (1..3).fold(0, |i, j| if n[j].abs() > n[i].abs() { j } else { i });
    let a = n.map(|v| v / dot(n, n).sqrt());
    let mut b = [0.; 3];
    b[axis] = n[axis].signum();
    let s: Point = std::array::from_fn(|i| a[i] + b[i]);
    let row = |i: usize| -> Point {
        std::array::from_fn(|j| {
            let id = if i != j {
                0.
            } else if i == 1 {
                -1.
            } else {
                1.
            };
            if a == b { id } else { s[i] * s[j] / dot(a, b) * 2. - id }
        })
    };
    let x = row(usize::from(axis == 0));
    let y = row(if axis == 2 { 1 } else { 2 });
    move |p| P { x: dot(x, p), y: dot(y, p) }
}

struct Cdt {
    p: Vec<P>,
    tris: Vec<Face>,
}
impl Cdt {
    fn turn(&self, a: usize, b: usize, c: usize) -> f64 {
        orient2d(self.p[a], self.p[b], self.p[c])
    }
    fn flip(&self, v: usize, a: usize, b: usize, c: usize) -> bool {
        let same = |x, y, m, n| self.turn(x, y, m).total_cmp(&0.) == self.turn(x, y, n).total_cmp(&0.);
        if b < 3 {
            if a < 3 {
                return same(v, c, a, b);
            }
            if c < 3 {
                return same(a, v, c, b);
            }
            return false;
        }
        if a < 3 {
            return same(b, c, a, v);
        }
        if c < 3 {
            return same(a, b, c, v);
        }
        incircle(self.p[a], self.p[b], self.p[c], self.p[v]) > 0.
    }
    fn insert(&mut self, v: usize) -> Result<()> {
        let mut stack = vec![];
        let mut added = vec![];
        for (i, t) in self.tris.iter().enumerate() {
            if edges(t).all(|(a, b)| self.turn(a, b, v) >= 0.) {
                stack.push(i);
                added.extend(edges(t).filter(|&(a, b)| self.turn(a, b, v) > 0.).map(|(a, b)| [a, b, v]));
            }
        }
        if stack.is_empty() || stack.len() > 2 || added.len() != stack.len() + 2 {
            return Err(INVALID);
        }
        let n = self.tris.len();
        if let &[i, j] = stack.as_slice() {
            // insert_point_on_edge retains the opposite vertex in slot zero.
            let opposite = |i: usize, j: usize| -> Result<_> {
                let f = self.tris[i];
                let k = f.iter().position(|x| !self.tris[j].contains(x)).ok_or(INVALID)?;
                Ok((f[k], f[(k + 1) % 3]))
            };
            let (a, b) = opposite(i, j)?;
            let (c, d) = opposite(j, i)?;
            self.tris[i] = [a, b, v];
            self.tris[j] = [c, d, v];
            self.tris.extend([[a, v, d], [c, v, b]]);
            stack = vec![i, n + 1, j, n];
        } else {
            self.tris[stack[0]] = added[0];
            stack.extend([n, n + 1]);
            self.tris.extend_from_slice(&added[1..]);
        }
        let mut budget = self.tris.len() * 4;
        while let Some(i) = stack.pop() {
            let t = self.tris[i];
            let k = t.iter().position(|&x| x == v).ok_or(INVALID)?;
            let (a, c) = (t[(k + 1) % 3], t[(k + 2) % 3]);
            let Some((j, other)) =
                self.tris.iter().enumerate().find(|(j, f)| *j != i && f.contains(&a) && f.contains(&c))
            else {
                continue;
            };
            let b = *other.iter().find(|&&x| x != a && x != c).ok_or(INVALID)?;
            if self.flip(v, a, b, c) {
                budget = budget.checked_sub(1).ok_or(INVALID)?;
                self.tris[i] = [c, v, b];
                self.tris[j] = [a, b, v];
                stack.extend([i, j]);
            }
        }
        Ok(())
    }
    fn pseudo(&mut self, a: usize, b: usize, chain: &[usize]) -> Result<()> {
        let mut stack = vec![(a, b, chain)];
        while let Some((a, b, s)) = stack.pop() {
            if s.is_empty() {
                continue;
            }
            let mut k = 0;
            for i in 1..s.len() {
                if incircle(self.p[a], self.p[b], self.p[s[k]], self.p[s[i]]) > 0. {
                    k = i
                }
            }
            let c = s[k];
            if self.turn(a, b, c) <= 0. {
                return Err(INVALID);
            }
            self.tris.push([a, b, c]);
            stack.extend([(a, c, &s[..k]), (c, b, &s[k + 1..])]);
        }
        Ok(())
    }
    fn constraint(&mut self, a: usize, b: usize) -> Result<()> {
        if self.tris.iter().any(|f| f.contains(&a) && f.contains(&b)) {
            return Ok(());
        }
        let mut strip = HashSet::new();
        let mut border = HashSet::new();
        for (i, t) in self.tris.iter().enumerate() {
            if edges(t).any(|(x, y)| {
                self.turn(a, b, x) * self.turn(a, b, y) < 0. && self.turn(x, y, a) * self.turn(x, y, b) < 0.
            }) {
                strip.insert(i);
                for (x, y) in edges(t) {
                    if !border.remove(&(y, x)) {
                        border.insert((x, y));
                    }
                }
            }
        }
        let mut next: HashMap<_, _> = border.into_iter().collect();
        let mut i = 0;
        self.tris.retain(|_| {
            i += 1;
            !strip.contains(&(i - 1))
        });
        for (x, y) in [(a, b), (b, a)] {
            let mut chain = vec![];
            let mut v = y;
            loop {
                v = next.remove(&v).ok_or(INVALID)?;
                if v == x {
                    break;
                }
                chain.push(v);
            }
            chain.reverse();
            self.pseudo(x, y, &chain)?;
        }
        Ok(())
    }
}

pub(super) fn triangulate(ring: &[usize], points: &[Point]) -> Result<Vec<Face>> {
    let project = projection(ring, points);
    let mut xy: Vec<_> = ring.iter().map(|&v| project(points[v])).collect();
    let mut ids = ring.to_vec();
    let area = xy.windows(3).map(|v| orient2d(v[0], v[1], v[2])).sum::<f64>();
    if area < 0. {
        xy.reverse();
        ids.reverse()
    }
    let clockwise = xy[1..].windows(2).map(|e| orient2d(xy[0], e[0], e[1])).sum::<f64>() < 0.;
    let bounds =
        |f: fn(&P) -> f64| xy.iter().map(f).fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(x), h.max(x)));
    let (l, r) = bounds(|p| p.x);
    let (d, u) = bounds(|p| p.y);
    let (x, y) = ((l + r) / 2., (d + u) / 2.);
    let radius = ((r - l) * (r - l) + (u - d) * (u - d)).sqrt() / 2. * 1.1;
    let shift = radius * 3f64.sqrt();
    let mut p = vec![P { x: x - shift, y: y - radius }, P { x: x + shift, y: y - radius }, P { x, y: y + 2. * radius }];
    p.extend(xy);
    let mut c = Cdt { p, tris: vec![[0, 1, 2]] };
    let n = ring.len();
    for i in 3..n + 3 {
        c.insert(i)?
    }
    let mut fixed = HashSet::new();
    for i in 0..n {
        let (a, b) = key((3 + i, 3 + (i + 1) % n));
        c.constraint(a, b)?;
        fixed.insert((a, b));
    }
    let mut map = HashMap::new();
    for (i, t) in c.tris.iter().enumerate() {
        for e in edges(t) {
            map.insert(e, i);
        }
    }
    // Follow the first CC halfedge (last vertex to first vertex), then
    // traverse unconstrained neighbours opposite each CDT vertex.
    let mut stack = vec![*map.get(&if clockwise { (3, n + 2) } else { (n + 2, 3) }).ok_or(INVALID)?];
    let mut seen = HashSet::new();
    let mut result = vec![];
    while let Some(i) = stack.pop() {
        if !seen.insert(i) {
            continue;
        }
        let t = c.tris[i];
        if t.iter().any(|&x| x < 3) {
            return Err(INVALID);
        }
        let mut f = t.map(|x| ids[x - 3]);
        if (area < 0.) != clockwise {
            f.reverse()
        }
        result.push(f);
        for j in 0..3 {
            let e = (t[(j + 2) % 3], t[(j + 1) % 3]);
            if !fixed.contains(&key(e)) {
                stack.push(*map.get(&e).ok_or(INVALID)?)
            }
        }
    }
    if result.len() != n - 2 {
        return Err(INVALID);
    }
    Ok(result)
}
