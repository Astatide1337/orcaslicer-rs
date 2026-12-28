//! BridgeDetector.cpp
use orca_geometry::*;
use std::f64::consts::PI;

pub struct BridgeDetector<'a> {
    regions: &'a [ExPolygon],
    lower: &'a [ExPolygon],
    spacing: Coord,
    edges: Vec<Polyline>,
    anchors: Vec<ExPolygon>,
    pub angle: f64,
}
fn outlines<'a>(rings: impl Iterator<Item = &'a Polygon>) -> Vec<Polyline> {
    rings.filter_map(|p| p.split_at_index(0)).collect()
}
impl<'a> BridgeDetector<'a> {
    pub fn new(regions: &'a [ExPolygon], lower: &'a [ExPolygon], spacing: Coord) -> Self {
        assert!(spacing > 0);
        let grown = offset(regions, spacing as f32, Join::MITER);
        let contours: Vec<_> = lower.iter().map(|p| p.contour.clone()).collect();
        let edges = intersection_pl(&outlines(grown.iter()), &contours);
        let anchors = intersection_ex(&grown, &union_safety_offset(lower));
        Self { regions, lower, spacing, edges, anchors, angle: -1. }
    }
    fn candidates(&self) -> Vec<f64> {
        let mut angles: Vec<_> = (0..=36).map(|i| i as f64 * (PI / 36.)).collect();
        angles.extend(self.regions.iter().flat_map(ExPolygon::lines).map(Line::direction));
        for edge in &self.edges {
            let a = edge.points[0];
            let b = *edge.points.last().unwrap();
            if a != b {
                angles.push(Line::new(a, b).direction())
            }
        }
        angles.sort_unstable_by(f64::total_cmp);
        angles.dedup_by(|a, b| directions_parallel(*a, *b, PI / 180.));
        if directions_parallel(angles[0], *angles.last().unwrap(), PI / 180.) {
            angles.pop();
        }
        angles
    }
    pub fn detect_angle(&mut self, angle_override: f64) -> bool {
        if self.edges.is_empty() || self.anchors.is_empty() {
            return false;
        }
        let angles = if angle_override == 0. { self.candidates() } else { vec![angle_override] };
        let clip = offset(self.regions, 0.5 * self.spacing as f32, Join::MITER);
        let anchored = |p| self.anchors.iter().any(|r| r.contains(p, true));
        let mut scores = Vec::new();
        for angle in angles {
            let mut bbox = BoundingBox::default();
            for anchor in &self.anchors {
                bbox.merge_box(anchor.extents_rotated(-angle))
            }
            let (s, c) = angle.sin_cos();
            let lines: Vec<_> = (bbox.min.y..=bbox.max.y)
                .step_by(self.spacing as usize)
                .map(|y| {
                    let point = |x| Point::new(x, y).rotated_cs(c, s);
                    Line::new(point(bbox.min.x), point(bbox.max.x))
                })
                .collect();
            let mut total = 0.;
            let mut longest = 0f64;
            for line in intersection_ln(&lines, &clip) {
                if anchored(line.a) && anchored(line.b) {
                    let len = line.length();
                    total += len;
                    longest = longest.max(len)
                }
            }
            scores.push((angle, total, longest));
        }
        orca_clipper2::libstdcxx_sort::sort_by(&mut scores, |a, b| b.1.total_cmp(&a.1));
        let mut best = scores[0];
        if best.1 == 0. {
            return false;
        }
        // The coverage window follows the current winner.
        for &candidate in &scores[1..] {
            if best.1 - candidate.1 >= self.spacing as f64 {
                break;
            }
            if candidate.2 < best.2 {
                best = candidate
            }
        }
        self.angle = if best.0 >= PI { best.0 - PI } else { best.0 };
        true
    }
    pub fn unsupported_edges(&self) -> Vec<Polyline> {
        if self.angle == -1. {
            return Vec::new();
        }
        let grown = offset(self.lower, self.spacing as f32, Join::MITER);
        let mut result = vec![];
        for region in self.regions {
            for edge in diff_pl(&outlines(region.contours()), &grown) {
                for l in edge.lines() {
                    if !directions_parallel(l.direction(), self.angle, 0.) {
                        result.push(Polyline::new(vec![l.a, l.b]))
                    }
                }
            }
        }
        result
    }
}

