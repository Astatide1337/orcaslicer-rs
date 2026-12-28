//! PerimeterGenerator.cpp extra perimeters on overhangs.
use crate::{PerimeterError, PerimeterGenerator, Perimeters, reconnect_polylines};
use orca_geometry::*;
use orca_toolpath::*;

fn outlines(p: &[Polygon]) -> Vec<Polyline> {
    p.iter().filter_map(|p| p.split_at_index(0)).collect()
}
fn combine(mut a: Vec<Polygon>, b: &[Polygon]) -> Vec<Polygon> {
    a.extend_from_slice(b);
    union(&a)
}
fn unsupported_distance(real: &[Polygon], anchors: &[Polygon], s: Scale) -> f64 {
    let lines: Vec<_> =
        diff_pl(&outlines(&diff(real, anchors)), &offset(anchors, s.scaled_epsilon() as f32, Join::MITER))
            .iter()
            .flat_map(MultiPoint::lines)
            .collect();
    if lines.is_empty() {
        return 0.;
    }
    let mut directions = std::collections::HashSet::new();
    let mut min = f64::MAX;
    for l in &lines {
        let normal = l.normal();
        let len = l.length();
        let x = normal.x as f64 / len;
        let y = normal.y as f64 / len;
        if directions.insert((y.atan2(x) * 1000.).ceil() as i32) {
            let mut cost = 0.;
            for line in &lines {
                let v = line.vector();
                cost += (v.x as f64 * x + v.y as f64 * y).abs()
            }
            min = min.min(cost)
        }
    }
    min
}
fn ends(p: &ExtrusionPath) -> [Point; 2] {
    [p.polyline.points[0].xy(), p.polyline.points.last().unwrap().xy()]
}
fn touches(a: &Polyline, b: &Polyline, limit: f64) -> bool {
    let near = |a: &Polyline, b: &Polyline| a.points.iter().any(|&p| b.lines().any(|l| l.distance_to(p) < limit));
    near(a, b) || near(b, a)
}
fn sort_extra(mut paths: Vec<ExtrusionPath>, lower: &[Polygon], spacing: f64) -> Vec<ExtrusionPath> {
    if paths.is_empty() {
        return paths;
    }
    let inside = |p: Point| {
        lower.iter().filter(|l| l.contains(p, false)).count() % 2 == 1
            || lower.iter().any(|l| l.lines().any(|edge| edge.distance_to_squared(p) == 0.))
    };
    let anchored = |path: &ExtrusionPath| ends(path).into_iter().any(inside);
    let [a, b] = ends(&paths[0]);
    if a == b && !intersection_pl(&paths[0].polyline.to_polyline(), lower).is_empty() {
        // The comparison is assigned to a double in C++, so the running minimum is 0 or 1.
        let mut best = f64::MAX;
        let mut start = 0;
        for (i, p) in paths[0].polyline.points.iter().enumerate() {
            let q = p.xy();
            let distance = lower.iter().flat_map(MultiPoint::lines).map(|l| l.distance_to(q)).fold(f64::MAX, f64::min);
            if (if inside(q) { -distance } else { distance }) < best {
                best = 1.;
                start = i
            }
        }
        paths[0].polyline.points.rotate_left(start);
    } else {
        paths.reverse()
    }
    paths.sort_by_key(|p| !anchored(p));
    let mut ready: Vec<_> = paths.iter().map(anchored).collect();
    let lines: Vec<_> = paths.iter().map(|p| p.polyline.to_polyline()).collect();
    let mut deps: Vec<Vec<usize>> =
        (0..lines.len()).map(|i| (0..i).filter(|&j| touches(&lines[i], &lines[j], spacing * 1.5)).collect()).collect();
    loop {
        let mut changed = false;
        for i in 0..deps.len() {
            if !ready[i] && deps[i].iter().any(|&j| ready[j]) {
                for j in std::mem::take(&mut deps[i]) {
                    if ready[j] { deps[i].push(j) } else { deps[j].push(i) }
                }
                ready[i] = true;
                changed = true
            }
        }
        if !changed {
            break;
        }
    }
    let mut pos = ends(&paths[0])[0];
    let mut paths: Vec<_> = paths.into_iter().map(Some).collect();
    let mut result: Vec<ExtrusionPath> = vec![];
    loop {
        let mut best = f64::MAX;
        let mut selected = None;
        for (i, p) in paths.iter().enumerate() {
            if let Some(p) = p
                && deps[i].is_empty()
            {
                for (j, q) in ends(p).into_iter().enumerate() {
                    let distance = (pos - q).norm_squared();
                    if distance < best {
                        best = distance;
                        selected = Some((i, j == 1))
                    }
                }
            }
        }
        let Some((i, reverse)) = selected else { break };
        let mut path = paths[i].take().unwrap();
        if reverse {
            path.reverse()
        }
        pos = ends(&path)[1];
        for list in &mut deps {
            list.retain(|&j| j != i)
        }
        if let Some(prev) = result.last_mut()
            && (ends(prev)[1] - ends(&path)[0]).norm_squared() < spacing * spacing * 4.
        {
            prev.polyline.points.append(&mut path.polyline.points)
        } else {
            result.push(path)
        }
    }
    result.retain(|p| p.length() > 3. * spacing);
    result
}
impl PerimeterGenerator<'_> {
    pub(crate) fn append_fill(
        &self,
        out: &mut Perimeters,
        infill: Vec<ExPolygon>,
        grown: Option<&[Polygon]>,
    ) -> Result<(), PerimeterError> {
        let Some(grown) = grown.filter(|_| {
            !self.spiral
                && self.lower.is_some()
                && self.region.extra_perimeters_on_overhangs
                && self.region.wall_loops > 0
        }) else {
            out.fill.append(infill, SurfaceType::Internal);
            return Ok(());
        };
        let mut bbox = infill.extents();
        bbox.offset(self.scale.scaled_epsilon());
        let lower = clip_all_to_bbox(grown, bbox, false);
        let overhangs = diff(&infill, &lower);
        if overhangs.is_empty() {
            out.fill.append(infill, SurfaceType::Internal);
            return Ok(());
        }
        let flow = self.overhang;
        let attr = ExtrusionAttributes {
            role: ExtrusionRole::OverhangPerimeter,
            width: flow.width,
            height: flow.height,
            mm3_per_mm: flow.mm3_per_mm()?,
        };
        let spacing = flow.scaled_spacing(self.scale) as f64;
        let width = flow.scaled_width(self.scale) as f64;
        let anchor_size =
            self.scale.scaled(3.).min(flow.scaled_spacing(self.scale) * Coord::from(self.region.wall_loops + 1));
        let anchors = intersection(&infill, &lower);
        let inset = diff(&anchors, &offset(&overhangs, (anchor_size as f64 + 0.1 * width) as f32, Join::SQUARE));
        let area = diff(&infill, &inset);
        out.fill.append(infill, SurfaceType::Internal);
        let mut unfilled = vec![];
        let mut extra = vec![];
        let mut has_region = false;
        for region in union_ex(&area) {
            let cover: Vec<_> = region.contours().cloned().collect();
            let real = intersection(&cover, &overhangs);
            if real.is_empty() {
                unfilled.extend(cover);
                continue;
            }
            has_region = true;
            let expanded = offset(&cover, (1.1 * spacing) as f32, Join::MITER);
            let reduced = offset(&cover, (-0.1 * spacing) as f32, Join::MITER);
            let anchor = intersection(&expanded, &inset);
            let hull = convex_hull(anchor.iter().flat_map(|p| p.points.iter().copied()).collect());
            let outside: f64 = diff(&real, &hull).iter().map(Polygon::area).sum();
            if outside < 0.2 * real.iter().map(Polygon::area).sum::<f64>()
                && unsupported_distance(&real, &anchors, self.scale)
                    < real.iter().map(MultiPoint::length).sum::<f64>() * 0.2
            {
                unfilled.extend(cover);
                continue;
            }
            let mut polygon = offset(
                &combine(offset(&cover, (0.1 * spacing) as f32, Join::MITER), &anchor),
                (-0.6 * spacing) as f32,
                Join::MITER,
            );
            let mut paths = vec![];
            let mut emit = |lines| paths.extend(reconnect_polylines(lines, spacing).iter().map(|l| attr.path(l)));
            let mut continuation = 2;
            while continuation >= 0 {
                let prev = polygon;
                let perimeter = intersection_pl(&outlines(&prev), &reduced);
                polygon =
                    intersection(&offset(&combine(prev.clone(), &anchor), -(spacing as f32), Join::MITER), &expanded);
                if polygon.is_empty() {
                    let small = intersection(&offset(&prev, (-0.3 * spacing) as f32, Join::MITER), &expanded);
                    let gaps = if small.is_empty() {
                        offset_ex(&prev, (spacing * 0.5) as f32, Join::MITER)
                    } else {
                        emit(perimeter);
                        small.into_iter().map(|contour| ExPolygon { contour, holes: vec![] }).collect()
                    };
                    let mut fills = vec![];
                    for gap in gaps {
                        fills.extend(
                            gap.medial_axis(0.75 * width, 3. * spacing, self.scale)?.into_iter().map(|p| p.path),
                        )
                    }
                    if !fills.is_empty() {
                        emit(intersection_pl(&fills, &reduced))
                    }
                    break;
                }
                emit(perimeter);
                if intersection(&polygon, &real).is_empty() {
                    continuation -= 1
                }
                if prev == polygon {
                    break;
                }
            }
            unfilled.extend(combine(offset(&polygon, (0.5 * spacing) as f32, Join::MITER), &anchor));
            extra.extend(sort_extra(paths, &lower, spacing).into_iter().map(ExtrusionEntity::Path));
        }
        if has_region {
            if let Some(ExtrusionEntity::Collection(island)) = out.loops.entities.last_mut() {
                extra.append(&mut island.entities);
                island.entities = extra
            }
            let filled = diff(&area, &union(&unfilled));
            for surface in std::mem::take(&mut out.fill.surfaces) {
                out.fill.append_from(diff_ex(&surface.expolygon, &filled), &surface)
            }
        }
        Ok(())
    }
}
