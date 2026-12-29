//! GCode/ExclusionVolumeTravelAvoidance.cpp. All paths here are in emitted XY
//! coordinates before the writer subtracts the plate offset.
use orca_geometry::{BoundingBox, ExPolygon, Join, Point, Polygon, offset_ex, union_ex};
use orca_slicer::print::PrintSettings;
use std::collections::HashMap;

const EPS: f64 = 1e-9;

struct Hit {
    t: f64,
    point: Point,
    edge: usize,
}

fn interpolate(a: Point, b: Point, t: f64) -> Point {
    let d = b - a;
    Point::new((a.x as f64 + t * d.x as f64) as i64, (a.y as f64 + t * d.y as f64) as i64)
}

fn crossings(a: Point, b: Point, contour: &Polygon) -> Vec<Hit> {
    let cross = |p: Point, q: Point| p.x as f64 * q.y as f64 - p.y as f64 * q.x as f64;
    let mut hits = Vec::<Hit>::new();
    let r = b - a;
    for (edge, &c) in contour.points.iter().enumerate() {
        let s = contour.points[(edge + 1) % contour.points.len()] - c;
        let den = cross(r, s);
        if den.abs() < EPS {
            continue;
        }
        let (t, u) = (cross(c - a, s) / den, cross(c - a, r) / den);
        let range = -EPS..=1. + EPS;
        if range.contains(&t) && range.contains(&u) {
            let t = t.clamp(0., 1.);
            if !hits.iter().any(|h| (h.t - t).abs() < EPS) {
                hits.push(Hit { t, point: interpolate(a, b, t), edge });
            }
        }
    }
    hits.sort_by(|a, b| a.t.total_cmp(&b.t));
    hits
}

fn intervals(a: Point, b: Point, areas: &[ExPolygon]) -> impl Iterator<Item = (f64, Point)> {
    let mut params = vec![0_f64, 1.];
    for contour in areas.iter().flat_map(ExPolygon::contours) {
        for hit in crossings(a, b, contour) {
            if !params.iter().any(|&t| (t - hit.t).abs() < EPS) {
                params.push(hit.t);
            }
        }
    }
    params.sort_by(f64::total_cmp);
    (1..params.len()).map(move |i| (params[i - 1], interpolate(a, b, 0.5 * (params[i - 1] + params[i]))))
}

struct Area<'a> {
    polygons: &'a [ExPolygon],
    epsilon: f64,
}
impl Area<'_> {
    fn interior(&self, p: Point) -> bool {
        self.polygons.iter().any(|e| e.contains(p, false))
            && !self.polygons.iter().any(|e| e.on_boundary(p, self.epsilon))
    }
    fn entry(&self, a: Point, b: Point) -> Option<f64> {
        if self.interior(a) {
            return Some(0.);
        }
        intervals(a, b, self.polygons)
            .find(|&(_, p)| self.interior(p))
            .map(|(t, _)| t)
            .or_else(|| self.interior(b).then_some(1.))
    }
    fn clear(&self, path: &[Point]) -> bool {
        path.windows(2).all(|p| self.entry(p[0], p[1]).is_none())
    }
}

struct Bed(Vec<ExPolygon>);
impl Bed {
    fn contains(&self, p: Point) -> bool {
        self.0.is_empty() || self.0.iter().any(|e| e.contains(p, true))
    }
    fn segment(&self, a: Point, b: Point) -> bool {
        self.0.is_empty()
            || self.contains(a)
                && self.contains(b)
                && intervals(a, b, &self.0).all(|(_, p)| self.0.iter().any(|e| e.contains(p, false)))
    }
    fn valid(&self, path: &[Point], outside: [bool; 2]) -> bool {
        let first = usize::from(outside[0]);
        let end = path.len() - usize::from(outside[1]);
        if first > end {
            return false;
        }
        let inside = &path[first..end];
        inside.iter().all(|&p| self.contains(p)) && inside.windows(2).all(|p| self.segment(p[0], p[1]))
    }
}

