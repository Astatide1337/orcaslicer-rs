use super::*;
use orca_clipper2::cxx_sort::stable_sort_by;
#[derive(Clone, Copy)]
struct Cell {
    p: Point,
    d: Coord,
    key: u64,
}
// The comparison is not transitive, so it takes the pairs that the C++ library would compare.
impl Cell {
    fn before(self, b: Self, r: Coord) -> bool {
        if (b.d - self.d).abs() > r { self.d < b.d } else { self.key < b.key }
    }
}
pub(super) struct DistanceField {
    cells: Vec<Cell>,
    indices: Vec<usize>,
    bbox: BoundingBox,
    width: usize,
    size: Coord,
    radius: Coord,
}
impl DistanceField {
    pub fn new(overhang: &[Polygon], mut bbox: BoundingBox, radius: Coord) -> Self {
        let size = radius / 6;
        let mut cells = vec![];
        let half = (size / 2) as f32;
        let bounds = overhang.extents();
        for region in offset2_ex(&union_ex(overhang), -half, half, Join::MITER) {
            let edges = edges(&region);
            for p in sample_grid_pattern(&region, size, bounds) {
                let d = edges.iter().map(|l| l.distance_to_squared(p)).fold(f64::MAX, f64::min).sqrt() as Coord;
                bbox.merge(p);
                cells.push(Cell { p, d, key: hash(p) % 191 })
            }
        }
        stable_sort_by(&mut cells, |a, b| a.before(*b, radius));
        let width = (bbox.size().x / size + 1) as usize;
        let mut indices = vec![usize::MAX; width * (bbox.size().y / size + 1) as usize];
        for (i, c) in cells.iter().enumerate() {
            let v = c.p - bbox.min;
            indices[(v.y / size) as usize * width + (v.x / size) as usize] = i;
        }
        Self { cells, indices, bbox, width, size, radius }
    }
    pub fn generate(self, mut ground: impl FnMut(Point) -> Point) {
        let Self { cells, mut indices, bbox, width, size, radius: r } = self;
        let mut erased = vec![false; cells.len()];
        let r2 = (r * r) as f64;
        for (i, cell) in cells.iter().enumerate() {
            if erased[i] {
                continue;
            }
            let p = cell.p;
            let a = ground(p);
            let v = p - a;
            let l2 = v.norm_squared();
            let ex = -(v.y as f64) * r as f64 / l2.sqrt();
            let ey = v.x as f64 * r as f64 / l2.sqrt();
            let extent = Point::new(ex as Coord, ey as Coord);
            let diag = Point::new(r, r);
            let mut bb =
                BoundingBox::from_points(&[p - diag, p + diag, a - extent, a + extent, p - extent, p + extent], true);
            bb.min -= bbox.min;
            bb.max -= bbox.min;
            let span = bbox.size();
            for y in bb.min.y.max(0) / size..=bb.max.y.min(span.y) / size {
                for x in bb.min.x.max(0) / size..=bb.max.x.min(span.x) / size {
                    let k = &mut indices[y as usize * width + x as usize];
                    if *k == usize::MAX || (cells[*k].p - p).norm_squared() > r2 {
                        continue;
                    }
                    let q = bbox.min + Point::new(x * size, y * size);
                    if (q - p).norm_squared() > r2 {
                        let w = q - a;
                        let d = v.dot(w);
                        if d >= 0. && d <= l2 && (ex * w.x as f64 + ey * w.y as f64).abs() > 1. {
                            continue;
                        }
                    }
                    erased[*k] = true;
                    *k = usize::MAX
                }
            }
        }
    }
}
