/*
 * SGI FREE SOFTWARE LICENSE B (Version 2.0, Sept. 18, 2008)
 * Copyright (C) 1991-2000 Silicon Graphics, Inc. All Rights Reserved.
 *
 * Permission is hereby granted, free of charge, to any person obtaining a
 * copy of this software and associated documentation files (the "Software"),
 * to deal in the Software without restriction, including without limitation
 * the rights to use, copy, modify, merge, publish, distribute, sublicense,
 * and/or sell copies of the Software, and to permit persons to whom the
 * Software is furnished to do so, subject to the following conditions:
 *
 * The above copyright notice including the dates of first publication and
 * either this permission notice or a reference to
 * http://oss.sgi.com/projects/FreeB/
 * shall be included in all copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
 * OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
 * SILICON GRAPHICS, INC. BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
 * WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF
 * OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 *
 * Except as contained in this notice, the name of Silicon Graphics, Inc.
 * shall not be used in advertising or otherwise to promote the sale, use or
 * other dealings in this Software without prior written authorization from
 * Silicon Graphics, Inc.
 */
/*
** Author: Eric Veach, July 1994.
**
*/
// GLU mesh.c, sweep.c, tessmono.c and render.c for planar contours.
// Twin halfedges occupy consecutive slots. Faces retain GLU insertion order.
use super::*;
type Edge = usize;
#[derive(Clone, Copy)]
struct Half {
    org: usize,
    on: Edge,
    next: Edge,
    face: usize,
}
#[derive(Clone, Copy)]
struct Face {
    edge: Edge,
    inside: bool,
}
#[derive(Default)]
struct Mesh {
    pts: Vec<Vec3d>,
    data: Vec<Vec3d>,
    edges: Vec<Half>,
    faces: Vec<Face>,
    order: Vec<usize>,
}

fn sign(u: Vec3d, v: Vec3d, w: Vec3d) -> f64 {
    let l = v[0] - u[0];
    let r = w[0] - v[0];
    if l + r > 0. { (v[1] - w[1]) * l + (v[1] - u[1]) * r } else { 0. }
}

impl Mesh {
    fn next(&self, e: Edge) -> Edge {
        self.edges[e].next
    }
    fn on(&self, e: Edge) -> Edge {
        self.edges[e].on
    }
    fn prev(&self, e: Edge) -> Edge {
        self.on(e) ^ 1
    }
    fn op(&self, e: Edge) -> Edge {
        self.next(e ^ 1)
    }
    fn dn(&self, e: Edge) -> Edge {
        self.on(e ^ 1) ^ 1
    }
    fn org(&self, e: Edge) -> Vec3d {
        self.pts[self.edges[e].org]
    }
    fn dst(&self, e: Edge) -> Vec3d {
        self.org(e ^ 1)
    }
    fn left(&self, e: Edge) -> usize {
        self.edges[e].face
    }
    fn ring(&mut self, pts: Vec<Vec3d>) {
        let n = pts.len();
        let base = self.edges.len();
        let f = self.faces.len();
        for i in 0..n {
            let e = base + 2 * i;
            let next = base + 2 * ((i + 1) % n);
            let prev = base + 2 * ((i + n - 1) % n);
            self.edges.push(Half { org: self.pts.len() + i, on: prev ^ 1, next, face: f });
            self.edges.push(Half { org: self.pts.len() + (i + 1) % n, on: next, next: prev ^ 1, face: f + 1 });
            debug_assert_eq!(self.edges.len(), e + 2);
        }
        self.pts.extend(pts);
        self.faces.push(Face { edge: base, inside: false });
        self.faces.push(Face { edge: base ^ 1, inside: false });
        self.order.extend([f + 1, f]);
    }
    fn splice(&mut self, a: Edge, b: Edge) {
        let (x, y) = (self.on(a), self.on(b));
        self.edges[x ^ 1].next = b;
        self.edges[y ^ 1].next = a;
        self.edges[a].on = y;
        self.edges[b].on = x;
    }
    fn splice_loops(&mut self, a: Edge, b: Edge) {
        if a == b {
            return;
        }
        let f = self.left(a);
        let split = f == self.left(b);
        if !split {
            self.join(b, f);
        }
        self.splice(b, a);
        if split {
            self.split(b, f);
            self.faces[f].edge = a;
        }
    }
    fn relabel(&mut self, start: Edge, f: usize) {
        let mut e = start;
        loop {
            self.edges[e].face = f;
            e = self.next(e);
            if e == start {
                break;
            }
        }
    }
    fn split(&mut self, e: Edge, f: usize) {
        let new = self.faces.len();
        self.faces.push(Face { edge: e, inside: self.faces[f].inside });
        let i = self.order.iter().position(|&x| x == f).unwrap();
        self.order.insert(i, new);
        self.relabel(e, new);
    }
    fn join(&mut self, e: Edge, f: usize) {
        let old = self.left(e);
        self.order.retain(|&i| i != old);
        self.relabel(e, f);
    }
    fn connect(&mut self, a: Edge, b: Edge) -> Edge {
        let f = self.left(a);
        let split = f == self.left(b);
        if !split {
            self.join(b, f);
        }
        let e = self.edges.len();
        self.edges.push(Half { org: self.edges[a ^ 1].org, on: e, next: e ^ 1, face: f });
        self.edges.push(Half { org: self.edges[b].org, on: e ^ 1, next: e, face: f });
        self.splice(e, self.next(a));
        self.splice(e ^ 1, b);
        self.faces[f].edge = e ^ 1;
        if split {
            self.split(e, f);
        }
        e
    }
    fn delete(&mut self, e: Edge) {
        let f = self.left(e ^ 1);
        let split = f == self.left(e);
        if !split {
            self.join(e, f);
        }
        self.faces[f].edge = self.op(e);
        self.splice(e, self.op(e));
        if split {
            self.split(e, f);
        }
        let f = self.left(e);
        self.faces[f].edge = self.op(e ^ 1);
        self.splice(e ^ 1, self.op(e ^ 1));
    }

