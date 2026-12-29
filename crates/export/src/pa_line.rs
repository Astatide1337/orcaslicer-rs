//! calib.cpp: CalibPressureAdvanceLine. The writer draws this test directly,
//! instead of printing the paths of its placeholder model.
use crate::exporter::{Exporter, Tag, fail};
use orca_calibration::{Mode, Params};
use orca_config::{cxx::format_g, option::get_at};
use orca_gcode::GCodeWriter;
use orca_slicer::print::Result;
use orca_toolpath::Flow;
use std::fmt::Write;

const PITCH: f64 = 3.5;
struct Drawing<'a> {
    w: &'a mut GCodeWriter,
    text: String,
    last: [f64; 2],
}

impl Drawing<'_> {
    fn travel(&mut self, pt: [f64; 2], label: &str) {
        self.text += &self.w.retract(false, 0., false);
        self.text += &self.w.travel_to_xy(pt, label);
        self.text += &self.w.unretract(0.);
        self.last = pt;
    }
    fn speed(&mut self, v: f64) {
        self.w.set_speed(&mut self.text, v, "", "");
    }
    fn extrude(&mut self, pt: [f64; 2], e: f64, label: &str) {
        self.w.extrude_to_xy(&mut self.text, pt, Some(e), label);
        self.last = pt;
    }
    fn line(&mut self, [x, y]: [f64; 2], e: f64, v: f64, label: &str) {
        self.speed(v);
        let distance = (x - self.last[0]).hypot(y - self.last[1]);
        self.extrude([x, y], e * distance, label);
    }
    fn number(&mut self, x: f64, y: f64, value: f64, width: f64, e: f64) {
        self.speed(3600.);
        let digits = format_g(value, if value >= 1000. { 5 } else { 4 });
        for (i, ch) in digits.chars().take(5).enumerate() {
            let x = x + i as f64 * 3.;
            let pts = [
                [x, y],
                [x + 2., y],
                [x + 2., y - 2.],
                [x, y - 2.],
                [x, y - 4.],
                [x + 2., y - 4.],
                [x + 1., y],
                [x + 1., y - 4.],
                [x, y - width / 2.],
                [x + 2. - width / 2., y - 2.],
                [x + 1., y - 3.],
            ];
            // Index into pts, then the number of 2 mm segments to extrude. Zero is a travel.
            let strokes: &[(usize, u8)] = match ch {
                '0' => &[(0, 0), (1, 1), (5, 2), (4, 1), (8, 2)],
                '1' => &[(6, 0), (7, 2)],
                '2' => &[(0, 0), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1)],
                '3' => &[(0, 0), (1, 1), (5, 2), (4, 1), (9, 0), (3, 1)],
                '4' => &[(0, 0), (3, 1), (2, 1), (1, 0), (5, 2)],
                '5' => &[(1, 0), (0, 1), (3, 1), (2, 1), (5, 1), (4, 1)],
                '6' => &[(1, 0), (0, 1), (4, 2), (5, 1), (2, 1), (3, 1)],
                '7' => &[(0, 0), (1, 1), (5, 2)],
                '8' => &[(2, 0), (3, 1), (4, 1), (5, 1), (1, 2), (0, 1), (3, 1)],
                '9' => &[(5, 0), (1, 2), (0, 1), (3, 1), (2, 1)],
                '.' => &[(7, 0), (10, 1)],
                _ => continue,
            };
            self.travel(pts[strokes[0].0], &format!("Glyph: {ch}"));
            for &(j, len) in &strokes[1..] {
                if len == 0 { self.travel(pts[j], "") } else { self.extrude(pts[j], e * 2. * len as f64, "") }
            }
        }
    }
    fn backing(&mut self, [left, bottom]: [f64; 2], height: f64, width: f64, layer: f64, e: f64, v: f64) {
        let spacing = width - layer * (1. - std::f64::consts::FRAC_PI_4);
        let d = spacing / 45f64.to_radians().sin();
        let perimeters = (((24f64.min(height) * 45f64.to_radians().sin()).floor() / d) as i32).min(2);
        let (mut x, mut y) = (left, bottom);
        self.travel([x, y], "Move to box start");
        for i in 0..perimeters {
            if i != 0 {
                x += spacing;
                y += spacing;
                self.travel([x, y], "Step inwards to print next perimeter");
            }
            let (w, h) = (24. - i as f64 * spacing * 2., height - i as f64 * spacing * 2.);
            y += h;
            self.line([x, y], e, v, "Draw perimeter (up)");
            x += w;
            self.line([x, y], e, v, "Draw perimeter (right)");
            y -= h;
            self.line([x, y], e, v, "Draw perimeter (down)");
            x -= w;
            self.line([x, y], e, v, "Draw perimeter (left)");
        }
        let inset = spacing * (perimeters - 1) as f64 + width * (1. - 1. / 3.);
        let (x0, x1, y0, y1) = (left + inset, left + 24. - inset, bottom + inset, bottom + height - inset);
        let (nx, ny) = (((x1 - x0) / d).floor() as i32, ((y1 - y0) / d).floor() as i32);
        let (rx, ry) = ((x1 - x0) % d, (y1 - y0) % d);
        (x, y) = (x0, y0);
        self.travel([x, y], "Move to fill start");
        for i in 0..nx + ny + i32::from(rx + ry >= d) {
            let up = i % 2 == 0;
            let right = if up { i < nx } else { i >= ny };
            if right {
                x += if i == ny && !up { d - ry } else { d };
                y = if up { y0 } else { y1 };
                self.travel([x, y], "Fill: Step right");
            } else {
                y += if i == nx && up { d - rx } else { d };
                x = if up { x1 } else { x0 };
                self.travel([x, y], "Fill: Step up");
            }
            if i < ny && up || i >= nx && !up {
                if up {
                    y += x - x0;
                    x = x0;
                } else {
                    y -= x1 - x;
                    x = x1;
                }
            } else if up {
                x -= y1 - y;
                y = y1;
            } else {
                x += y - y0;
                y = y0;
            }
            self.line([x, y], e, v, if up { "Fill: Print up/left" } else { "Fill: Print down/right" });
        }
    }
}

