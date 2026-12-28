use orca_arachne::graph::Graph;
use orca_geometry::{Point, Polygon};
use std::fmt::Write;
fn answer(row: &str, stage: usize) -> String {
    let mut input = row.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let mut read = || input.next().unwrap();
    let (step, angle, n) = (read(), read(), read());
    let polys = (0..n)
        .map(|_| Polygon { points: (0..read()).map(|_| Point::new(read(), read())).collect() })
        .collect::<Vec<_>>();
    let mut g = Graph::construct(&polys, step, angle as f64 / 1000.).unwrap();
    if stage > 0 {
        let s = orca_arachne::Strategy {
            scale: orca_geometry::Scale::Standard,
            outer: 400000,
            inner: 450000,
            transition_length: 400000,
            angle: (angle as f64 / 1000.) as f32,
            thin_walls: true,
            min_bead: 200000,
            min_feature: 100000,
            split: 0.5,
            add: 0.5,
            limit: 6,
            offset: 0,
            radius: 2,
            min_ratio: 0.5,
        };
        g.transition(&s, angle == 600, 100000, 25000);
        if stage == 2 {
            let paths = g.segments(&s, 400000);
            let mut out = paths.len().to_string();
            for inset in paths {
                write!(out, " {}", inset.len()).unwrap();
                for l in inset {
                    write!(out, " {} {} {} {}", l.inset, l.odd as u8, l.closed as u8, l.junctions.len()).unwrap();
                    for j in l.junctions {
                        write!(out, " {} {} {} {}", j.p.x, j.p.y, j.width, j.perimeter_index).unwrap()
                    }
                }
            }
            return out;
        }
    }
    let mut out = format!("{} {}", g.nodes.len(), g.edges.len());
    for v in &g.nodes {
        write!(out, " {} {} {} {}", v.p.x, v.p.y, v.radius, v.incident + 1).unwrap()
    }
    for (i, e) in g.edges.iter().enumerate() {
        assert_eq!(g.edges[e.twin].twin, i);
        assert_eq!(g.edges[e.twin].from, e.to);
        write!(
            out,
            " {} {} {} {} {} {}",
            e.from + 1,
            e.to + 1,
            e.prev.map_or(0, |v| v + 1),
            e.next.map_or(0, |v| v + 1),
            e.twin + 1,
            e.rib as u8 + e.transition as u8
        )
        .unwrap()
    }
    if stage > 0 {
        for v in &g.nodes {
            write!(out, " {} {}", v.count, v.ratio.to_bits()).unwrap()
        }
        for e in &g.edges {
            write!(out, " {}", e.central as u8).unwrap()
        }
    }
    out
}
fn main() {
    use rayon::prelude::*;
    use std::io::Read;
    let stage = std::env::args().len() - 1;
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let rows = input.lines().collect::<Vec<_>>();
    for line in rows.par_iter().map(|row| answer(row, stage)).collect::<Vec<_>>() {
        println!("{line}")
    }
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/graph_requests.txt");
    let expected = include_str!("../tests/graph_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case, 0), result, "{case}")
    }
}
#[test]
fn transitions_match() {
    let cases = include_str!("../tests/graph_requests.txt");
    let expected = include_str!("../tests/transition_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case, 1), result, "{case}")
    }
}
#[test]
fn segments_match() {
    let cases = include_str!("../tests/graph_requests.txt");
    let expected = include_str!("../tests/segment_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case, 2), result, "{case}")
    }
}
