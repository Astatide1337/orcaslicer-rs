//! Purge volumes between filament colours (`FlushVolCalc`, `FlushVolPredictor`, `get_min_flush_volumes`).
use crate::{DynamicConfig, option::get_at};
use std::f64::consts::PI;
use std::path::Path;

pub const MIN_FLUSH_VOLUME_FROM_SUPPORT: i32 = 700;
pub const FLUSH_VOLUME_TO_SUPPORT: i32 = 230;
pub const MAX_FLUSH_VOLUME: i32 = 20000;

type Rgb = [u8; 3];

/// `BitmapCache::parse_color4`: red, green, blue and alpha. Digits before a malformed one count.
pub fn parse_color4(text: &str) -> [u8; 4] {
    let mut out = [0, 0, 0, 255];
    let Some(digits) = text.strip_prefix('#').map(str::as_bytes).filter(|d| matches!(d.len(), 6 | 8)) else {
        return out;
    };
    let hex = |d: u8| char::from(d).to_digit(16).map(|v| v as u8);
    for (byte, pair) in out.iter_mut().zip(digits.chunks(2)) {
        let (Some(high), Some(low)) = (hex(pair[0]), hex(pair[1])) else { break };
        *byte = high * 16 + low;
    }
    out
}

/// Measured volumes for pairs of colours.
#[derive(Debug, Default)]
struct Measured {
    colors: Vec<Rgb>,
    volumes: Vec<(Rgb, Rgb, f32)>,
}

impl Measured {
    /// Nothing if a line is malformed or the file is missing, as upstream.
    fn parse(text: &str) -> Option<Self> {
        let color = |t: &str| (t.len() == 7 && t.starts_with('#')).then(|| parse_color4(t)).map(|c| [c[0], c[1], c[2]]);
        let mut lines = text.lines().skip(1);
        let colors = lines.next()?.split_ascii_whitespace().map(color).collect::<Option<_>>()?;
        let volume = |line: &str| {
            let mut words = line.split_ascii_whitespace();
            Some((color(words.next()?)?, color(words.next()?)?, words.next()?.parse().ok()?))
        };
        Some(Self { colors, volumes: lines.skip(1).map(volume).collect::<Option<_>>()? })
    }

    fn predict(&self, from: Rgb, to: Rgb) -> Option<f32> {
        let known = |c| self.colors.iter().copied().find(|k| color_distance(*k, c) <= 5.);
        let (from, to) = (known(from)?, known(to)?);
        self.volumes.iter().find(|v| (v.0, v.1) == (from, to)).map(|v| v.2)
    }
}