impl Exporter<'_> {
    pub(crate) fn pa_line(&self) -> bool {
        matches!(self.calibration, Some((Mode::PressureLine, _)))
    }
    pub(crate) fn line_dimensions(&self, mut bed: [[f64; 2]; 2]) -> [f64; 5] {
        if self.c.printable_area.len() > 4 {
            for coord in bed.iter_mut().flatten() {
                *coord *= (1.0f32 / 1.41421f32) as f64;
            }
        }
        let [[x, y], [u, v]] = bed;
        let (w, h) = (u - x, v - y);
        let long = 40. + (w - 120.).min(0.);
        let n = self.c.nozzle_diameter[0];
        [x + (w - 40. - long - 20.) / 2., y, h, long, n * if n < 0.51 { 1.5 } else { 1.05 }]
    }
    pub(crate) fn pressure_lines(&mut self, p: &Params) -> Result<String> {
        let c = self.c;
        let bed = crate::placeholders::bounds(c.printable_area.iter().copied());
        let [x, base, h, long, width] = self.line_dimensions(bed);
        let count = (((p.end - p.start) / p.step).ceil() as usize + 1).min(((h - 10.) / PITCH) as usize);
        let y = base + (h - count as f64 * PITCH) / 2.;
        let layer = c.initial_layer_print_height;
        let nozzle = c.nozzle_diameter[0];
        let area = |w: f64| Flow::new(w as f32, layer as f32, nozzle as f32).and_then(Flow::mm3_per_mm).map_err(fail);
        let volume = area(width)?;
        let e = |v| self.writer.tools.e_per_mm(self.filament(), v * self.r.print_flow_ratio);
        let (thick, thin) = (e(volume), e(area(nozzle)?));
        let speed = get_at(&self.r.outer_wall_speed, self.ni())
            .max(100.)
            .min(*get_at(&c.filament_max_volumetric_speed, self.fi()) / volume)
            .floor();
        let slow = (speed / 10.).max(10.);
        let fast = if speed < slow + 5. { slow + 5. } else { speed };
        let (fast, slow) = (fast.trunc() * 60., slow.trunc() * 60.);
        let (change, height, role) = (self.tag(Tag::LayerChange), self.tag(Tag::Height), self.tag(Tag::Role));
        let accel = *get_at(&self.o.outer_wall_acceleration, self.ni());
        let jerk = *get_at(&self.o.outer_wall_jerk, self.ni());
        let mut d = Drawing { w: &mut self.writer, text: format!(";{change}\n"), last: [0.; 2] };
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
            d.backing([end + width, y - PITCH], (count + 1) as f64 * PITCH, width, layer, thick, fast);
            let z = layer * 2. + c.z_offset;
            let _ = writeln!(d.text, ";{change}\n;{height}{}\n;{role}Top surface", format_g(z, 6));
            d.text += &d.w.travel_to_z(z, "", false);
            for i in (0..count).step_by(2) {
                d.number(
                    end + width + 3. + width,
                    y + i as f64 * PITCH + PITCH / 2.,
                    p.start + i as f64 * p.step,
                    nozzle,
                    thin,
                );
            }
        }
        Ok(d.text)
    }
}
