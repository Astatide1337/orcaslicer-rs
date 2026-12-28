use orca_gcode::timelapse::pick_candidate;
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
        let mut avoid = Vec::new();
        let mut block = Vec::new();
        for i in (0..next()).rev() {
            let a = Point::new(next(), next());
            let p = BoundingBox::new(a, a + Point::new(next(), next())).polygon();
            if i % 2 != 0 {
                block.push(p.clone());
            }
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
        writeln!(out, "{} {}", p.x, p.y).unwrap();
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
