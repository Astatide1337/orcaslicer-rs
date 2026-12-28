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
//! sweep.c, priorityq.c and dict.c of the GLU tessellator: cuts the plane into monotone faces.
//!
//! The regions between the edges at the sweep line form a list from bottom to top.
//! Each region knows the edge above it, which is directed from right to left.
use super::geometry::{edge_eval, edge_intersect, edge_sign, vert_eq, vert_leq};
use super::mesh::{Edge, Mesh, NONE};

#[derive(Clone, Copy)]
struct Region {
    edge: Edge,
    winding: i32,
    inside: bool,
    /// The edge or the one below it changed, so their order has to be checked.
    dirty: bool,
    /// The edge is temporary. It only marks where a vertex without edges to the right is.
    fix_upper_edge: bool,
    above: usize,
    below: usize,
}
const REGION: Region =
    Region { edge: NONE, winding: 0, inside: false, dirty: false, fix_upper_edge: false, above: 0, below: 0 };

/// The vertices in front of the sweep line: a sorted array for the input and a heap for intersections.
#[derive(Default)]
struct Queue {
    keys: Vec<Option<usize>>,
    order: Vec<usize>,
    heap: Heap,
}
#[derive(Default)]
struct Heap {
    size: usize,
    /// Handles in heap order, from index 1.
    nodes: Vec<usize>,
    /// The vertex and the place in the heap of each handle, or the next free handle.
    handles: Vec<(Option<usize>, usize)>,
    free: usize,
}
impl Heap {
    fn leq(&self, mesh: &Mesh, a: usize, b: usize) -> bool {
        let key = |h: usize| self.handles[h].0.unwrap();
        vert_leq(mesh, key(a), key(b))
    }
    fn float_down(&mut self, mesh: &Mesh, mut at: usize) {
        let handle = self.nodes[at];
        loop {
            let mut child = at << 1;
            if child < self.size && self.leq(mesh, self.nodes[child + 1], self.nodes[child]) {
                child += 1;
            }
            if child > self.size || self.leq(mesh, handle, self.nodes[child]) {
                self.nodes[at] = handle;
                self.handles[handle].1 = at;
                return;
            }
            self.nodes[at] = self.nodes[child];
            self.handles[self.nodes[at]].1 = at;
            at = child;
        }
    }
    fn float_up(&mut self, mesh: &Mesh, mut at: usize) {
        let handle = self.nodes[at];
        loop {
            let parent = at >> 1;
            if parent == 0 || self.leq(mesh, self.nodes[parent], handle) {
                self.nodes[at] = handle;
                self.handles[handle].1 = at;
                return;
            }
            self.nodes[at] = self.nodes[parent];
            self.handles[self.nodes[at]].1 = at;
            at = parent;
        }
    }
    fn minimum(&self) -> Option<usize> {
        if self.size == 0 { None } else { self.handles[self.nodes[1]].0 }
    }
    fn insert(&mut self, mesh: &Mesh, v: usize) -> usize {
        self.size += 1;
        if self.nodes.len() <= self.size {
            self.nodes.resize(self.size + 1, 0);
            self.handles.resize(self.size + 1, (None, 0));
        }
        let handle = if self.free == 0 { self.size } else { self.free };
        if self.free != 0 {
            self.free = self.handles[handle].1;
        }
        self.nodes[self.size] = handle;
        self.handles[handle] = (Some(v), self.size);
        self.float_up(mesh, self.size);
        handle
    }
    fn release(&mut self, handle: usize) {
        self.handles[handle] = (None, self.free);
        self.free = handle;
    }
    fn extract(&mut self, mesh: &Mesh) -> Option<usize> {
        let min = self.minimum()?;
        let handle = self.nodes[1];
        self.nodes[1] = self.nodes[self.size];
        self.handles[self.nodes[1]].1 = 1;
        self.release(handle);
        self.size -= 1;
        if self.size > 0 {
            self.float_down(mesh, 1);
        }
        Some(min)
    }
    fn delete(&mut self, mesh: &Mesh, handle: usize) {
        let at = self.handles[handle].1;
        self.nodes[at] = self.nodes[self.size];
        self.handles[self.nodes[at]].1 = at;
        self.size -= 1;
        if at <= self.size {
            if at <= 1 || self.leq(mesh, self.nodes[at >> 1], self.nodes[at]) {
                self.float_down(mesh, at);
            } else {
                self.float_up(mesh, at);
            }
        }
        self.release(handle);
    }
}
impl Queue {
    fn new(mesh: &mut Mesh) -> Self {
        let vertices = mesh.vertex_order();
        for (i, &v) in vertices.iter().enumerate() {
            mesh.vertices[v].handle = -(i as isize + 1);
        }
        let mut order: Vec<usize> = (0..vertices.len()).collect();
        // Equal vertices keep the order that this very quicksort gives them.
        let leq = |a: usize, b: usize| vert_leq(mesh, vertices[a], vertices[b]);
        let mut seed: u64 = 2_016_473_283;
        let mut stack = vec![(0isize, vertices.len() as isize - 1)];
        while let Some((mut p, mut r)) = stack.pop() {
            while r > p + 10 {
                seed = seed.wrapping_mul(1_539_415_821).wrapping_add(1);
                let pivot_at = p + (seed % (r - p + 1) as u64) as isize;
                order.swap(pivot_at as usize, p as usize);
                let pivot = order[p as usize];
                let (mut i, mut j) = (p - 1, r + 1);
                loop {
                    loop {
                        i += 1;
                        if leq(order[i as usize], pivot) {
                            break;
                        }
                    }
                    loop {
                        j -= 1;
                        if leq(pivot, order[j as usize]) {
                            break;
                        }
                    }
                    // The reference swaps once more after the last pass and takes it back.
                    if i >= j {
                        break;
                    }
                    order.swap(i as usize, j as usize);
                }
                if i - p < r - j {
                    stack.push((j + 1, r));
                    r = i - 1;
                } else {
                    stack.push((p, i - 1));
                    p = j + 1;
                }
            }
            for i in p + 1..=r {
                let v = order[i as usize];
                let mut j = i;
                while j > p && !leq(v, order[j as usize - 1]) {
                    order[j as usize] = order[j as usize - 1];
                    j -= 1;
                }
                order[j as usize] = v;
            }
        }
        Self { keys: vertices.into_iter().map(Some).collect(), order, heap: Heap::default() }
    }
    /// The next vertex, and whether it is from the heap.
    fn peek(&self, mesh: &Mesh) -> Option<(usize, bool)> {
        let sorted = self.order.last().map(|&i| self.keys[i].unwrap());
        match (sorted, self.heap.minimum()) {
            (Some(a), Some(b)) => Some(if vert_leq(mesh, b, a) { (b, true) } else { (a, false) }),
            (Some(a), None) => Some((a, false)),
            (None, b) => Some((b?, true)),
        }
    }
    fn drop_deleted(&mut self) {
        while self.order.last().is_some_and(|&i| self.keys[i].is_none()) {
            self.order.pop();
        }
    }
    fn extract(&mut self, mesh: &Mesh) -> Option<usize> {
        let (v, heap) = self.peek(mesh)?;
        if heap {
            return self.heap.extract(mesh);
        }
        self.order.pop();
        self.drop_deleted();
        Some(v)
    }
    fn delete(&mut self, mesh: &Mesh, handle: isize) {
        if handle >= 0 {
            return self.heap.delete(mesh, handle as usize);
        }
        self.keys[(-(handle + 1)) as usize] = None;
        self.drop_deleted();
    }
}

