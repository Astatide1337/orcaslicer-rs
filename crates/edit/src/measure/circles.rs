//! Measure.cpp and MeasureUtils.hpp adaptations of David Eberly's
//! Geometric Tools DistCircle3Circle3, Polynomial1 and RootsPolynomial.
use super::{Distance, V, add, cross, dot, mul, norm, orthogonal, sq, sub, unit};
use std::ops::{Add, Mul, Sub};

/// Ascending powers. At most degree eight for the circle resultant.
#[derive(Clone, Copy)]
struct Polynomial([f64; 9]);
fn poly<const N: usize>(c: [f64; N]) -> Polynomial {
    let mut a = [0.; 9];
    a[..N].copy_from_slice(&c);
    Polynomial(a)
}
impl Add for Polynomial {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + rhs.0[i]))
    }
}
impl Sub for Polynomial {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - rhs.0[i]))
    }
}
impl Mul for Polynomial {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        let mut c = [0.; 9];
        for (i, x) in self.0.into_iter().enumerate() {
            for (y, v) in rhs.0.iter().zip(&mut c[i..]) {
                *v += x * y
            }
        }
        Self(c)
    }
}
impl Mul<Polynomial> for f64 {
    type Output = Polynomial;
    fn mul(self, p: Polynomial) -> Polynomial {
        Polynomial(p.0.map(|x| x * self))
    }
}
impl Polynomial {
    fn degree(self) -> usize {
        self.0.iter().rposition(|&v| v != 0.).unwrap_or(0)
    }
    fn eval(self, x: f64) -> f64 {
        evaluate(&self.0[..=self.degree()], x)
    }
    fn roots(self) -> Vec<f64> {
        let n = self.degree();
        if n == 0 {
            return if self.0[0] == 0. { vec![0.] } else { vec![] };
        }
        let inv = 1. / self.0[n];
        let bound = 1. + self.0[..n].iter().map(|v| (v * inv).abs()).fold(0., f64::max);
        let mut r = roots(&self.0[..=n], bound);
        r.sort_by(f64::total_cmp);
        r.dedup();
        r
    }
}
fn evaluate(c: &[f64], x: f64) -> f64 {
    let (&lead, rest) = c.split_last().unwrap();
    rest.iter().rev().fold(lead, |a, &v| x * a + v)
}
fn bisect(c: &[f64], mut lo: f64, mut hi: f64) -> Option<f64> {
    let mut a = evaluate(c, lo);
    if a == 0. {
        return Some(lo);
    }
    let b = evaluate(c, hi);
    if b == 0. {
        return Some(hi);
    }
    if a * b > 0. || lo >= hi {
        return None;
    }
    let mut x = 0.;
    for _ in 0..128 {
        x = 0.5 * (lo + hi);
        if x == lo || x == hi {
            break;
        }
        let p = evaluate(c, x);
        if p * a < 0. {
            hi = x
        } else if p * a > 0. {
            lo = x;
            a = p
        } else {
            break;
        }
    }
    Some(x)
}
fn roots(c: &[f64], bound: f64) -> Vec<f64> {
    let degree = c.len() - 1;
    if degree == 1 {
        let r = -c[0] / c[1];
        return if r >= -bound && r <= bound { vec![r] } else { vec![] };
    }
    let derivative: Vec<_> = (1..=degree).map(|i| c[i] * i as f64 / degree as f64).collect();
    let mut prev = -bound;
    let mut out = vec![];
    for x in roots(&derivative, bound).into_iter().chain([bound]) {
        if let Some(root) = bisect(c, prev, x) {
            out.push(root)
        }
        prev = x;
    }
    out
}

pub(super) fn closest(a: V, b: V, n: V, m: V, r: f64, s: f64) -> Distance {
    let d = sub(b, a);
    let axis = unit(m);
    let u = orthogonal(axis);
    let v = unit(cross(axis, u));
    let nd = cross(n, d);
    let nu = cross(n, u);
    let nv = cross(n, v);
    let a0 = s * dot(d, u);
    let a1 = s * dot(d, v);
    let a2 = sq(nd);
    let a3 = s * dot(nd, nu);
    let a4 = s * dot(nd, nv);
    let a5 = s * s * sq(nu);
    let a6 = s * s * dot(nu, nv);
    let a7 = s * s * sq(nv);
    let p0 = poly([a2 + a7, 2. * a3, a5 - a7]);
    let p1 = poly([2. * a4, 2. * a6]);
    let p2 = poly([0., a1]);
    let p3 = poly([-a0]);
    let p4 = poly([-a6, a4, 2. * a6]);
    let p5 = poly([-a3, a7 - a5]);
    let w = poly([1., 0., -1.]);
    let t1 = p2 * p2 + w * p3 * p3;
    let t2 = 2. * p2 * p3;
    let t3 = p4 * p4 + w * p5 * p5;
    let t4 = 2. * p4 * p5;
    let p6 = p0 * t1 + w * p1 * t2 - r * r * t3;
    let p7 = p0 * t2 + p1 * t1 - r * r * t4;
    let phi = if p7.degree() > 0 || p7.0[0] != 0. { p6 * p6 - w * p7 * p7 } else { p6 };
    let mut best: Option<Distance> = None;
    for cs in phi.roots().into_iter().filter(|x| x.abs() <= 1.) {
        let den = p7.eval(cs);
        let sn = if den == 0. { (1. - cs * cs).max(0.).sqrt() } else { -p6.eval(cs) / den };
        for sn in std::iter::once(sn).chain((den == 0. && sn != 0.).then_some(-sn)) {
            let delta = add(d, mul(add(mul(u, cs), mul(v, sn)), s));
            let h = dot(n, delta);
            let len = norm(cross(n, delta));
            let (offset, length) = if len > 0. {
                (mul(unit(sub(delta, mul(n, h))), r), h * h + (len - r) * (len - r))
            } else {
                let offset = mul(orthogonal(n), r);
                (offset, sq(sub(delta, offset)))
            };
            if best.is_none_or(|old| length < old.length) {
                best = Some(Distance { length, from: add(a, offset), to: add(a, delta) })
            }
        }
    }
    let mut result = best.unwrap_or(Distance { length: 0., from: [0.; 3], to: [0.; 3] });
    result.length = result.length.sqrt();
    result
}