struct Routing<'a> {
    bed: &'a Bed,
    obstacles: Area<'a>,
}
impl Routing<'_> {
    fn detour(&self, a: Point, b: Point, contour: &Polygon, outside: [bool; 2]) -> Option<Vec<Point>> {
        let hits = crossings(a, b, contour);
        if hits.len() < 2 {
            return None;
        }
        let (entry, exit) = (&hits[0], hits.last()?);
        let n = contour.points.len();
        let mut best = None;
        let mut score = (true, f64::INFINITY);
        for forward in [true, false] {
            let mut path = vec![a, entry.point];
            let mut i = entry.edge;
            if forward {
                while i != exit.edge {
                    i = (i + 1) % n;
                    path.push(contour.points[i]);
                }
            } else {
                loop {
                    path.push(contour.points[i]);
                    if i == (exit.edge + 1) % n {
                        break;
                    }
                    i = (i + n - 1) % n;
                }
            }
            path.extend([exit.point, b]);
            path.dedup();
            if self.bed.valid(&path, outside) {
                // An obstructed local detour may still be repaired on the next pass.
                let rank = (!self.obstacles.clear(&path), path.windows(2).map(|p| p[0].distance_to(p[1])).sum::<f64>());
                if rank < score {
                    score = rank;
                    best = Some(path)
                }
            }
        }
        best
    }
    fn repair(&self, mut path: Vec<Point>) -> Option<Vec<Point>> {
        let outside = [!self.bed.contains(path[0]), !self.bed.contains(*path.last()?)];
        if self.obstacles.clear(&path) {
            return None;
        }
        for iteration in 0..16 {
            let mut changed = false;
            for i in 0..path.len() - 1 {
                let (a, b) = (path[i], path[i + 1]);
                let allow = [outside[0] && i == 0, outside[1] && i + 2 == path.len()];
                if !self.bed.valid(&[a, b], allow) {
                    return None;
                }
                let first = self
                    .obstacles
                    .polygons
                    .iter()
                    .filter_map(|e| {
                        Area { polygons: std::slice::from_ref(e), epsilon: self.obstacles.epsilon }
                            .entry(a, b)
                            .map(|t| (t, e))
                    })
                    .min_by(|x, y| x.0.total_cmp(&y.0));
                let Some((_, obstacle)) = first else { continue };
                let replacement = self.detour(a, b, &obstacle.contour, allow)?;
                if replacement.len() == 2 {
                    continue;
                }
                path.splice(i..=i + 1, replacement);
                path.dedup();
                changed = true;
                break;
            }
            if !changed {
                if iteration == 0 {
                    return None;
                }
                let mut simple = vec![path[0]];
                let mut i = 0;
                while i + 1 < path.len() {
                    i = (i + 2..path.len())
                        .rev()
                        .find(|&j| {
                            self.bed.segment(path[i], path[j]) && self.obstacles.entry(path[i], path[j]).is_none()
                        })
                        .unwrap_or(i + 1);
                    simple.push(path[i]);
                }
                simple.dedup();
                return (self.bed.valid(&simple, outside) && self.obstacles.clear(&simple)).then_some(simple);
            }
        }
        None
    }
}

