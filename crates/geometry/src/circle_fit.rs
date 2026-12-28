//! Geometry/Circle.cpp. Match libstdc++'s default mt19937 and std::sample.
use crate::EPSILON;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleF {
    pub center: [f64; 2],
    pub radius: f64,
}
fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn squared([x, y]: [f64; 2]) -> f64 {
    x * x + y * y
}

pub fn circle_center(a: [f64; 2], b: [f64; 2], c: [f64; 2], epsilon: f64) -> [f64; 2] {
    let u = sub(b, a);
    let v = sub(c, a);
    let lb = squared(u);
    let lc = squared(v);
    let d = u[0] * v[1] - u[1] * v[0];
    if d.abs() < epsilon {
        let lbc = squared(sub(c, b));
        let (p, q) = if lb > lc && lb > lbc {
            (a, b)
        } else if lc > lb && lc > lbc {
            (a, c)
        } else {
            (b, c)
        };
        return [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
    }
    let x = lc * u[0] - lb * v[0];
    let y = lc * u[1] - lb * v[1];
    [a[0] + (-y) / (2. * d), a[1] + x / (2. * d)]
}

struct Mt19937 {
    words: [u32; 624],
    index: usize,
}
impl Mt19937 {
    fn new() -> Self {
        let mut words = [5489u32; 624];
        for i in 1..624 {
            let x = words[i - 1];
            words[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32);
        }
        Self { words, index: 624 }
    }
    fn draw(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let x = (self.words[i] & 0x80000000) | (self.words[(i + 1) % 624] & 0x7fffffff);
                self.words[i] = self.words[(i + 397) % 624] ^ (x >> 1) ^ if x & 1 != 0 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut x = self.words[self.index];
        self.index += 1;
        x ^= x >> 11;
        x ^= (x << 7) & 0x9d2c5680;
        x ^= (x << 15) & 0xefc60000;
        x ^ (x >> 18)
    }
    fn below(&mut self, n: usize) -> usize {
        let n = n as u32;
        loop {
            let product = self.draw() as u64 * n as u64;
            if product as u32 >= n.wrapping_neg() % n {
                return (product >> 32) as usize;
            }
        }
    }
    fn sample(&mut self, points: &[[f64; 2]]) -> [[f64; 2]; 3] {
        let mut out = [[0.; 2]; 3];
        let mut count = 0;
        let mut left = points.len();
        // libstdc++ draws pairs only if the product fits the generator's range.
        let paired = left <= 65535;
        while count < 3 {
            let (first, second) = if paired && left > 1 {
                let pair = self.below(left * (left - 1));
                (pair / (left - 1), Some(pair % (left - 1)))
            } else {
                (self.below(left), None)
            };
            for i in std::iter::once(first).chain(second) {
                if i < 3 - count {
                    out[count] = points[points.len() - left];
                    count += 1;
                    if count == 3 {
                        break;
                    }
                }
                left -= 1;
            }
        }
        out
    }
}

pub fn circle_ransac(points: &[[f64; 2]], iterations: usize) -> Option<(CircleF, f64)> {
    if points.len() < 3 {
        return None;
    }
    let mut rng = Mt19937::new();
    let mut best = CircleF { center: [0.; 2], radius: -1. };
    let mut min = f64::MAX;
    for _ in 0..iterations {
        let [a, b, c] = rng.sample(points);
        let center = circle_center(a, b, c, EPSILON);
        let distances = points.iter().map(|&p| squared(sub(p, center)).sqrt());
        let radius = distances.clone().sum::<f64>() / points.len() as f64;
        let error = distances.fold(0.0_f64, |err, d| err.max((d - radius).abs()));
        if error < min {
            best = CircleF { center, radius };
            min = error;
        }
    }
    Some((best, min))
}
