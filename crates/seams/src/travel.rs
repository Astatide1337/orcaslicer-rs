//! GCode/RetractWhenCrossingPerimeters.cpp and GCode/AvoidCrossingPerimeters.cpp.
use orca_geometry::{
    BoundingBox, EdgeGrid, ExPolygon, Extents, GridError, Line, MultiPoint, Point, Polygon, Polyline, Scale,
    clip_all_to_bbox, diff_pl, segments_intersect,
};
use orca_slicer::print::Layer;

/// Borrowing the layer prevents stale references when switching layers.
pub struct InternalIslands<'a> {
    islands: Vec<(BoundingBox, &'a ExPolygon)>,
    scale: Scale,
}
impl<'a> InternalIslands<'a> {
    pub fn new(layer: &'a Layer, scale: Scale) -> Self {
        let islands = layer
            .regions
            .iter()
            .flat_map(|r| &r.slices.surfaces)
            .filter(|s| s.surface_type.is_internal())
            .map(|s| (BoundingBox::from_points(&s.expolygon.contour.points, false), &s.expolygon))
            .collect();
        Self { islands, scale }
    }
    pub fn contains(&self, path: &Polyline) -> bool {
        let bbox = BoundingBox::from_points(&path.points, false);
        let mut clip = bbox;
        clip.offset(self.scale.scaled_epsilon());
        self.islands
            .iter()
            .any(|(b, e)| b.overlap(bbox) && diff_pl(path, &clip_all_to_bbox(*e, clip, false)).is_empty())
    }
}

