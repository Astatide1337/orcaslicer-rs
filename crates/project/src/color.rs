//! TextureToColor/ColorUtils.cpp. Preserve floating-point operation order,
//! particularly at the hue wrap and at equal-distance cluster boundaries.
use std::f64::consts::{PI, TAU};
pub type Rgb = [u8; 3];
type Lab = [f64; 3];
const D: f64 = 6. / 29.;
const WHITE: Lab = [0.95047, 1., 1.08883];
fn lab(rgb: Rgb) -> Lab {
    let [r, g, b] = rgb.map(|x| {
        let v = x as f64 / 255.;
        if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 }
    });
    let xyz = [
        r * 0.4124564 + g * 0.3575761 + b * 0.1804375,
        r * 0.2126729 + g * 0.7151522 + b * 0.0721750,
        r * 0.0193339 + g * 0.1191920 + b * 0.9503041,
    ];
    let [x, y, z] = [0, 1, 2].map(|i| {
        let t = xyz[i] / WHITE[i];
        if t > D * D * D { lab_root(t) } else { t / (3. * D * D) + 4. / 29. }
    });
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}
fn rgb([l, a, b]: Lab) -> Rgb {
    let f = (l + 16.) / 116.;
    let t = [a / 500. + f, f, f - b / 200.];
    let [x, y, z] = [0, 1, 2].map(|i| {
        let v = t[i];
        WHITE[i] * if v > D { v * v * v } else { 3. * D * D * (v - 4. / 29.) }
    });
    [
        3.2404542 * x - 1.5371385 * y - 0.4985314 * z,
        -0.969266 * x + 1.8760108 * y + 0.041556 * z,
        0.0556434 * x - 0.2040259 * y + 1.0572252 * z,
    ]
    .map(|v| {
        let v = if v <= 0.0031308 { 12.92 * v.max(0.) } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (v * 255.).round() as u8
    })
}
fn delta([l, a, b]: Lab, [m, x, y]: Lab) -> f64 {
    let norm = |u: f64, v: f64| (u * u + v * v).sqrt();
    let c = (norm(a, b) + norm(x, y)) / 2.;
    let c7 = c * c * c * c * c * c * c;
    let g = 1. + 0.5 * (1. - (c7 / (c7 + 6103515625.)).sqrt());
    let (a, x) = (a * g, x * g);
    let (u, v) = (norm(a, b), norm(x, y));
    let c = (u + v) / 2.;
    let hue = |h: f64| if h < 0. { h + TAU } else { h };
    let (h1, h2) = (hue(b.atan2(a)), hue(y.atan2(x)));
    let mut dh = h2 - h1;
    let mut h = h1 + h2;
    if dh.abs() > PI {
        dh -= TAU.copysign(dh);
        h += TAU;
    }
    h /= 2.;
    let t = 1. - 0.17 * (h - PI / 6.).cos() + 0.24 * (2. * h).cos() + 0.32 * (3. * h + PI / 30.).cos()
        - 0.20 * (4. * h - 3. * PI / 6.).cos();
    let c7 = c.powf(7.);
    let r = -2.
        * (c7 / (c7 + 6103515625.)).sqrt()
        * (60. * PI / 180. * (-((h * 180. / PI - 275.) / 25.).powi(2)).exp()).sin();
    let s = ((l + m) / 2. - 50.).powi(2);
    let dl = (m - l) / (1. + 0.015 * s / (20. + s).sqrt());
    let dc = (v - u) / (1. + 0.045 * c);
    let dh = 2. * (u * v).sqrt() * (dh / 2.).sin() / (1. + 0.015 * c * t);
    (dl * dl + dc * dc + dh * dh + r * dc * dh).sqrt()
}
pub fn difference(a: Rgb, b: Rgb) -> f64 {
    delta(lab(a), lab(b))
}
fn nearest(points: &[Lab], p: Lab) -> (usize, f64) {
    points
        .iter()
        .enumerate()
        .map(|(i, &q)| (i, delta(p, q)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, f64::MAX))
}
fn add(a: &mut Lab, b: Lab) {
    for i in 0..3 {
        a[i] += b[i];
    }
}
fn means(points: &[Lab], k: usize, running: &dyn Fn() -> bool) -> Option<Vec<Lab>> {
    running().then_some(())?;
    let mut avg = [0.; 3];
    for &p in points {
        add(&mut avg, p);
    }
    let first = nearest(points, avg.map(|v| v / points.len() as f64)).0;
    let mut centers = vec![points[first]];
    let mut dist = vec![f64::MAX; points.len()];
    for j in 1..k {
        running().then_some(())?;
        let mut far = 0;
        for (i, &p) in points.iter().enumerate() {
            dist[i] = dist[i].min(delta(p, centers[j - 1]));
            if dist[i] > dist[far] {
                far = i;
            }
        }
        centers.push(points[far]);
    }
    let mut ids = vec![0; points.len()];
    for _ in 0..50 {
        let mut changed = false;
        let mut counts = vec![0usize; k];
        let mut sums = vec![[0.; 3]; k];
        for (i, (id, &p)) in ids.iter_mut().zip(points).enumerate() {
            if i % 4096 == 0 && !running() {
                return None;
            }
            let j = nearest(&centers, p).0;
            changed |= *id != j;
            *id = j;
            counts[j] += 1;
            add(&mut sums[j], p);
        }
        if !changed {
            break;
        }
        for i in 0..k {
            if counts[i] != 0 {
                centers[i] = sums[i].map(|v| v / counts[i] as f64);
            } else {
                let mut best = -1.;
                for &p in points {
                    let d = (0..k).filter(|&j| counts[j] != 0).map(|j| delta(p, centers[j])).fold(f64::MAX, f64::min);
                    if d > best {
                        best = d;
                        centers[i] = p;
                    }
                }
            }
        }
    }
    Some(centers)
}
/// Zero requests the adaptive 99th-percentile radius search.
pub fn cluster(input: &[Rgb], count: usize) -> Option<(Vec<Rgb>, Vec<usize>)> {
    cluster_while(input, count, &|| true)
}

