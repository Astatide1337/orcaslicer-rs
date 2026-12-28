//! Extruder.cpp. Physical axes may be shared, but totals and rounding carry
//! belong to the filament even when several filaments use one nozzle.
use super::{EPSILON, GCodeError, quantize};
use orca_config::{option::get_at, static_config::PrintConfig};
use std::f64::consts::PI;

#[derive(Default, Clone, Copy)]
struct Axis {
    e: f64,
    retracted: f64,
}

#[derive(Default, Clone)]
struct Filament {
    local: Axis,
    absolute: f64,
    restart: f64,
    carry: f64,
    column: usize,
    flow: f64,
}

pub struct Extruders {
    pub config: PrintConfig,
    tools: Vec<Filament>,
    shared: Vec<Axis>,
}

impl Extruders {
    pub fn new(config: PrintConfig, count: usize) -> Self {
        // Filaments may move to any nozzle later.
        let axes = config.filament_map.iter().copied().max().unwrap_or(1).max(1) as usize;
        let axes = axes.max(config.nozzle_diameter.len());
        let mut result = Self { config, tools: vec![Filament::default(); count], shared: vec![Axis::default(); axes] };
        for i in 0..count {
            result.set_config_index(i, -1);
        }
        result
    }
    pub fn extruder_id(&self, i: usize) -> usize {
        self.config.filament_map.get(i).map_or(0, |&id| (id - 1) as usize)
    }
    pub fn config_index(&self, i: usize) -> usize {
        self.tools[i].column
    }
    pub fn set_config_index(&mut self, i: usize, column: i32) {
        let column = usize::try_from(column).unwrap_or(i);
        self.tools[i].column = column;
        self.tools[i].flow = get_at(&self.config.filament_flow_ratio, column) / self.filament_crossection(i);
    }
    pub fn reset(&mut self, i: usize) {
        if self.config.single_extruder_multi_material {
            self.shared.fill(Axis::default());
        }
        let f = &mut self.tools[i];
        *f = Filament {
            local: if self.config.single_extruder_multi_material { f.local } else { Axis::default() },
            column: f.column,
            flow: f.flow,
            ..Default::default()
        };
    }
    pub fn reset_e(&mut self, i: usize) {
        let id = self.extruder_id(i);
        self.tools[i].local.e = 0.;
        self.shared[id].e = 0.;
    }
    fn axis(&self, i: usize) -> &Axis {
        if self.config.single_extruder_multi_material {
            &self.shared[self.extruder_id(i)]
        } else {
            &self.tools[i].local
        }
    }
    fn start_move(&mut self, i: usize) -> &mut Axis {
        let id = self.extruder_id(i);
        let a =
            if self.config.single_extruder_multi_material { &mut self.shared[id] } else { &mut self.tools[i].local };
        if self.config.use_relative_e_distances {
            a.e = 0.;
        }
        a
    }
    pub fn e(&self, i: usize) -> f64 {
        self.axis(i).e
    }
    pub fn retracted_length(&self, i: usize) -> f64 {
        self.axis(i).retracted
    }
    pub fn extrude(&mut self, i: usize, de: f64) -> f64 {
        let a = self.start_move(i);
        a.e += de;
        if de < 0. {
            a.retracted -= de;
        }
        self.tools[i].absolute += de;
        de
    }
    pub fn e_to_emit(&mut self, i: usize, high: bool, extra: f64) -> f64 {
        let e = self.e(i) + extra;
        if !high || !self.config.use_relative_e_distances {
            return e;
        }
        let carried = e + self.tools[i].carry;
        let emitted = quantize(carried, 6);
        self.tools[i].carry = carried - emitted;
        emitted
    }
    pub fn retract(&mut self, i: usize, length: f64, extra: f64) -> f64 {
        let a = self.start_move(i);
        let de = (length - a.retracted).max(0.);
        if de > 0. {
            a.e -= de;
            a.retracted += de;
            self.tools[i].absolute -= de;
        }
        // A wipe can finish the retraction before we set the priming amount.
        if length > EPSILON {
            self.tools[i].restart = extra;
        }
        de
    }
    pub fn unretract(&mut self, i: usize) -> f64 {
        let de = self.retracted_length(i) + self.restart_extra(i);
        self.extrude(i, de);
        if self.config.single_extruder_multi_material {
            let id = self.extruder_id(i);
            self.shared[id].retracted = 0.;
        } else {
            self.tools[i].local.retracted = 0.;
        }
        self.tools[i].restart = 0.;
        de
    }
    // Placeholder API always reads and writes the local axis.
    pub fn position(&self, i: usize) -> f64 {
        self.tools[i].local.e
    }
    pub fn set_position(&mut self, i: usize, e: f64) {
        self.tools[i].local.e = e;
    }
    pub fn retracted(&self, i: usize) -> f64 {
        self.tools[i].local.retracted
    }
    pub fn restart_extra(&self, i: usize) -> f64 {
        self.tools[i].restart
    }
    pub fn set_retracted(&mut self, i: usize, length: f64, extra: f64) -> Result<(), GCodeError> {
        if length < -EPSILON {
            return Err(GCodeError("Custom G-code reports negative z_retracted.".into()));
        }
        if extra < -EPSILON {
            return Err(GCodeError("Custom G-code reports negative z_restart_extra.".into()));
        }
        let f = &mut self.tools[i];
        f.local.retracted = if length > EPSILON { length } else { 0. };
        f.restart = if length > EPSILON && extra >= EPSILON { extra } else { 0. };
        Ok(())
    }
    pub fn used_filament(&self, i: usize) -> f64 {
        let f = &self.tools[i];
        if self.config.single_extruder_multi_material { f.absolute } else { f.absolute + f.local.retracted }
    }
    pub fn extruded_volume(&self, i: usize) -> f64 {
        self.used_filament(i) * self.filament_crossection(i)
    }
    pub fn e_per_mm3(&self, i: usize) -> f64 {
        self.tools[i].flow
    }
    pub fn e_per_mm(&self, i: usize, volume: f64) -> f64 {
        volume * self.e_per_mm3(i)
    }
    pub fn filament_diameter(&self, i: usize) -> f64 {
        *get_at(&self.config.filament_diameter, i)
    }
    pub fn filament_crossection(&self, i: usize) -> f64 {
        let d = self.filament_diameter(i);
        d * d * 0.25 * PI
    }
    pub fn filament_density(&self, i: usize) -> f64 {
        *get_at(&self.config.filament_density, i)
    }
    pub fn filament_cost(&self, i: usize) -> f64 {
        *get_at(&self.config.filament_cost, i)
    }
    pub fn filament_flow_ratio(&self, i: usize) -> f64 {
        *get_at(&self.config.filament_flow_ratio, self.config_index(i))
    }
    pub fn retract_before_wipe(&self, i: usize) -> f64 {
        (get_at(&self.config.retract_before_wipe, self.config_index(i)) * 0.01).clamp(0., 1.)
    }
    pub fn retract_after_wipe(&self, i: usize) -> f64 {
        (get_at(&self.config.retract_after_wipe, self.config_index(i)) * 0.01)
            .clamp(0., 1.)
            .min(1. - self.retract_before_wipe(i))
    }
    pub fn retract_speed(&self, i: usize) -> i32 {
        (get_at(&self.config.retraction_speed, self.config_index(i)) + 0.5).floor() as i32
    }
    pub fn deretract_speed(&self, i: usize) -> i32 {
        let v = (get_at(&self.config.deretraction_speed, self.config_index(i)) + 0.5).floor() as i32;
        if v > 0 { v } else { self.retract_speed(i) }
    }
    pub fn travel_slope(&self, i: usize) -> f64 {
        get_at(&self.config.travel_slope, self.extruder_id(i)) * PI / 180.
    }
    pub fn retract_lift(&self, i: usize) -> f64 {
        *get_at(&self.config.z_hop, self.config_index(i))
    }
    pub fn retraction_length(&self, i: usize) -> f64 {
        *get_at(&self.config.retraction_length, self.config_index(i))
    }
    pub fn retract_restart_extra(&self, i: usize) -> f64 {
        *get_at(&self.config.retract_restart_extra, self.config_index(i))
    }
    pub fn retract_length_toolchange(&self, i: usize) -> f64 {
        *get_at(&self.config.retract_length_toolchange, self.config_index(i))
    }
    pub fn retract_restart_extra_toolchange(&self, i: usize) -> f64 {
        *get_at(&self.config.retract_restart_extra_toolchange, self.config_index(i))
    }
    pub fn use_firmware_retraction(&self) -> bool {
        self.config.use_firmware_retraction
    }
}
