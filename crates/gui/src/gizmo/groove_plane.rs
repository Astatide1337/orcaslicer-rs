//! `GLGizmoCut3D::its_make_groove_plane`: the cut plane with the folds of the dovetails.
use orca_edit::Groove;

/// Three columns for the corners of each side and of the walls between both sides.
const OPEN: &[[u8; 3]] = &[
    [5, 4, 7],
    [5, 7, 6],
    [3, 4, 5],
    [3, 5, 2],
    [9, 6, 8],
    [8, 6, 7],
    [1, 0, 2],
    [2, 0, 3],
    [9, 8, 10],
    [10, 8, 11],
    [20, 21, 22],
    [20, 22, 23],
    [12, 13, 14],
    [12, 14, 15],
    [18, 21, 20],
    [18, 20, 19],
    [16, 15, 14],
    [16, 14, 17],
    [16, 17, 18],
    [16, 18, 19],
    [1, 13, 0],
    [0, 13, 12],
    [0, 12, 3],
    [3, 12, 15],
    [3, 15, 4],
    [4, 15, 16],
    [4, 16, 7],
    [7, 16, 19],
    [7, 19, 20],
    [7, 20, 8],
    [8, 20, 11],
    [11, 20, 23],
    [11, 23, 10],
    [10, 23, 22],
    [1, 13, 2],
    [2, 13, 14],
    [2, 14, 17],
    [2, 17, 5],
    [5, 17, 6],
    [6, 17, 18],
    [6, 18, 9],
    [9, 18, 21],
    [9, 21, 10],
    [10, 21, 22],
];
/// Both edges of the slot meet before its end.
const SHUT: &[[u8; 3]] = &[
    [8, 7, 9],
    [5, 8, 6],
    [6, 8, 7],
    [4, 9, 8],
    [4, 8, 5],
    [1, 0, 6],
    [1, 6, 5],
    [1, 5, 2],
    [2, 5, 4],
    [2, 4, 3],
    [10, 11, 16],
    [16, 11, 15],
    [15, 11, 12],
    [15, 12, 14],
    [14, 12, 13],
    [18, 15, 14],
    [14, 18, 19],
    [17, 16, 15],
    [17, 15, 18],
    [17, 18, 19],
    [1, 11, 0],
    [0, 11, 10],
    [0, 10, 6],
    [6, 10, 16],
    [6, 17, 16],
    [6, 7, 17],
    [7, 17, 19],
    [7, 19, 9],
    [4, 14, 19],
    [4, 19, 9],
    [4, 14, 13],
    [4, 13, 3],
    [3, 13, 12],
    [3, 12, 2],
    [2, 12, 11],
    [2, 11, 1],
];
/// Only the narrow edge does.
const HALF: &[[u8; 3]] = &[
    [8, 7, 10],
    [8, 10, 9],
    [5, 8, 7],
    [5, 7, 6],
    [4, 10, 9],
    [4, 9, 5],
    [1, 0, 6],
    [1, 6, 5],
    [1, 5, 2],
    [2, 5, 4],
    [2, 4, 3],
    [11, 12, 18],
    [18, 12, 17],
    [17, 12, 16],
    [16, 12, 13],
    [16, 13, 15],
    [15, 13, 14],
    [21, 16, 15],
    [21, 15, 22],
    [19, 18, 17],
    [19, 17, 20],
    [19, 20, 21],
    [19, 21, 22],
    [1, 12, 11],
    [1, 11, 0],
    [0, 11, 18],
    [0, 18, 6],
    [7, 19, 18],
    [7, 18, 6],
    [7, 19, 22],
    [7, 22, 10],
    [10, 22, 15],
    [10, 15, 4],
    [4, 15, 14],
    [4, 14, 3],
    [3, 14, 13],
    [3, 14, 2],
    [2, 13, 12],
    [2, 12, 1],
    [5, 16, 21],
    [5, 21, 9],
    [9, 21, 20],
    [9, 20, 8],
    [5, 17, 20],
    [5, 20, 8],
];

