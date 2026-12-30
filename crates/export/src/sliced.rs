//! What a project tells about a sliced plate.

use crate::{Export, plate, summary};
use orca_config::enums::{BedType, NozzleVolumeType, PrintSequence};
use orca_config::option::get_at;
use orca_config::{DynamicConfig, nlohmann};
use orca_gcode::thumbnail::{BBoxData, PlateBBoxData};
use orca_geometry::EPSILON;
use orca_model::ObjectId;
use orca_plates::PartPlate;
use orca_project::{Sliced, UsedFilament, UsedNozzle, Warning};
use orca_slicer::print::Print;
use std::collections::BTreeMap;

/// What the slice itself does not tell about a plate.
#[derive(Debug, Default)]
pub struct Options {
    /// The numbers of objects on the plate that were left out.
    pub left_out: Vec<usize>,
    /// Whether to keep the statistics as JSON.
    pub statistics: bool,
    /// `skip_useless_pick` is on and the plate has one object, which then does not count as labeled.
    pub skip_useless_pick: bool,
    /// For each filament the nozzles that cannot print it, one bit each.
    pub limits: Vec<u64>,
}

/// `bed_type_to_gcode_string`
fn bed_name(bed: BedType) -> &'static str {
    match bed {
        BedType::SuperTack => "supertack_plate",
        BedType::Pc => "cool_plate",
        BedType::Pct => "textured_cool_plate",
        BedType::Ep => "eng_plate",
        BedType::Pei => "hot_plate",
        BedType::Pte => "textured_plate",
        _ => "unknown",
    }
}

/// The first layer of everything on a plate.
fn first_layer(print: &Print, sliced: &plate::Plate, plate: &PartPlate, config: &DynamicConfig) -> PlateBBoxData {
    let by_object = plate.get_real_print_seq(config).0 == PrintSequence::ByObject;
    let first = sliced.tools.first;
    let bed = match plate.get_bed_type() {
        BedType::Default => config.enumeration("curr_bed_type").unwrap_or(BedType::Default),
        own => own,
    };
    let id = ObjectId::allocate(print.objects.len());
    let mut objects: Vec<_> = summary::footprints(print, sliced)
        .into_iter()
        .enumerate()
        .map(|(i, f)| BBoxData {
            area: f.area,
            bbox: f.bounds.to_vec(),
            id: (id.0 + i) as i32,
            layer_height: f.layer_height,
            name: f.name,
        })
        .collect();
    if let Some(bounds) = summary::tower_footprint(print, sliced) {
        // The original leaves the area and the height undefined, and always means the plate that is open: the first.
        let name = "wipe_tower".into();
        objects.push(BBoxData { bbox: bounds.to_vec(), id: 1000, name, ..BBoxData::default() });
    }
    // The corners of a turned tower can be the wrong way around, and then it does not count.
    let proper = || objects.iter().map(|o| &o.bbox).filter(|b| b[0] < b[2] && b[1] < b[3]);
    let edge = |i: usize, pick: fn(f64, f64) -> f64| proper().map(|b| b[i]).reduce(pick).unwrap_or_default();
    PlateBBoxData {
        bbox_all: vec![edge(0, f64::min), edge(1, f64::min), edge(2, f64::max), edge(3, f64::max)],
        bbox_objects: objects,
        bed_type: bed_name(bed).into(),
        first_extruder: first.map_or(-1, |f| f as i32),
        is_seq_print: by_object,
        nozzle_diameter: config
            .floats("nozzle_diameter")
            .filter(|d| !d.is_empty())
            .map_or(0.4, |d| *get_at(d, first.map_or(usize::MAX, |f| f as usize)) as f32),
        ..PlateBBoxData::default()
    }
}

