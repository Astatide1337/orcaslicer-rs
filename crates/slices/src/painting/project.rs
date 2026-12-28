//! Project painted triangle cross-sections onto the nearest nearly parallel edges.
use super::*;
fn cross_section([a, b, c]: [Vec3f; 3], z: f64, scale: Scale) -> Line {
    let at = |p: Vec3f, q: Vec3f| {
        let t = (z as f32 - p[2]) / (q[2] - p[2]);
        std::array::from_fn(|i| p[i] + t * (q[i] - p[i]))
    };
    let end = if ((a[2] - b[2]).abs() <= 0.001 || (b[2] - c[2]).abs() <= 0.001) && (b[2] - z as f32).abs() <= 0.001 {
        b
    } else if b[2] as f64 > z {
        at(a, b)
    } else {
        at(b, c)
    };
    let point = |p: Vec3f| Point::rounded(scale.scale(p[0].into()), scale.scale(p[1].into()));
    Line::new(point(at(a, c)), point(end))
}
pub(super) fn project(input: &Painting<'_>, volumes: &[PaintedVolume], states: usize) -> Vec<Vec<Colored>> {
    let mut out = vec![vec![]; input.layers.len()];
    for v in volumes {
        for color in 1..states {
            let mesh = v.selector.get_facets(color as u8);
            for i in 0..mesh.indices().len() {
                let mut tri = mesh.triangle(i).map(|p| v.transform.transform_point_f32(p));
                tri.sort_by(|a, b| a[2].total_cmp(&b[2]));
                if tri[2][2] - tri[0][2] <= 0.001 {
                    continue;
                }
                let after = |z: f32| input.layers.partition_point(|l| l.slice_z <= z as f64);
                let start = after((tri[0][2] as f64 - EPSILON) as f32);
                let end = after((tri[2][2] as f64 + EPSILON) as f32);
                for (l, lines) in input.layers[start..end].iter().zip(&mut out[start..end]) {
                    let line = cross_section(tri, l.slice_z, input.scale);
                    if line.a != line.b {
                        lines.push(Colored { line, color })
                    }
                }
            }
        }
    }
    out
}

// Line::clip_with_bbox uses the Liang-Barsky interval, then truncates.
fn clip(line: Line, b: BoundingBox) -> Option<Line> {
    if b.contains(line.a) && b.contains(line.b) {
        return Some(line);
    }
    let v = line.vector();
    let (mut lo, mut hi) = (0f64, 1f64);
    for (p, q) in
        [(-v.x, line.a.x - b.min.x), (v.x, b.max.x - line.a.x), (-v.y, line.a.y - b.min.y), (v.y, b.max.y - line.a.y)]
    {
        if p == 0 {
            if q < 0 {
                return None;
            }
        } else {
            let r = q as f64 / p as f64;
            if p < 0 {
                lo = lo.max(r)
            } else {
                hi = hi.min(r)
            }
            if lo > hi {
                return None;
            }
        }
    }
    let at =
        |t: f64| Point::new((line.a.x as f64 + t * v.x as f64) as Coord, (line.a.y as f64 + t * v.y as f64) as Coord);
    Some(Line::new(at(lo), at(hi)))
}

fn projection(edge: Line, paint: Line, eps: f64) -> Option<Line> {
    let (a, b) = (edge.vector(), paint.vector());
    let limit = (50. * eps).powi(2);
    if a.dot(b).powi(2) <= std::f64::consts::FRAC_PI_6.cos().powi(2) * b.norm_squared() * a.norm_squared()
        || [
            edge.distance_to_squared(paint.a),
            edge.distance_to_squared(paint.b),
            paint.distance_to_squared(edge.a),
            paint.distance_to_squared(edge.b),
        ]
        .iter()
        .all(|&d| d >= limit)
    {
        return None;
    }
    let foot = |p: Point| edge.a + a.mul_trunc(((p - edge.a).dot(a) / a.norm_squared()).clamp(0., 1.));
    let (x, y) = (foot(paint.a), foot(paint.b));
    Some(if (x - edge.a).norm_squared() > (y - edge.a).norm_squared() { Line::new(y, x) } else { Line::new(x, y) })
}

