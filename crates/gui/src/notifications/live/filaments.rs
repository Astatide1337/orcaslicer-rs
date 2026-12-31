//! PartPlate.cpp and 3DScene.cpp: filament and printable-area notices before slicing.
use super::*;
use orca_config::{
    bed::bed_exclusion_extruder_for_filament,
    enums::FilamentMapMode,
    flush::has_zero_flush_volume_for_used_filaments,
    mixer::{check_mixed_filament_integrity, check_mixed_filament_type_consistency},
};
use orca_geometry::BoundingBoxf3;
use orca_model::Model;
use orca_plates::{BuildVolumeType, ObjectState};
use std::collections::BTreeSet;

fn slot(id: i32) -> usize {
    id.wrapping_sub(1) as usize
}

pub(super) fn check(scene: &scene::Scene, plate: &PartPlate, bambu: bool, report: &mut Report) {
    let c = &scene.config;
    let Ok(used) = plate.get_extruders(&scene.model, c, true) else { return };
    let types = c.strings("filament_type").unwrap_or_default();
    let mode = plate.get_real_filament_map_mode(c).0;
    let map = plate.get_real_filament_maps(c).0;
    let names: Vec<_> = used.iter().filter_map(|&id| types.get(slot(id)).map(String::as_str)).collect();
    if mode == FilamentMapMode::Manual {
        let printable = c.ints("filament_printable").unwrap_or_default();
        for &id in &used {
            if let Some(((name, &mask), &nozzle)) =
                types.get(slot(id)).zip(printable.get(slot(id))).zip(map.get(slot(id)))
                && mask.checked_shr(slot(nozzle) as u32).is_some_and(|v| v & 1 == 0)
            {
                let template =
                    if nozzle == 1 { "The left nozzle cannot print %s." } else { "The right nozzle cannot print %s." };
                report.error(template.replace("%s", name), if bambu { Action::Regroup } else { Action::None });
                break;
            }
        }
    }
    if (bambu || c.bool("single_extruder_multi_material") == Some(true))
        && has_zero_flush_volume_for_used_filaments(
            c.floats("flush_volumes_matrix").unwrap_or_default(),
            c.floats("flush_multiplier").unwrap_or_default(),
            &used,
        )
    {
        report.issue(Level::Warning, "Partial flushing volume set to 0. Multi-color printing may cause color mixing in models. Please readjust flushing settings.", Action::Flush);
    }
    if names.contains(&"PLA") && names.contains(&"PETG") && c.float("machine_tool_change_time").unwrap_or(0.) <= 0. {
        report.issue(Level::Warning, "PLA and PETG filaments detected in the mixture. Adjust parameters according to the Wiki to ensure print quality.", Action::PlaPetgWiki);
    }
    if names.contains(&"PVA") && names.contains(&"PETG") {
        let first = names.iter().copied().find(|&name| matches!(name, "PVA" | "PETG")).unwrap();
        let second = if first == "PETG" { "PVA" } else { "PETG" };
        report.issue(
            Level::Warning,
            "Mixing %1% with %2% in printing is not recommended.\n".replace("%1%", first).replace("%2%", second),
            Action::None,
        );
    }

    let flags = c.bools("filament_is_mixed").unwrap_or_default();
    if flags.iter().any(|&flag| flag != 0) {
        mixed(scene, plate, flags, report);
    }
    nozzle_areas(&scene.model, plate, c, mode, bambu, report);
}

fn mixed(scene: &scene::Scene, plate: &PartPlate, flags: &[u8], report: &mut Report) {
    let c = &scene.config;
    let components = c.strings("filament_mixed_components").unwrap_or_default();
    let count = c.strings("filament_colour").map_or(flags.len(), <[_]>::len);
    let physical = count.saturating_sub(flags.iter().filter(|&&flag| flag != 0).count());
    let types: Vec<_> = (0..physical)
        .map(|i| {
            let kind = c.get_filament_type(i).0;
            if kind.is_empty() { "PLA".into() } else { kind.into() }
        })
        .collect();
    let bad: BTreeSet<_> = check_mixed_filament_integrity(flags, components, physical)
        .into_iter()
        .chain(check_mixed_filament_type_consistency(flags, components, &types))
        .collect();
    let mut warn = false;
    for (oi, object) in scene.model.objects.iter().enumerate() {
        let object_slot = slot(object.config.int("extruder").unwrap_or(1));
        let mixed = |i| flags.get(i).is_some_and(|&flag| flag != 0);
        if object.instances.iter().enumerate().any(|(ii, _)| plate.contain_instance_totally((oi, ii))) {
            warn |= mixed(object_slot)
                || object.volumes.iter().any(|v| mixed(v.config.int("extruder").map_or(object_slot, slot)));
        }
        if plate.contain_instance_totally((oi, 0)) {
            report.broken_mix |= bad.contains(&object_slot)
                || object.volumes.iter().any(|v| {
                    bad.contains(&v.config.int("extruder").map_or(object_slot, slot))
                        || v.is_model_part()
                            && v.get_extruders_from_multi_material_painting().iter().any(|i| bad.contains(i))
                });
        }
    }
    if warn && c.floats("nozzle_diameter").unwrap_or_default().len() <= 1 {
        report.issue(Level::Warning, "Printing mixed-color filament on a single-extruder printer requires frequent filament changes and flushing, which may significantly increase waste and the risk of nozzle / waste-chute clogging.", Action::None);
    }
}

