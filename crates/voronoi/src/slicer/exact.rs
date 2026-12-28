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
fn integer(x: f64) -> Z {
    let bits = x.to_bits();
    let exponent = ((bits >> 52) & 2047) as usize;
    let mantissa = (bits & ((1 << 52) - 1)) | ((exponent != 0) as u64) << 52;
    let value = Z::from(mantissa) << exponent.saturating_sub(1);
    if bits >> 63 == 0 { value } else { -value }
}
fn vertex(v: &Vertex) -> V {
    [integer(v.x()), integer(v.y())]
}
fn point(p: Point) -> V {
    p.map(|x| integer(x as f64))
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
fn direction(d: &Diagram, e: EdgeId, segments: &[Segment]) -> Option<V> {
    let [a, b] = points(d, e)?;
    if !is_finite(a) || !is_finite(b) {
        return None;
    }
    let p = vertex(a);
    let chord = sub(&vertex(b), &p);
    let edge = d.edge(e).ok()?;
    if edge.is_linear() {
        return Some(chord);
    }
    let mut left = d.cell(edge.cell().ok()?).ok()?;
    let mut right = d.cell(d.edge(edge.twin().ok()?).ok()?.cell().ok()?).ok()?;
    if !left.contains_point() {
        std::mem::swap(&mut left, &mut right)
    }
    let f = point(source_point(left, segments)?);
    let [u, v] = ends(source_segment(right, segments)?).map(point);
    let line = sub(&v, &u);
    let length = dot(&line, &line);
    let projection = dot(&line, &sub(&p, &u));
    let [x, y] = std::array::from_fn(|i| (&f[i] - &u[i]) * &length - &line[i] * &projection);
    Some(if turn(&chord, &sub(&f, &p)) == Minus {
        [-y, x]
    } else {
        [y, -x]
    })
}
pub fn planar_angle(d: &Diagram, segments: &[Segment]) -> bool {
    for v in d.vertices() {
        let Ok(start) = v.get_incident_edge() else {
            continue;
        };
        let dirs: Vec<_> = d
            .edge_rot_next_iterator(start)
            .filter_map(|id| direction(d, id, segments))
            .collect();
        let n = dirs.len();
        if n < 3 {
            continue;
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
    }
    true
}
fn interior(a: &V, b: &V, p: &V) -> bool {
    let ap = sub(p, a);
    turn(&sub(b, a), &ap) == NoSign && dot(&ap, &sub(p, b)).sign() == Minus
}
/// Diagnostic check of finite straight edges only. Shared endpoints are allowed.
pub fn planar_intersection(d: &Diagram) -> bool {
    let lines: Vec<_> = d
        .edges()
        .iter()
        .filter(|e| e.is_linear() && e.id() < e.twin().unwrap())
        .filter_map(|e| {
            let [a, b] = points(d, e.id())?;
            (is_finite(a) && is_finite(b)).then(|| [vertex(a), vertex(b)])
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
        let square = [
            [0, 0, 100, 0],
            [100, 0, 100, 100],
            [100, 100, 0, 100],
            [0, 100, 0, 0],
        ];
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
        assert_eq!(
            turn(&[integer(x), integer(0.)], &[integer(0.), integer(x)]),
            Plus
        );
    }
}
