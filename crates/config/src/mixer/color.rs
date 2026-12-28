//! FilamentMixerModel.hpp and the measured-color lookup in ColorDecomposeRecipe.cpp.
use super::model::{COEF, INTERCEPT, POWERS};
use std::sync::LazyLock;

pub fn filament_mixer_lerp(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    if t <= 0. {
        return a;
    }
    if t >= 1. {
        return b;
    }
    let inputs = [a[0] as f64, a[1] as f64, a[2] as f64, b[0] as f64, b[1] as f64, b[2] as f64, t as f64];
    let mut sum = INTERCEPT;
    for (powers, coef) in POWERS.iter().zip(&COEF) {
        let mut feature = 1.;
        for (&e, x) in powers.iter().zip(inputs) {
            let mut p = 1.;
            for _ in 0..e {
                p *= x
            }
            feature *= p
        }
        for i in 0..3 {
            sum[i] += feature * coef[i]
        }
    }
    sum.map(|v| v as u8)
}
pub fn filament_mixer_lerp_float(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let byte = |x: f32| (x.clamp(0., 1.) * 255. + 0.5) as u8;
    filament_mixer_lerp(a.map(byte), b.map(byte), t).map(|v| v as f32 / 255.)
}
pub fn filament_mixer_lerp_linear_float(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let srgb = |v: f32| {
        let x = v.clamp(0., 1.);
        if x >= 0.0031308 { 1.055 * x.powf(1. / 2.4) - 0.055 } else { 12.92 * x }
    };
    filament_mixer_lerp_float(a.map(srgb), b.map(srgb), t)
        .map(|x| if x >= 0.04045 { ((x + 0.055) / 1.055).powf(2.4) } else { x / 12.92 })
}
fn parse(s: &str) -> [u8; 3] {
    let mut out = [128; 3];
    if s.len() < 7 || !s.starts_with('#') {
        return out;
    }
    let mut tail = &s[1..];
    for x in &mut out {
        tail = tail.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let n = tail.bytes().take(2).take_while(u8::is_ascii_hexdigit).count();
        let Ok(v) = u8::from_str_radix(&tail[..n], 16) else { return [128; 3] };
        *x = v;
        tail = &tail[n..]
    }
    out
}
fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}
pub fn blend_color(a: &str, b: &str, t: f32) -> String {
    hex(filament_mixer_lerp(parse(a), parse(b), t))
}
pub fn blend_color_multi(colors: &[String], weights: &[i32]) -> String {
    if colors.len() == 1 {
        return hex(parse(&colors[0]));
    }
    if colors.len() == weights.len()
        && colors.len() >= 2
        && let Some(s) = measured(colors, weights)
    {
        return s;
    }
    let mut total = 0;
    let mut rgb = [0; 3];
    for (c, &w) in colors.iter().zip(weights) {
        if w > 0 {
            total += w;
            rgb = filament_mixer_lerp(rgb, parse(c), w as f32 / total as f32)
        }
    }
    hex(rgb)
}
fn lab_hex([l, a, b]: [f64; 3]) -> String {
    let inverse = |t: f64| {
        let q = t * t * t;
        if q > 216. / 24389. { q } else { (t * 116. - 16.) / (24389. / 27.) }
    };
    let f = (l + 16.) / 116.;
    let x = 0.95047 * inverse(a / 500. + f);
    let y = inverse(f);
    let z = 1.08883 * inverse(f - b / 200.);
    hex([
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.057 * z,
    ]
    .map(|v| {
        let v = v.clamp(0., 1.);
        let gamma = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (gamma * 255.).round() as u8
    }))
}
// Canonicalized components, Lab values and hex from resources/filament_mixing/standard_color_recipes.json.
type Recipe = (Vec<(&'static str, i32)>, [f64; 3], &'static str);
static RECIPES: LazyLock<Vec<Recipe>> =
    LazyLock::new(|| serde_json::from_str(include_str!("recipes.json")).expect("bundled standard colors"));
fn measured(colors: &[String], weights: &[i32]) -> Option<String> {
    let mut input: Vec<_> = colors.iter().map(|s| s.to_ascii_uppercase()).zip(weights.iter().copied()).collect();
    input.sort();
    let sum = weights.iter().sum::<i32>();
    if sum > 0 && sum != 100 {
        let mut largest = 0;
        let mut left = 100;
        for i in 0..input.len() {
            input[i].1 = (input[i].1 as f64 * 100. / sum as f64).round() as i32;
            left -= input[i].1;
            if input[i].1 > input[largest].1 {
                largest = i
            }
        }
        input[largest].1 += left
    }
    if input.iter().any(|(_, w)| *w < 20 || input.len() == 2 && *w > 80) {
        return None;
    }
    let mut anchors = vec![];
    for (pairs, lab, color) in RECIPES.iter() {
        if pairs.len() != input.len() || pairs.iter().zip(&input).any(|(a, b)| a.0 != b.0) {
            continue;
        }
        if pairs.iter().zip(&input).all(|(a, b)| a.1 == b.1) {
            return Some(color.to_string());
        }
        let dx = (input[0].1 - pairs[0].1) as f64;
        let dy = (input[1].1 - pairs[1].1) as f64;
        let distance = (dx * dx + dy * dy).sqrt();
        anchors.push((pairs[0].1, lab, distance, color))
    }
    if anchors.len() < 2 {
        return None;
    }
    if input.len() == 2 {
        anchors.sort_by_key(|a| a.0);
        let i = anchors.partition_point(|a| a.0 <= input[0].1).saturating_sub(1).min(anchors.len() - 2);
        let (a, b) = (anchors[i], anchors[i + 1]);
        let t = if b.0 > a.0 { (input[0].1 - a.0) as f64 / (b.0 - a.0) as f64 } else { 0. };
        return Some(lab_hex(std::array::from_fn(|i| a.1[i] + t * (b.1[i] - a.1[i]))));
    }
    // libstdc++ partial_sort uses a max heap. Equal distances pick the right
    // child during sift-down, which can change the third color in the blend.
    if anchors.len() >= 3 {
        let sift = |a: &mut [(_, _, f64, _)]| {
            let child = if a[2].2 < a[1].2 { 1 } else { 2 };
            if a[child].2 >= a[0].2 {
                a.swap(0, child);
            }
        };
        sift(&mut anchors);
        for i in 3..anchors.len() {
            if anchors[i].2 < anchors[0].2 {
                anchors.swap(0, i);
                sift(&mut anchors);
            }
        }
        anchors.swap(0, 2);
        if anchors[0].2 < anchors[1].2 {
            anchors.swap(0, 1);
        }
    } else if anchors[0].2 > anchors[1].2 {
        anchors.swap(0, 1);
    }
    let mut result = [0.; 3];
    let mut den = 0.;
    for (_, lab, d, color) in anchors.iter().take(3) {
        if *d == 0. {
            return Some(color.to_string());
        }
        let w = 1. / (d * d);
        for i in 0..3 {
            result[i] += w * lab[i]
        }
        den += w
    }
    Some(lab_hex(result.map(|v| v / den)))
}