fn lab(color: Rgb) -> [f64; 3] {
    let gamma = |v: u8| {
        let x = f64::from(v) / 255.;
        (if x > 0.04045 { ((x + 0.055) / 1.055).powf(2.4) } else { x / 12.92 }) * 100.
    };
    let [r, g, b] = color.map(gamma);
    let x = 0.412453 * r + 0.357580 * g + 0.180423 * b;
    let y = 0.212671 * r + 0.715160 * g + 0.072169 * b;
    let z = 0.019334 * r + 0.119193 * g + 0.950227 * b;
    let f = |t: f64| if t > f64::from(0.008856f32) { t.powf(1. / 3.) } else { 7.787 * t + 0.137931 };
    let (x, y, z) = (f(x / 95.0489), f(y / 100.), f(z / 108.8840));
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

/// The CIEDE2000 distance.
fn color_distance(first: Rgb, second: Rgb) -> f32 {
    let radians = |degrees: f64| degrees * PI / 180.;
    let ([l1, a1, b1], [l2, a2, b2]) = (lab(first), lab(second));
    let far = 25f64.powf(7.);
    let mean = ((a1 * a1 + b1 * b1).sqrt() + (a2 * a2 + b2 * b2).sqrt()) / 2.;
    let mean_7 = mean.powf(7.);
    let g = 0.5 * (1. - (mean_7 / (mean_7 + far)).sqrt());
    let polar = |a: f64, b: f64| {
        let a = (1. + g) * a;
        let hue = if a == 0. && b == 0. { 0. } else { b.atan2(a) };
        ((a * a + b * b).sqrt(), if hue < 0. { hue + PI * 2. } else { hue })
    };
    let ((c1, h1), (c2, h2)) = (polar(a1, b1), polar(a2, b2));
    let (delta_l, delta_c, product) = (l2 - l1, c2 - c1, c1 * c2);
    let mut delta_h = 0.;
    if product != 0. {
        delta_h = h2 - h1;
        if delta_h < -PI {
            delta_h += 2. * PI;
        } else if delta_h > PI {
            delta_h -= 2. * PI;
        }
        delta_h = 2. * product.sqrt() * (delta_h / 2.).sin();
    }
    let (l_mean, c_mean, h_sum) = ((l1 + l2) / 2., (c1 + c2) / 2., h1 + h2);
    let h_mean = if product == 0. {
        h_sum
    } else if (h1 - h2).abs() <= PI {
        h_sum / 2.
    } else if h_sum < 2. * PI {
        (h_sum + 2. * PI) / 2.
    } else {
        (h_sum - 2. * PI) / 2.
    };
    let t = 1. - 0.17 * (h_mean - radians(30.)).cos()
        + 0.24 * (2. * h_mean).cos()
        + 0.32 * (3. * h_mean + radians(6.)).cos()
        - 0.2 * (4. * h_mean - radians(63.)).cos();
    let theta = radians(30.) * (-((h_mean - radians(275.)) / radians(25.)).powf(2.)).exp();
    let c_mean_7 = c_mean.powf(7.);
    let r_c = 2. * (c_mean_7 / (c_mean_7 + far)).sqrt();
    let l_2 = (l_mean - 50.).powf(2.);
    let l = delta_l / (1. + (0.015 * l_2) / (20. + l_2).sqrt());
    let c = delta_c / (1. + 0.045 * c_mean);
    let h = delta_h / (1. + 0.015 * c_mean * t);
    let r_t = -(2. * theta).sin() * r_c;
    (l.powf(2.) + c.powf(2.) + h.powf(2.) + r_t * c * h).sqrt() as f32
}

fn to_radians(degree: f32) -> f32 {
    (f64::from(degree / 180.) * PI) as f32
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    (f64::from(r) * 0.3 + f64::from(g) * 0.59 + f64::from(b) * 0.11) as f32
}

fn hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let delta = max - min;
    let hue = if f64::from(delta) < 0.001 {
        0.
    } else if max == r {
        60. * (((g - b) / delta) % 6.)
    } else if max == g {
        60. * ((b - r) / delta + 2.)
    } else {
        60. * ((r - g) / delta + 4.)
    };
    [hue, if f64::from(max) < 0.001 { 0. } else { delta / max }, max]
}

/// `FlushVolCalculator` for one type of nozzle.
#[derive(Debug)]
pub struct FlushVolumes {
    dataset: i32,
    measured: Option<Measured>,
}

impl FlushVolumes {
    pub fn new(resources: &Path, dataset: i32) -> Self {
        let name = match dataset {
            0 => "flush_data_standard.txt",
            1 => "flush_data_dual_standard.txt",
            2 => "flush_data_dual_highflow.txt",
            _ => return Self { dataset, measured: None },
        };
        let text = std::fs::read_to_string(resources.join("flush").join(name)).ok();
        Self { dataset, measured: text.and_then(|t| Measured::parse(&t)) }
    }

    /// `FlushVolPredictor::get_min_flush_volume`: the smallest volume that was measured.
    pub fn measured_min(&self) -> Option<i32> {
        self.measured.as_ref()?.volumes.iter().map(|v| v.2 as i32).min()
    }

    fn known(&self, from: Rgb, to: Rgb) -> Option<f32> {
        self.measured.as_ref()?.predict(from, to)
    }

    fn by_colour(&self, from: Rgb, to: Rgb) -> i32 {
        if self.dataset == 0
            && let Some(volume) = self.known(from, to)
        {
            return volume as i32;
        }
        let (from, to) = (from.map(|v| f32::from(v) / 255.), to.map(|v| f32::from(v) / 255.));
        let (h1, h2) = (hsv(from), hsv(to));
        let (a1, a2) = (to_radians(h1[0]), to_radians(h2[0]));
        let dx = a1.cos() * h1[1] * h1[2] - a2.cos() * h2[1] * h2[2];
        let dy = a1.sin() * h1[1] * h1[2] - a2.sin() * h2[1] * h2[2];
        let mut distance = (dx * dx + dy * dy).sqrt().min(1.2);
        // A bright colour shows more of a dark one before it than the other way round.
        let (light, dark) = (luminance(to), luminance(from));
        let by_light = if light >= dark {
            (light - dark).powf(0.7) * 560.
        } else {
            distance = distance.min((0.67 * f64::from(h2[2]) + 0.33 * f64::from(h1[2])) as f32);
            (dark - light) * 80.
        };
        let by_hue = 230. * distance;
        let sum = by_hue * by_hue + by_light * by_light - 2. * by_hue * by_light * to_radians(120.).cos();
        sum.sqrt().max(60.) as i32
    }

