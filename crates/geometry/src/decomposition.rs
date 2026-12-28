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
        Self { matrix: m.map(|[x, y, z]| [x, y, z, 0.]) }
    }
    pub fn linear(self) -> Matrix3d {
        self.matrix.map(|[x, y, z, _]| [x, y, z])
    }
    /// The turn, size and mirroring put together again, which loses the skew and the offset.
    pub fn without_skew(self) -> Self {
        let Some(d) = self.decompose() else {
            return Self { matrix: [[f64::NAN; 4]; 3] };
        };
        crate::assemble_transform([0.; 3], d.angles(), d.scaling_factor(), d.mirror())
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
        b.map(
            |s| {
                if i == 2 { r[0] * s[0] + (r[1] * s[1] + r[2] * s[2]) } else { r[0] * s[0] + r[1] * s[1] + r[2] * s[2] }
            },
        )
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
            Self { c: u / norm, s: 1. / norm }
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
            Self { c: n, s: -sign * (y / y.abs()) * t.abs() * n }
        };
        let transpose = Self { c: right.c, s: -right.s };
        let left =
            Self { c: first.c * transpose.c - first.s * transpose.s, s: first.c * transpose.s + first.s * transpose.c };
        (left, transpose)
    }
}
fn svd(mut m: Matrix3d) -> (Matrix3d, Vec3d, Matrix3d) {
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
    (u, sv, v)
}
fn decompose(m: Matrix3d) -> Decomposition {
    let (mut u, mut sv, v) = svd(m);
    if determinant(times_transpose(u, v)) < 0. {
        sv[2] *= -1.;
        for row in &mut u {
            row[2] *= -1.
        }
    }
    let scaled = v.map(|r| std::array::from_fn(|j| r[j] * sv[j]));
    Decomposition { rotation: times_transpose(u, v), scale: times_transpose(scaled, v) }
}
#[derive(Clone, Copy, Debug)]
pub enum Axis {
    X,
    Y,
    Z,
}
impl Transformation {
    pub fn compose(self, b: Transformation) -> Transformation {
        let m = self.matrix;
        let n = b.matrix;
        Transformation {
            matrix: std::array::from_fn(|i| {
                std::array::from_fn(|j| {
                    let x = m[i][0] * n[0][j];
                    let y = m[i][1] * n[1][j];
                    let z = m[i][2] * n[2][j];
                    let v = if i == 2 { x + (y + z) } else { x + y + z };
                    if j == 3 { v + m[i][3] } else { v }
                })
            }),
        }
    }

