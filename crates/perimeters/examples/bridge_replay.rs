use orca_geometry::*;
use orca_perimeters::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    macro_rules! read {
        () => {
            it.next().unwrap().parse().unwrap()
        };
    }
    let spacing = read!();
    let angle = read!();
    let mut regions = || {
        (0..read!())
            .map(|_| ExPolygon {
                contour: Polygon::new((0..read!()).map(|_| Point::new(read!(), read!())).collect()),
                holes: vec![],
            })
            .collect::<Vec<_>>()
    };
    let upper = regions();
    let lower = regions();
    let mut detector = BridgeDetector::new(&upper, &lower, spacing);
    let ok = detector.detect_angle(angle);
    let mut s = String::new();
    let polys: Vec<_> = upper.iter().map(|p| p.contour.clone()).collect();
    let anchors: Vec<_> = lower.iter().map(|p| p.contour.clone()).collect();
    for ([x, y], c) in [
        bridging_direction_from_edges(&[], &polys, Scale::Standard),
        detect_bridging_direction(&polys, &anchors, Scale::Standard),
    ] {
        for v in [x, y, c] {
            write!(s, "{:x} ", v.to_bits()).unwrap()
        }
    }
    write!(s, "{} {:x}", ok as u8, detector.angle.to_bits()).unwrap();
    for l in detector.unsupported_edges() {
        for p in l.points {
            write!(s, " {} {}", p.x, p.y).unwrap()
        }
    }
    for precise in [false, true] {
        let covered = detector.coverage(-1., precise);
        write!(s, " | {}", covered.len()).unwrap();
        for poly in covered {
            write!(s, " {}", poly.points.len()).unwrap();
            for p in poly.points {
                write!(s, " {} {}", p.x, p.y).unwrap()
            }
        }
    }
    let mut surfaces = SurfaceCollection::default();
    surfaces.append(upper.clone(), SurfaceType::BottomBridge);
    surfaces.append(lower, SurfaceType::Internal);
    surfaces.append(upper, SurfaceType::BottomBridge);
    surfaces.surfaces.last_mut().unwrap().extra_perimeters = 2;
    surfaces.simplify(spacing as f64 / 10.);
    write!(s, " | {}", surfaces.filter_by_types(&[SurfaceType::Internal]).count()).unwrap();
    for group in surfaces.group() {
        write!(s, " | {}", group.len()).unwrap();
        for surface in group {
            write!(s, " {}", surface.extra_perimeters).unwrap();
            for p in &surface.expolygon.contour.points {
                write!(s, " {} {}", p.x, p.y).unwrap()
            }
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
    for line in include_str!("../../../oracle/bridge/fixtures.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), out);
    }
}
