//! GCode.cpp: interpolate_value_across_layers and the calibration part of process_layer.
use crate::exporter::{Exporter, fail};
use orca_calibration::Mode::*;
use orca_config::cxx::format_g;
use orca_config::enums::GCodeFlavor;
use orca_slicer::print::Result;
use std::fmt::Write;

impl Exporter<'_> {
    pub(crate) fn calibration_layer(&mut self, out: &mut String, mut z: f64, object: usize) -> Result<()> {
        let Some((mode, p)) = self.calibration else { return Ok(()) };
        let index = self.layer_index;
        let count = self.layer_count;
        let obj = &self.print.objects[object];
        let mut ratio = (index > 1).then(|| index as f32 / (count as f32 - 1.));
        let mut temperature = None;
        if self.c.belt_printer {
            let first = obj.layers.iter().find(|l| !l.lslices.is_empty());
            if let (Some(lo), Some(hi)) = (first.or(obj.layers.first()), obj.layers.last()) {
                let span = hi.print_z - lo.print_z;
                ratio = (z > lo.print_z + orca_geometry::EPSILON && span > orca_geometry::EPSILON)
                    .then(|| ((z - lo.print_z) / span).min(1.) as f32);
            }
            if let Some(first) = first {
                z -= first.print_z - first.height;
            }
            temperature = obj.model.name.strip_prefix("temp_").and_then(|s| s.parse::<u32>().ok()).filter(|&t| t > 0);
        }
        let interpolate = |[a, b]: [f64; 2], step: f64| {
            let (a, b, step) = (a as f32, b as f32, step as f32);
            let Some(ratio) = ratio else { return a };
            if step > 0. {
                let bands = ((b - a).abs() / step).round() as i32 + 1;
                let band = (bands - 1).min((ratio * bands as f32) as i32);
                a + if b >= a { 1. } else { -1. } * band as f32 * step
            } else {
                a + ratio * (b - a)
            }
        };
        let range = [p.start, p.end];
        let writer = &mut self.writer;
        match mode {
            PressurePattern => {}
            PressureLine => unreachable!("PA lines replace the layer stream"),
            PressureTower => out.push_str(&writer.set_pressure_advance(interpolate(range, p.step) as f64, -1)),
            Temperature => out.push_str(&writer.set_temperature(
                temperature.unwrap_or_else(|| interpolate(range, 5.) as u32),
                false,
                writer.filament().map_or(-1, |i| i as i32),
            )),
            Vfa => self.calibration_speed = Some(interpolate(range, p.step).round() as f64),
            VolumetricSpeed => self.calibration_speed = Some((p.start + z.max(0.) * p.step).round()),
            Retraction => {
                let length = p.start + (z - 0.4).max(0.).floor() * p.step;
                writer.tools.config.retraction_length = vec![length];
                let _ = writeln!(
                    out,
                    "; Calib_Retraction_tower: Z_HEIGHT: {}, length:{}",
                    format_g(z, 6),
                    format_g(length, 6)
                );
            }
            Frequency | Damping => {
                let mut emit = |axis, damp, freq, kind: &str| -> Result<()> {
                    out.push_str(&writer.set_input_shaping(axis, damp, freq, kind).map_err(fail)?);
                    Ok(())
                };
                match (mode, index) {
                    (Frequency, 1) => emit('A', p.start as f32, 0., &p.shaper_type)?,
                    (Damping, 1) => {
                        emit('X', 0., p.frequency_x[0] as f32, &p.shaper_type)?;
                        emit('Y', 0., p.frequency_y[0] as f32, &p.shaper_type)?;
                    }
                    (Damping, _) => emit('A', interpolate(range, 0.), 0., "")?,
                    _ if p.frequency_x == p.frequency_y => emit('A', 0., interpolate(p.frequency_x, 0.), "")?,
                    _ => {
                        emit('X', 0., interpolate(p.frequency_x, 0.), "")?;
                        emit('Y', 0., interpolate(p.frequency_y, 0.), "")?;
                    }
                }
            }
            Cornering => {
                let value = interpolate(range, 0.) as f64;
                if self.c.gcode_flavor == GCodeFlavor::MarlinFirmware
                    && self.c.machine_max_junction_deviation.first().is_some_and(|v| *v > 0.)
                {
                    out.push_str(&writer.set_junction_deviation(value));
                } else {
                    out.push_str(&writer.set_jerk_xy(value));
                }
            }
        }
        Ok(())
    }
}
