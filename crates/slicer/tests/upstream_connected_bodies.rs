//! The body labelling scenarios of the pinned tests/libslic3r/test_connected_bodies.cpp.

use orca_geometry::{ExPolygon, Point, Polygon, Scale};
use orca_slicer::print::connected_bodies;

const S: Scale = Scale::Standard;

fn polygon(points: &[(f64, f64)]) -> Polygon {
    Polygon::new(points.iter().map(|&(x, y)| Point::new(S.scaled(x), S.scaled(y))).collect())
}
fn solid(contour: Polygon) -> ExPolygon {
    ExPolygon { contour, holes: vec![] }
}
fn rectangle(x: f64, width: f64) -> ExPolygon {
    solid(polygon(&[(x, 0.), (x + width, 0.), (x + width, 10.), (x, 10.)]))
}

#[test]
fn islands_overlapping_their_neighbours_make_one_body() {
    let apart = vec![rectangle(0., 10.), rectangle(20., 10.)];
    let bridge = vec![rectangle(0., 30.)];
    let (left, right) = (vec![rectangle(0., 10.)], vec![rectangle(20., 10.)]);
    let (count, stacked) = connected_bodies(&[&apart, &apart]);
    assert_eq!(count, 2);
    assert_eq!(stacked[1], stacked[0]);
    assert_eq!(connected_bodies(&[&apart, &bridge, &apart]).0, 1);
    assert_eq!(connected_bodies(&[&left, &right]).0, 2);
}

#[test]
fn islands_in_the_holes_of_a_sheet_stay_apart_unless_they_reach_it() {
    let (holes, pitch) = (40usize, 2.5);
    let square = |x: f64, y: f64, half: f64| {
        polygon(&[(x - half, y - half), (x + half, y - half), (x + half, y + half), (x - half, y + half)])
    };
    let side = holes as f64 * pitch;
    let mut sheet = solid(polygon(&[(0., 0.), (side, 0.), (side, side), (0., side)]));
    let (mut islands, mut caps) = (vec![], vec![]);
    for i in 0..holes * holes {
        let x = ((i % holes) as f64 + 0.5) * pitch;
        let y = ((i / holes) as f64 + 0.5) * pitch;
        let mut hole = square(x, y, 0.9);
        hole.points.reverse();
        sheet.holes.push(hole);
        islands.push(solid(square(x, y, 0.5)));
        caps.push(solid(square(x, y, if i % 7 == 0 { 1.2 } else { 0.5 })));
    }
    let mut layer = islands;
    layer.push(sheet);
    let (count, bodies) = connected_bodies(&[&layer, &layer, &layer, &caps]);
    // The first island is capped, so the sheet's body is 0 and the others are numbered in turn.
    let mut apart = 0;
    for i in 0..holes * holes {
        let body = if i % 7 == 0 {
            0
        } else {
            apart += 1;
            apart
        };
        for (l, ids) in bodies.iter().enumerate() {
            assert_eq!(ids[i], body, "island {i} layer {l}");
        }
    }
    for ids in &bodies[..3] {
        assert_eq!(ids[holes * holes], 0);
    }
    assert_eq!(count, apart + 1);
}
