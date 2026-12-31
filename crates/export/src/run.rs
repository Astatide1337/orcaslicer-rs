//! `GCode::_do_export`: from the finished plate to the text of the G-code.
use crate::blocks::{Usage, plain};
use crate::exporter::{Columns, Exporter, LayerNozzles, Tag, fail, on};
use crate::layer::{LayerResult, LayerToPrint};
use crate::placeholders::{Start, parser_of};
use crate::plate::{Instance, Plate, has_extrusions};
use crate::summary::FilamentUse;
use crate::tool::ChangeOptions;
use crate::tools::{self, ToolOrdering, by_object};
use crate::tower::TowerState;
use orca_config::DynamicConfig;
use orca_config::enums::{
    GCodeFlavor, PowerLossRecoveryMode, PrintSequence, PrinterStructure, TimelapseType, WipeTowerType,
};
use orca_config::option::{Value, get_at};
use orca_gcode::processor::scan::last_filament;
use orca_gcode::processor::{ExportValues, GCodeProcessor, NozzleGroup, ProcessorResult};
use orca_gcode::{AdaptivePAProcessor, CoolingBuffer, FanMover, GCodeWriter, LiftType, PressureEqualizer, SpiralVase};
use orca_geometry::{EPSILON, Point};
use orca_slicer::print::{Error, Print, PrintObject, Result};
use orca_toolpath::ExtrusionRole;
use std::collections::VecDeque;
use std::sync::mpsc::sync_channel;

/// Layers that may wait between two stages.
const QUEUE: usize = 8;

/// A finished G-code file.
pub struct Export {
    pub gcode: String,
    pub result: ProcessorResult,
    pub usage: Usage,
    /// About layers without anything to print.
    pub warnings: Vec<String>,
    /// Non-critical warning prepared by SeamPlacer during export.
    pub precise_seam_warning: Option<String>,
    /// About everything else.
    pub notices: Vec<String>,
    pub filaments: FilamentUse,
    /// The extruder of each filament on the last layer, counted from 1.
    pub filament_map: Vec<i32>,
    /// As the statistics of the print count them.
    pub total_toolchanges: i32,
    pub initial_tool: usize,
    pub initial_no_support_tool: usize,
    pub first_layer_incompatible: Vec<usize>,
}

/// The file, and the processor that reads along to find out how long it takes.
struct Output {
    text: String,
    processor: GCodeProcessor,
}
impl Output {
    fn write(&mut self, text: &str) {
        self.text.push_str(text);
        self.processor.process_buffer(text);
    }
    fn line(&mut self, text: &str) {
        match text {
            "" => {}
            _ if text.ends_with('\n') => self.write(text),
            _ => self.write(&format!("{text}\n")),
        }
    }
}

/// Everything that changes the text of layers after they are planned.
struct Filters<'a> {
    writer: &'a GCodeWriter,
    spiral: Option<SpiralVase<'a>>,
    pressure: Option<PressureEqualizer>,
    /// The layers whose text the pressure equalizer still holds.
    held: VecDeque<LayerResult>,
    cooling: CoolingBuffer<'a>,
    fan: Option<FanMover<'a>>,
    advance: AdaptivePAProcessor,
    columns: Columns,
}
impl<'a> Filters<'a> {
    fn new(writer: &'a GCodeWriter, filaments: &[usize], columns: Columns) -> Self {
        let c = writer.config();
        let moves_fan = c.fan_speedup_time != 0. || c.fan_kickstart > 0.;
        let fan = moves_fan.then(|| {
            let (time, kick) = (c.fan_speedup_time, c.fan_kickstart as f32);
            FanMover::new(writer, (time as f32).abs(), c.use_relative_e_distances, c.fan_speedup_overhangs, kick)
        });
        Self {
            writer,
            spiral: c.spiral_mode.then(|| SpiralVase::new(c)),
            pressure: (c.max_volumetric_extrusion_rate_slope > 0.).then(|| PressureEqualizer::new(c)),
            held: VecDeque::new(),
            cooling: CoolingBuffer::new(writer, filaments.to_vec()),
            fan,
            advance: AdaptivePAProcessor::default(),
            columns,
        }
    }
    /// `None` ends a sequence of layers.
    fn process(&mut self, layer: Option<LayerResult>, layers: usize) -> Result<String> {
        let mut layer = layer;
        if let (Some(spiral), Some(layer)) = (&mut self.spiral, &mut layer) {
            spiral.enable(layer.spiral_vase);
            layer.gcode = spiral.process_layer(&layer.gcode, layer.id.wrapping_add(1) == layers);
        }
        if let Some(pressure) = &mut self.pressure {
            let gcode = pressure.process_layer(layer.as_ref().map(|l| &l.gcode[..])).map_err(fail)?;
            self.held.extend(layer.take());
            layer = gcode.and_then(|gcode| Some(LayerResult { gcode, ..self.held.pop_front()? }));
        }
        let mut gcode = String::new();
        if let Some(layer) = layer {
            let count = self.writer.config().filament_diameter.len();
            let columns: Vec<_> = (0..count).map(|f| self.columns.of(f, layer.id)).collect();
            gcode = self.cooling.process_layer(&layer.gcode, layer.id, layer.flush, &columns);
            if let Some(value) = layer.pressure_advance {
                self.advance.previous_pa = value;
            }
        }
        if let Some(fan) = &mut self.fan {
            gcode = fan.process_gcode(&gcode, true);
        }
        Ok(if self.spiral.is_some() { gcode } else { self.advance.process_layer(self.writer, gcode) })
    }
}

