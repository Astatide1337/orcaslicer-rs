//! TextureDisplacement.cpp source image adjustments. Each pass rounds to
//! eight bits, including between the horizontal and vertical filter passes.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Adjustments {
    pub brightness: f32,
    pub contrast: f32,
    pub sharpness: f32,
    pub blur: f32,
    pub hue_deg: f32,
}

fn blur(pixels: &mut [u8], width: usize, height: usize, radius: f32) {
    if radius <= 0. {
        return;
    }
    let r = radius.ceil() as usize;
    let mix = radius / r as f32;
    let raw = (mix < 0.999).then(|| pixels.to_vec());
    let inv = 1. / (2 * r + 1) as f32;
    let pass = |input: &[u8], output: &mut [u8], lines: usize, n: usize, stride: usize, pitch: usize| {
        for i in 0..lines {
            let at = |k: usize| u32::from(input[i * pitch + (k % n) * stride]);
            let mut sum = (0..=2 * r).map(|k| at(k + n - r % n)).sum::<u32>();
            for j in 0..n {
                output[i * pitch + j * stride] = (sum as f32 * inv).round() as u8;
                sum += at(j + r + 1);
                sum -= at(j + n - r % n);
            }
        }
    };
    let mut tmp = vec![0; pixels.len()];
    for _ in 0..2 {
        pass(pixels, &mut tmp, height, width, 1, width);
        pass(&tmp, pixels, width, height, width, 1);
    }
    if let Some(raw) = raw {
        for (p, a) in pixels.iter_mut().zip(raw) {
            let v = f32::from(a);
            *p = (v + (f32::from(*p) - v) * mix).round() as u8;
        }
    }
}

impl Adjustments {
    fn spatial(self, pixels: &mut [u8], width: usize, height: usize) {
        let short = width.min(height) as f32;
        blur(pixels, width, height, self.blur.clamp(0., 1.) * (0.05 * short).min(48.));
        if self.sharpness > 0. {
            let mut reference = pixels.to_vec();
            blur(&mut reference, width, height, (0.002 * short).max(1.));
            let amount = 1.5 * self.sharpness.clamp(0., 1.);
            for (p, base) in pixels.iter_mut().zip(reference) {
                let v = f32::from(*p);
                *p = (v + amount * (v - f32::from(base))).round() as u8;
            }
        }
    }
    /// The optional interleaved RGB grid has the same top-to-bottom order as heights.
    pub fn apply(self, width: usize, height: usize, pixels: &mut [u8], rgb: &mut [u8]) -> Result<(), &'static str> {
        if width.checked_mul(height) != Some(pixels.len())
            || (!rgb.is_empty() && pixels.len().checked_mul(3) != Some(rgb.len()))
        {
            return Err("invalid texture dimensions");
        }
        if pixels.is_empty() || self == Self::default() {
            return Ok(());
        }
        let b = self.brightness.clamp(-1., 1.);
        let c = self.contrast.clamp(-1., 0.999);
        let gain = if c >= 0. { 1. / (1. - c).max(0.001) } else { 1. + c };
        let tone: [u8; 256] = std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            let v = if b >= 0. { v + b * (1. - v) } else { v * (1. + b) };
            (((v - 0.5) * gain + 0.5).clamp(0., 1.) * 255.).round() as u8
        });
        if rgb.is_empty() {
            for p in pixels.iter_mut() {
                *p = tone[*p as usize];
            }
            self.spatial(pixels, width, height);
            return Ok(());
        }
        let (s, c) = (self.hue_deg * std::f32::consts::PI / 180.).sin_cos();
        let matrix = [
            [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
            [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
            [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
        ];
        for p in rgb.chunks_exact_mut(3) {
            let [r, g, b] = std::array::from_fn(|i| f32::from(tone[p[i] as usize]));
            for (channel, [x, y, z]) in p.iter_mut().zip(matrix) {
                *channel = (x * r + y * g + z * b).round() as u8;
            }
        }
        if self.blur > 0. || self.sharpness > 0. {
            for i in 0..3 {
                let mut channel: Vec<_> = rgb.iter().skip(i).step_by(3).copied().collect();
                self.spatial(&mut channel, width, height);
                for (p, v) in rgb.iter_mut().skip(i).step_by(3).zip(channel) {
                    *p = v;
                }
            }
        }
        for (p, c) in pixels.iter_mut().zip(rgb.chunks_exact(3)) {
            *p = (0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2])).round() as u8;
        }
        Ok(())
    }
}
