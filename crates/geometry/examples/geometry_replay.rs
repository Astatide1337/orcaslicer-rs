use orca_geometry::*;
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut words = row.split_whitespace();
    let scale = if words.next() == Some("1") {
        Scale::Large
    } else {
        Scale::Standard
    };
    let angle: f64 = words.next().unwrap().parse().unwrap();
    let mut next = || words.next().unwrap().parse().unwrap();
    let mut point = || Point3::new(next(), next(), next());
    let [x, y, z, w] = std::array::from_fn(|_| point());
    let [a, b, c, d] = [x, y, z, w].map(Point3::xy);
    let mut l = Line::new(a, b);
    let m = Line::new(c, d);
    let r = Line3::new(x, y);
    let mut out = String::new();
    macro_rules! emit {
        ($v:expr) => {
            write!(out, "{} ", $v).unwrap()
        };
    }
    macro_rules! bits {
        ($v:expr) => {
            write!(out, "{:x} ", $v.to_bits()).unwrap()
        };
    }
    macro_rules! xy {
        ($v:expr) => {{
            let p = $v;
            emit!(p.x);
            emit!(p.y)
        }};
    }
    macro_rules! xyz {
        ($v:expr) => {{
            let q = $v;
            xy!(q);
            emit!(q.z)
        }};
    }
    bits!(scale.scaled_epsilon());
    xy!(Point::new_scale(scale, angle, -angle));
    emit!(scale.scaled_f32(angle as f32));
    emit!(fast_round_up(angle));
    bits!(scale.unscaled(a.x));
    xy!(a.rotated(angle));
    xy!(a.rotated_about(angle, c));
    xyz!(x.rotated_about(angle, z));
    bits!(c.ccw(a, b));
    bits!(c.ccw_angle(a, b));
    emit!(orient(a, b, c));
    emit!(cross_sign(a, b));
    emit!(compare_rationals(a.x, a.y, b.x, b.y));
    emit!(c.nearest_point_index(&[a, b, d]).unwrap());
    xy!(c.projection_onto(l));
    xyz!(z.projection_onto(r));
    bits!(r.length());
    bits!(l.length());
    bits!(l.orientation());
    bits!(l.direction());
    bits!(l.perp_distance_to(c));
    for infinite in [false, true] {
        let (dist, p) = l.closest(c, infinite);
        bits!(dist);
        xy!(p)
    }
    for hit in [l.intersection(m), l.intersection_infinite(m)] {
        if let Some(p) = hit {
            xy!(p)
        } else {
            emit!("-")
        }
    }
    emit!(l.parallel_to(m) as u8);
    emit!(l.perpendicular_to(m) as u8);
    l.extend(angle);
    xy!(l.a);
    xy!(l.b);
    out
}
fn main() {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row.unwrap()))
    }
}
#[test]
fn upstream() {
    let result = include_str!("../../../oracle/geometry/cases.txt")
        .lines()
        .map(replay)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_eq!(
        result,
        include_str!("../../../oracle/geometry/expected.txt")
    );
}
