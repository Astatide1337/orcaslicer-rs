//! Geometry/Curves.hpp and Geometry/Bicubic.hpp.
fn kernel(x: f32) -> f32 {
    let x = x.abs();
    if x >= 2. {
        return 0.;
    }
    if x <= 1. {
        let x2 = x * x;
        return 4. / 6. - x2 + 0.5 * (x2 * x);
    }
    let x = x - 1.;
    let x2 = x * x;
    1. / 6. - 0.5 * x + 0.5 * x2 + (-1. / 6.) * (x2 * x)
}

// Eigen reduces two four-float packets at a time on x86-64.
fn dot(a: &[f32], b: &[f32], pair: bool) -> f32 {
    let mut sums = [[0.; 4]; 2];
    let blocks = a.len() / 4;
    let end = if pair { blocks / 2 * 2 } else { blocks };
    for i in 0..4 * end {
        sums[if pair { i / 4 % 2 } else { 0 }][i % 4] += a[i] * b[i]
    }
    let [mut v, w] = sums;
    for i in 0..4 {
        v[i] += w[i]
    }
    for i in 4 * end..4 * blocks {
        v[i % 4] += a[i] * b[i]
    }
    let mut total = (v[0] + v[2]) + (v[1] + v[3]);
    for i in 4 * blocks..a.len() {
        total += a[i] * b[i]
    }
    total
}

// FullPivHouseholderQR. Columns are contiguous, and the final two hold X and Y.
fn solve(mut a: Vec<Vec<f32>>) -> Vec<[f32; 2]> {
    let cols = a.len() - 2;
    let rows = a[0].len();
    let size = rows.min(cols);
    let mut permutation: Vec<_> = (0..cols).collect();
    let mut rank = 0usize;
    let mut threshold = 0.;
    for k in 0..size {
        let (mut row, mut col, mut max) = (k, k, 0.);
        for (j, column) in a[..cols].iter().enumerate().skip(k) {
            for (i, &x) in column.iter().enumerate().skip(k) {
                if x.abs() > max {
                    max = x.abs();
                    row = i;
                    col = j
                }
            }
        }
        if k == 0 {
            threshold = max * (f32::EPSILON * size as f32)
        }
        if max <= threshold {
            break;
        }
        rank += 1;
        for column in &mut a[k..] {
            column.swap(k, row)
        }
        a.swap(k, col);
        permutation.swap(k, col);
        let (left, right) = a.split_at_mut(k + 1);
        let v = &mut left[k];
        let first = v[k];
        let sq = dot(&v[k + 1..], &v[k + 1..], true);
        if sq <= f32::MIN_POSITIVE {
            continue;
        }
        let mut beta = (first * first + sq).sqrt();
        if first >= 0. {
            beta = -beta
        }
        let tau = (beta - first) / beta;
        v[k] = beta;
        for x in &mut v[k + 1..] {
            *x /= first - beta
        }
        for (j, c) in right.iter_mut().enumerate() {
            let d = if k + 2 == cols && j == 0 {
                quad(&v[k + 1..], &c[k + 1..])
            } else {
                dot(&v[k + 1..], &c[k + 1..], j + k + 1 >= cols)
            } + c[k];
            c[k] -= tau * d;
            for i in k + 1..rows {
                c[i] -= tau * v[i] * d
            }
        }
    }
    let mut out = vec![[0.; 2]; cols];
    let (matrix, rhs) = a.split_at_mut(cols);
    for (axis, b) in rhs.iter_mut().enumerate() {
        // Eigen solves panels of eight rows, then updates the remaining rows with a matrix product.
        let mut end = rank;
        while end > 0 {
            let start = end.saturating_sub(8);
            for i in (start..end).rev() {
                if b[i] != 0. {
                    b[i] /= matrix[i][i];
                    for j in start..i {
                        b[j] -= b[i] * matrix[i][j]
                    }
                }
                out[permutation[i]][axis] = b[i];
            }
            for j in 0..start {
                let mut sum = 0.;
                for i in start..end {
                    sum += matrix[i][j] * b[i]
                }
                b[j] -= sum;
            }
            end = start;
        }
    }
    out
}

pub struct Curve {
    start: f32,
    step: f32,
    coefficients: Vec<[f32; 2]>,
}
impl Curve {
    pub fn fit(points: &[[f32; 3]], weights: &[f32], segments: usize) -> Self {
        assert!(segments > 0 && segments <= points.len() && points.len() == weights.len());
        let start = points[0][2];
        let step = (points.last().unwrap()[2] - start) / segments as f32;
        let cols = segments + 1;
        let mut matrix = vec![vec![0.; points.len()]; cols + 2];
        let mut curve = Self { start, step, coefficients: vec![[0.; 2]; cols] };
        for (i, &[x, y, z]) in points.iter().enumerate() {
            let w = weights[i].sqrt();
            matrix[cols][i] = x * w;
            matrix[cols + 1][i] = y * w;
            for (j, k) in curve.terms(z) {
                matrix[j][i] += k * w
            }
        }
        curve.coefficients = solve(matrix);
        curve
    }
    fn terms(&self, z: f32) -> impl Iterator<Item = (usize, f32)> + '_ {
        let start = ((z - self.start) / self.step).floor() as i32 - 1;
        (start..start + 4).map(move |i| {
            let delta = (self.start + i as f32 * self.step - z) / self.step;
            (i.clamp(0, self.coefficients.len() as i32 - 1) as usize, kernel(delta))
        })
    }
    pub fn at(&self, z: f32) -> [f32; 2] {
        let mut p = [0.; 2];
        for (i, k) in self.terms(z) {
            p[0] += k * self.coefficients[i][0];
            p[1] += k * self.coefficients[i][1]
        }
        p
    }
}
// A matrix with one remaining column uses Eigen’s runtime vector dot product.
fn quad(a: &[f32], b: &[f32]) -> f32 {
    let mut v = [[0.; 4]; 4];
    let n = a.len() / 4 * 4;
    for i in 0..n {
        v[i / 4 % 4][i % 4] += a[i] * b[i]
    }
    let p: [f32; 4] = std::array::from_fn(|j| v[0][j] + (v[1][j] + (v[2][j] + v[3][j])));
    let mut d = (p[0] + p[2]) + (p[1] + p[3]);
    for i in n..a.len() {
        d += a[i] * b[i]
    }
    d
}
