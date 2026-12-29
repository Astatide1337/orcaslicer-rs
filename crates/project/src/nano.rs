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
fn path_curves(mut s: &str) -> Option<Vec<[P; 4]>> {
    let mut curves = vec![];
    let mut cmd = ' ';
    let mut p = [0.; 2];
    let mut start = None;
    let mut control = None;
    loop {
        s = s.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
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
        let old = control.take().unwrap_or(p);
        let reflect = || [2. * p[0] - old[0], 2. * p[1] - old[1]];
        let curve = match cmd.to_ascii_uppercase() {
            'M' if start.is_none() => {
                p = point(&mut s)?;
                start = Some(p);
                cmd = if relative { 'l' } else { 'L' };
                continue;
            }
            'L' => line(p, point(&mut s)?),
            'H' => line(p, [v(&mut s, 0)?, p[1]]),
            'V' => line(p, [p[0], v(&mut s, 1)?]),
            'C' | 'S' => {
                let a = if cmd.eq_ignore_ascii_case(&'c') { point(&mut s)? } else { reflect() };
                let b = point(&mut s)?;
                control = Some(b);
                [p, a, b, point(&mut s)?]
            }
            'Q' | 'T' => {
                let q = if cmd.eq_ignore_ascii_case(&'q') { point(&mut s)? } else { reflect() };
                control = Some(q);
                let end = point(&mut s)?;
                let handle = |v: P| std::array::from_fn(|k| v[k] + 2. / 3. * (q[k] - v[k]));
                [p, handle(p), handle(end), end]
            }
            'Z' if s.trim().is_empty() => {
                curves.push(line(p, start?));
                return Some(curves);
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
        "rect" if node.attribute("rx").is_none() && node.attribute("ry").is_none() => {
            let (x, y, w, h) = (value("x")?, value("y")?, value("width")?, value("height")?);
            if w <= 0. || h <= 0. {
                return None;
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
        "path" => return path_curves(node.attribute("d")?),
        "polygon" => {
            let mut points = vec![];
            let mut values = tokens(node.attribute("points")?);
            while let Some(x) = values.next() {
                if points.len() > 450 {
                    return None;
                }
                points.push([coord(x)?, coord(values.next()?)?]);
            }
            points
        }
        _ => return None,
    };
    Some((0..points.len()).map(|i| line(points[i], points[(i + 1) % points.len()])).collect())
}
fn outline(node: Node<'_, '_>, origin: P, scale: f32) -> Option<Vec<P>> {
    let mut points = vec![];
    for curve in curves(node)? {
        let [a, b, c, d] = curve.map(|p| [(p[0] + origin[0]) * scale, -((p[1] + origin[1]) * scale)]);
        let mut t = 0.;
        let mut prev = a;
        for k in 1..=9 {
            t += 1. / 9.;
            let q = lerp(b, c, t);
            let next = if k == 9 { d } else { lerp(lerp(lerp(a, b, t), q, t), lerp(q, lerp(c, d, t), t), t) };
            if (prev[0] - next[0]).abs() >= 0.001 || (prev[1] - next[1]).abs() >= 0.001 {
                points.push(prev)
            }
            prev = next;
        }
    }
    Some(points)
}
fn mesh(points: &[P]) -> Option<IndexedTriangleSet> {
    let uv: Vec<_> = points.iter().map(|p| p.map(f64::from)).collect();
    let mut faces = orca_occt::prism(&uv, 10.)?;
    let mut vertices = vec![];
    let mut index = vec![None; 2 * points.len()];
    for f in &mut faces {
        for v in f {
            let [x, y] = points[*v / 2];
            let z = if *v % 2 == 0 { 0. } else { 10. };
            *v = *index[*v].get_or_insert_with(|| {
                vertices.push([x, y, z]);
                vertices.len() - 1
            });
        }
    }
    IndexedTriangleSet::new(vertices, faces).ok()
}
pub(super) fn parse(doc: &Document<'_>, path: &Path) -> Option<Model> {
    let root = doc.root_element();
    if root.tag_name().name() != "svg" || root.attribute("preserveAspectRatio").is_some() {
        return None;
    }
    let w = coord(root.attribute("width")?)?;
    let h = coord(root.attribute("height")?)?;
    let [x, y, a, b] = if let Some(view) = root.attribute("viewBox") {
        let mut it = tokens(view);
        [coord(it.next()?)?, coord(it.next()?)?, coord(it.next()?)?, coord(it.next()?)?]
    } else {
        [0., 0., w, h]
    };
    if a <= 0. || b <= 0. || w <= 0. || h <= 0. {
        return None;
    }
    let scale = (w / a).min(h / b);
    let origin = [-x + (w - a * scale) * 0.5 / scale, -y + (h - b * scale) * 0.5 / scale];
    let scale = scale * (1. / (1f32 / 25.4 * 96.));
    let mut model = Model::default();
    let obj = model.add_object();
    obj.input_file = path.to_string_lossy().into_owned();
    let mut budget = 50000usize;
    for node in root.children().filter(Node::is_element) {
        if node.attribute("transform").is_some()
            || node.attribute("style").is_some()
            || node.attribute("fill").or(root.attribute("fill")) == Some("none")
        {
            return None;
        }
        let points = outline(node, origin, scale)?;
        budget = budget.checked_sub(points.len())?;
        let its = mesh(&points)?;
        let n = obj.volumes.len();
        let source = obj.input_file.clone();
        let v = obj.add_volume(its, Kind::ModelPart);
        v.name = format!("part_{}", n + 1);
        v.source.input_file = source;
        v.source.object_idx = Some(0);
        v.source.volume_idx = Some(n)
    }
    (!obj.volumes.is_empty()).then_some(model)
}