    pub fn without_offset(mut self) -> Self {
        self.set_offset([0.; 3]);
        self
    }
    pub fn with_shrinkage_compensation(mut self, factors: Vec3d) -> Self {
        let [x, y, z] = self.offset();
        self.set_offset([0., 0., z]);
        let mut result = Self::from_linear(diagonal(factors)).compose(self);
        let [a, b, c] = result.offset();
        result.set_offset([a + x, b + y, c + 0.]);
        result
    }
    fn replace_linear(&mut self, rotation: Matrix3d, scale: Matrix3d) {
        let offset = self.offset();
        *self = Self::from_linear(rotation).compose(Self::from_linear(scale));
        self.set_offset(offset);
    }
    pub fn set_rotation(&mut self, angles: Vec3d) {
        self.replace_linear(rotation_matrix(angles), self.decompose().unwrap().scale);
    }
    pub fn set_rotation_axis(&mut self, axis: Axis, mut angle: f64) {
        use std::f64::consts::TAU;
        while angle < 0. {
            angle += TAU;
        }
        while angle > TAU {
            angle -= TAU;
        }
        if (angle - TAU).abs() < EPSILON {
            angle = 0.;
        }
        let d = self.decompose().unwrap();
        let mut angles = d.angles();
        angles[axis as usize] = angle;
        self.replace_linear(rotation_matrix(angles), d.scale);
    }
    pub fn set_scaling_factor(&mut self, factors: Vec3d) {
        self.replace_linear(self.decompose().unwrap().rotation, diagonal(factors));
    }
    pub fn set_scaling_factor_axis(&mut self, axis: Axis, factor: f64) {
        let mut d = self.decompose().unwrap();
        let i = axis as usize;
        d.scale[i][i] = factor.copysign(d.scale[i][i]);
        self.replace_linear(d.rotation, d.scale);
    }
    pub fn set_mirror(&mut self, values: Vec3d) {
        self.apply_mirror(values.map(Some));
    }
    pub fn set_mirror_axis(&mut self, axis: Axis, value: f64) {
        let mut values = [None; 3];
        values[axis as usize] = Some(value);
        self.apply_mirror(values);
    }
    fn apply_mirror(&mut self, values: [Option<f64>; 3]) {
        let mut d = self.decompose().unwrap();
        for (i, value) in values.into_iter().enumerate() {
            if let Some(x) = value {
                let sign = if x == 0. { 1. } else { x / x.abs() };
                if d.scale[i][i] * sign < 0. {
                    d.scale[i][i] *= -1.;
                }
            }
        }
        self.replace_linear(d.rotation, d.scale);
    }
    pub fn reset_rotation(&mut self) {
        self.reset_components(|_, s, v| {
            // Eigen evaluates the nested 3x3 product as scalar reductions.
            let scaled = Self::from_linear(v).compose(Self::from_linear(diagonal(s))).linear();
            Self::from_linear(scaled.map(|r| v.map(|q| r[0] * q[0] + (r[1] * q[1] + r[2] * q[2]))))
        });
    }
    pub fn reset_scaling_factor(&mut self) {
        self.reset_components(|u, _, v| Self::default().compose(Self::from_linear(u)).compose(transposed(v)));
    }
    pub fn reset_skew(&mut self) {
        self.reset_components(|u, s, v| {
            let avg = (s[0] * s[1] * s[2]).powf(1. / 3.);
            Self::default()
                .compose(Self::from_linear(u))
                .compose(Self::from_linear(diagonal([avg; 3])))
                .compose(transposed(v))
        });
    }
    fn reset_components(&mut self, f: impl FnOnce(Matrix3d, Vec3d, Matrix3d) -> Self) {
        // TransformationSVD always removes an X reflection before decomposing.
        let mut m = self.linear();
        let sign = if determinant(m) < 0. { -1. } else { 1. };
        for row in &mut m {
            row[0] *= sign;
        }
        let (u, s, v) = svd(m);
        let mut result = f(u, s, v);
        for row in &mut result.matrix {
            row[0] *= sign;
        }
        result.set_offset(self.offset());
        *self = result;
    }
}
fn diagonal([x, y, z]: Vec3d) -> Matrix3d {
    [[x, 0. * y, 0. * z], [0. * x, y, 0. * z], [0. * x, 0. * y, z]]
}
fn transposed(m: Matrix3d) -> Transformation {
    Transformation::from_linear(std::array::from_fn(|i| m.map(|row| row[i])))
}
fn rotation_matrix(angles: Vec3d) -> Matrix3d {
    crate::assemble_transform([0.; 3], angles, [1.; 3], [1.; 3]).linear()
}

