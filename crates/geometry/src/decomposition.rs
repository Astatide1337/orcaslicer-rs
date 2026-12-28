//! Geometry.cpp extract_rotation_scale. The arithmetic follows Eigen 5.0.1
//! JacobiSVD.h, RealSvd2x2.h, Jacobi.h and Transform.h for real 3x3 matrices.
//! Copyright (C) 2009-2010 Benoit Jacob, 2013-2016 Gael Guennebaud.
//! This Source Code Form is subject to the terms of the Mozilla Public
//! License, v. 2.0. If a copy of the MPL was not distributed with this
//! file, You can obtain one at https://mozilla.org/MPL/2.0/.
use crate::{EPSILON, Transformation, Vec3d};
pub type Matrix3d = [Vec3d; 3];
const ID: Matrix3d = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
#[derive(Debug, Clone, Copy)]
pub struct Decomposition {
    pub rotation: Matrix3d,
    pub scale: Matrix3d,
}
impl Decomposition {
    pub fn mirror(self) -> Vec3d {
        std::array::from_fn(|i| {
            let x = self.scale[i][i];
            x / x.abs()
        })
    }
    pub fn scaling_factor(self) -> Vec3d {
        std::array::from_fn(|i| self.scale[i][i].abs())
    }
    pub fn angles(self) -> Vec3d {
        Transformation::from_linear(self.rotation).extract_euler_angles()
    }
}
impl Transformation {
    pub fn from_linear(m: Matrix3d) -> Self {
        Self {
            matrix: m.map(|[x, y, z]| [x, y, z, 0.]),
        }
    }
    pub fn linear(self) -> Matrix3d {
        self.matrix.map(|[x, y, z, _]| [x, y, z])
    }
    pub fn decompose(self) -> Option<Decomposition> {
        let m = self.linear();
        if !m.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        if determinant(m) >= 0. {
            return Some(decompose(m));
        }
        let mut best = None;
        let mut highest = f64::NEG_INFINITY;
        for axis in 0..3 {
            let mut flipped = m;
            for row in &mut flipped {
                row[axis] *= -1.
            }
            let mut d = decompose(flipped);
            let r = d.rotation;
            let trace = r[0][0] + (r[1][1] + r[2][2]);
            if axis == 0 || trace > highest + EPSILON {
                highest = trace;
                for row in &mut d.scale {
                    row[axis] *= -1.
                }
                best = Some(d)
            }
        }
        best
    }
}
fn determinant(m: Matrix3d) -> f64 {
    let term = |a: usize, b: usize, c: usize| m[0][a] * (m[1][b] * m[2][c] - m[1][c] * m[2][b]);
    term(0, 1, 2) - term(1, 0, 2) + term(2, 0, 1)
}
fn times_transpose(a: Matrix3d, b: Matrix3d) -> Matrix3d {
    // Eigen accumulates two lanes left-to-right and reduces the scalar tail recursively.
    std::array::from_fn(|i| {
        let r = a[i];
        b.map(|s| {
            if i == 2 {
                r[0] * s[0] + (r[1] * s[1] + r[2] * s[2])
            } else {
                r[0] * s[0] + r[1] * s[1] + r[2] * s[2]
            }
        })
    })
}
#[derive(Clone, Copy)]
struct Rotation {
    c: f64,
    s: f64,
}
impl Rotation {
    const UNIT: Self = Self { c: 1., s: 0. };
    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        if self.c == 1. && self.s == 0. {
            return (x, y);
        }
        (self.c * x + self.s * y, -self.s * x + self.c * y)
    }
    fn columns(self, m: &mut Matrix3d, p: usize, q: usize) {
        for row in m {
            (row[p], row[q]) = self.apply(row[p], row[q])
        }
    }
    fn pair(m: &Matrix3d, p: usize, q: usize) -> (Self, Self) {
        let (a, b, c, d) = (m[p][p], m[p][q], m[q][p], m[q][q]);
        let first = if (c - b).abs() < f64::MIN_POSITIVE {
            Self::UNIT
        } else {
            let u = (a + d) / (c - b);
            let norm = (1. + u * u).sqrt();
            Self {
                c: u / norm,
                s: 1. / norm,
            }
        };
        let (x, _) = first.apply(a, c);
        let (y, z) = first.apply(b, d);
        let den = 2. * y.abs();
        let right = if den < f64::MIN_POSITIVE {
            Self::UNIT
        } else {
            let tau = (x - z) / den;
            let w = (tau * tau + 1.).sqrt();
            let t = 1. / if tau > 0. { tau + w } else { tau - w };
            let n = 1. / (t * t + 1.).sqrt();
            let sign = if t > 0. { 1. } else { -1. };
            Self {
                c: n,
                s: -sign * (y / y.abs()) * t.abs() * n,
            }
        };
        let transpose = Self {
            c: right.c,
            s: -right.s,
        };
        let left = Self {
            c: first.c * transpose.c - first.s * transpose.s,
            s: first.c * transpose.s + first.s * transpose.c,
        };
        (left, transpose)
    }
}
fn decompose(mut m: Matrix3d) -> Decomposition {
    let mut scale = m.iter().flatten().fold(0_f64, |s, x| s.max(x.abs()));
    if scale == 0. {
        scale = 1.
    }
    for x in m.iter_mut().flatten() {
        *x /= scale
    }
    let (mut u, mut v) = (ID, ID);
    let mut largest = (0..3).fold(0_f64, |s, i| s.max(m[i][i].abs()));
    loop {
        let mut changed = false;
        for (p, q) in [(1, 0), (2, 0), (2, 1)] {
            let threshold = (2. * f64::EPSILON * largest).max(f64::MIN_POSITIVE);
            if m[p][q].abs() > threshold || m[q][p].abs() > threshold {
                changed = true;
                let (left, right_t) = Rotation::pair(&m, p, q);
                let [row_p, row_q] = m.get_disjoint_mut([p, q]).unwrap();
                for (x, y) in row_p.iter_mut().zip(row_q) {
                    (*x, *y) = left.apply(*x, *y)
                }
                left.columns(&mut u, p, q);
                right_t.columns(&mut m, p, q);
                right_t.columns(&mut v, p, q);
                largest = largest.max(m[p][p].abs()).max(m[q][q].abs());
            }
        }
        if !changed {
            break;
        }
    }
    let mut sv: Vec3d = std::array::from_fn(|i| {
        if m[i][i] < 0. {
            for row in &mut u {
                row[i] = -row[i]
            }
        }
        m[i][i].abs() * scale
    });
    for i in 0..3 {
        let j = (i + 1..3).fold(i, |best, k| if sv[k] > sv[best] { k } else { best });
        if sv[j] == 0. {
            break;
        }
        sv.swap(i, j);
        for row in u.iter_mut().chain(&mut v) {
            row.swap(i, j)
        }
    }
    if determinant(times_transpose(u, v)) < 0. {
        sv[2] *= -1.;
        for row in &mut u {
            row[2] *= -1.
        }
    }
    let scaled = v.map(|r| std::array::from_fn(|j| r[j] * sv[j]));
    Decomposition {
        rotation: times_transpose(u, v),
        scale: times_transpose(scaled, v),
    }
}
