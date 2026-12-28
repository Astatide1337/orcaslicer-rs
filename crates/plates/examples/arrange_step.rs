use orca_config::{DynamicConfig, Value};
use orca_geometry::Transformation;
use orca_model::{Model, ModelVolumeType};
use orca_plates::*;
use std::io::BufRead;

fn replay(line: &str) -> String {
    let mut v = line.split_whitespace().map(|s| s.parse::<i32>().unwrap());
    let [w, h, seq, exclude, tools, n, rotate] = std::array::from_fn(|_| v.next().unwrap());
    let (w, h) = (w as f64, h as f64);
    let bed = vec![[0., 0.], [w, 0.], [w, h], [0., h]];
    let mut c = DynamicConfig::full_print_config();
    c.set("printable_area", Value::Points(bed.clone())).unwrap();
    c.set("filament_colour", Value::Strings(vec!["#FFFFFF".into(); tools as usize])).unwrap();
    c.set("print_sequence", Value::Enum(seq)).unwrap();
    c.set("purge_in_prime_tower", Value::Bool(false)).unwrap();
    for (k, x) in [
        ("prime_tower_width", 30.),
        ("prime_tower_brim_width", 3.),
        ("layer_height", 0.2),
        ("extruder_clearance_height_to_rod", 25.),
        ("extruder_clearance_height_to_lid", 80.),
        ("extruder_clearance_radius", 30.),
        ("nozzle_height", 3.),
    ] {
        c.set(k, Value::Float(x)).unwrap();
    }
    c.set("wipe_tower_x", Value::Floats(vec![120.])).unwrap();
    c.set("wipe_tower_y", Value::Floats(vec![135.])).unwrap();
    let excluded =
        if exclude > 0 { vec![[0., 0.], [exclude as f64, 0.], [exclude as f64, 20.], [0., 20.]] } else { vec![] };
    let mut list = PartPlateList::new([w, h, 240.], Shapes { bed, excluded, ..Default::default() });
    let mut m = Model::default();
    for j in 0..n {
        let [x, y, z, copies] = std::array::from_fn(|_| v.next().unwrap());
        let obj = m.add_object();
        obj.name = j.to_string();
        obj.add_volume(orca_mesh::its_make_cube(x.into(), y.into(), z.into()), ModelVolumeType::ModelPart);
        obj.config.set("extruder", Value::Int(j % tools + 1)).unwrap();
        for _ in 0..copies {
            obj.add_instance(Transformation::default());
        }
    }
    list.reload_all_objects(&m).unwrap();
    let opts = ArrangeOptions {
        plate_to_slice: 1,
        allow_rotations: rotate != 0,
        align_to_y_axis: Some(false),
        ..Default::default()
    };
    let exit = arrange_cli(&mut m, &mut list, &mut c, &opts).err().map_or(0, |e| e.code);
    let mut out = vec!["RESULT".to_string(), exit.to_string()];
    for key in ["wipe_tower_x", "wipe_tower_y"] {
        out.push(c.floats(key).unwrap()[0].to_bits().to_string());
    }
    for obj in m.objects {
        out.push(obj.name);
        for inst in obj.instances {
            let [x, y, _] = inst.transform.offset();
            let z = inst.transform.decompose().unwrap().angles()[2];
            out.extend([x, y, z].map(|v| v.to_bits().to_string()));
        }
    }
    out.join(" ")
}
fn main() {
    for line in std::io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}

#[test]
fn reference_plates() {
    for (index, line) in include_str!("../../../oracle/arrange/step.txt").lines().enumerate() {
        let (request, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(request), expected, "request {}: {request}", index + 1);
    }
}
