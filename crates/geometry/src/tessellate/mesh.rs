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
//! mesh.c of the GLU tessellator: planar subdivisions made of half edges.
//!
//! The two halves of an edge are neighbors in `edges`, so `e ^ 1` is the other half.
//! Vertices, faces and edges also form lists, whose order decides the order of the triangles.
//! Index 0 is the head of each list. Entries are never reused.

pub type Edge = usize;
pub const NONE: usize = usize::MAX;

#[derive(Clone, Copy)]
pub struct Half {
    pub org: usize,
    /// The next edge around the origin, counterclockwise.
    pub onext: Edge,
    /// The next edge around the left face, counterclockwise.
    pub lnext: Edge,
    pub face: usize,
    pub winding: i32,
    /// The region of the sweep below this edge.
    pub region: usize,
    list: Edge,
}
#[derive(Clone, Copy)]
pub struct Vertex {
    pub edge: Edge,
    pub coords: [f64; 3],
    /// The position in the plane of the sweep.
    pub s: f64,
    pub t: f64,
    /// Unset for vertices that only exist while an edge is split.
    pub output: Option<[f64; 3]>,
    pub handle: isize,
    next: usize,
    prev: usize,
}
#[derive(Clone, Copy)]
pub struct Face {
    pub edge: Edge,
    pub inside: bool,
    pub marked: bool,
    next: usize,
    prev: usize,
}
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub faces: Vec<Face>,
    pub edges: Vec<Half>,
}

const VERTEX: Vertex = Vertex { edge: NONE, coords: [0.; 3], s: 0., t: 0., output: None, handle: 0, next: 0, prev: 0 };
const FACE: Face = Face { edge: NONE, inside: false, marked: false, next: 0, prev: 0 };
const HALF: Half = Half { org: NONE, onext: NONE, lnext: NONE, face: NONE, winding: 0, region: NONE, list: 0 };

impl Mesh {
    pub fn new() -> Self {
        Self { vertices: vec![VERTEX], faces: vec![FACE], edges: vec![HALF, Half { list: 1, ..HALF }] }
    }
    pub fn org(&self, e: Edge) -> usize {
        self.edges[e].org
    }
    pub fn dst(&self, e: Edge) -> usize {
        self.edges[e ^ 1].org
    }
    pub fn left(&self, e: Edge) -> usize {
        self.edges[e].face
    }
    pub fn right(&self, e: Edge) -> usize {
        self.edges[e ^ 1].face
    }
    pub fn onext(&self, e: Edge) -> Edge {
        self.edges[e].onext
    }
    pub fn lnext(&self, e: Edge) -> Edge {
        self.edges[e].lnext
    }
    pub fn oprev(&self, e: Edge) -> Edge {
        self.lnext(e ^ 1)
    }
    pub fn lprev(&self, e: Edge) -> Edge {
        self.onext(e) ^ 1
    }
    pub fn dprev(&self, e: Edge) -> Edge {
        self.lnext(e) ^ 1
    }
    pub fn rprev(&self, e: Edge) -> Edge {
        self.onext(e ^ 1)
    }
    pub fn dnext(&self, e: Edge) -> Edge {
        self.rprev(e) ^ 1
    }
    pub fn next_edge(&self, e: Edge) -> Edge {
        self.edges[e].list
    }
    pub fn next_face(&self, f: usize) -> usize {
        self.faces[f].next
    }
    /// All vertices in the order of the list.
    pub fn vertex_order(&self) -> Vec<usize> {
        std::iter::successors(Some(self.vertices[0].next), |&v| Some(self.vertices[v].next))
            .take_while(|&v| v != 0)
            .collect()
    }

    /// An edge that is its own loop, listed before `next`.
    fn pair(&mut self, next: Edge) -> Edge {
        let next = next & !1;
        let prev = self.edges[next ^ 1].list;
        let e = self.edges.len();
        self.edges.push(Half { onext: e, lnext: e ^ 1, list: next, ..HALF });
        self.edges.push(Half { onext: e ^ 1, lnext: e, list: prev, ..HALF });
        self.edges[prev ^ 1].list = e;
        self.edges[next ^ 1].list = e ^ 1;
        e
    }
    /// Exchanges the next edges around the origins.
    fn exchange(&mut self, a: Edge, b: Edge) {
        let (x, y) = (self.onext(a), self.onext(b));
        self.edges[x ^ 1].lnext = b;
        self.edges[y ^ 1].lnext = a;
        self.edges[a].onext = y;
        self.edges[b].onext = x;
    }
    fn set_origin(&mut self, start: Edge, v: usize) {
        let mut e = start;
        loop {
            self.edges[e].org = v;
            e = self.onext(e);
            if e == start {
                break;
            }
        }
    }
    fn set_face(&mut self, start: Edge, f: usize) {
        let mut e = start;
        loop {
            self.edges[e].face = f;
            e = self.lnext(e);
            if e == start {
                break;
            }
        }
    }
    fn make_vertex(&mut self, edge: Edge, next: usize) {
        let v = self.vertices.len();
        let prev = self.vertices[next].prev;
        self.vertices.push(Vertex { edge, next, prev, ..VERTEX });
        self.vertices[prev].next = v;
        self.vertices[next].prev = v;
        self.set_origin(edge, v);
    }
    fn make_face(&mut self, edge: Edge, next: usize) {
        let f = self.faces.len();
        let Face { prev, inside, .. } = self.faces[next];
        self.faces.push(Face { edge, inside, marked: false, next, prev });
        self.faces[prev].next = f;
        self.faces[next].prev = f;
        self.set_face(edge, f);
    }
    fn kill_edge(&mut self, e: Edge) {
        let e = e & !1;
        let (next, prev) = (self.edges[e].list, self.edges[e ^ 1].list);
        self.edges[next ^ 1].list = prev;
        self.edges[prev ^ 1].list = next;
    }
    fn kill_vertex(&mut self, v: usize, replacement: usize) {
        let Vertex { edge, next, prev, .. } = self.vertices[v];
        self.set_origin(edge, replacement);
        self.vertices[next].prev = prev;
        self.vertices[prev].next = next;
    }
    fn kill_face(&mut self, f: usize, replacement: usize) {
        let Face { edge, next, prev, .. } = self.faces[f];
        self.set_face(edge, replacement);
        self.faces[next].prev = prev;
        self.faces[prev].next = next;
    }

