use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule,
    static_config::{PrintConfig, StaticConfig},
};
use orca_model::custom_gcode::{Info, Item, Mode, Type};
use orca_slicer::print::grouping::Rules;
use orca_slicer::print::tool_ordering::*;
use orca_toolpath::ExtrusionRole;
use serde_json::{Value, json};
use std::io::{self, BufRead};
fn run(s: &str) -> Value {
    let q: Value = serde_json::from_str(s).unwrap();
    let mut c = DynamicConfig::default();
    if q.get("cube").is_some() {
        use orca_config::{defs, static_config::FullPrintConfig};
        for key in FullPrintConfig::keys() {
            c.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
        }
    }
    for (k, v) in q["config"].as_object().unwrap() {
        c.set_deserialize(k, v.as_str().unwrap(), &mut SubstitutionContext::new(SubstitutionRule::Disable)).unwrap();
    }
    if let Some(dims) = q.get("cube") {
        use orca_model::{Model, ModelVolumeType};
        use orca_slicer::print::Print;
        let mut model = Model::default();
        let object = model.add_object();
        let [x, y, z]: [f64; 3] = serde_json::from_value(dims.clone()).unwrap();
        object.add_volume(orca_mesh::its_make_cube(x, y, z), ModelVolumeType::ModelPart);
        for _ in 0..q["copies"].as_u64().unwrap_or(1) {
            object.add_instance(Default::default());
        }
        let mut print = Print::default();
        print.apply(model, c).unwrap();
        for o in &mut print.objects {
            o.slice(&print.settings).unwrap();
            o.make_perimeters(&print.settings, 1000).unwrap();
        }
        if let Some(wipe) = q.get("wipe") {
            let mut rows = vec![];
            let o = &print.objects[0];
            let changes: Vec<(u32, u32, f32)> = serde_json::from_value(wipe.clone()).unwrap();
            for l in &o.layers {
                let mut lt = LayerTools::new(l.print_z);
                lt.extruders = serde_json::from_value(q["tools"].clone()).unwrap();
                lt.cleans = true;
                let mut w = WipingExtrusions::default();
                let volumes = changes
                    .iter()
                    .map(|&(a, b, v)| (w.mark(&print, &lt, &Default::default(), a, b, v) as f64).to_bits())
                    .collect::<Vec<_>>();
                if q["ensure"].as_bool().unwrap() {
                    w.ensure_order(&print, &lt)
                }
                let mut assignments = vec![];
                for (region, lr) in l.regions.iter().enumerate() {
                    for (perimeter, group) in [(false, &lr.fills), (true, &lr.perimeters)] {
                        for entity in 0..group.entities.len() {
                            assignments.push(json!(w.overrides(
                                WipeEntity { object: 0, region, perimeter, entity },
                                0,
                                o.instances.len()
                            )))
                        }
                    }
                }
                rows.push(json!([volumes, assignments, w.any()]));
            }
            return json!(rows);
        }
        let first = q["first"].as_u64().map(|x| x as u32).filter(|&x| x != u32::MAX);
        let prime = q["prime"].as_bool().unwrap();
        let support: Vec<SupportLayer> = q["support"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                let (body, interface) = (v[1].as_bool().unwrap(), v[2].as_bool().unwrap());
                let role = match (body, interface) {
                    (true, true) => ExtrusionRole::Mixed,
                    (true, false) => ExtrusionRole::SupportMaterial,
                    (false, true) => ExtrusionRole::SupportMaterialInterface,
                    (false, false) => ExtrusionRole::None,
                };
                SupportLayer { print_z: v[0].as_f64().unwrap(), body, interface, role }
            })
            .collect();
        let mut bands = BeltBrim::default();
        if let Some(v) = q.get("belt") {
            print.settings.config.belt_printer = true;
            bands.prologue = serde_json::from_value(v.clone()).unwrap();
            bands.coincident.push(0);
        }
        let order = if q["sequential"] == true {
            ToolOrdering::for_object_with_bands(&print, &print.objects[0], &support, &bands, first, prime)
        } else {
            ToolOrdering::for_print_with_bands(&print, &[support], &[bands], first, prime)
        }
        .unwrap();
        let layers = order
            .layers
            .iter()
            .map(|l| {
                let mut row = json!([
                    l.print_z.to_bits(),
                    l.extruders,
                    l.has_object,
                    l.has_skirt,
                    l.has_wipe_tower,
                    l.wipe_tower_partitions
                ]);
                if q.get("support").is_some() {
                    row.as_array_mut().unwrap().push(json!(l.has_support))
                }
                row
            })
            .collect::<Vec<_>>();
        return json!([layers, order.first.unwrap_or(u32::MAX), order.last.unwrap_or(u32::MAX), order.all]);
    }
    let mut config = PrintConfig::default();
    config.apply(&c).unwrap();
    let layers: Vec<(f64, bool, bool, Vec<u32>)> = serde_json::from_value(q["layers"].clone()).unwrap();
    let mut o = ToolOrdering::new(layers.iter().map(|l| l.0).collect());
    for (z, obj, support, ids) in layers {
        let i = o.layer_index(z).unwrap();
        let l = &mut o.layers[i];
        l.has_object |= obj;
        l.has_support |= support;
        l.extruders.extend(ids);
        l.extruders.sort_unstable();
        l.extruders.dedup();
    }
    let first = q["first"].as_u64().map(|x| x as u32).filter(|&x| x != u32::MAX);
    let order: Vec<u32> = q.get("order").map(|x| serde_json::from_value(x.clone()).unwrap()).unwrap_or_default();
    o.resolve(&config, first, &order);
    o.resolve_mixed(&config);
    let bottom = q["bottom"].as_f64().unwrap();
    let max = q["max"].as_f64().unwrap();
    if let Some(flag) = q["reorder"].as_bool() {
        o.reorder(&config, &Rules::of_config(&config, q["bambu"] == true), flag).unwrap()
    }
    o.enforce_mixed_order();
    o.fill_wipe_tower_partitions(&config, bottom, max);
    let inserted = o.insert_wipe_tower_extruder(&config);
    if inserted {
        if let Some(flag) = q["reorder"].as_bool() {
            o.reorder(&config, &Rules::of_config(&config, q["bambu"] == true), flag).unwrap()
        }
        o.enforce_mixed_order();
        o.fill_wipe_tower_partitions(&config, bottom, max)
    }
    o.mark_skirt_layers(max);
    o.statistics(q["prime"].as_bool().unwrap());
    let ticks: Vec<(f64, usize, u32)> = serde_json::from_value(q["ticks"].clone()).unwrap();
    let info = Info {
        mode: [Mode::Undef, Mode::SingleExtruder, Mode::MultiAsSingle, Mode::MultiExtruder]
            [q["mode"].as_u64().unwrap() as usize],
        gcodes: ticks
            .into_iter()
            .map(|(print_z, t, extruder)| Item {
                print_z,
                extruder,
                kind: [
                    Type::ColorChange,
                    Type::PausePrint,
                    Type::ToolChange,
                    Type::Template,
                    Type::Custom,
                    Type::Unknown,
                ][t],
                color: String::new(),
                extra: String::new(),
            })
            .collect(),
    };
    o.assign_custom_gcodes(&info, config.filament_diameter.len(), false);
    // The original writes what it planned into its settings.
    let mut assigned = config.clone();
    if !o.filament_map.is_empty() {
        assigned.filament_map.clone_from(&o.filament_map);
    }
    let init = o.initial_filaments(&assigned);
    let stats = &o.single_stats;
    let rows = o
        .layers
        .iter()
        .map(|l| {
            json!([
                l.print_z.to_bits(),
                l.extruders,
                l.has_object,
                l.has_support,
                l.has_skirt,
                l.has_wipe_tower,
                l.wipe_tower_partitions,
                l.wipe_tower_layer_height.to_bits(),
                l.wipe_tower_print_z.to_bits(),
                l.wipe_tower_layer_ends,
                l.custom_gcode.map_or(-1, |i| i as i32),
                l.extruders.iter().map(|&id| o.is_last_extrusion_layer(l.print_z, id)).collect::<Vec<_>>(),
                l.resolution.iter().collect::<Vec<_>>(),
                l.groups
                    .iter()
                    .map(|g| json!([
                        g.slot,
                        g.components,
                        g.heights.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                        g.height.to_bits(),
                        g.gradient,
                        g.first_index
                    ]))
                    .collect::<Vec<_>>()
            ])
        })
        .collect::<Vec<_>>();
    let mut result = json!([
        rows,
        inserted,
        o.first.unwrap_or(u32::MAX),
        o.last.unwrap_or(u32::MAX),
        o.all,
        o.most_used_extruder(&assigned),
        (o.max_additional_fan(&config) as f64).to_bits(),
        parse_cyclic_order(q["cycle"].as_str().unwrap(), config.filament_diameter.len()),
        o.used_mixed,
        [init.complete, init.first, init.non_support, init.initial],
        [stats.changes, stats.flushes, stats.weight]
    ]);
    if q["bambu"] == true {
        let s = &o.current_stats;
        result.as_array_mut().unwrap().push(json!([
            if o.filament_map.is_empty() { &config.filament_map } else { &o.filament_map },
            s.changes,
            s.flushes,
            s.weight
        ]))
    }
    result
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", run(&line.unwrap()))
    }
}
#[test]
fn reference() {
    let mut expected = include_str!("../../../oracle/toolordering/output.txt").lines();
    for case in include_str!("../../../oracle/toolordering/input.txt").lines() {
        assert_eq!(run(case).to_string(), expected.next().unwrap(), "{case}");
    }
    assert_eq!(expected.next(), None)
}
