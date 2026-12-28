//! BeadingStrategy/*.cpp. The factory always composes the same strategies,
//! with widening and outer-wall inset enabled independently.
use orca_geometry::{Coord, Scale};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beading {
    pub total_thickness: Coord,
    pub widths: Vec<Coord>,
    pub locations: Vec<Coord>,
    pub left_over: Coord,
}

#[derive(Clone, Debug)]
pub struct Strategy {
    pub scale: Scale,
    pub outer: Coord,
    pub inner: Coord,
    pub transition_length: Coord,
    pub angle: f32,
    pub thin_walls: bool,
    pub min_bead: Coord,
    pub min_feature: Coord,
    pub split: f64,
    pub add: f64,
    pub limit: Coord,
    pub offset: Coord,
    pub radius: i32,
    pub min_ratio: f64,
}

impl Strategy {
    fn width(&self) -> Coord {
        if self.limit <= 2 { self.outer } else { self.inner }
    }
    fn threshold(&self, n: Coord) -> f64 {
        if n % 2 == 1 { self.split } else { self.add }
    }
    fn optimal(&self, n: Coord) -> Coord {
        let inner = (n - 2).max(0);
        self.width() * inner + self.outer * (n - inner)
    }
    pub fn optimal_thickness(&self, n: Coord) -> Coord {
        if n <= self.limit { self.optimal(n) } else { self.scale.scaled(1000.) }
    }
    fn distributed_transition(&self, n: Coord) -> Coord {
        ((self.width() * n) as f64 + self.threshold(n) * self.width() as f64) as Coord
    }
    fn transition(&self, n: Coord) -> Coord {
        match n {
            0 if self.thin_walls => self.min_feature,
            0 => (self.min_ratio * self.outer as f64) as Coord,
            1 => ((1. + self.split) * self.outer as f64) as Coord,
            _ => self.distributed_transition(n - 2) + 2 * self.outer,
        }
    }
    pub fn transition_thickness(&self, n: Coord) -> Coord {
        match n.cmp(&self.limit) {
            std::cmp::Ordering::Less => self.transition(n),
            std::cmp::Ordering::Equal => self.optimal(n + 1) - self.scale.scaled(0.01),
            std::cmp::Ordering::Greater => self.scale.scaled(900.),
        }
    }
    pub fn transitioning_length(&self, n: Coord) -> Coord {
        if n == 0 { self.scale.scaled(0.01) } else { self.transition_length }
    }
    pub fn anchor(&self, n: Coord) -> f32 {
        // Only OuterWallInset inherits the base implementation instead of forwarding it.
        let (delta, span) = if self.offset != 0 {
            (self.transition(n) - self.optimal(n), self.optimal(n + 1) - self.optimal(n))
        } else {
            (self.distributed_transition(n) - n * self.width(), self.width())
        };
        1. - delta as f32 / span as f32
    }
    pub fn optimal_count(&self, t: Coord) -> Coord {
        if self.thin_walls && t < self.min_feature {
            return 0;
        }
        let n = if (t as f64) < self.min_ratio * self.outer as f64 {
            Coord::from(self.thin_walls)
        } else if t <= 2 * self.outer {
            1 + Coord::from(t as f64 > (1. + self.split) * self.outer as f64)
        } else {
            let inner = t - 2 * self.outer;
            let n = inner / self.width();
            let min = (self.width() as f64 * self.threshold(n)) as Coord;
            n + 2 + Coord::from(inner - n * self.width() >= min)
        };
        if n <= self.limit {
            return n;
        }
        if n == self.limit + 1 && t < self.transition_thickness(self.limit) {
            self.limit
        } else {
            n.min(self.limit + 1)
        }
    }
    fn distribute(&self, b: &mut Beading, t: Coord, n: Coord) {
        match n {
            1 => {
                b.widths.push(t);
                b.locations.push(t / 2)
            }
            2 => {
                b.widths.extend([t / 2, t / 2]);
                b.locations.extend([t / 4, t - t / 4])
            }
            _ => {
                let radius = (self.radius - 1).max(1) as f32;
                let inv = 1. / radius / radius;
                let middle = (n - 1) as f32 / 2.;
                let weight = |i: Coord| {
                    let dev = i as f32 - middle;
                    (1. - inv * dev * dev).max(0.)
                };
                let sum = (0..n).map(weight).sum::<f32>();
                let extra = t - n * self.width();
                let mut used = 0;
                for i in 0..n {
                    let width =
                        if i == n - 1 { t - used } else { self.width() + (extra as f32 * (weight(i) / sum)) as Coord };
                    let pos = if i == 0 {
                        width / 2
                    } else {
                        b.locations.last().unwrap() + (b.widths.last().unwrap() + width) / 2
                    };
                    b.widths.push(width);
                    b.locations.push(pos);
                    used += width;
                }
            }
        }
    }
    fn redistribute(&self, t: Coord, n: Coord) -> Beading {
        let mut b = Beading { total_thickness: t, left_over: t, ..Default::default() };
        if self.thin_walls && n <= 1 && t < self.transition(1) {
            if t >= self.min_feature {
                b.widths.push(t.max(self.min_bead));
                b.locations.push(t / 2);
                b.left_over = 0
            }
            return b;
        }
        if n == 0 || (t as f64) < self.min_ratio * self.outer as f64 {
            return b;
        }
        if n > 2 && t > 2 * self.outer {
            self.distribute(&mut b, t - 2 * self.outer, n - 2);
            for x in &mut b.locations {
                *x += self.outer
            }
        }
        let width = if n > 2 { (t / 2).min(self.outer) } else { t / n };
        b.widths.insert(0, width);
        b.locations.insert(0, width / 2);
        if n > 1 {
            b.widths.push(width);
            b.locations.push(t - width / 2)
        }
        b.left_over = t - b.widths.iter().sum::<Coord>();
        if self.offset != 0 && b.widths.iter().filter(|&&w| w > 0).count() >= 2 {
            b.locations[0] = (b.locations[0] + self.offset).min(t / 2);
        }
        b
    }
    pub fn compute(&self, t: Coord, n: Coord) -> Beading {
        let beyond = n > self.limit;
        let mut b =
            if beyond { self.redistribute(self.optimal(self.limit), self.limit) } else { self.redistribute(t, n) };
        let count = b.widths.len();
        if beyond {
            b.left_over += t - b.total_thickness;
            b.total_thickness = t;
            if count % 2 == 1 {
                b.locations[count / 2] = t / 2;
                b.widths[count / 2] = t - self.optimal(self.limit)
            }
            for i in 0..count.div_ceil(2) {
                b.locations[count - 1 - i] = t - b.locations[i]
            }
        }
        // Zero-width walls delimit the unfilled center for WallToolPaths.
        let mid = self.limit as usize / 2;
        if mid > 0 && mid <= count && (beyond || (count.is_multiple_of(2) && count == self.limit as usize)) {
            b.locations.insert(mid, b.locations[mid - 1] + b.widths[mid - 1] / 2);
            b.widths.insert(mid, 0);
            if beyond {
                let other = count - mid + 1;
                b.locations.insert(other, b.locations[other] - b.widths[other] / 2);
                b.widths.insert(other, 0);
            }
        }
        b
    }
}
