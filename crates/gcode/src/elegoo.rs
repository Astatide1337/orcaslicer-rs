//! GCode/ElegooGCodeProcessorHelper.cpp
use crate::GCodeLine;
fn extrusion(length: f32, feed: f32) -> f32 {
    if feed > 0. && length > 0. { length / feed * 60. } else { 0. }
}
fn flush(length: f32, feed: f32) -> f32 {
    let tail = length.clamp(0., 10.);
    extrusion((length - tail).max(0.), feed) + extrusion(tail, 400.)
}
pub fn estimate_m6211_time(l: &GCodeLine<'_>, model: &str, length: f32, temp: f32, [x, y]: [f64; 2]) -> f32 {
    let param = |a, default, min, max| l.has_value(a).unwrap_or(default).clamp(min, max);
    let length = length.clamp(10., 1000.);
    if model.eq_ignore_ascii_case("Elegoo Centauri Carbon") || model.eq_ignore_ascii_case("Elegoo Centauri") {
        let cool = param('P', 5000., 0., 20000.) * 0.001;
        let travel = (y.abs() + (x - 256.).abs()) as f32 / 5000. * 60.;
        let mut time = 18.2 + travel;
        let mut remaining = length;
        while remaining > 0. {
            let segment = remaining.min(73.);
            remaining -= segment;
            time += if segment >= 73. {
                extrusion(30., 500.) + extrusion(35., 500.) + extrusion(10., 400.) + extrusion(2., 400.) + cool + 2.8
            } else {
                extrusion(segment, 500.) + extrusion(2., 400.) + cool + 2.8
            };
        }
        time
    } else if model.eq_ignore_ascii_case("Elegoo Centauri Carbon 2") || model.eq_ignore_ascii_case("Elegoo Centauri 2")
    {
        let single = param('K', 75., 10., 300.);
        let old = param('M', 300., 10., 600.);
        let new = param('N', 300., 10., 600.);
        let cool = param('P', 3000., 0., 20000.) * 0.001;
        let times = (((length - 15.).max(0.) / single).ceil() as i32).max(1);
        let mut time = 31. + extrusion(15f32.min(length), old);
        time += (times - 1) as f32 * (flush(single, new) + extrusion(6., 1800.) + cool + 5.);
        time += flush(single, new * 0.8) + extrusion(4., 1800.) + cool + 5.;
        let r = param('R', temp + 20., 185., 350.);
        let s = param('S', 250., 185., 350.);
        if s < r {
            time += (r - s) / 1.36;
        }
        time
    } else {
        0.
    }
}

pub struct FilamentChange {
    pub filament: usize,
    pub seconds: f32,
    pub previous_flush: f32,
    pub new_flush: f32,
}
pub struct ElegooState<'a> {
    pub model: &'a str,
    pub position: [f64; 2],
    pub current: Option<usize>,
    pub map: &'a [usize],
    pub temperatures: &'a mut [f32],
    pub nozzle_volumes: &'a [f32],
    pub remaining: &'a mut [f32],
    pub diameters: &'a [f32],
}
impl ElegooState<'_> {
    pub fn m6211(&mut self, l: &GCodeLine<'_>) -> Option<FilamentChange> {
        let length = l.has_value('L')?;
        let t = l.has_value('T')?;
        if length <= 0. || t < 0. {
            return None;
        }
        let filament = t.round() as usize;
        let tool = *self.map.get(filament)?;
        let temp = l.has_value('S');
        if let (Some(v), Some(slot)) = (temp, self.temperatures.get_mut(tool)) {
            *slot = v;
        }
        let seconds = estimate_m6211_time(l, self.model, length, temp.unwrap_or(0.), self.position);
        let mut result = FilamentChange { filament, seconds, previous_flush: 0., new_flush: 0. };
        if let Some(remaining) = self.remaining.get_mut(tool) {
            let capacity = self.nozzle_volumes.get(tool).copied().unwrap_or_default();
            let radius = 0.5 * self.diameters.get(filament).or_else(|| self.diameters.last())?;
            let volume = std::f32::consts::PI * (radius * radius) * length;
            if volume >= capacity {
                if self.current.is_some_and(|i| i != filament) {
                    result.previous_flush = capacity;
                }
                result.new_flush = volume - capacity;
                *remaining = 0.;
            } else {
                result.new_flush = volume;
                *remaining -= volume;
            }
        }
        self.current = Some(filament);
        Some(result)
    }
}
