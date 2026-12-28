use orca_toolorder::{flow::*, *};
use serde_json::{Value, from_value, json};
use std::io::{self, BufRead};
fn run(line: &str) -> Value {
    let q: Value = serde_json::from_str(line).unwrap();
    macro_rules! get {
        ($k:literal) => {
            from_value(q[$k].clone()).unwrap()
        };
    }
    let m: Vec<FlushMatrix> = get!("m");
    let l: Vec<i32> = get!("l");
    let mut r: Vec<i32> = get!("r");
    let caps: Vec<i32> = get!("caps");
    let groups: Vec<(Vec<usize>, i32)> = get!("groups");
    let links = |name: &str| from_value::<Vec<(usize, Vec<usize>)>>(q[name].clone()).unwrap().into_iter().collect();
    let plain = Assignment { left: &l, right: &r, ..Default::default() };
    let matching = Assignment { right_capacity: &caps, exclusions: links("b"), links: Default::default(), ..plain };
    let limited = Assignment { links: links("a"), groups: &groups, exclusions: links("b"), ..matching };
    let mut out = vec![
        json!(limited.solve(None)),
        json!(plain.solve(Some(&m[0]))),
        json!(limited.solve(Some(&m[0]))),
        json!(matching.solve(Some(&m[0]))),
    ];
    let dummy: Vec<usize> = get!("dummy");
    for i in dummy {
        r[i] = -1
    }
    let g: Vec<usize> = get!("g");
    let grouped = Assignment { left: &l, right: &r, links: links("a"), exclusions: links("b"), ..Default::default() };
    for lower in [false, true] {
        out.push(json!(grouped.grouped(&m, &g, lower)))
    }
    let layers: Layers = get!("layers");
    let current: Vec<usize> = get!("current");
    let (path, cost) =
        extruders_order(&m[0], &current, &layers[0], q["start"].as_u64().map(|i| i as usize), get!("forecast"));
    out.push(json!([path, cost.to_bits()]));
    let mut status = Status { extruder: q["ext"].as_u64().map(|i| i as usize), ..Default::default() };
    for (i, v) in q["loaded"].as_array().unwrap().iter().enumerate() {
        if let Some(x) = v.as_u64() {
            status.loaded.insert(i, x as usize);
            status.nozzle.insert(i % 2, i);
        }
    }
    let custom: Layers = get!("custom");
    let seq = Sequence { layers: &layers, custom: &custom, matrices: &m, status: &status };
    let map =
        |name: &str| from_value::<Vec<usize>>(q[name].clone()).unwrap().into_iter().enumerate().collect::<Vec<_>>();
    out.push(json!(seq.minimum_flush(&map("map"))));
    out.push(json!(seq.multi_nozzle(&map("nozzles"), &[0, 1, 0, 1])));
    use orca_toolorder::filament::*;
    let ns: Vec<usize> = get!("nozzles");
    let mut estimate = Estimates::default();
    for row in &layers {
        estimate.add_layer(row.iter().map(|&f| (ns[f] % 2, ns[f])))
    }
    let inventory = nozzle_list(&[(0, 0), (1, 1), (0, 2), (1, 3)]);
    out.push(json!([
        estimate.extruder,
        estimate.nozzle,
        estimate.extruder_filament,
        inventory.into_iter().collect::<Vec<_>>()
    ]));
    let physical: Vec<Set> = get!("physical");
    let geometric: Vec<Set> = get!("geometric");
    let (ok, limits) = unprintable_limits(&physical, &geometric);
    let indices = limit_indices(&physical, &layers[0]).into_iter().map(|(i, v)| (i, v[0])).collect();
    let valid = printable(&geometric, &indices);
    out.push(json!([ok, limits, indices.into_iter().collect::<Vec<_>>(), valid, update_used(&l, &caps, &layers[0])]));
    let ignore = get!("ignore");
    out.push(json!(max_group_size(&[[(4, caps[0])].into(), [(1, *caps.last().unwrap())].into()], ignore)));
    let mut slots = [vec![], vec![]];
    for slot in q["slots"].as_array().unwrap() {
        let s = |i: usize| slot[i].as_str().unwrap();
        slots[slot[0].as_u64().unwrap() as usize].push(Slot {
            color: s(1),
            material: s(2),
            tray: s(3),
            id: s(4),
            support: slot[5].as_bool().unwrap(),
        });
    }
    out.push(Value::Array(
        machine_filaments(&slots, ignore)
            .into_iter()
            .flatten()
            .map(|x| {
                json!([
                    x.extruder,
                    x.filament.color.hex(true),
                    x.filament.material,
                    x.extended,
                    x.id,
                    x.filament.support
                ])
            })
            .collect(),
    ));
    use orca_toolorder::grouping::*;
    let used = used_filaments(&layers);
    let bits: Vec<_> =
        distances(&m, &used, &layers, 0.65).into_iter().flatten().flatten().map(|v| (v as f64).to_bits()).collect();
    out.push(json!(bits));
    let support: Vec<_> = map("map").iter().map(|p| p.1 != 0).collect();
    let expected: Vec<usize> = get!("volume");
    let forbidden: Vec<Set> = (0..l.len())
        .map(|i| [0, 3].into_iter().enumerate().filter_map(|(j, v)| geometric[j].contains(&i).then_some(v)).collect())
        .collect();
    let times: Vec<_> = (0..l.len()).rev().map(|i| (i, vec![m[0][i][0] as f64, m[1][i][0] as f64])).collect();
    let count: usize = get!("count");
    let grouping = Grouping {
        sequence: Sequence {
            layers: &layers,
            custom: &[],
            matrices: &m,
            status: &Status {
                loaded: status.loaded.clone(),
                nozzle: status.loaded.keys().rev().filter(|&&i| i < count).map(|&i| (i % 2, i)).collect(),
                ..Default::default()
            },
        },
        extruders: &[0, 1, 0, 1][..count],
        volumes: &[0, 3, 3, 3][..count],
        expected: &expected,
        forbidden_extruders: &physical,
        forbidden_volumes: &forbidden,
        support_only: &support,
        prefer_support: &[true, false],
        capacity: &[caps[0] as usize, *caps.last().unwrap() as usize],
        master: map("map")[0].1,
        best_fit: ignore,
        gap: 0.15,
        times: ChangeTimes {
            selector_load: 2.3,
            selector_unload: 3.7,
            standard_load: 11.1,
            standard_unload: 9.9,
            preload: vec![true, ignore],
        },
        print_times: &times,
        timed: get!("timed"),
    };
    let result = grouping.solve(Budget::default());
    out.push(json!([result.map, result.flush, result.alternatives, grouping.tpu()]));
    let machine = machine_filaments(&slots, ignore);
    let mut ids = vec![];
    let mut model = vec![];
    let mut colors = vec![];
    for row in q["model"].as_array().unwrap() {
        let color = Color::parse(row[0].as_str().unwrap());
        model.push(Filament {
            color,
            material: row[1].as_str().unwrap().to_owned(),
            support: row[2].as_bool().unwrap(),
        });
        ids.push(row[3].as_str().unwrap().to_owned());
        for slot in machine.iter().flatten() {
            colors.push(color_distance(color, slot.filament.color).to_bits())
        }
    }
    let inventory = Inventory { switcher: get!("switcher"), model: &model, ids: &ids, machine: &machine };
    let selected = grouping.select_for_ams(&result, &inventory, 20.);
    out.push(json!(colors));
    out.push(json!(grouping.match_slots(&inventory).as_deref().unwrap_or(selected)));
    out.push(json!(selected));
    out.push(json!(grouping.plan()));
    let manual: Vec<usize> = get!("map");
    out.push(json!(grouping.manual(&manual, &inventory)));
    if !l.is_empty()
        && let Some(matched) = grouping.match_slots(&inventory)
    {
        out.push(json!(grouping.manual(&matched, &inventory)));
    }
    Value::Array(out)
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", run(&line.unwrap()))
    }
}
#[test]
fn reference() {
    let got = include_str!("../../../oracle/toolorder/input.txt")
        .lines()
        .map(|s| run(s).to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(got + "\n", include_str!("../../../oracle/toolorder/output.txt"));
}