    /// One edge with two vertices and one face.
    pub fn make_edge(&mut self) -> Edge {
        let e = self.pair(0);
        self.make_vertex(e, 0);
        self.make_vertex(e ^ 1, 0);
        self.make_face(e, 0);
        e
    }
    /// Joins or splits the origins and the left faces of two edges. Those of `a` stay.
    pub fn splice(&mut self, a: Edge, b: Edge) {
        if a == b {
            return;
        }
        let (org, face) = (self.org(a), self.left(a));
        let join_vertices = self.org(b) != org;
        if join_vertices {
            self.kill_vertex(self.org(b), org);
        }
        let join_loops = self.left(b) != face;
        if join_loops {
            self.kill_face(self.left(b), face);
        }
        self.exchange(b, a);
        if !join_vertices {
            self.make_vertex(b, org);
            self.vertices[org].edge = a;
        }
        if !join_loops {
            self.make_face(b, face);
            self.faces[face].edge = a;
        }
    }
    pub fn delete(&mut self, e: Edge) {
        let join_loops = self.left(e) != self.right(e);
        if join_loops {
            self.kill_face(self.left(e), self.right(e));
        }
        if self.onext(e) == e {
            self.kill_vertex(self.org(e), NONE);
        } else {
            let (org, right) = (self.org(e), self.right(e));
            self.faces[right].edge = self.oprev(e);
            self.vertices[org].edge = self.onext(e);
            self.exchange(e, self.oprev(e));
            if !join_loops {
                self.make_face(e, self.left(e));
            }
        }
        let sym = e ^ 1;
        if self.onext(sym) == sym {
            self.kill_vertex(self.org(sym), NONE);
            self.kill_face(self.left(sym), NONE);
        } else {
            let (org, left) = (self.org(sym), self.left(e));
            self.faces[left].edge = self.oprev(sym);
            self.vertices[org].edge = self.onext(sym);
            self.exchange(sym, self.oprev(sym));
        }
        self.kill_edge(e);
    }
    /// Splits an edge. The new second half follows it around the left face.
    pub fn split_edge(&mut self, e: Edge) -> Edge {
        // Add an edge with a free end after the destination.
        let added = self.pair(e);
        self.exchange(added, self.lnext(e));
        let dst = self.dst(e);
        self.edges[added].org = dst;
        self.make_vertex(added ^ 1, dst);
        let face = self.left(e);
        self.edges[added].face = face;
        self.edges[added ^ 1].face = face;
        // Move the end of the original edge to the new vertex.
        let new = added ^ 1;
        self.exchange(e ^ 1, self.oprev(e ^ 1));
        self.exchange(e ^ 1, new);
        self.edges[e ^ 1].org = self.org(new);
        let end = self.dst(new);
        self.vertices[end].edge = new ^ 1;
        self.edges[new ^ 1].face = self.right(e);
        self.edges[new].winding = self.edges[e].winding;
        self.edges[new ^ 1].winding = self.edges[e ^ 1].winding;
        new
    }
    /// Adds an edge from the destination of `a` to the origin of `b`.
    pub fn connect(&mut self, a: Edge, b: Edge) -> Edge {
        let e = self.pair(a);
        let face = self.left(a);
        let join_loops = self.left(b) != face;
        if join_loops {
            self.kill_face(self.left(b), face);
        }
        self.exchange(e, self.lnext(a));
        self.exchange(e ^ 1, b);
        self.edges[e].org = self.dst(a);
        self.edges[e ^ 1].org = self.org(b);
        self.edges[e].face = face;
        self.edges[e ^ 1].face = face;
        self.faces[face].edge = e ^ 1;
        if !join_loops {
            self.make_face(e, face);
        }
        e
    }
}
