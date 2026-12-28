//! Arrange.cpp and libnest2d FirstFit and NfpPlacer (LGPL-3.0).
use super::*;
use rayon::prelude::*;
#[derive(Clone, Debug)]
pub enum Bed {
    Box(BoundingBox),
    Circle(Point, f64),
    Irregular(Polygon),
    Infinite(Point),
}
impl Bed {
    pub fn from_points(points: Vec<Point>, scale: Scale) -> Self {
        if points.len() < 2 {
            return Self::Infinite(points.first().copied().unwrap_or_default());
        }
        let poly = Polygon::new(points);
        let b = poly.extents();
        if is_box(&poly) {
            return Self::Box(b);
        }
        let c = b.center();
        let r = poly.points.iter().map(|v| v.distance_to(c)).sum::<f64>() / poly.points.len() as f64;
        if poly.points.iter().all(|v| (v.distance_to(c) - r).abs() <= 10. * scale.scaled_epsilon()) {
            Self::Circle(c, r)
        } else {
            Self::Irregular(poly)
        }
    }
    pub fn bounds(&self) -> BoundingBox {
        match self {
            Self::Box(b) => *b,
            Self::Irregular(poly) => poly.extents(),
            Self::Circle(c, r) => {
                let d = Point::new(*r as i64, *r as i64);
                BoundingBox::new(*c - d, *c + d)
            }
            Self::Infinite(c) => {
                let d = Point::new(1 << 50, 1 << 50);
                BoundingBox::new(*c - d, *c + d)
            }
        }
    }
    fn fits(&self, b: BoundingBox, mut points: impl Iterator<Item = Point>) -> bool {
        let bin = self.bounds();
        if b.size().x > bin.size().x || b.size().y > bin.size().y {
            return false;
        }
        let shift = bin.nest_center() - b.nest_center();
        match self {
            Self::Circle(_, r) => subplex::circle(&points.collect::<Vec<_>>()).1 <= *r,
            Self::Irregular(poly) => points.all(|v| poly.contains(v + shift, true)),
            _ => true,
        }
    }
}
pub trait Callbacks {
    fn stopped(&self) -> bool {
        false
    }
    fn progress(&mut self, _count: usize, _name: &str) {}
    fn on_packed(&mut self, _item: &ArrangePolygon) {}
}
impl Callbacks for () {}
#[derive(Clone)]
struct Placed {
    poly: Polygon,
    b: BoundingBox,
    index: Option<usize>,
    meta: ArrangePolygon,
    area: f64,
}
impl Placed {
    fn new(a: &ArrangePolygon, index: Option<usize>, mut poly: Polygon) -> Self {
        for v in &mut poly.points {
            *v += a.translation;
        }
        Self { b: poly.extents(), area: a.outline(a.inflation, 0.).area().abs(), poly, index, meta: a.clone() }
    }
}
fn combined(a: BoundingBox, b: BoundingBox) -> BoundingBox {
    let mut out = a;
    out.merge_box(b);
    out
}
// Space of translations that keep the moving polygon inside the rectangular
// envelope and outside the convex Minkowski differences of all obstacles.
fn feasible(bin: BoundingBox, moving: &Polygon, obstacles: impl Iterator<Item = Polygon>) -> Vec<ExPolygon> {
    // Clip in the moving polygon's upper-right reference vertex coordinates.
    // Clipper rounds intersections before libnest2d converts back to translations.
    let Some(&reference) = moving.points.iter().max_by_key(|v| (v.y, v.x)) else { return vec![] };
    let mut relative = moving.clone();
    for q in &mut relative.points {
        *q -= reference;
    }
    let moving = &relative;
    let b = moving.extents();
    let lo = bin.min - b.min;
    let hi = bin.max - b.max;
    if lo.x >= hi.x || lo.y >= hi.y {
        return vec![];
    }
    let inner = Polygon::new(vec![Point::new(lo.x, hi.y), hi, Point::new(hi.x, lo.y), lo, Point::new(lo.x, hi.y)]);
    let forbidden: Vec<_> = obstacles.map(|o| minkowski_difference(o, moving)).collect();
    let mut regions = diff_ex(&inner, &forbidden);
    for v in regions.iter_mut().flat_map(|r| r.contours_mut()).flat_map(|c| &mut c.points) {
        *v -= reference;
    }
    regions
}

