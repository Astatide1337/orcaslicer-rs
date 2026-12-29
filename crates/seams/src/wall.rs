//! Wall extraction and seam splitting from GCode/SeamPlacer.cpp.
use crate::{Candidate, Paint, Perimeter};
use orca_geometry::{MultiPoint, Point, Polygon, Scale};
use orca_slicer::print::Layer;
use orca_toolpath::{ExtrusionEntity, ExtrusionLoop, ExtrusionRole};

pub struct Wall {
    pub region: Option<usize>,
    pub polygon: Polygon,
    pub hole: Option<bool>,
}
pub fn extract(layer: &Layer, precise: bool) -> Vec<Wall> {
    let mut out = vec![];
    for (region, r) in layer.regions.iter().enumerate() {
        let mut append = |e: &ExtrusionEntity| {
            let mut points = vec![];
            e.collect_points(&mut points);
            if precise {
                points.dedup();
                while points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
            }
            let hole = match e {
                ExtrusionEntity::Loop(l) => Some(l.loop_role & ExtrusionLoop::HOLE != 0),
                _ => None,
            };
            out.push(Wall { region: Some(region), polygon: Polygon::new(points), hole })
        };
        for e in &r.perimeters.entities {
            if let ExtrusionEntity::Collection(c) = e {
                let mut found = false;
                for w in &c.entities {
                    if w.role() == ExtrusionRole::ExternalPerimeter
                        || matches!(w,ExtrusionEntity::Loop(l) if l.inset_idx==0||l.paths.iter().any(|p|p.role==ExtrusionRole::ExternalPerimeter))
                    {
                        append(w);
                        found = true
                    }
                }
                if found {
                    continue;
                }
            }
            append(e)
        }
    }
    if out.is_empty() {
        out.push(Wall { region: None, polygon: Polygon::new(vec![Point::default()]), hole: None });
    }
    out
}

fn xy(p: Point, s: Scale) -> [f64; 2] {
    [s.unscaled(p.x), s.unscaled(p.y)]
}
fn length([x, y]: [f64; 2]) -> f64 {
    (x * x + y * y).sqrt()
}
/// Initial geometry before paint, overhang and visibility are applied.
pub fn candidates(mut polygon: Polygon, z: f32, nozzle: f32, s: Scale) -> Vec<Candidate> {
    let reverse = polygon.set_counter_clockwise(true);
    let pts = polygon.points;
    let n = pts.len();
    if n == 0 {
        return vec![];
    }
    let mut lengths: Vec<_> = pts
        .iter()
        .zip(pts.iter().cycle().skip(1))
        .map(|(&a, &b)| {
            let [x, y] = xy(a, s);
            let [u, v] = xy(b, s);
            length([x - u, y - v]) as f32
        })
        .collect();
    lengths[n - 1] = lengths[n - 1].max(0.1);
    let (mut prev, mut next) = (0, 0);
    let (mut left, mut right) = (0., 0.);
    while left < nozzle {
        prev = (prev + n - 1) % n;
        left += lengths[prev]
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        while left - lengths[prev] > nozzle {
            left -= lengths[prev];
            prev = (prev + 1) % n
        }
        while right < nozzle {
            right += lengths[next];
            next = (next + 1) % n
        }
        let a = pts[i] - pts[prev];
        let b = pts[next] - pts[i];
        let angle = a.cross(b).atan2(a.dot(b)) as f32;
        let [x, y] = xy(pts[i], s);
        out.push(Candidate {
            position: [x as f32, y as f32, z],
            angle: if reverse { -angle } else { angle },
            visibility: 0.,
            overhang: 0.,
            embedded: 0.,
            paint: Paint::Neutral,
            central: false,
        });
        left += lengths[i];
        right -= lengths[i];
    }
    out
}

