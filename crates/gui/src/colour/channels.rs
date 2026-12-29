//! ColorPickerDialog.cpp and colorpicker-model.js use straight sRGB bytes.
pub type Rgba = [u8; 4];
pub fn parse(s: &str) -> Option<Rgba> {
    let digits = s.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut value = [255; 4];
    for (i, v) in digits.as_bytes().chunks_exact(2).enumerate() {
        value[i] = u8::from_str_radix(std::str::from_utf8(v).ok()?, 16).ok()?;
    }
    Some(value)
}
pub fn hex([r, g, b, a]: Rgba, opaque_rgb: bool) -> String {
    if opaque_rgb && a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
}
pub fn hsl([r, g, b, _]: Rgba) -> [f64; 3] {
    let [r, g, b] = [r, g, b].map(|c| f64::from(c) / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.;
    if d == 0. {
        return [0., 0., l * 100.];
    }
    let h = if max == r {
        (g - b) / d + if g < b { 6. } else { 0. }
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    [h / 6. * 360., d / (1. - (2. * l - 1.).abs()) * 100., l * 100.]
}
pub fn rgb([h, s, l]: [f64; 3], alpha: u8) -> Rgba {
    let h = ((h % 360.) + 360.) % 360. / 60.;
    let l = l / 100.;
    let c = (1. - (2. * l - 1.).abs()) * (s / 100.);
    let x = c * (1. - (h % 2. - 1.).abs());
    let m = l - c / 2.;
    let [r, g, b] = [[c, x, 0.], [x, c, 0.], [0., c, x], [0., x, c], [x, 0., c], [c, 0., x]][h as usize]
        .map(|v| ((v + m) * 255.).round() as u8);
    [r, g, b, alpha]
}
pub fn contrast(color: Rgba) -> Rgba {
    let [h, s, l] = hsl(color);
    let grey = s < 10.;
    let target = if grey { if l < 50. { 100. } else { 0. } } else { 100. - l };
    rgb([h + 75., if grey { 0. } else { s }, l + (target - l) * (75. / 180.)], color[3])
}
