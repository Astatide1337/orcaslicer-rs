use orca_config::{DynamicConfig, Value};
use orca_geometry::Transformation;
use orca_model::{Model, ModelVolumeType};
use orca_plates::*;
use std::io::BufRead;

fn layout([mode, side, count, small, avoid, x, y]: [i32; 7]) -> String {
    use orca_arrange::{FanDirection, OrientParams, orient_mesh};
    if mode == -4 {
        let mesh = orca_mesh::IndexedTriangleSet::new(
            vec![[0.; 3], [side as f32, 0., 0.], [0., count as f32, 0.], [x as f32, y as f32, small as f32]],
            vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        )
        .unwrap();
        let fan = match avoid {
            1 => FanDirection::Right,
            2 => FanDirection::Both,
            _ => FanDirection::Left,
        };
        let matrix = orient_mesh(&mesh, OrientParams { parallel: true, fan, ..Default::default() })
            .unwrap()
            .cooling_rotation
            .unwrap()
            .matrix;
        let mut out = vec!["RESULT".to_string()];
        for j in 0..3 {
            out.extend(matrix.map(|r| r[j].to_bits().to_string()));
        }
        return out.join(" ");
    }
    let mut c = DynamicConfig::full_print_config();
    let bed = vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]];
    c.set("printable_area", Value::Points(bed.clone())).unwrap();
    c.set("printable_height", Value::Float(240.)).unwrap();
    let mut list = PartPlateList::new([200., 200., 240.], Shapes { bed, ..Default::default() });
    let mut m = Model::default();
    let mut opts = ArrangeOptions { avoid_extrusion_cali_region: avoid != 0, ..Default::default() };
    let n = count as usize;
    if mode == -2 {
        opts.plate_to_slice = 1;
        opts.repetitions = n;
    } else if mode == -3 {
        list.create_plate(&mut m, false).unwrap();
        opts.assemble = vec![
            AssemblePlate { objects: (0..n).collect(), need_arrange: true, ..Default::default() },
            AssemblePlate { objects: vec![n], ..Default::default() },
        ];
    }
    for j in 0..if mode == -2 { 1 } else { n + 1 } {
        let size = if j == n { small } else { side } as f64;
        let obj = m.add_object();
        obj.name = j.to_string();
        obj.add_volume(orca_mesh::its_make_cube(size, size, 10.), ModelVolumeType::ModelPart);
        let inst = obj.add_instance(Transformation::default());
        if j == n {
            if mode == -3 {
                inst.translate([x.into(), y.into(), 0.]);
            } else {
                inst.printable = false;
            }
        }
    }
    list.reload_all_objects(&m).unwrap();
    let exit = arrange_cli(&mut m, &mut list, &mut c, &opts).err().map_or(0, |e| e.code);
    let mut out = vec!["RESULT".to_string(), exit.to_string(), list.plates.len().to_string()];
    for (j, obj) in m.objects.iter().enumerate() {
        out.push(list.find_instance((j, 0)).map_or(-1, |i| i as i32).to_string());
        out.push(i32::from(list.unprintable.contains(&(j, 0))).to_string());
        out.extend(obj.instances[0].transform.offset().map(|v| v.to_bits().to_string()));
    }
    out.join(" ")
}

fn contours(line: &str) -> String {
    use orca_arrange::{ArrangeParams, ArrangePolygon, Bed, arrange};
    use orca_geometry::{Point, Scale};
    let mut words = line.split_whitespace().skip(1);
    macro_rules! next {
        () => {
            words.next().unwrap().parse().unwrap()
        };
    }
    let nb: usize = next!();
    let count: usize = next!();
    let fixed: usize = next!();
    let p = ArrangeParams {
        is_seq_print: words.next() == Some("1"),
        allow_rotations: words.next() == Some("1"),
        printable_height: next!(),
        clearance_height_to_rod: next!(),
        clearance_height_to_lid: next!(),
        allow_multi_materials_on_same_plate: words.next() == Some("1"),
        ..Default::default()
    };
    let bed = Bed::from_points((0..nb).map(|_| Point::new(next!(), next!())).collect(), Scale::Standard);
    let mut items: Vec<_> = (0..count + fixed)
        .map(|i| {
            let mut a = ArrangePolygon {
                bed_idx: next!(),
                inflation: next!(),
                height: next!(),
                rotation: next!(),
                is_wipe_tower: words.next() == Some("1"),
                first_bed_temp: next!(),
                extrude_ids: vec![next!()],
                is_virt_object: i >= count,
                ..Default::default()
            };
            let n: usize = next!();
            a.poly.contour.points = (0..n).map(|_| Point::new(next!(), next!())).collect();
            a
        })
        .collect();
    let fixed = items.split_off(count);
    arrange(&mut items, &fixed, &bed, &p, &mut ());
    let mut out = "RESULT".to_string();
    for a in items {
        out += &format!(" {} {} {} {}", a.bed_idx, a.translation.x, a.translation.y, a.rotation.to_bits());
    }
    out
}

fn replay(line: &str) -> String {
    if line.starts_with("-5 ") {
        return contours(line);
    }
    let mut v = line.split_whitespace().map(|s| s.parse::<i32>().unwrap());
    let [w, h, seq, exclude, tools, n, rotate] = std::array::from_fn(|_| v.next().unwrap());
    if w < 0 {
        return layout([w, h, seq, exclude, tools, n, rotate]);
    }
    let (w, h) = (w as f64, h as f64);
    let bed = vec![[0., 0.], [w, 0.], [w, h], [0., h]];
    let mut c = DynamicConfig::full_print_config();
    c.set("printable_area", Value::Points(bed.clone())).unwrap();
    c.set("printable_height", Value::Float(240.)).unwrap();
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
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_plates() {
    for (index, line) in include_str!("../../../oracle/arrange/step.txt")
        .lines()
        .chain(include_str!("../../../oracle/arrange/rounding.txt").lines())
        .enumerate()
    {
        let (request, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(request), expected, "request {}: {request}", index + 1);
    }
}
