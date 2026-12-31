/*
 * Copyright (c) 2013-14 Mikko Mononen memon@inside.org
 *
 * This software is provided 'as-is', without any express or implied
 * warranty.  In no event will the authors be held liable for any damages
 * arising from the use of this software.
 *
 * Permission is granted to anyone to use this software for any purpose,
 * including commercial applications, and to alter it and redistribute it
 * freely, subject to the following restrictions:
 *
 * 1. The origin of this software must not be misrepresented; you must not
 * claim that you wrote the original software. If you use this software
 * in a product, an acknowledgment in the product documentation would be
 * appreciated but is not required.
 * 2. Altered source versions must be plainly marked as such, and must not be
 * misrepresented as being the original software.
 * 3. This notice may not be removed or altered from any source distribution.
 *
 * The SVG parser is based on Anti-Grain Geometry 2.4 SVG example
 * Copyright (C) 2002-2004 Maxim Shemanarev (McSeem) (http://www.antigrain.com/)
 *
 * Arc calculation code based on canvg (https://code.google.com/p/canvg/)
 *
 * Bounding box calculation based on http://blog.hackers-cafe.net/2009/06/how-to-calculate-bezier-curves-bounding.html
 *
 */
// Altered Rust port of NanoSVG and the cubic interpolation in Format/svg.cpp.
use super::*;
type P = [f32; 2];
type Curves = Vec<[P; 4]>;
use orca_geometry::{EndType, Join, JoinType, Point, Polygon, offset_lines, union};

fn coord(s: &str) -> Option<f32> {
    for (unit, mm) in [("mm", 1.), ("cm", 10.), ("in", 25.4), ("pt", 25.4 / 72.), ("pc", 25.4 / 6.)] {
        if let Some(v) = s.strip_suffix(unit) {
            return Some(v.parse::<f32>().ok()? * mm / 25.4 * 96.);
        }
    }
    s.trim_end_matches("px").parse().ok()
}
fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|s| !s.is_empty())
}
fn lerp(a: P, b: P, t: f32) -> P {
    std::array::from_fn(|i| (1. - t) * a[i] + t * b[i])
}
fn line(a: P, d: P) -> [P; 4] {
    let v: P = std::array::from_fn(|i| (d[i] - a[i]) / 3.);
    [a, [a[0] + v[0], a[1] + v[1]], [d[0] - v[0], d[1] - v[1]], d]
}
// nsvg__parseNumber accepts a sign as the separator between two coordinates.
fn scalar(s: &mut &str) -> Option<f32> {
    *s = s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
    let b = s.as_bytes();
    let mut n = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    while b.get(n).is_some_and(u8::is_ascii_digit) {
        n += 1
    }
    if b.get(n) == Some(&b'.') {
        n += 1;
        while b.get(n).is_some_and(u8::is_ascii_digit) {
            n += 1
        }
    }
    if matches!(b.get(n), Some(b'e' | b'E')) {
        n += 1;
        if matches!(b.get(n), Some(b'-' | b'+')) {
            n += 1
        }
        while b.get(n).is_some_and(u8::is_ascii_digit) {
            n += 1
        }
    }
    let v = s[..n].parse::<f32>().ok()?;
    *s = &s[n..];
    v.is_finite().then_some(v)
}
// NanoSVG pathArcTo converts endpoint arcs to cubic segments. Keep the
// single-precision operation order, including the extra segment at 90°.
fn arc(out: &mut Curves, start: P, end: P, radii: P, rotation: f32, large: bool, sweep: bool) {
    use std::f32::consts::{PI, TAU};
    let emitted = out.last().map_or(start, |curve| curve[3]);
    let [mut rx, mut ry] = radii.map(f32::abs);
    let [dx, dy] = [start[0] - end[0], start[1] - end[1]];
    let len = |x: f32, y: f32| (x * x + y * y).sqrt();
    if len(dx, dy) < 1e-6 || rx < 1e-6 || ry < 1e-6 {
        out.push(line(emitted, end));
        return;
    }
    let (s, c) = (rotation / 180. * PI).sin_cos();
    let x = c * dx / 2. + s * dy / 2.;
    let y = -s * dx / 2. + c * dy / 2.;
    let d = x * x / (rx * rx) + y * y / (ry * ry);
    if d > 1. {
        rx *= d.sqrt();
        ry *= d.sqrt();
    }
    let a = rx * rx * (ry * ry) - rx * rx * (y * y) - ry * ry * (x * x);
    let b = rx * rx * (y * y) + ry * ry * (x * x);
    let mut factor = if b > 0. { (a.max(0.) / b).sqrt() } else { 0. };
    if large == sweep {
        factor = -factor;
    }
    let u = factor * rx * y / ry;
    let v = factor * -ry * x / rx;
    let cx = (start[0] + end[0]) / 2. + c * u - s * v;
    let cy = (start[1] + end[1]) / 2. + s * u + c * v;
    let angle = |[x, y]: P, [u, v]: P| {
        let r = (x * u + y * v) / (len(x, y) * len(u, v));
        (if x * v < y * u { -1. } else { 1. }) * r.clamp(-1., 1.).acos()
    };
    let dir = [(x - u) / rx, (y - v) / ry];
    let a0 = angle([1., 0.], dir);
    let mut da = angle(dir, [(-x - u) / rx, (-y - v) / ry]);
    if !sweep && da > 0. {
        da -= TAU;
    } else if sweep && da < 0. {
        da += TAU;
    }
    let n = (da.abs() / (PI * 0.5) + 1.) as usize;
    let h = da / n as f32 / 2.;
    let k = (4. / 3. * if h.abs() < 1e-3 { h * 0.5 } else { (1. - h.cos()) / h.sin() }).abs().copysign(da);
    let rotate = |x: f32, y: f32| [x * c - y * s, x * s + y * c];
    let mut p = emitted;
    let mut handle = start;
    for i in 0..=n {
        let (y, x) = (a0 + da * (i as f32 / n as f32)).sin_cos();
        let [px, py] = rotate(x * rx, y * ry);
        let q = [px + cx, py + cy];
        let [tx, ty] = rotate(-y * rx * k, x * ry * k);
        if i > 0 {
            out.push([p, handle, [q[0] - tx, q[1] - ty], q]);
            p = q;
        }
        handle = [q[0] + tx, q[1] + ty];
    }
}

