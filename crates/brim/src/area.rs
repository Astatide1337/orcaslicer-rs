//! Brim.cpp, outer_inner_brim_area and instance ownership.
use super::*;
use BrimType::*;

fn sides(c: &PrintObjectConfig) -> (bool, bool) {
    let inner = matches!(c.brim_type, InnerOnly | OuterAndInner)
        || (matches!(c.brim_type, Ear | Painted) && !c.brim_ears_outer_only);
    (inner, !matches!(c.brim_type, InnerOnly | NoBrim))
}
fn shifted(src: &[ExPolygon], shift: Point) -> impl Iterator<Item = ExPolygon> + '_ {
    src.iter().cloned().map(move |mut e| {
        e.translate(shift);
        e
    })
}

fn object_area(
    plate: &Plate<'_>,
    o: &Object<'_>,
    outline: &[ExPolygon],
) -> (Vec<ExPolygon>, Vec<ExPolygon>, Vec<ExPolygon>) {
    let c = o.config;
    let scale = plate.scale;
    let (inner, outer) = sides(c);
    let gap = scale.scale(c.brim_object_gap) as f32;
    let step = plate.spacing();
    let mm = scale.unscaled(plate.flow.scaled_spacing(scale));
    let even = |w: f64| scale.scale((w / mm / 2.).floor() * mm * 2.) as f32;
    let round = plate.round();
    let mut area = vec![];
    let mut blocked = vec![];
    let auto = c.brim_type == AutoBrim;
    let painted = (c.brim_type == Painted).then(|| ears::painted(o, outline, scale));
    let ears = |p: &[ExPolygon], w: f32, out| {
        ears::automatic(
            p,
            (w - gap - step) as Coord,
            scale.scaled(c.brim_ears_detection_length),
            c.brim_ears_max_angle,
            out,
        )
    };
    for group in &o.groups {
        let width = even(if auto { auto_width(group, o.adhesion, o.max_speed, scale) } else { c.brim_width });
        let clipped;
        let slices = if o.use_efc() {
            clipped = intersection_ex(outline, group.slices);
            &clipped
        } else {
            group.slices
        };
        for e in slices {
            let mut w = width;
            if auto {
                if (w as f64) < scale.scale(5.)
                    && group.height > 10.
                    && e.area() / e.contour.length() < scale.scale(1.1) as f32 as f64
                    && w < step
                {
                    w += even(5.);
                }
                let size = BoundingBox::from_points(&e.contour.points, false).size();
                w = w.min(size.x.max(size.y) as f32);
            }
            w = (w / step / 2.).floor() * step * 2.;
            let mut holes = e.holes.clone();
            for h in &mut holes {
                h.points.reverse();
            }
            if outer {
                let base = offset_ex(std::slice::from_ref(&e.contour), gap, round);
                let brim = match &painted {
                    Some(p) => p.clone(),
                    None if c.brim_type == Ear => ears(&base, w, true),
                    None => offset_ex(&base, w, round),
                };
                area.extend(diff_ex(&brim, &base));
            } else {
                blocked.extend(diff_ex(&offset_polygon(&e.contour, step, Join::MITER), &holes));
            }
            if inner {
                let base = offset_ex(&holes, -width - gap, Join::MITER);
                let brim = match &painted {
                    Some(p) => p.clone(),
                    None if c.brim_type == Ear => ears(&offset_ex(&holes, -gap, Join::MITER), width, false),
                    None => offset_ex(&holes, -gap, Join::MITER),
                };
                area.extend(intersection_ex(&diff_ex(&brim, &base), &holes));
            } else {
                blocked.extend(diff_ex(&holes, &offset_ex(&holes, -step, Join::MITER)));
            }
        }
    }
    let islands = offset_ex(outline, gap, round);
    blocked.extend_from_slice(&islands);
    (area, blocked, islands)
}

fn support_area(o: &Object<'_>, step: f32) -> Vec<ExPolygon> {
    let (inner, outer) = sides(o.config);
    let mut blocked = vec![];
    let wrap = |contour: Polygon| ExPolygon { contour, holes: vec![] };
    let Some(tree) = o.support.tree else { return o.support.fills.iter().cloned().map(wrap).collect() };
    for e in tree {
        if !outer {
            blocked.extend(diff_ex(&offset_polygon(&e.contour, step, Join::MITER), &e.holes));
        }
        if !inner && !outer {
            blocked.extend(offset_ex(&e.holes, -step, Join::MITER));
        } else {
            blocked.extend(offset_ex(std::slice::from_ref(&e.contour), 0., Join::MITER));
        }
        blocked.push(wrap(e.contour.clone()));
    }
    blocked
}

