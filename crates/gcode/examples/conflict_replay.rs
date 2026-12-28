use orca_gcode::{conflict::*, processor::scan::*};
use orca_geometry::{Line, Point, Scale};
use orca_toolpath::ExtrusionRole::*;
use std::fmt::Write;
fn replay(s: &str) -> String {
    let mut out = String::new();
    let mut lines = s.lines();
    while let Some(n) = lines.next() {
        let mut l = lines.next().unwrap();
        let mut segments = vec![];
        for _ in 0..n.parse().unwrap_or(0) {
            let mut read = || {
                let (a, b) = l.split_once(' ').unwrap();
                l = b;
                a.parse::<i64>().unwrap()
            };
            let line = Line::new(Point::new(read(), read()), Point::new(read(), read()));
            let instance = Some(read() as usize);
            let role = match read() {
                1 => Perimeter,
                2 => ExternalPerimeter,
                14 => SupportMaterial,
                15 => SupportMaterialInterface,
                16 => SupportTransition,
                _ => unreachable!(),
            };
            segments.push(Segment { line, instance, role });
        }
        if let Some((Some(a), Some(b))) = first_intersection(&segments, Scale::Standard) {
            write!(out, "{a} {b}").unwrap();
        } else {
            out.push('-');
        }
        let script = l.replace('|', "\n");
        let z = last_z(&script);
        let mut p = [0.; 3];
        write!(
            out,
            " {} {} {} {:x} ",
            last_filament(&script).map_or(-1, i32::from),
            z.is_some() as u8,
            last_position(&script, &mut p) as u8,
            z.unwrap_or_default().to_bits()
        )
        .unwrap();
        for x in p {
            write!(out, "{:x} ", x.to_bits()).unwrap();
        }
        for b in [false, true] {
            for t in reserved_tags(&script, 3, b) {
                write!(out, "{t}|").unwrap();
            }
        }
        out.push_str("#\n");
    }
    out
}
fn main() {
    print!("{}", replay(&std::io::read_to_string(std::io::stdin()).unwrap()));
}
#[test]
fn conflicts() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/conflict.txt")),
        include_str!("../../../oracle/gcode/conflict.out")
    );
}
