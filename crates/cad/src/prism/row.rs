//! A linear fuse of identical axis-aligned boxes. BRepAlgoAPI_Fuse
//! retains split faces on the exterior and removes internal partitions.
use super::*;
use orca_occt::planar_span;

fn quad(mut points: [[f64; 2]; 4], ids: [u32; 4], start: usize, reverse: bool) -> Option<[[u32; 3]; 2]> {
    points.rotate_left(start);
    let [a, b]: [(_, _); 2] = orca_occt::triangulate(&points)?.try_into().ok()?;
    Some([a, b].map(|(_, mut t)| {
        if reverse {
            t.swap(1, 2);
        }
        t.map(|i| ids[(i + start) % 4])
    }))
}

fn scale(points: [f64; 4], origin: f64, dir: f64) -> [f64; 4] {
    let a = points.into_iter().fold(f64::INFINITY, f64::min);
    let b = points.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let delta = orca_occt::planar_delta(origin, dir, a, b);
    points.map(|x| (x - a) / delta)
}

// BRepLib_FindSurface weights both ends of each original edge by its length.
fn plane_origin(lo: [f64; 3], hi: [f64; 3]) -> [f64; 2] {
    let mut plane = [0.; 2];
    let mut weight = 0.;
    let rect = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
    for i in 0..4 {
        let length = hi[i % 2] - lo[i % 2];
        for p in [rect[i], rect[(i + 1) % 4]] {
            for k in 0..2 {
                plane[k] += length * p[k];
            }
            weight += length;
        }
    }
    plane.map(|x| x / weight)
}

// The model healer connects each corner to the adjacent edge in wire
// order. Projecting the same corner from opposite ends of a trimmed
// edge can change the Delaunay diagonal by one rounding bit.
fn cap_parameters(
    axis: usize,
    turn: usize,
    touching: bool,
    [width, mid]: [f64; 2],
    [start, end]: [f64; 2],
    [l, r]: [f64; 2],
    [lower, upper]: [f64; 2],
) -> [f64; 4] {
    // Project both directions of the original profile edge.
    let fwd = |x: f64| (start - mid) + if x == end { width } else { x - start };
    let rev = |x: f64| (end - mid) - if x == start { width } else { end - x };

    if touching {
        if axis == 0 {
            [lower, upper, width * 0.5, lower]
        } else {
            [(end - mid) - width, start - mid, upper, end - mid]
        }
    } else if axis == 0 {
        match turn {
            0 => [fwd(l), upper, rev(r), rev(l)],
            1 => [fwd(l), upper, upper, lower],
            2 => [fwd(l), fwd(r), rev(r), lower],
            _ => [lower, upper, rev(r), lower],
        }
    } else {
        match turn {
            0 => [lower, fwd(l), upper, upper],
            1 => [lower, fwd(l), fwd(r), rev(r)],
            2 => [lower, lower, upper, rev(r)],
            _ => [rev(l), fwd(l), upper, rev(r)],
        }
    }
}

