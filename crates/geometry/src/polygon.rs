//! Polygon.cpp and ExPolygon.cpp contour and collection operations.
use crate::{
    BoundingBox, Coord, EPSILON, ExPolygon, Line, MultiPoint, Point, Polygon, Scale, Transformation,
};
fn stick(a: Point, b: Point, c: Point) -> bool {
    let u = b - a;
    let v = c - b;
    let d = u.x.wrapping_mul(v.x).wrapping_add(u.y.wrapping_mul(v.y));
    if d > 0 {
        return false;
    }
    if d == 0 {
        return a == b || b == c;
    }
    let cross = u.cross(v);
    cross * cross / u.norm_squared().max(v.norm_squared()) < EPSILON * EPSILON
}
impl Polygon {
    fn turns(&self) -> impl Iterator<Item = (Point, Point, Point)> + '_ {
        let p = &self.points;
        let n = p.len();
        (0..n).map(move |i| {
            let b = p[(i + n - 1) % n];
            (b, b - p[(i + 2 * n - 2) % n], p[i] - b)
        })
    }
    pub fn is_convex(&self) -> bool {
        self.is_valid()
            && self
                .turns()
                .all(|(_, u, v)| u.x.wrapping_mul(v.y).wrapping_sub(u.y.wrapping_mul(v.x)) >= 0)
    }
    pub fn angle_points(&self, threshold: f64, convex: bool) -> Vec<Point> {
        let cos = threshold.next_up().cos();
        self.turns()
            .filter_map(|(p, u, v)| {
                let cross = u.cross(v);
                if cross == 0. || (cross > 0.) != convex {
                    return None;
                }
                if threshold > EPSILON {
                    let (a, b) = (u.norm_squared().sqrt(), v.norm_squared().sqrt());
                    if (u.x as f64 / a) * (v.x as f64 / b) + (u.y as f64 / a) * (v.y as f64 / b)
                        >= cos
                    {
                        return None;
                    }
                }
                Some(p)
            })
            .collect()
    }
    pub fn transformed(&self, t: Transformation) -> Self {
        Self::new(
            self.points
                .iter()
                .map(|p| {
                    let [x, y, _] = t.transform_point([p.x as f64, p.y as f64, 0.]);
                    Point::rounded(x, y)
                })
                .collect(),
        )
    }
    pub fn densify(&mut self, min_length: f32) -> Vec<f32> {
        let mut lengths = self.parameter_by_length();
        if min_length <= 0. {
            return lengths;
        }
        let mut j = 1;
        while j <= self.points.len() {
            let len = lengths[j] - lengths[j - 1];
            if len > min_length {
                let a = self.points[j - 1];
                let v = self.points[j % self.points.len()] - a;
                let r = min_length / len;
                let next = lengths[j - 1] + min_length;
                if next == lengths[j - 1] {
                    break;
                }
                self.points.insert(
                    j,
                    a + Point::rounded((r * v.x as f32) as f64, (r * v.y as f32) as f64),
                );
                lengths.insert(j, next)
            }
            j += 1
        }
        lengths
    }
    pub fn matches(&self, b: &Self) -> bool {
        if self.points.len() != b.points.len() {
            return false;
        }
        let Some(&p) = b.points.first() else {
            return true;
        };
        self.find_point(p, 0.).is_some_and(|i| {
            self.points[i..]
                .iter()
                .chain(&self.points[..i])
                .eq(&b.points)
        })
    }
    pub fn remove_same_neighbor(&mut self) -> bool {
        let n = self.points.len();
        self.points.dedup();
        if self.points.first() == self.points.last() {
            self.points.pop();
        }
        n != self.points.len()
    }
    pub fn remove_sticks(&mut self) -> bool {
        let p = &mut self.points;
        let n = p.len();
        if n < 3 {
            return false;
        }
        let mut j = 1;
        for i in 1..n - 1 {
            if !stick(p[j - 1], p[i], p[i + 1]) {
                p[j] = p[i];
                j += 1
            }
        }
        p[j] = p[n - 1];
        p.truncate(j + 1);
        while p.len() >= 3 && stick(p[p.len() - 2], p[p.len() - 1], p[0]) {
            p.pop();
        }
        let modified = n != p.len();
        // Upstream does not update the return flag for removals at the front.
        while p.len() >= 3 && stick(p[p.len() - 1], p[0], p[1]) {
            p.remove(0);
        }
        modified
    }
    pub fn remove_collinear(&mut self, scale: Scale) {
        let n = self.points.len();
        if n < 3 {
            return;
        }
        let mut pp = Vec::with_capacity(n + 2);
        pp.push(self.points[n - 1]);
        pp.append(&mut self.points);
        pp.push(pp[1]);
        let mut i = 0;
        while i < n {
            let mut k = i + 1;
            while k <= n && Line::new(pp[i], pp[k + 1]).distance_to(pp[k]) < scale.scaled_epsilon()
            {
                k += 1
            }
            if k > n {
                break;
            }
            if i > 0 {
                self.points.push(pp[i])
            }
            i = k;
        }
        self.points.push(pp[i])
    }
    pub fn circle_segments(radius: f64, n: usize) -> Self {
        let step = std::f64::consts::TAU / n as f64;
        Self::new(
            (0..n)
                .map(|i| {
                    let (s, c) = (step * i as f64).sin_cos();
                    Point::new((c * radius) as Coord, (s * radius) as Coord)
                })
                .collect(),
        )
    }
}
impl ExPolygon {
    pub fn matches(&self, b: &Self) -> bool {
        self.holes.len() == b.holes.len()
            && self.contours().zip(b.contours()).all(|(a, b)| a.matches(b))
    }
    pub fn extents(&self) -> BoundingBox {
        BoundingBox::from_points(&self.contour.points, false)
    }
    pub fn extents_rotated(&self, angle: f64) -> BoundingBox {
        let mut b = BoundingBox::default();
        let (s, c) = angle.sin_cos();
        for p in &self.contour.points {
            b.merge(p.rotated_cs(c, s))
        }
        b
    }
    pub fn remove_sticks(&mut self) -> bool {
        if self.contour.remove_sticks() {
            return true;
        }
        let mut modified = false;
        self.holes.retain_mut(|h| {
            modified |= h.remove_sticks();
            h.is_valid()
        });
        modified
    }
}
pub fn project_onto_expolygons(polys: &[ExPolygon], p: Point) -> Option<Point> {
    polys
        .iter()
        .flat_map(ExPolygon::contours)
        .filter_map(|c| c.projection(p))
        .min_by(|&a, &b| (p - a).norm_squared().total_cmp(&(p - b).norm_squared()))
}
pub fn has_duplicate_points(polys: &[ExPolygon]) -> bool {
    let mut seen = std::collections::HashSet::new();
    polys
        .iter()
        .flat_map(ExPolygon::contours)
        .flat_map(|c| &c.points)
        .any(|p| !seen.insert(*p))
}
pub fn remove_same_neighbors(polys: &mut Vec<ExPolygon>) -> bool {
    let (mut contours, mut holes) = (false, false);
    for poly in polys.iter_mut() {
        contours |= poly.contour.remove_same_neighbor();
        poly.holes.retain_mut(|h| {
            holes |= h.remove_same_neighbor();
            h.is_valid()
        })
    }
    if contours {
        polys.retain(|p| p.contour.is_valid())
    }
    holes || contours
}
pub fn remove_small_and_small_holes(polys: &mut Vec<ExPolygon>, min_area: f64) -> bool {
    let n = polys.len();
    let mut modified = false;
    polys.retain_mut(|p| {
        if p.area().abs() < min_area {
            return false;
        }
        let h = p.holes.len();
        p.holes.retain(|c| c.area().abs() >= min_area);
        modified |= h != p.holes.len();
        true
    });
    modified || polys.len() != n
}
pub fn keep_largest_contour_only(polys: &mut Vec<ExPolygon>) {
    if polys.len() > 1 {
        let mut best = 0.;
        let mut index = 0;
        for (i, p) in polys.iter().enumerate() {
            let a = p.contour.area();
            if a > best {
                best = a;
                index = i
            }
        }
        polys.swap(0, index);
        polys.truncate(1)
    }
}
