//! Replay first-layer views exported by oracle/brim.
use orca_brim::*;
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule,
    static_config::{PrintObjectConfig, StaticConfig},
};
use orca_geometry::*;
use orca_model::BrimPoint;
use orca_toolpath::{ExtrusionEntity, ExtrusionRole, Flow};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn n(v: &Value) -> f64 {
    v.as_f64().unwrap()
}
fn point(v: &Value) -> Point {
    Point::new(v[0].as_i64().unwrap(), v[1].as_i64().unwrap())
}
fn polygon(v: &Value) -> Polygon {
    Polygon::new(list(v).iter().map(point).collect())
}
fn areas(v: &Value) -> Vec<ExPolygon> {
    list(v)
        .iter()
        .map(|p| ExPolygon { contour: polygon(&p[0]), holes: list(p)[1..].iter().map(polygon).collect() })
        .collect()
}
fn xy(p: Point) -> [i64; 2] {
    [p.x, p.y]
}
fn ring(p: &Polygon) -> Vec<[i64; 2]> {
    p.points.iter().copied().map(xy).collect()
}
fn paths(entities: &[ExtrusionEntity]) -> Vec<Value> {
    entities
        .iter()
        .map(|e| {
            let ExtrusionEntity::Loop(l) = e else { panic!("expected loop") };
            assert_eq!(l.paths.len(), 1);
            let p = &l.paths[0];
            assert_eq!(p.role, ExtrusionRole::Brim);
            let line = e.as_polyline().unwrap();
            json!([p.mm3_per_mm, p.width, p.height, [line.points.into_iter().map(xy).collect::<Vec<_>>()]])
        })
        .collect()
}
struct Data {
    config: PrintObjectConfig,
    raw: Vec<ExPolygon>,
    regions: Vec<Vec<ExPolygon>>,
    groups: Vec<Vec<ExPolygon>>,
    support: Vec<ExPolygon>,
    fills: Vec<Polygon>,
    shifts: Vec<Point>,
    ears: Vec<BrimPoint>,
}
impl Data {
    fn read(v: &Value) -> Self {
        let mut d = DynamicConfig::default();
        for (k, s) in v["config"].as_object().unwrap() {
            d.set_deserialize(k, s.as_str().unwrap(), &mut SubstitutionContext::new(SubstitutionRule::Disable))
                .unwrap();
        }
        let mut config = PrintObjectConfig::default();
        config.apply(&d).unwrap();
        Self {
            config,
            raw: areas(&v["raw"]),
            regions: list(&v["regions"]).iter().map(areas).collect(),
            groups: list(&v["groups"]).iter().map(areas).collect(),
            support: areas(&v["support"]),
            fills: list(&v["fills"]).iter().map(polygon).collect(),
            shifts: list(&v["shifts"]).iter().map(point).collect(),
            ears: list(&v["ears"])
                .iter()
                .map(|p| BrimPoint { pos: [0, 1, 2].map(|i| n(&p[i]) as f32), head_front_radius: n(&p[3]) as f32 })
                .collect(),
        }
    }
}
fn run(input: &Value, elapsed: &mut Duration) -> Value {
    let f = &input["flow"];
    let flow = Flow {
        width: n(&f[0]) as f32,
        height: n(&f[1]) as f32,
        spacing: n(&f[2]) as f32,
        nozzle_diameter: n(&f[3]) as f32,
        bridge: false,
    };
    let beds = [list(&input["bed"]).iter().map(polygon).collect()];
    let records = list(&input["objects"]);
    let data: Vec<_> = records.iter().map(Data::read).collect();
    let objects: Vec<_> = data
        .iter()
        .zip(records)
        .map(|(d, v)| Object {
            config: &d.config,
            filament: 1,
            groups: d
                .groups
                .iter()
                .enumerate()
                .map(|(i, s)| Group {
                    slices: s,
                    height: n(&v["h"]),
                    thermal_length: v["thermal"][i].as_f64().unwrap_or(200.),
                })
                .collect(),
            raw: &d.raw,
            regions: &d.regions,
            shifts: &d.shifts,
            support: Support { tree: (!d.support.is_empty()).then_some(&d.support), fills: &d.fills, enabled: true },
            ears: &d.ears,
            transform: Transformation::default(),
            center: point(&v["center"]),
            adhesion: 1.,
            max_speed: n(&v["speed"]),
            beds: &beds,
            exclusions: &[],
        })
        .collect();
    let plate = Plate {
        objects: &objects,
        extruders: &[0],
        by_object: false,
        combine: input["combine"].as_bool().unwrap(),
        flow,
        first_height: n(&f[4]),
        scale: Scale::Standard,
        shift: Point::new(Scale::Standard.scaled(input["origin"].as_f64().unwrap_or_default()), 0),
        tower: &[],
    };
    let start = Instant::now();
    let b = make_brim(&plate).unwrap();
    *elapsed += start.elapsed();
    let mut values = vec![json!(b.islands.iter().map(ring).collect::<Vec<_>>())];
    for bounds in b.bounds {
        values.push(json!([xy(bounds.min), xy(bounds.max)]));
    }
    for ((i, j), a) in b.areas {
        values.push(json!([i, j, a.iter().map(|e| e.contours().map(ring).collect::<Vec<_>>()).collect::<Vec<_>>()]));
    }
    for ((i, j), p) in b.by_instance {
        values.push(json!([i, j, paths(&p)]));
    }
    for (i, p) in b.by_object {
        values.push(json!([i, paths(&p)]));
    }
    if input.get("origin").is_some() {
        values.push(json!(
            objects
                .iter()
                .flat_map(|o| o.groups.iter().map(|g| auto_width(g, o.adhesion, o.max_speed, plate.scale).to_bits()))
                .collect::<Vec<_>>()
        ));
    }
    Value::Array(values)
}
fn check(mut lines: impl Iterator<Item = String>) {
    let mut elapsed = Duration::ZERO;
    let mut count = 0;
    let mut failures = 0;
    while let Some(line) = lines.next() {
        let input = serde_json::from_str(&line).unwrap();
        let expected: Value = serde_json::from_str(&lines.next().unwrap()).unwrap();
        let actual = run(&input, &mut elapsed);
        count += 1;
        if expected != actual {
            failures += 1;
            if failures <= 3 {
                let (mut a, mut b) = (&expected, &actual);
                let mut path = vec![];
                while let (Some(x), Some(y)) = (a.as_array(), b.as_array()) {
                    let Some(i) = x.iter().zip(y).position(|(l, r)| l != r) else { break };
                    path.push(i);
                    a = &x[i];
                    b = &y[i];
                }
                eprintln!("plate {count} {path:?} expected {:.100} got {:.100}", a.to_string(), b.to_string());
            }
        }
    }
    eprintln!("Rust make_brim {elapsed:?}, {count} plates, {failures} differences");
    assert!(count > 0 && failures == 0);
}
fn main() {
    check(std::io::stdin().lines().map(Result::unwrap));
}
#[test]
fn reference_plates() {
    check(include_str!("../tests/plates.txt").lines().map(str::to_owned));
}
