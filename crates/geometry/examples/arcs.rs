use orca_geometry::{Point, Scale, arc_fitting, arc_fitting_and_simplify};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: usize = t.next().unwrap().parse().unwrap();
    let tol = t.next().unwrap().parse().unwrap();
    let mut number = || t.next().unwrap().parse().unwrap();
    let mut pts: Vec<_> = (0..n).map(|_| Point::new(number(), number())).collect();
    let mut s = String::new();
    let [start, end] = [pts[0], pts[n - 1]].map(|p| [p.x as f32, p.y as f32]);
    let r = orca_geometry::arc_radius(start, end) * if n % 2 == 1 { 0.75 } else { -1.25 };
    let ccw = !n.is_multiple_of(3);
    let center = orca_geometry::arc_center(start, end, r, ccw);
    for x in [center[0], center[1], orca_geometry::arc_length(start, end, center, ccw)] {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    write!(s, "{} ", orca_geometry::arc_discretization_steps(r.abs() as f64, std::f64::consts::TAU, tol + 1.)).unwrap();
    for simplify in [false, true] {
        let paths = if simplify {
            arc_fitting_and_simplify(&mut pts, tol, Scale::Standard)
        } else {
            arc_fitting(&pts, tol, Scale::Standard)
        };
        write!(s, "{} ", paths.len()).unwrap();
        for path in paths {
            write!(s, "{} {} ", path.start, path.end).unwrap();
            if let Some(a) = path.arc {
                write!(s, "{} {} {} ", if a.ccw { '+' } else { '-' }, a.circle.center.x, a.circle.center.y).unwrap();
                if !simplify {
                    let p = pts[(path.start + path.end) / 2];
                    for reverse in [true, false] {
                        let mut copy = a;
                        let ok = if reverse {
                            copy.reverse();
                            copy.clip_start(p)
                        } else {
                            copy.clip_end(p)
                        };
                        write!(s, "{} {:x} {:x} ", u8::from(ok), copy.angle.to_bits(), copy.length.to_bits()).unwrap();
                    }
                }
                for v in [a.circle.radius, a.angle, a.length, a.polar_start, a.polar_end] {
                    write!(s, "{:x} ", v.to_bits()).unwrap();
                }
            } else {
                s.push_str("L ");
            }
        }
    }
    for p in pts {
        write!(s, "{} {} ", p.x, p.y).unwrap();
    }
    s.push_str("end");
    s
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn arcs() {
    let actual = include_str!("../../../oracle/geometry/arcs.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/arcs_expected.txt").trim());
}
