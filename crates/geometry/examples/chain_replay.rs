use orca_geometry::*;
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut words = row.split_whitespace();
    let op = words.next().unwrap();
    let mut number = || words.next().unwrap().parse::<i64>().unwrap();
    let n = number();
    let scale = if number() == 0 { Scale::Standard } else { Scale::Large };
    let has_start = number() != 0;
    let start = has_start.then_some(Point::new(number(), number()));
    let s: Vec<_> = (0..n)
        .map(|_| ChainSegment {
            first: Point::new(number(), number()),
            last: Point::new(number(), number()),
            can_reverse: number() != 0,
        })
        .collect();
    let mut out = String::new();
    match op {
        "g" | "r" | "f" => {
            let order = if op == "f" {
                chain_segments_greedy_constrained_reversals2(&s, start, scale)
            } else {
                chain_segments(&s, start, op == "r", scale)
            };
            for (i, r) in order {
                write!(out, " {}", 2 * i + r as usize).unwrap()
            }
        }
        "e" => {
            let polygons: Vec<_> = s
                .iter()
                .map(|a| ExPolygon {
                    contour: Polygon::new(vec![a.first, Point::new(a.first.x, a.last.y), a.last]),
                    holes: Vec::new(),
                })
                .collect();
            for i in chain_expolygons(&polygons) {
                write!(out, " {i}").unwrap()
            }
        }
        "o" => {
            let mut paths: Vec<_> = s
                .iter()
                .enumerate()
                .map(|(i, a)| ThickPolyline {
                    path: Polyline::new(vec![a.first, Point::new(i as i64, -1), a.last]),
                    ..Default::default()
                })
                .collect();
            reorder_by_shortest_traverse(&mut paths);
            for path in paths {
                write!(out, " {}", path.path.points[1].x).unwrap()
            }
        }
        "p" | "l" => {
            let paths = if op == "l" {
                chain_lines(
                    &s.iter().map(|a| Line::new(a.first, a.last)).collect::<Vec<_>>(),
                    if scale == Scale::Large { 200. } else { 100. },
                )
            } else {
                chain_polylines(
                    s.iter()
                        .enumerate()
                        .map(|(i, a)| Polyline::new(vec![a.first, Point::new(i as i64, -1), a.last]))
                        .collect(),
                    start,
                    scale,
                )
            };
            for path in paths {
                out.push_str(" |");
                for p in path.points {
                    write!(out, " {} {}", p.x, p.y).unwrap()
                }
            }
        }
        _ => {
            let p: Vec<_> = s.iter().map(|a| a.first).collect();
            let order = if op == "c" {
                chain_points(&p, start)
            } else {
                order_points_with_strategy(
                    &p,
                    match op {
                        "s" => PrintOrder::Snake,
                        "b" => PrintOrder::BestOfStrategies,
                        "t" => PrintOrder::Default,
                        _ => panic!(),
                    },
                    start,
                    scale,
                )
            };
            for i in order {
                write!(out, " {i}").unwrap()
            }
        }
    }
    out
}
fn main() {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row.unwrap()))
    }
}
#[test]
fn upstream() {
    let result =
        include_str!("../../../oracle/chain/cases.txt").lines().map(replay).collect::<Vec<_>>().join("\n") + "\n";
    assert_eq!(result, include_str!("../../../oracle/chain/expected.txt"));
}