    fn monotone(&mut self, face: usize) {
        let mut up = self.faces[face].edge;
        while self.dst(up) <= self.org(up) {
            up = self.prev(up);
        }
        while self.org(up) <= self.dst(up) {
            up = self.next(up);
        }
        let mut lo = self.prev(up);
        while self.next(up) != lo {
            if self.dst(up) <= self.org(lo) {
                while self.next(lo) != up
                    && (self.dst(self.next(lo)) <= self.dst(lo)
                        || sign(self.org(lo), self.dst(lo), self.dst(self.next(lo))) <= 0.)
                {
                    lo = self.connect(self.next(lo), lo) ^ 1;
                }
                lo = self.prev(lo);
            } else {
                while self.next(lo) != up
                    && (self.org(self.prev(up)) <= self.org(up)
                        || sign(self.dst(up), self.org(up), self.org(self.prev(up))) >= 0.)
                {
                    up = self.connect(up, self.prev(up)) ^ 1;
                }
                up = self.next(up);
            }
        }
        while self.next(self.next(lo)) != up {
            lo = self.connect(self.next(lo), lo) ^ 1;
        }
    }
    fn render(&self, flip: bool, out: &mut Vec<Vec3d>) {
        let mut used: Vec<_> = self.faces.iter().map(|f| !f.inside).collect();
        let mut singles = vec![];
        for &f in &self.order {
            if used[f] {
                continue;
            }
            let start = self.faces[f].edge;
            let mut best = (1, start, false);
            for strip in [false, true] {
                for base in [start, self.next(start), self.prev(start)] {
                    let mut trail = vec![];
                    let mut e = base;
                    while !used[self.left(e)] {
                        used[self.left(e)] = true;
                        trail.push(self.left(e));
                        e = if strip && trail.len() % 2 == 1 { self.next(e) ^ 1 } else { self.on(e) };
                    }
                    let tail = trail.len();
                    let end = e;
                    e = base;
                    while !used[self.left(e ^ 1)] {
                        used[self.left(e ^ 1)] = true;
                        trail.push(self.left(e ^ 1));
                        e = if strip && (trail.len() - tail) % 2 == 0 { self.dn(e) } else { self.op(e) };
                    }
                    let mut size = trail.len();
                    if strip {
                        if tail % 2 == 0 {
                            e = end ^ 1;
                        } else if (size - tail) % 2 == 1 {
                            size -= 1;
                            e = self.on(e);
                        }
                    }
                    if size > best.0 {
                        best = (size, e, strip);
                    }
                    for id in trail {
                        used[id] = false;
                    }
                }
            }
            let (size, mut e, strip) = best;
            if size == 1 {
                singles.push(start);
                used[f] = true;
                continue;
            }
            let mut a = self.org(e);
            let mut b = self.dst(e);
            for i in 0..size {
                used[self.left(e)] = true;
                let c = if strip && i % 2 == 0 {
                    e = self.next(e) ^ 1;
                    self.org(e)
                } else {
                    e = self.on(e);
                    self.dst(e)
                };
                out.extend(if flip ^ (strip && i % 2 == 1) { [a, c, b] } else { [a, b, c] });
                if strip {
                    a = b;
                }
                b = c;
            }
        }
        for e in singles.into_iter().rev() {
            let [a, b, c] = [self.org(e), self.dst(e), self.dst(self.next(e))];
            out.extend(if flip { [a, c, b] } else { [a, b, c] });
        }
    }
}

