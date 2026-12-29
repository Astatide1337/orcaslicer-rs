//! The curve of the ramming speeds: Chart in RammingChart.cpp and the text of RammingPanel in WipeTowerDialog.cpp.
//!
//! The curve is sampled on whole pixels, so the saved speeds depend on the size of the chart. All positions are
//! relative to a chart that is not scaled.
use orca_config::cxx::ostream_f64;

/// The plot inside of the chart, right and below of the legends.
pub const LEFT: i32 = 50;
pub const WIDTH: i32 = 430;
pub const HEIGHT: i32 = 310;
const RIGHT: i32 = LEFT + WIDTH - 1;
pub const BOTTOM: i32 = HEIGHT - 1;
/// mm³/s at the top
const FASTEST: f64 = 60.;
/// The time between two saved speeds in seconds
const SAMPLING: f64 = 0.25;
/// The size of a point that can be dragged
pub const SIDE: i32 = 10;

pub struct Chart {
    /// Percent of the line width and of the line spacing
    pub multipliers: [f32; 2],
    /// Seconds
    pub time: f64,
    /// Seconds and mm³/s
    pub points: Vec<[f64; 2]>,
    /// The height of the curve on each pixel
    pub line: Vec<i32>,
    /// mm³
    pub volume: f32,
    dragged: Option<(usize, [i32; 2])>,
    /// Dragging moves all points to one speed.
    level: bool,
}
impl Chart {
    pub fn new(text: &str) -> Self {
        let (speeds, points) = text.split_once('|').unwrap_or((text, ""));
        let numbers =
            |text: &str| -> Vec<f32> { text.split_ascii_whitespace().map_while(|v| v.parse().ok()).collect() };
        let (speeds, points) = (numbers(speeds), numbers(points));
        let multipliers = [0, 1].map(|i| speeds.get(i).copied().unwrap_or_default());
        let samples = speeds.len().saturating_sub(2);
        let points = points.chunks_exact(2).map(|p| [p[0].into(), p[1].into()]).collect();
        let mut chart = Self {
            multipliers,
            time: SAMPLING * samples as f64,
            points,
            line: vec![],
            volume: 0.,
            dragged: None,
            level: false,
        };
        chart.update();
        chart
    }
    pub fn text(&self) -> String {
        let mut out = self.multipliers.map(|v| ostream_f64(v.into())).join(" ");
        for speed in self.speeds() {
            out += &format!(" {}", ostream_f64(speed.into()));
        }
        out.push('|');
        for v in self.points.iter().flatten() {
            out += &format!(" {}", ostream_f64((*v as f32).into()));
        }
        out
    }
    /// Seconds, rounded down to a multiple of the sampling
    pub fn set_time(&mut self, time: f32) {
        self.time = (f64::from(time) / SAMPLING).trunc() * SAMPLING;
        self.update();
    }
    pub fn screen(&self, [x, y]: [f64; 2]) -> [i32; 2] {
        let [x, y] = [x * (f64::from(WIDTH) / self.time), y * (f64::from(HEIGHT) / FASTEST)];
        [x as i32 + LEFT, BOTTOM - y as i32]
    }
    fn speed(y: i32) -> f32 {
        (f64::from(BOTTOM - y) * (FASTEST / f64::from(HEIGHT))) as f32
    }
    fn speeds(&self) -> Vec<f32> {
        let n = (self.time / SAMPLING).round() as usize;
        // There is no curve through less than two points.
        if n == 0 || self.line.is_empty() {
            return vec![];
        }
        let step = (self.line.len() - 1) / n;
        (0..n).map(|i| (Self::speed(self.line[i * step]) + Self::speed(self.line[(i + 1) * step])) / 2.).collect()
    }
    /// A cubic spline that is level at both ends.
    fn update(&mut self) {
        self.line.clear();
        self.volume = 0.;
        if self.time <= 0. {
            return;
        }
        let mut p: Vec<[i32; 2]> = vec![];
        for point in &self.points {
            let point = self.screen(*point);
            if p.last().is_some_and(|last| last[0] == point[0]) {
                continue;
            }
            if !p.is_empty() && point[0] > RIGHT {
                break;
            }
            p.push(point);
        }
        if p.len() < 2 {
            return;
        }
        p.sort_by_key(|p| p[0]);
        let n = p.len() - 1;
        let gap = |i: usize| (p[i][0] - p[i - 1][0]) as f32;
        let rise = |i: usize| (p[i][1] - p[i - 1][1]) as f32;
        let (mut diagonal, mut mu) = (vec![2f32; n + 1], vec![0f32; n + 1]);
        let (mut lambda, mut rhs) = (vec![0f32; n + 1], vec![0f32; n + 1]);
        for i in 1..n {
            mu[i] = gap(i) / (gap(i) + gap(i + 1));
            lambda[i] = 1. - mu[i];
            let both = (p[i + 1][0] - p[i - 1][0]) as f32;
            rhs[i] = 6. * (rise(i + 1) / (gap(i + 1) * both) - rise(i) / (gap(i) * both));
        }
        lambda[0] = 1.;
        mu[n] = 1.;
        rhs[0] = (6. / gap(1)) * (rise(1) / gap(1));
        rhs[n] = (6. / gap(n)) * (0. - rise(n) / gap(n));
        for i in 1..=n {
            let multiple = mu[i] / diagonal[i - 1];
            diagonal[i] -= multiple * lambda[i - 1];
            rhs[i] -= multiple * rhs[i - 1];
        }
        rhs[n] /= diagonal[n];
        for i in (0..n).rev() {
            rhs[i] = (rhs[i] - lambda[i] * rhs[i + 1]) / diagonal[i];
        }
        let mut i = 1;
        for x in LEFT..=RIGHT {
            if i < n && p[i][0] < x {
                i += 1;
            }
            let y = if p[0][0] > x {
                p[0][1] as f32
            } else if p[n][0] < x {
                p[n][1] as f32
            } else {
                let (before, after) = (x - p[i - 1][0], p[i][0] - x);
                let h = gap(i);
                let bend = (f64::from(rhs[i - 1]) * f64::from(after).powi(3)
                    + f64::from(rhs[i]) * f64::from(before).powi(3))
                    / f64::from(6. * h);
                let [from, to] = [i - 1, i].map(|i| p[i][1] as f32 - rhs[i] * h * h / 6.);
                (bend + f64::from(from * after as f32 / h) + f64::from(to * before as f32 / h)) as f32
            };
            let y = (y as i32).clamp(-1, BOTTOM - 1);
            self.line.push(y);
            let area = f64::from(BOTTOM - y) * (self.time / f64::from(WIDTH)) * (FASTEST / f64::from(HEIGHT));
            self.volume = (f64::from(self.volume) + area) as f32;
        }
    }
    /// The point below the pointer
    pub fn hit(&self, [x, y]: [i32; 2]) -> Option<usize> {
        if !(LEFT..=RIGHT).contains(&x) || !(0..=BOTTOM).contains(&y) || self.time <= 0. {
            return None;
        }
        self.points.iter().position(|p| {
            let [px, py] = self.screen(*p);
            (0..SIDE).contains(&(x - px + SIDE / 2)) && (0..SIDE).contains(&(y - py + SIDE / 2))
        })
    }
    pub fn press(&mut self, at: [i32; 2], level: bool) {
        self.level = level;
        if let Some(i) = self.hit(at) {
            self.dragged = Some((i, at));
        }
    }
    pub fn release(&mut self) {
        self.dragged = None;
    }
    /// Points only move up and down.
    pub fn drag(&mut self, at: [i32; 2]) {
        let Some((i, last)) = self.dragged else { return };
        let margin = SIDE / 2;
        if !(LEFT + margin..=RIGHT - margin).contains(&at[0]) || !(margin..=BOTTOM - margin).contains(&at[1]) {
            return self.release();
        }
        let speed = self.points[i][1] - f64::from(at[1] - last[1]) / f64::from(HEIGHT) * FASTEST;
        for (j, point) in self.points.iter_mut().enumerate() {
            if self.level || i == j {
                point[1] += speed - point[1];
            }
        }
        self.dragged = Some((i, at));
        self.update();
    }
}

