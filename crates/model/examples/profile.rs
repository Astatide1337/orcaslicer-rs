use orca_config::{DynamicConfig, Value};
use orca_geometry::Transformation;
use orca_model::{BrimPoint, ModelObject};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: i32 = t.next().unwrap().parse().unwrap();
    let mut o = ModelObject::default();
    let p = &mut o.layer_height_profile;
    let mut q = ModelObject::default().layer_height_profile;
    let mut s = format!("{} {} ", p.id.0 - o.id.0, p.timestamp_matches(&q) as u8);
    let mut data = Vec::new();
    for i in 0..n {
        let range: [f64; 2] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
        data.extend(range);
        let mut c = DynamicConfig::default();
        c.insert("extruder", Value::Int(i));
        o.layer_config_ranges.insert(range, c);
    }
    p.set(data.clone());
    q.assign(p);
    p.set(data);
    write!(s, "{} ", p.timestamp_matches(&q) as u8).unwrap();
    p.clear();
    write!(s, "{} ", p.timestamp_matches(&q) as u8).unwrap();
    p.assign(&q);
    for v in p.get() {
        write!(s, "{:x} ", v.to_bits()).unwrap();
    }
    for (r, c) in o.layer_config_ranges.iter() {
        for x in r {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        write!(s, "{} ", c.int("extruder").unwrap()).unwrap();
    }
    let [x, y, z, r, d]: [f32; 5] = std::array::from_fn(|_| t.next().unwrap().parse().unwrap());
    let mut pt = BrimPoint { pos: [x, y, z], head_front_radius: r };
    write!(s, "{} ", (pt == BrimPoint { head_front_radius: r + d, ..pt }) as u8).unwrap();
    pt.set_transform(Transformation {
        matrix: std::array::from_fn(|_| std::array::from_fn(|_| t.next().unwrap().parse().unwrap())),
    });
    for x in pt.pos {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    s + "end"
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn profile() {
    let actual = include_str!("../../../oracle/model/profile.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/model/profile_expected.txt").trim());
}
