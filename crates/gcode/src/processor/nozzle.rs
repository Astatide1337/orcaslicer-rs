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
    pub switcher: bool,
    pub dynamic: bool,
    pub hotend_as_extruder: bool,
    pub extruders: BTreeMap<usize, usize>,
    pub first: Vec<usize>,
    pub volumes: BTreeMap<usize, NozzleVolumeType>,
}
#[derive(Default)]
pub(super) struct Rack {
    pub active: Option<usize>,
    installed: BTreeMap<usize, usize>,
    filament: BTreeMap<usize, usize>,
}
impl GCodeProcessor {
    pub(super) fn select_tool(&mut self, text: &str, h: Option<f32>) {
        let Some(group) = self.result.nozzle_group.as_ref().filter(|_| {
            self.config.nozzle_diameter.len() > 1 || self.config.extruder_max_nozzle_count.iter().any(|&n| n > 1)
        }) else {
            return self.tool(text);
        };
        let Ok(id) = text[..text.bytes().take_while(u8::is_ascii_digit).count()].parse::<usize>() else { return };
        let nozzle = h.map(|v| v as i32).filter(|&v| v >= 0).map(|v| v as usize);
        if id >= self.tags.colors.len() || id >= 255 || (self.tags.tool == Some(id) && nozzle.is_none()) {
            return;
        }
        let Some(target) = nozzle.filter(|n| group.extruders.contains_key(n)).or_else(|| group.first.get(id).copied())
        else {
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
        let slot = self.config.extruder_type.get(next).and_then(|&v| ExtruderType::from_i32(v)).map_or(0, |drive| {
            get_config_index_base(
                group.volumes.get(&target).copied().unwrap_or(NozzleVolumeType::Standard),
                drive,
                next as i32 + 1,
                &self.config.printer_extruder_variant,
                &self.config.printer_extruder_id,
            )
        });
        self.store_tool_change(id, time);
        for limits in &mut self.limits {
            limits.slot = if slot < limits.axes.len() { slot } else { 0 };
        }
    }
}
