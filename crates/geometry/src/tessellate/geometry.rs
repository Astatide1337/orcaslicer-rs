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
//! geom.c of the GLU tessellator. All tests are of positions in the plane of the sweep.
use super::mesh::Mesh;

type Position = [f64; 2];

fn place(mesh: &Mesh, v: usize) -> Position {
    [mesh.vertices[v].s, mesh.vertices[v].t]
}
pub fn vert_eq(mesh: &Mesh, a: usize, b: usize) -> bool {
    place(mesh, a) == place(mesh, b)
}
fn leq(a: Position, b: Position) -> bool {
    a[0] < b[0] || a[0] == b[0] && a[1] <= b[1]
}
pub fn vert_leq(mesh: &Mesh, a: usize, b: usize) -> bool {
    leq(place(mesh, a), place(mesh, b))
}
/// The signed distance from the edge `uw` to `v` in the direction of t. It is 0 for a vertical edge.
fn eval(u: Position, v: Position, w: Position) -> f64 {
    let (left, right) = (v[0] - u[0], w[0] - v[0]);
    if left + right <= 0. {
        0.
    } else if left < right {
        (v[1] - u[1]) + (u[1] - w[1]) * (left / (left + right))
    } else {
        (v[1] - w[1]) + (w[1] - u[1]) * (right / (left + right))
    }
}
/// Has the sign of `eval`.
pub fn sign(u: Position, v: Position, w: Position) -> f64 {
    let (left, right) = (v[0] - u[0], w[0] - v[0]);
    if left + right > 0. { (v[1] - w[1]) * left + (v[1] - u[1]) * right } else { 0. }
}
pub fn edge_eval(mesh: &Mesh, u: usize, v: usize, w: usize) -> f64 {
    eval(place(mesh, u), place(mesh, v), place(mesh, w))
}
pub fn edge_sign(mesh: &Mesh, u: usize, v: usize, w: usize) -> f64 {
    sign(place(mesh, u), place(mesh, v), place(mesh, w))
}
fn interpolate(a: f64, x: f64, b: f64, y: f64) -> f64 {
    let (a, b) = if a + b < 0. { (-a, -b) } else { (a, b) };
    let a = if a < 0. { 0. } else { a };
    let b = if b < 0. { 0. } else { b };
    if a > b {
        y + (x - y) * (b / (a + b))
    } else if b == 0. {
        (x + y) / 2.
    } else {
        x + (y - x) * (a / (a + b))
    }
}
/// The first coordinate of the intersection of two edges, from the two middle ends.
/// It leaves the ends in order.
fn intersect_axis([a, b, c, d]: &mut [Position; 4]) -> f64 {
    use std::mem::swap;
    if !leq(*a, *b) {
        swap(a, b);
    }
    if !leq(*c, *d) {
        swap(c, d);
    }
    if !leq(*a, *c) {
        swap(a, c);
        swap(b, d);
    }
    if !leq(*c, *b) {
        (c[0] + b[0]) / 2.
    } else if leq(*b, *d) {
        interpolate(eval(*a, *c, *b), c[0], eval(*c, *b, *d), b[0])
    } else {
        interpolate(sign(*a, *c, *b), c[0], -sign(*a, *d, *b), d[0])
    }
}
/// The intersection of the edges between the first two and between the last two ends.
pub fn edge_intersect(mut ends: [Position; 4]) -> Position {
    let s = intersect_axis(&mut ends);
    let t = intersect_axis(&mut ends.map(|[s, t]| [t, s]));
    [s, t]
}
