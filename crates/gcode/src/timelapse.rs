//! TimelapsePosPicker.cpp. Instances carry the same unscaled boxes used by PrintInstance.
use orca_clipper2::libstdcxx_sort::{pop_heap_by, push_heap_by, sort_by};
use orca_config::{
    enums::{PrintSequence, TimelapseType},
    static_config::PrintConfig,
};
use orca_geometry::*;

pub fn pick_candidate(
    from: Point,
    safe: &[ExPolygon],
    blocked: &[ExPolygon],
    check: bool,
    far: Option<Point>,
    scale: Scale,
) -> Point {
    if safe.iter().any(|p| p.contains(from, true)) {
        return from;
    }
    let step = scale.scale(5.);
    let l1 = |p: Point| (p.x.abs() + p.y.abs()) as f64;
    let penalty = |p: Point| far.map_or_else(|| l1(from - p) - (1. / 3.) * l1(p), |q| l1(q - p));
    let cmp = |a: &(f64, Point), b: &(f64, Point)| a.0.partial_cmp(&b.0).unwrap();
    let mut heap = Vec::with_capacity(6);
    for line in safe.iter().flat_map(ExPolygon::lines) {
        let v = line.vector();
        let length = l1(v);
        let mut best = (penalty(line.a), line.a);
        if length >= step {
            let dx = (v.x as f64 * step / length) as i64;
            let dy = (v.y as f64 * step / length) as i64;
            for i in 1..=(length / step) as i64 {
                let q = line.a + Point::new(dx * i, dy * i);
                let score = penalty(q);
                if score < best.0 {
                    best = (score, q);
                }
            }
        }
        heap.push(best);
        push_heap_by(&mut heap, cmp);
        if heap.len() > 5 {
            pop_heap_by(&mut heap, cmp);
            heap.pop();
        }
    }
    for n in (2..=heap.len()).rev() {
        pop_heap_by(&mut heap[..n], cmp);
    }
    for (_, q) in heap {
        if !check || intersection_pl(&Polyline::new(vec![from, q]), blocked).is_empty() {
            return q;
        }
    }
    Point::default()
}