pub(super) fn fuse(seed: &Body, shift: [f64; 3], count: usize) -> Option<Body> {
    if count < 2 || seed.vertices.len() != 8 || seed.triangles.len() != 12 {
        return None;
    }
    let [lo, hi] = seed.bounds();
    let mut corners = [false; 8];
    for p in &seed.vertices {
        let mut index = 0;
        for i in 0..3 {
            if p[i] == hi[i] {
                index |= 1 << i;
            } else if p[i] != lo[i] {
                return None;
            }
        }
        corners[index] = true;
    }
    if !corners.into_iter().all(|x| x)
        || !seed.triangles.iter().all(|face| {
            let [a, b, c] = face.map(|i| seed.vertices[i as usize]);
            (0..3).any(|i| a[i] == b[i] && b[i] == c[i])
        })
    {
        return None;
    }
    let axis = shift.iter().position(|&x| x != 0.)?;
    let step = shift[axis];
    let width = hi[axis] - lo[axis];
    if axis == 2
        || shift[1 - axis] != 0.
        || shift[2] != 0.
        || !step.is_finite()
        || step.abs() - width > CONFUSION
        || step.abs() <= CONFUSION
    {
        return None;
    }
    let starts: Vec<_> = (0..count).map(|i| lo[axis] + step * i as f64).collect();
    let ends: Vec<_> = (0..count).map(|i| hi[axis] + step * i as f64).collect();
    let mut cuts: Vec<_> = starts.iter().chain(&ends).copied().collect();
    cuts.sort_by(f64::total_cmp);
    // A shared end plane can be reached via two different floating-point
    // translations. Fuse coincident planes once at OCCT modelling precision.
    cuts.dedup_by(|a, b| {
        if (*a - *b).abs() > CONFUSION {
            return false;
        }
        *b = (*a + *b) * 0.5;
        true
    });
    if cuts.len() < 2 || !cuts.iter().all(|x| x.is_finite()) {
        return None;
    }
    let n = cuts.len() - 1;
    let touching = (step.abs() - width).abs() <= CONFUSION;
    // The first cap lies on the sketch plane. Traversal follows the
    // extrusion direction, including when it points down.
    let downward = seed.triangles.iter().find_map(|f| {
        let [a, b, c] = f.map(|i| seed.vertices[i as usize][2]);
        (a == b && b == c).then_some(a)
    })? == hi[2];
    let mut out =
        Body { volume: (cuts[n] - cuts[0]) * (hi[1 - axis] - lo[1 - axis]) * (hi[2] - lo[2]), ..Default::default() };
    for &x in &cuts {
        for j in 0..4 {
            let mut p = lo;
            p[axis] = x;
            if j & 1 != 0 {
                p[1 - axis] = hi[1 - axis];
            }
            if (j & 2 != 0) != downward {
                p[2] = hi[2];
            }
            out.vertices.push(p);
        }
    }
    // Walk the connected shell breadth first. Each span has two side
    // walls, bottom and top. End walls belong to the whole row.
    let left = 4 * n;
    let right = left + 1;
    let start_at_low = (step > 0.) == (count == 2);
    let first = if start_at_low {
        if axis == 0 { 0 } else { left }
    } else if touching {
        4 * (n - 1) + 2 * axis
    } else {
        let start = lo[axis] + if step > 0. { step * (count - 1) as f64 } else { step * (count - 2) as f64 };
        4 * cuts.iter().position(|&x| (x - start).abs() <= CONFUSION)?
    };
    let plane = plane_origin(lo, hi);
    let mut integrals = Vec::new();
    let mut center = W::ZERO;
    let mut seen = vec![false; right + 1];
    let mut queue = std::collections::VecDeque::from([first]);
    while let Some(face) = queue.pop_front() {
        if std::mem::replace(&mut seen[face], true) {
            continue;
        }
        let span = if face == left { 0 } else { (face / 4).min(n - 1) };
        let base = span * 4;
        let side = face % 4;
        let prev = if span == 0 { left } else { face - 4 };
        let next = if span + 1 == n { right } else { face + 4 };
        let [a, b, c, d] = [base, base + 1, base + 2, base + 3];
        // Shared surfaces retain the parameter origin of their earliest seed.
        let owner = if step > 0. {
            ends.partition_point(|&x| cuts[span + 1] - x > CONFUSION)
        } else {
            starts.partition_point(|&x| x - cuts[span] > CONFUSION)
        };
        if owner >= count {
            return None;
        }
        let offset = owner as f64 * step;
        // On the original cap each further split advances its first edge.
        // On a translated Y strip the left edge either splits or is retained
        // whole when both copies share the seam.
        let turn = if touching {
            0
        } else if owner == 0 {
            let splits = if step > 0. {
                starts[1..].partition_point(|&x| hi[axis] - x > CONFUSION && x - cuts[span + 1] <= CONFUSION)
            } else {
                ends[1..].partition_point(|&x| x - lo[axis] > CONFUSION && cuts[span] - x <= CONFUSION)
            };
            splits.saturating_sub(1) % 4
        } else if axis == 0 && step < 0. {
            let i = ends.partition_point(|&x| starts[owner - 1] - x <= CONFUSION);
            usize::from(ends.get(i).is_some_and(|&x| x - starts[owner] > CONFUSION))
        } else if axis == 1 && step > 0. {
            let i = starts.partition_point(|&x| x - ends[owner - 1] <= CONFUSION);
            if starts.get(i).is_some_and(|&x| ends[owner] - x > CONFUSION) {
                1
            } else if starts[..=owner].iter().any(|&x| (x - hi[axis]).abs() <= CONFUSION) {
                3
            } else {
                0
            }
        } else {
            0
        };
        let neighbors = if face >= left {
            [a, c, b, d]
        } else if side % 2 == 1 {
            let mut ring = if axis == 0 { [prev, c, next, a] } else { [a, next, c, prev] };
            ring.rotate_left(turn);
            ring
        } else if touching {
            [prev, next, b, d]
        } else if (side == 0) == (axis == 0) {
            [b, next, d, prev]
        } else {
            [b, prev, d, next]
        };
        queue.extend(neighbors);
        let vertex =
            |x: usize, y: usize, z: usize| (base + if axis == 0 { 4 * x + y } else { 4 * y + x } + 2 * z) as u32;
        let faces = if face < left && side % 2 == 1 {
            let z = side / 2;
            let [p, q, r, s] = [vertex(0, 0, z), vertex(1, 0, z), vertex(1, 1, z), vertex(0, 1, z)];
            // TopExp_Explorer visits each underlying edge in its stored
            // direction, even on a reversed face. An internal edge comes
            // from the first seed whose boundary coincides with the split.
            let from_end = |x: f64| {
                let end = if step > 0. {
                    ends.partition_point(|&e| x - e > CONFUSION)
                } else {
                    ends.partition_point(|&e| e - x > CONFUSION)
                };
                let start = if step > 0. {
                    starts.partition_point(|&e| x - e > CONFUSION)
                } else {
                    starts.partition_point(|&e| e - x > CONFUSION)
                };
                ends.get(end).is_some_and(|&e| (e - x).abs() <= CONFUSION)
                    && (start > end || !starts.get(start).is_some_and(|&e| (e - x).abs() <= CONFUSION))
            };
            let mut edges = [[s, p], [r, s], [q, r], [p, q]];
            if from_end(cuts[span]) {
                edges[if axis == 0 { 0 } else { 3 }].reverse();
            }
            if !from_end(cuts[span + 1]) {
                edges[if axis == 0 { 2 } else { 1 }].reverse();
            }
            if touching {
                edges.reverse();
            } else {
                edges.rotate_left(turn);
            }
            for i in edges.into_iter().flatten() {
                center += W::from(out.vertices[i as usize]);
            }
            let mid = plane[axis] + offset;
            let mut lower = cuts[span] - mid;
            let mut upper = cuts[span + 1] - mid;
            if touching {
                lower = -width * 0.5;
                upper = width * 0.5;
                if owner > 0 {
                    if step > 0. {
                        lower = ends[owner - 1] - mid;
                    } else {
                        upper = starts[owner - 1] - mid;
                    }
                }
            }
            // The two vertical p-curves contribute separately to the
            // surface integral, measured from the minimum U bound.
            let min_u = if touching && axis == 0 { lower.min(-width * 0.5) } else { lower };
            let (u0, u1, v) = if axis == 0 {
                (lower - min_u, upper - min_u, hi[1] - lo[1])
            } else {
                (
                    0.,
                    hi[0] - lo[0],
                    if touching {
                        width
                    } else {
                        let t0 = cuts[span] - starts[owner];
                        let t1 = if (cuts[span + 1] - ends[owner]).abs() <= CONFUSION {
                            width
                        } else {
                            cuts[span + 1] - starts[owner]
                        };
                        t1 - t0
                    },
                )
            };
            integrals.push((2, out.vertices[p as usize][2], u0, u1, v));
            let mut coords = [[0.; 2]; 4];
            for k in 0..2 {
                let center = (lo[k] + hi[k]) * 0.5 + if k == axis { offset } else { 0. };
                let values = if k != axis {
                    if k == 0 { [lo[k], hi[k], hi[k], lo[k]] } else { [lo[k], lo[k], hi[k], hi[k]] }
                } else {
                    cap_parameters(
                        k,
                        turn,
                        touching,
                        [width, mid],
                        [starts[owner], ends[owner]],
                        [cuts[span], cuts[span + 1]],
                        [lower, upper],
                    )
                };
                for (p, x) in coords.iter_mut().zip(scale(values, center, 1.)) {
                    p[k] = x;
                }
            }
            quad(coords, [p, q, r, s], usize::from(!touching && turn != 3), z == 0)?
        } else {
            let normal_axis = if face >= left { axis } else { 1 - axis };
            let high = if face >= left { face == right } else { side == 2 };
            let ((x, y), (u, v)) = match (normal_axis, high) {
                (0, false) => ((0, 1), (0, 0)),
                (0, true) => ((1, 0), (1, 1)),
                (_, false) => ((0, 0), (1, 0)),
                (_, true) => ((1, 1), (0, 1)),
            };
            let [p, q, r, s] = [vertex(x, y, 0), vertex(u, v, 0), vertex(u, v, 1), vertex(x, y, 1)];
            let endpoints = if touching || face >= left { [p, s, q, r, p, q, s, r] } else { [p, q, q, r, s, r, p, s] };
            for i in endpoints {
                center += W::from(out.vertices[i as usize]);
            }
            let k = 1 - normal_axis;
            let dir = if high == (normal_axis == 0) { 1. } else { -1. };
            let shift = if k == axis { offset } else { 0. };
            let (origin, end) = if dir > 0. { (lo[k] + shift, hi[k] + shift) } else { (hi[k] + shift, lo[k] + shift) };
            let mut u0 = dir * (out.vertices[p as usize][k] - origin);
            let mut u1 = dir * (out.vertices[q as usize][k] - origin);
            if touching {
                u0 = 0.;
                u1 = dir * (end - origin);
                if k == axis && owner > 0 {
                    let seam = if step > 0. { ends[owner - 1] } else { starts[owner - 1] };
                    if dir * step > 0. {
                        u0 = dir * (seam - origin);
                    } else {
                        u1 = dir * (seam - origin);
                    }
                }
            }
            let min_u = if touching { u0.min(0.) } else { u0 };
            integrals.push((normal_axis, out.vertices[p as usize][normal_axis], u0 - min_u, u1 - min_u, hi[2] - lo[2]));
            let h = planar_span(lo[2], -1., lo[2] - hi[2], 0.);
            let [a, b, c, d] = if touching {
                scale([0., u1, hi[k] - lo[k], 0.], origin, dir)
            } else {
                let w = planar_span(origin, dir, u0, u1);
                [0., w, w, 0.]
            };
            quad([[a, 0.], [b, 0.], [c, h], [d, h]], [s, r, q, p], if touching || face >= left { 3 } else { 2 }, true)?
        };
        out.triangles.extend(faces.map(|mut t| {
            if downward {
                t.swap(1, 2);
            }
            t
        }));
    }
    // BRepGProp::roughBaryCenter uses each edge endpoint occurrence.
    center /= (4 * out.triangles.len()) as f64;
    let mut total = 0.;
    for (axis, coord, u0, u1, v) in integrals {
        let distance = (coord - center[axis]).abs();
        total += mass::contribution(distance, u1, v) - mass::contribution(distance, u0, v);
    }
    out.integrated_volume = Some(total);
    Some(out)
}