/// The number that a text begins with, and the rest. The rest is the whole text when there is no number.
fn number(text: &str) -> (i64, &str) {
    let digits = text.trim_start_matches([' ', '\t']);
    let sign = usize::from(digits.starts_with(['+', '-']));
    let end = digits[sign..].find(|c: char| !c.is_ascii_digit()).map_or(digits.len(), |i| sign + i);
    if end == sign { (0, text) } else { (digits[..end].parse().unwrap_or(i64::MAX), &digits[end..]) }
}

/// `DoExport::custom_gcode_sets_temperature`
fn sets_temperature(gcode: &str, [set, wait]: [i64; 2], g10: bool) -> (bool, Option<i32>) {
    let mut found = false;
    let mut temperature = None;
    for line in gcode.split(['\r', '\n']) {
        let line = line.trim_start_matches([' ', '\t']);
        let is_g = line.starts_with('G') && g10;
        if !line.starts_with('M') && !is_g {
            continue;
        }
        let (code, mut rest) = number(&line[1..]);
        let parsed = rest.len() < line.len() - 1;
        if !(if parsed && is_g { code == 10 } else { code == set || code == wait }) {
            continue;
        }
        found |= !is_g;
        while !rest.is_empty() && !rest.starts_with(';') {
            rest = rest.trim_start_matches([' ', '\t']);
            if let Some(value) = rest.strip_prefix('S') {
                rest = value.trim_start_matches([' ', '\t']);
                let (value, after) = number(rest);
                if after.len() < rest.len() {
                    rest = after;
                    temperature = Some(value as i32);
                    found = true;
                }
            } else {
                rest = &rest[rest.find([' ', '\t', ';']).unwrap_or(rest.len())..];
            }
        }
    }
    (found, temperature)
}

/// The number of different heights, where those that almost meet count once.
fn count_heights<'a>(belt: bool, objects: impl IntoIterator<Item = &'a PrintObject>) -> usize {
    let mut zs = vec![];
    for o in objects {
        zs.extend(
            o.layers
                .iter()
                .filter(|l| !belt || !l.belt_brim.is_empty() || l.regions.iter().any(has_extrusions))
                .map(|l| l.print_z),
        );
        zs.extend(o.belt_prologue.iter().map(|l| l.print_z));
        zs.extend(o.support_layers.iter().filter(|l| !belt || !l.fills.entities.is_empty()).map(|l| l.print_z));
    }
    zs.sort_by(f64::total_cmp);
    zs.dedup();
    zs.len() - zs.windows(2).filter(|w| (w[0] - w[1]).abs() < EPSILON).count()
}

/// Pairs the layers of an object with those of its support.
fn layers_of<'a>(print: &'a Print, object: usize, warnings: &mut Vec<String>) -> Result<Vec<LayerToPrint<'a>>> {
    let o = &print.objects[object];
    let c = &o.config;
    let rounded = |gap: f64| (gap / c.layer_height).ceil() * c.layer_height;
    let mut out: Vec<LayerToPrint> = vec![];
    let mut gaps = vec![];
    let mut last: Option<(f64, bool)> = None;
    let mut bands = o.belt_prologue.iter().peekable();
    let mut layers = o.layers.iter().peekable();
    let mut supports = o.support_layers.iter().peekable();
    while layers.peek().is_some() || supports.peek().is_some() || bands.peek().is_some() {
        let z = bands
            .peek()
            .map_or(f64::MAX, |l| l.print_z)
            .min(layers.peek().map_or(f64::MAX, |l| l.print_z).min(supports.peek().map_or(f64::MAX, |s| s.print_z)));
        let at = LayerToPrint {
            object,
            band: bands.next_if(|l| l.print_z <= z + EPSILON),
            layer: layers.next_if(|l| l.print_z <= z + EPSILON),
            support: supports.next_if(|s| s.print_z <= z + EPSILON),
        };
        let object_prints = at.layer.is_some_and(|l| l.regions.iter().any(has_extrusions));
        let prints = at.band.is_some() || object_prints || at.support.is_some_and(|s| !s.fills.entities.is_empty());
        if print.settings.config.belt_printer && !prints {
            if at.layer.is_some_and(|l| !l.belt_brim.is_empty()) {
                out.push(at);
            }
            continue;
        }
        if out.is_empty() && !prints {
            return Err(fail(
                "One object has an empty first layer and can't be printed. Please Cut the bottom or enable supports.",
            ));
        }
        if prints {
            let top = c.support_top_z_distance;
            let bottom = if c.support_bottom_z_distance == 0. { top } else { c.support_bottom_z_distance };
            let mut gap = rounded(if at.support.is_some() { bottom } else { top });
            if last.is_some_and(|l| l.1) {
                gap = gap.max(c.raft_contact_distance);
            }
            let height = at.layer.map_or_else(
                || at.support.map_or_else(|| at.band.map_or(0., |b| b.height), |s| s.height),
                |l| l.height,
            );
            let below = last.map_or(0., |l| l.0);
            if (object_prints || at.support.is_some())
                && (!print.settings.config.belt_printer || last.is_some())
                && at.print_z() > below + height + gap.max(0.) + 2. * EPSILON
            {
                gaps.push((below, at.print_z()));
            }
            last = Some((at.print_z(), at.support.is_some()));
        }
        out.push(at);
    }
    if !gaps.is_empty() {
        let mut text = String::new();
        for (from, to) in gaps.into_iter().take(5) {
            text += &format!(
                "The object has empty layers between {} and {} and can\u{2019}t be printed.\n",
                plain(from),
                plain(to)
            );
        }
        text += &format!(
            "Object: {}\nParts of the object at these heights may be too thin or the object may have a faulty mesh.",
            o.model.name
        );
        warnings.push(text);
    }
    Ok(out)
}