#[derive(Clone, Copy)]
struct Hit {
    border: usize,
    edge: usize,
    p: Point,
    dist: f32,
    keep: bool,
}
fn squared(d: Point) -> f32 {
    let x = d.x as f32;
    let y = d.y as f32;
    x * x + y * y
}
fn unit(d: Point) -> [f64; 2] {
    let n = d.norm_squared().sqrt();
    if n == 0. { [0.; 2] } else { [d.x as f64 / n, d.y as f64 / n] }
}
fn inward(p: &[Point], left: usize, right: usize, m: Point, eps: f64) -> Point {
    let distinct = |i: usize, step: usize| {
        if p[i] != m {
            return p[i];
        }
        let mut j = (i + 1) % p.len();
        while j != i && p[j] == m {
            j = (j + step) % p.len()
        }
        p[j]
    };
    let a = unit(m - distinct(left, p.len() - 1));
    let b = unit(distinct(right, 1) - m);
    let x = -a[1] - b[1];
    let y = a[0] + b[0];
    let len = (x * x + y * y).sqrt();
    m + Point::new((x / len * eps) as i64, (y / len * eps) as i64)
}
pub struct Boundary {
    paths: Vec<Vec<Point>>,
    distances: Vec<Vec<f32>>,
    grid: EdgeGrid,
    eps: f64,
}
impl Boundary {
    pub fn new(mut polygons: Vec<Polygon>, endpoints: &[Point], s: Scale) -> Result<Self, GridError> {
        polygons.retain(|p| p.points.len() > 1);
        let mut bounds = polygons.extents();
        for &p in endpoints {
            bounds.merge(p)
        }
        bounds.offset(bounds.radius().trunc());
        Self::within(polygons, bounds, s)
    }
    fn within(polygons: Vec<Polygon>, bounds: BoundingBox, s: Scale) -> Result<Self, GridError> {
        let paths: Vec<_> = polygons.into_iter().map(|p| p.points).collect();
        let grid = EdgeGrid::with_bounds(&paths, s.scaled(1.), false, bounds)?;
        let distances = paths
            .iter()
            .map(|p| {
                let mut d = vec![0f32];
                for i in 0..p.len() {
                    d.push(d[i] + p[i].distance_to(p[(i + 1) % p.len()]) as f32)
                }
                d
            })
            .collect();
        Ok(Self { paths, grid, distances, eps: s.scaled_epsilon().trunc() })
    }
    fn edge(&self, b: usize, i: usize) -> Line {
        let p = &self.paths[b];
        Line::new(p[i], p[(i + 1) % p.len()])
    }
    fn hit(&self, border: usize, edge: usize, p: Point, keep: bool) -> Hit {
        let dist = self.distances[border][edge] + squared(p - self.paths[border][edge]).sqrt();
        Hit { border, edge, p, dist, keep }
    }
    fn intersections(&self, line: Line) -> Vec<Hit> {
        let mut hits = Vec::<Hit>::new();
        self.grid.visit_line(line, |y, x| {
            for &(b, i) in self.grid.cell(y, x).unwrap_or_default() {
                if let Some(p) = line.intersection(self.edge(b, i))
                    && !hits.iter().any(|h| h.border == b && h.edge == i)
                {
                    hits.push(self.hit(b, i, p, false))
                }
            }
            true
        });
        hits
    }
    fn crosses(&self, line: Line) -> bool {
        let mut found = false;
        self.grid.visit_line(line, |y, x| {
            found = self
                .grid
                .cell(y, x)
                .unwrap_or_default()
                .iter()
                .any(|&(b, i)| segments_intersect(self.edge(b, i), line));
            !found
        });
        found
    }
    fn close(&self, p: Point, r: f32) -> Vec<Hit> {
        let mut hits = Vec::<Hit>::new();
        let v = Point::new(r as i64, r as i64);
        self.grid.visit_box(BoundingBox::new(p - v, p + v), |y, x| {
            for &(b, i) in self.grid.cell(y, x).unwrap_or_default() {
                let (d, q) = self.edge(b, i).closest(p, false);
                if d <= f64::from(r * r) && !hits.iter().any(|h| h.border == b && h.edge == i) {
                    hits.push(self.hit(b, i, q, true))
                }
            }
            true
        });
        orca_geometry::libstdcxx_sort::sort(&mut hits, |h| (p - h.p).norm_squared().to_bits());
        hits
    }
    fn extend(&self, hits: &mut Vec<Hit>, line: Line, r: f32) {
        let starts = self.close(line.a, r);
        let ends = self.close(line.b, r);
        for &b in &ends {
            if let Some(&a) = starts.iter().find(|a| a.border == b.border) {
                *hits = vec![a, b];
                return;
            }
        }
        if hits.is_empty() {
            return;
        }
        for (first, p, near) in [(true, line.a, starts), (false, line.b, ends)] {
            if near.is_empty() {
                continue;
            }
            let i = if first { 0 } else { hits.len() - 1 };
            let h = hits[i];
            let d = squared(p - h.p);
            if let Some(&closer) = near.iter().find(|c| c.border == h.border && d <= r * r && squared(p - c.p) < d) {
                hits[i] = closer;
                continue;
            }
            let same = |h: &Hit| near.iter().find(|c| c.border == h.border).copied();
            if first {
                hits.insert(0, hits.iter().rev().find_map(same).unwrap_or(near[0]))
            } else {
                hits.push(hits.iter().find_map(same).unwrap_or(near[0]))
            }
        }
    }
    fn forward(&self, a: Hit, b: Hit) -> bool {
        let len = *self.distances[a.border].last().unwrap();
        let lo = a.dist.min(b.dist);
        let hi = a.dist.max(b.dist);
        let mut f = hi - lo;
        let mut r = lo + len - hi;
        if a.dist > b.dist {
            std::mem::swap(&mut f, &mut r)
        }
        let x = self.edge(a.border, a.edge);
        let y = self.edge(b.border, b.edge);
        f -= squared(a.p - x.a).sqrt();
        r -= squared(x.b - a.p).sqrt();
        f -= squared(y.b - b.p).sqrt();
        r -= squared(b.p - y.a).sqrt();
        f < r
    }
    fn simplify(&self, path: &[(Point, bool)]) -> Polyline {
        let mut out = vec![path[0].0];
        let mut i = 1;
        while i < path.len() {
            let a = path[i - 1].0;
            if !path[i].1 {
                for (j, &(b, keep)) in path.iter().enumerate().skip(i + 1) {
                    if keep {
                        break;
                    }
                    if a == b || !self.crosses(Line::new(a, b)) {
                        i = j
                    }
                }
            }
            out.push(path[i].0);
            i += 1
        }
        out.dedup(); // Polyline::append skips consecutive duplicates.
        Polyline::new(out)
    }
    /// Route against prepared contours. Spacing is in scaled units.
    pub fn route(&self, mut line: Line, spacing: f32) -> (usize, Polyline) {
        let mut hits = self.intersections(line);
        let mut dir = line.vector();
        if hits.is_empty() {
            let a = self.close(line.a, 1.5 * spacing);
            let b = self.close(line.b, 1.5 * spacing);
            if !a.is_empty() || !b.is_empty() {
                let start = a.first().map_or(line.a, |h| h.p);
                let end = b.first().map_or(line.b, |h| h.p);
                dir = end - start;
                let [x, y] = unit(dir);
                let v = Point::new((x * self.eps) as i64, (y * self.eps) as i64);
                let adjusted = Line::new(start - v, end + v);
                hits = self.intersections(adjusted);
                if !hits.is_empty() {
                    line = adjusted
                }
            }
        }
        hits.sort_by(|a, b| (a.p - b.p).dot(dir).partial_cmp(&0.).unwrap());
        self.extend(&mut hits, line, 2. * spacing);
        let mut path = vec![(line.a, false)];
        let mut i = 0;
        while i < hits.len() {
            let a = hits[i];
            let p = &self.paths[a.border];
            let n = p.len();
            let offset = |h: Hit| (inward(p, h.edge, (h.edge + 1) % n, h.p, self.eps), h.keep);
            path.push(offset(a));
            let j = hits.iter().rposition(|b| b.border == a.border).unwrap();
            if j != i {
                let b = hits[j];
                let forward = self.forward(a, b);
                let mut k = a.edge;
                while k != b.edge {
                    let v = if forward { (k + 1) % n } else { k };
                    path.push((inward(p, (v + n - 1) % n, (v + 1) % n, p[v], self.eps), false));
                    k = if forward { v } else { (k + n - 1) % n }
                }
                path.push(offset(b));
            }
            i = j + 1;
        }
        path.push((line.b, false));
        (hits.len(), self.simplify(&path))
    }
    pub fn travel(&self, line: Line, spacing: f32, max_extra: f64) -> Polyline {
        let (_, mut path) = self.route(line, spacing);
        path.points[0] = line.a;
        *path.points.last_mut().unwrap() = line.b;
        if max_extra > 0. && path.length() - line.length() > max_extra {
            Polyline::new(vec![line.a, line.b])
        } else {
            path
        }
    }
}

