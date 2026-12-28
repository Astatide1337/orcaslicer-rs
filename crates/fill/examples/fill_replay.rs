use orca_fill::*;
use orca_geometry::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut input = line.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let mut f = Fill { spacing: read!(), overlap: read!(), loop_clipping: read!(), scale: Scale::Standard };
    let params = FillParams {
        density: read!(),
        multiline: read!(),
        outward: input.next() == Some("1"),
        dont_adjust: input.next() == Some("0"),
        smooth_factor: read!(),
        resolution: read!(),
    };
    let n: usize = read!();
    let mut rings = (0..n).map(|_| {
        let k: usize = read!();
        Polygon::new((0..k).map(|_| Point::new(read!(), read!())).collect())
    });
    let surface = ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() };
    let paths = f.concentric(&surface, params);
    let mut out = format!("{} {}", f.spacing.to_bits(), paths.len());
    for p in paths {
        write!(out, " {}", p.points.len()).unwrap();
        for q in p.points {
            write!(out, " {} {}", q.x, q.y).unwrap()
        }
    }
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn fixtures() {
    let mut answers = include_str!("../tests/answers.txt").lines();
    for line in include_str!("../tests/requests.txt").lines() {
        assert_eq!(replay(line), answers.next().unwrap())
    }
    assert_eq!(answers.next(), None);
}
