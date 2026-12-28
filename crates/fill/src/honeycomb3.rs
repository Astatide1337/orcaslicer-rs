//! Fill3DHoneycomb.cpp, horizontal slices of truncated octahedra.
use super::*;
use std::f64::consts::SQRT_2;
#[derive(Clone, Copy, Debug)]
pub struct HoneycombLayer {
    pub z: f64,
    pub height: f64,
    pub thickness_layers: usize,
    pub complete_top: bool,
}
fn sign(x: f64) -> f64 {
    if x == 0. { 0. } else { x.signum() }
}
fn triangle(pos: f64, g: f64) -> f64 {
    let t = (pos / (g * 2.) + 0.25) as f32;
    let t = (t - t.trunc()) as f64;
    (1. - (t * 8. - 4.).abs()) * (g / 4.) + g / 4.
}
fn cycle(z: f64, g: f64) -> f64 {
    (z + g / 2.) % (g * 2.) / (g * 2.)
}
fn oriented(vertical: bool, x: f64, y: f64) -> Point {
    if vertical { Point::rounded(x, y) } else { Point::rounded(y, x) }
}
struct Grid {
    size: Point,
    g: f64,
    spacing: f64,
    count: i32,
    z: f64,
    last: f64,
    layers: usize,
}
impl Grid {
    fn paths(&self) -> Vec<Polyline> {
        let Self { size, g, spacing, count, z, last, layers } = *self;
        let phase = cycle(z, g);
        let vertical = phase < 0.5;
        let flip = sign(phase % 0.5 - 0.25);
        let cap = triangle(z, g) / 2.;
        let t = cap.abs() / g;
        let critical = [g * t, g * (1. - t), g * (1. + t), g * (2. - t)];
        let offsets = critical.map(|x| {
            let y = triangle(x, g);
            if y.abs() > cap.abs() { sign(y) * cap } else { y * sign(cap) }
        });
        let extent = |v: Coord| ((v as f64 - EPSILON) / g).ceil() * g;
        let (w, h) = if vertical { (extent(size.x), extent(size.y)) } else { (extent(size.y), extent(size.x)) };
        let adjust = |i: i32| (i as f64 - (count - 1) as f64 / 2.) * spacing;
        let axis = if vertical { 1. } else { -1. };
        let mut lines = vec![];
        let mut x = 0.;
        let mut dir = -1.;
        while x < w {
            for i in 0..count {
                let shift = adjust(i);
                let diag = shift * (SQRT_2 - 1.);
                let mut pts = vec![oriented(vertical, diag, 0.)];
                let mut y = 0.;
                let mut base = 0;
                while y < h {
                    for k in base..base + 2 {
                        let side = if k == 1 || k == 2 { 1. } else { -1. };
                        let pos = y - base as f64 * g / 2. + critical[k];
                        pts.push(oriented(vertical, offsets[k] * dir, pos + side * diag * dir * flip * axis));
                    }
                    y += g;
                    base = (base + 2) % 4;
                }
                pts.push(oriented(vertical, diag, h));
                if lines.len() % 2 == 1 {
                    pts.reverse()
                }
                let mut p = Polyline::new(pts);
                p.translate(oriented(vertical, x + shift, 0.));
                lines.push(p)
            }
            dir *= -1.;
            x += g;
        }
        // Separate end connectors are emitted after all zigzags.
        for i in 0..count {
            let shift = adjust(i);
            let diag = shift * SQRT_2;
            let connector = |sign: f64| {
                let mut pts = vec![oriented(vertical, -diag, shift * sign)];
                for k in 0..2 {
                    let d = (2. * k as f64 - 1.) * (SQRT_2 - 1.) * shift;
                    pts.push(oriented(vertical, critical[k] + d, -sign * offsets[k].abs()));
                }
                pts.push(oriented(vertical, g + diag, shift * sign));
                Polyline::new(pts)
            };
            let (start, end) = (connector(1.), connector(-1.));
            let mut x = if (flip > 0.) == vertical { 0. } else { g };
            while x < w - EPSILON {
                let (mut a, mut b) = (start.clone(), end.clone());
                a.translate(oriented(vertical, x, -shift));
                b.translate(oriented(vertical, x, h + shift));
                lines.extend([a, b]);
                x += g * 2.;
            }
        }
        if vertical != (cycle(last, g) < 0.5) {
            let height = (z - last) / (count as usize * layers) as f64;
            let mut distance = 0;
            let mut check = z;
            while check >= last + EPSILON && vertical == (cycle(check, g) < 0.5) {
                distance += 1;
                check -= height * layers as f64;
            }
            self.tops(&mut lines, vertical, distance, offsets[0].abs());
        }
        lines
    }
    fn tops(&self, lines: &mut Vec<Polyline>, vertical: bool, distance: usize, offset: f64) {
        let g = self.g;
        let s = self.spacing;
        let count = self.count as f64;
        let top = g / 2. - offset;
        let (mut l0, mut l1) = (g * 0.5 - top, g * 0.5 + top);
        let extra = if distance == 0 && self.count == 1 {
            s
        } else if self.count > 1 {
            s * count * ((SQRT_2 - 1.) / 2.)
        } else {
            0.
        };
        l0 -= extra;
        l1 += extra;
        let (mut p0, mut p1) = (g * 0.5 - top + s * count / 2. + s / 2., g * 0.5 + top - s * count / 2. - s / 2.);
        if distance.is_multiple_of(2) {
            std::mem::swap(&mut l0, &mut p0);
            std::mem::swap(&mut l1, &mut p1)
        }
        let n = ((p1 - p0) / (s / SQRT_2)).floor();
        if n <= 0. {
            return;
        }
        let s = (p1 - p0) / n;
        let along_y = vertical == (distance % 2 == 1);
        let (w, h) = (self.size.x as f64, self.size.y as f64);
        let mut x = count;
        let mut odd = false;
        while x <= w {
            let mut y = count;
            let mut rev = odd;
            while y <= h {
                if rev != vertical {
                    let (a, b, u, v) = if along_y { (x, y, w, h) } else { (y, x, h, w) };
                    let mut pts = vec![];
                    if b < v - s * count * 1.5 {
                        let end_p = (u - count * (s + 1.) / 2.).min(a + p1) - a;
                        let end_l = (v - count * (s + 1.) / 2.).min(b + l1) - b;
                        let mut t = p0;
                        let mut backwards = rev;
                        while t < end_p + EPSILON {
                            let ends = if backwards { [end_l, l0] } else { [l0, end_l] };
                            pts.extend(ends.map(|l| oriented(along_y, a + t, b + l)));
                            backwards = !backwards;
                            t += s;
                        }
                    }
                    lines.push(Polyline::new(pts))
                }
                y += g;
                rev = !rev;
            }
            x += g;
            odd = !odd;
        }
    }
}

