//! GCode/PchipInterpolatorHelper.cpp, AdaptivePAInterpolator.cpp and SmallAreaInfillFlowCompensator.cpp.
use crate::GCodeError;
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_config::cxx::stream_f64;
use orca_toolpath::ExtrusionRole;

pub struct PchipInterpolator {
    points: Vec<(f64, f64)>,
    slopes: Vec<f64>,
}
impl PchipInterpolator {
    pub fn new(mut points: Vec<(f64, f64)>) -> Result<Self, GCodeError> {
        if points.len() < 2 {
            return Err(GCodeError("Input vectors must have the same size and contain at least two points.".into()));
        }
        sort_by(&mut points, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut h = Vec::new();
        let mut delta = Vec::new();
        for w in points.windows(2) {
            let dx = w[1].0 - w[0].0;
            h.push(dx);
            delta.push((w[1].1 - w[0].1) / dx);
        }
        let mut slopes = vec![0.; points.len()];
        slopes[0] = delta[0];
        slopes[h.len()] = delta[h.len() - 1];
        for i in 1..h.len() {
            if delta[i - 1] * delta[i] > 0. {
                let w1 = 2. * h[i] + h[i - 1];
                let w2 = h[i] + 2. * h[i - 1];
                slopes[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
            }
        }
        Ok(Self { points, slopes })
    }
    pub fn interpolate(&self, x: f64) -> f64 {
        let p = &self.points;
        let n = p.len() - 1;
        if x <= p[0].0 {
            return p[0].1;
        }
        if x >= p[n].0 {
            return p[n].1;
        }
        let i = p.partition_point(|q| q.0 < x).saturating_sub(1);
        let h = p[i + 1].0 - p[i].0;
        let t = (x - p[i].0) / h;
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2. * t3 - 3. * t2 + 1.;
        let h10 = t3 - 2. * t2 + t;
        let h01 = -2. * t3 + 3. * t2;
        let h11 = t3 - t2;
        h00 * p[i].1 + h10 * h * self.slopes[i] + h01 * p[i + 1].1 + h11 * h * self.slopes[i + 1]
    }
}
fn decimal(s: &str) -> Option<f64> {
    let parsed = stream_f64(s);
    parsed.ok.then_some(parsed.value)
}
#[derive(Default)]
pub struct AdaptivePAInterpolator {
    curves: Vec<(f64, PchipInterpolator)>,
    pub initialized: bool,
}
impl AdaptivePAInterpolator {
    pub fn parse_and_set_data(&mut self, data: &str) -> i32 {
        self.curves.clear();
        self.initialized = false;
        let mut rows = Vec::new();
        for line in data.split_terminator('\n') {
            let mut fields = [0.; 3];
            for (v, s) in fields.iter_mut().zip(line.split_terminator(',')) {
                let Some(value) = decimal(s) else {
                    return -1;
                };
                *v = value;
            }
            let [pa, flow, accel] = fields;
            rows.push((accel, (flow, pa)));
        }
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for group in rows.chunk_by(|a, b| a.0 == b.0) {
            if group.len() > 1 {
                self.curves.push((group[0].0, PchipInterpolator::new(group.iter().map(|r| r.1).collect()).unwrap()));
            }
        }
        self.initialized = true;
        0
    }
    pub fn interpolate(&self, flow: f64, accel: f64) -> f64 {
        let points: Vec<_> =
            self.curves.iter().map(|(a, c)| (*a, c.interpolate(flow))).filter(|p| p.1 != -1.).collect();
        let value = match points.len() {
            0 => return -1.,
            1 => points[0].1,
            _ => PchipInterpolator::new(points).unwrap().interpolate(accel),
        };
        (value * 1000.).round() / 1000.
    }
}
pub struct SmallAreaInfillFlowCompensator(PchipInterpolator);
impl SmallAreaInfillFlowCompensator {
    pub fn new(lines: &[String]) -> Result<Self, GCodeError> {
        let error = |s: &str| GCodeError(format!("Small Area Flow Compensation: {s}"));
        let mut points = Vec::new();
        for line in lines {
            let mut cols = line.split_terminator(',');
            let Some(x) = cols.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let invalid =
                || error(&format!("Error parsing data point in small area infill compensation model: {line}\n"));
            let x = decimal(x).ok_or_else(invalid)?;
            if let Some(y) = cols.next() {
                points.push((x, decimal(y).ok_or_else(invalid)?));
            }
        }
        for (i, &(x, _)) in points.iter().enumerate() {
            let zero = x.abs() <= 0f64.next_up();
            if i == 0 && !zero {
                return Err(error("First extrusion length for small area infill compensation model must be 0"));
            }
            if i > 0 {
                if zero {
                    return Err(error(
                        "Only the first extrusion length for small area infill compensation model can be 0",
                    ));
                }
                if x <= points[i - 1].0 {
                    return Err(error("Extrusion lengths for subsequent points must be increasing"));
                }
            }
        }
        if points.windows(2).any(|w| w[1].1 <= w[0].1) {
            return Err(error("Flow compensation factors must strictly increase with extrusion length"));
        }
        if points.last().is_some_and(|p| !(1f64.next_down()..=1f64.next_up()).contains(&p.1)) {
            return Err(error("Final compensation factor for small area infill flow compensation model must be 1.0"));
        }
        Ok(Self(PchipInterpolator::new(points)?))
    }
    pub fn modify_flow(&self, length: f64, de: f64, role: ExtrusionRole) -> f64 {
        use ExtrusionRole::*;
        if matches!(role, SolidInfill | TopSolidInfill | BottomSurface)
            && length != 0.
            && length <= self.0.points.last().unwrap().0
        {
            de * self.0.interpolate(length)
        } else {
            de
        }
    }
}
