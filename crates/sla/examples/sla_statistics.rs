use orca_geometry::{ExPolygon, Point, Polygon, Scale};
use orca_sla::{Exposure, Layer};
use std::{
    fmt::Write,
    io::{self, BufRead},
};

fn replay(line: &str) -> String {
    let mut tokens = line.split_whitespace();
    macro_rules! read {
        () => {
            tokens.next().unwrap().parse().unwrap()
        };
    }
    let settings = Exposure {
        display_mm: [read!(), read!()],
        area_fill_percent: read!(),
        fast_tilt: read!(),
        slow_tilt: read!(),
        initial: read!(),
        normal: read!(),
        faded_layers: read!(),
    };
    let count: usize = read!();
    let layers = (0..count).map(|_| {
        let height_mm = read!();
        let mut polygons = || {
            let n: usize = read!();
            (0..n)
                .map(|_| {
                    let holes: usize = read!();
                    let mut ring = || {
                        let n: usize = read!();
                        Polygon { points: (0..n).map(|_| Point::new(read!(), read!())).collect() }
                    };
                    ExPolygon { contour: ring(), holes: (0..holes).map(|_| ring()).collect() }
                })
                .collect()
        };
        Layer { height_mm, models: polygons(), supports: polygons() }
    });
    let (slices, stats) = settings.merge(layers, Scale::Standard);
    assert!(tokens.next().is_none());
    let mut out = String::new();
    for layer in slices {
        write!(out, " {}", layer.len()).unwrap();
        for p in layer {
            write!(out, " {}", p.holes.len()).unwrap();
            for r in std::iter::once(p.contour).chain(p.holes) {
                write!(out, " {}", r.points.len()).unwrap();
                for pt in r.points {
                    write!(out, " {} {}", pt.x, pt.y).unwrap();
                }
            }
        }
    }
    write!(out, " {} {}", stats.fast_layers, stats.slow_layers).unwrap();
    for value in [stats.estimated_seconds, stats.object_mm3, stats.support_mm3].into_iter().chain(stats.layer_seconds) {
        write!(out, " {:x}", value.to_bits()).unwrap();
    }
    out
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_jobs() {
    let output = include_str!("../tests/jobs.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(output + "\n", include_str!("../tests/stats.txt"));
}
