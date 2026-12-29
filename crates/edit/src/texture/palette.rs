//! GLGizmoTextureDisplacement::make_palette_quantizer. The shader and
//! the bake use the same 24³ colour cells, distinct from OBJ clustering.
use super::V;
const E: usize = 24;

fn lab(rgb: V) -> V {
    let [r, g, b] = rgb.map(|v| if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 });
    let [x, y, z] = [
        (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047,
        0.2126 * r + 0.7152 * g + 0.0722 * b,
        (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883,
    ]
    .map(|v| if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16. / 116. });
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

// ColorSpaceConvert.cpp uses double literals and stores intermediates in floats.
fn delta([l1, a1, b1]: V, [l2, a2, b2]: V) -> f32 {
    let chroma = |a: f32, b: f32| ((a as f64).powi(2) + (b as f64).powi(2)).sqrt() as f32;
    let ratio = |c: f32| {
        let p = (c as f64).powi(7);
        (p / (p + 25f64.powi(7))).sqrt()
    };
    let rad = |d: f32| std::f64::consts::TAU * d as f64 / 360.;
    let avg_l = (l1 + l2) * 0.5;
    let g = ((1. - ratio((chroma(a1, b1) + chroma(a2, b2)) * 0.5)) * 0.5) as f32;
    let polar = |a: f32, b: f32| {
        let a = (a as f64 * (1. + g as f64)) as f32;
        let h = (360. * b.atan2(a) as f64 / std::f64::consts::TAU) as f32;
        (chroma(a, b), if h < 0. { h + 360. } else { h })
    };
    let (c1, h1) = polar(a1, b1);
    let (c2, h2) = polar(a2, b2);
    let c = (c1 + c2) * 0.5;
    let mut dh = h2 - h1;
    let h = if dh.abs() > 180. {
        dh += if h2 <= h1 { 360. } else { -360. };
        (((h1 + h2) as f64 + 360.) * 0.5) as f32
    } else {
        (h1 + h2) * 0.5
    };
    let t = (1. - 0.17 * rad(h - 30.).cos() + 0.24 * rad(2. * h).cos() + 0.32 * rad((3. * h as f64 + 6.) as f32).cos()
        - 0.2 * rad(4. * h - 63.).cos()) as f32;
    let dh = (2. * (c1 * c2).sqrt() as f64 * (rad(dh) * 0.5).sin()) as f32;
    let l = (avg_l as f64 - 50.).powi(2);
    let sl = (1. + 0.015 * l / (20. + l).sqrt()) as f32;
    let sc = (1. + 0.045 * c as f64) as f32;
    let sh = (1. + 0.015 * c as f64 * t as f64) as f32;
    let theta = (30. * (-((h as f64 - 275.) / 25.).powi(2)).exp()) as f32;
    let rc = (2. * ratio(c)) as f32;
    let rt = (-(rc as f64) * (2. * rad(theta)).sin()) as f32;
    let (dl, dc, dh) = ((l2 - l1) / sl, (c2 - c1) / sc, dh / sh);
    ((dl as f64).powi(2) + (dc as f64).powi(2) + (dh as f64).powi(2) + (rt * dc * dh) as f64).sqrt() as f32
}

/// Cache only cells visited by the painted patch. Entry order breaks ties.
/// Each pair supplies RGB and whether the entry represents a mixed filament.
pub fn quantizer(entries: &[([u8; 3], bool)]) -> impl FnMut(V) -> Option<u8> + use<> {
    let colors: Vec<_> = entries.iter().take(64).map(|&(rgb, mix)| (lab(rgb.map(|v| v as f32 / 255.)), mix)).collect();
    let mut table = vec![None; E * E * E];
    move |rgb| {
        if colors.is_empty() {
            return None;
        }
        let [r, g, b] = rgb.map(|x| ((x * E as f32) as usize).min(E - 1));
        let cell = &mut table[(r * E + g) * E + b];
        Some(*cell.get_or_insert_with(|| {
            let target = lab([r, g, b].map(|i| (i as f32 + 0.5) / E as f32));
            let mut best = (f32::MAX, 0);
            let mut pure = best;
            for (i, &(color, mix)) in colors.iter().enumerate() {
                let d = delta(target, color);
                if d < best.0 {
                    best = (d, i)
                }
                if !mix && d < pure.0 {
                    pure = (d, i)
                }
            }
            if colors[best.1].1 && pure.0 - best.0 < 2. { pure.1 as u8 } else { best.1 as u8 }
        }))
    }
}