/// The layers at one height.
type Layers<'a> = (f64, Vec<LayerToPrint<'a>>);

pub(crate) fn layers_of_all<'a>(print: &'a Print, warnings: &mut Vec<String>) -> Result<Vec<Layers<'a>>> {
    let mut all = vec![];
    let mut errors = vec![];
    for (object, o) in print.objects.iter().enumerate() {
        match layers_of(print, object, warnings) {
            Ok(layers) => all.extend(layers.into_iter().map(|l| (l.print_z(), l))),
            Err(e) if o.model.name.is_empty() => errors.push(e.to_string()),
            Err(e) => errors.push(format!("{}: {e}", o.model.name)),
        }
    }
    if !errors.is_empty() {
        return Err(Error::Objects(errors.join("\n")));
    }
    orca_clipper2::cxx_sort::sort_by(&mut all, |a, b| a.0.total_cmp(&b.0));
    let mut out = vec![];
    let mut i = 0;
    while i < all.len() {
        let end = i + all[i..].iter().take_while(|l| l.0 <= all[i].0 + EPSILON).count();
        let mut same: Vec<_> = all[i..end].iter().map(|l| l.1).collect();
        same.sort_by_key(|l| l.object);
        out.push((0.5 * (all[i].0 + all[end - 1].0), same));
        i = end;
    }
    Ok(out)
}

impl<'a> Exporter<'a> {
    fn check_templates(&self) -> Result<()> {
        if self.parser.failed.is_empty() {
            return Ok(());
        }
        let mut text = String::from("Failed to generate G-code for invalid custom G-code.\n\n");
        self.parser.failed.iter().for_each(|(name, error)| text += &format!("{name} {error}\n"));
        Err(fail(text + "Please check the custom G-code or use the default custom G-code."))
    }

