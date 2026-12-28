//! TriangleMesh.cpp, unit-density solid moments.
use crate::{IndexedTriangleSet, determinant};
use orca_geometry::{Transformation, Vec3d};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct MassProperties {
    pub mass: f64,
    pub volume: f64,
    pub center: Vec3d,
    pub spread: [Vec3d; 3],
}

impl IndexedTriangleSet {
    pub fn mass_properties(&self) -> MassProperties {
        let Some(origin) = self.vertices.first() else { return MassProperties::default() };
        let origin = origin.map(f64::from);
        let mut volume6 = 0.;
        let mut moment = [0.; 3];
        let mut second = [[0.; 3]; 3];
        // Fan from a mesh vertex to retain precision far from the origin.
        for face in &self.indices {
            let [a, b, c]: [Vec3d; 3] = face.map(|i| std::array::from_fn(|j| self.vertices[i][j] as f64 - origin[j]));
            let s: Vec3d = std::array::from_fn(|i| a[i] + b[i] + c[i]);
            let term = |i: usize, j: usize, k: usize| a[i] * (b[j] * c[k] - b[k] * c[j]);
            let v = term(0, 1, 2) + term(1, 2, 0) + term(2, 0, 1);
            volume6 += v;
            for i in 0..3 {
                moment[i] += v * s[i];
                for j in 0..3 {
                    second[i][j] += v * (a[i] * a[j] + b[i] * b[j] + c[i] * c[j] + s[i] * s[j]);
                }
            }
        }
        if volume6 == 0. {
            return MassProperties::default();
        }
        let center = moment.map(|m| m / (4. * volume6));
        let volume = volume6.abs() / 6.;
        let spread =
            std::array::from_fn(|i| std::array::from_fn(|j| second[i][j] / (20. * volume6) - center[i] * center[j]));
        MassProperties { mass: volume, volume, center: std::array::from_fn(|i| origin[i] + center[i]), spread }
    }
}

impl MassProperties {
    pub fn transformed(self, t: Transformation) -> Self {
        let scale = determinant(t).abs();
        let m = t.matrix;
        // Eigen evaluates the first two rows together and reduces the
        // remaining scalar row from the right in both matrix products.
        let product = |i: usize, a: Vec3d, b: Vec3d| {
            let [x, y, z] = [a[0] * b[0], a[1] * b[1], a[2] * b[2]];
            if i == 2 { x + (y + z) } else { x + y + z }
        };
        let linear = m.map(|[a, b, c, _]| [a, b, c]);
        let tmp: [Vec3d; 3] =
            std::array::from_fn(|i| std::array::from_fn(|j| product(i, linear[i], self.spread.map(|row| row[j]))));
        let spread = std::array::from_fn(|i| linear.map(|row| product(i, tmp[i], row)));
        Self { mass: self.mass * scale, volume: self.volume * scale, center: t.transform_point(self.center), spread }
    }
}
