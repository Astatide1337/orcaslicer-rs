//! TriangleMesh.cpp. Mesh order matters for subsequent facet annotations.
use crate::{Face, IndexedTriangleSet as Mesh};
use orca_geometry::Vec3f;
use std::f64::consts::{PI, TAU};

fn mesh(vertices: Vec<Vec3f>, faces: Vec<Face>) -> Mesh {
    Mesh::new(vertices, faces).expect("finite primitive dimensions and valid indices")
}

pub fn its_make_cube(x: f64, y: f64, z: f64) -> Mesh {
    let [x, y, z] = [x, y, z].map(|v| v as f32);
    mesh(
        vec![[x, y, 0.], [x, 0., 0.], [0.; 3], [0., y, 0.], [x, y, z], [0., y, z], [0., 0., z], [x, 0., z]],
        vec![
            [0, 1, 2],
            [0, 2, 3],
            [4, 5, 6],
            [4, 6, 7],
            [0, 4, 7],
            [0, 7, 1],
            [1, 7, 6],
            [1, 6, 2],
            [2, 6, 5],
            [2, 5, 3],
            [4, 0, 3],
            [4, 3, 5],
        ],
    )
}

fn rotated(angle: f32, r: f32, z: f32) -> Vec3f {
    let (s, c) = angle.sin_cos();
    [c * 0. - s * r, s * 0. + c * r, z]
}
fn steps(angle: f64) -> usize {
    assert!(angle.is_finite() && angle > 0.);
    (TAU / angle).ceil() as usize
}
fn rings(radius: f32, top: f32, h: f32, fa: f64) -> Mesh {
    let n = steps(fa);
    let step = TAU / n as f64;
    let mut v = vec![[0.; 3], [0., 0., h]];
    let mut f = Vec::with_capacity(4 * n);
    for i in 0..n {
        let a = (step * i as f64) as f32;
        v.extend([rotated(a, radius, 0.), rotated(a, top, h)]);
        if i != 0 {
            let j = v.len() - 1;
            f.extend([[0, j - 1, j - 3], [j, 1, j - 2], [j, j - 2, j - 3], [j, j - 3, j - 1]]);
        }
    }
    let j = v.len() - 1;
    f.extend([[0, 2, j - 1], [3, 1, j], [j, 2, 3], [j, j - 1, 2]]);
    mesh(v, f)
}

pub fn its_make_cylinder(r: f64, h: f64, fa: f64) -> Mesh {
    rings(r as f32, r as f32, h as f32, fa)
}
pub fn its_make_frustum(r: f64, h: f64, fa: f64) -> Mesh {
    rings(r as f32, 0.5 * r as f32, h as f32, fa)
}

pub fn its_make_cone(r: f64, h: f64, fa: f64) -> Mesh {
    assert!(fa.is_finite() && fa > 0.);
    let mut v = vec![[0.; 3], [0., 0., h as f32]];
    let mut f = vec![];
    // Cone increments the requested angle instead of redistributing it.
    let mut a = 0_f64;
    while a < TAU {
        let i = v.len();
        v.push([(r * a.cos()) as f32, (r * a.sin()) as f32, 0.]);
        if i > 2 {
            f.extend([[0, i, i - 1], [1, i - 1, i]])
        }
        a += fa;
    }
    let last = v.len() - 1;
    f.extend([[0, 2, last], [1, last, 2]]);
    mesh(v, f)
}

pub fn its_make_torus(r: f64, h: f64, major: f64, minor: f64) -> Mesh {
    let n = steps(major);
    let m = steps(minor);
    let mut v = Vec::with_capacity(n * m);
    let mut f = Vec::with_capacity(2 * n * m);
    for i in 0..n {
        let (s, c) = (i as f64 * (TAU / n as f64)).sin_cos();
        for j in 0..m {
            let (y, x) = (j as f64 * (TAU / m as f64)).sin_cos();
            v.push([((r + h * x) * c) as f32, ((r + h * x) * s) as f32, (h * y) as f32]);
            let next = (i + 1) % n * m;
            let k = (j + 1) % m;
            f.extend([[i * m + j, next + j, next + k], [i * m + j, next + k, i * m + k]]);
        }
    }
    mesh(v, f)
}

