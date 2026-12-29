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

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, enums::NozzleVolumeType, option::Value};
    use orca_mesh::its_make_cube;
    use orca_model::{Model, ModelVolumeType};

    // OrcaSlicer v2.5.5, test_toolordering_nozzle_group.cpp:975.
    #[test]
    fn sequential_selector_publishes_a_stitched_plan_and_caches_the_orders() {
        let mut config = DynamicConfig::full_print_config();
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        for (key, value) in [
            ("nozzle_diameter", "0.4,0.4"),
            ("extruder_nozzle_stats", "Standard#1;Standard#1|High Flow#2"),
            ("extruder_type", "Direct Drive,Direct Drive"),
            ("nozzle_volume_type", "Standard,Standard"),
            (
                "extruder_variant_list",
                "Direct Drive Standard,Direct Drive High Flow;Direct Drive Standard,Direct Drive High Flow",
            ),
            ("print_extruder_id", "1,1,2,2"),
            (
                "print_extruder_variant",
                "Direct Drive Standard;Direct Drive High Flow;Direct Drive Standard;Direct Drive High Flow",
            ),
            ("filament_diameter", "1.75,1.75"),
            ("filament_colour", "#FF0000;#00FF00"),
            ("filament_map", "1,2"),
            ("enable_filament_dynamic_map", "1"),
            ("filament_map_mode", "Auto For Flush"),
            ("print_sequence", "by object"),
            ("flush_multiplier", "1,1"),
        ] {
            config.set_deserialize(key, value, &mut context).unwrap();
        }
        assert!(context.unrecognized_keys.is_empty());
        config.insert("filament_volume_map", Value::Ints(vec![NozzleVolumeType::Standard as i32; 2]));
        config.insert("flush_volumes_matrix", Value::Floats(vec![140.; 8]));

        let mut model = Model::default();
        for (i, (name, x)) in [("cube_a", 70.), ("cube_b", 150.)].into_iter().enumerate() {
            let object = model.add_object();
            object.name = name.into();
            object.add_volume(its_make_cube(20., 20., 20.), ModelVolumeType::ModelPart);
            object.add_instance(Default::default()).transform.set_offset([x, 100., 0.]);
            if i == 1 {
                object.config.insert("extruder", Value::Int(2));
            }
        }
        let mut print = Print::default();
        print.apply(model, config).unwrap();
        assert_eq!(print.objects.len(), 2);
        let plate = crate::plate::process_valid(&mut print, 0).unwrap();
        let group = print.settings.nozzle_groups.as_ref().expect("stitched nozzle plan");
        assert_eq!(plate.orders.len(), 2);
        assert!(!group.layers.is_empty());
        let c = &print.settings.config;
        assert_eq!(c.filament_map, group.extruders());
        assert_eq!(c.filament_self_index.len(), c.filament_extruder_variant.len());
        assert!(c.filament_self_index.len() >= c.filament_map.len());
        let result = crate::export(&print, &plate, 0).unwrap();
        assert!(result.gcode.contains("\nT0") && result.gcode.contains("\nT1"));
    }
}
