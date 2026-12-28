//! FlushVolPredictor.cpp RGB2LAB and CIEDE2000, used by FilamentGroup.cpp.
use crate::filament::Color;
use std::f64::consts::{PI, TAU};
fn lab(Color([r, g, b, _]): Color) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(|x| {
        let v = x as f64 / 255.;
        let linear = if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 };
        linear * 100.
    });
    let convert = |v: f64| if v > 0.008856f32 as f64 { v.powf(1. / 3.) } else { 7.787 * v + 0.137931 };
    let x = convert((0.412453 * r + 0.357580 * g + 0.180423 * b) / 95.0489);
    let y = convert((0.212671 * r + 0.715160 * g + 0.072169 * b) / 100.);
    let z = convert((0.019334 * r + 0.119193 * g + 0.950227 * b) / 108.8840);
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}
pub fn color_distance(a: Color, b: Color) -> f32 {
    let [l1, a1, b1] = lab(a);
    let [l2, a2, b2] = lab(b);
    let chroma = |a: f64, b: f64| (a * a + b * b).sqrt();
    let ratio = |c: f64| {
        let v = c.powf(7.);
        (v / (v + 25f64.powf(7.))).sqrt()
    };
    let scale = 1. + 0.5 * (1. - ratio((chroma(a1, b1) + chroma(a2, b2)) / 2.));
    let polar = |a: f64, b: f64| {
        let x = scale * a;
        let h = if x == 0. && b == 0. { 0. } else { b.atan2(x) };
        (chroma(x, b), if h < 0. { h + TAU } else { h })
    };
    let (c1, h1) = polar(a1, b1);
    let (c2, h2) = polar(a2, b2);
    let product = c1 * c2;
    let diff = h2 - h1;
    let sum = h1 + h2;
    let angle = if diff < -PI {
        diff + TAU
    } else if diff > PI {
        diff - TAU
    } else {
        diff
    };
    let dh = if product == 0. { 0. } else { 2. * product.sqrt() * (angle / 2.).sin() };
    let h = if product == 0. {
        sum
    } else if diff.abs() <= PI {
        sum / 2.
    } else if sum < TAU {
        (sum + TAU) / 2.
    } else {
        (sum - TAU) / 2.
    };
    let rad = |v: f64| v * PI / 180.;
    let t = 1. - 0.17 * (h - rad(30.)).cos() + 0.24 * (2. * h).cos() + 0.32 * (3. * h + rad(6.)).cos()
        - 0.2 * (4. * h - rad(63.)).cos();
    let theta = rad(30.) * (-((h - rad(275.)) / rad(25.)).powi(2)).exp();
    let c = (c1 + c2) / 2.;
    let l = ((l1 + l2) / 2. - 50.).powi(2);
    let dl = (l2 - l1) / (1. + 0.015 * l / (20. + l).sqrt());
    let dc = (c2 - c1) / (1. + 0.045 * c);
    let dh = dh / (1. + 0.015 * c * t);
    let rt = -(2. * theta).sin() * (2. * ratio(c));
    (dl * dl + dc * dc + dh * dh + rt * dc * dh).sqrt() as f32
}