    /// Plans layers here while other threads filter and write them.
    fn stream(
        &mut self,
        output: &mut Output,
        filters: &mut Filters,
        layers: &[Layers<'a>],
        tools: &ToolOrdering,
        single: Option<usize>,
    ) -> Result<()> {
        let count = layers.len();
        if let Some(spiral) = &mut filters.spiral {
            let nozzle = *get_at(&self.c.nozzle_diameter, self.tool());
            spiral.max_xy_smoothing = self.c.spiral_mode_max_xy_smoothing.abs_value(f64::from(nozzle as f32)) as f32;
        }
        let ends = filters.pressure.is_some();
        std::thread::scope(|scope| {
            let (planned, to_filter) = sync_channel::<Option<LayerResult>>(QUEUE);
            let (filtered, to_write) = sync_channel::<String>(QUEUE);
            let filter = scope.spawn(move || -> Result<()> {
                for layer in to_filter {
                    // Writing cannot fail, so there is always somebody who takes it.
                    let _ = filtered.send(filters.process(layer, count)?);
                }
                Ok(())
            });
            scope.spawn(move || to_write.iter().for_each(|text| output.write(&text)));
            let mut plan = || -> Result<()> {
                for (i, (z, own)) in layers.iter().enumerate() {
                    self.check_templates()?;
                    if let Some(on_layer) = self.on_layer {
                        on_layer(i + 1);
                    }
                    let alone = own.len() == 1 && (single.is_some() || self.print.objects.len() == 1);
                    let tools = tools::at(tools, *z)?;
                    if let Some(tower) = self.tower_state.as_mut().filter(|_| tools.has_wipe_tower) {
                        tower.enter(tools.joins_wipe_tower_layer_below());
                    }
                    let layer = self.process_layer(own, tools, i + 1 == count, alone, single)?;
                    if planned.send(Some(layer)).is_err() {
                        return Ok(());
                    }
                }
                if ends {
                    let _ = planned.send(None);
                }
                Ok(())
            };
            let done = plan();
            drop(planned);
            let filtered = filter.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            done.and(filtered)
        })
    }

    /// Heats up unless the template does it.
    fn first_bed(&mut self, output: &mut Output, template: &str, filament: usize, wait: bool) {
        let bed = self.first_bed_temperature(filament);
        let gcode = self.writer.set_bed_temperature(bed, wait);
        if !sets_temperature(template, [140, 190], false).0 {
            output.write(&gcode);
        }
    }
    fn first_nozzles(&mut self, output: &mut Output, template: &str, filament: usize, wait: bool) {
        let c = self.c;
        if sets_temperature(template, [104, 109], c.gcode_flavor == GCodeFlavor::RepRapFirmware).0 {
            return;
        }
        let all = tools::filaments(&self.print.filaments(false));
        for f in if c.single_extruder_multi_material { vec![filament] } else { all } {
            let mut temperature = *get_at(&c.nozzle_temperature_initial_layer, self.filament_index(f));
            if self.ooze_prevention && f != filament {
                temperature = match *get_at(&c.idle_temperature, f) {
                    0 => temperature + c.standby_temperature_delta,
                    idle => idle,
                };
            }
            if temperature > 0 {
                output.write(&self.writer.set_temperature(temperature as u32, wait, f as i32));
            }
        }
    }

    fn start(&self, orders: &[ToolOrdering]) -> Result<Start> {
        let c = self.c;
        let first = orders.iter().find_map(|t| t.first);
        let mut filament = first.ok_or_else(|| fail("No object can be printed. It may be too small."))? as usize;
        if !by_object(c)
            && !self.primes()
            && self.plate.tower.as_ref().is_some_and(|t| t.kind == WipeTowerType::Type2)
            && let Some(last) = orders[0].all.last()
        {
            // The tower was planned for a nozzle that holds the last filament.
            filament = *last as usize;
        }
        let mut nozzles = vec![-1; c.nozzle_diameter.len()];
        let mut non_supports = nozzles.clone();
        let mut non_support = None;
        for order in orders.iter().filter(|t| t.first.is_some()) {
            let found = order.initial_filaments(&self.print.settings.config);
            for (all, own) in [(&mut nozzles, &found.initial), (&mut non_supports, &found.non_support)] {
                all.iter_mut().zip(own).filter(|(f, _)| **f == -1).for_each(|(f, own)| *f = *own);
            }
            non_support = non_support.or(Some(found.first as usize).filter(|_| found.first != u32::MAX));
            if found.complete {
                break;
            }
        }
        // A physical nozzle may have another number.
        let physical = |filaments: Vec<i32>| {
            let mut out = vec![0; filaments.len()];
            for (i, f) in filaments.iter().enumerate() {
                if let Some(slot) = out.get_mut(*get_at(&c.physical_extruder_map, i) as usize) {
                    *slot = *f;
                }
            }
            out
        };
        Ok(Start {
            filament,
            non_support: non_support.unwrap_or(filament),
            first: physical(nozzles),
            first_non_support: physical(non_supports),
            used: orders.last().map(|t| tools::filaments(&t.all)).unwrap_or_default(),
            max_additional_fan: orders.iter().map(|t| t.max_additional_fan(c)).fold(0., f32::max),
            bed_temperature: self.first_bed_temperature(filament),
            nozzle_temperature: *get_at(&c.nozzle_temperature_initial_layer, self.filament_index(filament)),
            chamber: self.chamber_temperature(),
        })
    }

    fn exhaust_fan(&self, when: &[u8], speeds: &[i32]) -> Option<i32> {
        let c = self.c;
        let used = self.plate.filaments.iter().map(|f| self.filament_index(*f));
        let active = used.filter(|&i| on(&c.activate_air_filtration, i) && on(when, i));
        active.map(|i| *get_at(speeds, i)).max().map(|s| s.max(0)).filter(|_| c.support_air_filtration)
    }

    /// Everything before the first layer.
    fn begin(&mut self, output: &mut Output, start: &Start, thumbnails: bool) -> Result<()> {
        let c = self.c;
        let filament = start.filament;
        self.set_placeholders(start)?;
        // Globals defined in the mode script are visible to later templates.
        let mode_script = if self.imex.script.is_empty() {
            String::new()
        } else {
            self.custom_gcode("imex_mode_gcode", &self.imex.script.clone(), filament, None)
        };
        if self.bbl() && self.calibration.is_none() {
            self.state.exclude_objects = true;
            self.state.label_ids = self.label_ids();
        }
        if !c.file_start_gcode.is_empty() {
            output.line(&self.custom_gcode("file_start_gcode", &c.file_start_gcode, filament, None));
        }
        if !c.thumbnails.contains("BTT_TFT") {
            let stamp = self.parser.parser.config.string("timestamp").unwrap_or_default();
            let part = |range| stamp.get::<std::ops::Range<usize>>(range).unwrap_or_default();
            let date = format!("{}-{}-{}", part(0..4), part(4..6), part(6..8));
            let time = format!("{}:{}:{}", part(9..11), part(11..13), part(13..15));
            self.header(&format!("{date} at {time}"))?.iter().for_each(|text| output.write(text));
        }
        if self.bbl() && !c.gcode_skip_config_block {
            output.write(&self.settings_block(start.bed_temperature, start.nozzle_temperature)?);
        } else if thumbnails && !c.thumbnails.is_empty() {
            use orca_project::thumbnails::{Scene, View, blocks};
            let mut scene = Scene::default();
            for &(o, copy) in &self.plate.instances {
                let object = &self.print.objects[o];
                scene.add(&object.model, object.instances[copy].instance, &self.print.settings.full_config, false);
            }
            output.write(&blocks(&c.thumbnails, |w, h| scene.render(w, h, View::Plate, [[0.; 3]; 2])).map_err(fail)?);
        }
        output.write(&self.widths()?);
        output.write("; EXECUTABLE_BLOCK_START\n");
        if self.state.exclude_objects && !self.pa_line() {
            output.write(&self.object_info()?);
        }
        output.write(";_GP_FIRST_LINE_M73_PLACEHOLDER\n");
        output.write(&self.machine_envelope()?);
        if c.auxiliary_fan && *get_at(&c.close_fan_the_first_x_layers, filament) != 0 {
            output.write(&self.writer.set_fan(0));
            output.write(&self.writer.set_additional_fan(0));
        }
        let gcode = self.custom_gcode("machine_start_gcode", &c.machine_start_gcode, filament, None);
        if c.gcode_flavor != GCodeFlavor::Klipper {
            self.first_bed(output, &gcode, filament, true);
            self.first_nozzles(output, &gcode, filament, false);
        }
        output.write(&format!(";{}Custom\n", self.tag(Tag::Role)));
        if let Some(temperature) = start.chamber.filter(|_| !sets_temperature(&gcode, [141, 191], false).0) {
            output.write(&self.writer.set_chamber_temperature(temperature, true));
        }
        if !mode_script.is_empty() {
            output.line(&mode_script);
        }
        output.line(&gcode);
        if c.enable_pre_heating {
            output.write("; MACHINE_START_GCODE_END\n");
        }
        self.writer.position_clear = false;
        // Scan the template itself. The newline added by output.line is not part of it.
        self.start_filament = last_filament(&gcode).map(usize::from);
        if self.bbl() {
            let own = start.non_support;
            self.writer.init_extruder(own);
            // The start G-code of the printer leaves it out.
            let mut config = self.nozzle_placeholders();
            self.name_filament(&mut config, own);
            config.insert("current_nozzle_id", Value::Int(self.first_nozzle_id(own)));
            let template = get_at(&c.filament_start_gcode, own);
            output.line(&self.custom_gcode("filament_start_gcode", template, own, Some(&config)));
            // The number is a hotend for printers that change between several. They choose it themselves.
            let hotend = if c.extruder_max_nozzle_count.iter().any(|n| *n > 1) {
                let groups = self.print.settings.nozzle_groups.as_ref().filter(|g| g.moves);
                format!(" H{}", groups.and_then(|g| g.first_of(filament)).map_or(-1, |n| n as i32))
            } else {
                String::new()
            };
            output.write(&format!(";VT{filament}{hotend}\n"));
            let mut advance = String::new();
            self.filament_pressure_advance(&mut advance, own);
            output.write(&advance);
            self.first_nozzles(output, &gcode, filament, true);
        }
        if let Some(speed) =
            self.exhaust_fan(&c.activate_air_filtration_during_print, &c.during_print_exhaust_fan_speed)
        {
            output.write(&self.writer.set_exhaust_fan(speed));
        }
        output.write(&self.preamble());
        self.ooze_prevention = c.ooze_prevention && !c.single_extruder_multi_material;
        // Priming selects every filament.
        if !self.primes() {
            output.write(&self.set_extruder(filament, 0., ChangeOptions::default())?);
            for &(head, slot) in &self.imex.heads {
                if c.physical_extruder_map.is_empty() || c.physical_extruder_map.get(filament) == Some(&head) {
                    continue;
                }
                let Some(slot) = slot.filter(|&f| f < c.filament_diameter.len()) else { continue };
                let i = self.filament_index(slot);
                if on(&c.enable_pressure_advance, i) {
                    output.write(&self.writer.set_pressure_advance(*get_at(&c.pressure_advance, i), head));
                }
            }
        }
        if self.bbl() && !self.pa_line() {
            output.write("M981 S1 P20000 ;open spaghetti detector\n");
        }
        if !self.spaces.is_empty() && !self.last_pos_defined {
            let mut pos = output.processor.current_position();
            if pos.axis_known[0] && pos.axis_known[1] {
                for i in 0..2 {
                    pos.position[i] += self.print.settings.origin[i] as f32 as f64;
                }
                self.startup = Some(pos);
            }
        }
        for brim in self.plate.skirts.iter().flat_map(|g| &g.brims).filter(|b| !b.paths.is_empty()) {
            self.state.brims.extend(&brim.instances);
        }
        Ok(())
    }

    /// Sets the tower up and primes the filaments at the edge of the bed.
    fn begin_tower(&mut self, output: &mut Output, layers: &[Layers], notices: &mut Vec<String>) -> Result<()> {
        let c = self.c;
        self.tower_state = Some(TowerState::new(c, self.tower()));
        let z = c.initial_layer_print_height + c.z_offset;
        output.write(&self.writer.travel_to_z(z, "Move to the first layer height", false));
        if !self.primes() {
            return Ok(());
        }
        output.write(&self.prime()?);
        let blocked = self.priming_is_in_the_way(layers[usize::from(layers.len() > 1)].0 + EPSILON);
        if matches!(c.gcode_flavor, GCodeFlavor::MarlinLegacy | GCodeFlavor::MarlinFirmware) {
            let mut gcode = String::new();
            self.retract(&mut gcode, false, false, LiftType::Normal, false, ExtrusionRole::None);
            gcode.push_str("M300 S800 P500\n");
            gcode.push_str(if blocked { "M1 Remove priming towers and click button.\n" } else { "M1 S10\n" });
            output.write(&gcode);
        } else if blocked {
            let text = "Your print is very close to the priming regions. Make sure there is no collision.";
            notices.push(text.into());
        }
        Ok(())
    }

    /// Moves over to the next object when they print one after another.
    fn next_object(&mut self, output: &mut Output, finished: usize, instance: Instance, filament: usize) -> Result<()> {
        self.cooling_markers = false;
        self.crossing.external_once = true;
        let mut gcode = String::new();
        let mut z = f64::from(self.state.max_layer_z) + get_at(&self.c.z_hop, self.filament_index(filament));
        let change = self.writer.need_toolchange(filament);
        if change {
            if self.state.exclude_objects && self.c.support_object_skip_flush {
                self.state.change_mask = Some(self.label_mask([self.label_id(instance)])?);
            }
            gcode = self.set_extruder(
                filament,
                self.c.initial_layer_print_height,
                ChangeOptions { between_objects: true, ..Default::default() },
            )?;
            // The template may have left the nozzle higher.
            z = z.max(self.writer.position[2]);
        } else {
            self.retract(&mut gcode, false, false, LiftType::Normal, false, ExtrusionRole::None);
        }
        output.write(&gcode);
        output.write(&self.writer.travel_to_z(z, "", change));
        let mut gcode = String::new();
        let text = "move to origin position for next object";
        self.travel_to(&mut gcode, Point::default(), ExtrusionRole::None, text, None)?;
        output.write(&gcode);
        self.cooling_markers = true;
        self.crossing.disabled_once = true;
        self.parser.parser.config.insert("current_object_idx", Value::Int(finished as i32));
        let template = &self.c.printing_by_object_gcode;
        let gcode = self.custom_gcode("printing_by_object_gcode", template, filament, None);
        self.first_bed(output, &gcode, filament, false);
        self.first_nozzles(output, &gcode, filament, false);
        output.line(&gcode);
        Ok(())
    }

    fn print_objects(&mut self, output: &mut Output, filters: &mut Filters, warnings: &mut Vec<String>) -> Result<()> {
        let mut finished = 0;
        // Which object the order is for, and the order.
        let mut plan: Option<(usize, ToolOrdering)> = None;
        for &(o, copy) in &self.plate.instances {
            self.state.photos.printed.push(o);
            let last = plan.as_ref().and_then(|p| p.1.last);
            let known = plan.take_if(|p| p.0 == o && p.1.first == last);
            let order = match known {
                Some((_, order)) => order,
                None => self.plate.order_of(self.print, o, last.map(|f| f as usize))?,
            };
            let Some(filament) = order.first.map(|f| f as usize) else { continue };
            let shift = self.print.objects[o].instances[copy].shift;
            self.instance_origin(shift);
            if finished > 0 {
                self.next_object(output, finished, (o, copy), filament)?;
            }
            (filters.cooling.tool, filters.cooling.nozzle) = (filament, self.extruder_id(filament));
            filters.cooling.reset(self.writer.position);
            self.most_used_extruder = order.most_used_extruder(&self.print.settings.config);
            let layers = layers_of(self.print, o, warnings)?;
            let layers: Vec<_> = layers.into_iter().map(|l| (l.print_z(), vec![l])).collect();
            self.stream(output, filters, &layers, &order, Some(copy))?;
            self.filament_use.add(&order);
            self.disable_recovery(output);
            self.state.second_layer_done = false;
            self.state.belt_in_band = false;
            finished += 1;
            plan = Some((o, order));
        }
        Ok(())
    }

    fn disable_recovery(&mut self, output: &mut Output) {
        let mode = self.c.enable_power_loss_recovery;
        if self.state.second_layer_done && mode == PowerLossRecoveryMode::Enable {
            output.write(&self.writer.enable_power_loss_recovery(PowerLossRecoveryMode::Disable));
        }
    }

    fn nozzle_placeholders(&self) -> DynamicConfig {
        let mut config = self.layer_placeholders(self.layer_index, self.writer.position[2] - self.c.z_offset);
        config.insert("nozzle_diameter_at_nozzle_id", Value::Floats(self.nozzle_diameters()));
        config.insert("nozzle_volume_types", Value::Strings(self.nozzle_volume_types()));
        config
    }
    fn name_filament(&self, config: &mut DynamicConfig, filament: usize) {
        for (key, value) in [
            ("filament_extruder_id", filament as i32),
            ("current_filament_id", filament as i32),
            ("current_extruder_id", self.extruder_id(filament) as i32),
            ("current_nozzle_id", self.nozzle_id(filament)),
        ] {
            config.insert(key, Value::Int(value));
        }
    }

    /// Everything after the last layer.
    fn end(&mut self, output: &mut Output, start: &Start) -> Result<Usage> {
        let c = self.c;
        let mut gcode = String::new();
        self.retract(&mut gcode, false, true, LiftType::Normal, false, ExtrusionRole::None);
        output.write(&gcode);
        let mut gcode = String::new();
        self.writer.add_object_change_labels(&mut gcode);
        output.write(&gcode);
        output.write(&self.writer.set_fan(0));
        if c.auxiliary_fan {
            output.write(&self.writer.set_additional_fan(0));
        }
        if self.bbl() {
            output.write("M981 S0 P20000 ; close spaghetti detector\n");
        }
        output.write(&format!(";{}Custom\n", self.tag(Tag::Role)));
        if c.enable_pre_heating {
            output.write("; MACHINE_END_GCODE_START\n");
        }
        let mut config = self.nozzle_placeholders();
        let current = self.filament();
        let ending =
            if c.single_extruder_multi_material { current..current + 1 } else { 0..c.filament_end_gcode.len() };
        for f in ending {
            self.name_filament(&mut config, f);
            let template = get_at(&c.filament_end_gcode, f);
            output.line(&self.custom_gcode("filament_end_gcode", template, f, Some(&config)));
        }
        output.line(&self.custom_gcode("machine_end_gcode", &c.machine_end_gcode, current, Some(&config)));
        output.write(&self.writer.update_progress(self.layer_count, self.layer_count, true));
        output.write(self.writer.postamble());
        if start.chamber.is_some() {
            output.write(&self.writer.set_chamber_temperature(0, false));
        }
        if let Some(speed) =
            self.exhaust_fan(&c.activate_air_filtration_on_completion, &c.complete_print_exhaust_fan_speed)
        {
            output.write(&self.writer.set_exhaust_fan(speed));
        }
        output.write(";_GP_LAST_LINE_M73_PLACEHOLDER\n");
        output.write("; EXECUTABLE_BLOCK_END\n\n");
        if !self.bbl() && !c.gcode_skip_config_block {
            output.write(&self.settings_block(start.bed_temperature, start.nozzle_temperature)?);
        }
        let (text, usage) = self.filament_statistics();
        output.write(&text);
        if self.bbl() {
            output.write("\n");
            return Ok(usage);
        }
        output.write(&format!("; total filament used [g] = {:.2}\n", usage.weight));
        output.write(&format!("; total filament cost = {:.2}\n", usage.cost));
        let changes = self.total_changes();
        if changes > 0 {
            output.write(&format!("; total filament change = {changes}\n"));
        }
        output.write(&format!("; total layers count = {}\n", self.layer_count));
        output.write(";_GP_ESTIMATED_PRINTING_TIME_PLACEHOLDER\n");
        output.write("\n");
        output.write("\n");
        Ok(usage)
    }
}

/// GCode.cpp initializes the template engine from high_resolution_clock just
/// before export. The pinned Linux build uses nanoseconds since the Unix epoch.
/// MT19937 consumes only the low 32 bits of that count.
pub fn template_seed() -> u32 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |elapsed| elapsed.as_nanos() as u32)
}

