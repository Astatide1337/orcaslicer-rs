use orca_geometry::{ExPolygon, Point, Polygon, Scale};
use orca_slices::elephant_foot_compensation_all;
use orca_toolpath::Flow;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let w = it.next().unwrap().parse::<f64>().unwrap();
    let h = it.next().unwrap().parse::<f32>().unwrap();
    let amount = it.next().unwrap().parse().unwrap();
    let mut num = || it.next().unwrap().parse::<i64>().unwrap();
    let input: Vec<_> = (0..num())
        .map(|_| {
            let mut rings = (0..num()).map(|_| Polygon::new((0..num()).map(|_| Point::new(num(), num())).collect()));
            ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() }
        })
        .collect();
    let result = if h == 0. {
        elephant_foot_compensation_all(&input, w, amount, Scale::Standard)
    } else {
        elephant_foot_compensation_all(&input, &Flow::new(w as f32, h, 0.4).unwrap(), amount, Scale::Standard)
    };
    let mut out = format!(" E{}", result.len());
    for poly in result {
        write!(out, " ({}", poly.holes.len()).unwrap();
        for ring in std::iter::once(poly.contour).chain(poly.holes) {
            write!(out, " {}", ring.points.len()).unwrap();
            for p in ring.points {
                write!(out, " {} {}", p.x, p.y).unwrap();
            }
        }
        out.push(')');
    }
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference() {
    for line in include_str!("../tests/elephant.txt").lines() {
        let (input, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), expected);
    }
}