#[derive(Clone, Copy)]
struct Region {
    edge: Edge,
    temporary: bool,
    inside: bool,
}

fn eval(u: Vec3d, v: Vec3d, w: Vec3d) -> f64 {
    let l = v[0] - u[0];
    let r = w[0] - v[0];
    if l + r <= 0. {
        0.
    } else if l < r {
        (v[1] - u[1]) + (u[1] - w[1]) * (l / (l + r))
    } else {
        (v[1] - w[1]) + (w[1] - u[1]) * (r / (l + r))
    }
}
fn intersection_axis(mut a: Vec3d, mut b: Vec3d, mut c: Vec3d, mut d: Vec3d) -> f64 {
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    if c > d {
        std::mem::swap(&mut c, &mut d);
    }
    if a > c {
        std::mem::swap(&mut a, &mut c);
        std::mem::swap(&mut b, &mut d);
    }
    let (mut u, mut v, y) =
        if b <= d { (eval(a, c, b), eval(c, b, d), b[0]) } else { (sign(a, c, b), -sign(a, d, b), d[0]) };
    let x = c[0];
    if u + v < 0. {
        u = -u;
        v = -v;
    }
    u = u.max(0.);
    v = v.max(0.);
    if u <= v { if v == 0. { (x + y) / 2. } else { x + (y - x) * (u / (u + v)) } } else { y + (x - y) * (v / (u + v)) }
}
impl Mesh {
    fn split_at(&mut self, e: Edge, id: usize) -> Edge {
        let new = self.edges.len();
        let back = self.op(e);
        let old = self.edges[e];
        let right = self.left(e ^ 1);
        self.edges.push(Half { org: id, on: e, next: self.next(e ^ 1), face: right });
        self.edges.push(Half { org: old.org, on: old.on, next: e, face: old.face });
        self.edges[back].on = new ^ 1;
        self.edges[old.on ^ 1].next = new ^ 1;
        self.edges[e].org = id;
        self.edges[e].on = new;
        self.edges[e ^ 1].next = new;
        new
    }
    fn intersection(&mut self, lo: Edge, hi: Edge, event: Vec3d) -> Option<[Edge; 2]> {
        let (a, b, c, d) = (self.dst(lo), self.org(lo), self.dst(hi), self.org(hi));
        if a == c || b == d || a >= d || c >= b {
            return None;
        }
        if if b < d { sign(c, b, d) <= 0. } else { sign(a, d, b) >= 0. } {
            return None;
        }
        if if a < c { sign(a, c, b) <= 0. } else { sign(c, a, d) >= 0. } {
            return None;
        }
        let xy = |[x, y, z]: Vec3d| [y, x, z];
        let p = [intersection_axis(a, b, c, d), intersection_axis(xy(a), xy(b), xy(c), xy(d)), event[2]];
        if p <= event || p >= b || p >= d {
            return None;
        }
        // GLU passes the weighted original coordinates to its combine callback.
        // The sweep uses the unrounded intersection for all geometric decisions.
        let weighted = |e: Edge| {
            let dist = |q: Vec3d| (p[0] - q[0]).abs() + (p[1] - q[1]).abs();
            let (r, s) = (dist(self.org(e)), dist(self.dst(e)));
            let x = (0.5 * s / (r + s)) as f32 as f64;
            let y = (0.5 * r / (r + s)) as f32 as f64;
            let a = self.data[self.edges[e].org];
            let b = self.data[self.edges[e ^ 1].org];
            [a[0] * x + b[0] * y, a[1] * x + b[1] * y]
        };
        let u = weighted(hi);
        let v = weighted(lo);
        let id = self.pts.len();
        self.pts.push(p);
        self.data.push([u[0] + v[0], u[1] + v[1], event[2]]);
        let up = self.split_at(hi, id);
        let down = self.split_at(lo, id);
        self.splice_loops(self.op(lo), hi);
        Some([up, down])
    }
}
impl Mesh {
    fn sweep(&mut self) -> Result<(), SweepRequired> {
        let mut events: Vec<_> = (0..self.pts.len()).collect();
        events.sort_unstable_by(|&a, &b| self.pts[a].partial_cmp(&self.pts[b]).unwrap());
        let mut skip = vec![false; events.len()];
        for w in events.windows(2) {
            if self.pts[w[0]] == self.pts[w[1]] && w[0].abs_diff(w[1]) != 2 {
                return Err(SweepRequired);
            }
        }
        let mut reverse: Vec<_> = (0..self.pts.len()).map(|v| self.on(2 * v)).collect();
        let mut active: Vec<Region> = vec![];
        events.reverse();
        let mut extra = vec![];
        while let Some(v) = events.pop() {
            if skip.get(v) == Some(&true) {
                continue;
            }
            let point = self.pts[v];
            let mut outgoing = vec![];
            let orig = v * 2;
            for e in if v < reverse.len() { [orig, reverse[v]] } else { extra[v - reverse.len()] } {
                if point < self.dst(e) {
                    outgoing.push(e);
                }
            }
            if outgoing.len() == 2 && self.dst(outgoing[0]) == self.dst(outgoing[1]) {
                let (a, b) = (self.edges[reverse[v] ^ 1].org, self.edges[orig ^ 1].org);
                if b != a + 2 {
                    return Err(SweepRequired);
                }
                self.splice_loops(self.op(orig ^ 1), reverse[v] ^ 1);
                self.delete(reverse[v]);
                let e = orig ^ 1;
                let f = self.left(e);
                if f != self.left(e ^ 1) {
                    return Err(SweepRequired);
                }
                self.faces[f].edge = self.op(e);
                self.splice(e, self.op(e));
                skip[a] = true;
                reverse[b] = reverse[a];
                self.edges[reverse[a]].org = b;
                continue;
            }
            let mut at = active
                .iter()
                .position(|r| self.edges[r.edge].org == v)
                .unwrap_or_else(|| active.partition_point(|r| sign(self.dst(r.edge), point, self.org(r.edge)) > 0.));
            let mut end = at;
            while end < active.len() && self.edges[active[end].edge].org == v {
                end += 1;
            }
            if at == end
                && at < active.len()
                && active[at].temporary
                && sign(self.dst(active[at].edge), point, self.org(active[at].edge)) == 0.
            {
                let edge = active[at].edge;
                let rest = self.split_at(edge, v);
                self.delete(rest);
                active[at].temporary = false;
                self.splice_loops(if reverse[v] > orig { reverse[v] } else { orig }, edge);
                end += 1;
            } else if at == end {
                if at > 0 && at < active.len() {
                    let (low, high) = (active[at - 1], active[at]);
                    let above = self.dst(low.edge) <= self.dst(high.edge);
                    let index = if above { at } else { at - 1 };
                    if high.inside || active[index].temporary {
                        let event = if reverse[v] > orig { reverse[v] } else { orig };
                        let e = if above {
                            self.connect(event ^ 1, self.next(high.edge))
                        } else {
                            self.connect(self.dn(low.edge), event) ^ 1
                        };
                        if active[index].temporary {
                            self.delete(active[index].edge);
                            active[index].edge = e;
                            at = index;
                        } else {
                            active.insert(at, Region { edge: e, inside: true, temporary: false });
                        }
                        end = at + 1;
                    }
                }
            } else {
                if end < active.len() && active[end].temporary {
                    let old = active[end].edge;
                    let e = self.connect(active[end - 1].edge ^ 1, self.next(old));
                    self.delete(old);
                    active[end].edge = e;
                    end += 1;
                }
                if at > 0 && active[at - 1].temporary {
                    let old = active[at - 1].edge;
                    let e = self.connect(self.prev(active[at].edge), old ^ 1);
                    self.delete(old);
                    at -= 1;
                    active[at].edge = e;
                }
            }
            let mut inside = active.get(at).is_some_and(|r| r.inside);
            let bottom = active.get(at).map(|r| r.edge);
            let top = active[at..end].last().map(|r| r.edge);
            for r in active.drain(at..end).rev() {
                let f = self.left(r.edge);
                self.faces[f] = Face { edge: r.edge, inside: r.inside };
            }
            if outgoing.is_empty() {
                if at > 0 && at < active.len() && active[at].inside {
                    let lo = active[at - 1].edge;
                    let hi = active[at].edge;
                    let dst = if self.org(lo) <= self.org(hi) { self.op(lo) } else { hi };
                    let e = self.connect(self.prev(bottom.ok_or(SweepRequired)?), dst);
                    active.insert(at, Region { edge: e ^ 1, temporary: true, inside: true });
                }
            } else {
                if outgoing.len() == 2 {
                    let (a, b) = (self.dst(outgoing[0]), self.dst(outgoing[1]));
                    if if a <= b { sign(point, a, b) > 0. } else { sign(point, b, a) < 0. } {
                        outgoing.swap(0, 1);
                    }
                }
                if let Some(mut prev) = top {
                    for &e in outgoing.iter().rev() {
                        if self.on(e) != prev {
                            self.splice_loops(self.op(e), e);
                            self.splice_loops(self.op(prev), e);
                        }
                        prev = e;
                    }
                }
                for e in outgoing {
                    active.insert(at, Region { edge: e ^ 1, temporary: false, inside });
                    inside = !inside;
                    at += 1;
                }
            }
            for pair in active.windows(2) {
                if pair[0].temporary || pair[1].temporary {
                    continue;
                }
                let id = self.pts.len();
                if let Some(edges) = self.intersection(pair[0].edge, pair[1].edge, point) {
                    extra.push(edges);
                    let next = events.partition_point(|&idx| self.pts[idx] > self.pts[id]);
                    events.insert(next, id);
                }
            }
        }
        Ok(())
    }
}
pub(super) fn triangulate(
    poly: &ExPolygon,
    z: f64,
    flip: bool,
    scale: Scale,
    out: &mut Vec<Vec3d>,
) -> Result<(), SweepRequired> {
    let mut mesh = Mesh::default();
    for ring in std::iter::once(&poly.contour).chain(&poly.holes) {
        if ring.points.len() >= 3 {
            let mut pts = vec![];
            for p in &ring.points {
                let point = [scale.unscaled(p.x), scale.unscaled(p.y), z];
                if pts.last() == Some(&point) {
                    continue;
                }
                if pts.len() >= 2 && pts[pts.len() - 2] == point && pts[pts.len() - 1] > point {
                    pts.pop();
                } else {
                    pts.push(point);
                }
            }
            if pts.last() == pts.first() {
                pts.pop();
            }
            if pts.len() >= 3 {
                mesh.ring(pts);
            }
        }
    }
    mesh.data.clone_from(&mesh.pts);
    mesh.sweep()?;
    for id in mesh.order.clone() {
        if mesh.faces[id].inside {
            mesh.monotone(id);
        }
    }
    mesh.pts = std::mem::take(&mut mesh.data);
    mesh.render(flip, out);
    Ok(())
}