impl Fill {
    pub fn honeycomb_3d_unanchored(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        angle: f32,
        layer: HoneycombLayer,
        origin: Point,
    ) -> Vec<Polyline> {
        if params.density <= 0. || layer.height <= 0. || params.multiline <= 0 {
            return vec![];
        }
        let angle = angle as f64;
        let spacing = self.scale.scale(self.spacing);
        let layers = layer.thickness_layers.max(1);
        let count = params.multiline;
        let density = params.density as f64;
        let mut z_scale = SQRT_2;
        let mut g = spacing * ((z_scale + 1.) / 2.) * count as f64 / density;
        let height = self.scale.scale(layer.height);
        if density > 0.42 || ((g * 2.) / (z_scale * height) + 0.05).floor() < 2. {
            g = spacing * 1.1 * count as f64 / density;
            z_scale = (g * 2.) / (2. * height);
        }
        let module = (g * 2.).round() as Coord;
        let start = g / 2. + self.scale.scale(layer.height / 2.);
        let z = self.scale.scale(layer.z) * z_scale + start;
        let last = if layer.complete_top {
            self.scale.scale(layer.z - layer.height * count as f64 * layers as f64) * z_scale + start
        } else {
            z
        };
        let mut out = vec![];
        for mut region in self.regions(surface) {
            region.translate(-origin);
            if angle.abs() >= EPSILON {
                region.rotate(-angle, Point::new(0, 0))
            }
            let mut bb = region.extents();
            bb.offset((5. * spacing).trunc());
            bb.merge(Point::new(align_to_grid(bb.min.x, module, 0), align_to_grid(bb.min.y, module, 0)));
            let mut paths = Grid { size: bb.size(), g, spacing, count, z, last, layers }.paths();
            for p in &mut paths {
                p.translate(bb.min);
                smooth_corners(
                    &mut p.points,
                    false,
                    params.smooth_factor,
                    self.scale.scale(params.resolution.max(0.005)),
                    0.,
                    |_, _| true,
                );
            }
            let mut paths = intersection_pl(&paths, &region);
            paths.retain(|l| l.length() >= self.scale.scale(0.8 * self.spacing));
            if paths.len() > 1 {
                paths = chain_polylines(paths, None, self.scale)
            }
            for mut p in paths {
                if angle.abs() >= EPSILON {
                    p.rotate(angle, Point::new(0, 0))
                }
                p.translate(origin);
                out.push(p)
            }
        }
        out
    }
}
