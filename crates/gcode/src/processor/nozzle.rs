use super::*;
use orca_config::{
    enums::{ConfigEnum, ExtruderType, NozzleVolumeType},
    variants::get_config_index_base,
};
use std::collections::BTreeMap;

/// Logical nozzle IDs map to physical extruders. Each filament has a default nozzle
/// for changes without an explicit H argument.
#[derive(Default)]
pub struct NozzleGroup {
    /// The time of a change of filament does not depend on nozzles. That is so while a file is written.
    pub simple: bool,
    pub switcher: bool,
    pub dynamic: bool,
    pub hotend_as_extruder: bool,
    pub extruders: BTreeMap<usize, usize>,
    pub first: Vec<usize>,
    /// Among the nozzles of each filament the one with the lowest number, if it is not the first one.
    pub lowest: Vec<usize>,
    /// The nozzle of each filament on each layer, when the filaments are planned layer by layer.
    pub layers: Vec<Vec<usize>>,
    pub volumes: BTreeMap<usize, NozzleVolumeType>,
}
impl NozzleGroup {
    fn fallback(&self, filament: usize) -> Option<usize> {
        self.lowest.get(filament).or(self.first.get(filament)).copied()
    }
}
#[derive(Default)]
pub(super) struct Rack {
    pub active: Option<usize>,
    installed: BTreeMap<usize, usize>,
    filament: BTreeMap<usize, usize>,
}
impl GCodeProcessor {
    pub(super) fn select_tool(&mut self, text: &str, h: Option<f32>) {
        let Some(group) = self.result.nozzle_group.as_ref() else { return self.tool(text) };
        let multi_nozzle =
            self.config.nozzle_diameter.len() > 1 || self.config.extruder_max_nozzle_count.iter().any(|&n| n > 1);
        let Ok(id) = text[..text.bytes().take_while(u8::is_ascii_digit).count()].parse::<usize>() else { return };
        let nozzle = h.map(|v| v as i32).filter(|&v| v >= 0).map(|v| v as usize);
        // The single-nozzle printers keep the simple time of a change, but the
        // nozzle they use still selects the limits of the machine.
        if group.simple || !multi_nozzle {
            let target = nozzle.filter(|n| group.extruders.contains_key(n)).or_else(|| group.fallback(id));
            if id < self.tags.colors.len()
                && let Some((target, &extruder)) = target.and_then(|t| Some((t, group.extruders.get(&t)?)))
            {
                self.tags.rack.installed.insert(extruder, target);
            }
            let changes = self.tags.tool != Some(id);
            self.tool(text);
            let extruder = self.extruder();
            if changes {
                match self.tags.rack.installed.get(&extruder) {
                    Some(&target) => self.use_limits(extruder, target),
                    None => self.limits.iter_mut().for_each(|l| l.slot = 0),
                }
            }
            return;
        }
        if id >= self.tags.colors.len() || id >= 255 || (self.tags.tool == Some(id) && nozzle.is_none()) {
            return;
        }
        let Some(target) = nozzle.filter(|n| group.extruders.contains_key(n)).or_else(|| group.fallback(id)) else {
            return;
        };
        let Some(&next) = group.extruders.get(&target) else { return };
        let rack = &mut self.tags.rack;
        let installed = rack.installed.get(&next);
        let old = installed.and_then(|n| rack.filament.get(n));
        let previous = rack.filament.get(&target);
        let mut time = 0.;
        if let Some(active) = rack.active {
            let prev = self.current.tool as usize;
            self.tags.last.insert(active, prev);
            self.result.filament.finish_volumes(prev);
            self.tags.remaining.insert(active, *get_at(&self.config.nozzle_volume, active) as f32);
            if active != next {
                let t = self.config.machine_tool_change_time as f32;
                time += t;
                self.result.change_time += t;
                self.result.extruder_changes += 1;
            }
            self.result.filament.usage.filament_changes += 1;
        }
        if installed != Some(&target) || previous != Some(&id) {
            if old.is_some() && self.tags.loaded {
                let t = self.config.machine_unload_filament_time as f32;
                time += t;
                self.result.unload_time += t;
            }
            self.tags.loaded = true;
            let t = self.config.machine_load_filament_time as f32;
            time += t;
            self.result.load_time += t;
            if previous.is_some_and(|&i| i != id) {
                self.result.flush_changes += 1;
            }
        }
        rack.active = Some(next);
        rack.installed.insert(next, target);
        rack.filament.insert(target, id);
        self.tags.tool = Some(id);
        self.current.tool = id as u8;
        self.status.previous_tool = self.tags.last.get(&next).copied().unwrap_or(0);
        self.status.remaining = self.tags.remaining.get(&next).copied().unwrap_or(0.);
        self.store_tool_change(id, time);
        self.use_limits(next, target);
    }
    /// `get_machine_config_idx`: the limits of the machine depend on the kind of the nozzle.
    fn use_limits(&mut self, extruder: usize, nozzle: usize) {
        let volumes = self.result.nozzle_group.as_ref().map(|g| &g.volumes);
        let volume = volumes.and_then(|v| v.get(&nozzle)).copied().unwrap_or(NozzleVolumeType::Standard);
        let drive = self.config.extruder_type.get(extruder).and_then(|&v| ExtruderType::from_i32(v));
        let (names, ids) = (&self.config.printer_extruder_variant, &self.config.printer_extruder_id);
        let slot = drive.map_or(0, |drive| get_config_index_base(volume, drive, extruder as i32 + 1, names, ids));
        for limits in &mut self.limits {
            limits.slot = if slot < limits.axes.len() { slot } else { 0 };
        }
    }
}