pub fn cluster_while(input: &[Rgb], count: usize, running: &dyn Fn() -> bool) -> Option<(Vec<Rgb>, Vec<usize>)> {
    if !running() || input.is_empty() || input.len() > super::MANY || count > 32 {
        return None;
    }
    let mut colors = input.to_vec();
    colors.sort_unstable();
    colors.dedup();
    let points: Vec<_> = colors.iter().copied().map(lab).collect();
    if colors.len() >= count && colors.len() > 1 {
        let centers = if count > 0 {
            means(&points, count, running)?
        } else {
            let max = points.len().min(32);
            let (mut lo, mut hi) = (1, max);
            let mut best = None;
            while lo <= hi {
                let mid = lo + (hi - lo) / 2;
                let trial = means(&points, mid, running)?;
                let mut d: Vec<_> = points.iter().map(|&v| nearest(&trial, v).1).collect();
                let i = (d.len() as f64 * 0.99) as usize;
                if *d.select_nth_unstable_by(i, f64::total_cmp).1 <= 25. {
                    hi = mid - 1;
                    best = Some(trial);
                } else {
                    lo = mid + 1;
                }
            }
            best.or_else(|| means(&points, max, running))?
        };
        colors = centers.into_iter().map(rgb).collect();
    }
    let centers: Vec<_> = colors.iter().copied().map(lab).collect();
    let mut labels = Vec::with_capacity(input.len());
    for chunk in input.chunks(4096) {
        running().then_some(())?;
        labels.extend(chunk.iter().map(|&p| nearest(&centers, lab(p)).0));
    }
    Some((colors, labels))
}

// Positive normal inputs only, as used by convert_xyz_to_lab. Adapted from
// glibc sysdeps/ieee754/dbl-64/s_cbrt.c, Copyright (C) 1997-2026 Free
// Software Foundation, Inc., LGPL-2.1-or-later. Rust's cbrt rounds differently.
#[allow(clippy::excessive_precision)]
fn lab_root(x: f64) -> f64 {
    let e = (x.to_bits() >> 52) as i32 - 1022;
    let m = f64::from_bits((x.to_bits() & ((1 << 52) - 1)) | (1022 << 52));
    let a = 1.2599210498948731648;
    let b = 1.5874010519681994748;
    let f = [1. / b, 1. / a, 1., a, b][(2 + e % 3) as usize];
    let u = [
        0.784932344976639262,
        -1.83469277483613086,
        2.44693122563534430,
        -2.11499494167371287,
        1.50819193781584896,
        0.354895765043919860,
    ]
    .into_iter()
    .fold(-0.145263899385486377, |v: f64, c| v.mul_add(m, c));
    let t = u * u * u;
    u * (t + 2. * m) / (2. * t + m) * f * 2f64.powi(e / 3)
}

