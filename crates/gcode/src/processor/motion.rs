use super::{MoveType, TimeBlock, TimeMachine};
use orca_config::{
    enums::GCodeFlavor::{self, *},
    static_config::PrintConfig,
};

#[derive(Clone, Default)]
pub(super) struct State {
    rate: f32,
    safe: f32,
    axis: [f64; 4],
    enter: [f32; 3],
    exit: [f32; 3],
    unit: [f32; 4],
}
pub(super) struct AxisLimits {
    pub speed: [f32; 4],
    pub acc: [f32; 4],
}
pub(super) struct Limits {
    pub flavor: GCodeFlavor,
    pub slot: usize,
    pub axes: Vec<AxisLimits>,
    pub jerk: [f32; 4],
    pub extrusion: f32,
    pub retract: f32,
    pub travel: f32,
    pub max: [f32; 3],
    pub jd: f32,
    pub min: [f32; 2],
    pub factor: f32,
    pub prev: State,
}
fn sq(x: f32) -> f32 {
    x * x
}
fn norm3([x, y, z]: [f32; 3]) -> f32 {
    (x * x + (y * y + z * z)).sqrt()
}
fn dot(a: [f32; 4], b: [f32; 4]) -> f32 {
    (a[0] * b[0] + a[2] * b[2]) + (a[1] * b[1] + a[3] * b[3])
}
fn unit(v: [f32; 4]) -> [f32; 4] {
    let n = dot(v, v).sqrt();
    if n > 0. { v.map(|x| x / n) } else { v }
}

