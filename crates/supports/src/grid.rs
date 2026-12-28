//! SupportGridPattern in SupportMaterial.cpp.
use crate::SupportParameters;
use orca_geometry::*;

/// AGG rasterizer_cells_aa splits an edge into scanlines and each scanline
/// into cells. At each boundary it rounds the interpolated coordinate down.
fn split(a: i64, b: i64, u: i64, v: i64, mut visit: impl FnMut(i64, i64, i64, i64, i64)) {
    let mut cell = a >> 8;
    let end = b >> 8;
    let step = (b - a).signum();
    let mut x = a;
    let mut y = u;
    while cell != end {
        let border = (cell + i64::from(step > 0)) * 256;
        let next = u + ((border - a).abs() * (v - u)).div_euclid((b - a).abs());
        visit(cell, x - cell * 256, border - cell * 256, y, next);
        x = border;
        y = next;
        cell += step;
    }
    visit(cell, x - cell * 256, b - cell * 256, y, v);
}

struct Raster {
    origin: Point,
    pixel: f64,
    w: usize,
    h: usize,
}

impl Raster {
    fn draw(&self, paths: &[Polygon]) -> Vec<bool> {
        let mut cells = vec![(0i64, 0i64); self.w * self.h];
        let convert = |p: Point| {
            let p = p - self.origin;
            Point::rounded(p.x as f64 / self.pixel * 256., p.y as f64 / self.pixel * 256.)
        };
        for path in paths {
            let Some(&last) = path.points.last() else {
                continue;
            };
            let mut a = convert(last);
            for &point in &path.points {
                let b = convert(point);
                split(a.y, b.y, a.x, b.x, |row, y0, y1, x0, x1| {
                    if row < 0 || row >= self.h as i64 || y0 == y1 {
                        return;
                    }
                    split(x0, x1, y0, y1, |col, left, right, lo, hi| {
                        if col >= self.w as i64 {
                            return;
                        }
                        let c = &mut cells[row as usize * self.w + col.max(0) as usize];
                        c.0 += hi - lo;
                        if col >= 0 {
                            c.1 += (left + right) * (hi - lo);
                        }
                    });
                });
                a = b;
            }
        }
        let mut filled = Vec::with_capacity(cells.len());
        for row in cells.chunks_exact(self.w) {
            let mut cover = 0;
            for &(delta, area) in row {
                cover += delta;
                filled.push(((cover * 512 - area) >> 9) != 0);
            }
        }
        filled
    }
    fn seed(&self, data: &mut [bool], trim: &[bool], size: usize) {
        let w = self.w;
        let mut mask = vec![false; data.len()];
        for y in 1..self.h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                mask[i] = [i - w, i, i + w].iter().all(|&j| trim[j - 1] && trim[j] && trim[j + 1]);
            }
        }
        for y in (1..self.h - 1).step_by(size) {
            for x in (1..w - 1).step_by(size) {
                let mut spread = |a: usize, b: usize| {
                    if data[b] && !mask[a] && !mask[b] {
                        data[a] = true;
                    }
                };
                for (row, up) in (0..size).map(|r| (r, false)).chain((0..size - 1).rev().map(|r| (r, true))) {
                    let i = (y + row) * w + x;
                    if up || row > 0 {
                        for j in i..i + size {
                            spread(j, if up { j + w } else { j - w });
                        }
                    }
                    for j in i + 1..i + size {
                        spread(j, j - 1);
                    }
                    for j in (i..i + size - 1).rev() {
                        spread(j, j + 1);
                    }
                }
            }
        }
    }
}

pub(crate) struct Grid {
    raster: Raster,
    cells: Vec<bool>,
    source: Vec<Polygon>,
    trim: Vec<Polygon>,
    angle: f64,
}
fn rotate(paths: &mut [Polygon], angle: f64) {
    if angle != 0. {
        for p in paths {
            p.rotate(angle, Point::default());
        }
    }
}
impl Grid {
    pub fn new(q: &SupportParameters, mut source: Vec<Polygon>, mut trim: Vec<Polygon>) -> Self {
        let angle = q.grid_angle;
        rotate(&mut source, -angle);
        rotate(&mut trim, -angle);
        let resolution = Scale::Standard.scaled(q.spacing);
        let mut bounds = source.extents();
        bounds.offset(20.);
        bounds.align_to_grid(resolution);
        let width = Scale::Standard.scaled(q.base.spacing as f64);
        let size = (resolution / (width + 100)).clamp(1, 8) as usize;
        let pixel = ((width + 21) as f64).max(resolution as f64 / size as f64);
        bounds.offset(pixel);
        let dimension = |len: i64| ((len as f64 / pixel).ceil() as usize).saturating_sub(2).div_ceil(size) * size + 2;
        let raster = Raster { origin: bounds.min, pixel, w: dimension(bounds.size().x), h: dimension(bounds.size().y) };
        let mut cells = raster.draw(&source);
        raster.seed(&mut cells, &raster.draw(&trim), size);
        Self { raster, cells, source, trim, angle }
    }
    pub fn extract(&self, delta: i64, fill: bool) -> Vec<Polygon> {
        let r = &self.raster;
        let contours = EdgeGrid::cell_contours(self.cells.clone(), r.w - 2, r.h - 2, delta, fill, |p| {
            r.origin + (p + Point::new(1, 1)).mul_trunc(r.pixel)
        });
        let islands = diff_ex(&contours, &self.trim);
        let src = if delta > 0 { union_ex(&self.source) } else { intersection_ex(&self.source, &islands) };
        let mut samples = vec![];
        for e in src {
            if let Some(p) =
                offset(std::slice::from_ref(&e), -20., Join::MITER).into_iter().find(|p| !p.points.is_empty())
            {
                let n = p.points.len();
                samples.extend(p.points.into_iter().step_by(n / n.min(4)));
            }
        }
        samples.sort_unstable();
        let mut out = vec![];
        for island in islands {
            let bounds = island.extents();
            let first = samples.partition_point(|p| p.x < bounds.min.x);
            let inside = samples[first..].iter().take_while(|p| p.x <= bounds.max.x).any(|&p| {
                let mut hit = false;
                for poly in island.contours() {
                    let mut b = *poly.points.last().unwrap();
                    for &a in &poly.points {
                        if (a.y > p.y) != (b.y > p.y)
                            && (p.x as f64) < a.x as f64 + (b.x - a.x) as f64 * (p.y - a.y) as f64 / (b.y - a.y) as f64
                        {
                            hit = !hit;
                        }
                        b = a;
                    }
                }
                hit
            });
            if inside {
                out.push(island.contour);
                out.extend(island.holes);
            }
        }
        rotate(&mut out, self.angle);
        out
    }
}
