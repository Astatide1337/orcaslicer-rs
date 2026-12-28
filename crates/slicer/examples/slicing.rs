//! Answers the requests of oracle/slicing/cases.py like the C++ program there.
use orca_config::static_config::{FullPrintConfig, StaticConfig};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, defs};
use orca_geometry::Transformation;
use orca_mesh::IndexedTriangleSet;
use orca_model::{ModelObject, ModelVolumeType};
use orca_slicer::slicing::*;
use serde_json::Value;
use std::fmt::Write;

fn put(out: &mut String, name: &str, values: &[f64]) {
    write!(out, " {name}").unwrap();
    for v in values {
        write!(out, " {:x}", v.to_bits()).unwrap()
    }
}
fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}
fn ints(v: &Value) -> Vec<u32> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()
}

fn answer(line: &str) -> String {
    let r: Value = serde_json::from_str(line).unwrap();
    let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
    for key in FullPrintConfig::keys() {
        config.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
    }
    for (key, value) in r["config"].as_object().unwrap() {
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        config.set_deserialize(key, value.as_str().unwrap(), &mut context).unwrap();
    }
    let mut full = FullPrintConfig::default();
    full.apply(&config).unwrap();

    let mut object = ModelObject::default();
    let vertices = r["vertices"].as_array().unwrap().iter().map(|v| {
        let v = floats(v);
        [v[0] as f32, v[1] as f32, v[2] as f32]
    });
    let faces = r["faces"].as_array().unwrap().iter().map(|f| {
        let f = ints(f);
        [0, 1, 2].map(|i| f[i] as usize)
    });
    object
        .add_volume(IndexedTriangleSet::new(vertices.collect(), faces.collect()).unwrap(), ModelVolumeType::ModelPart);
    let m = floats(&r["matrix"]);
    let matrix = [0, 1, 2].map(|i| m[4 * i..4 * i + 4].try_into().unwrap());
    object.add_instance(Transformation { matrix });
    for range in r["ranges"].as_array().unwrap() {
        let v = floats(range);
        let mut config = DynamicConfig::default();
        config.insert("layer_height", orca_config::Value::Float(v[2]));
        object.layer_config_ranges.insert([v[0], v[1]], config);
    }

    let compensation = r["compensation"].as_f64().unwrap();
    let height = r["height"].as_f64().unwrap();
    let extruders = ints(&r["extruders"]);
    let p = SlicingParameters::from_config(&full.print, &full.object, height, &extruders, [1., 1., compensation]);
    let flags = [
        p.valid,
        p.first_object_layer_bridging,
        p.zero_gap_interface_top,
        p.zero_gap_interface_bottom,
        p.zero_gap_interface_raft,
    ];
    let mut out: String = flags.map(|f| if f { '1' } else { '0' }).iter().collect();
    write!(out, " {} {}", p.base_raft_layers, p.interface_raft_layers).unwrap();
    let values = [
        p.base_raft_layer_height,
        p.interface_raft_layer_height,
        p.contact_raft_layer_height,
        p.layer_height,
        p.min_layer_height,
        p.max_layer_height,
        p.max_support_layer_height,
        p.first_print_layer_height,
        p.first_object_layer_height,
        p.gap_raft_object,
        p.gap_object_support,
        p.gap_support_object,
        p.raft_base_top_z,
        p.raft_interface_top_z,
        p.raft_contact_top_z,
        p.object_print_z_min,
        p.object_print_z_max,
        p.object_print_z_uncompensated_max,
        p.object_shrinkage_compensation_z,
    ];
    put(&mut out, "p", &values);
    put(&mut out, "n", &layer_height_limits(&config, r["nozzle"].as_i64().unwrap() as i32).unwrap());
    let mut profile = layer_height_profile_from_ranges(&p, &object.layer_config_ranges);
    put(&mut out, "ranges", &profile);
    if let Some(quality) = r["quality"].as_f64() {
        profile = layer_height_profile_adaptive(&p, &object, quality as f32);
        put(&mut out, "adaptive", &profile);
    }
    if let Some(smooth) = r["smooth"].as_array() {
        let smoothing =
            Smoothing { radius: smooth[0].as_u64().unwrap() as u32, keep_min: smooth[1].as_bool().unwrap() };
        profile = smooth_height_profile(&profile, &p, smoothing);
        put(&mut out, "smooth", &profile);
    }
    for edit in r["edits"].as_array().unwrap() {
        let e = floats(edit);
        let (z, band) = (e[0], e[2]);
        if !p.first_object_layer_height_fixed() && z - 0.5 * band <= 0. {
            continue;
        }
        use LayerHeightEdit::*;
        let action = [Increase, Decrease, Reduce, Smooth][e[3] as usize];
        adjust_layer_height_profile(&object, &p, &mut profile, z, e[1], band, action);
        put(&mut out, "edit", &profile);
    }
    let layers = generate_object_layers(&p, &profile, r["precise"].as_bool().unwrap());
    put(&mut out, "layers", &layers);
    write!(out, " {}", u8::from(check_object_layers_fixed(&p, &profile))).unwrap();
    let texture = r["texture"].as_array().unwrap();
    let [rows, cols] = [0, 1].map(|i| texture[i].as_u64().unwrap() as usize);
    let mut data = vec![0; rows * cols * 5];
    let cells = layer_height_texture(&p, &layers, &mut data, rows, cols, texture[2].as_bool().unwrap());
    let hash = data.iter().fold(2166136261u32, |h, &b| (h ^ u32::from(b)).wrapping_mul(16777619));
    write!(out, " {cells} {hash:x}").unwrap();
    out
}

fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", answer(&line.unwrap()));
    }
}

#[test]
fn matches_the_reference() {
    let mut lines = include_str!("../tests/slicing.txt").lines();
    while let (Some(request), Some(expected)) = (lines.next(), lines.next()) {
        assert_eq!(answer(request), expected, "{request}");
    }
}
