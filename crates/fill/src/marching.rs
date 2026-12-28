//! MarchingSquares.hpp. Corners are ordered top left, bottom left,
//! bottom right, top right. An exit edge crosses from outside to inside.
use super::*;
use std::f32::consts::TAU;

fn contours(bb: BoundingBox, s: Scale, value: impl Fn(f64, f64) -> f32) -> Vec<Polyline> {
    raster(bb, s, None, value)
}
pub(super) fn raster(bb: BoundingBox, s: Scale, level: Option<f32>, value: impl Fn(f64, f64) -> f32) -> Vec<Polyline> {
    let (window, unit) = if level.is_some() { (10, s.scaled_f32(0.05)) } else { (100, s.scaled_f32(0.004)) };
    let iso = level.unwrap_or(0.);
    let size = bb.size();
    let (w, h) = (size.x / unit, size.y / unit);
    if w == 0 || h == 0 {
        return vec![];
    }
    let width = 2 + (w / window) as usize;
    let height = 2 + (h / window) as usize;
    let point = |x, y| Point::new(bb.min.x + x * unit, bb.min.y + y * unit);
    let eval = |x, y| {
        let pt = point(x, y);
        value(s.unscaled(pt.x), s.unscaled(pt.y))
    };
    let mut tags = vec![0u8; width * (height + 1) + 1];
    for row in 1..height {
        let y = (row as Coord - 1) * window;
        for col in 1..width {
            let x = (col as Coord - 1) * window;
            if x < w && y < h {
                tags[row * width + col] = u8::from(eval(x, y) > iso)
            }
        }
    }
    let mut dirs = vec![0u8; width * height];
    for i in 0..width * height {
        let a = tags[i];
        let b = tags[i + width];
        let c = tags.get(i + width + 1).copied().unwrap_or(0);
        let d = tags[i + 1];
        let mask = a | (b << 1) | (c << 2) | (d << 3);
        dirs[i] = !mask & ((mask >> 1) | ((mask & 1) << 3))
    }
    let mut out = vec![];
    for start in 0..dirs.len() {
        while dirs[start] != 0 {
            let mut idx = start;
            let mut prev = 15;
            let mut pts = vec![];
            loop {
                let dir = match dirs[idx] {
                    5 => {
                        if prev == 8 {
                            1
                        } else {
                            4
                        }
                    }
                    10 => {
                        if prev == 4 {
                            8
                        } else {
                            2
                        }
                    }
                    d => d,
                };
                dirs[idx] &= !dir;
                let x = ((idx % width) as Coord - 1) * window;
                let y = ((idx / width) as Coord - 1) * window;
                let (x, y, dx, dy) = match dir {
                    1 => (x, y, 0, 1),
                    2 => (x, y + window, 1, 0),
                    4 => (x + window, y + window, 0, -1),
                    8 => (x + window, y, -1, 0),
                    _ => unreachable!(),
                };
                let end_x = (x + dx * (window + 1)).clamp(0, w);
                let end_y = (y + dy * (window + 1)).clamp(0, h);
                let mut x = x.clamp(0, w - 1);
                let mut y = y.clamp(0, h - 1);
                let mut n = dx * (end_x - x) + dy * (end_y - y);
                while n > 0 {
                    let mid = n / 2;
                    if eval(x + dx * mid, y + dy * mid) < iso {
                        x += dx * (mid + 1);
                        y += dy * (mid + 1);
                        n -= mid + 1
                    } else {
                        n = mid
                    }
                }
                pts.push(point(x + Coord::from(dx < 0), y + Coord::from(dy < 0)));
                idx = match dir {
                    1 => idx - 1,
                    2 => idx + width,
                    4 => idx + 1,
                    8 => idx - width,
                    _ => unreachable!(),
                };
                if idx == start {
                    break;
                }
                prev = dir;
            }
            if pts.len() > 1 {
                if level.is_none() {
                    pts.push(pts[0]);
                }
                let mut line = Polyline::new(pts);
                if level.is_none() {
                    line.simplify(s.scale(0.04));
                }
                out.push(line)
            }
        }
    }
    out
}
impl Fill {
    pub fn tpms_fk(&self, surface: &ExPolygon, params: FillParams, angle: f32, z: f64, origin: Point) -> Vec<Polyline> {
        self.implicit(self.regions(surface), params, angle, z, origin, None)
    }
    pub fn gyroid_optimized(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        angle: f32,
        z: f64,
        origin: Point,
        height: f64,
    ) -> Vec<Polyline> {
        self.implicit(self.regions(surface), params, angle, z, origin, Some(height))
    }
    pub(super) fn implicit(
        &self,
        regions: Vec<ExPolygon>,
        params: FillParams,
        angle: f32,
        z: f64,
        origin: Point,
        gyroid: Option<f64>,
    ) -> Vec<Polyline> {
        let s = self.scale;
        let angle = ((angle as f64 - 90. * std::f64::consts::PI / 360.) as f32) as f64;
        let m = params.multiline as f64;
        let mut out = vec![];
        let zero = Point::new(0, 0);
        for mut region in regions {
            region.translate(-origin);
            if angle.abs() >= EPSILON {
                region.rotate(-angle, zero)
            }
            let mut bb = region.extents();
            let mut paths = if let Some(height) = gyroid {
                bb.offset(s.scale(self.spacing * m));
                let cell = s.scaled_f32(0.4);
                bb.offset(cell as f64);
                bb.merge(Point::new(align_to_grid(bb.min.x, cell, 0), align_to_grid(bb.min.y, cell, 0)));
                let density = params.density as f64 * 2.44 / m;
                let lh = if height > 0. { height } else { self.spacing };
                let correction = 1. / (1. + lh / (self.spacing * m)).sqrt();
                let omega = ((1. / density.max(0.1)).sqrt() * correction).clamp(1., 2.) as f32;
                let period = TAU * self.spacing as f32 / (density as f32).max(0.001);
                let f = TAU / period.max(0.001);
                let (sz, cz) = (omega * f * z as f32).sin_cos();
                contours(bb, s, |x, y| {
                    let (sx, cx) = (f * x as f32).sin_cos();
                    let (sy, cy) = (f * y as f32).sin_cos();
                    sx * cy + sy * cz + sz * cx
                })
            } else {
                bb.offset(s.scale((m + 1.) * self.spacing));
                let period = (4.18f32 as f64 * self.spacing * m / params.density.min(0.9) as f64) as f32;
                let f = (TAU / period) as f64;
                let z = (f * z) as f32;
                let (sz, cz) = z.sin_cos();
                let c2z = (2. * z).cos();
                contours(bb, s, |x, y| {
                    let x = (f * x) as f32;
                    let y = (f * y) as f32;
                    (2. * x).cos() * y.sin() * cz + (2. * y).cos() * sz * x.cos() + c2z * x.sin() * y.cos()
                })
            };
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, s);
            let mut paths = intersection_pl(&paths, &region);
            join_close_ends(&mut paths, s.scaled_epsilon(), true, s);
            paths.retain(|p| p.length() >= s.scale(0.8 * self.spacing));
            let mut paths = if gyroid.is_some() {
                self.chain_or_connect(paths, &region, params)
            } else {
                self.connect_infill(paths, &region, params)
            };
            if angle.abs() >= EPSILON {
                for p in &mut paths {
                    p.rotate(angle, zero)
                }
            }
            for p in &mut paths {
                p.translate(origin)
            }
            out.extend(paths)
        }
        out
    }
}
