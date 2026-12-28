use orca_arachne::graph::Graph;
use orca_geometry::{Point, Polygon};
use std::fmt::Write;
fn answer(row: &str) -> String {
    let mut input = row.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let mut read = || input.next().unwrap();
    let (step, angle, n) = (read(), read(), read());
    let polys = (0..n)
        .map(|_| Polygon { points: (0..read()).map(|_| Point::new(read(), read())).collect() })
        .collect::<Vec<_>>();
    let g = Graph::construct(&polys, step, angle as f64 / 1000.).unwrap();
    let mut out = format!("{} {}", g.nodes.len(), g.edges.len());
    for v in g.nodes {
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
            e.rib as u8
        )
        .unwrap()
    }
    out
}
fn main() {
    for row in std::io::stdin().lines() {
        println!("{}", answer(&row.unwrap()))
    }
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/graph_requests.txt");
    let expected = include_str!("../tests/graph_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case), result, "{case}")
    }
}
