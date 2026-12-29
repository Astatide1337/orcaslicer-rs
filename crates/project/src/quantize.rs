//! ObjColorUtils.hpp. Integer BGR/Lab conversion and k-means++ follow OpenCV
//! modules/imgproc/src/color_lab.cpp and modules/core/src/kmeans.cpp (Apache-2.0).
type Point = [f32; 3];
type Color = [u8; 3];

// OpenCV softfloat.cpp f32_cbrt truncates the rational approximation's
// mantissa. A rounded hardware cube root changes the table at XYZ index 324.
fn table_root(x: f32) -> f32 {
    let exp = (x.to_bits() >> 23) as i32 - 127;
    let shift = exp.rem_euclid(3) - 3;
    let frac = f64::from(x) * 2f64.powi(shift - exp);
    let poly = |coeffs: [u64; 5]| coeffs.into_iter().fold(0., |y, c| y * frac + f64::from_bits(c));
    let num =
        poly([0x4046a09e6653ba70, 0x406808f46c6116e0, 0x405dca97439cae14, 0x402add70d2827500, 0x3fc4f15f83f55d2d]);
    let den = poly([0x402d9e20660edb21, 0x4062ff15c0285815, 0x406510d06a8112ce, 0x4040fecbc9e2c375, 1f64.to_bits()]);
    let mantissa = ((num / den).to_bits() >> 29) as u32 & 0x7fffff;
    f32::from_bits((((exp - shift) / 3 + 126) as u32) << 23 | mantissa)
}

fn lab(pixel: [f32; 4]) -> Point {
    let [b, g, r] = [pixel[0], pixel[1], pixel[2]].map(|v| {
        let v = f64::from((v * 255.) as u8) / 255.;
        let linear = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        (linear * 2040.).round_ties_even() as i32
    });
    // D65-normalized XYZ coefficients in 12-bit fixed point.
    let [x, y, z] = [[778, 1541, 1777], [296, 2929, 871], [3575, 448, 73]].map(|[i, j, k]| {
        let t = ((b * i + g * j + r * k + 2048) >> 12) as f32 * (1. / 2040.);
        let f = if t < 216. / 24389. { t.mul_add(841. / 108., 16. / 116.) } else { table_root(t) };
        (32768. * f).round_ties_even() as i32
    });
    [296 * y - (16 * 255 * 32768 + 50) / 100, 500 * (x - y) + (128 << 15), 200 * (y - z) + (128 << 15)]
        .map(|v| ((v + 16384) >> 15).clamp(0, 255) as f32)
}

fn bgr(point: Point) -> Color {
    const BASE: i32 = 16384;
    let [l, a, b] = point.map(|v| v as i32);
    let fy = if l <= 20 {
        16384. * (16. / 116. + (l * 5) as f32 / 1479.)
    } else {
        (l * 100 * BASE) as f32 / 29580. + (16 * BASE) as f32 / 116.
    };
    let y = if l <= 20 {
        (l * BASE * 180) as f32 / (17 * 29 * 29 * 29) as f32
    } else {
        fy * fy * fy / (BASE * BASE) as f32
    };
    let y = y.round_ties_even() as i32;
    let fy = fy.round_ties_even() as i32;
    let xz = |v: i32| if v <= 3390 { v * 108 / 841 - BASE * 16 / 116 * 108 / 841 } else { v * v / BASE * v / BASE };
    let x = xz(fy + ((5 * a * 53687 + 128) >> 13) - 128 * BASE / 500);
    let z = xz(fy - ((b * 41943 + 16) >> 9) + 128 * BASE / 200 - 1);
    [[217, -836, 4715], [-3773, 7684, 185], [12615, -6296, -2223]].map(|[i, j, k]| {
        let v = f64::from(((i * x + j * y + k * z + 8192) >> 14).clamp(0, 4095)) / 4096.;
        let gamma = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
        (255. * gamma).round_ties_even() as u8
    })
}

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

