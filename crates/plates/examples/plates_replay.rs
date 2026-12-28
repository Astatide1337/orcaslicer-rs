use orca_geometry::{BoundingBoxf3, Scale, Transformation};
use orca_mesh::IndexedTriangleSet;
use orca_plates::*;
use std::io::BufRead;
fn replay(line: &str) -> String {
    let mut tokens = line.split_whitespace();
    let mut next = || tokens.next().unwrap().parse::<f64>().unwrap();
    let n = next() as usize;
    let height = next();
    let edge = (next() + 1.) as usize;
    let below = next() != 0.;
    let ignore = next() != 0.;
    let shape = (0..n).map(|_| [next(), next()]).collect::<Vec<_>>();
    let mut areas = Vec::new();
    let mut heights = Vec::new();
    for _ in 0..next() as usize {
        areas.push((0..4).map(|_| [next(), next()]).collect());
        heights.push(next());
    }
    let mut bed = BuildVolume::new(&shape, height, &areas, &heights, Scale::Standard);
    use BedOpenEdge::*;
    bed.set_open_edge([None, Some(MinX), Some(MaxX), Some(MinY), Some(MaxY)].get(edge).copied().flatten());
    let mut b = BoundingBoxf3::default();
    let vertices = (0..4)
        .map(|_| {
            let p = [next() as f32, next() as f32, next() as f32];
            b.merge(p.map(f64::from));
            p
        })
        .collect();
    let m = IndexedTriangleSet::new(vertices, vec![[0, 1, 2], [1, 2, 3], [0, 1, 3], [0, 2, 3]]).unwrap();
    let t = Transformation::default();
    let mut a = vec![];
    let mut c = vec![];
    let mut result = vec![
        bed.kind as i32,
        bed.object_state(&m, t, below, ignore) as i32,
        bed.volume_state_bbox(b, ignore) as i32,
        bed.check_object_state_with_extruder_areas(&m, t, &mut a) as i32,
        bed.check_volume_bbox_state_with_extruder_areas(b, &mut c) as i32,
    ];
    result.extend(a.into_iter().chain(c).map(i32::from));
    let paths = m
        .vertices()
        .iter()
        .enumerate()
        .map(|(j, &position)| PathMove { position, extrude: true, custom: j == 2, width: 0.4, height: 0.2 })
        .collect::<Vec<_>>();
    result.push(bed.all_paths_inside(&paths, b, ignore) as i32);
    let mut model = orca_model::Model::default();
    let o = model.add_object();
    o.add_volume(orca_mesh::its_make_cube(16., 12., 10.), orca_model::ModelVolumeType::ModelPart);
    for (j, p) in m.vertices()[..2].iter().enumerate() {
        let mut t = Transformation { matrix: [[0.8, -0.6, 0., 0.], [0.6, 0.8, 0., 0.], [0., 0., 1., 0.]] };
        t.set_offset(p.map(f64::from));
        o.add_instance(t).printable = j == 0 || below;
    }
    let count = bed.update_print_volume_state(&mut model).unwrap();
    result.push(count as i32);
    let o = &model.objects[0];
    for i in &o.instances {
        result.extend([i.print_volume_state as i32, i.is_printable(o) as i32]);
    }
    result.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ")
}
fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        println!("{}", if std::env::args().nth(1).is_some() { tower(&line) } else { replay(&line) });
    }
}
#[test]
fn reference() {
    for line in include_str!("../../../oracle/plates/cases.txt").lines() {
        let (i, o) = line.split_once('|').unwrap();
        assert_eq!(replay(i), o, "{i}");
    }
}

fn tower(line: &str) -> String {
    use orca_config::{DynamicConfig, Value};
    use orca_geometry::{BoundingBox, Point};
    let v = line.split_whitespace().map(|x| x.parse::<i32>().unwrap()).collect::<Vec<_>>();
    let [n, i, w, h, slots, angle, x, y, width, prime, brim, height] = v[..] else { panic!() };
    let (w, h) = (w as f64, h as f64);
    let s = Shapes { bed: vec![[0., 0.], [w, 0.], [w, h], [0., h]], ..Default::default() };
    let mut list = PartPlateList::new([w, h, 240.], s);
    let mut m = orca_model::Model::default();
    for _ in 1..n {
        list.create_plate(&mut m, false).unwrap();
    }
    let p = &list.plates[i as usize];
    let mut c = DynamicConfig::default();
    for (k, v) in [("wipe_tower_x", x), ("wipe_tower_y", y)] {
        c.set(k, Value::Floats(vec![v as f64])).unwrap()
    }
    for (k, v) in [
        ("wipe_tower_rotation_angle", angle),
        ("prime_tower_width", width),
        ("prime_volume", prime),
        ("prime_tower_brim_width", brim),
    ] {
        c.set(k, Value::Float(v as f64)).unwrap()
    }
    c.set("purge_in_prime_tower", Value::Bool(false)).unwrap();
    let f = orca_wipetower::footprint(
        &c,
        orca_wipetower::resolve_type(&c),
        &(0..slots as u32).collect::<Vec<_>>(),
        0.2,
        height as f64,
    );
    let obs = BoundingBox::new(Point::new(20000000, 20000000), Point::new(85000000, 85000000)).polygon();
    let t = p.place_wipe_tower(&c, f, Some(&[obs])).unwrap();
    let mut out = vec![list.columns().to_string()];
    out.extend(
        [p.origin[0], p.origin[1], t.position[0], t.position[1], t.size[0], t.size[1], t.size[2], t.brim as f64]
            .map(|v| v.to_bits().to_string()),
    );
    out.extend([t.relocation.moved, t.relocation.overlaps_objects].map(|v| (v as u8).to_string()));
    let o = m.add_object();
    let volume = o.add_volume(orca_mesh::its_make_cube(10., 10., 10.), orca_model::ModelVolumeType::ModelPart);
    volume.config.set("extruder", Value::Int(width % 8)).unwrap();
    volume.config.set("top_surface_filament_id", Value::Int(prime % 8)).unwrap();
    let mut tr = Transformation::default();
    tr.set_offset(p.origin);
    o.add_instance(tr).printable = height % 8 != 0;
    for (key, v) in
        [("extruder", height % 8), ("inner_wall_filament_id", w as i32 % 8), ("support_filament", h as i32 % 8)]
    {
        o.config.set(key, Value::Int(v)).unwrap()
    }
    c.set("enable_support", Value::Bool(i % 2 != 0)).unwrap();
    for (key, v) in [
        ("raft_layers", n % 2),
        ("support_interface_filament", width % 6),
        ("outer_wall_filament_id", height % 6),
        ("sparse_infill_filament_id", prime % 6),
    ] {
        c.set(key, Value::Int(v)).unwrap()
    }
    c.set("filament_colour", Value::Strings(vec!["#FFFFFF".into(); slots as usize])).unwrap();
    list.reload_all_objects(&m).unwrap();
    let tools = list.plates[i as usize].get_extruders_under_cli(&m, &c, true, true).unwrap();
    out.push(tools.len().to_string());
    out.extend(tools.iter().map(ToString::to_string));
    for p in t.polygon.points {
        out.extend([p.x.to_string(), p.y.to_string()])
    }
    out.join(" ")
}
#[test]
fn reference_tower() {
    for line in include_str!("../../../oracle/plates/towers.txt").lines() {
        let (i, o) = line.split_once('|').unwrap();
        assert_eq!(tower(i), o, "{i}");
    }
}
