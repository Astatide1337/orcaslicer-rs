//! calib.cpp: shared pressure-advance frame, diagonal fill and glyph strokes.
use orca_config::cxx::format_g;
use orca_gcode::GCodeWriter;
pub struct Drawing<'a> {
    pub w: &'a mut GCodeWriter,
    pub text: String,
    last: [f64; 2],
}

#[derive(Clone, Copy)]
pub struct BoxStyle {
    pub width: f64,
    pub layer: f64,
    pub e: f64,
    pub v: f64,
    pub walls: i32,
    pub filled: bool,
}
impl<'a> Drawing<'a> {
    pub fn new(w: &'a mut GCodeWriter, text: String) -> Self {
        Self { w, text, last: [0.; 2] }
    }
    pub(crate) fn hop(&mut self, pt: [f64; 2], label: &str, z: f64, layer: f64) {
        if z <= 1e-4 || layer < 0. {
            self.travel(pt, label);
            return;
        }
        self.text += &self.w.retract(false, 0., false);
        self.text += &self.w.travel_to_z(z, "Z-hop", false);
        self.text += &self.w.travel_to_xy(pt, label);
        self.text += &self.w.travel_to_z(layer, "undo Z-hop", false);
        self.text += &self.w.unretract(0.);
        self.last = pt;
    }

    pub fn travel(&mut self, pt: [f64; 2], label: &str) {
        self.text += &self.w.retract(false, 0., false);
        self.text += &self.w.travel_to_xy(pt, label);
        self.text += &self.w.unretract(0.);
        self.last = pt;
    }
    pub fn speed(&mut self, v: f64) {
        self.w.set_speed(&mut self.text, v, "", "");
    }
    pub fn extrude(&mut self, pt: [f64; 2], e: f64, label: &str) {
        self.w.extrude_to_xy(&mut self.text, pt, Some(e), label);
        self.last = pt;
    }
    pub fn line(&mut self, [x, y]: [f64; 2], e: f64, v: f64, label: &str) {
        self.speed(v);
        let distance = (x - self.last[0]).hypot(y - self.last[1]);
        self.extrude([x, y], e * distance, label);
    }
    pub fn number(&mut self, [x, y]: [f64; 2], value: f64, width: f64, e: f64, vertical: Option<usize>) {
        self.number_at_speed([x, y], value, width, e, vertical, if vertical.is_some() { 30. } else { 3600. });
    }
    pub(crate) fn number_at_speed(
        &mut self,
        [x, y]: [f64; 2],
        value: f64,
        width: f64,
        e: f64,
        vertical: Option<usize>,
        speed: f64,
    ) {
        let len = vertical.unwrap_or(5);
        self.speed(speed);
        let digits = format_g(value, if value >= 1000. { len } else { len - 1 });
        for (i, ch) in digits.chars().take(len).enumerate() {
            let step = i as f64 * 3.;
            let (x, y) = if vertical.is_some() { (x, y + step) } else { (x + step, y) };
            let pts = if vertical.is_some() {
                [
                    [x, y],
                    [x, y + 2.],
                    [x + 2., y + 2.],
                    [x + 2., y],
                    [x + 4., y],
                    [x + 4., y + 2.],
                    [x, y + 1.],
                    [x + 4., y + 1.],
                    [x + width / 2., y],
                    [x + 2., y + 2. + width / 2.],
                    [x + 3., y + 1.],
                ]
            } else {
                [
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
                ]
            };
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
    pub fn backing(&mut self, [left, bottom]: [f64; 2], [length, height]: [f64; 2], style: BoxStyle) {
        let BoxStyle { width, layer, e, v, walls, filled } = style;
        let spacing = width - layer * (1. - std::f64::consts::FRAC_PI_4);
        let d = spacing / 45f64.to_radians().sin();
        let perimeters = (((length.min(height) * 45f64.to_radians().sin()).floor() / d) as i32).min(walls);
        let (mut x, mut y) = (left, bottom);
        self.travel([x, y], "Move to box start");
        for i in 0..perimeters {
            if i != 0 {
                x += spacing;
                y += spacing;
                self.travel([x, y], "Step inwards to print next perimeter");
            }
            let (w, h) = (length - i as f64 * spacing * 2., height - i as f64 * spacing * 2.);
            y += h;
            self.line([x, y], e, v, "Draw perimeter (up)");
            x += w;
            self.line([x, y], e, v, "Draw perimeter (right)");
            y -= h;
            self.line([x, y], e, v, "Draw perimeter (down)");
            x -= w;
            self.line([x, y], e, v, "Draw perimeter (left)");
        }
        if !filled {
            return;
        }
        let inset = spacing * (perimeters - 1) as f64 + width * (1. - 1. / 3.);
        let (x0, x1, y0, y1) = (left + inset, left + length - inset, bottom + inset, bottom + height - inset);
        let (nx, ny) = (((x1 - x0) / d).floor() as i32, ((y1 - y0) / d).floor() as i32);
        let (mut rx, mut ry) = ((x1 - x0) % d, (y1 - y0) % d);
        (x, y) = (x0, y0);
        self.travel([x, y], "Move to fill start");
        // Crossing the short side can consume its remainder, changing the
        // loop bound in CalibPressureAdvance::draw_box.
        let mut i = 0;
        while i < nx + ny + i32::from(rx + ry >= d) {
            let up = i % 2 == 0;
            let right = if up { i < nx } else { i >= ny };
            if right {
                x += if i == ny && !up { d - ry } else { d };
                if i == ny && !up && ny < nx {
                    ry = 0.;
                }
                y = if up { y0 } else { y1 };
                self.travel([x, y], "Fill: Step right");
            } else {
                y += if i == nx && up { d - rx } else { d };
                if i == nx && up && nx < ny {
                    rx = 0.;
                }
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
            i += 1;
        }
    }
}
