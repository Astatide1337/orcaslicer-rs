//! libnoise noisegen.cpp and the four spatial modules used by FuzzySkin.cpp.
use super::{NoiseType, vectors::VECTORS};
use std::num::Wrapping;

fn cell(x: f64) -> i32 {
    x as i32 - i32::from(x <= 0.)
}
fn index(x: i32, y: i32, z: i32, seed: i32) -> u32 {
    (1619 * x as i64 + 31337 * y as i64 + 6971 * z as i64 + 1013 * seed as i64) as u32
}
fn value(x: i32, y: i32, z: i32, seed: i32) -> f64 {
    let n = index(x, y, z, seed) & 0x7fffffff;
    let n = Wrapping(n ^ (n >> 13));
    let hash = n * (n * n * Wrapping(60493) + Wrapping(19990303)) + Wrapping(1376312589);
    // Clang drops the final mask after signed overflow in libnoise.
    1. - hash.0 as i32 as f64 / 1073741824.
}
fn voronoi([x, y, z]: [f64; 3]) -> f64 {
    let mut nearest = [0.; 3];
    let mut best = f64::MAX;
    for k in cell(z) - 2..=cell(z) + 2 {
        for j in cell(y) - 2..=cell(y) + 2 {
            for i in cell(x) - 2..=cell(x) + 2 {
                let a = i as f64 + value(i, j, k, 0);
                let b = j as f64 + value(i, j, k, 1);
                let c = k as f64 + value(i, j, k, 2);
                let d = (a - x) * (a - x) + (b - y) * (b - y) + (c - z) * (c - z);
                if d < best {
                    nearest = [a, b, c];
                    best = d
                }
            }
        }
    }
    let [i, j, k] = nearest.map(|t| t.floor() as i32);
    value(i, j, k, 0)
}
fn gradient(p: [f64; 3], seed: i32) -> f64 {
    let [x, y, z] =
        p.map(|t| if t.abs() >= 1073741824. { 2. * (t % 1073741824.) - 1073741824f64.copysign(t) } else { t });
    let [i, j, k] = [x, y, z].map(cell);
    let dot = |a, b, c| {
        let n = index(a, b, c, seed);
        let [u, v, w] = VECTORS[((n ^ (n >> 8)) & 255) as usize];
        (u * (x - a as f64) + v * (y - b as f64) + w * (z - c as f64)) * 2.12
    };
    let interp = |a: f64, b: f64, t: f64| {
        let s = t * t * (3. - 2. * t);
        (1. - s) * a + s * b
    };
    let row = |b, c| interp(dot(i, b, c), dot(i + 1, b, c), x - i as f64);
    let plane = |c| interp(row(j, c), row(j + 1, c), y - j as f64);
    interp(plane(k), plane(k + 1), z - k as f64)
}
pub(super) fn sample(cfg: &super::FuzzySkin, p: [f64; 3]) -> f64 {
    let mut p = p.map(|t| t * (1. / cfg.noise_scale));
    if cfg.noise == NoiseType::Voronoi {
        return voronoi(p);
    }
    let (mut sum, mut amplitude, mut weight) = (0., 1., 1.);
    for octave in 0..cfg.octaves {
        let signal = gradient(p, octave);
        let contribution = match cfg.noise {
            NoiseType::RidgedMulti => {
                let ridge = 1. - signal.abs();
                let s = ridge * ridge * weight;
                weight = (s * 2.).clamp(0., 1.);
                s
            }
            NoiseType::Billow => 2. * signal.abs() - 1.,
            _ => signal,
        };
        sum += contribution * amplitude;
        p = p.map(|t| t * 2.);
        amplitude *= if cfg.noise == NoiseType::RidgedMulti { 0.5 } else { cfg.persistence };
    }
    match cfg.noise {
        NoiseType::Billow => sum + 0.5,
        NoiseType::RidgedMulti => sum * 1.25 - 1.,
        _ => sum,
    }
}
