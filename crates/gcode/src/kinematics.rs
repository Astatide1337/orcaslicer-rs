//! MachineKinematics.cpp, BeltKinematics.cpp, BeltBackTransform.cpp and MachineFrameTransform.cpp.
use super::EPSILON;
use orca_config::{enums::BeltRotationAxis, static_config::PrintConfig};
use std::f64::consts::PI;

type Point = [f64; 3];
type Matrix = [Point; 3];
const ID: Matrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

fn apply(m: Option<Matrix>, p: Point) -> Point {
    let Some(m) = m else {
        return p;
    };
    m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + 0.)
}

// Eigen inverts the linear block by cofactors, even for pure rotations.
fn inverse(m: Matrix) -> Matrix {
    let cofactor = |i: usize, j: usize| {
        let a = m[(i + 1) % 3];
        let b = m[(i + 2) % 3];
        let x = (j + 1) % 3;
        let y = (j + 2) % 3;
        a[x] * b[y] - a[y] * b[x]
    };
    let inv = 1. / (m[0][0] * cofactor(0, 0) + m[1][0] * cofactor(1, 0) + m[2][0] * cofactor(2, 0));
    std::array::from_fn(|i| std::array::from_fn(|j| cofactor(j, i) * inv))
}
fn active(m: Matrix) -> Option<Matrix> {
    let norm = |m: Matrix| m.into_iter().flatten().map(|x| x * x).sum::<f64>();
    let delta = std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] - ID[i][j]));
    // Eigen's isApprox compares the entire affine matrix, including the bottom row.
    (norm(delta) > 1e-24 * (norm(m) + 1.).min(4.)).then_some(m)
}

#[derive(Clone, Default)]
pub struct BeltBackTransform(Option<Matrix>);
impl BeltBackTransform {
    pub fn new(c: &PrintConfig) -> Self {
        let angle = c.belt_slice_rotation_angle;
        if !c.belt_printer || angle.abs() <= EPSILON || c.belt_slice_rotation == BeltRotationAxis::None {
            return Self::default();
        }
        let k = c.belt_slice_rotation as usize - 1;
        let i = (k + 1) % 3;
        let j = (k + 2) % 3;
        let (s, t) = (PI * angle / 180.).sin_cos();
        let mut m = ID;
        m[k][k] = (1. - t) + t;
        m[i][i] = t;
        m[j][j] = t;
        m[i][j] = -s;
        m[j][i] = s;
        Self(active(m).map(inverse))
    }
    pub fn apply(&self, p: Point) -> Point {
        apply(self.0, p)
    }
}

#[derive(Clone, Default)]
pub struct MachineFrameTransform {
    forward: Option<Matrix>,
    back: Option<Matrix>,
}
impl MachineFrameTransform {
    pub fn new(c: &PrintConfig) -> Self {
        let angle = if c.belt_frame_tilt_decouple { c.belt_frame_tilt_angle } else { c.belt_slice_rotation_angle };
        if !c.belt_printer || angle.abs() <= EPSILON {
            return Self::default();
        }
        let (s, t) = (PI * angle / 180.).sin_cos();
        if s.abs() <= EPSILON {
            return Self::default();
        }
        let mut m = ID;
        match c.belt_slice_rotation {
            BeltRotationAxis::X => {
                m[2][1] = t / s;
                m[1][1] = 1. / s.abs();
            }
            BeltRotationAxis::Y => {
                m[2][0] = -t / s;
                m[0][0] = 1. / s.abs();
            }
            _ => return Self::default(),
        }
        let forward = active(m);
        Self { forward, back: forward.map(inverse) }
    }
    pub fn apply(&self, p: Point) -> Point {
        apply(self.forward, p)
    }
    /// Extents in the model frame undo the output remap and gantry shear.
    /// This acts on vectors, so an inverted axis has no translation here.
    pub(crate) fn model_frame(c: &PrintConfig) -> orca_geometry::Transformation {
        use orca_geometry::Transformation;
        if !c.belt_printer {
            return Transformation::default();
        }
        let remap = [c.gcode_remap_x, c.gcode_remap_y, c.gcode_remap_z].map(|r| {
            let mut row = [0.; 3];
            row[r as usize % 3] = if (r as usize) < 3 { 1. } else { -1. };
            row
        });
        let inverse_frame = Self::new(c).back.unwrap_or(ID);
        Transformation::from_linear(remap).inverse().compose(Transformation::from_linear(inverse_frame))
    }
    pub fn apply_inverse(&self, p: Point) -> Point {
        apply(self.back, p)
    }
    pub fn is_active(&self) -> bool {
        self.forward.is_some()
    }
    pub fn transform(&self) -> Matrix {
        self.forward.unwrap_or(ID)
    }
}

#[derive(Clone)]
pub struct MachineKinematics {
    pub remap: [usize; 3],
    pub build_volume_max: Point,
    belt: Option<(BeltBackTransform, MachineFrameTransform)>,
}
impl Default for MachineKinematics {
    fn default() -> Self {
        Self { remap: [0, 1, 2], build_volume_max: [0.; 3], belt: None }
    }
}
impl MachineKinematics {
    pub fn install_belt(&mut self, c: &PrintConfig, world: bool) {
        self.belt = Some((
            if world { BeltBackTransform::default() } else { BeltBackTransform::new(c) },
            MachineFrameTransform::new(c),
        ));
    }
    pub fn must_emit_all_axes(&self) -> bool {
        self.belt.is_some() || self.remap != [0, 1, 2]
    }
    pub fn suppress_lift_at_unknown_position(&self) -> bool {
        self.must_emit_all_axes()
    }
    pub fn supports_arc_moves(&self) -> bool {
        self.belt.is_none() && self.remap[..2] == [0, 1]
    }
    pub fn to_machine(&self, p: Point) -> Point {
        let p = self.belt.as_ref().map_or(p, |(back, _)| back.apply(p));
        let p = self.remap.map(|r| {
            let i = r % 3;
            match r {
                0..3 => p[i],
                3..6 => -p[i],
                _ => self.build_volume_max[i] - p[i],
            }
        });
        self.belt.as_ref().map_or(p, |(_, frame)| frame.apply(p))
    }
}
