//! calib.cpp: CalibPressureAdvanceLine. The writer draws this test directly,
//! instead of printing the paths of its placeholder model.
use crate::exporter::{Exporter, Tag, fail};
use orca_calibration::drawing::{BoxStyle, Drawing};
use orca_calibration::{Mode, Params};
use orca_config::{cxx::format_g, option::get_at};
use orca_slicer::print::Result;
use orca_toolpath::Flow;
use std::fmt::Write;

const PITCH: f64 = 3.5;
impl Exporter<'_> {
    pub(crate) fn pa_line(&self) -> bool {
        matches!(self.calibration, Some((Mode::PressureLine, _)))
    }
    pub(crate) fn line_dimensions(&self, mut bed: [[f64; 2]; 2]) -> [f64; 5] {
        if self.c.printable_area.len() > 4 {
            for coord in bed.iter_mut().flatten() {
                // calib.cpp uses exactly five decimal places for the diagonal.
                *coord *= (1.0f32 / (141421.0f32 / 100000.0)) as f64;
            }
        }
        let [[x, y], [u, v]] = bed;
        let (w, h) = (u - x, v - y);
        let long = 40. + (w - 120.).min(0.);
        let n = *get_at(&self.c.nozzle_diameter, self.tool());
        [x + (w - 40. - long - 20.) / 2., y, h, long, n * if n < 0.51 { 1.5 } else { 1.05 }]
    }
    pub(crate) fn pressure_lines(&mut self, p: &Params) -> Result<String> {
        let c = self.c;
        let bed = crate::placeholders::bounds(c.printable_area.iter().copied());
        let [x, base, h, long, width] = self.line_dimensions(bed);
        let count = (((p.end - p.start) / p.step).ceil() as usize + 1).min(((h - 10.) / PITCH) as usize);
        let y = base + (h - count as f64 * PITCH) / 2.;
        let layer = c.initial_layer_print_height;
        let tool = self.tool();
        let nozzle = *get_at(&c.nozzle_diameter, tool);
        let area = |w: f64| Flow::new(w as f32, layer as f32, nozzle as f32).and_then(Flow::mm3_per_mm).map_err(fail);
        let volume = area(width)?;
        let e = |v| self.writer.tools.e_per_mm(self.filament(), v * self.r.print_flow_ratio);
        let (thick, thin) = (e(volume), e(area(nozzle)?));
        let options = &self.print.settings.full_config;
        let column = self.writer.tools.config_index(self.filament());
        let speed = options
            .abs_value_at("outer_wall_speed", tool)
            .map_err(fail)?
            .max(100.)
            .min(options.abs_value_at("filament_max_volumetric_speed", column).map_err(fail)? / volume)
            .floor();
        let slow = (speed / 10.).max(10.);
        let fast = if speed < slow + 5. { slow + 5. } else { speed };
        let (fast, slow) = (fast.trunc() * 60., slow.trunc() * 60.);
        let (change, height, role) = (self.tag(Tag::LayerChange), self.tag(Tag::Height), self.tag(Tag::Role));
        let accel = *get_at(&self.o.outer_wall_acceleration, self.ni());
        let jerk = *get_at(&self.o.outer_wall_jerk, self.ni());
        let mut d = Drawing::new(&mut self.writer, format!(";{change}\n"));
        if accel > 0. {
            d.text += &d.w.set_acceleration((accel + 0.5).floor() as u32, false);
        }
        if jerk > 0. {
            d.text += &d.w.set_jerk_xy(jerk);
        }
        d.text += &d.w.travel_to_z(layer + c.z_offset, "", false);
        let _ = writeln!(d.text, ";{height}{}\n;{role}Custom", format_g(layer + c.z_offset, 6));
        d.text += &d.w.set_pressure_advance(0., -1);
        let top = y + count as f64 * PITCH;
        let end = x + 20. + long + 20.;
        d.travel([x, top], "");
        d.speed(slow);
        let prime = thick * PITCH * count as f64 * 1.2;
        d.extrude([x, y], prime, "");
        for i in 0..count {
            let row = y + i as f64 * PITCH;
            d.text += &d.w.set_pressure_advance(p.start + i as f64 * p.step, -1);
            d.travel([x, row], "");
            for (label, v, to, len) in
                [("Custom", slow, x + 20., 20.), ("Outer wall", fast, x + 20. + long, long), ("Custom", slow, end, 20.)]
            {
                let _ = writeln!(d.text, ";{role}{label}");
                d.speed(v);
                d.extrude([to, row], thick * len, "");
            }
            if i == 0 {
                d.text += &d.w.set_pressure_advance(0., -1);
                d.extrude([end, top], prime, "");
            }
        }
        d.text += &d.w.set_pressure_advance(0., -1);
        if p.print_numbers {
            let _ = writeln!(d.text, ";{role}Bottom surface");
            d.backing(
                [end + width, y - PITCH],
                [24., (count + 1) as f64 * PITCH],
                BoxStyle { width, layer, e: thick, v: fast, walls: 2, filled: true },
            );
            let z = layer * 2. + c.z_offset;
            let _ = writeln!(d.text, ";{change}\n;{height}{}\n;{role}Top surface", format_g(z, 6));
            d.text += &d.w.travel_to_z(z, "", false);
            for i in (0..count).step_by(2) {
                d.number(
                    [end + width + 3. + width, y + i as f64 * PITCH + PITCH / 2.],
                    p.start + i as f64 * p.step,
                    nozzle,
                    thin,
                    None,
                );
            }
        }
        Ok(d.text)
    }
}
