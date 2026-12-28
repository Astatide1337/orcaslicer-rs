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
//! render.c of the GLU tessellator: groups triangles into fans and strips.
//! The callbacks of Tesselate.cpp cut those into single triangles again, in this order.
use super::mesh::{Edge, Mesh};
use crate::Vec3d;

#[derive(Clone, Copy, PartialEq)]
enum Primitive {
    Triangles,
    Fan,
    Strip,
}
pub(super) struct Render<'a> {
    pub out: &'a mut Vec<Vec3d>,
    pub z: f64,
    pub flip: bool,
}

fn marked(mesh: &Mesh, f: usize) -> bool {
    !mesh.faces[f].inside || mesh.faces[f].marked
}
/// Marks the face for the primitive that is being tried.
fn mark(mesh: &mut Mesh, f: usize, trail: &mut Vec<usize>) {
    mesh.faces[f].marked = true;
    trail.push(f);
}
fn clear(mesh: &mut Mesh, trail: Vec<usize>) {
    trail.into_iter().for_each(|f| mesh.faces[f].marked = false);
}
/// The largest fan around the origin of an edge.
fn maximum_fan(mesh: &mut Mesh, start: Edge) -> (usize, Edge) {
    let mut trail = vec![];
    let mut e = start;
    while !marked(mesh, mesh.left(e)) {
        mark(mesh, mesh.left(e), &mut trail);
        e = mesh.onext(e);
    }
    e = start;
    while !marked(mesh, mesh.right(e)) {
        mark(mesh, mesh.right(e), &mut trail);
        e = mesh.oprev(e);
    }
    let size = trail.len();
    clear(mesh, trail);
    (size, e)
}
/// The largest strip through an edge and the end of the next one.
fn maximum_strip(mesh: &mut Mesh, start: Edge) -> (usize, Edge) {
    let mut trail = vec![];
    let mut e = start;
    while !marked(mesh, mesh.left(e)) {
        mark(mesh, mesh.left(e), &mut trail);
        e = mesh.dprev(e);
        if marked(mesh, mesh.left(e)) {
            break;
        }
        mark(mesh, mesh.left(e), &mut trail);
        e = mesh.onext(e);
    }
    let (tail_size, tail) = (trail.len(), e);
    e = start;
    while !marked(mesh, mesh.right(e)) {
        mark(mesh, mesh.right(e), &mut trail);
        e = mesh.oprev(e);
        if marked(mesh, mesh.right(e)) {
            break;
        }
        mark(mesh, mesh.right(e), &mut trail);
        e = mesh.dnext(e);
    }
    let size = trail.len();
    clear(mesh, trail);
    // A strip has to start at a side with an even number of triangles.
    if tail_size % 2 == 0 {
        (size, tail ^ 1)
    } else if (size - tail_size) % 2 == 0 {
        (size, e)
    } else {
        (size - 1, mesh.onext(e))
    }
}

impl Render<'_> {
    fn primitive(&mut self, kind: Primitive, vertices: impl IntoIterator<Item = Option<Vec3d>>) {
        let mut count = 0;
        let (mut a, mut b) = ([0.; 2], [0.; 2]);
        for [x, y, _] in vertices.into_iter().flatten() {
            let c = [x, y];
            count += 1;
            if count < 3 {
                *(if count == 1 { &mut a } else { &mut b }) = c;
                continue;
            }
            let mut flip = self.flip;
            if kind == Primitive::Strip && count == 4 {
                flip = !flip;
                count = 2;
            }
            self.out.extend((if flip { [a, c, b] } else { [a, b, c] }).map(|[x, y]| [x, y, self.z]));
            match kind {
                Primitive::Triangles => count = 0,
                Primitive::Fan => b = c,
                Primitive::Strip => (a, b) = (b, c),
            }
        }
    }
    /// Writes a single contour as a fan if all triangles have the same orientation.
    pub fn fan(&mut self, contour: &[Vec3d]) -> bool {
        let [origin, rest @ ..] = contour else { return true };
        // The normal has the sign of the first triangle with an area.
        let mut orientation = 0.;
        for pair in rest.windows(2) {
            let [[xp, yp], [xc, yc]] = [pair[0], pair[1]].map(|p| [p[0] - origin[0], p[1] - origin[1]]);
            let normal = xp * yc - yp * xc;
            if orientation == 0. {
                orientation = normal;
            } else if (normal > 0.) != (orientation > 0.) && normal != 0. {
                return false;
            }
        }
        if orientation != 0. {
            self.primitive(Primitive::Fan, contour.iter().copied().map(Some));
        }
        true
    }
    pub fn mesh(&mut self, mesh: &mut Mesh) {
        let mut single = vec![];
        let mut f = mesh.next_face(0);
        while f != 0 {
            if !marked(mesh, f) {
                let e = mesh.faces[f].edge;
                let mut best = (1, e, Primitive::Triangles);
                for kind in [Primitive::Fan, Primitive::Strip] {
                    for start in [e, mesh.lnext(e), mesh.lprev(e)] {
                        let (size, first) =
                            if kind == Primitive::Fan { maximum_fan(mesh, start) } else { maximum_strip(mesh, start) };
                        if size > best.0 {
                            best = (size, first, kind);
                        }
                    }
                }
                let (_, start, kind) = best;
                if kind == Primitive::Triangles {
                    mesh.faces[f].marked = true;
                    single.push(f);
                } else {
                    self.group(mesh, start, kind);
                }
            }
            f = mesh.next_face(f);
        }
        let corners = single.into_iter().rev().flat_map(|f| {
            let a = mesh.faces[f].edge;
            let b = mesh.lnext(a);
            [a, b, mesh.lnext(b)]
        });
        self.primitive(Primitive::Triangles, corners.map(|e| mesh.vertices[mesh.org(e)].output));
    }
    fn group(&mut self, mesh: &mut Mesh, mut e: Edge, kind: Primitive) {
        let output = |mesh: &Mesh, v: usize| mesh.vertices[v].output;
        let mut vertices = vec![output(mesh, mesh.org(e)), output(mesh, mesh.dst(e))];
        let mut even = true;
        while !marked(mesh, mesh.left(e)) {
            let f = mesh.left(e);
            mesh.faces[f].marked = true;
            if kind == Primitive::Strip && even {
                e = mesh.dprev(e);
                vertices.push(output(mesh, mesh.org(e)));
            } else {
                e = mesh.onext(e);
                vertices.push(output(mesh, mesh.dst(e)));
            }
            even = !even;
        }
        self.primitive(kind, vertices);
    }
}