use orca_geometry::{Join, diff_ex, offset_ex, offset_polygon, union_ex, variable_offset_ex};

fn resample(p: &mut Polygon, margin: f64, step: f64) {
    let mut pts = vec![];
    for line in p.lines() {
        pts.push(line.a);
        let [x, y] = unit(line.vector());
        let v = Point::new((x * margin) as i64, (y * margin) as i64);
        if line.length() > 2. * margin && v != Point::default() {
            let a = line.a + v;
            let b = line.b - v;
            pts.push(a);
            let parts = (a.distance_to(b) / step).ceil() as usize;
            for i in 1..parts {
                let t = i as f64 / parts as f64;
                let d = b - a;
                pts.push(Point::new((a.x as f64 + d.x as f64 * t) as i64, (a.y as f64 + d.y as f64 * t) as i64))
            }
            pts.push(b)
        }
    }
    p.points = pts;
}

pub fn inner_offset(src: &[ExPolygon], amount: f64, s: Scale) -> Result<Vec<ExPolygon>, GridError> {
    let mut out = src.to_vec();
    let tiny = s.scale(f64::from(0.1f32));
    for e in &mut out {
        e.holes.retain(|h| !offset_polygon(h, tiny as f32, Join::default()).is_empty());
        for p in e.contours_mut() {
            resample(p, amount / 2., s.scale(0.5))
        }
        let mut bbox = BoundingBox::from_points(&e.contour.points, false);
        bbox.offset(s.scaled_epsilon());
        if bbox.area() < tiny * tiny {
            continue;
        }
        let paths: Vec<_> = e.contours().map(|p| p.points.clone()).collect();
        for (attempt, min) in [amount / 2., amount, 2. * amount + s.scaled_epsilon()].into_iter().enumerate() {
            let radius = 2. * (amount + min);
            let grid = EdgeGrid::with_bounds(&paths, (0.7 * radius) as i64, false, bbox)?;
            let deltas: Vec<_> = (0..paths.len())
                .map(|i| {
                    let mut d = orca_slices::contour_distances(&paths, i, &grid, amount, radius);
                    for v in &mut d {
                        *v = if f64::from(*v) < min {
                            0.
                        } else if f64::from(*v) > min + 2. * amount {
                            -(amount as f32)
                        } else {
                            -(*v - min as f32) / 2.
                        };
                    }
                    d
                })
                .collect();
            let mut shifted = variable_offset_ex(e, &deltas, 2.);
            if shifted.len() == 1 && shifted[0].holes.len() == e.holes.len() {
                *e = shifted.pop().unwrap();
                break;
            }
            if attempt == 2 && !shifted.is_empty() {
                let mut best = 0;
                for i in 1..shifted.len() {
                    if shifted[i].area() > shifted[best].area() {
                        best = i
                    }
                }
                *e = shifted.swap_remove(best);
            }
        }
    }
    Ok(out)
}
pub fn internal(layer: &Layer, spacing: f32, s: Scale) -> Result<Vec<ExPolygon>, GridError> {
    boundary_of(Around::Layer(layer), spacing, s)
}
/// What a travel goes around: a layer of an object, or a layer of its support at a height.
#[derive(Clone, Copy)]
pub enum Around<'a> {
    Nothing,
    Layer(&'a Layer),
    Support(&'a PrintObject, f64, &'a [ExPolygon]),
}
fn boundary_of(around: Around, spacing: f32, s: Scale) -> Result<Vec<ExPolygon>, GridError> {
    let amount = 1.5 * f64::from(spacing);
    let layer = match around {
        Around::Nothing => return Ok(vec![]),
        Around::Layer(layer) => layer,
        Around::Support(object, z, slices) => {
            let below = object.layers.iter().rev().find(|l| l.print_z < z + orca_geometry::EPSILON);
            let mut boundary = union_ex(&inner_offset(slices, amount, s)?);
            if let Some(layer) = below {
                boundary.extend(inner_offset(&layer.lslices, amount, s)?);
            }
            return Ok(union_ex(&boundary));
        }
    };
    let boundary = union_ex(&inner_offset(&layer.lslices, amount, s)?);
    let top: Vec<_> = layer
        .regions
        .iter()
        .flat_map(|r| &r.fill_surfaces.surfaces)
        .filter(|surface| surface.surface_type.is_top())
        .map(|surface| surface.expolygon.clone())
        .collect();
    if top.is_empty() {
        Ok(boundary)
    } else {
        Ok(diff_ex(&boundary, &offset_ex(&union_ex(&top), (-1.2 * f64::from(spacing / 2.)) as f32, Join::default())))
    }
}

