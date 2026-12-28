//! `GCode::PlaceholderParserIntegration`: custom G-code templates that read and change the state of the printer.
use crate::exporter::{Exporter, fail};
use orca_config::DynamicConfig;
use orca_config::option::Value;
use orca_config::placeholder::{Context, PlaceholderParser};
use orca_gcode::GCodeWriter;
use orca_geometry::{EPSILON, is_approx};
use orca_slicer::print::Result;
use std::collections::BTreeMap;

/// Lists that templates may write have this many values whatever the printer has.
const SLOTS: usize = 64;

pub struct Parser {
    pub parser: PlaceholderParser,
    pub context: Context,
    /// The first error of each template that failed, by its name.
    pub failed: BTreeMap<String, String>,
    output: DynamicConfig,
    /// The filaments of the print, counted from 0.
    filaments: Vec<usize>,
}

/// What templates may change.
#[derive(Clone, PartialEq)]
struct State {
    position: Vec<f64>,
    e_position: Vec<f64>,
    e_retracted: Vec<f64>,
    e_restart_extra: Vec<f64>,
}

impl Parser {
    pub fn new(parser: PlaceholderParser, filaments: Vec<usize>) -> Self {
        let output = DynamicConfig::default();
        Self { parser, context: Context::default(), failed: BTreeMap::new(), output, filaments }
    }

    fn update(&mut self, writer: &GCodeWriter) -> State {
        let tools = &writer.tools;
        let count = self.filaments.last().map_or(0, |f| f + 1);
        let mut volume = vec![0.; count];
        let mut weight = vec![0.; count];
        let mut state = State {
            position: writer.position.to_vec(),
            e_position: vec![0.; SLOTS],
            e_retracted: vec![0.; SLOTS],
            e_restart_extra: vec![0.; SLOTS],
        };
        for &f in &self.filaments {
            volume[f] = tools.extruded_volume(f);
            weight[f] = volume[f] * tools.filament_density(f) * 0.001;
            state.e_position[f] = tools.position(f);
            state.e_retracted[f] = tools.retracted(f);
            state.e_restart_extra[f] = tools.restart_extra(f);
        }
        let sum = |v: &[f64]| self.filaments.iter().fold(0., |sum, &f| sum + v[f]);
        let totals = [sum(&volume), sum(&weight)];
        let config = &mut self.parser.config;
        config.insert("extruded_volume", Value::Floats(volume));
        config.insert("extruded_weight", Value::Floats(weight));
        config.insert("extruded_volume_total", Value::Float(totals[0]));
        config.insert("extruded_weight_total", Value::Float(totals[1]));
        config.insert("zhop", Value::Float(writer.lifted));
        self.output.insert("position", Value::Floats(state.position.clone()));
        if count > 0 {
            self.output.insert("e_retracted", Value::Floats(state.e_retracted.clone()));
            self.output.insert("e_restart_extra", Value::Floats(state.e_restart_extra.clone()));
            if !writer.config().use_relative_e_distances {
                self.output.insert("e_position", Value::Floats(state.e_position.clone()));
            }
        }
        state
    }

    fn output(&self, key: &str, len: usize) -> Result<Vec<f64>> {
        let v = self.output.floats(key).unwrap_or_default();
        if v.len() != len {
            return Err(fail(format!("\"{key}\" output variable must not be resized by the script.")));
        }
        Ok(v.to_vec())
    }
}

/// Which motion limits a template may have changed.
fn motion_changes(gcode: &str) -> [bool; 2] {
    let (mut acceleration, mut jerk) = (false, false);
    for line in gcode.split(['\n', '\r']) {
        let code = line.split(';').next().unwrap_or_default();
        let command = code.split([' ', '\t']).find(|w| !w.is_empty()).unwrap_or_default().to_ascii_uppercase();
        match command.as_str() {
            "M204" | "M201" | "M202" => acceleration = true,
            "M205" | "M207" | "M566" => jerk |= code.contains(['X', 'x', 'Y', 'y']),
            "SET_VELOCITY_LIMIT" => {
                let line = line.to_ascii_uppercase();
                acceleration |= line.contains("ACCEL=");
                jerk |= line.contains("SQUARE_CORNER_VELOCITY=");
            }
            _ => {}
        }
    }
    [acceleration, jerk]
}

impl Exporter<'_> {
    /// The G-code of a template. A template that fails becomes a report in the G-code.
    pub fn custom_gcode(
        &mut self,
        name: &str,
        template: &str,
        filament: usize,
        config: Option<&DynamicConfig>,
    ) -> String {
        self.try_custom_gcode(template, filament, config).unwrap_or_else(|e| {
            self.parser.failed.entry(name.into()).or_insert_with(|| e.to_string());
            format!(
                "\n!!!!! Failed to process the custom G-code template {name}\n{e}\
                 !!!!! End of an error report for the custom G-code template {name}\n\n"
            )
        })
    }
    fn try_custom_gcode(&mut self, template: &str, filament: usize, config: Option<&DynamicConfig>) -> Result<String> {
        let relative = self.c.use_relative_e_distances;
        let p = &mut self.parser;
        let before = p.update(&self.writer);
        let out =
            p.parser.process(template, filament, config, Some(&mut p.output), Some(&mut p.context)).map_err(fail)?;
        let mut after = before.clone();
        after.position = p.output("position", 3)?;
        if !p.filaments.is_empty() {
            if !relative {
                after.e_position = p.output("e_position", SLOTS)?;
            }
            after.e_retracted = p.output("e_retracted", SLOTS)?;
            after.e_restart_extra = p.output("e_restart_extra", SLOTS)?;
        }
        let [acceleration, jerk] = motion_changes(&out);
        if acceleration {
            self.writer.invalidate_acceleration();
        }
        if jerk {
            self.writer.invalidate_jerk();
        }
        if after.position != before.position {
            self.writer.position.copy_from_slice(&after.position);
            self.set_last_pos(self.gcode_to_point([after.position[0], after.position[1]]));
        }
        let same = |a: &[f64], b: &[f64], f: usize| is_approx(a[f], b[f], EPSILON);
        for &f in &self.parser.filaments {
            if !relative && !same(&before.e_position, &after.e_position, f) {
                self.writer.tools.set_position(f, after.e_position[f]);
            }
            if !same(&before.e_retracted, &after.e_retracted, f)
                || !same(&before.e_restart_extra, &after.e_restart_extra, f)
            {
                let (length, extra) = (after.e_retracted[f], after.e_restart_extra[f]);
                self.writer.tools.set_retracted(f, length, extra).map_err(fail)?;
            }
        }
        Ok(out)
    }
}
