use orca_config::static_config::PrintObjectConfig;
use orca_geometry::*;
use orca_perimeters::interlocking::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut t = line.split_whitespace();
    macro_rules! read {
        () => {
            t.next().unwrap().parse().unwrap()
        };
    }
    let n: usize = read!();
    let r: usize = read!();
    let cfg = PrintObjectConfig {
        interlocking_beam: true,
        interlocking_orientation: read!(),
        interlocking_beam_width: read!(),
        interlocking_beam_layer_count: read!(),
        interlocking_depth: read!(),
        interlocking_boundary_avoidance: read!(),
        ..Default::default()
    };
    let regions: Vec<_> =
        (0..r).map(|_| InterlockingRegion { external_extruder: read!(), line_width: read!() }).collect();
    let mut layers: Vec<Vec<_>> = (0..n)
        .map(|_| {
            (0..r)
                .map(|_| {
                    let count: usize = read!();
                    if count == 0 {
                        vec![]
                    } else {
                        vec![ExPolygon {
                            contour: Polygon::new((0..count).map(|_| Point::new(read!(), read!())).collect()),
                            holes: vec![],
                        }]
                    }
                })
                .collect()
        })
        .collect();
    interlock(&mut layers, &regions, &cfg, Scale::Standard);
    let mut out = String::new();
    for reg in layers.iter().flatten() {
        out.push('|');
        for p in reg.iter().flat_map(ExPolygon::contours) {
            write!(out, "{}", p.points.len()).unwrap();
            for q in &p.points {
                write!(out, " {} {}", q.x, q.y).unwrap()
            }
            out.push(';');
        }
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
    for line in include_str!("../../../oracle/perimeters/interlock.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), out)
    }
}
