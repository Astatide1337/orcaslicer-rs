//! Surface text in projection coordinates, with +Z pointing out of the object.
use super::*;
use std::collections::{BTreeMap, HashMap};

pub struct SurfaceCut {
    pub mesh: IndexedTriangleSet,
    pub contours: Vec<Vec<usize>>,
}

impl SurfaceCut {
    /// EmbossJob.cpp overlap followed by CutSurface.cpp cut2model.
    pub fn model(&self, depth: f32, negative: bool) -> Result<IndexedTriangleSet, &'static str> {
        let (front, back) = if negative { (0.015, -depth) } else { (depth, -0.015) };
        let n = self.mesh.vertices().len();
        let mut points: Vec<_> = self.mesh.vertices().iter().map(|&[x, y, z]| [x + 0., y + 0., z + front]).collect();
        for i in 0..n {
            let [x, y, z] = points[i];
            points.push([x, y, z + (back - front)]);
        }
        let mut faces = self.mesh.indices().to_vec();
        faces.extend(self.mesh.indices().iter().map(|&[a, b, c]| [a + n, c + n, b + n]));
        for ring in &self.contours {
            let mut prev = *ring.last().ok_or("Empty surface contour")?;
            for &i in ring {
                if i >= n || prev >= n {
                    return Err("Invalid surface contour");
                }
                faces.extend([[i, prev, i + n], [prev, prev + n, i + n]]);
                prev = i;
            }
        }
        IndexedTriangleSet::new(points, faces).map_err(|_| "Invalid surface volume")
    }
}

const GRID: f64 = 1e6;
fn xy(x: f64, y: f64) -> Point {
    Point::new((x * GRID).round() as i64, (y * GRID).round() as i64)
}

/// Intersect in the projection plane, then lift each clipped polygon onto
/// the source facet. Keep crease edges even when both ends lie inside a glyph.
pub fn cut_surface(
    shape: &[ExPolygon],
    scale: f64,
    center: [f64; 2],
    target: &IndexedTriangleSet,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<SurfaceCut, &'static str> {
    let mut outlines = shape.to_vec();
    let mut low = [i64::MAX; 2];
    let mut high = [i64::MIN; 2];
    for ring in outlines.iter_mut().flat_map(ExPolygon::contours_mut) {
        for p in &mut ring.points {
            *p = xy(p.x as f64 * scale + center[0], p.y as f64 * scale + center[1]);
            low = [low[0].min(p.x), low[1].min(p.y)];
            high = [high[0].max(p.x), high[1].max(p.y)];
        }
    }
    let mut points = vec![];
    let mut ids = HashMap::new();
    let mut faces = vec![];
    let top = f64::from(target.bounds().1[2]) + 1.;
    let tree = orca_mesh::AabbMesh::new(target, false);
    for (k, f) in target.indices().iter().enumerate() {
        if k % 256 == 0 && !progress(k, target.indices().len()) {
            return Err("emboss cancelled");
        }
        if f64::from(target.face_normal(k)[2]) <= 0.1_f64.to_radians().sin() {
            continue;
        }
        let tri = f.map(|i| target.vertices()[i].map(f64::from));
        let verts = tri.map(|[x, y, _]| xy(x, y));
        if verts.iter().all(|p| p.x < low[0])
            || verts.iter().all(|p| p.y < low[1])
            || verts.iter().all(|p| p.x > high[0])
            || verts.iter().all(|p| p.y > high[1])
        {
            continue;
        }
        let [x0, y0, z0] = tri[0];
        let [a, b, c] = std::array::from_fn(|i| tri[1][i] - tri[0][i]);
        let [d, e, f] = std::array::from_fn(|i| tri[2][i] - tri[0][i]);
        let [nx, ny, nz] = [b * f - c * e, c * d - a * f, a * e - b * d];
        if nz <= 0. {
            continue;
        }
        let clipped = orca_geometry::intersection_ex(&outlines, &[Polygon::new(verts.to_vec())][..]);
        for patch in clipped {
            let vertices: Vec<_> = patch
                .contours()
                .flat_map(|r| &r.points)
                .map(|p| {
                    let (x, y) = (p.x as f64 / GRID, p.y as f64 / GRID);
                    let z = z0 - ((x - x0) * nx + (y - y0) * ny) / nz;
                    (*p, [x, y, z])
                })
                .collect();
            for face in triangulation::triangulate_expolygons(std::slice::from_ref(&patch)) {
                let coords = face.map(|i| vertices[i].1);
                let [x, y, z] = std::array::from_fn(|j| coords.iter().map(|p| p[j]).sum::<f64>() / 3.);
                if tree.query_ray_hit([x, y, top], [0., 0., -1.]).is_none_or(|h| top - h.distance > z + 1e-4) {
                    continue;
                }
                faces.push(face.map(|i| {
                    let (p, v) = vertices[i];
                    *ids.entry(p).or_insert_with(|| {
                        points.push(v.map(|x| x as f32));
                        points.len() - 1
                    })
                }));
            }
        }
    }
    if faces.is_empty() {
        return Err("No emboss surface");
    }
    let mut edges = BTreeMap::new();
    for &[a, b, c] in &faces {
        for (i, j) in [(a, b), (b, c), (c, a)] {
            if edges.remove(&(j, i)).is_none() && edges.insert((i, j), ()).is_some() {
                return Err("Overlapping surface");
            }
        }
    }
    let mut contours = vec![];
    while let Some(((start, mut next), ())) = edges.pop_first() {
        let mut ring = vec![start];
        while next != start {
            ring.push(next);
            let (&edge, _) = edges.range((next, 0)..=(next, usize::MAX)).next().ok_or("Open surface contour")?;
            edges.remove(&edge);
            next = edge.1;
        }
        contours.push(ring);
    }
    let mesh = IndexedTriangleSet::new(points, faces).map_err(|_| "Invalid surface patch")?;
    Ok(SurfaceCut { mesh, contours })
}
