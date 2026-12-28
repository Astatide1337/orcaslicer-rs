//! Exact replay of oracle/validate/main.cpp.
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule, defs,
    static_config::{FullPrintConfig, StaticConfig},
};
use orca_geometry::{Polygon, Transformation};
use orca_model::{Model, ModelVolumeType};
use orca_slicer::print::{
    Print,
    validate::{Issue, Target},
};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead},
    time::Instant,
};
fn set(c: &mut DynamicConfig, v: &Value) {
    for (k, x) in v.as_object().unwrap() {
        c.set_deserialize(k, x.as_str().unwrap(), &mut SubstitutionContext::new(SubstitutionRule::Disable)).unwrap();
    }
}
fn issue(e: &Issue) -> Value {
    let target = e.object.map(|t| match t {
        Target::Print(i) => json!(["print", i]),
        Target::Model(i) => json!(["model", i]),
        Target::Instance(i, j) => json!(["instance", i, j]),
    });
    json!([e.message, target, e.opt_key, e.kind as u8, e.is_warning, e.params])
}
fn poly(p: &Polygon) -> Vec<[i64; 2]> {
    p.points.iter().map(|p| [p.x, p.y]).collect()
}
fn run(q: Value, ns: &mut u128) -> Value {
    let mut c = DynamicConfig::default();
    for key in FullPrintConfig::keys() {
        c.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
    }
    set(&mut c, &q["config"]);
    let mut model = Model::default();
    for (i, v) in q["objects"].as_array().unwrap().iter().enumerate() {
        let o = model.add_object();
        o.name = format!("part{}", i + 1);
        let [x, y, z] = [0, 1, 2].map(|i: usize| v[i].as_f64().unwrap());
        let mesh = if q["tetra"] == true {
            orca_mesh::IndexedTriangleSet::new(
                vec![[0.; 3], [x as f32, 0., 0.], [0., y as f32, 0.], [0., 0., z as f32]],
                vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
            )
            .unwrap()
        } else {
            orca_mesh::its_make_cube(x, y, z)
        };
        o.add_volume(mesh, ModelVolumeType::ModelPart);
        set(&mut o.config, &v[3]);
        if let Some(profile) = v.get(5) {
            o.layer_height_profile.set(serde_json::from_value(profile.clone()).unwrap())
        }
        if q["enforcer"] == true {
            o.add_volume(orca_mesh::its_make_cube(2., 2., 2.), ModelVolumeType::SupportEnforcer);
        }
        for p in v[4].as_array().unwrap() {
            let p: Vec<f64> = serde_json::from_value(p.clone()).unwrap();
            let (x, y, a) = (p[0], p[1], p[2]);
            let mut t = Transformation::default();
            t.set_rotation([0., 0., a]);
            for (at, v) in p[3..].iter().enumerate() {
                t.matrix[at / 3][at % 3] = *v;
            }
            t.set_offset([x, y, 0.]);
            o.add_instance(t);
        }
    }
    let mut print = Print::default();
    print.settings.is_bbl_printer = q["bbl"].as_bool().unwrap_or(false);
    print.apply(model, c).unwrap();
    print.settings.config.belt_printer = q["belt"] == true;
    let mix = q["mix"] == true;
    let start = Instant::now();
    let v = if mix { print.validate_with_mixed_temperatures(true) } else { print.validate() };
    *ns += start.elapsed().as_nanos();
    json!([
        issue(&v.error.unwrap_or_default()),
        v.warnings.iter().map(issue).collect::<Vec<_>>(),
        v.collisions.iter().map(poly).collect::<Vec<_>>(),
        v.heights.iter().map(|(p, z)| (poly(p), z.to_bits())).collect::<Vec<_>>()
    ])
}
fn main() {
    let mut ns = 0;
    for line in io::stdin().lock().lines() {
        println!("{}", run(serde_json::from_str(&line.unwrap()).unwrap(), &mut ns))
    }
    eprintln!("{ns} ns validate");
}
#[test]
fn reference() {
    for line in include_str!("../../../oracle/validate/fixtures.jsonl").lines() {
        let [q, expected]: [Value; 2] = serde_json::from_str(line).unwrap();
        assert_eq!(run(q, &mut 0), expected)
    }
}
