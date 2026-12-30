//! A linear fuse of identical axis-aligned boxes. BRepAlgoAPI_Fuse
//! retains split faces on the exterior and removes internal partitions.
use super::*;
use orca_occt::planar_span;

fn quad(w: f64, h: f64, ids: [u32; 4], start: usize, reverse: bool) -> Option<[[u32; 3]; 2]> {
    let mut points = [[0., 0.], [w, 0.], [w, h], [0., h]];
    points.rotate_left(start);
    let [a, b]: [(_, _); 2] = orca_occt::triangulate(&points)?.try_into().ok()?;
    Some([a, b].map(|(_, mut t)| {
        if reverse {
            t.swap(1, 2);
        }
        t.map(|i| ids[(i + start) % 4])
    }))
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
    if axis == 2 || shift[1 - axis] != 0. || shift[2] != 0. || step.abs() > width || step.abs() <= CONFUSION {
        return None;
    }
    let starts: Vec<_> = (0..count).map(|i| lo[axis] + step * i as f64).collect();
    let ends: Vec<_> = (0..count).map(|i| hi[axis] + step * i as f64).collect();
    let mut cuts: Vec<_> = starts.iter().chain(&ends).copied().collect();
    cuts.sort_by(f64::total_cmp);
    // A shared end plane can be reached via two different floating-point
    // translations. Fuse coincident planes once at OCCT modelling precision.
    cuts.dedup_by(|a, b| (*a - *b).abs() <= CONFUSION);
    let n = cuts.len() - 1;
    let touching = step.abs() == width;
    let mut out =
        Body { volume: (cuts[n] - cuts[0]) * (hi[1 - axis] - lo[1 - axis]) * (hi[2] - lo[2]), ..Default::default() };
    for &x in &cuts {
        for j in 0..4 {
            let mut p = lo;
            p[axis] = x;
            if j & 1 != 0 {
                p[1 - axis] = hi[1 - axis];
            }
            if j & 2 != 0 {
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
            let [w, h] = [0, 1].map(|k| {
                let center = (lo[k] + hi[k]) * 0.5 + if k == axis { offset } else { 0. };
                planar_span(center, 1., out.vertices[p as usize][k] - center, out.vertices[r as usize][k] - center)
            });
            quad(w, h, [p, q, r, s], usize::from(!touching && turn != 3), z == 0)?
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
            let origin = (if dir > 0. { lo[k] } else { hi[k] }) + if k == axis { offset } else { 0. };
            let w = planar_span(
                origin,
                dir,
                dir * (out.vertices[p as usize][k] - origin),
                dir * (out.vertices[q as usize][k] - origin),
            );
            let h = planar_span(lo[2], -1., lo[2] - hi[2], 0.);
            quad(w, h, [s, r, q, p], if touching || face >= left { 3 } else { 2 }, true)?
        };
        out.triangles.extend(faces);
    }
    // BRepGProp::roughBaryCenter uses each edge endpoint occurrence.
    center /= (4 * out.triangles.len()) as f64;
    let mut total = 0.;
    for pair in out.triangles.chunks_exact(2) {
        let [p, q, r] = pair[0].map(|i| W::from(out.vertices[i as usize]));
        let size = p.max(q).max(r) - p.min(q).min(r);
        let (distance, u, v) = if size.z == 0. {
            ((p.z - center.z).abs(), size.x, size.y)
        } else {
            let normal = usize::from(size.y == 0.);
            let distance = (p[normal] - center[normal]).abs();
            (distance, size[1 - normal], size.z)
        };
        total += mass::contribution(distance, u, v);
    }
    out.integrated_volume = Some(total);
    Some(out)
}