impl Perimeter<'_> {
    #[allow(clippy::approx_constant)] // Upstream rounds the depth correction to four decimals.
    pub fn split(&self, l: &mut ExtrusionLoop, index: usize, position: [f32; 3], stagger: bool, s: Scale) -> bool {
        let scaled = |x: f32, y: f32| Point::new_scale(s, x.into(), y.into());
        let mut seam = scaled(position[0], position[1]);
        if l.paths.first().is_some_and(|p| p.role == ExtrusionRole::Perimeter) {
            let Some(mut projection) = l.closest_path_and_point(seam, false) else { return false };
            let mut depth = length(xy(seam - projection.2, s)) as f32;
            let c = self.points[index];
            let beta = (c.angle / 2.).cos();
            let delta = position.iter().zip(c.position).map(|(a, b)| (a - b) * (a - b)).sum::<f32>();
            if delta < depth && c.angle < -0.0001 && beta > 0.05 {
                let [x, y, _] = c.position;
                let direction = |i: usize| {
                    let [u, v, _] = self.points[i].position;
                    let dx = x - u;
                    let dy = y - v;
                    let norm = (dx * dx + dy * dy).sqrt();
                    if norm == 0. { [0.; 2] } else { [dx / norm, dy / norm] }
                };
                let n = self.points.len();
                let a = direction((index + n - 1) % n);
                let b = direction((index + 1) % n);
                depth = (1.4142 * f64::from(depth) / f64::from(beta)) as f32;
                let q = scaled(x + depth * ((a[0] + b[0]) * 0.5), y + depth * ((a[1] + b[1]) * 0.5));
                let Some(p) = l.closest_path_and_point(q, false) else { return false };
                projection = p;
            } else {
                depth = (f64::from(depth * beta) / 1.4142) as f32
            }
            let (mut path, mut segment, foot) = projection;
            seam = foot;
            if stagger && l.paths.iter().any(|p| p.length() > 0.) {
                depth = depth.max(l.paths[path].width) % (l.polygon().length() * s.factor()) as f32;
                while depth > 0. {
                    segment += 1;
                    if segment >= l.paths[path].polyline.points.len() {
                        path = (path + 1) % l.paths.len();
                        segment = 0
                    }
                    let next = l.paths[path].polyline.points[segment].xy();
                    let [x, y] = xy(seam, s).map(|x| x as f32);
                    let [u, v] = xy(next, s).map(|x| x as f32);
                    let d = ((x - u) * (x - u) + (y - v) * (y - v)).sqrt();
                    seam = if d > depth { scaled(x + (u - x) * depth / d, y + (v - y) * depth / d) } else { next };
                    depth -= d;
                }
            }
        }
        l.split_at_vertex(seam, s.scale(0.0015)) || l.split_at(seam, true, s.scale(0.001), s)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum ScarfType {
    None,
    External,
    All,
}
pub struct Scarf {
    pub kind: ScarfType,
    pub spiral: bool,
    pub belt: bool,
    pub inner: bool,
    pub conditional: bool,
    pub angle_degrees: f64,
    pub overhang_percent: f64,
}
impl Scarf {
    /// GCode.cpp. The line width is the resolved width for this loop's role.
    pub fn enabled(&self, l: &ExtrusionLoop, layer: usize, nozzle: f64, width: f64, overhang: f32, s: Scale) -> bool {
        let Some(first) = l.paths.first() else { return false };
        (self.kind == ScarfType::All || self.kind == ScarfType::External && l.loop_role & ExtrusionLoop::HOLE == 0)
            && !self.spiral
            && !self.belt
            && layer > 0
            && (first.role == ExtrusionRole::ExternalPerimeter || first.role == ExtrusionRole::Perimeter && self.inner)
            && (!self.conditional
                || l.is_smooth(self.angle_degrees * std::f64::consts::PI / 180., nozzle, s)
                    && (self.overhang_percent <= 0.
                        || f64::from(overhang) < self.overhang_percent * f64::from(0.01f32) * width))
    }
}

/// Query the previous layer for support, and the current layer for buried walls.
pub(crate) fn measure(walls: &mut [crate::placer::Seam], layer: &Layer, previous: Option<&Layer>, s: Scale) {
    use orca_geometry::{AabbTreeLines, Linef};
    let lines = |l: &Layer| {
        l.lslices
            .iter()
            .flat_map(|e| e.lines())
            .map(|line| Linef { a: xy(line.a, s), b: xy(line.b, s) })
            .collect::<Vec<_>>()
    };
    let prev = previous.map(lines);
    let prev = prev.as_deref().map(AabbTreeLines::new);
    let current =
        (layer.regions.iter().filter(|r| !r.perimeters.entities.is_empty()).count() > 1).then(|| lines(layer));
    let current = current.as_deref().map(AabbTreeLines::new);
    for wall in walls {
        let width = wall.width;
        let points = &mut wall.points;
        let unsupported = &mut wall.unsupported;
        unsupported.resize(points.len(), 0.);
        for (i, c) in points.iter_mut().enumerate() {
            let [x, y, _] = c.position;
            let q = [f64::from(x), f64::from(y)];
            if let Some(tree) = &prev {
                let d = tree.distance_from_lines(q, true).0;
                // SeamPlacer takes the tangent of the float threshold before multiplying by layer height.
                let angle = 45. * std::f32::consts::PI / 180.;
                c.overhang = ((d + f64::from(0.65 * width) - f64::from(angle.tan()) * layer.height) as f32).max(0.);
                unsupported[i] = (d + f64::from(0.4 * width)) as f32;
            }
            if let Some(tree) = &current {
                c.embedded = (tree.distance_from_lines(q, true).0 + f64::from(0.65 * width)) as f32
            }
        }
    }
}