struct Sweep<'a> {
    mesh: &'a mut Mesh,
    queue: Queue,
    /// Index 0 is the head of the list of regions, without an edge.
    regions: Vec<Region>,
    event: usize,
}

/// Marks the faces inside the polygon by the odd-even rule and makes all of them monotone.
pub(super) fn compute_interior(mesh: &mut Mesh) {
    remove_degenerate_edges(mesh);
    let queue = Queue::new(mesh);
    let mut sweep = Sweep { mesh, queue, regions: vec![REGION], event: NONE };
    sweep.run();
    remove_degenerate_faces(mesh);
}

/// Combines two vertices at the same place. That of `a` stays.
fn merge_vertices(mesh: &mut Mesh, a: Edge, b: Edge) {
    let v = mesh.org(a);
    mesh.vertices[v].output = Some(mesh.vertices[v].coords);
    mesh.splice(a, b);
}
fn add_winding(mesh: &mut Mesh, to: Edge, from: Edge) {
    mesh.edges[to].winding += mesh.edges[from].winding;
    mesh.edges[to ^ 1].winding += mesh.edges[from ^ 1].winding;
}
/// Removes edges without length and contours with less than three vertices.
fn remove_degenerate_edges(mesh: &mut Mesh) {
    let mut e = mesh.next_edge(0);
    while e != 0 {
        let mut next = mesh.next_edge(e);
        let mut lnext = mesh.lnext(e);
        if vert_eq(mesh, mesh.org(e), mesh.dst(e)) && mesh.lnext(lnext) != e {
            merge_vertices(mesh, lnext, e);
            mesh.delete(e);
            e = lnext;
            lnext = mesh.lnext(e);
        }
        if mesh.lnext(lnext) == e {
            if lnext != e {
                if lnext == next || lnext == next ^ 1 {
                    next = mesh.next_edge(next);
                }
                mesh.delete(lnext);
            }
            if e == next || e == next ^ 1 {
                next = mesh.next_edge(next);
            }
            mesh.delete(e);
        }
        e = next;
    }
}
/// Removes faces with only two edges.
fn remove_degenerate_faces(mesh: &mut Mesh) {
    let mut f = mesh.next_face(0);
    while f != 0 {
        let next = mesh.next_face(f);
        let e = mesh.faces[f].edge;
        if mesh.lnext(mesh.lnext(e)) == e {
            add_winding(mesh, mesh.onext(e), e);
            mesh.delete(e);
        }
        f = next;
    }
}