/// What a project tells about a plate that has just been sliced.
pub fn describe(
    config: &DynamicConfig,
    print: &Print,
    sliced: &plate::Plate,
    plate: &PartPlate,
    export: Export,
    options: Options,
) -> Sliced {
    let settings = &print.settings;
    let usage = &export.result.filament.usage;
    let groups = settings.nozzle_groups.clone().unwrap_or_default();
    // Extruders with one nozzle tell its exact size.
    let several = settings.config.extruder_max_nozzle_count.iter().any(|n| *n > 1);
    let nozzle = |id: usize| -> Option<UsedNozzle> {
        let own = groups.nozzles.get(id)?;
        let exact = settings.config.nozzle_diameter.get(own.extruder).filter(|_| !several);
        let diameter = exact.copied().unwrap_or(own.diameter);
        Some(UsedNozzle { id, extruder: own.extruder, diameter, volume: own.volume })
    };
    // A filament that moves names all its nozzles, but one diameter and one volume.
    let nozzles_of = |filament: usize| {
        let own: Vec<_> = groups.all_of(filament).into_iter().filter_map(nozzle).collect();
        let mut one = groups.map.get(filament).and_then(|n| nozzle(*n)).or(own.first().cloned())?;
        if several {
            one.diameter = own.iter().map(|n| n.diameter).fold(f64::INFINITY, f64::min);
        }
        if own.iter().any(|n| n.volume != own[0].volume) {
            one.volume = NozzleVolumeType::Hybrid;
        }
        Some((one, own.iter().map(|n| n.id).collect()))
    };
    let used = |(&id, &volume): (&usize, &f64)| {
        let (diameter, density) = (f64::from(usage.diameters[id]), f64::from(usage.densities[id]));
        let area = std::f64::consts::PI * (0.5 * diameter * (0.5 * diameter));
        let some = |of: &BTreeMap<usize, f64>| of.get(&id).is_some_and(|v| *v > EPSILON);
        let standard = UsedNozzle { id: 0, extruder: 0, diameter: 0.4, volume: NozzleVolumeType::Standard };
        let (nozzle, nozzles) = nozzles_of(id).unwrap_or((standard, vec![0]));
        UsedFilament {
            id,
            nozzle,
            nozzles,
            meters: if area < EPSILON { 0. } else { (0.001 * volume / area) as f32 },
            grams: (volume * density * 0.001) as f32,
            for_object: some(&usage.model),
            for_support: some(&usage.support),
        }
    };
    let filaments: Vec<_> = usage.total.iter().map(used).collect();
    let mut first_layer = first_layer(print, sliced, plate, config);
    let colours = config.strings("filament_colour").filter(|c| !c.is_empty());
    first_layer.filament_ids = filaments.iter().map(|f| f.id as i32).collect();
    let colour = |f: &UsedFilament| colours.map_or("#FFFFFF".into(), |c| get_at(c, f.id).clone());
    first_layer.filament_colors = filaments.iter().map(colour).collect();
    let map = &export.filament_map;
    let nozzles: BTreeMap<_, _> =
        groups.used.iter().flat_map(|f| groups.all_of(*f)).filter_map(|n| Some((n, nozzle(n)?))).collect();
    // Without what the start and end code say about it.
    // The original also leaves out filaments that the settings of objects printed in turn do not name.
    let named = usage.total.iter().filter(|(id, _)| sliced.filaments.contains(id));
    let weight = named.map(|(&id, volume)| volume * get_at(&settings.config.filament_density, id) * 0.001);
    let weight = weight.fold(0., |a, b| a + b);
    let warning = |w: &orca_gcode::processor::SliceWarning| Warning {
        message: w.message.into(),
        level: w.level,
        code: w.code.into(),
    };
    Sliced {
        left_out: options.left_out,
        statistics: options.statistics.then(|| export.result.statistics_json()),
        first_layer: if first_layer.is_valid() { nlohmann::to_string(&first_layer) } else { String::new() },
        time: export.result.times[0] as i32,
        weight,
        first_layer_time: export.result.initial_layer_time,
        support_used: settings.support_used,
        objects_labeled: (settings.config.exclude_object || settings.is_bbl_printer) && !options.skip_useless_pick,
        is_bbl_printer: settings.is_bbl_printer,
        limits: options.limits,
        filaments,
        mixed: export.filaments.mixed.iter().copied().collect(),
        warnings: export.result.warnings.iter().map(warning).collect(),
        layers: export.filaments.ranges(),
        changes: export.filaments.changes(map),
        extruders: map.iter().map(|m| (m - 1).max(0)).collect(),
        nozzles: nozzles.into_values().collect(),
        moves: groups.moves,
        gcode: export.gcode.into_bytes(),
    }
}