    /// The volume from one colour to another, as red, green, blue and alpha.
    pub fn volume(&self, from: [u8; 4], to: [u8; 4], min: i32) -> i32 {
        // What is transparent counts as white.
        let opaque = |c: [u8; 4]| if c[3] == 0 { [255; 3] } else { [c[0], c[1], c[2]] };
        let (from, to) = (opaque(from), opaque(to));
        if self.dataset != 0
            && let Some(volume) = self.known(from, to)
        {
            return (volume as i32).min(MAX_FLUSH_VOLUME);
        }
        let mut volume = self.by_colour(from, to) as f32;
        // Upstream compares a luminance of up to 255 with thresholds of up to 1.
        let (dark, light) = (luminance(from.map(f32::from)), luminance(to.map(f32::from)));
        if self.dataset != 0 && dark > 180. / 255. && light < 75. / 255. {
            volume = (f64::from(volume) * 1.3) as f32;
        }
        ((volume + min as f32) as i32).min(MAX_FLUSH_VOLUME)
    }
}

impl DynamicConfig {
    /// `get_min_flush_volumes`: what stays in `nozzle` and has to go before each filament is pure.
    pub fn min_flush_volumes(&self, nozzle: usize) -> Vec<i32> {
        let nozzle_volume = self.floats("nozzle_volume").map_or(0, |v| *get_at(v, nozzle) as i32);
        let level = self.int("enable_long_retraction_when_cut").unwrap_or(0);
        let active = self.bools("long_retractions_when_cut").is_some_and(|v| v.get(nozzle) == Some(&1));
        let count = self.floats("filament_diameter").map_or(0, <[f64]>::len);
        let printer = self.floats("retraction_distances_when_cut").map_or(18., |v| v.get(nozzle).map_or(0., |d| *d));
        let distances = self.floats("filament_retraction_distances_when_cut").unwrap_or(&[18.]);
        let enabled = self.bools("filament_long_retractions_when_cut").unwrap_or(&[]);
        let of_filament = |i: usize| {
            let distance = distances.get(i).or(distances.first()).map_or(18., |d| *d);
            let length = match enabled.get(i).or(enabled.first()) {
                None | Some(0) => 0,
                // `EnableFilament`
                Some(1) if level == 2 => (if distance.is_nan() { printer } else { distance }) as i32,
                _ if level != 0 && active => printer as i32,
                _ => 0,
            };
            (f64::from(nozzle_volume) - PI * 1.75 * 1.75 / 4. * f64::from(length)) as i32
        };
        (0..count).map(of_filament).collect()
    }
}

/// Whether the flush matrix or a multiplier disables a transition between
/// two distinct filaments used on the plate. Filament IDs are one-based.
pub fn has_zero_flush_volume_for_used_filaments(matrix: &[f64], multipliers: &[f64], used_filaments: &[i32]) -> bool {
    if used_filaments.len() < 2 || multipliers.is_empty() || !matrix.len().is_multiple_of(multipliers.len()) {
        return false;
    }
    let block_len = matrix.len() / multipliers.len();
    let row_len = block_len.isqrt();
    if row_len < 2 || row_len * row_len != block_len {
        return false;
    }

    let mut used: Vec<_> = used_filaments
        .iter()
        .filter_map(|&id| {
            let id = usize::try_from(id).ok()?;
            (1..=row_len).contains(&id).then(|| id - 1)
        })
        .collect();
    used.sort_unstable();
    used.dedup();
    used.len() >= 2
        && (multipliers.contains(&0.)
            || matrix.chunks_exact(block_len).any(|block| {
                used.iter().any(|&from| used.iter().any(|&to| from != to && block[from * row_len + to] == 0.))
            }))
}