impl BridgeDetector<'_> {
    pub fn coverage(&self, angle: f64, precise: bool) -> Vec<Polygon> {
        let angle = if angle == -1. { self.angle } else { angle };
        if angle == -1. {
            return vec![];
        }
        let rotation = PI / 2. - angle;
        let mut anchors: Vec<_> = self.anchors.iter().flat_map(ExPolygon::contours).cloned().collect();
        for p in &mut anchors {
            p.rotate(rotation, Point::new(0, 0))
        }
        let mut covered = Vec::new();
        for mut region in self.regions.iter().cloned() {
            region.rotate(rotation, Point::new(0, 0));
            for poly in offset_ex(&region, 0.5 * self.spacing as f32, Join::MITER) {
                let bounds = poly.extents();
                let mut xs = Vec::new();
                let mut inset = 0;
                if precise {
                    let spacing = self.spacing as f32;
                    inset = spacing as Coord / 4;
                    xs.extend((bounds.min.x..bounds.max.x - (spacing / 2.) as Coord).step_by(spacing as usize));
                    xs.push(bounds.max.x);
                } else {
                    xs.extend(poly.contours().flat_map(|p| p.points.iter().map(|q| q.x)));
                    xs.sort_unstable();
                    xs.dedup();
                }
                for pair in xs.windows(2) {
                    let strip = BoundingBox::new(
                        Point::new(pair[0] + inset, bounds.min.y),
                        Point::new(pair[1] - inset, bounds.max.y),
                    )
                    .polygon();
                    for mut piece in intersection(&[strip][..], &poly) {
                        if precise {
                            let hits = intersection(std::slice::from_ref(&piece), &anchors);
                            if hits.len() < 2 {
                                continue;
                            }
                            let mut ys = hits.iter().map(|p| BoundingBox::from_points(&p.points, true).center().y);
                            let first = ys.next().unwrap();
                            let (lo, hi) = ys.fold((first, first), |(l, h), y| (l.min(y), h.max(y)));
                            let b = BoundingBox::from_points(&piece.points, true);
                            let min = b.min.x - (self.spacing / 4 + 1);
                            let max = b.max.x + (self.spacing / 4 + 1);
                            let mid = (min + max) / 2;
                            for p in &mut piece.points {
                                p.y = p.y.clamp(lo, hi);
                                if p.x < mid {
                                    p.x = min
                                } else if p.x > mid {
                                    p.x = max
                                }
                            }
                        } else if intersection_ln(&piece.lines().collect::<Vec<_>>(), &anchors)
                            .iter()
                            .filter(|l| l.length() >= self.spacing as f64)
                            .count()
                            < 2
                        {
                            continue;
                        }
                        covered.push(piece)
                    }
                }
            }
        }
        let mut result = union(&covered);
        for p in &mut result {
            p.rotate(-rotation, Point::new(0, 0))
        }
        result
    }
}

// std::hash<double> on the reference's 64-bit libstdc++.
fn angle_hash(a: f64) -> usize {
    if a == 0. {
        return 0;
    }
    const M: u64 = 0xc6a4a7935bd1e995;
    let mix = |x: u64| x ^ (x >> 47);
    let k = mix(a.to_bits().wrapping_mul(M)).wrapping_mul(M);
    let h = (0xc70f6907 ^ 8u64.wrapping_mul(M) ^ k).wrapping_mul(M);
    mix(mix(h).wrapping_mul(M)) as usize
}
pub fn detect_bridging_direction(real: &[Polygon], anchors: &[Polygon], s: Scale) -> ([f64; 2], f64) {
    let area = diff(real, anchors);
    let edges: Vec<_> = diff_pl(&outlines(area.iter()), &offset(anchors, s.scaled_epsilon() as f32, Join::MITER))
        .iter()
        .flat_map(MultiPoint::lines)
        .collect();
    bridging_direction_from_edges(&edges, &area, s)
}
pub fn bridging_direction_from_edges(lines: &[Line], area: &[Polygon], s: Scale) -> ([f64; 2], f64) {
    if lines.is_empty() {
        let [x, y] = minor_component(area, s);
        let length = (x * x + y * y).sqrt();
        return (if length == 0. { [1., 0.] } else { [(x / length) as f64, (y / length) as f64] }, 0.);
    }
    let mut directions = vec![];
    for l in lines {
        let normal = l.normal();
        let len = l.length();
        let (x, y) = if len == 0. { (0., 0.) } else { (normal.x as f64 / len, normal.y as f64 / len) };
        let key = (y.atan2(x) * 1000.).ceil();
        if !directions.iter().any(|&(angle, _, _)| angle == key) {
            directions.push((key, x, y))
        }
    }
    let mut best = ([1., 1.], f64::MAX);
    for (_, x, y) in crate::arachne::hash_order(directions, |(key, _, _)| angle_hash(key)) {
        let mut cost = 0.;
        for line in lines {
            let d = line.vector();
            cost += (d.x as f64 * x + d.y as f64 * y).abs()
        }
        if cost < best.1 {
            best = ([y, -x], cost)
        }
    }
    best
}

// PrincipalComponents2D.cpp accumulates signed triangle moments in float.
fn minor_component(polys: &[Polygon], s: Scale) -> [f32; 2] {
    let mut area = 0f32;
    let mut centroid = [0f32; 2];
    let mut second = [0f32; 2];
    let mut covariance = 0f32;
    let mm = |p: Point| [s.unscaled(p.x) as f32, s.unscaled(p.y) as f32];
    for poly in polys {
        for i in 2..poly.points.len() {
            let [a, b, c] = [poly.points[0], poly.points[i - 1], poly.points[i]].map(mm);
            let sign = if (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]) > 0. { 1. } else { -1. };
            let det = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs();
            area += sign * (det * 0.5);
            for k in 0..2 {
                let (x, y, z) = (a[k], b[k], c[k]);
                centroid[k] += sign * (det * (x + y + z) / 6.);
                second[k] += sign * (det * (x * x + y * y + y * z + z * z + x * (y + z)) / 12.);
            }
            covariance += sign
                * (det
                    * (1. / 24.)
                    * (a[1] * (b[0] + c[0])
                        + a[0] * (2. * a[1] + b[1] + c[1])
                        + b[1] * c[0]
                        + b[0] * c[1]
                        + 2. * b[0] * b[1]
                        + 2. * c[0] * c[1]));
        }
    }
    if area <= 0. {
        return [0.; 2];
    }
    let [u, v] = centroid.map(|x| x / area);
    let x = second[0] / area - u * u;
    let y = second[1] / area - v * v;
    let cov = (covariance / area - u * v) as f64;
    if cov.abs() < EPSILON {
        return if y > x { [x, 0.] } else { [0., y] };
    }
    let root = (((x - y) * (x - y)) as f64 + 4. * cov * cov).sqrt();
    let eigen = (0.5 * ((x + y) as f64 - root)) as f32;
    [((eigen - y) as f64 / cov) as f32, 1.]
}