/// TextureToColor::repair_cluster_smooth keeps at least one seed face per
/// requested center, but discards unused centers for adaptive clustering.
pub fn face_clusters(source: &[Rgb], count: usize) -> Option<(Vec<Rgb>, Vec<usize>)> {
    let (colors, labels) = cluster(source, count)?;
    retain_centers(source, count, colors, labels)
}

fn retain_centers(
    source: &[Rgb],
    count: usize,
    mut colors: Vec<Rgb>,
    mut labels: Vec<usize>,
) -> Option<(Vec<Rgb>, Vec<usize>)> {
    let mut uses = vec![0usize; colors.len()];
    for &i in &labels {
        uses[i] += 1;
    }
    if count == 0 {
        let mut map = vec![0; colors.len()];
        let mut kept = Vec::new();
        for (i, &c) in colors.iter().enumerate() {
            if uses[i] > 0 {
                map[i] = kept.len();
                kept.push(c);
            }
        }
        colors = kept;
        for id in &mut labels {
            *id = map[*id];
        }
    } else {
        for i in 0..uses.len() {
            if uses[i] > 0 {
                continue;
            }
            let mut cost = f64::MAX;
            let mut face = None;
            for (j, &old) in labels.iter().enumerate() {
                if uses[old] <= 1 {
                    continue;
                }
                let d = difference(source[j], colors[i]) - difference(source[j], colors[old]);
                if d < cost {
                    cost = d;
                    face = Some(j);
                }
            }
            let j = face?;
            uses[labels[j]] -= 1;
            labels[j] = i;
            uses[i] += 1;
        }
    }
    Some((colors, labels))
}

/// The reference enforces center usage twice, before and after smoothing.
pub fn smooth_clusters(
    mesh: &orca_mesh::IndexedTriangleSet,
    source: &[Rgb],
    count: usize,
    level: u8,
) -> Option<(orca_mesh::IndexedTriangleSet, Vec<Rgb>, Vec<usize>)> {
    smooth_clusters_with_progress(mesh, source, count, level, &|_| true)
}

/// Phase percentages within TextureToColor::repair_cluster_smooth.
pub fn smooth_clusters_with_progress(
    mesh: &orca_mesh::IndexedTriangleSet,
    source: &[Rgb],
    count: usize,
    level: u8,
    progress: &dyn Fn(usize) -> bool,
) -> Option<(orca_mesh::IndexedTriangleSet, Vec<Rgb>, Vec<usize>)> {
    let (colors, labels) = cluster_while(source, count, &|| progress(20))?;
    progress(40).then_some(())?;
    let (colors, mut labels) = retain_centers(source, count, colors, labels)?;
    progress(65).then_some(())?;
    let out = crate::color_smooth::smooth(mesh, &mut labels, level)?;
    progress(90).then_some(())?;
    let (colors, labels) = retain_centers(source, count, colors, labels)?;
    Some((out, colors, labels))
}

pub fn assign(object: &mut orca_model::ModelObject, ids: &[usize]) -> std::io::Result<()> {
    use orca_config::Value;
    let [volume] = object.volumes.as_mut_slice() else { return Err(super::bad()) };
    if ids.len() != volume.mesh.indices().len() || ids.iter().any(|&i| !(1..=32).contains(&i)) {
        return Err(super::bad());
    }
    let first = *ids.first().ok_or_else(super::bad)? as i32;
    object.config.insert("extruder", Value::Int(first));
    volume.config.insert("extruder", Value::Int(first));
    volume.mmu_segmentation_facets = Default::default();
    for (i, &id) in ids.iter().enumerate() {
        if !volume.mmu_segmentation_facets.set_triangle_from_string(i, super::paint::CODES[id]) {
            return Err(super::bad());
        }
    }
    Ok(())
}

#[test]
fn reference_red_blue() {
    // oracle/texture/color.cpp, adaptive palette, two samples of each colour.
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    assert_eq!(difference(red, blue).to_bits(), 4_632_357_975_302_624_381);
    assert_eq!(cluster(&[red, blue, red, blue], 0), Some((vec![blue, red], vec![1, 0, 1, 0])));
}

#[test]
fn interruption_aborts_both_palette_searches_before_label_assignment() {
    let samples: Vec<_> = (0..128u8).map(|i| [i, 255 - i, i * 2]).collect();
    for count in [0, 8] {
        let calls = std::cell::Cell::new(0);
        assert!(
            cluster_while(&samples, count, &|| {
                calls.set(calls.get() + 1);
                calls.get() < 6
            })
            .is_none()
        );
        assert_eq!(calls.get(), 6);
        assert!(cluster(&samples, count).is_some());
    }
}
