use orca_config::enums::{BrimType, ConfigEnum};
use orca_geometry::{Point, Polyline};
use orca_perimeters::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    macro_rules! read {
        () => {
            it.next().unwrap().parse().unwrap()
        };
    }
    let kind = BrimType::from_i32(read!()).unwrap();
    let width = read!();
    let limit = read!();
    let lines =
        (0..read!()).map(|_| Polyline::new((0..read!()).map(|_| Point::new(read!(), read!())).collect())).collect();
    assert!(it.next().is_none());
    let mut s = (brim_puts_outer_walls_first(kind, width) as u8).to_string();
    for l in reconnect_polylines(lines, limit) {
        write!(s, " {}", l.points.len()).unwrap();
        for p in l.points {
            write!(s, " {} {}", p.x, p.y).unwrap()
        }
    }
    s
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn reference() {
    for line in include_str!("../../../oracle/perimeters/fixtures.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), out);
    }
}
