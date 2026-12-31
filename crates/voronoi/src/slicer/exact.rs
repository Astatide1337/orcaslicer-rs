//! Geometry/VoronoiUtilsCgal.cpp. Every finite binary64 is an integer
//! multiple of 2^-1074. A common positive scale preserves orientation.
//! A chord scales by S and a tangent by S^3, hence every determinant
//! is multiplied by S^2, S^4 or S^6. No division or rounding is needed.
use super::*;
use num_bigint::{
    BigInt as Z,
    Sign::{self, *},
};
use std::ops::{Add, Mul, Neg, Sub};
type V = [Z; 2];
fn integer(x: f64, shift: usize) -> Z {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 2047) as usize;
    let mantissa = (bits & ((1 << 52) - 1)) | ((exponent != 0) as u64) << 52;
    let value = Z::from(mantissa) << exponent.saturating_sub(1 + shift);
    if bits >> 63 == 0 { value } else { -value }
}
fn vertex(v: &Vertex, shift: usize) -> V {
    [integer(v.x(), shift), integer(v.y(), shift)]
}
fn point(p: Point, shift: usize) -> V {
    p.map(|x| integer(x as f64, shift))
}
fn sub(a: &V, b: &V) -> V {
    [&a[0] - &b[0], &a[1] - &b[1]]
}
fn dot(a: &V, b: &V) -> Z {
    &a[0] * &b[0] + &a[1] * &b[1]
}
fn turn(a: &V, b: &V) -> Sign {
    (&a[0] * &b[1] - &a[1] * &b[0]).sign()
}
fn direction(d: &Diagram, e: EdgeId, segments: &[Segment], shift: usize) -> Option<V> {
    let [a, b] = points(d, e)?;
    if !is_finite(a) || !is_finite(b) {
        return None;
    }
    let p = vertex(a, shift);
    let chord = sub(&vertex(b, shift), &p);
    let edge = d.edge(e).ok()?;
    if edge.is_linear() {
        return Some(chord);
    }
    let mut left = d.cell(edge.cell().ok()?).ok()?;
    let mut right = d.cell(d.edge(edge.twin().ok()?).ok()?.cell().ok()?).ok()?;
    if !left.contains_point() {
        std::mem::swap(&mut left, &mut right)
    }
    let f = point(source_point(left, segments)?, shift);
    let [u, v] = ends(source_segment(right, segments)?).map(|p| point(p, shift));
    let line = sub(&v, &u);
    let length = dot(&line, &line);
    let projection = dot(&line, &sub(&p, &u));
    let [x, y] = std::array::from_fn(|i| (&f[i] - &u[i]) * &length - &line[i] * &projection);
    Some(if turn(&chord, &sub(&f, &p)) == Minus { [-y, x] } else { [y, -x] })
}
/// Arithmetic that knows how far from the exact result it can be.
trait Near: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Neg<Output = Self> {
    fn exact(x: f64) -> Self;
    /// `None` if the sign is not certain.
    fn sign(self) -> Option<Sign>;
}
fn certain(x: f64, error: f64) -> Option<Sign> {
    (x.abs() > error).then_some(if x > 0. { Plus } else { Minus })
}
/// Covers the rounding of the few additions that make up an error itself,
/// and any underflow.
fn widen(error: f64) -> f64 {
    error * (1. + 16. * f64::EPSILON) + 1e-280
}
/// One double and its error.
#[derive(Clone, Copy)]
struct Single(f64, f64);
impl Near for Single {
    fn exact(x: f64) -> Self {
        Self(x, 0.)
    }
    fn sign(self) -> Option<Sign> {
        certain(self.0, self.1)
    }
}
impl Add for Single {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        let x = self.0 + b.0;
        Self(x, widen(self.1 + b.1 + x.abs() * f64::EPSILON))
    }
}
impl Mul for Single {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        let x = self.0 * b.0;
        Self(x, widen(self.0.abs() * b.1 + b.0.abs() * self.1 + self.1 * b.1 + x.abs() * f64::EPSILON))
    }
}
impl Neg for Single {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0, self.1)
    }
}
impl Sub for Single {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        self + -b
    }
}
/// The sum of two doubles, for twice the digits, and its error.
#[derive(Clone, Copy)]
struct Double(f64, f64, f64);
/// The rounded sum and exactly what rounding took away (Knuth).
fn sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let c = s - a;
    (s, (a - (s - c)) + (b - c))
}
/// The rounded product and exactly what rounding took away (Dekker).
fn product(a: f64, b: f64) -> (f64, f64) {
    let split = |x: f64| {
        let c = 134_217_729. * x;
        let high = c - (c - x);
        (high, x - high)
    };
    let (p, (ah, al), (bh, bl)) = (a * b, split(a), split(b));
    (p, al * bl - (((p - ah * bh) - al * bh) - ah * bl))
}
impl Near for Double {
    fn exact(x: f64) -> Self {
        Self(x, 0., 0.)
    }
    fn sign(self) -> Option<Sign> {
        certain(self.0, self.2 + self.1.abs() * (1. + f64::EPSILON))
    }
}
impl Add for Double {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        let (s, t) = sum(self.0, b.0);
        let (x, y) = sum(s, t + (self.1 + b.1));
        let low = t.abs() + self.1.abs() + b.1.abs();
        Self(x, y, widen(self.2 + b.2 + low * 4. * f64::EPSILON))
    }
}
impl Mul for Double {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        let (p, r) = product(self.0, b.0);
        let (c, d) = (self.0 * b.1, self.1 * b.0);
        let (x, y) = sum(p, r + (c + d));
        let low = r.abs() + c.abs() + d.abs();
        let (m, n) = (self.0.abs() + self.1.abs(), b.0.abs() + b.1.abs());
        let error = m * b.2 + n * self.2 + self.2 * b.2 + (self.1 * b.1).abs() + low * 4. * f64::EPSILON;
        Self(x, y, widen(error))
    }
}
impl Neg for Double {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0, -self.1, self.2)
    }
}
impl Sub for Double {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        self + -b
    }
}
fn near_turn<T: Near>(a: [T; 2], b: [T; 2]) -> T {
    a[0] * b[1] - a[1] * b[0]
}
/// `direction` in one of these.
fn near_direction<T: Near>(d: &Diagram, e: EdgeId, segments: &[Segment]) -> Option<[T; 2]> {
    let site = |p: Point| -> Option<[T; 2]> {
        p.iter().all(|x| x.unsigned_abs() < 1 << 53).then(|| p.map(|x| T::exact(x as f64)))
    };
    let minus = |a: [T; 2], b: [T; 2]| [a[0] - b[0], a[1] - b[1]];
    let dot = |a: [T; 2], b: [T; 2]| a[0] * b[0] + a[1] * b[1];
    let [p, q] = points(d, e)?.map(|v| [T::exact(v.x()), T::exact(v.y())]);
    let chord = minus(q, p);
    let edge = d.edge(e).ok()?;
    if edge.is_linear() {
        return Some(chord);
    }
    let mut left = d.cell(edge.cell().ok()?).ok()?;
    let mut right = d.cell(d.edge(edge.twin().ok()?).ok()?.cell().ok()?).ok()?;
    if !left.contains_point() {
        std::mem::swap(&mut left, &mut right)
    }
    let f = site(source_point(left, segments)?)?;
    let [u, v] = ends(source_segment(right, segments)?).map(site);
    let (u, line) = (u?, minus(v?, u?));
    let (length, projection) = (dot(line, line), dot(line, minus(p, u)));
    let [x, y] = std::array::from_fn(|i| (f[i] - u[i]) * length - line[i] * projection);
    Some(if near_turn(chord, minus(f, p)).sign()? == Minus { [-y, x] } else { [y, -x] })
}
/// The answer for one vertex if `T` suffices for it.
fn near_fan<T: Near>(d: &Diagram, ids: &[EdgeId], segments: &[Segment]) -> Option<bool> {
    let dirs = ids.iter().map(|&id| near_direction::<T>(d, id, segments)).collect::<Option<Fan<_>>>()?;
    let unsure = std::cell::Cell::new(false);
    let result = cyclic(&dirs, |&a, &b| {
        near_turn(a, b).sign().unwrap_or_else(|| {
            unsure.set(true);
            NoSign
        })
    });
    (!unsure.get()).then_some(result)
}
type Fan<T> = smallvec::SmallVec<[T; 6]>;

