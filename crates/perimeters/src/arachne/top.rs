//! One-wall top surfaces. The full pass can replace an outer bead widened by the single pass.
use super::*;
use orca_arachne::Junction;

fn outlines(polys: &[ExPolygon]) -> Vec<Polygon> {
    polys.iter().flat_map(ExPolygon::contours).cloned().collect()
}
fn centerline(line: &ExtrusionLine) -> Polyline {
    Polyline::new(line.to_points())
}
fn footprint(lines: &[ExtrusionLine]) -> Vec<Polygon> {
    let mut bands = vec![];
    for line in lines {
        for pair in line.junctions.windows(2) {
            let width = pair[0].width.max(pair[1].width);
            if width > 0 {
                bands.extend(offset_lines(
                    &Polyline::new(vec![pair[0].p, pair[1].p]),
                    width as f32 / 2.,
                    Join::SQUARE,
                    EndType::Butt,
                    0.,
                ))
            }
        }
    }
    union(&bands)
}
impl PerimeterGenerator<'_> {
    fn top_area(&self, contour: &[ExPolygon]) -> Option<Vec<ExPolygon>> {
        let s = self.scale;
        let width = self.inner.scaled_width(s);
        let spacing = self.outer.scaled_spacing(s);
        let min = (spacing as f32 / 4. + s.scale(0.00001) as f32)
            .max(s.scale(self.region.min_width_top_surface.abs_value(s.unscaled(width))) as f32 / 4.);
        let mut bbox = contour.extents();
        bbox.offset(s.scaled_epsilon());
        let mut top = diff_ex(contour, &self.upper_clip(bbox));
        if top.is_empty() {
            return None;
        }
        if let Some(lower) = self.lower {
            let bridges = offset_ex(
                &diff_ex(&top, &clip_all_to_bbox(lower, bbox, false)),
                spacing.max(width) as f32,
                Join::MITER,
            );
            top = diff_ex(&top, &bridges)
        }
        Some(intersection_ex(&offset2_ex(&top, -min, min + (width as f64 * 0.85) as f32, Join::MITER), contour))
    }
    pub(super) fn top_walls(
        &self,
        last: &[ExPolygon],
        count: usize,
        inset: Coord,
        params: &WallParams,
        mut walls: WallToolPaths,
        mut fill: Vec<ExPolygon>,
    ) -> Result<(WallToolPaths, Vec<ExPolygon>, Vec<ExPolygon>), PerimeterError> {
        let s = self.scale;
        let width = self.inner.scaled_width(s);
        let es = self.outer.scaled_spacing(s);
        let inner = self.inner.scaled_spacing(s);
        let tol = es / 10;
        let generate =
            || WallToolPaths::generate(&outlines(last), [es, inner], count, inset, self.layer_height, params, s);
        let mut full = None;
        if walls.toolpaths.iter().flatten().flat_map(|l| &l.junctions).any(|j| j.width > es + 2 * tol) {
            let nominal = offset_ex(last, -((es + inset) as f32), Join::MITER);
            if let Some(area) = self.top_area(&nominal) {
                let reference = generate()?;
                if let Some(first) = reference.toolpaths.first().filter(|l| !l.is_empty()) {
                    let zone = offset_ex(&area, es as f32, Join::MITER);
                    let reference_lines: Vec<_> = first.iter().map(centerline).collect();
                    let single: Vec<_> = walls.toolpaths.iter().flatten().map(centerline).collect();
                    let mut off =
                        diff_pl(&single, &offset_lines(&reference_lines, tol as f32, Join::SQUARE, EndType::Butt, 0.));
                    if !zone.is_empty() {
                        off = diff_pl(&off, &zone)
                    }
                    if off.iter().map(MultiPoint::length).sum::<f64>() > width as f64 {
                        walls.toolpaths = vec![first.clone()];
                        fill = diff_ex_with(&nominal, &footprint(first), Safety::Offset)
                    }
                }
                full = Some(reference);
            }
        }
        let Some(mut top) = self.top_area(&fill) else {
            let result = match full {
                Some(w) => w,
                None => generate()?,
            };
            let contour = union_ex(&result.inner_contour);
            return Ok((result, contour, vec![]));
        };
        let replace = self.replace_top();
        let region = if replace { fill } else { diff_ex(&fill, &top) };
        let polys = outlines(&offset_ex(&region, inset as f32, Join::MITER));
        let mut more = WallToolPaths::generate(&polys, [inner; 2], count - 1, 0, self.layer_height, params, s)?;
        if replace {
            let kept = clip_top(&mut more.toolpaths, &top, width, s);
            if !kept.is_empty() {
                top = diff_ex(&top, &kept)
            }
        }
        if !walls.toolpaths.is_empty() {
            for l in more.toolpaths.iter_mut().flatten() {
                l.inset += 1
            }
        }
        if !replace && walls.toolpaths.len() == 1 {
            let outer_touch = if self.region.precise_outer_wall && self.region.wall_sequence == WallSequence::InnerOuter
            {
                es + inner / 2
            } else {
                (es + inner) / 2
            };
            renumber(&walls.toolpaths[0], &mut more.toolpaths, outer_touch, inner, s.scaled(0.001));
        }
        walls.toolpaths.extend(more.toolpaths);
        Ok((walls, union_ex_with(&top, &more.inner_contour), top))
    }
}
fn renumber(outer: &[ExtrusionLine], groups: &mut Vec<Vec<ExtrusionLine>>, first: Coord, inner: Coord, epsilon: Coord) {
    let lines: Vec<_> = std::mem::take(groups).into_iter().flatten().filter(|l| !l.junctions.is_empty()).collect();
    let mut depths = vec![0; lines.len()];
    for (i, l) in lines.iter().enumerate() {
        if l.inset == 1 && outer.iter().any(|o| touches(o, l, first + epsilon)) {
            depths[i] = 1
        }
    }
    for level in 1.. {
        let mut found = false;
        for (i, l) in lines.iter().enumerate() {
            if l.inset == level + 1
                && lines.iter().enumerate().any(|(j, p)| depths[j] == level && touches(p, l, inner + epsilon))
            {
                depths[i] = level + 1;
                found = true
            }
        }
        if !found {
            break;
        }
    }
    let mut frontier: Vec<_> = (0..lines.len()).filter(|&i| depths[i] > 0).collect();
    while !frontier.is_empty() {
        let mut next = vec![];
        for (i, l) in lines.iter().enumerate() {
            if depths[i] == 0
                && let Some(max) =
                    frontier.iter().filter(|&&j| touches(&lines[j], l, inner + epsilon)).map(|&j| depths[j]).max()
            {
                depths[i] = max + 1;
                next.push(i)
            }
        }
        frontier = next;
    }
    for (mut line, d) in lines.into_iter().zip(depths) {
        if d != 0 {
            line.inset = d
        }
        if groups.len() < line.inset {
            groups.resize_with(line.inset, Vec::new)
        }
        groups[line.inset - 1].push(line)
    }
}
fn clip_top(groups: &mut [Vec<ExtrusionLine>], top: &[ExPolygon], width: Coord, s: Scale) -> Vec<Polygon> {
    let zone = offset_ex(top, width as f32 / 2., Join::MITER);
    let clip = zone.paths().map(|p| p.iter().map(|q| z::Point64::new_z(q.x, q.y, 0)).collect()).collect();
    let mut bands = vec![];
    for group in groups {
        for l in std::mem::take(group) {
            let line = centerline(&l);
            let over: f64 = intersection_pl(&line, top).iter().map(MultiPoint::length).sum();
            if over <= 0. {
                group.push(l);
                continue;
            }
            if over >= line.length() - s.scaled_epsilon() {
                continue;
            }
            let mut pieces = clip_raw(&l, &clip, z::ClipType::Difference);
            let same = |a: &z::Point64, b: &z::Point64| {
                (a.x - b.x).abs() as f64 <= s.scaled_epsilon() && (a.y - b.y).abs() as f64 <= s.scaled_epsilon()
            };
            for i in 0..pieces.len() {
                if i >= pieces.len() {
                    break;
                }
                let mut j = i + 1;
                while j < pieces.len() {
                    let (left, right) = pieces.split_at_mut(j);
                    let a = &mut left[i];
                    let b = &mut right[0];
                    if same(&a[0], &b[0]) || same(&a[0], b.last().unwrap()) {
                        a.reverse()
                    }
                    if same(a.last().unwrap(), b.last().unwrap()) {
                        b.reverse()
                    }
                    if same(a.last().unwrap(), &b[0]) {
                        a.extend_from_slice(&b[1..]);
                        pieces.remove(j);
                        j = i + 1
                    } else {
                        j += 1
                    }
                }
            }
            let remaining: f64 = pieces
                .iter()
                .map(|p| {
                    p.windows(2)
                        .map(|q| Point::new(q[0].x, q[0].y).distance_to(Point::new(q[1].x, q[1].y)))
                        .sum::<f64>()
                })
                .sum();
            if line.length() - remaining < 2. * width as f64 {
                let max = l.junctions.iter().map(|j| j.width).max().unwrap_or_default();
                bands.extend(offset_lines(&line, max as f32 / 2., Join::SQUARE, EndType::Butt, 0.));
                group.push(l);
                continue;
            }
            for path in pieces {
                let clipped = ExtrusionLine {
                    inset: l.inset,
                    odd: l.odd,
                    closed: false,
                    junctions: path
                        .into_iter()
                        .map(|p| Junction { p: Point::new(p.x, p.y), width: p.z, perimeter_index: l.inset })
                        .collect(),
                };
                if clipped.junctions.len() >= 2 && clipped.length() >= width {
                    group.push(clipped)
                }
            }
        }
    }
    bands
}