/// Steps of the original from oracle/gui/ramming.py.
#[test]
fn edits_like_the_original() {
    let points = |y: &str| format!("0.05 6.6 0.45 6.8 0.95 7.8 1.45 {y} 1.95 9.7 2.45 10 2.95 7.6");
    let mut c = Chart::new(&format!("120 100 6.6 6.8 7.2 7.6 7.9 8.2 8.7 9.4 9.9 10.0| {}", points("8.3")));
    let speeds = "6.67742 6.87097 7.16129 7.64516 7.93548 8.12903 8.70968 9.48387 9.96774 10.0645";
    assert_eq!(c.text(), format!("120 100 {speeds}| {}", points("8.3")));
    c.press([299, 266], false);
    c.drag([299, 100]);
    c.release();
    let speeds = "6.96774 6.87097 4.83871 6.3871 19.3548 34.7419 33.6774 18.2903 8.22581 8.41936";
    assert_eq!((c.text(), c.volume as i32), (format!("120 100 {speeds}| {}", points("40.429")), 36));
    c.set_time(1.75);
    c.press([62, 276], true);
    c.drag([62, 200]);
    assert_eq!(c.text().split('|').next(), Some(format!("120 100{}", " 21.2903".repeat(7)).as_str()));
    // Nothing to ram
    c.set_time(0.);
    assert_eq!((c.text().split('|').next(), c.volume), (Some("120 100"), 0.));
}
