use orca_arachne::{WallParams, WallToolPaths};
use orca_geometry::{Point, Polygon, Scale};
use rayon::prelude::*;
use std::fmt::Write;
use std::io::Read;
fn answer(row: &str) -> String {
    let mut input = row.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let spacing = [read!(), read!()];
    let count = read!();
    let offset = read!();
    let height = read!();
    let params = WallParams {
        min_bead_width: read!(),
        min_feature_size: read!(),
        min_length_factor: read!(),
        wall_transition_length: read!(),
        wall_transition_angle: read!(),
        wall_transition_filter_deviation: read!(),
        wall_distribution_count: read!(),
        is_top_or_bottom_layer: input.next() == Some("1"),
        wall_maximum_resolution: read!(),
        wall_maximum_deviation: read!(),
    };
    let polys = (0..read!())
        .map(|_| Polygon { points: (0..read!()).map(|_| Point::new(read!(), read!())).collect() })
        .collect::<Vec<_>>();
    let result = WallToolPaths::generate(&polys, spacing, count, offset, height, &params, Scale::Standard).unwrap();
    let mut out = result.toolpaths.len().to_string();
    for inset in &result.toolpaths {
        write!(out, " {}", inset.len()).unwrap();
        for l in inset {
            write!(out, " {} {} {} {}", l.inset, l.odd as u8, l.closed as u8, l.junctions.len()).unwrap();
            for j in &l.junctions {
                write!(out, " {} {} {:x} {}", j.p.x, j.p.y, (j.width as f64).to_bits(), j.perimeter_index).unwrap()
            }
        }
    }
    write!(out, " {}", result.inner_contour.len()).unwrap();
    for ring in result.inner_contour {
        write!(out, " {}", ring.points.len()).unwrap();
        for p in ring.points {
            write!(out, " {} {}", p.x, p.y).unwrap()
        }
    }
    out.push_str(" |");
    let lines = result.toolpaths.iter().flatten().collect::<Vec<_>>();
    for (a, b) in WallToolPaths::region_order(&lines, offset >= 0) {
        write!(out, " {a} {b}").unwrap()
    }
    out
}
fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let rows = input.lines().collect::<Vec<_>>();
    for line in rows.par_iter().map(|row| answer(row)).collect::<Vec<_>>() {
        println!("{line}")
    }
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/walls_requests.txt");
    let expected = include_str!("../tests/walls_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case), result, "{case}")
    }
}