fn globe(r: f64, h: f64, sectors: usize, stacks: usize, offset: f64) -> Mesh {
    let da = (TAU / sectors as f64) as f32;
    let db = (PI / stacks as f64) as f32;
    let mut v = Vec::with_capacity((stacks - 1) * sectors + 2);
    let mut f = Vec::with_capacity(2 * (stacks - 1) * sectors);
    for i in 0..=stacks {
        let (s, c) = (0.5 * PI - (db * i as f32) as f64).sin_cos();
        let xy = r * c;
        if i == 0 || i == stacks {
            v.push([xy as f32, 0., (h * s) as f32]);
        } else {
            for j in 0..sectors {
                let (y, x) = ((da * j as f32) as f64 + offset).sin_cos();
                v.push([(xy * x) as f32, (xy * y) as f32, (r * s) as f32]);
            }
        }
    }
    let index = |i, j| {
        if i == 0 {
            0
        } else if i == stacks {
            v.len() - 1
        } else {
            1 + (i - 1) * sectors + j % sectors
        }
    };
    for i in 0..stacks {
        for j in 0..sectors {
            let a = index(i, j + 1);
            let b = index(i + 1, j);
            if i != 0 {
                f.push([index(i, j), b, a])
            }
            if i + 1 != stacks {
                f.push([a, b, index(i + 1, j + 1)])
            }
        }
    }
    mesh(v, f)
}

pub fn its_make_sphere(r: f64, fa: f64) -> Mesh {
    globe(r, r, steps(fa), (PI / fa).ceil() as usize, 0.)
}
pub fn its_make_frustum_dowel(r: f64, h: f64, sectors: usize) -> Mesh {
    globe(r, h, sectors, 2, 0.25 * PI)
}

pub fn its_make_snap(r: f64, h: f64, space: f32, bulge: f32) -> Mesh {
    let r = r as f32;
    let h = h as f32;
    let gap = space * r;
    let middle = (1. + bulge) * r;
    let flatten = (r - middle) / middle;
    let fs = (1. - flatten) * (1. - flatten);
    let bottom_angle = (gap / r).acos();
    let top_angle = (gap / (0.5 * r)).acos();
    let mut v = vec![];
    let mut f = vec![];
    let half = std::f32::consts::FRAC_PI_2;
    for (x, rot) in [(-gap, half), (gap, 3. * half)] {
        let base = v.len();
        v.extend([[x, 0., 0.], [x, 0., h]]);
        let mut a = rot - bottom_angle;
        let mut b = rot - top_angle;
        for step in 0..=20 {
            let s = a.sin();
            let length = (r * r / (1. + (1. / fs - 1.) * (s * s))).sqrt();
            v.extend([rotated(a, r, 0.), rotated(a, length, 0.5 * h), rotated(b, 0.5 * r, h)]);
            let j = v.len() - 1;
            if step == 0 {
                f.extend([[base, j - 2, j - 1], [base, j - 1, j], [base, j, base + 1]]);
            } else {
                f.extend([
                    [base, j - 2, j - 5],
                    [j - 2, j - 1, j - 5],
                    [j - 1, j - 4, j - 5],
                    [j - 4, j - 1, j],
                    [j, j - 3, j - 4],
                    [j, base + 1, j - 3],
                ]);
            }
            a += bottom_angle / 10.;
            b += top_angle / 10.;
        }
        let j = v.len() - 1;
        f.extend([[base, base + 1, j], [base, j, j - 1], [base, j - 1, j - 2]]);
    }
    mesh(v, f)
}