use orca_slicer::print::{Print, PrintObject, PrintSettings};
use orca_toolpath::FlowRole;

/// Both distances are scaled. The fallback is the mean nozzle diameter.
#[derive(Clone, Copy)]
pub struct Dimensions {
    pub spacing: f32,
    pub outer_width: f32,
}
impl Dimensions {
    pub fn for_layer(
        settings: &PrintSettings,
        o: &PrintObject,
        l: &Layer,
        fallback: f32,
    ) -> orca_slicer::print::Result<Self> {
        let mut spacing = 0.;
        let mut outer_width = 0.;
        let mut count = 0;
        for (i, r) in l.regions.iter().enumerate() {
            if r.slices.surfaces.is_empty() {
                continue;
            }
            spacing += o.flow(settings, l, i, FlowRole::Perimeter)?.scaled_spacing(settings.scale) as f32;
            outer_width += o.flow(settings, l, i, FlowRole::ExternalPerimeter)?.scaled_width(settings.scale) as f32;
            count += 1;
        }
        Ok(if count == 0 {
            Self { spacing: fallback, outer_width: fallback }
        } else {
            Self { spacing: spacing / count as f32, outer_width: outer_width / count as f32 }
        })
    }
}

pub fn external(print: &Print, z: f64, support: bool, fallback: f32) -> orca_slicer::print::Result<Vec<Polygon>> {
    let mut holes = vec![];
    let mut spacing = 0.;
    let mut count = 0;
    for o in &print.objects {
        let mut local = vec![];
        if let Some(l) = o.layers.iter().find(|l| (l.print_z - z).abs() <= orca_geometry::EPSILON) {
            for (i, r) in l.regions.iter().enumerate() {
                if !r.slices.surfaces.is_empty() {
                    spacing +=
                        o.flow(&print.settings, l, i, FlowRole::Perimeter)?.scaled_spacing(print.settings.scale) as f32;
                    count += 1;
                }
            }
            local.extend(l.lslices.iter().flat_map(|e| e.holes.iter().cloned()));
        }
        if support && let Some(l) = o.layers.iter().rev().find(|l| l.print_z < z + orca_geometry::EPSILON) {
            local.extend(l.lslices.iter().flat_map(|e| e.holes.iter().cloned()));
        }
        for p in &mut local {
            p.points.reverse()
        }
        for instance in &o.instances {
            for p in &local {
                let mut q = p.clone();
                q.translate(instance.shift);
                holes.push(q)
            }
        }
    }
    let avg = if count > 0 { spacing / count as f32 } else { fallback };
    let mut polygons = orca_geometry::offset(&holes, avg / 2., Join::default());
    for p in &mut polygons {
        p.points.reverse()
    }
    Ok(polygons)
}

