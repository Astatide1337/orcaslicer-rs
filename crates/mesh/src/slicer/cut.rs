//! TriangleMeshSlicer.cpp cut_mesh. The cut variant uses a wider vertex tolerance than
//! normal slicing, and scales XY via a double division followed by a float cast.
use super::{Face, Hit, IndexedTriangleSet, Scale, Segment, Vec3f, slice_facet};
use orca_geometry::{ExPolygon, SweepRequired, triangulate_expolygons_3d};
fn equal(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3
}
#[derive(Default)]
struct Half {
    faces: Vec<Face>,
    lines: Vec<Segment>,
    section: Vec<usize>,
}
impl Half {
    fn push(&mut self, [a, b, c]: Face) {
        if a != b && a != c && b != c {
            self.faces.push([a, b, c])
        }
    }
    fn finish(
        mut self,
        vertices: &[Vec3f],
        n: usize,
        z: f32,
        scale: Scale,
        flip: bool,
    ) -> Result<IndexedTriangleSet, SweepRequired> {
        self.section.sort_unstable();
        self.section.dedup();
        self.section.extend(n..vertices.len());
        // Keep the first index at identical positions. Only newly generated
        // vertices are remapped, even when several old vertices are coincident.
        self.section.sort_unstable_by(|&i, &j| {
            let a = vertices[i];
            let b = vertices[j];
            a[0].partial_cmp(&b[0]).unwrap().then_with(|| a[1].partial_cmp(&b[1]).unwrap()).then(i.cmp(&j))
        });
        let mut map = vec![0; vertices.len() - n];
        let mut current = None;
        let mut unique = vec![];
        for i in self.section {
            let j = *current.get_or_insert(i);
            let [x, y, _] = vertices[j];
            if !equal(x, vertices[i][0]) || !equal(y, vertices[i][1]) {
                current = Some(i)
            }
            if current == Some(i) {
                unique.push(i);
            }
            if i >= n {
                map[i - n] = current.unwrap()
            }
        }
        let mut i = 0;
        while i < self.faces.len() {
            for j in &mut self.faces[i] {
                if *j >= n {
                    *j = map[*j - n]
                }
            }
            let [a, b, c] = self.faces[i];
            if a == b || b == c || a == c {
                self.faces.swap_remove(i);
            } else {
                i += 1
            }
        }
        let mut points = vertices.to_vec();
        if !self.lines.is_empty() {
            let (mut loops, mut open) = super::connect(&self.lines, &[], false);
            super::chain::finish(&mut open, &mut loops, scale);
            let (contours, holes): (Vec<_>, Vec<_>) = loops.into_iter().partition(|p| p.area() >= 0.);
            let mut slices: Vec<_> = contours.into_iter().map(|contour| ExPolygon { contour, holes: vec![] }).collect();
            for hole in holes {
                if let Some(parent) = slices
                    .iter_mut()
                    .filter(|s| s.contour.contains(hole.points[0], true))
                    .min_by(|a, b| a.contour.area().total_cmp(&b.contour.area()))
                {
                    parent.holes.push(hole);
                }
            }
            let triangles = triangulate_expolygons_3d(&slices, z as f64, flip, scale)?;
            let mut index = |p: [f64; 3]| {
                let v = p.map(|x| x as f32);
                let same = |i: usize| equal(vertices[i][0], v[0]) && equal(vertices[i][1], v[1]);
                if let Some(i) = (0..n).find(|&i| equal(vertices[i][2], z) && same(i)) {
                    return i;
                }
                let k = unique.partition_point(|&i| {
                    vertices[i][0] < v[0] || ((vertices[i][0] - v[0]).abs() <= 1e-8 && vertices[i][1] < v[1])
                });
                // The backwards scan stops before the first entry.
                if let Some(&i) = unique[k..].iter().chain(unique[..k].iter().skip(1).rev()).find(|&&i| same(i)) {
                    return i;
                }
                if let Some(i) = (vertices.len()..points.len()).find(|&i| points[i] == v) {
                    return i;
                }
                points.push(v);
                points.len() - 1
            };
            for t in triangles.chunks_exact(3) {
                self.faces.push([index(t[0]), index(t[1]), index(t[2])]);
            }
            self.faces.retain(|&[a, b, c]| a != b && a != c && b != c);
        }
        let mut part = IndexedTriangleSet {
            vertices: points,
            properties: vec![Default::default(); self.faces.len()],
            indices: self.faces,
        };
        part.compactify_vertices();
        Ok(part)
    }
}
/// Return (upper, lower), without triangulating the caps.
pub fn cut_mesh(mesh: &IndexedTriangleSet, z: f32, scale: Scale) -> (IndexedTriangleSet, IndexedTriangleSet) {
    cut(mesh, z, scale, false).expect("no tessellation for open cuts")
}
pub fn cut_mesh_capped(
    mesh: &IndexedTriangleSet,
    z: f32,
    scale: Scale,
) -> Result<(IndexedTriangleSet, IndexedTriangleSet), SweepRequired> {
    cut(mesh, z, scale, true)
}
fn cut(
    mesh: &IndexedTriangleSet,
    z: f32,
    scale: Scale,
    caps: bool,
) -> Result<(IndexedTriangleSet, IndexedTriangleSet), SweepRequired> {
    let mut vertices = mesh.vertices.clone();
    let n = vertices.len();
    let mut upper = Half::default();
    let mut lower = Half::default();
    for (&f, edges) in mesh.indices.iter().zip(mesh.face_edge_ids()) {
        let v = f.map(|i| vertices[i]);
        let h = v.map(|p| p[2]);
        let [a, b, c] = h;
        let min = a.min(b.min(c));
        let max = a.max(b.max(c));
        if !equal(min, max) && z as f64 > min as f64 - 1e-4 && (z as f64) < max as f64 + 1e-4 {
            for j in 0..3 {
                let k = (j + 1) % 3;
                if equal(h[j], z) && equal(h[k], z) {
                    let half = if h[(j + 2) % 3] < z { &mut lower } else { &mut upper };
                    half.section.extend([f[j], f[k]]);
                    if caps {
                        let hit = |i: usize| {
                            Hit::vertex(
                                f[i],
                                [scale.scale(v[i][0] as f64) as f32, scale.scale(v[i][1] as f64) as f32, z],
                            )
                        };
                        half.lines.push(if h[(j + 2) % 3] < z { [hit(k), hit(j)] } else { [hit(j), hit(k)] });
                    }
                    break;
                }
            }
        }
        if min > z || (equal(min, z) && max > z) {
            upper.faces.push(f);
            continue;
        }
        if max < z || (equal(max, z) && min < z) {
            lower.faces.push(f);
            continue;
        }
        if !(min < z && max > z) {
            continue;
        }
        let low = if equal(b, min) {
            1
        } else if equal(c, min) {
            2
        } else {
            0
        };
        let scaled = v.map(|[x, y, h]| {
            [scale.scale(x.into()) as f32, scale.scale(y.into()) as f32, if equal(h, z) { z } else { h }]
        });
        let Some(mut line) = slice_facet(z, scaled, f, edges, low) else {
            continue;
        };
        if caps {
            upper.lines.push(line);
            lower.lines.push(line);
        }
        let mut iv = if let Some(j) = h.iter().position(|&v| equal(v, z)) {
            let k = (j + 1) % 3;
            let l = (j + 2) % 3;
            if h[k] > z { k } else { l }
        } else if (a > z) == (b > z) {
            2
        } else if (b > z) == (c > z) {
            0
        } else {
            1
        };
        if !line.iter().any(|p| p.edge == Some(edges[iv])) {
            let Some(j) = edges.iter().position(|&id| line.iter().any(|p| p.edge == Some(id))) else {
                continue;
            };
            iv = j
        }
        if line[1].edge == Some(edges[iv]) {
            line.reverse()
        }
        let [i, j, k] = [iv, (iv + 1) % 3, (iv + 2) % 3].map(|q| f[q]);
        let mut add = |p: super::Hit, order: Face| {
            let q = [scale.unscaled(p.p.x) as f32, scale.unscaled(p.p.y) as f32, z];
            if order.into_iter().any(|id| (0..3).all(|d| equal(vertices[id][d], q[d]))) {
                return None;
            }
            let index = vertices.len();
            vertices.push(q);
            Some(index)
        };
        let x = add(line[0], [j, i, k]);
        let y = add(line[1], [k, i, j]);
        let (one, two) = if h[iv] > z { (&mut upper, &mut lower) } else { (&mut lower, &mut upper) };
        match (x, y) {
            (Some(x), Some(y)) => {
                one.push([i, x, y]);
                two.push([j, k, x]);
                two.push([k, y, x]);
            }
            (Some(x), None) => {
                one.push([i, x, k]);
                two.push([j, k, x]);
            }
            (None, Some(y)) => {
                one.push([i, j, y]);
                two.push([j, k, y]);
            }
            _ => (),
        }
    }
    Ok((upper.finish(&vertices, n, z, scale, true)?, lower.finish(&vertices, n, z, scale, false)?))
}
