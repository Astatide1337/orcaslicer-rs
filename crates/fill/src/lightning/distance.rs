use super::*;
use orca_cxx::MSVC;
#[derive(Clone, Copy)]
struct Cell {
    p: Point,
    d: Coord,
    key: u64,
}
impl Cell {
    fn before(self, b: Self, r: Coord) -> bool {
        if (b.d - self.d).abs() > r { self.d < b.d } else { self.key < b.key }
    }
}
// The comparison is not transitive. Reproduce the insertion runs and merge
// directions of the C++ library instead of relying on a Rust stable sort.
fn insertion(chunk: &mut [Cell], r: Coord) {
    for i in 1..chunk.len() {
        let v = chunk[i];
        let mut j = i;
        if v.before(chunk[0], r) {
            j = 0
        } else {
            while j > 0 && v.before(chunk[j - 1], r) {
                j -= 1
            }
        }
        chunk[j..=i].rotate_right(1)
    }
}
fn sort(cells: &mut [Cell], r: Coord) {
    fn merge(v: &mut [Cell], mid: usize, r: Coord, back: bool, tmp: &mut Vec<Cell>) {
        tmp.clear();
        let (a, b) = v.split_at(mid);
        if back {
            let (mut i, mut j) = (a.len(), b.len());
            while i > 0 && j > 0 {
                if b[j - 1].before(a[i - 1], r) {
                    i -= 1;
                    tmp.push(a[i])
                } else {
                    j -= 1;
                    tmp.push(b[j])
                }
            }
            tmp.extend(a[..i].iter().rev());
            tmp.extend(b[..j].iter().rev());
            tmp.reverse()
        } else {
            let (mut i, mut j) = (0, 0);
            while i < a.len() && j < b.len() {
                if b[j].before(a[i], r) {
                    tmp.push(b[j]);
                    j += 1
                } else {
                    tmp.push(a[i]);
                    i += 1
                }
            }
            tmp.extend_from_slice(&a[i..]);
            tmp.extend_from_slice(&b[j..])
        }
        v.copy_from_slice(tmp)
    }
    /// The last merge of Microsoft's `stable_sort`. It skips what is in place already and then knows the lowest and the
    /// highest element, so it compares other pairs than a plain merge.
    fn finish(v: &mut [Cell], mid: usize, r: Coord) {
        let Some(first) = (0..mid).find(|&i| v[mid].before(v[i], r)) else { return };
        let highest = v[mid - 1];
        let last = (mid + 1..v.len()).rev().find(|&i| v[i].before(highest, r)).unwrap_or(mid) + 1;
        let (left, right) = (v[first..mid].to_vec(), v[mid..last].to_vec());
        let (n, m) = (left.len(), right.len());
        let mut out = Vec::with_capacity(n + m);
        if n == 1 || m == 1 {
            out.extend_from_slice(&right);
            out.extend_from_slice(&left);
        } else if n <= m {
            let (mut i, mut j) = (0, 1);
            out.push(right[0]);
            while i < n - 1 && j < m {
                if right[j].before(left[i], r) {
                    out.push(right[j]);
                    j += 1
                } else {
                    out.push(left[i]);
                    i += 1
                }
            }
            // The highest element goes last.
            out.extend_from_slice(&right[j..]);
            out.extend_from_slice(&left[i..]);
        } else {
            let (mut i, mut j) = (n - 1, m);
            out.push(left[n - 1]);
            while i > 0 && j > 1 {
                if right[j - 1].before(left[i - 1], r) {
                    i -= 1;
                    out.push(left[i])
                } else {
                    j -= 1;
                    out.push(right[j])
                }
            }
            // The lowest element goes first.
            out.extend(left[..i].iter().rev());
            out.extend(right[..j].iter().rev());
            out.reverse()
        }
        v[first..last].copy_from_slice(&out);
    }
    if MSVC && cells.len() <= 32 {
        return insertion(cells, r);
    }
    let run = if MSVC { 32 } else { 7 };
    let mid = cells.len().div_ceil(2);
    let mut tmp = Vec::with_capacity(cells.len());
    let (a, b) = cells.split_at_mut(mid);
    for part in [a, b] {
        for chunk in part.chunks_mut(run) {
            insertion(chunk, r)
        }
        let mut step = run;
        while step < part.len() {
            for block in part.chunks_mut(2 * step) {
                if block.len() > step {
                    merge(block, step, r, false, &mut tmp)
                }
            }
            step *= 2;
        }
    }
    if MSVC {
        return finish(cells, mid, r);
    }
    merge(cells, mid, r, cells.len() % 2 == 1, &mut tmp)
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
        sort(&mut cells, radius);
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
