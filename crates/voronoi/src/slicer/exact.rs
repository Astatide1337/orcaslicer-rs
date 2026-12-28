//! Geometry/VoronoiUtilsCgal.cpp. Every finite binary64 is an integer
//! multiple of 2^-1074. A common positive scale preserves orientation.
//! A chord scales by S and a tangent by S^3, hence every determinant
//! is multiplied by S^2, S^4 or S^6. No division or rounding is needed.
use super::*;
use num_bigint::{
    BigInt as Z,
    Sign::{self, *},
};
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
    let mut dirs = smallvec::SmallVec::<[[i64; 2]; 6]>::new();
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
    let shift = common_shift(d);
    for v in d.vertices() {
        let Ok(start) = v.get_incident_edge() else { continue };
        let ids: smallvec::SmallVec<[_; 6]> =
            d.edge_rot_next_iterator(start).filter(|&id| vertices(d, id).is_some()).collect();
        if ids.len() < 3 {
            continue;
        }
        if !linear_fan(d, &ids).unwrap_or_else(|| {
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
}
