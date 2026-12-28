//! Tesselate.cpp and the GLU tessellator that it uses, for contours in a plane of constant z.
//! tess.c, normal.c, tessmono.c and render.c are in this file and `render`.
mod geometry;
mod mesh;
mod render;
mod sweep;
use crate::{ExPolygon, Point, Scale, Vec3d};
use mesh::{Mesh, NONE};

const MAX_COORD: f64 = 1e150;
/// Contours up to this size are first tried as a fan.
const MAX_CACHE: usize = 100;

pub fn triangulate_expolygons_3d(polygons: &[ExPolygon], z: f64, flip: bool, scale: Scale) -> Vec<Vec3d> {
    let mut out = vec![];
    for polygon in polygons {
        triangulate(polygon, z, flip, scale, &mut out);
    }
    out
}
pub fn triangulate_expolygons_2d(polygons: &[ExPolygon], flip: bool, scale: Scale) -> Vec<[f64; 2]> {
    triangulate_expolygons_3d(polygons, 0., flip, scale).into_iter().map(|[x, y, _]| [x, y]).collect()
}
pub fn triangulate_expolygons_2f(polygons: &[ExPolygon], flip: bool, scale: Scale) -> Vec<[f32; 2]> {
    triangulate_expolygons_2d(polygons, flip, scale).into_iter().map(|p| p.map(|x| x as f32)).collect()
}

fn triangulate(polygon: &ExPolygon, z: f64, flip: bool, scale: Scale, out: &mut Vec<Vec3d>) {
    let point = |p: &Point| [scale.unscaled(p.x), scale.unscaled(p.y), 0.];
    let contours: Vec<Vec<Vec3d>> = std::iter::once(&polygon.contour)
        .chain(&polygon.holes)
        .filter(|p| !p.points.is_empty())
        .map(|p| p.points.iter().map(point).collect())
        .collect();
    let mut render = render::Render { out, z, flip };
    if let [contour] = &contours[..]
        && contour.len() <= MAX_CACHE
        && render.fan(contour)
    {
        return;
    }
    let mut mesh = Mesh::new();
    contours.iter().for_each(|c| add_contour(&mut mesh, c));
    project(&mut mesh);
    sweep::compute_interior(&mut mesh);
    tessellate_interior(&mut mesh);
    render.mesh(&mut mesh);
}

fn add_contour(mesh: &mut Mesh, contour: &[Vec3d]) {
    let mut last = NONE;
    for &coords in contour {
        let e = if last == NONE {
            let e = mesh.make_edge();
            mesh.splice(e, e ^ 1);
            e
        } else {
            mesh.split_edge(last);
            mesh.lnext(last)
        };
        let v = mesh.org(e);
        mesh.vertices[v].coords = coords;
        mesh.vertices[v].output = Some(coords);
        mesh.edges[e].winding = 1;
        mesh.edges[e ^ 1].winding = -1;
        last = e;
    }
}

fn long_axis(v: Vec3d) -> usize {
    let mut i = 0;
    if v[1].abs() > v[0].abs() {
        i = 1;
    }
    if v[2].abs() > v[i].abs() {
        i = 2;
    }
    i
}
fn normal(mesh: &Mesh, order: &[usize]) -> Vec3d {
    let mut max = [(-2. * MAX_COORD, NONE); 3];
    let mut min = [(2. * MAX_COORD, NONE); 3];
    for &v in order {
        for i in 0..3 {
            let c = mesh.vertices[v].coords[i];
            if c < min[i].0 {
                min[i] = (c, v);
            }
            if c > max[i].0 {
                max[i] = (c, v);
            }
        }
    }
    let size = |i: usize| max[i].0 - min[i].0;
    let mut i = 0;
    if size(1) > size(0) {
        i = 1;
    }
    if size(2) > size(i) {
        i = 2;
    }
    if min[i].0 >= max[i].0 {
        return [0., 0., 1.];
    }
    let origin = mesh.vertices[max[i].1].coords;
    let from_origin = |v: usize| std::array::from_fn(|i| mesh.vertices[v].coords[i] - origin[i]);
    let a: Vec3d = from_origin(min[i].1);
    let mut best = 0.;
    let mut out = [0.; 3];
    for &v in order {
        let b: Vec3d = from_origin(v);
        let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let len = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        if len > best {
            best = len;
            out = n;
        }
    }
    if best <= 0. {
        // All points are on a line, so any plane through it will do.
        out[long_axis(a)] = 1.;
    }
    out
}
/// Projects the vertices along an axis, so that the area of all contours together is not negative.
fn project(mesh: &mut Mesh) {
    let order = mesh.vertex_order();
    let normal = normal(mesh, &order);
    let i = long_axis(normal);
    let mut unit = 1.;
    if normal[i] <= 0. {
        unit = -1.;
    }
    for &v in &order {
        let v = &mut mesh.vertices[v];
        v.s = v.coords[(i + 1) % 3];
        v.t = v.coords[(i + 2) % 3] * unit;
    }
    let mut area = 0.;
    let mut f = mesh.next_face(0);
    while f != 0 {
        let start = mesh.faces[f].edge;
        if mesh.edges[start].winding > 0 {
            let mut e = start;
            loop {
                let (org, dst) = (&mesh.vertices[mesh.org(e)], &mesh.vertices[mesh.dst(e)]);
                area += (org.s - dst.s) * (org.t + dst.t);
                e = mesh.lnext(e);
                if e == start {
                    break;
                }
            }
        }
        f = mesh.next_face(f);
    }
    if area < 0. {
        for v in order {
            mesh.vertices[v].t = -mesh.vertices[v].t;
        }
    }
}

fn tessellate_interior(mesh: &mut Mesh) {
    let mut f = mesh.next_face(0);
    while f != 0 {
        // New triangles are listed before the face that they are cut from.
        let next = mesh.next_face(f);
        if mesh.faces[f].inside {
            tessellate_monotone(mesh, f);
        }
        f = next;
    }
}
/// Cuts a face into triangles from right to left. A vertical line passes through the face only once.
fn tessellate_monotone(mesh: &mut Mesh, face: usize) {
    use geometry::{edge_sign, vert_leq};
    let mut up = mesh.faces[face].edge;
    while vert_leq(mesh, mesh.dst(up), mesh.org(up)) {
        up = mesh.lprev(up);
    }
    while vert_leq(mesh, mesh.org(up), mesh.dst(up)) {
        up = mesh.lnext(up);
    }
    let mut lo = mesh.lprev(up);
    while mesh.lnext(up) != lo {
        if vert_leq(mesh, mesh.dst(up), mesh.org(lo)) {
            while mesh.lnext(lo) != up {
                let next = mesh.lnext(lo);
                if !vert_leq(mesh, mesh.dst(next), mesh.org(next))
                    && edge_sign(mesh, mesh.org(lo), mesh.dst(lo), mesh.dst(next)) > 0.
                {
                    break;
                }
                lo = mesh.connect(next, lo) ^ 1;
            }
            lo = mesh.lprev(lo);
        } else {
            while mesh.lnext(lo) != up {
                let prev = mesh.lprev(up);
                if !vert_leq(mesh, mesh.org(prev), mesh.dst(prev))
                    && edge_sign(mesh, mesh.dst(up), mesh.org(up), mesh.org(prev)) < 0.
                {
                    break;
                }
                up = mesh.connect(up, prev) ^ 1;
            }
            up = mesh.lnext(up);
        }
    }
    while mesh.lnext(mesh.lnext(lo)) != up {
        lo = mesh.connect(mesh.lnext(lo), lo) ^ 1;
    }
}