fn path_curves(mut s: &str) -> Option<Vec<Curves>> {
    let mut paths = vec![];
    let mut curves = vec![];
    let mut cmd = ' ';
    let mut p = [0.; 2];
    let mut start = None;
    let mut control = None;
    loop {
        s = s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
        if s.is_empty() {
            if !curves.is_empty() {
                paths.push(curves);
            }
            // nsvg__addPath prepends to the shape list.
            paths.reverse();
            return Some(paths);
        }
        if paths.len() > 450 {
            return None;
        }
        let c = s.chars().next()?;
        if c.is_ascii_alphabetic() {
            cmd = c;
            s = &s[1..];
        }
        let relative = cmd.is_ascii_lowercase();
        let v = |s: &mut &str, k: usize| Some(scalar(s)? + if relative { p[k] } else { 0. });
        let point = |s: &mut &str| Some([v(s, 0)?, v(s, 1)?]);
        if curves.len() >= 450 {
            return None;
        }
        // NanoSVG stores each shared endpoint once. The command cursor p
        // still uses the requested endpoint for relative coordinates and
        // control points, even when arc conversion rounded the stored one.
        let emitted = curves.last().map_or(p, |curve: &[P; 4]| curve[3]);
        let old = control.take().unwrap_or(p);
        let reflect = || [2. * p[0] - old[0], 2. * p[1] - old[1]];
        let curve = match cmd.to_ascii_uppercase() {
            'M' => {
                if !curves.is_empty() {
                    paths.push(std::mem::take(&mut curves));
                }
                p = point(&mut s)?;
                start = Some(p);
                cmd = if relative { 'l' } else { 'L' };
                continue;
            }
            'A' => {
                start?;
                let radii = [scalar(&mut s)?, scalar(&mut s)?];
                let rotation = scalar(&mut s)?;
                let large = scalar(&mut s)?.abs() > 1e-6;
                let sweep = scalar(&mut s)?.abs() > 1e-6;
                let end = point(&mut s)?;
                arc(&mut curves, p, end, radii, rotation, large, sweep);
                p = end;
                continue;
            }
            'L' => line(emitted, point(&mut s)?),
            'H' => line(emitted, [v(&mut s, 0)?, p[1]]),
            'V' => line(emitted, [p[0], v(&mut s, 1)?]),
            'C' | 'S' => {
                let a = if cmd.eq_ignore_ascii_case(&'c') { point(&mut s)? } else { reflect() };
                let b = point(&mut s)?;
                control = Some(b);
                [emitted, a, b, point(&mut s)?]
            }
            'Q' | 'T' => {
                let q = if cmd.eq_ignore_ascii_case(&'q') { point(&mut s)? } else { reflect() };
                control = Some(q);
                let end = point(&mut s)?;
                let handle = |v: P| std::array::from_fn(|k| v[k] + 2. / 3. * (q[k] - v[k]));
                [emitted, handle(p), handle(end), end]
            }
            'Z' => {
                let first = start.take()?;
                curves.push(line(emitted, first));
                paths.push(std::mem::take(&mut curves));
                p = first;
                cmd = ' ';
                continue;
            }
            _ => return None,
        };
        start?;
        p = curve[3];
        curves.push(curve)
    }
}