const SENTINEL: f64 = 4. * super::MAX_COORD;

impl Sweep<'_> {
    fn run(&mut self) {
        self.add_sentinel(-SENTINEL);
        self.add_sentinel(SENTINEL);
        while let Some(v) = self.queue.extract(self.mesh) {
            while let Some((next, _)) = self.queue.peek(self.mesh)
                && vert_eq(self.mesh, next, v)
            {
                self.queue.extract(self.mesh);
                merge_vertices(self.mesh, self.mesh.vertices[v].edge, self.mesh.vertices[next].edge);
            }
            self.sweep_event(v);
        }
        let mut r = self.regions[0].above;
        while r != 0 {
            let next = self.above(r);
            self.delete_region(r);
            r = next;
        }
    }
    fn add_sentinel(&mut self, t: f64) {
        let e = self.mesh.make_edge();
        for (v, s) in [(self.mesh.org(e), SENTINEL), (self.mesh.dst(e), -SENTINEL)] {
            self.mesh.vertices[v].s = s;
            self.mesh.vertices[v].t = t;
        }
        self.event = self.mesh.dst(e);
        // Unlike other edges, a sentinel is not marked with its region.
        self.insert_region(0, Region { edge: e, ..REGION });
    }

    fn above(&self, r: usize) -> usize {
        self.regions[r].above
    }
    fn below(&self, r: usize) -> usize {
        self.regions[r].below
    }
    fn up(&self, r: usize) -> Edge {
        self.regions[r].edge
    }
    fn sign(&self, u: usize, v: usize, w: usize) -> f64 {
        edge_sign(self.mesh, u, v, w)
    }
    fn leq(&self, a: usize, b: usize) -> bool {
        vert_leq(self.mesh, a, b)
    }
    fn eq(&self, a: usize, b: usize) -> bool {
        vert_eq(self.mesh, a, b)
    }
    fn set_dirty(&mut self, regions: &[usize]) {
        regions.iter().for_each(|&r| self.regions[r].dirty = true);
    }
    /// Whether one edge is at or below another one at the sweep line. Both are directed to the left.
    fn edge_leq(&self, a: Edge, b: Edge) -> bool {
        let m = &*self.mesh;
        let event = self.event;
        let ((org1, dst1), (org2, dst2)) = ((m.org(a), m.dst(a)), (m.org(b), m.dst(b)));
        if dst1 == event {
            if dst2 == event {
                if self.leq(org1, org2) {
                    return self.sign(dst2, org1, org2) <= 0.;
                }
                return self.sign(dst1, org2, org1) >= 0.;
            }
            return self.sign(dst2, event, org2) <= 0.;
        }
        if dst2 == event {
            return self.sign(dst1, event, org1) >= 0.;
        }
        edge_eval(m, dst1, event, org1) >= edge_eval(m, dst2, event, org2)
    }
    /// Puts a region into the list, somewhere below another one.
    fn insert_region(&mut self, above: usize, region: Region) -> usize {
        let mut below = self.below(above);
        while below != 0 && !self.edge_leq(self.up(below), region.edge) {
            below = self.below(below);
        }
        let above = self.above(below);
        let r = self.regions.len();
        self.regions.push(Region { above, below, ..region });
        self.regions[above].below = r;
        self.regions[below].above = r;
        r
    }
    fn add_region_below(&mut self, above: usize, edge: Edge) -> usize {
        let r = self.insert_region(above, Region { edge, ..REGION });
        self.mesh.edges[edge].region = r;
        r
    }
    fn delete_region(&mut self, r: usize) {
        let Region { edge, above, below, .. } = self.regions[r];
        self.mesh.edges[edge].region = NONE;
        self.regions[above].below = below;
        self.regions[below].above = above;
    }
    /// Replaces a temporary edge.
    fn fix_upper_edge(&mut self, r: usize, edge: Edge) {
        self.mesh.delete(self.up(r));
        self.regions[r].fix_upper_edge = false;
        self.regions[r].edge = edge;
        self.mesh.edges[edge].region = r;
    }
    /// The region above the uppermost edge with the same origin.
    fn top_left_region(&mut self, mut r: usize) -> usize {
        let org = self.mesh.org(self.up(r));
        loop {
            r = self.above(r);
            if self.mesh.org(self.up(r)) != org {
                break;
            }
        }
        if self.regions[r].fix_upper_edge {
            let below = self.up(self.below(r)) ^ 1;
            let e = self.mesh.connect(below, self.mesh.lnext(self.up(r)));
            self.fix_upper_edge(r, e);
            r = self.above(r);
        }
        r
    }
    /// The region above the uppermost edge with the same destination.
    fn top_right_region(&self, mut r: usize) -> usize {
        let dst = self.mesh.dst(self.up(r));
        loop {
            r = self.above(r);
            if self.mesh.dst(self.up(r)) != dst {
                return r;
            }
        }
    }
    fn set_winding(&mut self, r: usize, winding: i32) {
        self.regions[r].winding = winding;
        self.regions[r].inside = winding & 1 != 0;
    }
    /// Deletes a region whose edges meet, and tells its face whether it is inside.
    fn finish_region(&mut self, r: usize) {
        let e = self.up(r);
        let f = self.mesh.left(e);
        self.mesh.faces[f].inside = self.regions[r].inside;
        self.mesh.faces[f].edge = e;
        self.delete_region(r);
    }
    /// Finishes the regions whose edges end at the same vertex, down to `last` or as far as possible.
    fn finish_left_regions(&mut self, first: usize, last: usize) -> Edge {
        let mut prev = first;
        let mut prev_edge = self.up(first);
        while prev != last {
            self.regions[prev].fix_upper_edge = false;
            let r = self.below(prev);
            let mut e = self.up(r);
            if self.mesh.org(e) != self.mesh.org(prev_edge) {
                if !self.regions[r].fix_upper_edge {
                    self.finish_region(prev);
                    break;
                }
                e = self.mesh.connect(self.mesh.lprev(prev_edge), e ^ 1);
                self.fix_upper_edge(r, e);
            }
            if self.mesh.onext(prev_edge) != e {
                self.mesh.splice(self.mesh.oprev(e), e);
                self.mesh.splice(prev_edge, e);
            }
            self.finish_region(prev);
            prev_edge = self.up(r);
            prev = r;
        }
        prev_edge
    }
    /// Adds the edges from `first` up to `last` around a vertex, all of which go right.
    fn add_right_edges(&mut self, up: usize, first: Edge, last: Edge, top_left: Option<Edge>, clean_up: bool) {
        let mut e = first;
        loop {
            self.add_region_below(up, e ^ 1);
            e = self.mesh.onext(e);
            if e == last {
                break;
            }
        }
        let mut prev_edge = top_left.unwrap_or_else(|| self.mesh.rprev(self.up(self.below(up))));
        let mut prev = up;
        let mut first_time = true;
        loop {
            let r = self.below(prev);
            let e = self.up(r) ^ 1;
            if self.mesh.org(e) != self.mesh.org(prev_edge) {
                break;
            }
            if self.mesh.onext(e) != prev_edge {
                self.mesh.splice(self.mesh.oprev(e), e);
                self.mesh.splice(self.mesh.oprev(prev_edge), e);
            }
            self.set_winding(r, self.regions[prev].winding - self.mesh.edges[e].winding);
            self.set_dirty(&[prev]);
            if !first_time && self.check_for_right_splice(prev) {
                add_winding(self.mesh, e, prev_edge);
                self.delete_region(prev);
                self.mesh.delete(prev_edge);
            }
            first_time = false;
            prev = r;
            prev_edge = e;
        }
        self.set_dirty(&[prev]);
        if clean_up {
            self.walk_dirty_regions(prev);
        }
    }

    /// Makes sure that the right ends of the edges of a region are in order.
    fn check_for_right_splice(&mut self, up: usize) -> bool {
        let lo = self.below(up);
        let (e_up, e_lo) = (self.up(up), self.up(lo));
        let (org_up, org_lo) = (self.mesh.org(e_up), self.mesh.org(e_lo));
        if self.leq(org_up, org_lo) {
            if self.sign(self.mesh.dst(e_lo), org_up, org_lo) > 0. {
                return false;
            }
            if !self.eq(org_up, org_lo) {
                self.mesh.split_edge(e_lo ^ 1);
                self.mesh.splice(e_up, self.mesh.oprev(e_lo));
                self.set_dirty(&[up, lo]);
            } else if org_up != org_lo {
                self.queue.delete(self.mesh, self.mesh.vertices[org_up].handle);
                merge_vertices(self.mesh, self.mesh.oprev(e_lo), e_up);
            }
        } else {
            if self.sign(self.mesh.dst(e_up), org_lo, org_up) < 0. {
                return false;
            }
            self.set_dirty(&[self.above(up), up]);
            self.mesh.split_edge(e_up ^ 1);
            self.mesh.splice(self.mesh.oprev(e_lo), e_up);
        }
        true
    }
    /// Makes sure that the left ends of the edges of a region are in order.
    fn check_for_left_splice(&mut self, up: usize) -> bool {
        let lo = self.below(up);
        let (e_up, e_lo) = (self.up(up), self.up(lo));
        let (dst_up, dst_lo) = (self.mesh.dst(e_up), self.mesh.dst(e_lo));
        let inside = self.regions[up].inside;
        if self.leq(dst_up, dst_lo) {
            if self.sign(dst_up, dst_lo, self.mesh.org(e_up)) < 0. {
                return false;
            }
            self.set_dirty(&[self.above(up), up]);
            let e = self.mesh.split_edge(e_up);
            self.mesh.splice(e_lo ^ 1, e);
            let f = self.mesh.left(e);
            self.mesh.faces[f].inside = inside;
        } else {
            if self.sign(dst_lo, dst_up, self.mesh.org(e_lo)) > 0. {
                return false;
            }
            self.set_dirty(&[up, lo]);
            let e = self.mesh.split_edge(e_lo);
            self.mesh.splice(self.mesh.lnext(e_up), e_lo ^ 1);
            let f = self.mesh.right(e);
            self.mesh.faces[f].inside = inside;
        }
        true
    }
    /// Adds the intersection of the edges of a region, if there is one.
    /// The result tells whether this already checked all changed regions, and maybe deleted this one.
    fn check_for_intersect(&mut self, mut up: usize) -> bool {
        let mut lo = self.below(up);
        let (mut e_up, mut e_lo) = (self.up(up), self.up(lo));
        let (org_up, org_lo) = (self.mesh.org(e_up), self.mesh.org(e_lo));
        let (dst_up, dst_lo) = (self.mesh.dst(e_up), self.mesh.dst(e_lo));
        let event = self.event;
        if org_up == org_lo {
            return false;
        }
        let t = |v: usize| self.mesh.vertices[v].t;
        let min_up = if t(org_up) <= t(dst_up) { t(org_up) } else { t(dst_up) };
        let max_lo = if t(org_lo) >= t(dst_lo) { t(org_lo) } else { t(dst_lo) };
        if min_up > max_lo {
            return false;
        }
        if self.leq(org_up, org_lo) {
            if self.sign(dst_lo, org_up, org_lo) > 0. {
                return false;
            }
        } else if self.sign(dst_up, org_lo, org_up) < 0. {
            return false;
        }

        let place = |v: usize| [self.mesh.vertices[v].s, self.mesh.vertices[v].t];
        let leq = |a: [f64; 2], b: [f64; 2]| a[0] < b[0] || a[0] == b[0] && a[1] <= b[1];
        let mut hit = edge_intersect([dst_up, org_up, dst_lo, org_lo].map(place));
        // Rounding must not move it out of the part that is left to sweep.
        if leq(hit, place(event)) {
            hit = place(event);
        }
        let nearest = place(if self.leq(org_up, org_lo) { org_up } else { org_lo });
        if leq(nearest, hit) {
            hit = nearest;
        }
        if hit == place(org_up) || hit == place(org_lo) {
            self.check_for_right_splice(up);
            return false;
        }
        let sign = |u: usize| super::geometry::sign(place(u), place(event), hit);
        let (sign_up, sign_lo) = (sign(dst_up), sign(dst_lo));
        if !self.eq(dst_up, event) && sign_up >= 0. || !self.eq(dst_lo, event) && sign_lo <= 0. {
            if dst_lo == event {
                self.mesh.split_edge(e_up ^ 1);
                self.mesh.splice(e_lo ^ 1, e_up);
                up = self.top_left_region(up);
                e_up = self.up(self.below(up));
                self.finish_left_regions(self.below(up), lo);
                self.add_right_edges(up, self.mesh.oprev(e_up), e_up, Some(e_up), true);
                return true;
            }
            if dst_up == event {
                self.mesh.split_edge(e_lo ^ 1);
                self.mesh.splice(self.mesh.lnext(e_up), self.mesh.oprev(e_lo));
                lo = up;
                up = self.top_right_region(up);
                let e = self.mesh.rprev(self.up(self.below(up)));
                self.regions[lo].edge = self.mesh.oprev(e_lo);
                e_lo = self.finish_left_regions(lo, NONE);
                self.add_right_edges(up, self.mesh.onext(e_lo), self.mesh.rprev(e_up), Some(e), true);
                return true;
            }
            // connect_right_vertex splices these.
            let [s, t] = place(event);
            if sign_up >= 0. {
                self.set_dirty(&[self.above(up), up]);
                self.mesh.split_edge(e_up ^ 1);
                let v = self.mesh.org(e_up);
                (self.mesh.vertices[v].s, self.mesh.vertices[v].t) = (s, t);
            }
            if sign_lo <= 0. {
                self.set_dirty(&[up, lo]);
                self.mesh.split_edge(e_lo ^ 1);
                let v = self.mesh.org(e_lo);
                (self.mesh.vertices[v].s, self.mesh.vertices[v].t) = (s, t);
            }
            return false;
        }

        self.mesh.split_edge(e_up ^ 1);
        self.mesh.split_edge(e_lo ^ 1);
        self.mesh.splice(self.mesh.oprev(e_lo), e_up);
        let v = self.mesh.org(e_up);
        [self.mesh.vertices[v].s, self.mesh.vertices[v].t] = hit;
        self.mesh.vertices[v].handle = self.queue.heap.insert(self.mesh, v) as isize;
        let coords = self.weighted(hit, [[org_up, dst_up], [org_lo, dst_lo]]);
        self.mesh.vertices[v].coords = coords;
        self.mesh.vertices[v].output = Some(coords);
        self.set_dirty(&[self.above(up), up, lo]);
        false
    }
    /// The coordinates of an intersection from the ends of its edges, which count half each.
    fn weighted(&self, [s, t]: [f64; 2], edges: [[usize; 2]; 2]) -> [f64; 3] {
        let mut out = [0.; 3];
        for ends in edges {
            let [org, dst] = ends.map(|v| &self.mesh.vertices[v]);
            let [t1, t2] = [org, dst].map(|v| (v.s - s).abs() + (v.t - t).abs());
            let [a, b] = [t2, t1].map(|d| f64::from((0.5 * d / (t1 + t2)) as f32));
            for (i, out) in out.iter_mut().enumerate() {
                *out += a * org.coords[i] + b * dst.coords[i];
            }
        }
        out
    }
    /// Checks the order of the edges of all changed regions, from the bottom up.
    fn walk_dirty_regions(&mut self, mut up: usize) {
        let mut lo = self.below(up);
        loop {
            while self.regions[lo].dirty {
                up = lo;
                lo = self.below(lo);
            }
            if !self.regions[up].dirty {
                lo = up;
                up = self.above(up);
                if up == 0 || !self.regions[up].dirty {
                    return;
                }
            }
            self.regions[up].dirty = false;
            let mut e_up = self.up(up);
            let mut e_lo = self.up(lo);
            if self.mesh.dst(e_up) != self.mesh.dst(e_lo) && self.check_for_left_splice(up) {
                if self.regions[lo].fix_upper_edge {
                    self.delete_region(lo);
                    self.mesh.delete(e_lo);
                    lo = self.below(up);
                    e_lo = self.up(lo);
                } else if self.regions[up].fix_upper_edge {
                    self.delete_region(up);
                    self.mesh.delete(e_up);
                    up = self.above(lo);
                    e_up = self.up(up);
                }
            }
            if self.mesh.org(e_up) != self.mesh.org(e_lo) {
                let (dst_up, dst_lo) = (self.mesh.dst(e_up), self.mesh.dst(e_lo));
                if dst_up != dst_lo
                    && !self.regions[up].fix_upper_edge
                    && !self.regions[lo].fix_upper_edge
                    && (dst_up == self.event || dst_lo == self.event)
                {
                    if self.check_for_intersect(up) {
                        return;
                    }
                } else {
                    self.check_for_right_splice(up);
                }
            }
            if self.mesh.org(e_up) == self.mesh.org(e_lo) && self.mesh.dst(e_up) == self.mesh.dst(e_lo) {
                add_winding(self.mesh, e_lo, e_up);
                self.delete_region(up);
                self.mesh.delete(e_up);
                up = self.above(lo);
            }
        }
    }

    /// Connects a vertex without edges to the right, by a temporary edge if nothing passes through it.
    fn connect_right_vertex(&mut self, mut up: usize, mut bottom_left: Edge) {
        let mut top_left = self.mesh.onext(bottom_left);
        let lo = self.below(up);
        let (e_up, e_lo) = (self.up(up), self.up(lo));
        if self.mesh.dst(e_up) != self.mesh.dst(e_lo) {
            self.check_for_intersect(up);
        }
        let mut degenerate = false;
        if self.eq(self.mesh.org(e_up), self.event) {
            self.mesh.splice(self.mesh.oprev(top_left), e_up);
            up = self.top_left_region(up);
            top_left = self.up(self.below(up));
            self.finish_left_regions(self.below(up), lo);
            degenerate = true;
        }
        if self.eq(self.mesh.org(e_lo), self.event) {
            self.mesh.splice(bottom_left, self.mesh.oprev(e_lo));
            bottom_left = self.finish_left_regions(lo, NONE);
            degenerate = true;
        }
        if degenerate {
            self.add_right_edges(up, self.mesh.onext(bottom_left), top_left, Some(top_left), true);
            return;
        }
        let to = if self.leq(self.mesh.org(e_lo), self.mesh.org(e_up)) { self.mesh.oprev(e_lo) } else { e_up };
        let new = self.mesh.connect(self.mesh.lprev(bottom_left), to);
        let next = self.mesh.onext(new);
        self.add_right_edges(up, new, next, Some(next), false);
        let r = self.mesh.edges[new ^ 1].region;
        self.regions[r].fix_upper_edge = true;
        self.walk_dirty_regions(up);
    }
    /// Connects a vertex without edges to the left.
    fn connect_left_vertex(&mut self, v: usize) {
        let edge = self.mesh.vertices[v].edge;
        let mut up = self.regions[0].above;
        while up != 0 && !self.edge_leq(edge ^ 1, self.up(up)) {
            up = self.above(up);
        }
        let lo = self.below(up);
        let (e_up, e_lo) = (self.up(up), self.up(lo));
        let (org_up, dst_up) = (self.mesh.org(e_up), self.mesh.dst(e_up));
        if self.sign(dst_up, v, org_up) == 0. {
            // An edge passes through the vertex. Equal vertices are already merged, so it has no end here.
            self.mesh.split_edge(e_up ^ 1);
            if self.regions[up].fix_upper_edge {
                self.mesh.delete(self.mesh.onext(e_up));
                self.regions[up].fix_upper_edge = false;
            }
            self.mesh.splice(self.mesh.vertices[v].edge, e_up);
            return self.sweep_event(v);
        }
        let r = if self.leq(self.mesh.dst(e_lo), dst_up) { up } else { lo };
        if self.regions[up].inside || self.regions[r].fix_upper_edge {
            let new = if r == up {
                self.mesh.connect(edge ^ 1, self.mesh.lnext(e_up))
            } else {
                self.mesh.connect(self.mesh.dnext(e_lo), edge) ^ 1
            };
            if self.regions[r].fix_upper_edge {
                self.fix_upper_edge(r, new);
            } else {
                let added = self.add_region_below(up, new);
                let winding = self.regions[self.above(added)].winding + self.mesh.edges[new].winding;
                self.set_winding(added, winding);
            }
            self.sweep_event(v);
        } else {
            self.add_right_edges(up, edge, edge, None, true);
        }
    }
    fn sweep_event(&mut self, v: usize) {
        self.event = v;
        let start = self.mesh.vertices[v].edge;
        let mut e = start;
        while self.mesh.edges[e].region == NONE {
            e = self.mesh.onext(e);
            if e == start {
                return self.connect_left_vertex(v);
            }
        }
        let up = self.top_left_region(self.mesh.edges[e].region);
        let r = self.below(up);
        let top_left = self.up(r);
        let bottom_left = self.finish_left_regions(r, NONE);
        let next = self.mesh.onext(bottom_left);
        if next == top_left {
            self.connect_right_vertex(up, bottom_left);
        } else {
            self.add_right_edges(up, next, top_left, Some(top_left), true);
        }
    }
}
