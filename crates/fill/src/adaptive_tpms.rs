//! Density shells, smooth blending and radial TPMS warping.
use super::*;
use orca_config::enums::{AdaptiveInfillGradient as Gradient, AdaptiveInfillMode as Mode};
use std::f64::consts::{PI, TAU};
#[derive(Clone, Copy, PartialEq)]
pub enum Equation {
    SchwarzD,
    Gyroid,
    FischerKoch,
}
impl Equation {
    fn eval(self, x: f32, y: f32, z: f32) -> f32 {
        let (sx, cx) = x.sin_cos();
        let (sy, cy) = y.sin_cos();
        let (sz, cz) = z.sin_cos();
        match self {
            Self::SchwarzD => sx * sy * sz - cx * cy * cz,
            Self::Gyroid => sx * cy + sy * cz + sz * cx,
            Self::FischerKoch => (2. * x).cos() * sy * cz + (2. * y).cos() * sz * cx + (2. * z).cos() * sx * cy,
        }
    }
}
pub struct AdaptiveTpms<'a> {
    pub field: &'a AdaptiveInfillField,
    pub equation: Equation,
    pub origin: Point,
    pub angle: f32,
    pub z: f64,
    pub height: f64,
    pub interior: f32,
    pub gradient: Gradient,
}
struct Levels {
    ratio: f64,
    count: usize,
    gradient: Gradient,
}
impl Levels {
    fn new(ratio: f64, step: f64, gradient: Gradient) -> Self {
        Self { ratio, count: ((ratio.ln().abs() / step.ln()) - EPSILON).ceil() as usize, gradient }
    }
    fn target(&self, d: f64) -> f64 {
        match self.gradient {
            Gradient::Quadratic => 1. + (self.ratio - 1.) * d * d,
            Gradient::Exponential => self.ratio.powf(d),
            _ => 1. + (self.ratio - 1.) * d,
        }
    }
    fn scale(&self, k: usize) -> f64 {
        if self.count == 0 { 1. } else { self.ratio.powf(k as f64 / self.count as f64) }
    }
    fn level(&self, d: f64) -> f64 {
        if self.count == 0 { 0. } else { self.count as f64 * self.target(d).ln() / self.ratio.ln() }
    }
    fn radial(&self, dim: i32) -> impl Fn(f64) -> f64 {
        let mut values = [0.; 257];
        values[0] = self.target(1.);
        let mut volume = 0.;
        for (i, v) in values.iter_mut().enumerate().skip(1) {
            let a = (i - 1) as f64 / 256.;
            let b = i as f64 / 256.;
            volume += (b.powi(dim) - a.powi(dim)) * self.target(1. - 0.5 * (a + b));
            *v = volume / b.powi(dim)
        }
        move |t: f64| {
            if t >= 1. {
                let v = t.powf(dim as f64);
                return (values[256] + v - 1.) / v;
            }
            let x = t * 256.;
            let i = (x as usize).min(255);
            values[i] + (values[i + 1] - values[i]) * (x - i as f64)
        }
    }
}
fn bounds(mut b: BoundingBox, cell: Coord) -> BoundingBox {
    b.offset(cell as f64);
    b.merge(Point::new(align_to_grid(b.min.x, cell, 0), align_to_grid(b.min.y, cell, 0)));
    b
}
impl AdaptiveTpms<'_> {
    fn shells(&self, region: ExPolygon, density: f32, s: Scale) -> Vec<(f32, Vec<ExPolygon>)> {
        let levels = Levels::new((self.interior / density) as f64, 1.5, self.gradient);
        if levels.count == 0 {
            return vec![(density, vec![region])];
        }
        let bb = bounds(region.extents(), s.scaled_f32(0.5));
        let mut rest = vec![region];
        let mut shells = vec![];
        let z = self.z - 0.5 * self.height;
        for k in 0..levels.count {
            if rest.is_empty() {
                break;
            }
            let deeper: Vec<_> =
                marching::raster(bb, s, Some(k as f32 + 0.5), |x, y| levels.level(self.field.depth([x, y, z])) as f32)
                    .into_iter()
                    .map(|p| Polygon::new(p.points))
                    .collect();
            let inner = intersection_ex(&union_ex(&deeper), &rest);
            shells.push(((density as f64 * levels.scale(k)) as f32, diff_ex(&rest, &inner)));
            rest = inner;
        }
        if !rest.is_empty() {
            shells.push((self.interior, rest))
        }
        shells
    }
}
impl Fill {
    pub fn adaptive_tpms(&self, surface: &ExPolygon, params: FillParams, layer: AdaptiveTpms<'_>) -> Vec<Polyline> {
        let s = self.scale;
        let angle = (layer.angle as f64 - 90. * PI / 360.) as f32;
        let (sin, cos) = angle.sin_cos();
        let (sin, cos) = (sin as f64, cos as f64);
        let eq = layer.equation;
        let field = layer.field;
        let zero = Point::new(0, 0);
        let m = params.multiline as f64;
        let frequency = |d: f32| match eq {
            Equation::SchwarzD => d as f64 * 2.1 / (m * self.spacing),
            Equation::Gyroid => d as f64 * 2.44 / (m * self.spacing),
            Equation::FischerKoch => TAU / (4.18f32 as f64 * self.spacing * m / d.min(0.9) as f64),
        };
        let (outer, inner) = (frequency(params.density), frequency(layer.interior));
        let levels = Levels::new((inner / outer).max(0.001), 2.5, layer.gradient);
        let radial = levels.radial(if field.axis.is_some() { 2 } else { 3 });
        let z = layer.z - 0.5 * layer.height;
        let mut out = vec![];
        for mut region in self.regions(surface) {
            region.translate(-layer.origin);
            if field.mode == Mode::SteppedShells {
                for (density, parts) in layer.shells(region, params.density, s) {
                    let p = FillParams { density, ..params };
                    let sub = offset_ex(&parts, -(s.scale(0.5 * self.spacing) as f32), Join::MITER);
                    out.extend(match eq {
                        Equation::SchwarzD => self.tpms_d_regions(sub, p, layer.angle, layer.z, zero),
                        Equation::Gyroid => self.gyroid_regions(sub, p, layer.angle, layer.z, zero),
                        Equation::FischerKoch => self.implicit(sub, p, layer.angle, layer.z, zero, None),
                    })
                }
                continue;
            }
            if (angle as f64).abs() >= EPSILON {
                region.rotate(-f64::from(angle), zero)
            }
            let mut bb = region.extents();
            bb.offset(s.scale((m + if eq == Equation::Gyroid { 0. } else { 1. }) * self.spacing));
            let bb = bounds(bb, s.scaled_f32(0.4));
            let mut paths = marching::raster(bb, s, None, |x, y| {
                let obj = [cos * x - sin * y, sin * x + cos * y, z];
                if field.mode == Mode::SmoothBlend {
                    let lattice = |k| {
                        let f = outer * levels.scale(k);
                        eq.eval((f * x) as f32, (f * y) as f32, (f * z) as f32)
                    };
                    if levels.count == 0 {
                        return lattice(0);
                    }
                    let c = levels.level(field.depth(obj)).clamp(0., levels.count as f64);
                    let k = (c as usize).min(levels.count - 1);
                    let u = c - k as f64;
                    let w = u * u * (3. - 2. * u);
                    return ((1. - w) * lattice(k) as f64 + w * lattice(k + 1) as f64) as f32;
                }
                let mut value = 0.;
                field.radials(obj, |center, t, weight| {
                    let f = outer * radial(t);
                    let mut q: Vec3d = std::array::from_fn(|i| f * (obj[i] - center[i]));
                    if let Some(i) = field.axis {
                        q[i] = inner * obj[i]
                    }
                    value += weight
                        * eq.eval((cos * q[0] + sin * q[1]) as f32, (cos * q[1] - sin * q[0]) as f32, q[2] as f32)
                });
                value
            });
            paths.retain(|p| p.length() >= s.scaled(TAU * self.spacing) as f64);
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, s);
            let mut paths = intersection_pl(&paths, &region);
            join_close_ends(&mut paths, s.scaled_epsilon(), true, s);
            paths.retain(|p| p.length() >= s.scale(0.8 * self.spacing));
            let mut paths = if eq == Equation::FischerKoch {
                self.connect_infill(paths, &region, params)
            } else {
                self.chain_or_connect(paths, &region, params)
            };
            if (angle as f64).abs() >= EPSILON {
                for line in &mut paths {
                    line.rotate(angle as f64, zero)
                }
            }
            out.extend(paths);
        }
        for p in &mut out {
            p.translate(layer.origin)
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FieldSlice;

    // tests/libslic3r/test_adaptive_infill_field.cpp: stepped shells.
    #[test]
    fn stepped_shells_split_a_layer_by_depth_from_the_surface_inwards() {
        let s = Scale::Standard;
        let at = |x, y| Point::new_scale(s, x, y);
        let outline = Polygon::new(vec![at(0., 0.), at(40., 0.), at(40., 40.), at(0., 40.)]);
        let square = ExPolygon { contour: outline, holes: vec![] };
        let regions = [square.clone()];
        let slices: Vec<_> = (0..200)
            .map(f64::from)
            .map(|i| FieldSlice { bottom: 0.2 * i, top: 0.2 * (i + 1.), regions: &regions })
            .collect();
        let field = AdaptiveInfillField::new(&slices, square.extents(), Mode::SteppedShells, s);
        let layer = AdaptiveTpms {
            field: &field,
            equation: Equation::Gyroid,
            origin: Point::new(0, 0),
            angle: 0.,
            z: 20.,
            height: 0.,
            interior: 0.05,
            gradient: Gradient::Linear,
        };
        let shells = layer.shells(square.clone(), 0.2, s);
        assert_eq!(shells.len(), 5);
        assert!((shells[0].0 - 0.2).abs() <= 1e-6);
        assert!((shells[4].0 - 0.05).abs() <= 1e-6);
        assert!(shells.windows(2).all(|w| w[1].0 < w[0].0));
        let area: f64 = shells.iter().flat_map(|(_, parts)| parts).map(ExPolygon::area).sum();
        assert!((area / square.area() - 1.).abs() <= 0.01);
        assert!(shells[4].1.iter().any(|e| e.contains(at(20., 20.), true)));
    }
}
