//! What every layer prints with, from the tool ordering of the slicer.
use crate::exporter::fail;
use orca_config::Value;
use orca_config::enums::PrintSequence;
use orca_config::static_config::PrintConfig;
use orca_slicer::print::tool_ordering::{BeltBrim, SupportLayer};
pub use orca_slicer::print::tool_ordering::{LayerTools, ToolOrdering};
use orca_slicer::print::{Error, Print, PrintObject, PrintSettings, Result};
use orca_toolpath::{ExtrusionEntity, ExtrusionRole};

fn support_layers(o: &PrintObject) -> Vec<SupportLayer> {
    let has = |fills: &[ExtrusionEntity], roles: &[ExtrusionRole]| fills.iter().any(|e| roles.contains(&e.role()));
    let layers = o.support_layers.iter().map(|l| SupportLayer {
        print_z: l.print_z,
        body: has(&l.fills.entities, &[ExtrusionRole::SupportMaterial, ExtrusionRole::SupportTransition]),
        interface: has(&l.fills.entities, &[ExtrusionRole::SupportMaterialInterface]),
    });
    layers.collect()
}

fn bands(o: &PrintObject) -> BeltBrim {
    BeltBrim {
        prologue: o.belt_prologue.iter().map(|l| (l.print_z, true)).collect(),
        coincident: o.layers.iter().enumerate().filter_map(|(i, l)| (!l.belt_brim.is_empty()).then_some(i)).collect(),
    }
}

/// All objects, layer by layer. `primes` when a tower of the second type is allowed.
pub fn of_print(print: &Print, primes: bool) -> Result<ToolOrdering> {
    let support: Vec<_> = print.objects.iter().map(support_layers).collect();
    let brims: Vec<_> = print.objects.iter().map(bands).collect();
    check(print, ToolOrdering::for_print_with_bands(print, &support, &brims, None, primes)?)
}

/// One object on its own, after another one that ended with the filament `last`.
pub fn of_object(print: &Print, object: usize, last: Option<usize>) -> Result<ToolOrdering> {
    let o = &print.objects[object];
    check(
        print,
        ToolOrdering::for_object_with_bands(print, o, &support_layers(o), &bands(o), last.map(|f| f as u32), false)?,
    )
}

fn check(print: &Print, order: ToolOrdering) -> Result<ToolOrdering> {
    if order.layers.iter().any(|l| !l.groups.is_empty() || !l.resolution.is_empty()) {
        return Err(Error::Unported("Mixed filaments"));
    }
    if order.all.len() > 1 && print.settings.config.nozzle_diameter.len() > 1 {
        return Err(Error::Unported("Assigning several filaments to several nozzles"));
    }
    Ok(order)
}

/// `Print::update_filament_maps_to_config`: writes down which nozzle every filament ended up with.
/// Every extruder has one nozzle here, so that is the extruder counted from zero.
pub(crate) fn assign_nozzles(settings: &mut PrintSettings) {
    let filaments = settings.config.filament_colour.len();
    let sized = |map: &[i32], default| if map.len() == filaments { map.to_vec() } else { vec![default; filaments] };
    let extruders = sized(&settings.config.filament_map, 1);
    let volumes = sized(&settings.config.filament_volume_map, 0);
    let nozzles: Vec<i32> = extruders.iter().map(|e| e - 1).collect();
    for (key, map) in
        [("filament_map", &extruders), ("filament_volume_map", &volumes), ("filament_nozzle_map", &nozzles)]
    {
        settings.full_config.insert(key, Value::Ints(map.clone()));
    }
    (settings.config.filament_map, settings.config.filament_volume_map) = (extruders, volumes);
    settings.config.filament_nozzle_map = nozzles;
}

pub fn filaments(ids: &[u32]) -> Vec<usize> {
    ids.iter().map(|id| *id as usize).collect()
}

pub fn at(order: &ToolOrdering, z: f64) -> Result<&LayerTools> {
    order.layer_index(z).map(|i| &order.layers[i]).ok_or_else(|| fail(format!("No filaments are planned at {z} mm")))
}

/// How often the filament changes from the first layer to the last.
pub(crate) fn count_changes(order: &ToolOrdering) -> i32 {
    let mut used: Vec<_> = order.layers.iter().flat_map(|l| &l.extruders).collect();
    used.dedup();
    used.len().saturating_sub(1) as i32
}

pub(crate) fn by_object(c: &PrintConfig) -> bool {
    c.print_sequence == PrintSequence::ByObject
}