#[derive(Default)]
pub struct Object {
    pub instances: Vec<BoundingBoxf3>,
    pub raft_height: f64,
}
pub struct Context<'a> {
    pub position: Point,
    pub print_z: f64,
    pub layer_object: usize,
    pub picture_tool: usize,
    pub current_tool: usize,
    pub printed: Option<&'a [usize]>,
    pub farthest: Option<Point>,
}
pub struct TimelapsePosPicker {
    bed: Polygon,
    area: Vec<Vec<ExPolygon>>,
    height: i64,
    width: i64,
    offset: Point,
    by_object: bool,
    smooth: bool,
    rod: i32,
    radius: f64,
    liftable: Option<(usize, i32)>,
    boxes: Vec<Vec<BoundingBoxf3>>,
    cached: Option<Point>,
    scale: Scale,
}
fn rectangle(b: BoundingBoxf3, s: Scale) -> Polygon {
    let point = |v: [f64; 3]| Point::rounded(s.scale(v[0]), s.scale(v[1]));
    BoundingBox::new(point(b.min), point(b.max)).polygon()
}
fn overlaps(b: BoundingBoxf3, lo: f32, hi: f32) -> bool {
    (b.min[2] as i32) <= hi as i32 && (lo as i32) <= b.max[2] as i32
}
impl TimelapsePosPicker {
    /// Exclusions and wipe tower footprint are scaled and relative to the plate.
    pub fn new(
        c: &PrintConfig,
        scale: Scale,
        offset: Point,
        objects: &[Object],
        excluded: &[Polygon],
        tower: &Polygon,
    ) -> Self {
        let polygon =
            |pts: &[[f64; 2]]| Polygon::new(pts.iter().map(|&[x, y]| Point::new_scale(scale, x, y)).collect());
        let bed = polygon(&c.printable_area);
        let max = BoundingBox::from_points(&bed.points, false).max;
        let heights = &c.extruder_printable_height;
        let liftable = (c.nozzle_diameter.len() > 1 && heights.len() > 1)
            .then(|| (usize::from(heights[0] >= heights[1]), (heights[0] - heights[1]).abs() as i32));
        let boxes = objects
            .iter()
            .map(|o| {
                o.instances
                    .iter()
                    .map(|&b| {
                        let mut b = b;
                        b.max[2] += o.raft_height;
                        for (i, v) in [offset.x, offset.y].into_iter().enumerate() {
                            b.min[i] -= v as f64;
                            b.max[i] -= v as f64;
                        }
                        b
                    })
                    .collect()
            })
            .collect();
        let mut p = Self {
            bed,
            area: vec![],
            width: scale.unscaled(max.x) as i64,
            height: scale.unscaled(max.y) as i64,
            offset,
            by_object: c.print_sequence == PrintSequence::ByObject,
            smooth: c.timelapse_type == TimelapseType::Smooth,
            rod: c.extruder_clearance_height_to_rod as i32,
            radius: c.extruder_clearance_radius,
            liftable,
            boxes,
            cached: None,
            scale,
        };
        let area = diff_ex(&diff(&p.bed, excluded), &p.expand(tower, true));
        for i in 0..c.nozzle_diameter.len() {
            p.area.push(if let Some(points) = c.extruder_printable_area.get(i) {
                intersection_ex(&area, &polygon(points))
            } else {
                area.clone()
            });
        }
        p
    }
    fn expand(&self, poly: &Polygon, higher: bool) -> Polygon {
        let r = if self.by_object && higher { self.radius } else { self.radius / 2. };
        offset_polygon(poly, self.scale.scale(r) as f32, Join::MITER).into_iter().next().unwrap_or_default()
    }
    fn slices(&self, ctx: &Context<'_>, ids: &[usize], gap: f32) -> Vec<ExPolygon> {
        let z = ctx.print_z as f32;
        let low = (ctx.print_z + gap as f64) as f32;
        if low <= 0. {
            return union_ex(&self.bed);
        }
        let mut parts = vec![];
        for &id in ids {
            for &b in &self.boxes[id] {
                if overlaps(b, low, z) {
                    parts.push(self.expand(&rectangle(b, self.scale), id != ctx.layer_object && b.max[2] > z as f64));
                }
            }
        }
        union_ex(&parts)
    }
    fn camera(&self, ids: &[usize]) -> Vec<Polygon> {
        let mut zone = vec![];
        let pt = |x: f64, y: f64| Point::rounded(self.scale.scale(x.max(0.)), self.scale.scale(y.max(0.)));
        for &id in ids {
            if let Some(&mut_box) = self.boxes[id].first() {
                let mut b = mut_box;
                b.offset(2f64.sqrt() * (self.radius as i32 / 2) as f64);
                zone.push(Polygon::new(vec![
                    Point::default(),
                    pt(b.max[0], b.min[1]),
                    pt(b.max[0], b.max[1]),
                    pt(b.min[0], b.max[1]),
                ]));
            }
        }
        union(&zone)
    }
    fn rods(&self, ids: &[usize], ctx: &Context<'_>) -> Vec<Polygon> {
        let r = self.radius as f32 as f64;
        let mut ranges: Vec<_> = ids
            .iter()
            .filter(|id| ctx.printed.and_then(|p| p.last()) != Some(*id))
            .filter_map(|&id| self.boxes[id].first())
            .filter(|b| b.max[2] >= self.rod as f64 + ctx.print_z)
            .map(|b| (b.min[1] - r, b.max[1] + r))
            .collect();
        if ranges.is_empty() {
            return vec![];
        }
        sort_by(&mut ranges, |a, b| a.partial_cmp(b).unwrap());
        let mut bands = vec![(0, 0)];
        for (lo, hi) in ranges {
            let last = bands.last_mut().unwrap();
            if last.1 as f64 >= lo {
                last.1 = hi as i64;
            } else {
                bands.push((lo as i64, hi as i64));
            }
        }
        if bands.last().unwrap().1 < self.height {
            bands.push((self.height, self.height));
        }
        let y = (self.scale.unscaled(ctx.position.y) - self.offset.y as f64).round() as i64;
        let rect = |lo, hi| {
            BoundingBox::new(
                Point::new_scale(self.scale, 0., lo as f64),
                Point::new_scale(self.scale, self.width as f64, hi as f64),
            )
            .polygon()
        };
        for ab in bands.windows(2) {
            if (ab[0].1..=ab[1].0).contains(&y) {
                return vec![rect(0, ab[0].1), rect(ab[1].0, self.height)];
            }
        }
        vec![self.bed.clone()]
    }
    fn center(&self, ids: &[usize], last: bool) -> Point {
        let mut sum = [0.; 2];
        let mut n = 0;
        for b in ids.iter().flat_map(|&i| self.boxes[i].iter()) {
            let mid = |i: usize| b.min[i].round() as i64 + b.max[i].round() as i64;
            if last {
                return Point::new_scale(self.scale, (mid(0) / 2) as f64, (mid(1) / 2) as f64);
            }
            for (i, x) in sum.iter_mut().enumerate() {
                *x += (mid(i) as f32 / 2.) as f64;
            }
            n += 1;
        }
        Point::new_scale(self.scale, sum[0] / n.max(1) as f64, sum[1] / n.max(1) as f64)
    }
    pub fn pick(&mut self, ctx: &Context<'_>) -> Point {
        let gap = self
            .liftable
            .filter(|&(i, _)| ctx.current_tool != ctx.picture_tool && ctx.picture_tool != i)
            .map_or(0., |(_, h)| h as f32);
        let all: Vec<_> = (0..self.boxes.len()).collect();
        let open = |p: &[ExPolygon]| opening_ex(p, self.scale.scale(5.) as f32, Join::MITER);
        let q = if self.smooth {
            if self.by_object || ctx.print_z < (gap as f64) {
                return Point::default();
            }
            if let Some(q) = self.cached {
                q
            } else {
                let polys: Vec<_> =
                    self.boxes.iter().flatten().map(|&b| self.expand(&rectangle(b, self.scale), true)).collect();
                let avoid = union_ex_with(&union(&polys), &self.camera(&all));
                let area = match &self.area[..] {
                    [a, b, ..] => intersection_ex(a, b),
                    [a] => a.clone(),
                    [] => vec![],
                };
                let safe = open(&diff_ex(&area, &avoid));
                let q = pick_candidate(self.center(&all, false), &safe, &[], false, None, self.scale);
                self.cached = Some(q);
                q
            }
        } else {
            let ids = ctx.printed.unwrap_or(&all);
            let slices = self.slices(ctx, ids, -gap);
            let camera = self.camera(ids);
            let rods = if self.by_object { self.rods(ids, ctx) } else { vec![] };
            let avoid = union_ex_with(&union_ex_with(&slices, &camera), &rods);
            let safe = open(&diff_ex(&self.area[ctx.picture_tool], &avoid));
            let center = if self.by_object && ctx.printed.is_some() && !ids.is_empty() {
                self.center(&ids[ids.len() - 1..], true)
            } else {
                self.center(ids, false)
            };
            let blocked = if self.by_object {
                let other = ctx.printed.map_or(ids, |v| &v[..v.len().saturating_sub(1)]);
                union_ex_with(&self.slices(ctx, other, -gap), &rods)
            } else {
                vec![]
            };
            pick_candidate(center, &safe, &blocked, self.by_object, ctx.farthest, self.scale)
        };
        Point::rounded(self.scale.unscaled(q.x), self.scale.unscaled(q.y))
    }
    pub fn clear_to_x0(&self, ctx: &Context<'_>) -> bool {
        if !self.by_object {
            return true;
        }
        let all: Vec<_> = (0..self.boxes.len()).collect();
        let ids = ctx.printed.unwrap_or(&all);
        let p = ctx.position - Point::new_scale(self.scale, self.offset.x as f64, self.offset.y as f64);
        // All copies of the current object count as current in sequential mode.
        for &i in ids.iter().filter(|i| Some(*i) != ids.last()) {
            for &b in &self.boxes[i] {
                if overlaps(b, (ctx.print_z - 0.5) as f32, (ctx.print_z + 0.5) as f32) {
                    let poly = self.expand(&rectangle(b, self.scale), b.max[2] > ctx.print_z as f32 as f64);
                    let bb = BoundingBox::from_points(&poly.points, false);
                    if (bb.min.y..=bb.max.y).contains(&p.y) && bb.min.x <= p.x {
                        return false;
                    }
                }
            }
        }
        true
    }
}