// Strip only common trailing zero bits. Integer sites need at most the
// scale for 1.0, and a subnormal coordinate forces the full exponent range.
fn common_shift(d: &Diagram) -> usize {
    d.vertices()
        .iter()
        .flat_map(|v| [v.x(), v.y()])
        .filter(|&x| x != 0.)
        .map(|x| (((x.to_bits() >> 52) & 2047) as usize).saturating_sub(1))
        .fold(1022, usize::min)
}
// A linear fan usually fits in machine integers after aligning its binary
// exponents. Fall back to BigInt if any coordinate would lose bits.
fn linear_fan(d: &Diagram, ids: &[EdgeId]) -> Option<bool> {
    let mut shift = usize::MAX;
    for &id in ids {
        if !d.edge(id).ok()?.is_linear() {
            return None;
        }
        for v in points(d, id)? {
            for x in [v.x(), v.y()] {
                if x != 0. {
                    shift = shift.min((((x.to_bits() >> 52) & 2047) as usize).saturating_sub(1))
                }
            }
        }
    }
    let scaled = |x: f64| -> Option<i64> {
        if x == 0. {
            return Some(0);
        }
        let bits = x.to_bits();
        let exp = ((bits >> 52) & 2047) as usize;
        let delta = exp.saturating_sub(1) - shift;
        if exp == 2047 || delta > 9 {
            return None;
        }
        let m = (((bits & ((1 << 52) - 1)) | (((exp != 0) as u64) << 52)) << delta) as i64;
        Some(if bits >> 63 == 0 { m } else { -m })
    };
    let mut dirs = Fan::<[i64; 2]>::new();
    for &id in ids {
        let [a, b] = points(d, id)?;
        dirs.push([scaled(b.x())? - scaled(a.x())?, scaled(b.y())? - scaled(a.y())?]);
    }
    Some(cyclic(&dirs, |a, b| match (a[0] as i128 * b[1] as i128).cmp(&(a[1] as i128 * b[0] as i128)) {
        std::cmp::Ordering::Less => Minus,
        std::cmp::Ordering::Equal => NoSign,
        std::cmp::Ordering::Greater => Plus,
    }))
}
fn cyclic<T>(dirs: &[T], turn: impl Fn(&T, &T) -> Sign) -> bool {
    let n = dirs.len();
    if n < 3 {
        return true;
    }
    for i in 0..n {
        let (a, b, c) = (&dirs[(i + n - 1) % n], &dirs[i], &dirs[(i + 1) % n]);
        let ok = match turn(a, b) {
            NoSign => turn(a, c) == Minus,
            Plus => turn(a, c) != Plus || turn(b, c) != Minus,
            Minus => turn(a, c) == Minus || turn(b, c) == Plus,
        };
        if !ok {
            return false;
        }
    }
    true
}
pub fn planar_angle(d: &Diagram, segments: &[Segment]) -> bool {
    let shift = std::cell::OnceCell::new();
    for v in d.vertices() {
        let Ok(start) = v.get_incident_edge() else { continue };
        let ids: Fan<_> = d.edge_rot_next_iterator(start).filter(|&id| vertices(d, id).is_some()).collect();
        if ids.len() < 3 {
            continue;
        }
        let near = near_fan::<Single>(d, &ids, segments).or_else(|| linear_fan(d, &ids));
        if !near.or_else(|| near_fan::<Double>(d, &ids, segments)).unwrap_or_else(|| {
            let shift = *shift.get_or_init(|| common_shift(d));
            let dirs: Vec<_> = ids.iter().filter_map(|&id| direction(d, id, segments, shift)).collect();
            cyclic(&dirs, turn)
        }) {
            return false;
        }
    }
    true
}
fn interior(a: &V, b: &V, p: &V) -> bool {
    let ap = sub(p, a);
    turn(&sub(b, a), &ap) == NoSign && dot(&ap, &sub(p, b)).sign() == Minus
}
/// Diagnostic check of finite straight edges only. Shared endpoints are allowed.
pub fn planar_intersection(d: &Diagram) -> bool {
    let shift = common_shift(d);
    let lines: Vec<_> = d
        .edges()
        .iter()
        .filter(|e| e.is_linear() && e.id() < e.twin().unwrap())
        .filter_map(|e| {
            let [a, b] = points(d, e.id())?;
            (is_finite(a) && is_finite(b)).then(|| [vertex(a, shift), vertex(b, shift)])
        })
        .collect();
    for (i, [a, b]) in lines.iter().enumerate() {
        for [p, q] in &lines[..i] {
            let opposite = |x: &V, y: &V, u: &V, v: &V| {
                let xy = sub(y, x);
                turn(&xy, &sub(u, x)) * turn(&xy, &sub(v, x)) == Minus
            };
            if (opposite(a, b, p, q) && opposite(p, q, a, b))
                || interior(a, b, p)
                || interior(a, b, q)
                || interior(p, q, a)
                || interior(p, q, b)
            {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cyclic_order_and_crossings() {
        let square = [[0, 0, 100, 0], [100, 0, 100, 100], [100, 100, 0, 100], [0, 100, 0, 0]];
        let mut d = construct_voronoi(&[], &square).unwrap();
        for i in d.decoupled_vertices_iter() {
            let v = d.vertex_mut(i);
            if v.x() == 0. {
                v.y_ = 100. - v.y()
            }
        }
        assert!(!planar_angle(&d, &square));
        // Reordering spokes changes the angular order but they still meet
        // only at the center. Place a corner inside the opposite spoke.
        assert!(planar_intersection(&d));
        for i in d.decoupled_vertices_iter() {
            let v = d.vertex_mut(i);
            if v.x() == 0. && v.y() == 0. {
                v.x_ = 75.;
                v.y_ = 75.;
            }
        }
        assert!(!planar_intersection(&d));
    }
    #[test]
    fn exact_even_at_underflow() {
        let x = f64::from_bits(1);
        assert_eq!(turn(&[integer(x, 0), integer(0., 0)], &[integer(0., 0), integer(x, 0)]), Plus);
    }

    /// Wherever floating point claims an answer, whole numbers give the same.
    #[test]
    fn near_equals_exact() {
        near::<Single>(50);
        near::<Double>(95);
    }
    fn near<T: Near>(percent: i32) {
        let mut seed = 1u64;
        let mut next = |n: i64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) % n as u64) as i64
        };
        let (mut sure, mut all) = (0, 0);
        for round in 0..400 {
            // Rings around a point, on coarse grids too, where many vertices are degenerate.
            let (n, grid) = (3 + next(20), [1, 1000, 100_000, 1_000_000][round % 4]);
            let ring: Vec<Point> = (0..n)
                .map(|i| {
                    let (a, r) = (i as f64 / n as f64 * std::f64::consts::TAU, (2_000_000 + next(9_000_000)) as f64);
                    [(a.cos() * r) as i64 / grid * grid, (a.sin() * r) as i64 / grid * grid]
                })
                .collect();
            let segments: Vec<Segment> =
                (0..ring.len()).map(|i| [ring[i], ring[(i + 1) % ring.len()]].concat().try_into().unwrap()).collect();
            let Ok(d) = construct_voronoi(&[], &segments) else { continue };
            let shift = common_shift(&d);
            for v in d.vertices() {
                let Ok(start) = v.get_incident_edge() else { continue };
                let ids: Fan<_> =
                    d.edge_rot_next_iterator(start).filter(|&id| super::vertices(&d, id).is_some()).collect();
                let dirs: Vec<_> = ids.iter().filter_map(|&id| direction(&d, id, &segments, shift)).collect();
                for (&id, exact) in ids.iter().zip(&dirs) {
                    if let Some(near) = near_direction::<T>(&d, id, &segments) {
                        for (&other, b) in ids.iter().zip(&dirs) {
                            let Some(o) = near_direction::<T>(&d, other, &segments) else { continue };
                            assert!(near_turn(near, o).sign().is_none_or(|s| s == turn(exact, b)));
                        }
                    }
                }
                all += 1;
                if let Some(near) = near_fan::<T>(&d, &ids, &segments) {
                    sure += 1;
                    assert_eq!(near, cyclic(&dirs, turn));
                }
            }
        }
        assert!(all > 5_000 && sure * 100 > all * percent, "{sure} of {all}");
    }
}
