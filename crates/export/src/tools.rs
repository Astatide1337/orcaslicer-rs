//! ToolOrdering.cpp for prints with one filament: what every layer prints with.
use crate::exporter::fail;
use orca_config::enums::PrintSequence;
use orca_config::static_config::PrintConfig;
use orca_geometry::EPSILON;
use orca_model::custom_gcode::{Info, Type};
use orca_slicer::print::{Error, Print, PrintObject, Result};
use orca_toolpath::ExtrusionEntity;

#[derive(Clone, Debug, Default)]
pub struct LayerTools {
    pub print_z: f64,
    pub has_object: bool,
    pub has_support: bool,
    /// The filaments in the order in which they print, counted from 0.
    pub extruders: Vec<usize>,
    pub has_skirt: bool,
    /// An index into the custom G-code of the model.
    pub custom_gcode: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct ToolOrdering {
    pub layers: Vec<LayerTools>,
    pub first: Option<usize>,
    pub last: Option<usize>,
    pub all: Vec<usize>,
}

fn max_layer_height(c: &PrintConfig, object: f64) -> f64 {
    let limit = (0..c.nozzle_diameter.len()).map(|i| match *orca_config::option::get_at(&c.max_layer_height, i) {
        0. => 0.75 * c.nozzle_diameter[i],
        h => h,
    });
    limit.fold(f64::MAX, f64::min).max(object)
}

fn prints(object: &PrintObject, i: usize) -> bool {
    object.layers[i].regions.iter().any(|r| !r.perimeters.entities.is_empty() || !r.fills.entities.is_empty())
}

impl ToolOrdering {
    /// All objects, layer by layer.
    pub fn of_print(print: &Print) -> Result<Self> {
        let c = &print.settings.config;
        let height = print.objects.iter().fold(0., |h: f64, o| h.max(o.config.layer_height));
        let mut out = Self::collect(print, &print.objects.iter().collect::<Vec<_>>(), max_layer_height(c, height))?;
        out.assign_custom_gcode(&print.model.custom_gcode);
        Ok(out)
    }
    /// One object on its own.
    pub fn of_object(print: &Print, object: usize) -> Result<Self> {
        let o = &print.objects[object];
        Self::collect(print, &[o], max_layer_height(&print.settings.config, o.config.layer_height))
    }

    fn collect(print: &Print, objects: &[&PrintObject], max_height: f64) -> Result<Self> {
        let filaments = print.filaments(true);
        let &[filament] = &filaments[..] else {
            return if filaments.is_empty() {
                Err(fail("The print is empty. The model is not printable with current print settings."))
            } else {
                Err(Error::Unported("Printing with more than one filament"))
            };
        };
        let filament = filament as usize;
        let mut zs: Vec<f64> = vec![];
        for o in objects {
            zs.extend(o.layers.iter().map(|l| l.print_z));
            zs.extend(o.support_layers.iter().map(|l| l.print_z));
        }
        zs.sort_by(f64::total_cmp);
        zs.dedup();
        let mut out = Self::default();
        let mut i = 0;
        while i < zs.len() {
            let end = i + zs[i..].partition_point(|z| *z <= zs[i] + EPSILON);
            let print_z = 0.5 * (zs[i] + zs[end - 1]);
            out.layers.push(LayerTools { print_z, ..Default::default() });
            i = end;
        }
        for o in objects {
            for (i, layer) in o.layers.iter().enumerate().filter(|(i, _)| prints(o, *i)) {
                let filled =
                    |e: &ExtrusionEntity| matches!(e, ExtrusionEntity::Collection(c) if !c.entities.is_empty());
                let regions = &o.layers[i].regions;
                if regions.iter().any(|r| !r.perimeters.entities.is_empty() || r.fills.entities.iter().any(filled)) {
                    let tools = out.at_mut(layer.print_z);
                    tools.has_object = true;
                    tools.extruders = vec![filament];
                }
            }
            for layer in o.support_layers.iter().filter(|l| !l.fills.entities.is_empty()) {
                let tools = out.at_mut(layer.print_z);
                tools.has_support = true;
                tools.extruders = vec![filament];
            }
        }
        let used = out.layers.iter().any(|l| !l.extruders.is_empty());
        out.first = used.then_some(filament);
        out.last = out.first;
        out.all = out.first.into_iter().collect();
        out.mark_skirt_layers(max_height);
        Ok(out)
    }

    fn position(&self, z: f64) -> usize {
        let mut i = self.layers.partition_point(|l| l.print_z < z - EPSILON);
        let distance = |i: usize| (self.layers[i].print_z - z).abs();
        while i + 1 < self.layers.len() && distance(i + 1) < distance(i) {
            i += 1;
        }
        i
    }
    pub fn at(&self, z: f64) -> &LayerTools {
        &self.layers[self.position(z)]
    }
    fn at_mut(&mut self, z: f64) -> &mut LayerTools {
        let i = self.position(z);
        &mut self.layers[i]
    }

    /// The skirt has to reach as high as the object, so layers of support alone need it too when they span a gap.
    fn mark_skirt_layers(&mut self, max_height: f64) {
        let layers = &mut self.layers;
        if layers.first().is_none_or(|l| l.extruders.is_empty()) {
            return;
        }
        let mut i = 0;
        loop {
            layers[i].has_skirt = true;
            let Some(next) = (i + 1..layers.len()).find(|&j| layers[j].has_object) else { return };
            let mut last_z = layers[i].print_z;
            let mut k = i + 1;
            while k < next {
                if layers[k + 1].print_z - last_z > max_height + EPSILON {
                    while layers[k].extruders.is_empty() {
                        k -= 1;
                    }
                    if layers[k].has_skirt {
                        break;
                    }
                    layers[k].has_skirt = true;
                    last_z = layers[k].print_z;
                }
                k += 1;
            }
            i = next;
        }
    }

    /// Gives every layer the last custom G-code that belongs between it and the layer below.
    fn assign_custom_gcode(&mut self, info: &Info) {
        let mut items = info.gcodes.iter().enumerate().rev().peekable();
        let mut above = f64::MIN;
        for i in (0..self.layers.len()).rev() {
            let z = self.layers[i].print_z;
            while items
                .next_if(|(_, g)| above > z && g.print_z > 0.5 * (z + above) || g.kind == Type::ToolChange)
                .is_some()
            {}
            above = z;
            let below = if i > 0 { self.layers[i - 1].print_z } else { 0. };
            if let Some((n, item)) = items.next_if(|(_, g)| g.print_z > 0.5 * (below + z)) {
                // One filament cannot change its color on the way; upstream only writes a pause for it.
                self.layers[i].custom_gcode = Some(n).filter(|_| item.kind != Type::ToolChange);
            }
        }
    }

    /// The highest speed that any filament in use wants from the additional fan.
    pub fn max_additional_fan(&self, c: &PrintConfig) -> f32 {
        let speeds = &c.additional_cooling_fan_speed;
        let Some(&last) = self.all.iter().max() else { return 0. };
        let columns = speeds.len().max(last + 1);
        let owner = |column: usize| {
            if c.filament_self_index.len() == columns { c.filament_self_index[column] as usize - 1 } else { column }
        };
        let used = (0..columns).filter(|i| self.all.contains(&owner(*i)));
        used.fold(0., |fan: f32, i| fan.max(*orca_config::option::get_at(speeds, i) as f32))
    }
}

pub(crate) fn by_object(c: &PrintConfig) -> bool {
    c.print_sequence == PrintSequence::ByObject
}