fn curves(node: Node<'_, '_>) -> Option<Vec<[P; 4]>> {
    let value = |k| coord(node.attribute(k).unwrap_or("0"));
    let points = match node.tag_name().name() {
        "rect" => {
            let (x, y, w, h) = (value("x")?, value("y")?, value("width")?, value("height")?);
            if w <= 0. || h <= 0. {
                return None;
            }
            let radius =
                |key, other| coord(node.attribute(key).or_else(|| node.attribute(other)).unwrap_or("0")).map(f32::abs);
            let rx = radius("rx", "ry")?.min(w / 2.);
            let ry = radius("ry", "rx")?.min(h / 2.);
            if rx >= 1e-5 && ry >= 1e-4 {
                let (u, v) = (rx * (1. - 0.5522848), ry * (1. - 0.5522848));
                let (r, b) = (x + w, y + h);
                return Some(vec![
                    line([x + rx, y], [r - rx, y]),
                    [[r - rx, y], [r - u, y], [r, y + v], [r, y + ry]],
                    line([r, y + ry], [r, b - ry]),
                    [[r, b - ry], [r, b - v], [r - u, b], [r - rx, b]],
                    line([r - rx, b], [x + rx, b]),
                    [[x + rx, b], [x + u, b], [x, b - v], [x, b - ry]],
                    line([x, b - ry], [x, y + ry]),
                    [[x, y + ry], [x, y + v], [x + u, y], [x + rx, y]],
                ]);
            }
            vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
        }
        "circle" | "ellipse" => {
            let (x, y) = (value("cx")?, value("cy")?);
            let (a, b) = if node.tag_name().name() == "circle" {
                let r = value("r")?;
                (r, r)
            } else {
                (value("rx")?, value("ry")?)
            };
            if a <= 0. || b <= 0. {
                return None;
            }
            let (u, v) = (a * 0.5522848, b * 0.5522848);
            return Some(vec![
                [[x + a, y], [x + a, y + v], [x + u, y + b], [x, y + b]],
                [[x, y + b], [x - u, y + b], [x - a, y + v], [x - a, y]],
                [[x - a, y], [x - a, y - v], [x - u, y - b], [x, y - b]],
                [[x, y - b], [x + u, y - b], [x + a, y - v], [x + a, y]],
            ]);
        }
        "line" => return Some(vec![line([value("x1")?, value("y1")?], [value("x2")?, value("y2")?])]),
        "polygon" | "polyline" => {
            let mut points = vec![];
            let mut values = tokens(node.attribute("points")?);
            while let Some(x) = values.next() {
                if points.len() > 450 {
                    return None;
                }
                points.push([coord(x)?, coord(values.next()?)?]);
            }
            if node.tag_name().name() == "polyline" {
                return Some(points.windows(2).map(|a| line(a[0], a[1])).collect());
            }
            points
        }
        _ => return None,
    };
    Some((0..points.len()).map(|i| line(points[i], points[(i + 1) % points.len()])).collect())
}
type Matrix = [f32; 6];
const ID: Matrix = [1., 0., 0., 1., 0., 0.];
fn multiply([a, b, c, d, x, y]: Matrix, [e, f, g, h, u, v]: Matrix) -> Matrix {
    [a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h, x * e + y * g + u, x * f + y * h + v]
}
fn transform(mut s: &str) -> Option<Matrix> {
    let mut m = ID;
    while !s.trim().is_empty() {
        let (key, rest) = s.split_once('(')?;
        let (mut args, remaining) = rest.split_once(')')?;
        s = remaining;
        let mut values = vec![];
        while !args.trim().is_empty() {
            if values.len() >= 6 {
                return None;
            }
            values.push(scalar(&mut args)?);
        }
        let t = match (key.trim_matches(|c: char| c == ',' || c.is_ascii_whitespace()), values.as_slice()) {
            ("matrix", [a, b, c, d, x, y]) => [*a, *b, *c, *d, *x, *y],
            ("translate", [x, ..]) => [1., 0., 0., 1., *x, *values.get(1).unwrap_or(&0.)],
            ("scale", [x, ..]) => [*x, 0., 0., *values.get(1).unwrap_or(x), 0., 0.],
            ("rotate", [a, ..]) => {
                let (sin, cos) = (*a / 180. * std::f32::consts::PI).sin_cos();
                let x = *values.get(1).unwrap_or(&0.);
                let y = *values.get(2).unwrap_or(&0.);
                multiply(multiply([1., 0., 0., 1., -x, -y], [cos, sin, -sin, cos, 0., 0.]), [1., 0., 0., 1., x, y])
            }
            _ => return None,
        };
        m = multiply(t, m);
    }
    Some(m)
}
fn outline(curves: Curves, origin: P, scale: P, [a, b, c, d, x, y]: Matrix) -> Option<Vec<P>> {
    let mut points = vec![];
    let mut end = None;
    let n = curves.len();
    for (i, curve) in curves.into_iter().enumerate() {
        let [a, b, c, d] = curve
            .map(|[u, v]| [(u * a + v * c + x + origin[0]) * scale[0], -((u * b + v * d + y + origin[1]) * scale[1])]);
        let mut t = 0.;
        let mut prev = a;
        for k in 1..=9 {
            t += 1. / 9.;
            let q = lerp(b, c, t);
            let next =
                if k == 9 && i + 1 < n { d } else { lerp(lerp(lerp(a, b, t), q, t), lerp(q, lerp(c, d, t), t), t) };
            if !next.iter().chain(&prev).all(|v| v.is_finite() && v.abs() <= 100_000.) {
                return None;
            }
            if (prev[0] - next[0]).abs() as f64 >= 0.001 || (prev[1] - next[1]).abs() as f64 >= 0.001 {
                points.push(prev);
                end = Some(next);
            }
            prev = next;
        }
    }
    if let Some(p) = end {
        points.push(p);
    }
    Some(points)
}
fn profiles(paths: Vec<Vec<P>>, stroke: Option<f32>) -> Option<Vec<Vec<[f64; 2]>>> {
    if let Some(width) = stroke {
        let width = width * 1e6;
        if !(0.0..=1e10).contains(&width) {
            return None;
        }
        let mut closed = false;
        let mut rings = vec![];
        for path in paths {
            let pts: Vec<_> = path
                .into_iter()
                .map(|[x, y]| Point::new((x as f64 * 1e6).round() as i64, (y as f64 * 1e6).round() as i64))
                .collect();
            closed = pts.first() == pts.last();
            let end = if closed { EndType::Joined } else { EndType::Square };
            rings.extend(offset_lines(&[Polygon::new(pts)][..], width / 2., Join::new(JoinType::Miter, 2.), end, 0.));
        }
        if !closed {
            rings = union(&rings);
        }
        Some(
            rings
                .into_iter()
                .map(|r| r.points.into_iter().map(|p| [p.x as f64 / 1e6, p.y as f64 / 1e6]).collect())
                .collect(),
        )
    } else {
        Some(
            paths
                .into_iter()
                .map(|mut path| {
                    path.pop();
                    path.into_iter().map(|p| p.map(f64::from)).collect()
                })
                .collect(),
        )
    }
}
fn mesh(mut rings: Vec<Vec<[f64; 2]>>) -> Option<IndexedTriangleSet> {
    let mut largest = 0.;
    let mut outer = 0;
    for (i, r) in rings.iter().enumerate() {
        let min = r.iter().map(|p| p[0]).fold(0., f64::min);
        let area = r
            .iter()
            .zip(r.iter().cycle().skip(1))
            .map(|(p, q)| (q[0] + p[0] - 2. * min) * (q[1] - p[1]) / 2.)
            .sum::<f64>()
            .abs();
        if area > largest {
            largest = area;
            outer = i;
        }
    }
    rings.get(outer)?;
    rings[..=outer].rotate_right(1);
    let lengths: Vec<_> = rings.iter().map(Vec::len).collect();
    let uv: Vec<_> = rings.into_iter().flatten().collect();
    let faces = orca_occt::prism_wires(&uv, &lengths, 10.)?;
    let vertices = uv.iter().flat_map(|&[x, y]| [0., 10.].map(|z| [x as f32, y as f32, z])).collect();
    let its = IndexedTriangleSet::new(vertices, faces).ok()?.repair_stl_facets();
    (!its.indices().is_empty()).then_some(its)
}
pub(super) fn parse(doc: &Document<'_>, path: &Path) -> Option<Model> {
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let mut w = coord(root.attribute("width").unwrap_or("0"))?;
    let mut h = coord(root.attribute("height").unwrap_or("0"))?;
    let [x, y, a, b] = if let Some(view) = root.attribute("viewBox") {
        let mut it = tokens(view);
        [coord(it.next()?)?, coord(it.next()?)?, coord(it.next()?)?, coord(it.next()?)?]
    } else {
        [0., 0., w, h]
    };
    if w == 0. {
        w = a;
    }
    if h == 0. {
        h = b;
    }
    if a <= 0. || b <= 0. || w <= 0. || h <= 0. {
        return None;
    }
    let aspect = root.attribute("preserveAspectRatio").unwrap_or("xMidYMid meet");
    let mut scale = [w / a, h / b];
    let mut origin = [-x, -y];
    if aspect != "none" {
        let k = if aspect.contains("slice") { scale[0].max(scale[1]) } else { scale[0].min(scale[1]) };
        scale = [k, k];
        for (i, axis) in ["x", "Y"].into_iter().enumerate() {
            let diff = [w - a * k, h - b * k][i];
            let align = if aspect.contains(&format!("{axis}Max")) {
                diff
            } else if aspect.contains(&format!("{axis}Min")) {
                0.
            } else {
                diff * 0.5
            };
            origin[i] += align / k;
        }
    }
    let scale = scale.map(|s| s * (1. / (1f32 / 25.4 * 96.)));
    let mut model = Model::default();
    let obj = model.add_object();
    obj.input_file = path.to_string_lossy().into_owned();
    let mut budget = 50000usize;
    for node in root.descendants().filter(Node::is_element) {
        if node.ancestors().any(|p| {
            matches!(p.tag_name().name(), "defs" | "clipPath" | "mask" | "symbol" | "metadata" | "title" | "desc")
        }) {
            continue;
        }
        if matches!(node.tag_name().name(), "svg" | "g" | "style" | "use")
            || node.tag_name().namespace() == Some("http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd")
        {
            continue;
        }
        let mut matrix = ID;
        let mut filled = true;
        let mut width = 1.;
        let ancestors: Vec<_> = node.ancestors().filter(Node::is_element).take(65).collect();
        if ancestors.len() > 64 {
            return None;
        }
        for n in ancestors.into_iter().rev() {
            for attr in n.attributes() {
                let mut apply = |key: &str, val: &str| -> Option<()> {
                    match key.trim() {
                        "fill" => filled = val.trim() != "none",
                        "stroke-width" => width = coord(val.trim())?,
                        "transform" => matrix = multiply(transform(val)?, matrix),
                        _ => {}
                    }
                    Some(())
                };
                if attr.name() == "style" {
                    for (key, val) in attr.value().split(';').filter_map(|v| v.split_once(':')) {
                        apply(key, val)?;
                    }
                } else {
                    apply(attr.name(), attr.value())?;
                }
            }
        }
        let [a, b, c, d, _, _] = matrix;
        let stroke = (!filled).then_some(
            width * (((a * a + c * c).sqrt() + (b * b + d * d).sqrt()) * 0.5) * ((scale[0] + scale[1]) * 0.5),
        );
        let curves =
            if node.tag_name().name() == "path" { path_curves(node.attribute("d")?)? } else { vec![curves(node)?] };
        let mut paths = vec![];
        for c in curves {
            let pts = outline(c, origin, scale, matrix)?;
            budget = budget.checked_sub(pts.len())?;
            if !pts.is_empty() {
                paths.push(pts);
            }
        }
        if paths.is_empty() {
            continue;
        }
        let rings = profiles(paths, stroke)?;
        if rings.is_empty() {
            continue;
        }
        // from_stl computes statistics before ModelVolume centers the f32 vertices.
        let mesh = orca_mesh::TriangleMesh::new(mesh(rings)?);
        let stats = *mesh.stats();
        let n = obj.volumes.len();
        let source = obj.input_file.clone();
        let v = obj.add_volume(mesh.into_its(), Kind::ModelPart);
        v.loaded_stats = Some(stats);
        v.name = format!("part_{}", n + 1);
        v.source.input_file = source;
        v.source.object_idx = Some(0);
        v.source.volume_idx = Some(n)
    }
    (!obj.volumes.is_empty()).then_some(model)
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn adjacent_arcs_share_the_emitted_endpoint() {
    let paths = path_curves("M13.84,50.354a19.7,19.7,0,0,0,13.883,5.79A19.944,19.944,0,0,0,41.858,22.182Z").unwrap();
    let curves = &paths[0];
    assert_eq!(curves[0][3], [27.722998, 56.144]);
    assert_eq!(curves[1][0], curves[0][3]);
}

#[test]
fn separate_strokes_are_not_holes() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="0.85"><path d="M5 9h14M5 15h14"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("equal.svg")).unwrap();
    let parts = &model.objects[0].volumes;
    assert_eq!(parts.len(), 1);
    let stats = parts[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 48);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(stats.open_edges, 0);
}

