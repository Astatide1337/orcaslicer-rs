use super::{MoveType, MoveVertex, ProcessorResult, SkipType};
use crate::EPSILON;
fn speed(v: f32, d: f32, a: f32) -> f32 {
    (v * v + 2. * a * d).max(0.).sqrt()
}

#[derive(Default, Clone, Debug)]
pub struct TimeBlock {
    pub kind: MoveType,
    pub skip: SkipType,
    pub move_id: usize,
    pub line_id: u32,
    pub remaining: u32,
    pub layer_id: u32,
    pub distance: f32,
    pub acceleration: f32,
    pub max_entry: f32,
    pub safe: f32,
    pub junction_deviation: f32,
    pub max_mcr_entry_sqr: f32,
    pub mcr_delta: f32,
    pub peak_sqr: f32,
    pub recalculate: bool,
    pub nominal: bool,
    pub prepare: bool,
    pub entry: f32,
    pub cruise: f32,
    pub exit: f32,
    pub accelerate_until: f32,
    pub decelerate_after: f32,
    pub cruise_rate: f32,
}
impl TimeBlock {
    pub fn calculate_trapezoid(&mut self) {
        let a = self.acceleration;
        let distance = |v: f32, w: f32| if a == 0. { 0. } else { ((w * w - v * v) / (2. * a)).max(0.) };
        let mut start = distance(self.entry, self.cruise);
        let mut middle = self.distance - start - distance(self.exit, self.cruise);
        self.cruise_rate = self.cruise;
        if middle < 0. {
            start = ((2. * a * self.distance - self.entry * self.entry + self.exit * self.exit) / (4. * a))
                .clamp(0., self.distance);
            middle = 0.;
            self.cruise_rate = speed(self.entry, start, a);
        }
        self.accelerate_until = start;
        self.decelerate_after = start + middle;
    }
    pub fn time(&self, klipper: bool) -> f64 {
        let a = self.acceleration;
        let v = self.cruise_rate;
        if klipper && v > 0. {
            let v = v as f64;
            let mut time = self.distance as f64 / v;
            if a > 0. {
                let x = v - self.entry as f64;
                let y = v - self.exit as f64;
                time += (x * x + y * y) / (2. * a as f64 * v);
            }
            return time;
        }
        let ramp = |v, d, a| if a == 0. { 0. } else { (speed(v, d, a) - v) / a };
        let cruise = if v == 0. { 0. } else { (self.decelerate_after - self.accelerate_until) / v };
        (ramp(self.entry, self.accelerate_until, a) + cruise + ramp(v, self.distance - self.decelerate_after, -a))
            as f64
    }
}
#[derive(Debug)]
pub struct SpeedMove {
    pub move_id: usize,
    pub feedrate: f32,
    pub interpolated: Option<MoveVertex>,
}
pub struct TimeMachine {
    pub enabled: bool,
    pub klipper: bool,
    pub requested_accel_to_decel: f32,
    pub minimum_cruise_ratio: f32,
    pub junction_flush: f32,
    pub priming: bool,
    pub time: f64,
    pub prepare_time: f32,
    pub first_layer_time: f32,
    pub custom_time: f32,
    pub stops: Vec<(u32, f32)>,
    pub cache: Vec<(u32, u32, f32)>,
    pub blocks: Vec<TimeBlock>,
    pub speed_moves: Vec<SpeedMove>,
    additional: Vec<(MoveType, f32)>,
}
impl Default for TimeMachine {
    fn default() -> Self {
        Self {
            enabled: false,
            klipper: false,
            requested_accel_to_decel: -1.,
            minimum_cruise_ratio: 0.5,
            junction_flush: 1.,
            priming: true,
            time: 0.,
            prepare_time: 0.,
            first_layer_time: 0.,
            custom_time: 0.,
            stops: vec![],
            cache: vec![],
            blocks: vec![],
            speed_moves: vec![],
            additional: vec![],
        }
    }
}
impl TimeMachine {
    fn plan(&mut self) {
        let blocks = &mut self.blocks;
        for i in (1..blocks.len()).rev() {
            let (left, right) = blocks.split_at_mut(i);
            let b = &mut left[i - 1];
            let next = &right[0];
            if b.entry != b.max_entry || next.recalculate {
                let mut v = b.max_entry;
                if !b.nominal {
                    v = v.min(speed(next.entry, b.distance, b.acceleration))
                }
                if b.entry != v {
                    b.entry = v;
                    b.recalculate = true
                }
            }
        }
        for i in 1..blocks.len() {
            let (left, right) = blocks.split_at_mut(i);
            let b = &left[i - 1];
            let next = &mut right[0];
            if !b.nominal && b.entry < next.entry {
                let v = speed(b.entry, b.distance, b.acceleration);
                if v < next.entry {
                    next.entry = v;
                    next.recalculate = true
                }
            }
        }
        for i in 1..blocks.len() {
            let (left, right) = blocks.split_at_mut(i);
            let b = &mut left[i - 1];
            let next = &right[0];
            if b.recalculate || next.recalculate {
                b.exit = next.entry;
                b.calculate_trapezoid();
                b.recalculate = false
            }
        }
        if let Some(b) = blocks.last_mut() {
            b.exit = b.safe;
            b.calculate_trapezoid();
            b.recalculate = false
        }
    }
    fn plan_klipper(&mut self, mut lazy: bool) -> usize {
        self.junction_flush = if self.requested_accel_to_decel >= 0. { 0.25 } else { 0.15 };
        self.priming = false;
        let mut count = self.blocks.len();
        let (mut next, mut next_mcr, mut peak, mut pending) = (0., 0., 0., 0);
        // During the reverse pass the profile stores squared speeds.
        for (i, b) in self.blocks.iter_mut().enumerate().rev() {
            let reach = next + 2. * b.distance * b.acceleration;
            let start = (b.max_entry * b.max_entry).min(reach);
            let reachable_mcr = next_mcr + b.mcr_delta;
            let mcr = b.max_mcr_entry_sqr.min(reachable_mcr);
            pending += 1;
            b.cruise_rate = -1.;
            if mcr < reachable_mcr {
                if mcr + b.mcr_delta > next_mcr || pending > 1 {
                    if lazy && peak > 0. {
                        count = i;
                        lazy = false;
                    }
                    peak = (b.cruise * b.cruise).min(0.5 * (mcr + reachable_mcr));
                }
                b.cruise_rate = (0.5 * (start + reach)).min(b.cruise * b.cruise).min(peak);
                pending = 0;
            }
            b.entry = start;
            b.exit = next;
            b.peak_sqr = peak;
            next = start;
            next_mcr = mcr;
        }
        if lazy {
            return 0;
        }
        let mut prev = 0f32;
        for b in &mut self.blocks[..count] {
            let mut v = b.cruise_rate;
            if v < 0. {
                v = prev.min(b.entry);
                prev = v
            } else {
                prev = b.peak_sqr
            }
            let start = b.entry.min(v);
            let end = b.exit.min(v);
            let inv = if b.acceleration > 0. { 0.5 / b.acceleration } else { 0. };
            b.entry = start.sqrt();
            b.exit = end.sqrt();
            b.cruise_rate = v.sqrt();
            b.accelerate_until = (v - start) * inv;
            b.decelerate_after = b.distance - (v - end) * inv;
        }
        count
    }
    pub fn calculate_time(
        &mut self,
        result: &mut ProcessorResult,
        mode: usize,
        keep: usize,
        additional: f32,
        target: MoveType,
        finish: bool,
    ) {
        if !self.enabled {
            return;
        }
        let drain = finish && !self.additional.is_empty();
        if additional > 0. {
            self.additional.push((target, additional));
        }
        if self.blocks.len() < if self.klipper { 1 } else { 2 } && !drain {
            return;
        }
        self.additional.dedup_by(|next, prev| {
            if prev.0 != next.0 {
                return false;
            }
            prev.1 += next.1;
            true
        });
        let count = if self.klipper {
            self.plan_klipper(keep != 0)
        } else {
            self.plan();
            self.blocks.len() - keep
        };
        let mut used = 0;
        for b in self.blocks.drain(..count) {
            let motion = b.time(self.klipper);
            let mut elapsed = motion;
            if let Some(&(kind, t)) = self.additional.get(used)
                && (kind == MoveType::Noop || kind == b.kind)
            {
                elapsed += t as f64;
                used += 1;
            }
            self.time += elapsed;
            if b.skip != SkipType::None {
                add(&mut result.skippable_time[b.skip as usize], motion);
            }
            result.moves[b.move_id].time[mode] = elapsed as f32;
            add(&mut self.custom_time, elapsed);
            if b.prepare {
                add(&mut self.prepare_time, elapsed);
            }
            if b.layer_id == 1 {
                add(&mut self.first_layer_time, elapsed);
            }
            if mode == 0 {
                if !result.moves[b.move_id].kind.has_speed() {
                    continue;
                }
                record_speed(&b, &mut result.moves, &mut self.speed_moves);
            }
            self.cache.push((b.line_id, b.remaining, self.time as f32));
            let p = self.stops.partition_point(|s| s.0 < b.line_id);
            if let Some(s) = self.stops.get_mut(p)
                && s.0 == b.line_id
            {
                s.1 = self.time as f32;
            }
        }
        self.additional.drain(..used);
        if finish {
            let left = self.additional.drain(..).fold(0., |sum, (_, dt)| sum + dt);
            self.time += left as f64;
            self.custom_time += left;
        }
        if !self.klipper
            && let Some(b) = self.blocks.first_mut()
        {
            b.max_entry = b.entry;
        }
    }
}
// A C++ float compound assignment rounds only after adding the double.
fn add(total: &mut f32, elapsed: f64) {
    *total = (*total as f64 + elapsed) as f32
}
fn record_speed(b: &TimeBlock, moves: &mut [MoveVertex], out: &mut Vec<SpeedMove>) {
    let i = b.move_id;
    let v = moves[i];
    let p = &mut moves[i - 1];
    if !p.kind.has_speed() {
        p.actual_feedrate = b.entry
    }
    let mut insert = |d: f32| {
        let t = d / b.distance;
        let lerp = |a: f32, b: f32| (1. - t) * a + t * b;
        let pos = std::array::from_fn(|j| lerp(p.position[j], v.position[j]));
        let far = |point: [f32; 3]| {
            let [x, y, z]: [f32; 3] = std::array::from_fn(|j| pos[j] - point[j]);
            ((x * x + y * y + z * z).sqrt() as f64) > EPSILON
        };
        if far(p.position) && far(v.position) {
            let mut m = MoveVertex { position: pos, actual_feedrate: b.cruise_rate, ..v };
            if p.kind == v.kind {
                m.delta_e = lerp(p.delta_e, v.delta_e);
                m.width = lerp(p.width, v.width);
                m.height = lerp(p.height, v.height);
                m.temperature = lerp(p.temperature, v.temperature);
            }
            out.push(SpeedMove { move_id: i, feedrate: b.cruise_rate, interpolated: Some(m) });
        }
    };
    if EPSILON < b.accelerate_until as f64 && (b.accelerate_until as f64) < b.distance as f64 - EPSILON {
        insert(b.accelerate_until)
    }
    let decel = (b.distance - b.decelerate_after) as f64 > EPSILON;
    if decel && b.decelerate_after as f64 > b.accelerate_until as f64 + EPSILON {
        insert(b.decelerate_after)
    }
    let cruise = ((b.decelerate_after - b.accelerate_until - b.distance).abs() as f64) < EPSILON;
    out.push(SpeedMove {
        move_id: i,
        feedrate: if cruise || !decel { b.cruise_rate } else { b.exit },
        interpolated: None,
    });
}