fn exclusions(plate: &Plate<'_>, o: &Object<'_>) -> Vec<ExPolygon> {
    let footprints: Vec<_> = o
        .exclusions
        .iter()
        .filter(|r| {
            r.collision
                && r.polygon.len() >= 3
                && r.z_max >= r.z_min
                && r.z_max >= -1e-6
                && r.z_min <= plate.first_height.max(0.) + 1e-6
        })
        .map(|r| Polygon::new(r.polygon.iter().map(|&[x, y]| Point::new(x.into(), y.into())).collect()))
        .collect();
    if footprints.is_empty() {
        return vec![];
    }
    let delta = (plate.flow.scaled_width(plate.scale) - plate.flow.scaled_spacing(plate.scale)).max(0);
    let clearance = (delta + 1) / 2 + plate.scale.scaled_epsilon() as Coord;
    offset_ex(&union_ex(&footprints), clearance as f32, Join::MITER)
}

pub(super) fn collect(plate: &Plate<'_>, out: &mut Brim) {
    let eps = plate.scale.scaled_epsilon() as f32;
    let outlines: Vec<Vec<_>> = plate
        .objects
        .iter()
        .map(|o| {
            if o.use_efc() {
                o.regions.iter().flat_map(|r| closing_ex(r, eps, eps, Join::MITER)).collect()
            } else {
                o.raw.to_vec()
            }
        })
        .collect();
    let mut blocked = vec![];
    let mut islands = vec![];
    let mut done = vec![(false, false); plate.objects.len()];
    for &tool in plate.extruders {
        for (i, o) in plate.objects.iter().enumerate() {
            if o.filament == tool + 1 && !done[i].0 {
                done[i].0 = true;
                let (area, excluded, base) = object_area(plate, o, &outlines[i]);
                for (j, &shift) in o.shifts.iter().enumerate() {
                    if !area.is_empty() {
                        out.areas.insert((i, j), shifted(&area, shift).collect());
                    }
                    blocked.extend(shifted(&excluded, shift));
                    islands.extend(shifted(&base, shift));
                }
            }
            let mut support = o.config.support_filament as usize;
            if support == 0 && o.support.enabled {
                support = if plate.by_object { o.filament } else { plate.extruders[0] + 1 };
            }
            if support == tool + 1 && !done[i].1 {
                done[i].1 = true;
                let excluded = support_area(o, plate.spacing());
                for &shift in o.shifts {
                    blocked.extend(shifted(&excluded, shift));
                }
            }
        }
    }
    blocked.extend_from_slice(plate.tower);
    for (i, o) in plate.objects.iter().enumerate() {
        let n = blocked.len();
        for bed in o.beds {
            blocked.extend(diff_ex(&offset(bed, plate.scale.scale(30.) as f32, plate.round()), bed));
        }
        let exclude = exclusions(plate, o);
        for (_, area) in out.areas.range_mut((i, 0)..=(i, usize::MAX)) {
            *area = diff_ex(area, &blocked);
            if !exclude.is_empty() {
                *area = diff_ex(area, &exclude);
            }
        }
        blocked.truncate(n);
    }
    // A detached fragment survives if it can reach another brim or an island.
    let keys: Vec<_> = out.areas.keys().copied().collect();
    for key in keys {
        let local = out.areas.remove(&key).unwrap();
        let others: Vec<_> = out.areas.values().flatten().cloned().collect();
        let mut kept = Vec::new();
        for (i, e) in local.iter().enumerate() {
            let reach = offset_ex(e, plate.spacing() * 2., plate.round());
            let touches = |p: &[ExPolygon]| !p.is_empty() && !intersection_ex(&reach, p).is_empty();
            if !touches(&islands) {
                let siblings: Vec<_> =
                    local.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, e)| e.clone()).collect();
                if !touches(&siblings) && !touches(&others) {
                    continue;
                }
            }
            kept.push(e.clone());
            for mut p in e.contours().cloned() {
                p.translate(plate.shift);
                out.islands.push(p);
            }
        }
        out.areas.insert(key, kept);
    }
    if !plate.combine {
        let mut claimed = Vec::<ExPolygon>::new();
        for area in out.areas.values_mut() {
            *area = diff_ex(area, &claimed);
            claimed.extend_from_slice(area);
        }
    }
    for (i, o) in plate.objects.iter().enumerate() {
        let mut b = BoundingBox::default();
        for &shift in o.shifts {
            for p in outlines[i].iter().map(|e| &e.contour).chain(o.support.fills) {
                for &q in &p.points {
                    b.merge(q + shift);
                }
            }
        }
        for (_, area) in out.areas.range((i, 0)..=(i, usize::MAX)) {
            b.merge_box(area.extents());
        }
        out.bounds.push(b);
    }
}