/// Writes the G-code of a plate that went through `plate::process`. `seed` starts the random numbers of templates.
pub fn export(print: &Print, plate: &Plate, seed: u32) -> Result<Export> {
    export_calibrated(print, plate, seed, None)
}

pub fn export_calibrated(
    print: &Print,
    plate: &Plate,
    seed: u32,
    calibration: Option<(orca_calibration::Mode, &orca_calibration::Params)>,
) -> Result<Export> {
    write_plate(print, plate, seed, calibration, None)
}

/// The CLI does not supply the thumbnail callback used by the desktop.
pub fn export_with_thumbnails(print: &Print, plate: &Plate, seed: u32, on_layer: &dyn Fn(usize)) -> Result<Export> {
    write_plate(print, plate, seed, None, Some(on_layer))
}

fn write_plate(
    print: &Print,
    plate: &Plate,
    seed: u32,
    calibration: Option<(orca_calibration::Mode, &orca_calibration::Params)>,
    window: Option<&dyn Fn(usize)>,
) -> Result<Export> {
    let own = LayerNozzles::new(print);
    let groups = print.settings.nozzle_groups.clone().unwrap_or_default();
    let c = own.config(0);
    // GCode.cpp streams all copies by layer when a tower survives normalization.
    let single = by_object(c) && plate.tower.is_none();
    // The estimate of the time knows nothing of the nozzles that filaments without use would get.
    let known = print.settings.config.clone();
    let mut processor = GCodeProcessor::with_printer(known, print.settings.is_bbl_printer);
    processor.configure_exclusion_volume_path_check();
    processor.plate_offset = [print.settings.origin[0], print.settings.origin[1]];
    crate::masses::install(&mut processor, print);
    processor.result.nozzle_group = Some(NozzleGroup {
        extruders: groups.nozzles.iter().map(|n| n.extruder).enumerate().collect(),
        volumes: groups.nozzles.iter().map(|n| n.volume).enumerate().collect(),
        first: (0..groups.map.len()).map(|f| groups.first_of(f).unwrap_or(0)).collect(),
        lowest: (0..groups.map.len()).map(|f| groups.all_of(f).first().copied().unwrap_or(0)).collect(),
        layers: groups.layers.clone(),
        dynamic: groups.moves,
        simple: true,
        ..Default::default()
    });
    let mut output = Output { text: String::new(), processor };

    let mut exporter = Exporter::new(print, plate, parser_of(print), &own)?;
    exporter.calibration = calibration;
    exporter.on_layer = window;
    exporter.parser.context.seed(seed);
    let orders = if by_object(c) {
        let mut first = None;
        let mut orders = vec![];
        for &(o, _) in &plate.instances {
            let order = plate.order_of(print, o, first)?;
            first = first.or(order.first.map(|f| f as usize));
            orders.push(order);
        }
        orders
    } else {
        vec![]
    };
    let orders = if by_object(c) { &orders[..] } else { std::slice::from_ref(&plate.tools) };
    exporter.layer_count = if single {
        print.objects.iter().map(|o| count_heights(c.belt_printer, [o]) * o.instances.len()).sum::<usize>()
    } else {
        count_heights(c.belt_printer, &print.objects)
    } as u32;
    let start = exporter.start(orders)?;
    let mut writer = GCodeWriter::new(c.clone(), plate.filaments.clone());
    writer.full_gcode_comment = c.gcode_comments;
    writer.bbl = print.settings.is_bbl_printer;
    writer.position = exporter.writer.position;
    let mut filters = Filters::new(&writer, &plate.filaments, own.columns.clone());
    (filters.cooling.tool, filters.cooling.nozzle) = (start.filament, exporter.extruder_id(start.filament));

    let (mut warnings, mut notices) = (vec![], vec![]);
    exporter.begin(&mut output, &start, window.is_some())?;
    let seam = orca_seams::precise::warning(print, &exporter.placers);
    let precise_seam_warning = (!seam.is_empty()).then_some(seam);
    let layers = if single { vec![] } else { layers_of_all(print, &mut warnings)? };
    if !layers.is_empty() && plate.tower.is_some() {
        exporter.begin_tower(&mut output, &layers, &mut notices)?;
    }
    if let Some(value) = exporter.pa_reset.take() {
        filters.advance.previous_pa = value;
    }
    if let Some((orca_calibration::Mode::PressureLine, p)) = calibration {
        output.write(&exporter.pressure_lines(p)?);
    } else if single {
        exporter.print_objects(&mut output, &mut filters, &mut warnings)?;
    } else {
        exporter.most_used_extruder = orders[0].most_used_extruder(&print.settings.config);
        exporter.stream(&mut output, &mut filters, &layers, &orders[0], None)?;
        exporter.filament_use.add(&orders[0]);
        exporter.disable_recovery(&mut output);
        if exporter.tower_state.is_some() {
            output.write(&exporter.finish_tower()?);
        }
    }
    let usage = exporter.end(&mut output, &start)?;
    exporter.check_templates()?;
    let Output { text, mut processor } = output;
    processor.result.seam_gap = exporter.seam_totals.gap;
    processor.result.seam_scarf = exporter.seam_totals.scarf;
    processor.support_traditional_timelapse = !exporter.flawed_photos;
    let i3 = c.printer_structure == PrinterStructure::I3;
    processor.timelapse_warning = u8::from(i3 && c.spiral_mode)
        | u8::from(i3 && c.print_sequence == PrintSequence::ByObject) << 1
        | u8::from(c.timelapse_type == TimelapseType::Smooth && !c.enable_prime_tower) << 2;
    let values = ExportValues { tower_cost: usage.tower_cost, tower_filament: usage.tower };
    let (result, gcode) = processor.finalize_export(&text, &values);
    let filament_map = exporter.c.filament_map.clone();
    let total_toolchanges = exporter.total_changes().max(0);
    // GCode::_do_export records the filaments actually assigned paths on a first layer.
    let first_layer_incompatible = exporter
        .first_layer_filaments
        .into_iter()
        .filter(|&f| crate::layer::bed_temperature(c, f, true, c.curr_bed_type) == 0)
        .collect();
    Ok(Export {
        gcode,
        result,
        usage,
        warnings,
        precise_seam_warning,
        notices,
        filaments: exporter.filament_use,
        filament_map,
        total_toolchanges,
        initial_tool: start.filament,
        initial_no_support_tool: start.non_support,
        first_layer_incompatible,
    })
}
