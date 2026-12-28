//! Candidate selection from GCode/SeamPlacer.cpp.
pub mod contour;
pub mod paint;
mod painted;
pub mod placer;
pub mod precise;
pub mod spline;
pub mod travel;
pub mod visibility;
pub mod wall;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Nearest,
    Aligned,
    AlignedBack,
    Rear,
    Random,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Paint {
    Blocked,
    Neutral,
    Enforced,
}

#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub position: [f32; 3],
    pub angle: f32,
    pub visibility: f32,
    pub overhang: f32,
    pub embedded: f32,
    pub paint: Paint,
    pub central: bool,
}
pub struct Perimeter<'a> {
    pub points: &'a [Candidate],
    pub width: f32,
    pub exact_enforced_ends: bool,
    pub exact_blocked_ends: bool,
}

fn gauss(x: f32, k: f32) -> f32 {
    ((1. / (k * x * x + 1.)).exp() - 1.) / (1f32.exp() - 1.)
}
fn distance(a: [f32; 3], b: [f32; 2]) -> f32 {
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    (x * x + y * y).sqrt()
}
impl Candidate {
    fn penalty(self, mode: Mode, preferred: Option<[f32; 2]>) -> f32 {
        let importance = if mode == Mode::Nearest { 1. } else { 0.6 };
        let angle = gauss(self.angle, 3.) + 1. / (2. + (-self.angle).exp());
        let d = if mode == Mode::Nearest {
            preferred.map_or(0., |p| 1. - gauss(distance(self.position, p), 0.005))
        } else {
            0.
        };
        self.overhang + self.visibility + importance * angle + d
    }
    fn compare(self, b: Self, mode: Mode, width: f32, preferred: Option<[f32; 2]>) -> bool {
        let relaxed = preferred.is_none();
        if matches!(mode, Mode::Aligned | Mode::AlignedBack) && self.central != b.central {
            return self.central;
        }
        if self.paint != b.paint {
            return self.paint > b.paint;
        }
        if relaxed && self.paint == Paint::Enforced {
            return true;
        }
        if (self.overhang > 0. || b.overhang > 0.) && (!relaxed || (self.overhang - b.overhang).abs() > 0.1 * width) {
            return self.overhang < b.overhang;
        }
        if self.embedded < -0.5 && b.embedded > -0.5 {
            return true;
        }
        if b.embedded < -0.5 && self.embedded > -0.5 {
            return false;
        }
        if mode == Mode::Random && relaxed {
            return true;
        }
        if mode == Mode::Rear {
            if relaxed {
                return self.position[1] + 0.3 * 5. > b.position[1];
            }
            if self.position[1] != b.position[1] {
                return self.position[1] > b.position[1];
            }
        }
        let a = self.penalty(mode, preferred);
        let b = b.penalty(mode, preferred);
        // Above nothing at all both are infinite, and their difference is no number.
        a < b || relaxed && (a <= b || a - b < 0.3)
    }
    pub fn not_much_worse(self, b: Self, mode: Mode, width: f32) -> bool {
        self.compare(b, mode, width, None)
    }
}

impl Perimeter<'_> {
    pub fn pick(&self, mode: Mode, preferred: [f32; 2]) -> Option<(usize, [f32; 3])> {
        let points = self.points;
        let first = points.first()?;
        if mode == Mode::Random {
            return Some(self.random(first.position));
        }
        let mut best = 0;
        for (i, a) in points.iter().enumerate().skip(1) {
            if a.compare(points[best], mode, self.width, Some(preferred)) {
                best = i
            }
        }
        Some((best, points[best].position))
    }
    fn random(&self, [x, y, z]: [f32; 3]) -> (usize, [f32; 3]) {
        let seed = x * 12.9898 + y * 78.233 + z * 133.3333;
        let fraction = (seed.sin() * 43_758.547_f32).abs().fract();
        let mut viable = Vec::new();
        let mut example = self.points[0];
        let mut total = 0.;
        for (i, &a) in self.points.iter().enumerate() {
            if !example.not_much_worse(a, Mode::Random, self.width) {
                viable.clear();
                total = 0.;
                example = a;
            } else if !a.not_much_worse(example, Mode::Random, self.width) {
                continue;
            }
            let b = self.points[(i + 1) % self.points.len()];
            let forbidden = self.exact_enforced_ends && a.paint == Paint::Enforced && b.paint != Paint::Enforced
                || self.exact_blocked_ends && a.paint != Paint::Blocked && b.paint == Paint::Blocked;
            let edge = if forbidden { [0.; 3] } else { std::array::from_fn(|j| b.position[j] - a.position[j]) };
            let length = edge.iter().map(|x| x * x).sum::<f32>().sqrt();
            total += length;
            viable.push((i, length, edge));
        }
        let mut left = total * fraction;
        for (k, &(i, length, edge)) in viable.iter().enumerate() {
            if k + 1 == viable.len() || left - length <= 0. {
                let mut p = self.points[i].position;
                if length > 0. {
                    for j in 0..3 {
                        p[j] += edge[j] / length * left.clamp(0., length)
                    }
                }
                return (i, p);
            }
            left -= length;
        }
        unreachable!("the first candidate is viable")
    }
    pub fn corner_influence(&self, index: usize, protect: f32, fade_end: f32) -> f32 {
        fn smooth(x: f32) -> f32 {
            let t = x.clamp(0., 1.);
            t * t * (3. - 2. * t)
        }
        let min = 15. * std::f32::consts::PI / 180.;
        let corner = |i: usize| smooth((self.points[i].angle.abs() - min) / min);
        let mut influence = corner(index);
        let n = self.points.len();
        for step in [n - 1, 1] {
            let mut i = index;
            let mut d = 0.;
            for _ in 1..n {
                let j = (i + step) % n;
                let [x, y, _] = self.points[i].position;
                d += distance(self.points[j].position, [x, y]);
                if d >= fade_end || influence >= 1. {
                    break;
                }
                let weight = if d <= protect { 1. } else { 1. - smooth((d - protect) / (fade_end - protect)) };
                influence = influence.max(corner(j) * weight);
                i = j;
            }
        }
        influence
    }
}