#[derive(Default, Clone, Copy)]
pub enum Detour {
    #[default]
    Unlimited,
    Millimeters(f64),
    Percent(f64),
}
pub struct Travel {
    pub path: Polyline,
    pub could_disable_wipe: bool,
}
pub struct Planner<'a> {
    around: Around<'a>,
    scale: Scale,
    dimensions: Dimensions,
    inset: Vec<ExPolygon>,
    grid: Option<Boundary>,
    inside: Option<Boundary>,
    outside: Option<Boundary>,
    pub use_external: bool,
    pub external_once: bool,
    pub disabled_once: bool,
}
impl<'a> Planner<'a> {
    /// Plans only between objects until `start` gives it a layer.
    pub fn idle(scale: Scale) -> Self {
        Self {
            around: Around::Nothing,
            dimensions: Dimensions { spacing: 0., outer_width: 0. },
            scale,
            inset: vec![],
            grid: None,
            inside: None,
            outside: None,
            use_external: false,
            external_once: false,
            disabled_once: true,
        }
    }
    pub fn new(layer: &'a Layer, dimensions: Dimensions, scale: Scale) -> Result<Self, GridError> {
        let mut planner = Self::idle(scale);
        planner.start(Around::Layer(layer), dimensions)?;
        Ok(planner)
    }
    /// Forgets all boundaries (`init_layer`).
    pub fn start(&mut self, around: Around<'a>, dimensions: Dimensions) -> Result<(), GridError> {
        self.move_to(around, dimensions);
        (self.inside, self.outside, self.grid) = (None, None, None);
        self.inset.clear();
        let slices = match around {
            Around::Layer(layer) => layer.lslices.as_slice(),
            Around::Support(_, _, slices) => slices,
            Around::Nothing => return Ok(()),
        };
        for coeff in [0.6, 0.5, 0.45] {
            self.inset = offset_ex(slices, -dimensions.outer_width * coeff, Join::default());
            if !self.inset.is_empty() {
                let contours = self.inset.iter().flat_map(|e| e.contours().cloned()).collect();
                let mut bounds = slices.extents();
                bounds.offset(self.scale.scaled_epsilon().trunc());
                self.grid = Some(Boundary::within(contours, bounds, self.scale)?);
                break;
            }
        }
        Ok(())
    }
    /// Goes on with another layer. Boundaries that are already there stay.
    pub fn move_to(&mut self, around: Around<'a>, dimensions: Dimensions) {
        self.around = around;
        self.dimensions = dimensions;
    }
    pub fn reset_once(&mut self) {
        self.external_once = false;
        self.disabled_once = false
    }
    fn contains(&self, path: &Polyline) -> bool {
        let Some(grid) = &self.grid else { return false };
        if path.points.is_empty() || path.lines().any(|l| grid.crosses(l)) {
            return false;
        }
        self.inset.iter().any(|e| {
            let bbox = BoundingBox::from_points(&e.contour.points, false);
            path.points.iter().all(|&p| bbox.contains(p)) && e.contains(path.points[0], true)
        })
    }
    /// The caller consumes the one-shot flags after deciding whether to plan a travel.
    pub fn travel_to(
        &mut self,
        line: Line,
        origin: Point,
        external: &[Polygon],
        limit: Detour,
        z_hop: bool,
    ) -> Result<Travel, GridError> {
        let outside = self.use_external || self.external_once;
        let shift = if outside { origin } else { Point::default() };
        let line = Line::new(line.a + shift, line.b + shift);
        let direct = Polyline::new(vec![line.a, line.b]);
        let contained = !outside && self.contains(&direct);
        let mut path = direct.clone();
        let mut count = 0;
        let support = matches!(self.around, Around::Support(..));
        if outside || support || !self.inset.is_empty() && !contained {
            let cache = if outside { &mut self.outside } else { &mut self.inside };
            if cache.as_ref().is_none_or(|b| !b.grid.bounds().contains(line.a) || !b.grid.bounds().contains(line.b)) {
                let polygons = if outside {
                    external.to_vec()
                } else {
                    boundary_of(self.around, self.dimensions.spacing, self.scale)?
                        .iter()
                        .flat_map(|e| e.contours().cloned())
                        .collect()
                };
                *cache = if polygons.is_empty() {
                    None
                } else {
                    Some(Boundary::new(polygons, &[line.a, line.b], self.scale)?)
                }
            }
            if let Some(boundary) = cache {
                (count, path) = boundary.route(line, self.dimensions.spacing);
                path.points[0] = line.a;
                *path.points.last_mut().unwrap() = line.b;
            }
        }
        let max = match limit {
            Detour::Millimeters(v) if v > 0. => self.scale.scale(v),
            Detour::Percent(v) if v > 0. => line.length() * 0.01 * v,
            _ => f64::INFINITY,
        };
        let exceeded = path.length() - line.length() > max;
        if exceeded {
            path = direct
        }
        let could_disable_wipe = !outside
            && !exceeded
            && (count == 0
                || if z_hop {
                    contained && (path.points.len() > 2 || self.contains(&path))
                } else {
                    self.contains(&path)
                });
        if outside {
            path.translate(-shift)
        }
        Ok(Travel { path, could_disable_wipe })
    }
}