// Merge the counterclockwise edge sequences in polar order. Keeping the edge
// vectors local is essential for the 2^50 coordinates of an infinite bed.
fn minkowski_difference(mut fixed: Polygon, moving: &Polygon) -> Polygon {
    fixed.set_counter_clockwise(true);
    let mut neg = Polygon::new(moving.points.iter().map(|&v| -v).collect());
    neg.set_counter_clockwise(true);
    let mut pos = Point::default();
    let mut edges = Vec::new();
    for poly in [&fixed, &neg] {
        let Some(&start) = poly.points.iter().min_by_key(|v| (v.y, v.x)) else { return Polygon::default() };
        pos += start;
        edges.extend(
            poly.points
                .iter()
                .zip(poly.points.iter().cycle().skip(1))
                .map(|(&a, &b)| b - a)
                .filter(|d| *d != Point::default()),
        );
    }
    // libnest2d sorts both sets of edges together. Collinear edges
    // can have different lengths, so their order affects the optimizer.
    libstdcxx_sort::sort_by(&mut edges, |&a, &b| {
        let half = |d: Point| d.y < 0 || (d.y == 0 && d.x < 0);
        half(a).cmp(&half(b)).then_with(|| cross_sign(b, a).cmp(&0)).is_lt()
    });
    let mut pts = vec![pos];
    for d in edges {
        pos += d;
        pts.push(pos);
    }
    Polygon::new(pts)
}
fn search(poly: &Polygon, p: &ArrangeParams, score: impl Fn(Point) -> f64 + Sync) -> Option<(Point, f64)> {
    let mut length = 0.;
    let edges: Vec<_> = poly
        .points
        .iter()
        .zip(poly.points.iter().skip(1))
        .map(|(&a, &b)| {
            let start = length;
            length += a.distance_to(b);
            let d = b - a;
            let mut angle = (d.y as f64).atan2(d.x as f64);
            if angle.is_sign_negative() {
                angle += std::f64::consts::TAU;
            }
            let (sin, cos) = angle.sin_cos();
            (start, length, a, cos, sin)
        })
        .collect();
    if length == 0. {
        return None;
    }
    let point = |t: f64| {
        let dist = t * length;
        let idx = edges.partition_point(|e| e.1 < dist);
        let (start, _, a, c, s) = edges[idx];
        a + Point::rounded((dist - start) * c, (dist - start) * s)
    };
    let stride =
        (edges.len() as f64 / (edges.len() as f64).powf((p.accuracy as f64).powf(1. / 3.))).round().max(1.) as usize;
    let solve = |i: usize| {
        let (t, value) = subplex::minimize(edges[i].0 / length, (1000. * p.accuracy) as usize, |x| score(point(x)));
        (point(t), value)
    };
    let starts = (0..edges.len()).step_by(stride);
    let values: Vec<_> = if p.parallel {
        (0..edges.len()).into_par_iter().step_by(stride).map(solve).collect()
    } else {
        starts.map(solve).collect()
    };
    values.into_iter().min_by(|a, b| a.1.total_cmp(&b.1))
}
// Arrange.cpp rejects a trial at this score. FirstFit still carries the
// trial rotation into its next plate.
const LARGE_COST_TO_REJECT: f64 = 10_000_000.;
struct Plate<'a> {
    score: f64,
    bed: &'a Bed,
    p: &'a ArrangeParams,
    placed: Vec<Placed>,
}
impl Plate<'_> {
    fn candidate(&self, a: &ArrangePolygon, remaining: usize, total: usize) -> Option<(Point, f64, f64)> {
        let p = self.p;
        let bin = self.bed.bounds();
        let real: Vec<_> = self.placed.iter().filter(|v| !v.meta.is_virt_object).collect();
        let obstacles: Vec<_> =
            self.placed.iter().filter(|v| !v.meta.is_bed_exclusion || bed_exclusion_applies(a, &v.meta)).collect();
        let pile = self.placed.iter().filter(|v| v.index.is_some()).map(|v| v.b).reduce(combined);
        let bed_area = match self.bed {
            Bed::Circle(_, r) => std::f64::consts::TAU * r * r,
            Bed::Irregular(poly) => poly.area().abs(),
            _ => bin.area(),
        };
        let norm = bed_area.sqrt();
        let preloaded = self.placed.iter().any(|v| v.index.is_none());
        let origin = if preloaded {
            self.placed
                .iter()
                .find(|v| v.meta.is_wipe_tower)
                .map_or(if p.is_seq_print { bin.min } else { bin.nest_center() }, |v| v.b.nest_center())
        } else if p.is_seq_print || matches!(self.bed, Bed::Circle(..) | Bed::Irregular(_)) {
            bin.min
        } else {
            bin.max
        };
        let big = real.iter().filter(|v| v.area / bed_area > 0.02).map(|v| v.b).reduce(combined);
        let mut best = None;
        let mut initial_best = None;
        if real.iter().any(|v| {
            matches!(
                (a.filament_temp_type, v.meta.filament_temp_type),
                (Temperature::Low, Temperature::High) | (Temperature::High, Temperature::Low)
            )
        }) {
            return None;
        }
        let mut ids = std::collections::BTreeSet::new();
        for v in &real {
            ids.extend(v.meta.extrude_ids.iter().copied());
        }
        let colors: std::collections::BTreeSet<_> = a.extrude_ids.iter().copied().collect();
        if !p.allow_multi_materials_on_same_plate && !ids.is_subset(&colors) && !colors.is_subset(&ids) {
            return None;
        }
        let extra = colors.difference(&ids).count();
        for turn in 0..if p.allow_rotations { 4 } else { 1 } {
            let angle = a.rotation + turn as f64 * PI / 4.;
            let poly = a.outline(a.inflation, angle);
            let b = poly.extents();
            let area = a.outline(a.inflation, 0.).area().abs();
            if !self.bed.fits(b, poly.points.iter().copied()) {
                continue;
            }
            if real.is_empty() && !self.placed.iter().any(|v| v.meta.is_wipe_tower) {
                let low = bin.min + Point::new(10, 10) - b.min;
                let high = bin.max - Point::new(10, 10) - b.max;
                let mut v = if p.is_seq_print || p.is_belt { low } else { high };
                if p.is_belt && p.belt_reversed {
                    if p.belt_axis == 1 { v.y = high.y } else { v.x = high.x }
                }
                let mut initial = b;
                initial.translate(v);
                if obstacles.iter().all(|o| !o.b.overlap(initial)) {
                    if let Bed::Circle(_, r) = self.bed {
                        let pts: Vec<_> = poly.points.iter().map(|&q| q + v).collect();
                        let miss = subplex::circle(&pts).1 - r;
                        if initial_best.is_none_or(|(_, _, old)| miss < old) {
                            initial_best = Some((v, angle, miss));
                        }
                        continue;
                    }
                    return Some((v, if turn == 0 { a.rotation } else { angle }, 0.2));
                }
            }
            let regions = feasible(bin, &poly, obstacles.iter().map(|o| o.poly.clone()));
            let score = |d: Point| {
                let mut bb = b;
                bb.translate(d);
                let full = pile.map_or(bb, |pb| combined(pb, bb));
                let c = bb.nest_center();
                let large = big.is_none() || area / bed_area > 0.02;
                let corner_distance = if p.is_belt {
                    let (lat, dist) = if p.belt_axis == 1 {
                        (
                            bb.min.x - bin.min.x,
                            if p.belt_reversed { bin.max.y - bb.min.y } else { bb.max.y - bin.min.y },
                        )
                    } else {
                        (
                            bb.min.y - bin.min.y,
                            if p.belt_reversed { bin.max.x - bb.min.x } else { bb.max.x - bin.min.x },
                        )
                    };
                    (dist as f64 + 0.1 * lat as f64) / norm
                } else if p.is_seq_print {
                    let delta = bb.min - origin;
                    let penalty = if delta.x >= 0 && delta.y >= 0 {
                        delta.x + delta.y
                    } else {
                        -10 * (delta.x.min(0) + delta.y.min(0))
                    };
                    (bb.size().y + penalty) as f64 / norm
                } else {
                    0.
                };
                let mut cost = if p.is_belt || p.is_seq_print {
                    if !p.is_seq_print && large && remaining != 0 {
                        let dist = bb
                            .corners()
                            .into_iter()
                            .chain([c])
                            .map(|q| q.distance_to(full.nest_center()))
                            .fold(f64::INFINITY, f64::min)
                            / norm;
                        0.2 * dist + 0.8 * corner_distance
                    } else {
                        corner_distance
                    }
                } else if large && remaining == 0 {
                    0.5 * (c.distance_to(pile.map_or(origin, |b| b.nest_center())) / norm)
                } else if !large {
                    0.8 * (c.distance_to(big.unwrap().nest_center()) / norm) + 0.2 * (c.distance_to(origin) / norm)
                } else {
                    let dist = bb
                        .corners()
                        .into_iter()
                        .chain([c])
                        .map(|q| q.distance_to(full.nest_center()))
                        .fold(f64::INFINITY, f64::min)
                        / norm;
                    let dist = 0.8 * dist + 0.2 * (bb.max.distance_to(origin) / norm);
                    let density = ((full.size().x as f64 / norm) * (full.size().y as f64 / norm)).sqrt();
                    let mut alignment = 1f64;
                    let mut found = false;
                    for v in &real {
                        if (area / bed_area <= 0.02 || v.area / bed_area > 0.02) && v.b.overlap(bb) {
                            found = true;
                            if (1. - v.area / area).abs() < 1e-6 {
                                alignment = alignment.min(1. - (area + v.area) / combined(v.b, bb).area());
                            }
                        }
                    }
                    let weight = 0.3f64.max(0.6 * area / bb.area());
                    if found {
                        (1. - 0.2 - weight) * dist
                            + (1. - remaining as f64 / total as f64) * 0.2 * density
                            + weight * alignment
                    } else {
                        0.5 * dist + 0.5 * density
                    }
                };
                if !preloaded
                    && let Bed::Circle(_, r) = self.bed
                    && area / bed_area > 0.02
                {
                    let pts: Vec<_> = poly
                        .points
                        .iter()
                        .map(|&v| v + d)
                        .chain(real.iter().flat_map(|v| v.poly.points.iter().copied()))
                        .collect();
                    let miss = (subplex::circle(&pts).1 - r).max(0.);
                    cost += miss * miss;
                }
                if !preloaded
                    && (p.is_seq_print || p.is_belt)
                    && let Bed::Irregular(shape) = self.bed
                    && !poly
                        .points
                        .iter()
                        .map(|&v| v + d)
                        .chain(real.iter().flat_map(|v| v.poly.points.iter().copied()))
                        .all(|v| shape.contains(v, true))
                {
                    cost += LARGE_COST_TO_REJECT;
                } else if !preloaded
                    && matches!(self.bed, Bed::Irregular(_))
                    && !self.bed.fits(
                        full,
                        poly.points
                            .iter()
                            .map(|&v| v + d)
                            .chain(real.iter().flat_map(|v| v.poly.points.iter().copied())),
                    )
                {
                    cost += 1.;
                }
                if p.compacted_tower_growth >= 0 && a.height > p.clearance_height_to_rod as f64 {
                    for v in &self.placed {
                        if v.meta.is_wipe_tower {
                            let grow = v.meta.inflation + p.compacted_tower_growth;
                            if (bb.min.y + a.inflation).max(v.b.min.y + grow)
                                - (bb.max.y - a.inflation).min(v.b.max.y - grow)
                                < p.scale.scaled_f32(p.clearance_dist_to_rod)
                            {
                                return f64::INFINITY;
                            }
                        }
                    }
                }
                let mut heights = 0.;
                for v in &real {
                    if p.is_seq_print {
                        let rod = p.clearance_height_to_rod as f64;
                        let row = if bb.max.y < v.b.min.y {
                            a.height > rod
                        } else if bb.max.y.min(v.b.max.y) > bb.min.y.max(v.b.min.y) {
                            (if bb.min.x < v.b.min.x { a.height } else { v.meta.height }) > rod
                        } else {
                            false
                        };
                        if row || v.meta.height > p.clearance_height_to_lid as f64 {
                            return f64::INFINITY;
                        }
                    } else {
                        heights += (1. - (a.height - v.meta.height).abs() / p.printable_height as f64)
                            * (c.distance_to(v.b.nest_center()) / norm);
                    }
                }
                if !real.is_empty() {
                    cost += heights / real.len() as f64;
                }
                if !p.is_seq_print {
                    cost += extra as f64;
                }
                if p.is_belt && !p.is_seq_print {
                    let along = |v: Point| if p.belt_axis == 0 { v.x } else { v.y };
                    for v in &real {
                        let other = &v.meta.extrude_ids;
                        if other.iter().all(|id| colors.contains(id)) || colors.iter().all(|id| other.contains(id)) {
                            continue;
                        }
                        let gap = if p.belt_reversed {
                            along(v.b.min) - along(bb.max)
                        } else {
                            along(bb.min) - along(v.b.max)
                        };
                        if gap < p.scale.scaled(v.meta.height * p.belt_tilt_slope as f64) {
                            cost += 10.;
                        }
                    }
                }
                // NfpPlacer::overfit applies during optimization. At infinite-bed
                // scale a rounded edge sample can miss the envelope by one unit.
                if !preloaded && matches!(self.bed, Bed::Box(_) | Bed::Infinite(_)) {
                    let excess = full.size() - bin.size();
                    let miss = (excess.x.max(0) + excess.y.max(0)) as f64;
                    cost += miss * miss;
                }
                cost
            };
            for path in regions.iter().flat_map(|r| r.contours()) {
                if let Some((d, s)) = search(path, p, score)
                    && s.is_finite()
                    && best.is_none_or(|(_, _, old)| s < old)
                {
                    let mut bb = b;
                    bb.translate(d);
                    let full = pile.map_or(bb, |pb| combined(pb, bb));
                    if self.bed.fits(
                        full,
                        poly.points
                            .iter()
                            .map(|&v| v + d)
                            .chain(real.iter().flat_map(|v| v.poly.points.iter().copied())),
                    ) {
                        best = Some((d, angle, s));
                    }
                }
            }
        }
        initial_best.map(|(v, r, _)| (v, r, 0.2)).or(best)
    }
    fn align(&self, items: &mut [ArrangePolygon]) {
        let p = self.p;
        let bin = self.bed.bounds();
        let moving: Vec<_> = self.placed.iter().filter(|v| v.index.is_some()).collect();
        if moving.is_empty()
            || (!p.do_final_align && p.align_center == [0.5; 2])
            || self.placed.iter().any(|v| v.index.is_none() && !v.meta.is_virt_object)
        {
            return;
        }
        if let Bed::Circle(c, _) = self.bed {
            let pts: Vec<_> = self.placed.iter().flat_map(|v| v.poly.points.iter().copied()).collect();
            let d = *c - subplex::circle(&pts).0;
            for v in moving {
                items[v.index.unwrap()].translation += d;
            }
            return;
        }
        let b = moving.iter().map(|v| v.b).reduce(combined).unwrap();
        let target = bin.min
            + Point::new(
                (bin.size().x as f64 * p.align_center[0]) as i64,
                (bin.size().y as f64 * p.align_center[1]) as i64,
            );
        let mut d = target - b.nest_center();
        d.x = d.x.clamp(bin.min.x - b.min.x, bin.max.x - b.max.x);
        d.y = d.y.clamp(bin.min.y - b.min.y, bin.max.y - b.max.y);
        let fixed: Vec<_> = self
            .placed
            .iter()
            .filter(|v| {
                v.index.is_none()
                    && moving.iter().any(|m| !v.meta.is_bed_exclusion || bed_exclusion_applies(&m.meta, &v.meta))
            })
            .collect();
        if !fixed.is_empty() {
            let origin = b.min;
            let mut hull = convex_hull(moving.iter().flat_map(|v| v.poly.points.iter().map(|&q| q - origin)).collect());
            for q in &mut hull.points {
                *q += origin;
            }
            let reference = *hull.points.iter().max_by_key(|v| (v.y, v.x)).unwrap();
            for q in &mut hull.points {
                *q -= reference;
            }
            let regions = feasible(bin, &hull, fixed.iter().map(|o| o.poly.clone()));
            d += reference;
            if !regions.iter().any(|r| r.contains(d, true)) {
                let Some(nearest) = regions
                    .iter()
                    .flat_map(|r| r.contours())
                    .filter_map(|c| c.projection(d))
                    .min_by(|a, b| a.distance_to(d).total_cmp(&b.distance_to(d)))
                else {
                    return;
                };
                d = nearest;
            }
            d -= reference;
        }
        for v in moving {
            items[v.index.unwrap()].translation += d;
        }
    }
}
/// As in FirstFit, the initial bed index must be nonnegative for a selected item.
pub fn arrange(
    items: &mut [ArrangePolygon],
    fixed: &[ArrangePolygon],
    bed: &Bed,
    p: &ArrangeParams,
    callbacks: &mut impl Callbacks,
) {
    let mut order: Vec<_> = (0..items.len()).filter(|&i| items[i].poly.contour.points.len() >= 3).collect();
    let mut areas = vec![0.; items.len()];
    for &i in &order {
        let a = &mut items[i];
        // `_Item::area` measures the shape before it is turned, which rounds its corners.
        areas[i] = a.outline(a.inflation, 0.).area().abs();
        if p.allow_rotations {
            let poly = a.outline(a.inflation, a.rotation);
            let angle = MinAreaBoundingBox::from_convex(&poly.points).map_or(0., |b| b.angle_to_x());
            // _Item::rotation leaves equal angles untouched, including opposite zero signs.
            if a.rotation != angle {
                a.rotation = angle;
            }
            if matches!(bed, Bed::Box(_) | Bed::Infinite(_)) {
                let size = a.outline(a.inflation, a.rotation).extents().size();
                let bin = bed.bounds().size();
                if size.x >= bin.x || size.y >= bin.y {
                    a.rotation += fit_rotation(&a.outline(a.inflation, a.rotation), bin);
                }
            }
        }
    }
    libstdcxx_sort::sort_by(&mut order, |&i, &j| {
        let (a, b) = (&items[i], &items[j]);
        if a.priority != b.priority {
            return a.priority > b.priority;
        }
        if a.first_bed_temp != b.first_bed_temp {
            return a.first_bed_temp > b.first_bed_temp;
        }
        if p.is_seq_print {
            if a.height != b.height {
                return a.height < b.height;
            }
            if (areas[i] / areas[j] - 1.).abs() > 0.2 {
                return areas[i] > areas[j];
            }
        } else if a.extrude_ids == b.extrude_ids {
            return areas[i] > areas[j];
        }
        a.extrude_ids.first() < b.extrude_ids.first()
    });
    let mut plates = Vec::new();
    let mut count = 0;
    for (rank, &i) in order.iter().enumerate() {
        if callbacks.stopped() {
            break;
        }
        let a = &mut items[i];
        if a.bed_idx < 0 || areas[i] <= 0. {
            a.bed_idx = -1;
            continue;
        }
        let mut choice = None;
        let mut retried = false;
        const MAX_PLATES: usize = 36;
        for idx in 0..=MAX_PLATES {
            if idx == plates.len() {
                if choice.is_some() {
                    break;
                }
                let obstacles = fixed
                    .iter()
                    .filter(|v| v.bed_idx.max(0) as usize == idx)
                    .map(|v| Placed::new(v, None, v.outline(v.inflation - p.scale.scaled(2. * EPSILON), v.rotation)))
                    .filter(|v| v.meta.is_virt_object || v.b.overlap(bed.bounds()))
                    .collect();
                plates.push(Plate { bed, p, placed: obstacles, score: 0. });
            }
            let plate = &mut plates[idx];
            let attempt = |plate: &Plate<'_>| plate.candidate(a, order.len() - rank - 1, order.len() + 2 * fixed.len());
            let mut result = attempt(plate);
            // FirstFit retries an empty plate once with only the tower and
            // exclusion volumes. Restore the original preload before alignment.
            if result.is_none() && choice.is_none() && plate.placed.iter().all(|v| v.index.is_none()) {
                if plate.placed.is_empty() {
                    break;
                }
                if retried {
                    continue;
                }
                retried = true;
                let original = std::mem::take(&mut plate.placed);
                plate.placed.extend(original.iter().filter(|v| v.meta.is_wipe_tower).cloned());
                plate.placed.extend(
                    p.excluded_regions.iter().map(|v| {
                        Placed::new(v, None, v.outline(v.inflation - p.scale.scaled(2. * EPSILON), v.rotation))
                    }),
                );
                result = attempt(plate);
                plate.placed = original;
            }
            if let Some((d, r, score)) = result {
                // FirstFit passes the same item to the next placer after each trial.
                a.rotation = r;
                if score >= LARGE_COST_TO_REJECT {
                    continue;
                }
                // FirstFit tries one empty bed beyond the plate limit. It
                // retains the trial offset but marks the item unfit.
                if idx == MAX_PLATES {
                    if choice.is_none() {
                        a.translation = d;
                    }
                    break;
                }
                let combined = plates.iter().fold(score, |sum, b| sum + b.score);
                if choice.is_none_or(|(_, _, _, _, best)| combined < best) {
                    choice = Some((idx, d, r, score, combined));
                }
            }
        }
        if let Some((idx, d, r, score, _)) = choice {
            let plate = &mut plates[idx];
            plate.score += score;
            a.bed_idx = idx as i32;
            a.translation = d;
            a.rotation = r;
            a.itemid = count;
            count += 1;
            plate.placed.push(Placed::new(a, Some(i), a.outline(a.inflation, r)));
            callbacks.progress(count, &a.name);
            callbacks.on_packed(&ArrangePolygon { priority: a.priority, bed_idx: a.bed_idx, ..Default::default() });
        } else {
            a.bed_idx = -1;
        }
    }
    if p.compacted_tower_growth < 0 || !items.iter().any(|a| a.height > p.clearance_height_to_rod as f64) {
        for plate in plates {
            plate.align(items);
        }
    }
}

