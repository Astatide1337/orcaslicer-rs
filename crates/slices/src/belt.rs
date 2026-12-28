//! BeltTransform.cpp and BeltSliceStrategy.cpp.
use orca_geometry::{Axis, BoundingBoxf3, EPSILON, Matrix3d, Transformation, Vec3d, Vec3f};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct BeltConfig {
    pub enabled: bool,
    pub infinite_y: bool,
    pub axis: Option<Axis>,
    pub angle_deg: f64,
    pub frame_tilt_deg: Option<f64>,
    /// RemapAxis values, in output axis order.
    pub remap: [u8; 3],
    pub printable_max: Vec3d,
}

#[derive(Clone, Copy, Debug)]
pub struct BeltFloorParams {
    pub shear_factor: f64,
    pub from_axis: usize,
    pub z_shift: f64,
}
impl BeltFloorParams {
    pub fn frame_margin(self) -> f64 {
        10. * self.shear_factor.abs()
    }
    fn z(self, p: Vec3d) -> f64 {
        self.shear_factor * p[self.from_axis]
    }
}
pub struct BeltVolume<'a> {
    pub vertices: &'a [Vec3f],
    pub transform: Transformation,
    pub model_part: bool,
}

impl BeltConfig {
    pub fn axis_remap_enabled(&self) -> bool {
        self.enabled
    }
    pub fn has_rotation(&self) -> bool {
        self.axis.is_some() && self.angle_deg.abs() > EPSILON
    }
    pub fn physical_tilt(&self) -> [f64; 2] {
        match self.axis {
            Some(Axis::X) => [self.angle_deg.abs(), 0.],
            Some(Axis::Y) => [0., self.angle_deg.abs()],
            _ => [0.; 2],
        }
    }
    pub fn build_rotation_matrix(&self) -> Matrix3d {
        let mut m = Transformation::default().linear();
        if self.has_rotation() {
            let i = self.axis.unwrap() as usize;
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            let (s, c) = (PI * self.angle_deg / 180.).sin_cos();
            m[i][i] = (1. - c) + c;
            m[j][j] = c;
            m[k][k] = c;
            m[j][k] = 0. - s;
            m[k][j] = 0. + s;
        }
        m
    }
    pub fn build_forward_transform(&self) -> Transformation {
        Transformation::from_linear(self.build_rotation_matrix())
    }

    fn machine_frame(&self) -> Transformation {
        let mut frame = Transformation::default();
        let angle = self.frame_tilt_deg.unwrap_or(self.angle_deg);
        let (s, c) = (PI * angle / 180.).sin_cos();
        if angle.abs() <= EPSILON || s.abs() <= EPSILON {
            return frame;
        }
        let (axis, shear) = match self.axis {
            Some(Axis::X) => (1, c / s),
            Some(Axis::Y) => (0, -c / s),
            _ => return frame,
        };
        let scale = 1. / s.abs();
        if (scale - 1.).powi(2) + shear * shear > 4e-24 {
            frame.matrix[axis][axis] = scale;
            frame.matrix[2][axis] = shear;
        }
        frame
    }
    pub fn build_gcode_back_transform(&self) -> Transformation {
        if !self.enabled {
            return Transformation::default();
        }
        let mut ar = Transformation { matrix: [[0.; 4]; 3] };
        for (row, r) in ar.matrix.iter_mut().zip(self.remap) {
            let axis = (r % 3) as usize;
            row[axis] = if r < 3 { 1. } else { -1. };
            if r >= 6 {
                row[3] = self.printable_max[axis]
            }
        }
        let frame = self.machine_frame();
        let back = if frame.matrix == Transformation::default().matrix { frame } else { frame.inverse() };
        ar.inverse().compose(back)
    }
    pub fn infinite_axis_edge(&self) -> Option<(usize, bool)> {
        if !self.enabled || !self.infinite_y {
            return None;
        }
        let y = matches!(self.axis, Some(Axis::Y));
        let tilted = (y || matches!(self.axis, Some(Axis::X))) && self.angle_deg.abs() > EPSILON;
        Some((usize::from(!y), !(tilted && (y != (self.angle_deg < 0.)))))
    }
    pub fn floor_shear(&self) -> BeltFloorParams {
        let mut f = BeltFloorParams { shear_factor: 0., from_axis: 1, z_shift: 0. };
        if self.has_rotation() {
            let (s, c) = (PI * self.angle_deg / 180.).sin_cos();
            if matches!(self.axis, Some(Axis::Y)) {
                f.from_axis = 0;
            }
            if c.abs() > EPSILON {
                f.shear_factor = match self.axis {
                    Some(Axis::X) => s / c,
                    Some(Axis::Y) => -s / c,
                    _ => 0.,
                };
            }
        }
        f
    }
    pub fn compute_belt_height_and_floor(&self, b: BoundingBoxf3, original: f64) -> (f64, BeltFloorParams) {
        let mut f = self.floor_shear();
        if !self.has_rotation() {
            return (original, f);
        }
        let rotation = self.build_forward_transform();
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        for mask in 0..8 {
            let p = rotation
                .transform_point(std::array::from_fn(|i| if mask & (1 << i) == 0 { b.min[i] } else { b.max[i] }));
            lo = lo.min(p[2]).min(f.z(p));
            hi = hi.max(p[2]);
        }
        lo -= f.frame_margin();
        f.z_shift = b.min[2] + if lo < 0. { -lo } else { 0. };
        (hi - lo, f)
    }

    /// Return the lifted object transform and the pre-lift minimum in belt space.
    pub fn apply_preslice_transforms(
        &self,
        object: Transformation,
        volumes: &[BeltVolume<'_>],
    ) -> (Transformation, Option<f64>) {
        if !self.enabled || !self.has_rotation() {
            return (object, None);
        }
        let mut t = self.build_forward_transform().compose(object);
        let floor = self.floor_shear();
        let has_floor = floor.shear_factor.abs() > EPSILON;
        let mut min = f64::MAX;
        for v in volumes.iter().filter(|v| v.model_part) {
            let m = t.compose(v.transform);
            for vertex in v.vertices {
                let p = m.transform_point(vertex.map(f64::from));
                min = min.min(p[2]);
                if has_floor {
                    min = min.min(floor.z(p))
                }
            }
        }
        if min == f64::MAX {
            min = 0.
        } else if has_floor {
            min -= floor.frame_margin()
        }
        if min < 0. {
            let mut lift = Transformation::default();
            lift.matrix[2][3] = -min;
            t = lift.compose(t);
        }
        (t, Some(min))
    }
}
