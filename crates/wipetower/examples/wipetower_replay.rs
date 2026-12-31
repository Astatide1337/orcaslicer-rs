use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, enums::PrintSequence};
use orca_geometry::*;
use orca_wipetower::*;
use serde_json::{Value, json};
use std::io::{self, BufRead};
fn bits(x: f32) -> u64 {
    (x as f64).to_bits()
}
fn pos(p: [f32; 2]) -> [u64; 2] {
    p.map(bits)
}
fn change(t: &ToolChangeResult) -> Value {
    let ex: Vec<_> = t.extrusions.iter().map(|e| json!([pos(e.pos), bits(e.width), e.tool])).collect();
    let path = |v: &[[f32; 2]]| v.iter().copied().map(pos).collect::<Vec<_>>();
    let n = &t.nozzle;
    let mut nozzle = vec![json!(n.gcode), json!(path(&n.wipe_path)), json!(n.extruder_change)];
    if let Some(p) = n.positions {
        nozzle.push(json!(p.map(pos)))
    }
    json!([
        bits(t.print_z),
        bits(t.layer_height),
        t.gcode,
        ex,
        pos(t.start),
        pos(t.end),
        bits(t.elapsed),
        t.priming,
        t.tool_change,
        pos(t.change_start),
        path(&t.wipe_path),
        bits(t.purge_volume),
        t.initial_tool,
        t.new_tool,
        t.finish_first,
        t.contact,
        nozzle,
        t.combined_away,
        t.force_travel,
        t.unretract_on_arrival,
        bits(t.extrusion_length())
    ])
}
fn point(v: &Value) -> Point {
    Point::new(v[0].as_i64().unwrap(), v[1].as_i64().unwrap())
}
fn xy(p: Point) -> [i64; 2] {
    [p.x, p.y]
}
fn run(s: &str) -> Value {
    let q: Value = serde_json::from_str(s).unwrap();
    let mut c = DynamicConfig::default();
    for (k, v) in q["config"].as_object().unwrap() {
        c.set_deserialize(k, v.as_str().unwrap(), &mut SubstitutionContext::new(SubstitutionRule::Disable)).unwrap();
    }
    if let Some(v) = q.get("whole") {
        let tools: Vec<usize> = serde_json::from_value(q["tools"].clone()).unwrap();
        let used: Vec<usize> = serde_json::from_value(q["used"].clone()).unwrap();
        let f = |v: &Value| v.as_f64().unwrap() as f32;
        let u = |v: &Value| v.as_u64().unwrap() as usize;
        let layers = v
            .as_array()
            .unwrap()
            .iter()
            .map(|l| PlannedLayer {
                z: f(&l[0]),
                height: f(&l[1]),
                arriving: u(&l[2]),
                changes: l[3]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| PlannedChange {
                        old: u(&x[0]),
                        new: u(&x[1]),
                        wipe: f(&x[2]),
                        wipe_nozzle_change: f(&x[3]),
                        purge: f(&x[4]),
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        let bed = match c.get("printable_area").map(|v| &v.value) {
            Some(orca_config::Value::Points(points)) => {
                vec![Polygon::new(points.iter().map(|p| Point::new_scale(Scale::Standard, p[0], p[1])).collect())]
            }
            _ => vec![],
        };
        let t = build(&TowerRequest {
            layer_configs: &[],
            config: &c,
            scale: if q["large"] == true { Scale::Large } else { Scale::Standard },
            plate: 0,
            origin: [0.; 3],
            first: u(&q["first"]),
            filaments: &tools,
            used: &used,
            prime_height: f(&q["prime_height"]),
            layers: &layers,
            top: q["top"].as_f64().unwrap(),
            reaches_top: q["reaches"] == true,
            layer_height: q["height"].as_f64().unwrap(),
            has_tpu: q["tpu"] == true,
            shared_bed: &bed,
        })
        .unwrap();
        let rows = |r: &Vec<ToolChangeResult>| r.iter().map(change).collect::<Vec<_>>();
        // FNV-1a over the triangles, which would fill the file.
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for v in t.shape.iter().flatten().flatten() {
            hash = (hash ^ f64::from(*v).to_bits()).wrapping_mul(0x100_0000_01b3);
        }
        let shape = (t.shape.len(), hash);
        let walls = t
            .walls
            .iter()
            .map(|(z, paths)| {
                json!([
                    bits(*z),
                    paths.iter().map(|p| p.iter().copied().map(xy).collect::<Vec<_>>()).collect::<Vec<_>>()
                ])
            })
            .collect::<Vec<_>>();
        return json!([
            rows(&t.priming),
            t.layers.iter().map(rows).collect::<Vec<_>>(),
            t.final_purge.as_ref().map(change),
            t.used.into_iter().map(bits).collect::<Vec<_>>(),
            t.changes,
            bits(t.width),
            bits(t.depth),
            bits(t.height),
            bits(t.brim),
            pos(t.rib_offset),
            bits(t.rib_width),
            bits(t.rib_length),
            t.bounds.map(|p| p.map(f64::to_bits)),
            t.footprint.points.into_iter().map(xy).collect::<Vec<_>>(),
            t.depths.into_iter().map(|(z, d)| [bits(z), bits(d)]).collect::<Vec<_>>(),
            walls,
            shape
        ]);
    }
    if let Some(v) = q.get("bambu") {
        let plan: Vec<BambuLayer> = serde_json::from_value(v.clone()).unwrap();
        let b = generate_bambu(&c, Scale::Standard, &plan).unwrap();
        let t = b.result;
        let changes = t.layers.iter().map(|row| row.iter().map(change).collect::<Vec<_>>()).collect::<Vec<_>>();
        let walls = b
            .walls
            .iter()
            .map(|(z, paths)| {
                json!([
                    bits(*z),
                    paths.iter().map(|p| p.iter().copied().map(xy).collect::<Vec<_>>()).collect::<Vec<_>>()
                ])
            })
            .collect::<Vec<_>>();
        return json!([
            changes,
            t.used.into_iter().map(bits).collect::<Vec<_>>(),
            t.count,
            bits(b.width),
            bits(t.depth),
            bits(t.brim),
            bits(t.rib_width),
            bits(t.rib_length),
            walls,
            pos(t.rib_offset)
        ]);
    }
    if let Some(v) = q.get("plan") {
        let plan: Vec<LayerPlan> = serde_json::from_value(v.clone()).unwrap();
        let t = generate(&c, Scale::Standard, &plan).unwrap();
        let changes = t.layers.iter().map(|row| row.iter().map(change).collect::<Vec<_>>()).collect::<Vec<_>>();
        let floats = |v: &[f32]| v.iter().copied().map(bits).collect::<Vec<_>>();
        let pairs = t.depths.iter().map(|&(z, d)| [bits(z), bits(d)]).collect::<Vec<_>>();
        let history = t.history.iter().map(|(z, v)| json!([bits(*z), floats(v)])).collect::<Vec<_>>();
        return json!([
            changes,
            floats(&t.used),
            t.count,
            bits(t.depth),
            bits(t.brim),
            bits(t.rib_width),
            bits(t.rib_length),
            pairs,
            history,
            floats(&compact_z(&t.layers, 0.1)),
            pos(t.rib_offset)
        ]);
    }
    if let Some(v) = q.get("tools") {
        let tools: Vec<usize> = serde_json::from_value(v.clone()).unwrap();
        let p = prime(&c, q["prime_height"].as_f64().unwrap() as f32, &tools).unwrap();
        return json!([
            p.changes.iter().map(change).collect::<Vec<_>>(),
            p.used.iter().copied().map(bits).collect::<Vec<_>>(),
            p.changes.len(),
            bits(p.depth),
            bits(p.brim),
            bits(p.rib_width),
            bits(p.rib_length),
            use_gap_wall(&c),
            wait_for_temp(&c)
        ]);
    }
    let kind = resolve_type(&c);
    let ids: Vec<u32> = serde_json::from_value(q["ids"].clone()).unwrap();
    let f = footprint(&c, kind, &ids, q["layer"].as_f64().unwrap(), q["height"].as_f64().unwrap());
    let sequence = if q["by_object"].as_bool().unwrap() { PrintSequence::ByObject } else { PrintSequence::ByLayer };
    let printed = prime_tower_is_printed(
        &c,
        sequence,
        ids.len(),
        q["instances"].as_u64().unwrap() as usize,
        q["mixed"].as_bool().unwrap(),
    );
    let scale = if q["large"].as_bool().unwrap() { Scale::Large } else { Scale::Standard };
    let body = outline(&c, kind, f, scale);
    let points = body.points.iter().copied().map(xy).collect::<Vec<_>>();
    let obstacles: Vec<_> = q["obstacles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| Polygon::new(row.as_array().unwrap().iter().map(point).collect()))
        .collect();
    let anchor = if f.depth > 0. {
        nearest_clear_anchor(
            BoundingBox::new(Point::new(0, 0), Point::new(120000000, 120000000)),
            &body,
            &obstacles,
            point(&q["target"]),
            scale,
        )
        .map(xy)
    } else {
        None
    };
    let volumes = wipe_volumes(&c).into_iter().flatten().map(|x| (x as f64).to_bits()).collect::<Vec<_>>();
    json!([
        kind as i32,
        printed,
        f.width.to_bits(),
        f.depth.to_bits(),
        f.height.to_bits(),
        f.brim_width.to_bits(),
        points,
        anchor,
        volumes
    ])
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", run(&line.unwrap()))
    }
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference() {
    let mut expected = include_str!("../../../oracle/wipetower/output.txt").lines();
    for case in include_str!("../../../oracle/wipetower/input.txt").lines() {
        assert_eq!(run(case).to_string(), expected.next().unwrap(), "{case}");
    }
    assert_eq!(expected.next(), None)
}
