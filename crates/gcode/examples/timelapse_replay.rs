use orca_config::{
    enums::{PrintSequence, TimelapseType},
    static_config::PrintConfig,
};
use orca_gcode::timelapse::{Context, Object, TimelapsePosPicker, pick_candidate};
use orca_geometry::*;
use std::fmt::Write;
fn replay(s: &str) -> String {
    let mut values = s.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let mut out = String::new();
    let bed = BoundingBox::new(Point::default(), Point::new(256000000, 256000000)).polygon();
    while let Some(x) = values.next() {
        let mut next = || values.next().unwrap();
        let from = Point::new(x, next());
        let far = Point::new(next(), next());
        let flags = next();
        let mut objects = vec![];
        let mut avoid = Vec::new();
        let mut block = Vec::new();
        for i in (0..next()).rev() {
            let a = Point::new(next(), next());
            let size = Point::new(next(), next());
            let p = BoundingBox::new(a, a + size).polygon();
            if i % 2 != 0 {
                block.push(p.clone());
            }
            let mm = |v: i64| (v / 1000000) as f64;
            let b = BoundingBoxf3::new(
                [mm(a.x), mm(a.y), 0.],
                [mm(a.x) + mm(size.x), mm(a.y) + mm(size.y), (5 + i * 9) as f64],
            );
            objects.push(Object { instances: vec![b], raft_height: 0. });
            avoid.push(p);
        }
        let area = opening_ex(&diff_ex(&bed, &union(&avoid)), 5000000., Join::MITER);
        let p = pick_candidate(
            from,
            &area,
            &union_ex(&block),
            flags & 2 != 0,
            (flags & 1 != 0).then_some(far),
            Scale::Standard,
        );
        let by_object = flags & 2 != 0;
        let config = PrintConfig {
            printable_area: vec![[0., 0.], [256., 0.], [256., 256.], [0., 256.]],
            extruder_clearance_height_to_rod: 35.,
            extruder_clearance_radius: 21.5,
            print_sequence: if by_object { PrintSequence::ByObject } else { PrintSequence::ByLayer },
            timelapse_type: if x < 50000000 { TimelapseType::Smooth } else { TimelapseType::Traditional },
            ..PrintConfig::default()
        };
        let mut picker =
            TimelapsePosPicker::new(&config, Scale::Standard, Point::default(), &objects, &[], &Polygon::default());
        let ids: Vec<_> = (0..objects.len()).collect();
        let ctx = Context {
            position: from,
            print_z: 0.2 + (from.y.abs() % 25) as f64,
            layer_object: objects.len() - 1,
            picture_tool: 0,
            current_tool: 0,
            printed: by_object.then_some(&ids),
            farthest: (flags & 1 != 0).then_some(far),
        };
        let q = picker.pick(&ctx);
        writeln!(out, "{} {} {} {} {}", p.x, p.y, q.x, q.y, u8::from(picker.clear_to_x0(&ctx))).unwrap();
    }
    out
}
fn main() {
    print!("{}", replay(&std::io::read_to_string(std::io::stdin()).unwrap()));
}
#[test]
fn timelapses() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/timelapse.txt")),
        include_str!("../../../oracle/gcode/timelapse.out")
    );
}
