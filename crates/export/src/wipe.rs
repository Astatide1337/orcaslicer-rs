//! Class Wipe of GCode.cpp.
use crate::exporter::{Exporter, Tag, Wipe};
use orca_config::option::get_at;
use orca_geometry::{EPSILON, MultiPoint, Polyline};
use orca_toolpath::ExtrusionPath;

impl Wipe {
    pub(crate) fn update_path<'p>(&mut self, paths: impl IntoIterator<Item = &'p ExtrusionPath>, reverse: bool) {
        self.path = Polyline::default();
        for path in paths {
            append(&mut self.path, path.polyline.to_polyline());
        }
        if reverse {
            self.path.reverse();
        }
    }
    pub(crate) fn reset(&mut self) {
        self.path = Polyline::default();
    }
}

/// `Polyline::append`: joins at a common point.
fn append(path: &mut Polyline, tail: Polyline) {
    if !tail.is_valid() {
        return;
    }
    let skip = usize::from(path.points.last() == tail.points.first());
    path.points.extend_from_slice(&tail.points[skip..]);
}

/// How much to retract before the wipe and during it, in mm.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lengths {
    pub before: f64,
    pub during: f64,
}

impl Exporter<'_> {
    fn wipe_speed(&self) -> f64 {
        let speed = if self.r.role_based_wipe_speed {
            self.writer.current_speed / 60.
        } else {
            self.r.wipe_speed.abs_value(*get_at(&self.c.travel_speed, self.ni()))
        };
        speed.max(10.)
    }

    fn wipe_path(&self) -> Polyline {
        let mut path = Polyline::new(vec![self.last_pos]);
        path.points.extend_from_slice(&self.wipe.path.points[1..]);
        path
    }

    pub(crate) fn wipe_lengths(&self, toolchange: bool) -> Lengths {
        let i = self.filament();
        let tools = &self.writer.tools;
        let whole = if toolchange { tools.retract_length_toolchange(i) } else { tools.retraction_length(i) };
        if whole <= EPSILON {
            return Lengths::default();
        }
        let mut before = whole * tools.retract_before_wipe(i);
        let after = whole * tools.retract_after_wipe(i);
        let remaining = whole - (before + after);
        if remaining <= EPSILON {
            return Lengths { before, during: 0. };
        }
        let column = tools.config_index(i);
        let distance = self.scale.scale(*get_at(&self.c.wipe_distance, column));
        let length = self.wipe_path().length().min(distance);
        let during = get_at(&self.c.retraction_speed, column) * (length * self.scale.factor()) / self.wipe_speed();
        if during <= EPSILON {
            return Lengths { before, during: 0. };
        }
        if during - remaining > EPSILON {
            return Lengths { before, during: remaining };
        }
        // The path is too short for all of it.
        before += remaining - during;
        Lengths { before, during }
    }

    /// Retracts by `length` on the way.
    pub(crate) fn wipe(&mut self, out: &mut String, length: f64, last: bool) {
        let speed = self.wipe_speed();
        if length < 0. {
            return;
        }
        let mut distance = self.scale.scale(*get_at(&self.c.wipe_distance, self.fi()));
        let mut path = self.wipe_path();
        path.clip_end(path.length() - distance);
        if let Some(&end) = path.points.last() {
            let whole = path.length();
            if whole < distance {
                distance = whole.max(EPSILON);
            }
            out.push_str(&format!(";{}\n", self.tag(Tag::WipeStart)));
            let marker = if self.cooling_markers && !last { ";_WIPE" } else { "" };
            self.writer.set_speed(out, speed * 60., "", marker);
            for line in path.lines() {
                let de = length * (line.length() / distance);
                let p = self.point_to_gcode(line.b);
                self.writer.extrude_to_xy(out, p, Some(-de), "wipe and retract");
            }
            out.push_str(&format!(";{}\n", self.tag(Tag::WipeEnd)));
            self.set_last_pos(end);
        }
        self.wipe.reset();
    }
}