fn inverse(m: Matrix3d) -> Matrix3d {
    let adj: Matrix3d = std::array::from_fn(|j| {
        std::array::from_fn(|i| {
            let (a, b, c, d) = ((i + 1) % 3, (i + 2) % 3, (j + 1) % 3, (j + 2) % 3);
            m[a][c] * m[b][d] - m[a][d] * m[b][c]
        })
    });
    let inv = 1. / (adj[0][0] * m[0][0] + adj[0][1] * m[1][0] + adj[0][2] * m[2][0]);
    adj.map(|r| r.map(|x| x * inv))
}
/// The inverse as Eigen finds it for a matrix whose size is only known at run time, such as
/// `matrix().block(0, 0, 3, 3)`: by LU decomposition with row exchanges. It rounds differently from the formula above.
fn lu_inverse(mut m: Matrix3d) -> Matrix3d {
    let mut out: Matrix3d = std::array::from_fn(|i| std::array::from_fn(|j| f64::from(i == j)));
    for k in 0..3 {
        let mut pivot = k;
        for i in k + 1..3 {
            if m[i][k].abs() > m[pivot][k].abs() {
                pivot = i;
            }
        }
        m.swap(k, pivot);
        out.swap(k, pivot);
        for i in k + 1..3 {
            m[i][k] /= m[k][k];
            for j in k + 1..3 {
                m[i][j] -= m[i][k] * m[k][j];
            }
        }
    }
    // Substitution of whole rows gives the same numbers as one column after the other.
    let subtract = |out: &mut Matrix3d, i: usize, k: usize| {
        let row = out[k];
        out[i].iter_mut().zip(row).for_each(|(x, r)| *x -= r * m[i][k]);
    };
    for k in 0..3 {
        (k + 1..3).for_each(|i| subtract(&mut out, i, k));
    }
    for k in (0..3).rev() {
        let factor = 1. / m[k][k];
        out[k].iter_mut().for_each(|x| *x *= factor);
        (0..k).for_each(|i| subtract(&mut out, i, k));
    }
    out
}
impl Transformation {
    /// The inverse of the matrix without the offset, with the rounding of Eigen's `block(0, 0, 3, 3).inverse()`.
    pub fn block_inverse(self) -> Matrix3d {
        lu_inverse(self.linear())
    }
    pub fn inverse(self) -> Self {
        let m = inverse(self.linear());
        let [x, y, z] = self.offset();
        let mut out = Self::from_linear(m);
        out.set_offset(std::array::from_fn(|i| {
            let [a, b, c] = m[i];
            if i == 2 { -a * x + (-b * y + -c * z) } else { -a * x + -b * y + -c * z }
        }));
        out
    }
    pub fn without_scaling_factor(mut self) -> Self {
        self.reset_scaling_factor();
        self
    }
    pub fn volume_to_bed_transformation(self, bbox: crate::BoundingBoxf3) -> Self {
        let d = self.decompose().unwrap();
        let scale = d.scaling_factor();
        if (scale[0] - scale[1]).abs() < 1e-8 && (scale[0] - scale[2]).abs() < 1e-8 {
            return self.without_offset().inverse();
        }
        let mut out = Self::default();
        let angles = d.angles();
        let right_angle = |a: f64| {
            let q = std::f64::consts::FRAC_PI_2;
            let r = a.abs() % q;
            r.min(q - r) < 0.001
        };
        if !angles.into_iter().all(right_angle) {
            out.set_scaling_factor(scale.map(f64::recip));
            return out;
        }
        // Fit each scale separately to the eight transformed corners.
        let mut instance = crate::geometry::axis_rotation(angles, [2, 1, 0]);
        let volume = crate::geometry::axis_rotation(angles.map(|a| -a), [0, 1, 2]);
        for row in &mut instance {
            for j in 0..3 {
                row[j] *= scale[j] * d.mirror()[j];
            }
        }
        let m = inverse(Self::from_linear(instance).compose(Self::from_linear(volume)).linear());
        let p: [Vec3d; 8] =
            std::array::from_fn(|i| std::array::from_fn(|j| if i & (4 >> j) == 0 { bbox.min[j] } else { bbox.max[j] }));
        let fit: Vec3d = std::array::from_fn(|j| {
            let [a, b, c] = m[j];
            let q = p.map(|[x, y, z]| a * x + b * y + c * z);
            // Eigen reduces the dynamic columns in two lanes, starting at the last pair.
            let sum = |v: [f64; 8]| (v[7] + v[5] + v[3] + v[1]) + (v[6] + v[4] + v[2] + v[0]);
            sum(std::array::from_fn(|i| p[i][j] * q[i])) / sum(p.map(|p| p[j] * p[j]))
        });
        out.set_rotation(Self::from_linear(volume).extract_euler_angles());
        out.set_scaling_factor(fit.map(f64::abs));
        out.set_mirror(fit.map(|x| if x > 0. { 1. } else { -1. }));
        out
    }
}