fn color_edge(edge: Line, mut segments: Vec<Colored>, gap: f64) -> Vec<Colored> {
    if segments.is_empty() {
        return vec![Colored { line: edge, color: 0 }];
    }
    segments.sort_by(|a, b| {
        let key = |s: &Colored| {
            ((s.line.a - edge.a).norm_squared(), s.line.vector().norm_squared(), s.color, s.line.a, s.line.b)
        };
        key(a).partial_cmp(&key(b)).unwrap()
    });
    let mut filtered = vec![segments[0]];
    for mut c in segments.into_iter().skip(1) {
        let prev = filtered.last_mut().unwrap();
        if prev.line.b == edge.b {
            break;
        }
        let len = prev.line.length();
        let d = c.line.a.distance_to(prev.line.a) - len;
        if d < 0. {
            if c.line.b.distance_to(prev.line.a) <= len {
                continue;
            }
            c.line.a = prev.line.b;
        }
        if prev.color == c.color && d <= gap { prev.line.b = c.line.b } else { filtered.push(c) }
    }
    let mut out = Vec::<Colored>::new();
    let mut p = edge.a;
    for mut c in filtered {
        if c.line.a.distance_to(p) > gap {
            out.push(Colored { line: Line::new(p, c.line.a), color: 0 });
        } else if let Some(last) = out.last_mut() {
            last.line.b = c.line.a;
        } else {
            c.line.a = p
        }
        p = c.line.b;
        out.push(c);
    }
    if p.distance_to(edge.b) > gap {
        out.push(Colored { line: Line::new(p, edge.b), color: 0 })
    } else {
        out.last_mut().unwrap().line.b = edge.b
    }
    for i in 2..out.len() {
        if out[i - 2].color == out[i].color && out[i - 1].line.length() <= gap * 2. {
            out[i - 1].color = out[i].color
        }
    }
    out.dedup_by(|a, b| {
        if a.color == b.color {
            b.line.b = a.line.b;
            true
        } else {
            false
        }
    });
    if out.len() > 1 && out[0].line.length() <= gap * 2. {
        out.remove(0);
        out[0].line.a = edge.a
    }
    if out.len() > 1 && out.last().unwrap().line.length() <= gap * 2. {
        out.pop();
        out.last_mut().unwrap().line.b = edge.b
    }
    out
}
fn filter_ring(lines: &mut [Colored], gap: f64) {
    for width in [2, 3] {
        for i in width..lines.len() {
            let c = lines[i].color;
            if c != 0
                && lines[i - width].color == c
                && lines[i - width + 1..i].iter().map(|l| l.line.length()).sum::<f64>() <= 5. * gap
            {
                for l in &mut lines[i - width + 1..i] {
                    l.color = c
                }
            }
        }
    }
    let n = lines.len();
    for pass in 0..2 {
        let mut starts: Vec<_> = (1..n).filter(|&i| lines[i - 1].color != lines[i].color).collect();
        if starts.is_empty() {
            break;
        }
        if lines[n - 1].color != lines[0].color {
            starts.push(0)
        }
        let run = |i: usize| {
            let a = starts[i % starts.len()];
            let b = starts[(i + 1) % starts.len()];
            (a..if b > a { b } else { b + n }).map(|j| j % n)
        };
        for i in 0..starts.len() {
            let c = lines[starts[i]].color;
            if (if pass == 0 { run(i).map(|j| lines[j].line.length()).sum::<f64>() >= gap } else { c > 0 })
                && run(i + 1).map(|j| lines[j].line.length()).sum::<f64>() <= gap * 2.
            {
                for j in run(i + 1) {
                    lines[j].color = c
                }
            }
        }
    }
}

pub(super) fn sides(
    islands: &[ExPolygon],
    paint: &[Colored],
    states: usize,
    scale: Scale,
    mut bounds: BoundingBox,
) -> Vec<Vec<ExPolygon>> {
    let mut result = vec![vec![]; states];
    if paint.is_empty() || islands.is_empty() {
        return result;
    }
    let paths: Vec<_> = islands.iter().flat_map(ExPolygon::contours).map(|p| p.points.clone()).collect();
    let mut projected: Vec<_> = paths.iter().map(|p| vec![vec![]; p.len()]).collect();
    let eps = scale.scaled_epsilon();
    bounds.offset(20. * eps);
    let Ok(grid) = EdgeGrid::with_bounds(&paths, scale.scaled(10.), false, bounds) else { return result };
    let mut last: Vec<_> = paths.iter().map(|p| vec![usize::MAX; p.len()]).collect();
    let mut bounds = grid.bounds();
    bounds.offset(10. * eps);
    for (id, c) in paint.iter().enumerate() {
        let Some(line) = clip(c.line, bounds) else { continue };
        grid.visit_line(line, |y, x| {
            for &(i, j) in grid.cell(y, x).unwrap() {
                if last[i][j] == id {
                    continue;
                }
                last[i][j] = id;
                let p = &paths[i];
                if let Some(line) = projection(Line::new(p[j], p[(j + 1) % p.len()]), line, eps) {
                    projected[i][j].push(Colored { line, color: c.color })
                }
            }
            true
        });
    }
    let mut projected = projected.into_iter();
    for island in islands {
        let rings: Vec<Vec<_>> = island
            .contours()
            .map(|ring| {
                let mut lines: Vec<_> = ring
                    .lines()
                    .zip(projected.next().unwrap())
                    .flat_map(|(edge, p)| color_edge(edge, p, scale.scale(0.1)))
                    .collect();
                filter_ring(&mut lines, scale.scale(0.1));
                lines
            })
            .collect();
        let color = rings[0][0].color;
        if rings.iter().flatten().all(|c| c.color == color) {
            result[color].push(island.clone())
        } else {
            for (dst, parts) in result.iter_mut().zip(graph::partition(&rings, states, scale)) {
                dst.extend(parts)
            }
        }
    }
    result
}
