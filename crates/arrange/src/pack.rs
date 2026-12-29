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
    /// The same for the hull of a pile, which the original leaves empty for up to three points.
    fn overfit_pile(&self, points: Vec<Point>) -> f64 {
        match self {
            Self::Irregular(_) if points.len() <= 3 => 1.,
            Self::Irregular(_) => self.overfit(&convex_hull(points).points),
            _ => self.overfit(&points),
        }
    }
    /// `NfpPlacer::overfit`: how much too large the outline is, at most 0 if it fits somewhere.
    fn overfit(&self, points: &[Point]) -> f64 {
        let bin = self.bounds();
        let b = BoundingBox::from_points(points, true);
        match self {
            Self::Circle(_, r) => subplex::circle(points).1 - r,
            Self::Irregular(poly) => {
                let shift = bin.nest_center() - b.nest_center();
                let moved: Vec<_> = points.iter().map(|&v| v + shift).collect();
                if covers(poly, &moved) { -1. } else { 1. }
            }
            _ => {
                let excess = b.size() - bin.size();
                excess.x.max(0) as f64 + excess.y.max(0) as f64
            }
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
struct Placed {
    poly: Polygon,
    b: BoundingBox,
    /// The item, none for what was there before.
    index: Option<usize>,
    meta: ArrangePolygon,
    area: f64,
}
impl Placed {
    fn new(a: &ArrangePolygon, index: Option<usize>, mut poly: Polygon) -> Self {
        for v in &mut poly.points {
            *v += a.translation;
        }
        Self { b: poly.extents(), area: nest_area(&a.outline(a.inflation, 0.)), poly, index, meta: a.clone() }
    }
    fn translate(&mut self, d: Point) {
        for v in &mut self.poly.points {
            *v += d;
        }
        self.b.translate(d);
        self.meta.translation += d;
    }
}
/// Whether the bed holds the whole convex outline, not just its corners (`boost::geometry::within`).
fn covers(bed: &Polygon, outline: &[Point]) -> bool {
    let edges = |points: &[Point]| -> Vec<(Point, Point)> {
        points.iter().copied().zip(points.iter().copied().cycle().skip(1)).collect()
    };
    if outline.is_empty() || !outline.iter().all(|&v| bed.contains(v, true)) {
        return false;
    }
    let own = edges(outline);
    // A corner of the bed inside the outline, or an edge of the bed all the way through it.
    let turn = |(a, b): (Point, Point), v: Point| cross_sign(b - a, v - a);
    let within = |v: Point| own.iter().all(|&e| turn(e, v) > 0) || own.iter().all(|&e| turn(e, v) < 0);
    let crosses =
        |a: (Point, Point), b: (Point, Point)| turn(a, b.0) * turn(a, b.1) < 0 && turn(b, a.0) * turn(b, a.1) < 0;
    edges(&bed.points).iter().all(|&e| !within(e.0) && !own.iter().any(|&o| crosses(e, o)))
}
/// `_Item::rotation` leaves equal angles untouched, including opposite zero signs.
fn turn_to(angle: &mut f64, to: f64) {
    if *angle != to {
        *angle = to;
    }
}
fn combined(a: BoundingBox, b: BoundingBox) -> BoundingBox {
    let mut out = a;
    out.merge_box(b);
    out
}
// libnest2d geometry_traits.hpp uses trapezoids, including the closing
// edge first. A shoelace sum can round differently enough to break a
// tie between nearby placement scores in Subplex.
fn nest_area(poly: &Polygon) -> f64 {
    let Some(mut previous) = poly.points.last().copied() else { return 0. };
    let mut sum = 0.;
    for &point in &poly.points {
        sum += (previous.x as f64 + point.x as f64) * (previous.y as f64 - point.y as f64);
        previous = point;
    }
    sum.abs() / 2.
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
    let top = |poly: &Polygon| poly.points.iter().copied().max_by_key(|v| (v.y, v.x));
    let mut edges = Vec::new();
    let mut goal = Point::default();
    for poly in [&fixed, &neg] {
        let Some(highest) = top(poly) else { return Polygon::default() };
        goal += highest;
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
    let mut pos = Point::default();
    let mut pts = vec![pos];
    for d in edges {
        pos += d;
        pts.push(pos);
    }
    // Rounded outlines are not quite convex, so with almost level edges it matters that the original lines up
    // the highest points and not others.
    let mut out = Polygon::new(pts);
    let shift = goal - top(&out).unwrap_or_default();
    for p in &mut out.points {
        *p += shift;
    }
    out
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
/// What the original keeps for each bed (`_NofitPolyPlacer`). Its items are shared between beds and move with them.
#[derive(Default)]
struct Plate {
    score: f64,
    items: Vec<usize>,
    /// The outlines of the accepted items where they were accepted.
    pile: Vec<Point>,
    /// Where items gather once something was there before.
    origin: Option<Point>,
}
#[derive(Clone, Copy)]
struct Trial {
    translation: Point,
    rotation: f64,
    /// None if there is no room at all.
    score: Option<f64>,
}
struct Packer<'a> {
    bed: &'a Bed,
    p: &'a ArrangeParams,
    /// Whether the finished pile moves to the middle.
    aligns: bool,
    /// Where on the bed, from 0 to 1.
    center: [f64; 2],
    items: Vec<Placed>,
}
impl Packer<'_> {
    fn preload(&self, plate: &mut Plate, ids: &[usize]) {
        plate.items.extend(ids);
        if !ids.is_empty() {
            let bin = self.bed.bounds();
            let tower = ids.iter().map(|&i| &self.items[i]).find(|v| v.meta.is_wipe_tower);
            plate.origin = Some(match tower {
                Some(v) => v.b.nest_center(),
                None if self.p.is_seq_print || self.p.is_belt => bin.min,
                None => bin.nest_center(),
            });
        }
    }
    /// `clearItems` for everything that was there before except prime towers.
    fn clear(&mut self, plate: &mut Plate) {
        self.align(plate);
        plate.items.retain(|&i| self.items[i].index.is_some() || self.items[i].meta.is_wipe_tower);
    }
    fn trial(&self, plate: &Plate, a: &ArrangePolygon, remaining: usize, total: usize) -> Trial {
        let p = self.p;
        let bin = self.bed.bounds();
        let placed: Vec<&Placed> = plate.items.iter().map(|&i| &self.items[i]).collect();
        let real: Vec<_> = placed.iter().copied().filter(|v| !v.meta.is_virt_object).collect();
        let obstacles: Vec<_> =
            placed.iter().copied().filter(|v| !v.meta.is_bed_exclusion || bed_exclusion_applies(a, &v.meta)).collect();
        let pile = (!plate.pile.is_empty()).then(|| BoundingBox::from_points(&plate.pile, true));
        let bed_area = match self.bed {
            Bed::Circle(_, r) => std::f64::consts::TAU * r * r,
            Bed::Irregular(poly) => nest_area(poly),
            _ => bin.area(),
        };
        let norm = bed_area.sqrt();
        let preloaded = plate.origin.is_some();
        let origin = plate.origin.unwrap_or({
            if p.is_seq_print || matches!(self.bed, Bed::Circle(..) | Bed::Irregular(_)) { bin.min } else { bin.max }
        });
        let big = real.iter().filter(|v| v.area / bed_area > 0.02).map(|v| v.b).reduce(combined);
        let clashes = |v: &Placed| {
            matches!(
                (a.filament_temp_type, v.meta.filament_temp_type),
                (Temperature::Low, Temperature::High) | (Temperature::High, Temperature::Low)
            )
        };
        let mut ids = std::collections::BTreeSet::new();
        for v in &real {
            ids.extend(v.meta.extrude_ids.iter().copied());
        }
        let colors: std::collections::BTreeSet<_> = a.extrude_ids.iter().copied().collect();
        let mixed = !(p.allow_multi_materials_on_same_plate || ids.is_subset(&colors) || colors.is_subset(&ids));
        let extra = colors.difference(&ids).count();
        let area = nest_area(&a.outline(a.inflation, 0.));
        let turns = if p.allow_rotations { 4 } else { 1 };
        let angle_of = |turn: usize| a.rotation + [0., PI / 4., PI / 2., 3. * PI / 4.][turn];
        let mut rotation = a.rotation;
        let regions_of = |poly: &Polygon| feasible(bin, poly, obstacles.iter().map(|o| o.poly.clone()));
        if placed.iter().all(|v| v.meta.is_virt_object && !v.meta.is_wipe_tower) {
            let initial = |angle: f64| {
                let poly = a.outline(a.inflation, angle);
                let b = poly.extents();
                let low = bin.min + Point::new(10, 10) - b.min;
                let high = bin.max - Point::new(10, 10) - b.max;
                let mut v = if p.is_seq_print || p.is_belt { low } else { high };
                if p.is_belt && p.belt_reversed {
                    if p.belt_axis == 1 { v.y = high.y } else { v.x = high.x }
                }
                let blocked = !placed.is_empty() && !regions_of(&poly).iter().any(|r| r.contains(v, true));
                let points: Vec<_> = poly.points.iter().map(|&q| q + v).collect();
                (v, self.bed.overfit(&points), f64::from(blocked))
            };
            let (mut to, miss, blocked) = initial(rotation);
            let (mut angle, mut least) = (rotation, miss + blocked);
            for turn in 0..turns {
                turn_to(&mut rotation, angle_of(turn));
                let (v, miss, blocked) = initial(rotation);
                if miss + blocked < least {
                    (to, angle, least) = (v, rotation, miss);
                }
            }
            turn_to(&mut rotation, angle);
            if least <= 0. {
                return Trial { translation: to, rotation, score: Some(0.2) };
            }
        }
        let mut best = None;
        for turn in 0..turns {
            turn_to(&mut rotation, angle_of(turn));
            let poly = a.outline(a.inflation, rotation);
            let b = poly.extents();
            let regions = regions_of(&poly);
            let with_pile = |d: Point| -> Vec<Point> {
                poly.points.iter().map(|&v| v + d).chain(plate.pile.iter().copied()).collect()
            };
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
                // These are only large, not infinite, so that the search still finds its way out.
                if p.is_seq_print {
                    let rod = p.clearance_height_to_rod as f64;
                    let blocks_row = |v: &&Placed| {
                        if bb.max.y < v.b.min.y {
                            a.height > rod
                        } else if bb.max.y.min(v.b.max.y) > bb.min.y.max(v.b.min.y) {
                            (if bb.min.x < v.b.min.x { a.height } else { v.meta.height }) > rod
                        } else {
                            false
                        }
                    };
                    for _ in real.iter().filter(|v| clashes(v)) {
                        cost += LARGE_COST_TO_REJECT * 1.1;
                    }
                    let row = f64::from(real.iter().any(blocks_row));
                    let lid = f64::from(real.iter().any(|v| v.meta.height > p.clearance_height_to_lid as f64));
                    cost += LARGE_COST_TO_REJECT * 1.2 * row + LARGE_COST_TO_REJECT * 1.2 * lid;
                } else {
                    let mut heights = 0.;
                    let mut count = 0.;
                    for v in &real {
                        count += 1.;
                        heights += (1. - (a.height - v.meta.height).abs() / p.printable_height as f64)
                            * (c.distance_to(v.b.nest_center()) / norm);
                        if clashes(v) {
                            cost += LARGE_COST_TO_REJECT;
                            break;
                        }
                    }
                    if count > 0. {
                        cost += heights / count;
                    }
                }
                if p.compacted_tower_growth >= 0 && a.height > p.clearance_height_to_rod as f64 {
                    for v in placed.iter().filter(|v| v.meta.is_wipe_tower) {
                        let grow = v.meta.inflation + p.compacted_tower_growth;
                        if (bb.min.y + a.inflation).max(v.b.min.y + grow)
                            - (bb.max.y - a.inflation).min(v.b.max.y - grow)
                            < p.scale.scaled_f32(p.clearance_dist_to_rod)
                        {
                            cost += LARGE_COST_TO_REJECT * 1.2;
                        }
                    }
                }
                if mixed {
                    cost += LARGE_COST_TO_REJECT * 1.3;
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
                if !preloaded
                    && let Bed::Circle(_, r) = self.bed
                    && area / bed_area > 0.02
                {
                    let pts: Vec<_> = poly.points.iter().map(|&v| v + d).chain(plate.pile.iter().copied()).collect();
                    let miss = (subplex::circle(&pts).1 - r).max(0.);
                    cost += miss * miss;
                }
                if !preloaded && let Bed::Irregular(shape) = self.bed {
                    let points = with_pile(d);
                    if !(p.is_seq_print || p.is_belt) {
                        cost += self.bed.overfit_pile(points).max(0.);
                    } else if points.len() <= 3 || !covers(shape, &convex_hull(points).points) {
                        cost += LARGE_COST_TO_REJECT;
                    }
                }
                // NfpPlacer::overfit applies during optimization. At infinite-bed
                // scale a rounded edge sample can miss the envelope by one unit.
                if !preloaded && matches!(self.bed, Bed::Box(_) | Bed::Infinite(_)) {
                    let excess = full.size() - bin.size();
                    let miss = (excess.x.max(0) + excess.y.max(0)) as f64;
                    cost += miss * miss;
                    if cost > LARGE_COST_TO_REJECT {
                        cost = 1.5 * LARGE_COST_TO_REJECT;
                    }
                }
                if preloaded {
                    let excess = combined(full, bin).area() - bin.area();
                    if excess > 0. {
                        cost += excess;
                    }
                }
                cost
            };
            let mut own = None;
            for path in regions.iter().flat_map(|r| r.contours()) {
                if let Some((d, s)) = search(path, p, score)
                    && own.is_none_or(|(_, old)| s < old)
                    && self.bed.overfit_pile(with_pile(d)) <= 0.
                {
                    own = Some((d, s));
                }
            }
            if let Some((d, s)) = own
                && best.is_none_or(|(_, _, old)| s < old)
            {
                best = Some((d, angle_of(turn), s));
            }
        }
        let (translation, angle, score) =
            best.map_or((Point::default(), a.rotation, None), |(d, r, s)| (d, r, Some(s)));
        turn_to(&mut rotation, angle);
        Trial { translation, rotation, score }
    }
    /// `NfpPlacer::finalAlign`
    fn align(&mut self, plate: &Plate) {
        let bin = self.bed.bounds();
        if plate.items.is_empty() || !self.aligns {
            return;
        }
        let placed: Vec<&Placed> = plate.items.iter().map(|&i| &self.items[i]).collect();
        if let Bed::Circle(c, _) = self.bed {
            let pts: Vec<_> = placed.iter().flat_map(|v| v.poly.points.iter().copied()).collect();
            // The hull of a single triangle comes out empty.
            let d = *c - if pts.len() <= 3 { Point::default() } else { subplex::circle(&pts).0 };
            for &i in &plate.items {
                self.items[i].translate(d);
            }
            return;
        }
        if placed.iter().all(|v| v.index.is_none()) {
            return;
        }
        let b = placed.iter().filter(|v| !v.meta.is_virt_object).map(|v| v.b).reduce(combined).unwrap_or_default();
        let target =
            bin.min + Point::rounded(bin.size().x as f64 * self.center[0], bin.size().y as f64 * self.center[1]);
        let mut d = target - b.nest_center();
        let on_bin = |lo: i64, hi: i64, bin_lo: i64, bin_hi: i64, shift: i64| {
            if hi - lo >= bin_hi - bin_lo {
                (bin_lo + bin_hi) / 2 - (lo + hi) / 2
            } else {
                shift.max(bin_lo - lo).min(bin_hi - hi)
            }
        };
        d.x = on_bin(b.min.x, b.max.x, bin.min.x, bin.max.x, d.x);
        d.y = on_bin(b.min.y, b.max.y, bin.min.y, bin.max.y, d.y);
        let (moving, fixed): (Vec<_>, Vec<_>) = placed.iter().copied().partition(|v| v.index.is_some());
        let fixed: Vec<_> = fixed
            .into_iter()
            .filter(|v| !v.meta.is_bed_exclusion || moving.iter().any(|m| bed_exclusion_applies(&m.meta, &v.meta)))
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
        for &i in &plate.items {
            if !self.items[i].meta.is_virt_object {
                self.items[i].translate(d);
            }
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
    let solid = order.clone();
    let given = items.iter().map(placement).collect::<Vec<_>>();
    let mut areas = vec![0.; items.len()];
    for &i in &order {
        let a = &mut items[i];
        // `_Item::area` measures the shape before it is turned, which rounds its corners.
        areas[i] = nest_area(&a.outline(a.inflation, 0.));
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
    // A place this close to the middle is the middle.
    let center = if p.align_center.iter().any(|c| (c - 0.5).abs() > 0.001) { p.align_center } else { [0.5; 2] };
    let aligns = (p.do_final_align || center != [0.5; 2])
        && (p.compacted_tower_growth < 0 || !items.iter().any(|a| a.height > p.clearance_height_to_rod as f64));
    let mut packer = Packer { bed, p, aligns, center, items: vec![] };
    let mut add = |v: &ArrangePolygon| {
        let mut v = v.clone();
        v.inflation -= p.scale.scaled(2. * EPSILON);
        let v = Placed::new(&v, None, v.outline(v.inflation, v.rotation));
        let inside = v.meta.is_virt_object || v.b.overlap(bed.bounds());
        packer.items.push(v);
        (packer.items.len() - 1, inside)
    };
    let mut fixed_on: Vec<Vec<usize>> = vec![];
    for v in fixed.iter().filter(|v| v.poly.contour.points.len() >= 3) {
        let (id, inside) = add(v);
        if inside {
            let bed = v.bed_idx.max(0) as usize;
            fixed_on.resize_with(fixed_on.len().max(bed + 1), Vec::new);
            fixed_on[bed].push(id);
        }
    }
    let excluded: Vec<usize> =
        p.excluded_regions.iter().filter(|v| v.poly.contour.points.len() >= 3).map(|v| add(v).0).collect();
    let on_bed = |number: usize| fixed_on.get(number).map_or(&[][..], Vec::as_slice);

    // Some do not even fit on an empty bed.
    let mut empty = Plate::default();
    packer.preload(&mut empty, &excluded);
    for &i in &order {
        if callbacks.stopped() {
            break;
        }
        if areas[i] <= 0. || packer.trial(&empty, &items[i], 0, 1).score.is_none() {
            items[i].bed_idx = -1;
        }
    }
    packer.align(&empty);

    let total = order.len() + 2 * fixed.len();
    let mut plates: Vec<Plate> = vec![];
    let mut count = 0;
    for (rank, &i) in order.iter().enumerate() {
        if callbacks.stopped() {
            break;
        }
        let a = &mut items[i];
        if a.bed_idx < 0 {
            continue;
        }
        const MAX_PLATES: usize = 36;
        let mut first: Option<(usize, Trial)> = None;
        let mut choice: Option<(usize, Trial, f64)> = None;
        // Whether it was tried again with only the excluded parts of the bed in the way.
        let mut retried = false;
        let mut at = 0;
        loop {
            while at < plates.len() && !callbacks.stopped() {
                let trial = packer.trial(&plates[at], a, order.len() - rank - 1, total);
                // The next bed gets the item as this one has turned it.
                (a.translation, a.rotation) = (trial.translation, trial.rotation);
                if let Some(score) = trial.score.filter(|s| *s < LARGE_COST_TO_REJECT) {
                    first.get_or_insert((at, trial));
                    let combined = plates.iter().fold(score, |sum, b| sum + b.score);
                    if choice.as_ref().is_none_or(|(_, _, best)| combined < *best) {
                        choice = Some((at, trial, combined));
                    }
                }
                at += 1;
            }
            // The original would go on for ever with an item that no bed takes.
            let first_at = first.as_ref().map(|(at, _)| *at);
            if callbacks.stopped() || first_at == Some(MAX_PLATES) || choice.is_none() && at > MAX_PLATES {
                a.bed_idx = -1;
                break;
            }
            // There is no plate after the last one, however well it would suit.
            let best = choice.take().map(|(idx, trial, _)| (idx, trial));
            let best = if best.as_ref().is_some_and(|(idx, _)| *idx == MAX_PLATES) { first.take() } else { best };
            if let Some((idx, trial)) = best {
                (a.bed_idx, a.itemid) = (idx as i32, count);
                (a.translation, a.rotation) = (trial.translation, trial.rotation);
                count += 1;
                let new = Placed::new(a, Some(i), a.outline(a.inflation, a.rotation));
                plates[idx].score += trial.score.unwrap_or_default();
                plates[idx].pile.extend(&new.poly.points);
                plates[idx].items.push(packer.items.len());
                packer.items.push(new);
                callbacks.progress(count, &a.name);
                callbacks.on_packed(&ArrangePolygon { priority: a.priority, bed_idx: a.bed_idx, ..Default::default() });
                if retried {
                    let last = plates.len() - 1;
                    packer.clear(&mut plates[idx]);
                    packer.preload(&mut plates[idx], on_bed(last));
                }
                break;
            }
            if let Some(last) = plates.last_mut().filter(|v| v.items.iter().all(|&i| packer.items[i].index.is_none())) {
                packer.clear(last);
                if !retried {
                    retried = true;
                    packer.preload(last, &excluded);
                    at -= 1;
                    continue;
                }
                packer.preload(last, on_bed(at - 1));
            }
            let mut new = Plate::default();
            packer.preload(&mut new, on_bed(plates.len()));
            plates.push(new);
            at = plates.len() - 1;
        }
    }
    for plate in &plates {
        packer.align(plate);
    }
    for v in &packer.items {
        if let Some(i) = v.index {
            items[i].translation = v.meta.translation;
        }
    }
    // The original leaves out items without an outline, such as objects of nothing but modifiers. It then gives the
    // places to the first items of the list, whichever they are, and the last ones keep what they had.
    if solid.len() < items.len() {
        let places = solid.into_iter().map(|i| placement(&items[i])).collect::<Vec<_>>();
        let rest = given.into_iter().skip(places.len());
        for (a, place) in items.iter_mut().zip(places.into_iter().chain(rest)) {
            (a.translation, a.rotation, a.bed_idx, a.itemid) = place;
        }
    }
}
fn placement(a: &ArrangePolygon) -> (Point, f64, i32, usize) {
    (a.translation, a.rotation, a.bed_idx, a.itemid)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: i64, y: i64, w: i64, h: i64) -> Vec<Point> {
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Point::new(x, y)).to_vec()
    }
    fn item(points: Vec<Point>) -> ArrangePolygon {
        ArrangePolygon {
            poly: ExPolygon { contour: Polygon::new(points), holes: vec![] },
            bed_idx: 0,
            ..Default::default()
        }
    }

    #[test]
    fn a_notch_in_the_bed_is_not_part_of_it() {
        let corners = [(0, 0), (100, 0), (100, 100), (60, 100), (60, 40), (40, 40), (40, 100), (0, 100)];
        let bed = Polygon::new(corners.map(|(x, y)| Point::new(x, y)).to_vec());
        assert!(!covers(&bed, &square(20, 60, 60, 20)));
        assert!(!covers(&bed, &square(20, 20, 60, 60)));
        assert!(covers(&bed, &square(0, 0, 100, 40)));
        assert!(covers(&bed, &square(60, 0, 40, 100)));
        assert!(!covers(&bed, &[]));
    }

    #[test]
    fn a_target_next_to_the_middle_is_the_middle() {
        let mm = 1_000_000;
        let bed = Bed::from_points(square(0, 0, 200 * mm, 200 * mm), Scale::Standard);
        for (at, expected) in [(0.5005, 100 * mm), (0.502, 100 * mm + mm * 2 / 5)] {
            let mut items = [item(square(-5 * mm, -5 * mm, 10 * mm, 10 * mm))];
            let p = ArrangeParams { align_center: [at, 0.5], do_final_align: true, ..Default::default() };
            arrange(&mut items, &[], &bed, &p, &mut ());
            assert_eq!(items[0].translation.x, expected);
        }
    }

    #[test]
    fn places_go_to_the_first_items_when_one_has_no_outline() {
        let mm = 1_000_000;
        let bed = Bed::from_points(square(0, 0, 200 * mm, 200 * mm), Scale::Standard);
        let p = ArrangeParams { align_center: [0.5, 0.5], do_final_align: true, ..Default::default() };
        let block = || item(square(-5 * mm, -5 * mm, 10 * mm, 10 * mm));
        let mut alone = [block(), block()];
        arrange(&mut alone, &[], &bed, &p, &mut ());
        let mut last = block();
        (last.translation, last.itemid) = (Point::new(7, 9), 5);
        let mut items = [block(), item(vec![]), last];
        arrange(&mut items, &[], &bed, &p, &mut ());
        assert_eq!(items[..2].iter().map(placement).collect::<Vec<_>>(), alone.each_ref().map(placement));
        assert_eq!(placement(&items[2]), (Point::new(7, 9), 0., 0, 5));
    }
}