#[test]
fn nested_same_winding_leaves_outer_walls_open() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h49v17h-49Z M1 1h47v15h-47Z"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("nested.svg")).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 212);
    assert_eq!(stats.open_edges, 72);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(format!("{:.6}", stats.volume), "12603.335938");
}

#[test]
fn crossed_wires_leave_only_prism_walls() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h23v28h-23ZM2 2h23v28h-23Z"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("crossing.svg")).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 144);
    assert_eq!(stats.open_edges, 144);
    assert_eq!(stats.number_of_parts, 2);
    assert_eq!(format!("{:.6}", stats.volume), "8586.659180");
}

#[test]
fn a_crossing_within_one_wire_skips_its_caps() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0L20 10L0 10L23 0Z"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("bow.svg")).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 72);
    assert_eq!(stats.open_edges, 72);
    assert_eq!(stats.number_of_parts, 1);
    assert_eq!(format!("{:.6}", stats.volume), "99.999992");
}

#[test]
fn nested_wire_preserves_bound_corner_triangles() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h5v6h-5ZM1 1h3v4h-3Z"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("corners.svg")).unwrap();
    let stats = model.objects[0].volumes[0].loaded_stats.unwrap();
    assert_eq!(stats.number_of_facets, 220);
    assert_eq!(stats.open_edges, 64);
    assert_eq!(model.objects[0].volumes[0].mesh.indices()[144], [35, 36, 39]);
}

#[test]
fn off_center_wire_keeps_surrounded_faces() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h20v11h-20ZM1 1h1v3h-1Z"/></svg>"#;
    let doc = Document::parse(svg).unwrap();
    let model = parse(&doc, Path::new("offset.svg")).unwrap();
    let mesh = &model.objects[0].volumes[0].mesh;
    assert_eq!(mesh.indices().len(), 266);
    assert_eq!(&mesh.indices()[168..171], &[[144, 50, 60], [144, 48, 50], [144, 6, 48]]);
}