// rotcalipers.hpp fitIntoBoxRotation never updates prev_rbox inside its visitor.
// Its default extents give a NaN aspect ratio, so lower_prev is always false.
fn fit_rotation(poly: &Polygon, bin: Point) -> f64 {
    let target = bin.x as f64 / bin.y as f64;
    let mut to = 0.;
    MinAreaBoundingBox::visit_convex(&poly.points, |r| {
        if r.fit_aspect_ratio() < target {
            to = r.angle_to_x();
            false
        } else {
            true
        }
    });
    let size = |r| BoundingBox::from_points(&poly.points.iter().map(|v| v.rotated(r)).collect::<Vec<_>>(), true).size();
    let lower = |v: Point| v.x as f64 / (v.y as f64) < target;
    let mut from = 0.;
    loop {
        let mid = (from + to) / 2.;
        let b = size(mid);
        if (b.x < bin.x && b.y < bin.y) || (to - from).abs() <= 1e-4 {
            return mid;
        }
        if lower(size(from)) != lower(b) { to = mid } else { from = mid }
    }
}

// _Box::center halves each endpoint first to extend the integer range.
pub(super) trait NestCenter {
    fn nest_center(self) -> Point;
}
impl NestCenter for BoundingBox {
    fn nest_center(self) -> Point {
        Point::new(self.min.x / 2 + self.max.x / 2, self.min.y / 2 + self.max.y / 2)
    }
}