struct Volume {
    min: f64,
    max: f64,
    shape: Polygon,
    bounds: BoundingBox,
}
pub(crate) struct Space {
    bed: Bed,
    volumes: Vec<Volume>,
    clearance: f32,
    epsilon: f64,
    cache: HashMap<Vec<usize>, Vec<ExPolygon>>,
}
impl Space {
    pub fn spaces(settings: &PrintSettings) -> Vec<Self> {
        let full = &settings.full_config;
        if !full.has_bed_exclude_volumes() {
            return vec![];
        }
        let c = &settings.config;
        let s = settings.scale;
        let diameter = c.nozzle_diameter.iter().copied().fold(0., f64::max);
        let clearance = s.scaled((0.1 * diameter).max(0.05)).max(s.scaled_epsilon() as i64) as f32;
        let spaces: Vec<_> = full
            .get_bed_excluded_regions_by_extruder()
            .into_iter()
            .enumerate()
            .map(|(i, regions)| {
                let [x, y] = c.extruder_offset.get(i).copied().unwrap_or_default();
                let shift = Point::new_scale(s, settings.origin[0] - x, settings.origin[1] - y);
                let polygon = |points: Vec<[i32; 2]>| {
                    Polygon::new(points.into_iter().map(|[x, y]| Point::new(x.into(), y.into()) + shift).collect())
                };
                let volumes = regions
                    .into_iter()
                    .filter(|r| r.collision)
                    .map(|r| {
                        let shape = polygon(r.polygon);
                        let mut bounds = BoundingBox::from_points(&shape.points, false);
                        bounds.offset(clearance.into());
                        Volume { min: r.z_min, max: r.z_max, shape, bounds }
                    })
                    .collect();
                let shape = vec![polygon(full.get_bed_shape())];
                let mut bed = offset_ex(&shape, -clearance, Join::MITER);
                if bed.is_empty() {
                    bed = union_ex(&shape)
                }
                Self {
                    bed: Bed(bed),
                    volumes,
                    clearance,
                    epsilon: s.scaled_epsilon().max(s.scale(0.005)),
                    cache: HashMap::new(),
                }
            })
            .collect();
        if spaces.iter().all(|space| space.volumes.is_empty()) { vec![] } else { spaces }
    }
    fn active(&mut self, z0: f64, z1: f64) -> Vec<usize> {
        let ids: Vec<_> = self
            .volumes
            .iter()
            .enumerate()
            .filter_map(|(i, v)| (z0.max(z1) >= v.min - 1e-6 && z0.min(z1) <= v.max + 1e-6).then_some(i))
            .collect();
        self.cache.entry(ids.clone()).or_insert_with(|| {
            let polygons: Vec<_> = ids.iter().map(|&i| self.volumes[i].shape.clone()).collect();
            offset_ex(&union_ex(&polygons), self.clearance, Join::MITER)
        });
        ids
    }
    pub fn route(&mut self, path: Vec<Point>, (start, end): (f64, f64)) -> Option<Vec<Point>> {
        if self.volumes.is_empty() || path.len() < 2 {
            return None;
        }
        let bounds = BoundingBox::from_points(&path, false);
        if !self.volumes.iter().any(|v| v.bounds.overlap(bounds)) {
            return None;
        }
        let ids = self.active(start, end);
        if ids.is_empty() {
            return None;
        }
        for (z, p) in [(start, path[0]), (end, *path.last()?)] {
            let endpoint = self.active(z, z);
            let area = Area { polygons: &self.cache[&endpoint], epsilon: self.epsilon };
            if area.interior(p) {
                return None;
            }
        }
        Routing { bed: &self.bed, obstacles: Area { polygons: &self.cache[&ids], epsilon: self.epsilon } }.repair(path)
    }
}

// GCode.cpp: a tool change script may move the head even if the physical
// nozzle stays the same. Preserve the separate pending Z restore.
impl crate::exporter::Exporter<'_> {
    pub(crate) fn capture_xy(&self) -> Option<[f64; 2]> {
        if self.spaces.is_empty() || !self.last_pos_defined || self.writer.filament().is_none() {
            return None;
        }
        let p = self.point_to_gcode(self.last_pos);
        Some([0, 1].map(|i| p[i] - self.writer.offset[i]))
    }
    pub(crate) fn sync_xy(&mut self, before: Option<[f64; 2]>, text: &str) {
        use orca_gcode::{
            Axis::{X, Y, Z},
            GCodeLine,
        };
        let Some(mut xy) = before else { return };
        if self.writer.filament().is_none() {
            return;
        }
        let mut absolute = true;
        for raw in text.lines() {
            let line = GCodeLine::parse(raw);
            match line.cmd() {
                "G90" => absolute = true,
                "G91" => absolute = false,
                "G0" | "G1" | "G2" | "G3" => {
                    for axis in [X, Y] {
                        if line.has(axis) {
                            let value = f64::from(line.value(axis));
                            let coordinate = &mut xy[axis as usize];
                            *coordinate = if absolute { value } else { *coordinate + value };
                        }
                    }
                }
                "G28" if !line.has(Z) => return,
                "G28" | "G92" if line.has(X) || line.has(Y) => return,
                _ => (),
            }
        }
        let writer = [0, 1].map(|i| xy[i] + self.writer.offset[i]);
        self.writer.position[..2].copy_from_slice(&writer);
        self.last_pos = self.gcode_to_point(writer);
        self.startup = None;
    }
}
