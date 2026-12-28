//! What every layer prints with, from the tool ordering of the slicer.
use crate::exporter::fail;
use orca_config::enums::{FilamentMapMode, PrintSequence};
use orca_config::mixer::{expand_mixed_filaments, has_any_mixed_filament};
use orca_config::static_config::PrintConfig;
use orca_slicer::print::grouping::{NozzleGroups, Rules};
use orca_slicer::print::tool_ordering::{BeltBrim, SupportLayer};
pub use orca_slicer::print::tool_ordering::{LayerTools, ToolOrdering};
use orca_slicer::print::{Print, PrintObject, Result};
use orca_toolorder::Status;
use orca_toolpath::{ExtrusionEntity, ExtrusionRole};
use std::collections::BTreeMap;

fn support_layers(o: &PrintObject) -> Vec<SupportLayer> {
    let has = |fills: &[ExtrusionEntity], roles: &[ExtrusionRole]| fills.iter().any(|e| roles.contains(&e.role()));
    let layers = o.support_layers.iter().map(|l| SupportLayer {
        print_z: l.print_z,
        body: has(&l.fills.entities, &[ExtrusionRole::SupportMaterial, ExtrusionRole::SupportTransition]),
        interface: has(&l.fills.entities, &[ExtrusionRole::SupportMaterialInterface]),
        role: l.fills.role(),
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
    ToolOrdering::for_print_with_bands(print, &support, &brims, None, primes)
}

/// One object on its own, after another one that ended with the filament `last`.
pub fn of_object(print: &Print, object: usize, last: Option<usize>) -> Result<ToolOrdering> {
    let o = &print.objects[object];
    ToolOrdering::for_object_with_bands(print, o, &support_layers(o), &bands(o), last.map(|f| f as u32), false)
}

/// The same when filaments may move between nozzles. `last` has what the nozzles hold when the object begins.
pub(crate) fn of_object_after(print: &Print, object: usize, last: (Option<u32>, Status)) -> Result<ToolOrdering> {
    let o = &print.objects[object];
    ToolOrdering::for_object_after(print, o, &support_layers(o), &bands(o), last, false)
}

/// What the layers of all objects need, when they print one after another. The order does not matter yet.
pub(crate) fn before_objects(print: &Print, instances: &[(usize, usize)]) -> Vec<Vec<Vec<usize>>> {
    let layers = |&(o, _): &(usize, usize)| {
        let o = &print.objects[o];
        let order = ToolOrdering::unsorted(print, o, &support_layers(o), &bands(o), None);
        let c = &print.settings.config;
        let expand = |ids: &[u32]| {
            // The result is sorted, and the order counts when there is nothing to expand.
            if !has_any_mixed_filament(&c.filament_is_mixed) {
                return ids.to_vec();
            }
            expand_mixed_filaments(ids, &c.filament_is_mixed, &c.filament_mixed_components)
        };
        order.layers.iter().map(|l| filaments(&expand(&l.extruders))).collect()
    };
    instances.iter().map(layers).collect()
}

/// Decides which nozzle every filament prints with, for objects that print one after another.
/// Returns the plans of the objects if filaments may move to other nozzles.
pub(crate) fn assign_by_object(
    print: &mut Print,
    objects: &[Vec<Vec<usize>>],
    turns: &[(usize, usize)],
) -> Result<BTreeMap<usize, ToolOrdering>> {
    if print.objects.len() > 1 && Rules::before_objects(print)?.moves {
        return plan_by_object(print, turns);
    }
    let groups = match &print.objects[..] {
        [_] => of_object(print, 0, None)?.groups.unwrap_or_default(),
        _ => Rules::before_objects(print)?.group(&objects.concat(), print.settings.config.filament_map_mode)?,
    };
    // The settings already have the choice of the user.
    if groups.map.is_empty() || print.objects.len() > 1 && !automatic(print) {
        print.settings.nozzle_groups = Some(groups);
        return Ok(BTreeMap::new());
    }
    print.settings.assign_nozzles(groups)?;
    Ok(BTreeMap::new())
}
/// Plans the objects one after another. Each begins with the nozzles as the one before leaves them.
fn plan_by_object(print: &mut Print, turns: &[(usize, usize)]) -> Result<BTreeMap<usize, ToolOrdering>> {
    let mut orders: BTreeMap<usize, ToolOrdering> = BTreeMap::new();
    let (mut rows, mut sequences) = (vec![], vec![]);
    let (mut last, mut status) = (None, Status::default());
    let mut before = None;
    for &(o, _) in turns.iter().filter(|t| before.replace(t.0) != Some(t.0)) {
        let order = of_object_after(print, o, (last, status.clone()))?;
        status = order.status.clone();
        last = order.last.or(last);
        rows.extend(order.groups.iter().flat_map(|g| g.layers.iter().cloned()));
        sequences.extend(order.layers.iter().map(|l| filaments(&l.extruders)));
        orders.insert(o, order);
    }
    let groups = NozzleGroups::stitched(&print.settings.config, rows, sequences);
    print.settings.assign_nozzles(groups)?;
    Ok(orders)
}
fn automatic(print: &Print) -> bool {
    (print.settings.config.filament_map_mode as i32) < FilamentMapMode::Manual as i32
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