pub(super) struct Rng(u64);
impl Default for Rng {
    fn default() -> Self {
        Self(u32::MAX.into())
    }
}
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = u64::from(self.0 as u32) * 4164903690 + (self.0 >> 32);
        self.0 as u32
    }
    fn initial(&mut self, data: &[Point], k: usize) -> Vec<Point> {
        let first = data[self.next() as usize % data.len()];
        let mut centers = vec![first];
        let mut dist: Vec<_> = data.iter().map(|&x| distance(x, first)).collect();
        let mut total = dist.iter().map(|&x| f64::from(x)).sum::<f64>();
        while centers.len() < k {
            let mut best = f64::INFINITY;
            let mut chosen = 0;
            for _ in 0..3 {
                let bits = (u64::from(self.next()) << 32) | u64::from(self.next());
                let mut p = bits as f64 * 2f64.powi(-64) * total;
                let i = dist
                    .iter()
                    .position(|&x| {
                        p -= f64::from(x);
                        p <= 0.
                    })
                    .unwrap_or(data.len() - 1);
                let score = data.iter().zip(&dist).map(|(&x, &d)| f64::from(distance(x, data[i]).min(d))).sum();
                if score < best {
                    chosen = i;
                    best = score;
                }
            }
            for (d, &x) in dist.iter_mut().zip(data) {
                *d = d.min(distance(x, data[chosen]));
            }
            centers.push(data[chosen]);
            total = best;
        }
        centers
    }
    fn fit(&mut self, data: &[Point], k: usize) -> (f64, Vec<Color>, Vec<usize>) {
        let mut best = (f64::INFINITY, vec![], vec![]);
        for _ in 0..if k == 1 { 1 } else { 3 } {
            let mut centers = self.initial(data, k);
            let mut labels = vec![0; data.len()];
            for step in 1..100 {
                let mut sums = vec![[0f32; 3]; k];
                let mut sizes = vec![0usize; k];
                for (&x, id) in data.iter().zip(&mut labels) {
                    *id = (0..k).min_by(|&a, &b| distance(x, centers[a]).total_cmp(&distance(x, centers[b]))).unwrap();
                    sizes[*id] += 1;
                    for (v, t) in sums[*id].iter_mut().zip(x) {
                        *v += t;
                    }
                }
                for i in 0..k {
                    if sizes[i] != 0 {
                        continue;
                    }
                    let largest = (0..k).min_by_key(|&j| std::cmp::Reverse(sizes[j])).unwrap();
                    let mean = sums[largest].map(|v| v * (1. / sizes[largest] as f32));
                    let far = (0..data.len())
                        .filter(|&j| labels[j] == largest)
                        .max_by(|&a, &b| distance(data[a], mean).total_cmp(&distance(data[b], mean)))
                        .unwrap();
                    labels[far] = i;
                    sizes[i] = 1;
                    sizes[largest] -= 1;
                    sums[i] = data[far];
                    for (v, t) in sums[largest].iter_mut().zip(data[far]) {
                        *v -= t;
                    }
                }
                let mut stable = true;
                for ((c, sum), size) in centers.iter_mut().zip(sums).zip(sizes) {
                    let next = sum.map(|x| x * (1. / size as f32));
                    stable &= distance(next, *c) <= 0.25;
                    *c = next;
                }
                if stable || step == 99 || k == 1 {
                    break;
                }
            }
            let score = data.iter().zip(&labels).map(|(&x, &i)| f64::from(distance(x, centers[i]))).sum();
            if score < best.0 {
                best = (score, centers.into_iter().map(bgr).collect(), labels);
            }
        }
        best
    }
    pub(super) fn cluster(&mut self, input: &[[f32; 4]]) -> (Vec<Color>, Vec<usize>) {
        let data: Vec<_> = input.iter().copied().map(lab).collect();
        let mut unique = vec![];
        for &p in &data {
            if !unique.contains(&p) {
                unique.push(p);
                if unique.len() == 32 {
                    break;
                }
            }
        }
        let mut score = self.fit(&data, 1).0;
        let mut best = 1;
        for k in 2..=unique.len() {
            let (s, colors, _) = self.fit(&data, k);
            if colors.iter().enumerate().any(|(i, c)| colors[..i].contains(c)) {
                break;
            }
            if s < score {
                score = s;
                best = k;
            }
        }
        let (_, colors, labels) = self.fit(&data, best);
        (colors, labels)
    }
}