fn nozzle_areas(
    model: &Model,
    plate: &PartPlate,
    c: &DynamicConfig,
    mode: FilamentMapMode,
    bambu: bool,
    report: &mut Report,
) {
    let volume = &plate.volume;
    let heads = volume.extruders.len();
    if heads < 2 {
        return;
    }
    let mut unavailable = vec![BTreeSet::new(); heads];
    let mut objects = Vec::new();
    for (oi, object) in model.objects.iter().enumerate().filter(|(_, object)| object.printable) {
        for instance in object.instances.iter().filter(|i| i.printable) {
            for part in object.volumes.iter().filter(|p| p.is_model_part()) {
                let Ok(hull) = part.convex_hull() else { continue };
                let place = instance.transform.compose(part.transform);
                let mut mask = vec![];
                let state = if volume.kind == BuildVolumeType::Rectangle {
                    let mut bounds = BoundingBoxf3::default();
                    hull.vertices().iter().for_each(|p| bounds.merge(place.transform_point(p.map(f64::from))));
                    if volume.volume_state_bbox(bounds, true) != ObjectState::Inside {
                        continue;
                    }
                    volume.check_volume_bbox_state_with_extruder_areas(bounds, &mut mask)
                } else {
                    if volume.object_state(&hull, place, true, true) != ObjectState::Inside {
                        continue;
                    }
                    volume.check_object_state_with_extruder_areas(&hull, place, &mut mask)
                };
                if state != ObjectState::Limited {
                    continue;
                }
                let ids = c.expand_mixed_filament_ids(&part.get_extruders(&object.config));
                for (head, _) in mask.into_iter().enumerate().filter(|&(_, fits)| !fits) {
                    unavailable[head].extend(ids.iter().copied());
                    objects.extend(ids.iter().map(|&id| (oi, head, id)));
                }
            }
        }
    }
    let mut incompatible = vec![BTreeSet::new(); heads];
    let map = plate.get_real_filament_maps(c).0;
    if bambu && mode < FilamentMapMode::Manual {
        for (oi, _, id) in objects {
            if unavailable.iter().all(|ids| ids.contains(&id)) {
                incompatible.iter_mut().take(2).for_each(|bucket| {
                    bucket.insert(oi);
                });
            }
        }
    } else {
        for (oi, head, id) in objects {
            let assigned = if bambu {
                map.get(slot(id)).copied().map(slot)
            } else {
                bed_exclusion_extruder_for_filament(slot(id), map, mode, false, true, heads)
            };
            if assigned == Some(head) {
                incompatible[head].insert(oi);
            }
        }
    }
    for (head, list) in incompatible.iter().take(2).enumerate().filter(|(_, list)| !list.is_empty()) {
        report.error(nozzle_message(model, plate, head, list), if bambu { Action::Regroup } else { Action::None });
    }
    if incompatible[..2].iter().all(BTreeSet::is_empty) && incompatible[2..].iter().any(|items| !items.is_empty()) {
        report.error("The position or size of some models exceeds the assigned extruder's printable range. Please check and adjust the part's position or size to fit the printable range.", if bambu { Action::Regroup } else { Action::None });
    }
}

fn nozzle_message(model: &Model, plate: &PartPlate, head: usize, list: &BTreeSet<usize>) -> String {
    let (side, coords) = if head == 0 {
        ("left nozzle", "Left nozzle: X:%1%-%2%, Y:%3%-%4%, Z:%5%-%6%\n")
    } else {
        ("right nozzle", "Right nozzle: X:%1%-%2%, Y:%3%-%4%, Z:%5%-%6%")
    };
    let mut message = if list.len() == 1 {
        "The position or size of the model %s exceeds the %s's printable range."
            .replacen("%s", &model.objects[*list.first().unwrap()].name, 1)
            .replacen("%s", side, 1)
    } else {
        "The position or size of some models exceeds the %s's printable range.".replace("%s", side)
    };
    message.push_str(" Please check and adjust the part's position or size to fit the printable range:\n");
    let volume = &plate.volume.extruders[head];
    let [[xmin, ymin], [xmax, ymax]] = match volume.shape.as_slice() {
        [min, _, max, _] => [*min, *max].map(|[x, y]| [x - plate.origin[0], y - plate.origin[1]]),
        _ => [[0.; 2]; 2],
    };
    message
        + &[xmin, xmax, ymin, ymax, 0., volume.bbox.max[2]]
            .into_iter()
            .enumerate()
            .fold(coords.to_owned(), |s, (i, value)| s.replace(&format!("%{}%", i + 1), &range_number(value)))
}

fn range_number(value: f64) -> String {
    let value = value as f32;
    let digits = usize::from((value * 10.) as i32 % 10 != 0);
    format!("{value:.digits$}")
}