impl Limits {
    pub fn new(c: &PrintConfig, i: usize) -> Self {
        let flavor = c.gcode_flavor;
        let fallback;
        let c = if matches!(flavor, MarlinLegacy | MarlinFirmware | Klipper | RepRapFirmware) {
            c
        } else {
            fallback = PrintConfig::default();
            &fallback
        };
        let at = |v: &[f64]| v.get(i).or(v.first()).copied().unwrap_or(0.) as f32;
        let a = at(&c.machine_max_acceleration_extruding);
        let r = at(&c.machine_max_acceleration_retracting);
        let t = if matches!(flavor, Repetier | MarlinFirmware | RepRapFirmware) {
            at(&c.machine_max_acceleration_travel)
        } else {
            0.
        };
        Self {
            flavor,
            slot: 0,
            axes: (0..c.printer_extruder_variant.len().max(1))
                .map(|slot| {
                    let at = |v: &[f64]| v.get(slot * 2 + i).or(v.first()).copied().unwrap_or(0.) as f32;
                    AxisLimits {
                        speed: [
                            at(&c.machine_max_speed_x),
                            at(&c.machine_max_speed_y),
                            at(&c.machine_max_speed_z),
                            at(&c.machine_max_speed_e),
                        ],
                        acc: [
                            at(&c.machine_max_acceleration_x),
                            at(&c.machine_max_acceleration_y),
                            at(&c.machine_max_acceleration_z),
                            at(&c.machine_max_acceleration_e),
                        ],
                    }
                })
                .collect(),
            jerk: [
                at(&c.machine_max_jerk_x),
                at(&c.machine_max_jerk_y),
                at(&c.machine_max_jerk_z),
                at(&c.machine_max_jerk_e),
            ],
            extrusion: if a > 0. { a } else { 1500. },
            retract: if r > 0. { r } else { 1500. },
            travel: if t > 0. { t } else { 1250. },
            max: [a, r, t],
            jd: if flavor == MarlinFirmware { at(&c.machine_max_junction_deviation) } else { 0. },
            min: if flavor == RepRapFirmware {
                [0.; 2]
            } else {
                [at(&c.machine_min_extruding_rate), at(&c.machine_min_travel_rate)]
            },
            factor: 1.,
            prev: State::default(),
        }
    }
    pub fn preview(&self, kind: MoveType, [x, y, z, e]: [f64; 4]) -> (f32, f32) {
        let a = match kind {
            MoveType::Travel => self.travel,
            MoveType::Retract | MoveType::Unretract => self.retract,
            _ => self.extrusion,
        };
        let j = if self.jd > 0. {
            self.axes[0].acc.map(|limit| {
                let effective = if a > 0. { a } else { self.extrusion };
                let effective = if limit > 0. && effective > 0. { effective.min(limit) } else { effective.max(limit) };
                (self.jd * effective.max(0.) * 2.5).sqrt()
            })
        } else {
            self.jerk
        };
        let v = match (x != 0., y != 0., z != 0., e != 0.) {
            (false, false, false, true) => j[3],
            (false, false, true, _) => j[2],
            (true, false, ..) => j[0],
            (false, true, ..) => j[1],
            _ => j[0].min(j[1]),
        };
        (a, v)
    }
    pub fn enqueue(&mut self, m: &mut TimeMachine, mut b: TimeBlock, d: [f64; 4], rate: f32, arc: Option<ArcChord>) {
        let prev = &self.prev;
        let k = self.flavor == Klipper && b.move_id != 0;
        let e_only = d[..3] == [0.; 3];
        let distance = b.distance;
        let inv = 1. / distance;
        let dir = [d[0] as f32, d[1] as f32, d[2] as f32];
        let norm = norm3(dir);
        let dir = if e_only { dir } else { dir.map(|x| x / norm) };
        let mut c = State {
            enter: dir,
            exit: dir,
            unit: unit(d.map(|x| x as f32)),
            rate: rate.max(self.min[usize::from(d[3] == 0.)]),
            ..Default::default()
        };
        if let Some(arc) = arc {
            if let Some(v) = arc.start {
                c.enter = v;
            }
            if let Some(v) = arc.end {
                c.exit = v;
            }
            c.rate = c.rate.min((self.extrusion * arc.radius).sqrt());
        } else if !k && prev.exit[..2] != [0.; 2] && dir[..2] != [0.; 2] {
            let xy = |v: [f32; 3]| {
                let n = (sq(v[0]) + sq(v[1])).sqrt();
                [v[0] / n, v[1] / n]
            };
            let [x, y] = xy(prev.exit);
            let [u, v] = xy(dir);
            let diff = (sq(u - x) + sq(v - y)).sqrt();
            if diff < 0.5 && diff > 0.00001 {
                let angle = ((x * v - y * u) as f64).atan2((x * u + y * v) as f64) as f32;
                let sin = ((1. - angle.cos()) * 0.5).sqrt();
                let r = ((d[0] * d[0] + d[1] * d[1]).sqrt() * 0.5 / sin as f64) as f32;
                c.rate = c.rate.min((self.extrusion * r).sqrt());
            }
        }
        if k && !e_only && self.axes[self.slot].speed[0] > 0. {
            c.rate = c.rate.min(self.axes[self.slot].speed[0]);
        }
        let limited = |i: usize| !k || i == 2 || (i == 3 && (d[3] < 0. || d[..2] == [0.; 2]));
        let mut factor = 1f32;
        for (i, v) in c.axis.iter_mut().enumerate() {
            *v = c.rate as f64 * d[i] * inv as f64;
            if i == 3 {
                *v *= self.factor as f64;
            }
            if limited(i) && *v != 0. && self.axes[self.slot].speed[i] != 0. {
                factor = factor.min((self.axes[self.slot].speed[i] as f64 / v.abs()) as f32)
            }
        }
        c.rate *= factor;
        b.cruise = c.rate;
        if factor < 1. {
            c.axis = c.axis.map(|v| v * factor as f64)
        }
        let mut a = if k && e_only && self.axes[self.slot].acc[3] > 0. {
            self.axes[self.slot].acc[3]
        } else if !k && b.kind == MoveType::Travel {
            self.travel
        } else if e_only {
            self.retract
        } else {
            self.extrusion
        };
        for (i, x) in d.into_iter().enumerate() {
            let limit = self.axes[self.slot].acc[i];
            if limited(i) && (!k || limit > 0.) && a as f64 * x.abs() * inv as f64 > limit as f64 {
                a = (limit as f64 / (x.abs() * inv as f64)) as f32
            }
        }
        b.acceleration = a;
        let last = m.blocks.last().filter(|_| prev.rate > 0.0001);
        let mut vmax = if k {
            if self.jerk[0] > 0. && self.extrusion > 0. {
                b.junction_deviation = sq(self.jerk[0]) * (2f32.sqrt() - 1.) / self.extrusion;
            }
            let cruise = if m.requested_accel_to_decel >= 0. {
                self.extrusion.min(m.requested_accel_to_decel)
            } else {
                self.extrusion * (1. - m.minimum_cruise_ratio)
            };
            b.mcr_delta = 2. * distance * a.min(cruise);
            last.map_or(0., |old| klipper(old, &b, prev, &c))
        } else if self.flavor == Klipper {
            last.map_or(0., |old| klipper(old, &b, prev, &c))
        } else if self.jd > 0. {
            if last.is_some() { self.junction(&b, &c) } else { 0. }
        } else {
            c.safe = c.rate;
            for (v, j) in c.axis.into_iter().zip(self.jerk) {
                if v.abs() > j as f64 {
                    c.safe = c.safe.min(j)
                }
            }
            if last.is_none() {
                c.safe
            } else if arc.is_some_and(|x| x.start.is_none()) {
                prev.rate.min(c.rate)
            } else {
                self.classic(&c)
            }
        };
        let allowed = (sq(c.safe) + 2. * a * distance).max(0.).sqrt();
        b.entry = vmax.min(allowed);
        if k && let Some(old) = last {
            vmax = vmax.min((sq(old.max_entry) + 2. * old.distance * old.acceleration).sqrt());
            b.max_mcr_entry_sqr = sq(vmax).min(old.max_mcr_entry_sqr + old.mcr_delta);
        }
        b.max_entry = vmax;
        b.nominal = b.cruise <= allowed;
        b.recalculate = true;
        b.exit = c.safe;
        b.safe = c.safe;
        b.calculate_trapezoid();
        self.prev = c;
        m.blocks.push(b);
        if k && m.blocks.len() > 1 {
            m.junction_flush -= distance / self.prev.rate;
        }
    }
    fn classic(&self, c: &State) -> f32 {
        let p = &self.prev;
        let ratio = if p.rate > c.rate { c.rate / p.rate } else { 1. };
        let mut speed = c.rate.min(p.rate);
        let mut jerk: [f32; 3] = std::array::from_fn(|i| (c.rate * c.enter[i] - p.rate * p.exit[i] * ratio).abs());
        let mut factor = 1.;
        for i in 0..3 {
            if jerk[i] > self.jerk[i] {
                factor *= self.jerk[i] / jerk[i];
                jerk = jerk.map(|v| v * factor);
            }
        }
        let x = p.axis[3] as f32 * ratio * factor;
        let y = c.axis[3] as f32 * factor;
        let delta = if (x > 0. && y > 0.) || (x < 0. && y < 0.) { (x - y).abs() } else { x.abs().max(y.abs()) };
        if delta > self.jerk[3] {
            factor *= self.jerk[3] / delta
        }
        speed *= factor;
        if p.safe > speed * 0.99 && c.safe > speed * 0.99 { c.safe } else { speed }
    }
    #[allow(clippy::excessive_precision)]
    fn junction(&self, b: &TimeBlock, c: &State) -> f32 {
        let p = &self.prev;
        let cos = -dot(p.unit, c.unit);
        if cos > 0.999999 {
            return 0.;
        }
        let cos = cos.max(-0.999999);
        let sin = (0.5 * (1. - cos)).sqrt();
        let direction = unit(std::array::from_fn(|i| c.unit[i] - p.unit[i]));
        let mut a = b.acceleration;
        for (x, max) in direction.into_iter().zip(self.axes[self.slot].acc) {
            if x != 0. && max > 0. {
                a = a.min((max / x).abs())
            }
        }
        let mut limit = a * self.jd * sin / (1. - sin);
        if b.distance < 1. && cos < -std::f32::consts::FRAC_1_SQRT_2 {
            let t = -cos;
            // Marlin's short-segment polynomial, with the original float literals.
            let asin = 0.032843707
                + t * (-1.451838349
                    + t * (29.66153956
                        + t * (-131.1123477 + t * (262.8130562 + t * (-242.7199627 + t * 84.31466202)))));
            limit = limit.min(b.distance * a / (std::f32::consts::FRAC_PI_2 - asin));
        }
        limit.min(sq(c.rate)).min(sq(p.rate)).sqrt()
    }
}
#[derive(Clone, Copy)]
pub(super) struct ArcChord {
    pub start: Option<[f32; 3]>,
    pub end: Option<[f32; 3]>,
    pub radius: f32,
}
fn klipper(old: &TimeBlock, b: &TimeBlock, p: &State, c: &State) -> f32 {
    if c.enter == [0.; 3] || p.exit == [0.; 3] {
        return 0.;
    }
    let mut limit = (c.rate.min(p.rate) as f64).powi(2);
    let change = (c.axis[3] / c.rate as f64 - p.axis[3] / p.rate as f64).abs();
    if change > 0. {
        limit = limit.min((1. / change).powi(2));
    }
    let dir = |[x, y, z, _]: [f64; 4]| {
        let n = (x * x + (y * y + z * z)).sqrt();
        [x / n, y / n, z / n]
    };
    let [x, y, z] = dir(p.axis);
    let [u, v, w] = dir(c.axis);
    let cos = (-(x * u + y * v + z * w)).clamp(-1., 1.);
    let s = (0.5 * (1. - cos)).sqrt();
    let t = (0.5 * (1. + cos)).sqrt();
    if s < 1. && t > 0. {
        let r = s / (1. - s);
        let tan = 0.5 * s / t;
        for m in [b, old] {
            limit = limit
                .min(r * m.junction_deviation as f64 * m.acceleration as f64)
                .min(tan * m.distance as f64 * m.acceleration as f64);
        }
    }
    limit.sqrt() as f32
}
