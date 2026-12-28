use orca_geometry::Transformation;
use orca_mesh::{IndexedTriangleSet, its_make_cube};
use orca_model::{
    Model, ModelVolumeType,
    custom_gcode::{Item, Type},
};
use std::{
    fmt::Write,
    io::{self, BufRead},
};

fn mesh(s: &mut String, m: IndexedTriangleSet) {
    write!(s, "{} {} ", m.vertices().len(), m.indices().len()).unwrap();
    for v in m.vertices().iter().flatten() {
        write!(s, "{:x} ", v.to_bits()).unwrap()
    }
    for i in m.indices().iter().flatten() {
        write!(s, "{i} ").unwrap()
    }
}
fn replay(row: &str, edit: bool) -> String {
    let mut t = row.split_ascii_whitespace();
    let [n, k, op]: [usize; 3] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let mut s = String::new();
    let mut m = Model::default();
    let base = m.id.0;
    write!(s, "{} ", m.add_material("PLA").id.0 - base).unwrap();
    let o = m.add_object();
    write!(s, "{} ", o.id.0 - base).unwrap();
    let mut number = || t.next().unwrap().parse::<f64>().unwrap();
    let matrix = |read: &mut dyn FnMut() -> f64| Transformation {
        matrix: std::array::from_fn(|_| std::array::from_fn(|_| read())),
    };
    for i in 0..n {
        let kind = if i % 3 == 2 { ModelVolumeType::NegativeVolume } else { ModelVolumeType::ModelPart };
        let v = o.add_volume(its_make_cube(number(), number(), number()), kind);
        write!(s, "{} ", v.id.0 - base).unwrap();
        for x in v.transform.offset() {
            write!(s, "{:x} ", x.to_bits()).unwrap()
        }
        if !edit {
            v.material_id = "PLA".into();
        }
        v.transform = matrix(&mut number);
    }
    for _ in 0..k {
        let inst = o.add_instance(matrix(&mut number));
        write!(s, "{} ", inst.id.0 - base).unwrap();
    }
    for b in [
        o.raw_mesh_bounding_box(),
        o.full_raw_mesh_bounding_box(),
        o.raw_bounding_box().unwrap(),
        o.bounding_box_exact(),
        o.bounding_box_approx(),
    ] {
        for x in b.min.into_iter().chain(b.max) {
            write!(s, "{:x} ", x.to_bits()).unwrap()
        }
    }
    mesh(&mut s, o.mesh());
    if edit {
        use orca_model::ConversionType::*;
        let conversion = [ToInch, FromInch, ToMeter, FromMeter][op % 4];
        let converted = o.convert_units(conversion, if op % 2 == 1 { &[0] } else { &[] }, 0);
        mesh(&mut s, converted.mesh());
        let parts = o.split().unwrap();
        write!(s, "{} ", parts.len()).unwrap();
        for part in parts {
            mesh(&mut s, part.mesh());
        }
    }
    if op == 4 {
        o.merge();
        mesh(&mut s, o.raw_mesh());
    }
    for _ in 0..n + k {
        let print_z = t.next().unwrap().parse().unwrap();
        let kind = [Type::ColorChange, Type::PausePrint, Type::ToolChange, Type::Template, Type::Custom, Type::Unknown]
            [t.next().unwrap().parse::<usize>().unwrap()];
        let extruder = t.next().unwrap().parse().unwrap();
        m.custom_gcode.gcodes.push(Item { print_z, kind, extruder, color: String::new(), extra: String::new() });
    }
    m.custom_gcode.check_mode();
    write!(s, "{} ", m.custom_gcode.mode as u8).unwrap();
    for (z, e) in m.custom_gcode.custom_tool_changes(k) {
        write!(s, "{:x} {e} ", z.to_bits()).unwrap()
    }
    s.push_str("end");
    s
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?, std::env::args().nth(1).is_some()));
    }
    Ok(())
}
#[test]
fn model() {
    let actual = include_str!("../../../oracle/model/cases.txt")
        .lines()
        .map(|r| replay(r, false))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/expected.txt").trim());
    let edited =
        include_str!("../../../oracle/model/cases.txt").lines().map(|r| replay(r, true)).collect::<Vec<_>>().join("\n");
    assert_eq!(edited, include_str!("../../../oracle/model/edited.txt").trim());
}
