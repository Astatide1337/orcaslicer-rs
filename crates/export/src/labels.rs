//! What the G-code calls objects, so that a printer can leave one out.
use crate::exporter::{Exporter, fail};
use crate::plate::Instance;
use orca_config::cxx::ostream_f64;
use orca_config::enums::GCodeFlavor;
use orca_slicer::print::{Print, Result};
use std::fmt::Write;

/// Every run of characters that firmware may trip over becomes one underscore.
pub fn sanitize(name: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in name.chars() {
        let bad = " !@#$%^&*()=+[]{};:\",'".contains(ch);
        if !bad {
            out.push(ch);
        } else if !inside {
            out.push('_');
        }
        inside = bad;
    }
    let out = out.strip_prefix('_').unwrap_or(&out);
    out.strip_suffix('_').unwrap_or(out).into()
}

pub fn instance_name(print: &Print, (o, copy): Instance) -> String {
    sanitize(&format!("{}_id_{o}_copy_{copy}", sanitize(&print.objects[o].model.name)))
}

pub(crate) fn uses_m486(flavor: GCodeFlavor) -> bool {
    matches!(flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware | GCodeFlavor::RepRapFirmware)
}

/// The number of an instance among those of all objects.
fn number(print: &Print, (o, copy): Instance) -> usize {
    print.objects[..o].iter().map(|o| o.instances.len()).sum::<usize>() + copy
}

impl Exporter<'_> {
    /// The lines that open and close an instance.
    pub(crate) fn exclude_labels(&self, instance: Instance) -> [String; 2] {
        if self.c.gcode_flavor == GCodeFlavor::Klipper {
            let name = instance_name(self.print, instance);
            [format!("EXCLUDE_OBJECT_START NAME={name}\n"), format!("EXCLUDE_OBJECT_END NAME={name}\n")]
        } else if uses_m486(self.c.gcode_flavor) {
            [format!("M486 S{}\n", number(self.print, instance)), "M486 S-1\n".into()]
        } else {
            Default::default()
        }
    }

    /// Announces all instances at the start of the file.
    pub(crate) fn object_info(&self) -> Result<String> {
        let flavor = self.c.gcode_flavor;
        let mut out = String::new();
        if self.bbl() || flavor != GCodeFlavor::Klipper && !uses_m486(flavor) {
            return Ok(out);
        }
        let plate = self.print.settings.origin;
        let point = |x: f64, y: f64| format!("{},{}", ostream_f64(x - plate[0]), ostream_f64(y - plate[1]));
        for (o, object) in self.print.objects.iter().enumerate() {
            for (i, instance) in object.instances.iter().enumerate() {
                let name = instance_name(self.print, (o, i));
                let placed = &object.model.instances[instance.instance];
                if flavor == GCodeFlavor::Klipper {
                    let center = object.model.instance_bounding_box(placed, false).center();
                    let mut hull = object
                        .model
                        .convex_hull_2d(placed.transform, self.scale)
                        .map_err(|e| fail(format!("{e:?}")))?;
                    hull.douglas_peucker(self.scale.scale(self.c.exclude_object_tolerance));
                    let closed = hull.points.iter().chain(hull.points.first());
                    let corners: Vec<_> = closed
                        .map(|p| format!("[{}]", point(self.scale.unscaled(p.x), self.scale.unscaled(p.y))))
                        .collect();
                    let center = point(center[0], center[1]);
                    let corners = corners.join(",");
                    let _ = writeln!(out, "EXCLUDE_OBJECT_DEFINE NAME={name} CENTER={center} POLYGON=[{corners}]");
                } else {
                    let number = number(self.print, (o, i));
                    let _ = if flavor == GCodeFlavor::RepRapFirmware {
                        write!(out, "M486 S{number} A\"{name}\"\nM486 S-1\n")
                    } else {
                        write!(out, "M486 S{number}\nM486 A{name}\nM486 S-1\n")
                    };
                }
            }
        }
        Ok(out)
    }
}