/// The triangles in the space of the plane.
pub(super) fn triangles(g: &Groove) -> Vec<[[f32; 3]; 3]> {
    const THICK: f32 = 0.02;
    let flap = if g.flap_angle.abs() < 1e-4 { g.depth } else { g.depth / g.flap_angle.sin() };
    let (neck, mouth) = (0.5 * g.width, 0.5 * (g.width + 2. * flap * g.flap_angle.cos()));
    let wide = 0.5 * (1.5 * g.radius);
    let high = 0.5 * (1.5 * (1.5 * g.radius));
    let taper = high * g.angle.tan();
    let widest = (mouth + taper).max(neck + taper);
    let step = THICK / (0.5 * g.flap_angle).tan();
    let mut out = vec![];
    for i in 0..g.count {
        let x = (-0.5 * (g.count as f32 - 1.) + i as f32) * (g.gap + 2. * widest);
        let end = |outer: bool| if outer { wide } else { g.gap / 2. + widest };
        let (left, right) = (-end(i == 0), end(i + 1 == g.count));
        // The upper side, then the lower one
        let sides = [(0., 0., 0.5 * g.depth), (step, THICK, 0.5 * g.depth - THICK)];
        let mut points: Vec<[f32; 3]> = vec![];
        let corners = if neck > taper && mouth > taper {
            for (d, _, front) in sides {
                let back = front - g.depth;
                let (a, b) = (neck - taper + d, mouth - taper + d);
                let (c, e) = (neck + taper + d, mouth + taper + d);
                points.extend([[left, -high, front], [left, high, front], [-a, high, front], [-c, -high, front]]);
                points.extend([[-e, -high, back], [-b, high, back], [b, high, back], [e, -high, back]]);
                points.extend([[c, -high, front], [a, high, front], [right, high, front], [right, -high, front]]);
            }
            OPEN
        } else {
            let tip = neck / g.angle.tan();
            let shut = mouth < taper;
            for (d, up, front) in sides {
                let back = front - g.depth;
                let (b, c, e) = (mouth - taper + d, neck + taper + d, mouth + taper + d);
                points.extend([[left, -high, front], [left, high, front], [right, high, front], [right, -high, front]]);
                points.push([c, -high, front]);
                if shut {
                    points.extend([[0., tip + up, front], [-c, -high, front], [-e, -high, back]]);
                    points.extend([[0., mouth / g.angle.tan() + up, back], [e, -high, back]]);
                } else {
                    points.push([d, tip, front]);
                    if d > 0. {
                        points.push([-d, tip, front]);
                    }
                    points.extend([[-c, -high, front], [-e, -high, back], [-b, high, back], [b, high, back]]);
                    points.push([e, -high, back]);
                }
            }
            if shut { SHUT } else { HALF }
        };
        out.extend(corners.iter().map(|t| {
            t.map(|k| {
                let [px, y, z] = points[usize::from(k)];
                [px + x, y, z]
            })
        }));
    }
    out
}

#[cfg(test)]
#[test]
fn each_shape_of_the_slot_is_a_plate_as_wide_as_the_plane() {
    let usual = Groove {
        width: 8.,
        depth: 2.,
        flap_angle: 60_f32.to_radians(),
        angle: 0.,
        width_tolerance: 0.1,
        depth_tolerance: 0.1,
        count: 1,
        gap: 10.,
        radius: 20.,
    };
    for (angle, count, corners) in [(0., 1, OPEN), (0., 3, OPEN), (12., 1, HALF), (15., 1, SHUT)] {
        let g = Groove { angle: f32::to_radians(angle), count, ..usual };
        let all = triangles(&g);
        assert_eq!(all.len(), count * corners.len(), "{angle}");
        let far = |k: usize| all.iter().flatten().map(|p| p[k]).fold(f32::MIN, f32::max);
        assert!(far(0) >= 15. && (far(1) - 22.5).abs() < 1e-4 && (far(2) - 1.).abs() < 1e-6, "{angle}");
        assert!(all.iter().flatten().flatten().all(|v| v.is_finite()));
    }
}
