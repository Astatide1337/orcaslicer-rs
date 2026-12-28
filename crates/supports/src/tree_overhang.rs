//! Overhangs shared by the organic and conventional tree generators.
use crate::Annotations;
use orca_config::enums::SupportType;
use orca_geometry::*;
use orca_slicer::print::{PrintObject, PrintSettings, Result};
use orca_toolpath::FlowRole;
use std::slice::from_ref;

#[derive(Default)]
pub struct Overhangs {
    pub detected: Vec<ExPolygon>,
    pub enforced: Vec<ExPolygon>,
    pub tails: Vec<ExPolygon>,
    pub vertical: Vec<(Point, Point)>,
    pub sharp_slices: Vec<ExPolygon>,
}
impl Overhangs {
    pub fn areas(&self) -> impl Iterator<Item = &ExPolygon> {
        self.detected.iter().chain(&self.enforced).chain(&self.tails)
    }
}

fn bridges(print: &PrintSettings, o: &PrintObject, masks: &Annotations, i: usize, width: f32) -> Result<Vec<Polygon>> {
    let l = &o.layers[i];
    let lower = &o.layers[i - 1].lslices;
    let grown = offset(lower, width * 0.5, Join::SQUARE);
    let limit = print.scale.scale(o.config.max_bridge_length) as f32;
    let mut all = vec![];
    for (j, r) in l.regions.iter().enumerate() {
        let flow = o.bridging_flow(print, l, j, FlowRole::Perimeter, o.config.thick_bridges)?;
        let w = flow.scaled_width(print.scale).max(flow.scaled_spacing(print.scale)) as f32;
        let mut paths = vec![];
        for e in &r.perimeters.entities {
            e.collect_polylines(&mut paths);
        }
        let mut mask = vec![];
        for mut line in diff_pl(&paths, &grown) {
            if !line.is_straight() {
                continue;
            }
            line.extend_start(width.into());
            line.extend_end(width.into());
            if line.length() <= (limit + 10.) as f64
                && [line.points[0], *line.points.last().unwrap()]
                    .iter()
                    .all(|&p| lower.iter().any(|ex| ex.contains(p, true)))
            {
                mask.extend(offset_lines(&line, 0.5 * w + 10., Join::SQUARE, EndType::Butt, 0.));
            }
        }
        mask = union(&mask);
        for s in &r.fill_surfaces.surfaces {
            let size = s.expolygon.extents().size();
            if s.surface_type == SurfaceType::BottomBridge
                && s.bridge_angle != -1.
                && (size.x.max(size.y) as f32) < limit
            {
                mask.extend(s.expolygon.contours().cloned());
            }
        }
        let edges = masks.unsupported_edges.get(i).and_then(|ls| ls.get(j)).map_or(&[][..], Vec::as_slice);
        all.extend(diff(&mask, &offset_lines(edges, 1_200_000., Join::SQUARE, EndType::Butt, 0.)));
    }
    Ok(all)
}

#[derive(Default)]
struct Cluster {
    members: std::collections::BTreeMap<usize, ExPolygon>,
    merged: Vec<ExPolygon>,
    cantilever: bool,
}

pub fn tree_overhangs(print: &PrintSettings, o: &PrintObject, masks: &Annotations) -> Result<Vec<Overhangs>> {
    let c = &o.config;
    let auto = c.support_type == SupportType::TreeAuto;
    let scale = print.scale;
    let width = c.line_width.abs_value(print.config.nozzle_diameter[0]);
    let w = scale.scale(width) as f32;
    let angle = if c.support_threshold_angle > 0 { (c.support_threshold_angle + 1).min(89) } else { 30 };
    let belt = crate::BeltFloor::new(&o.slicing, print.config.belt_support_floor_offset);
    let slope = [print.config.build_plate_tilt_y, print.config.build_plate_tilt_x]
        .map(|a| a.clamp(-89., 89.).to_radians().tan());
    let mut out: Vec<_> = o.layers.iter().map(|_| Overhangs::default()).collect();
    if !c.enable_support || !matches!(c.support_type, SupportType::Tree | SupportType::TreeAuto) {
        return Ok(out);
    }
    let slices: Vec<_> = o
        .layers
        .iter()
        .map(|l| intersection_ex(&l.lslices, &offset2_ex(&l.lslices, -w / 2., w, Join::MITER)))
        .collect();
    let mut groups = Vec::<Cluster>::new();
    let mut sharp = vec![vec![]; out.len()];
    let mut heights = vec![];
    let narrow = |size: Point| size.x <= 6_000_000 || size.y <= 6_000_000;
    for (i, l) in o.layers.iter().enumerate() {
        if !auto && i > c.enforce_support_layers as usize {
            break;
        }
        if i == 0 {
            sharp[i] = slices[i].iter().filter(|x| narrow(x.extents().size())).cloned().collect();
            heights = vec![l.height as f32; sharp[i].len()];
            out[i].tails = sharp[i].clone();
            continue;
        }
        let h = o.layers[i - 1].height;
        let d = if i < c.enforce_support_layers as usize {
            -0.15 * width
        } else {
            h as f32 as f64 / (angle as f64).to_radians().tan()
        };
        let lower = &slices[i - 1];
        let mut shifted = lower.clone();
        let shift = if let Some(b) = belt {
            let delta = -scale.scaled(h * b.shear);
            if b.axis == orca_slicer::slicing::BeltAxis::X { Point::new(delta, 0) } else { Point::new(0, delta) }
        } else {
            Point::new_scale(scale, slope[0] * h, slope[1] * h)
        };
        for ex in &mut shifted {
            ex.translate(shift)
        }
        if let Some(b) = belt {
            let mut bounds = slices[i].extents();
            bounds.merge_box(lower.extents());
            bounds.offset(scale.scale(10.));
            let surface = intersection(&[b.half_plane(l.print_z - l.height, true)][..], &[bounds.polygon()][..]);
            if !surface.is_empty() {
                shifted.extend(union_ex(&surface));
                shifted = union_ex(&shifted);
            }
        }
        let supported = offset_ex(&shifted, scale.scale(d) as f32, Join::SQUARE);
        let areas = diff_ex(&slices[i], &supported);
        let mut next = vec![];
        if auto {
            let tail_lower = if belt.is_some() { &shifted } else { lower };
            for ex in &slices[i] {
                if intersection_ex(&offset_ex(from_ref(ex), w * 0.1, Join::MITER), tail_lower).is_empty()
                    && !offset_ex(from_ref(ex), -w * 0.1, Join::MITER).is_empty()
                {
                    sharp[i].push(ex.clone());
                    next.push(0.);
                }
            }
            for ex in &slices[i] {
                let prev = &sharp[i - 1];
                if prev.is_empty() {
                    break;
                }
                let overlap = intersection_ex(from_ref(ex), prev);
                if overlap.is_empty() || !narrow(overlap.extents().size()) {
                    continue;
                }
                let height = l.height as f32 + prev.iter().position(|p| p.overlaps(ex)).map_or(0., |j| heights[j]);
                if height > 16. {
                    continue;
                }
                let extra = diff_ex(from_ref(ex), prev);
                let delta = extra.extents().size() - prev.extents().size();
                if (delta.x > 5_000_000 && delta.y > 5_000_000) || !offset_ex(&extra, -5. * w, Join::MITER).is_empty() {
                    continue;
                }
                sharp[i].push(ex.clone());
                next.push(height);
            }
            let expanded = offset_ex(lower, 12500., Join::MITER);
            for (ex, &z) in sharp[i].iter().zip(&next) {
                if (z * 10.) as i32 % 5 == 0 {
                    out[i].tails.extend(diff_ex(from_ref(ex), &expanded));
                }
            }
            heights = next;
        }
        if areas.is_empty() {
            continue;
        }
        let rim = offset_ex(&supported, scale.scale((width - d).max(0.) + 0.1) as f32, Join::MITER);
        for area in areas {
            let boundary = intersection_ex(from_ref(&area), &rim);
            let cantilever = !boundary.is_empty()
                && area.contour.points.iter().any(|&pt| {
                    boundary
                        .iter()
                        .flat_map(ExPolygon::contours)
                        .all(|p| p.point_projection(pt).distance_to(pt) > 3_000_000.)
                });
            if auto && c.support_critical_regions_only && cantilever {
                out[i].detected.push(area.clone());
            }
            let grown = offset_ex(from_ref(&area), w, Join::MITER);
            let idx = groups
                .iter()
                .position(|g| g.members.get(&(i - 1)).is_some_and(|p| grown.iter().any(|x| x.overlaps(p))));
            let g = if let Some(j) = idx {
                let g = &mut groups[j];
                g.merged = union_ex_pair(&g.merged, &grown);
                g
            } else {
                groups.push(Cluster { merged: union_ex(from_ref(&area)), ..Default::default() });
                groups.last_mut().unwrap()
            };
            g.cantilever |= cantilever;
            g.members.entry(i).or_insert(area);
        }
    }
    if !auto || !c.support_critical_regions_only {
        for g in groups {
            if auto
                && c.support_remove_small_overhang
                && !g.cantilever
                && !g.members.keys().any(|&i| sharp[i].iter().any(|x| g.merged.iter().any(|p| p.overlaps(x))))
            {
                let size = offset_ex(&g.merged, -w, Join::MITER).extents().size();
                if (size.x.min(size.y) as f32) < 2. * w {
                    continue;
                }
            }
            for (i, area) in g.members {
                out[i].detected.push(area)
            }
        }
    }
    for (i, layer) in out.iter_mut().enumerate() {
        layer.sharp_slices = std::mem::take(&mut sharp[i]);
        if let Some(mask) = masks.blockers.get(i).filter(|m| !m.is_empty()) {
            let blocker = offset_ex(&union(mask), 200_000., Join::MITER);
            layer.detected = diff_ex(&layer.detected, &blocker);
            layer.tails = diff_ex(&layer.tails, &blocker);
        }
        if i == 0 {
            continue;
        }
        if c.max_bridge_length > 0. && !layer.detected.is_empty() {
            layer.detected = diff_ex_with(&layer.detected, &bridges(print, o, masks, i, w)?, Safety::Offset);
        }
        if let Some(points) = masks.vertical.get(i) {
            layer.vertical.clone_from(points)
        }
        if let Some(mask) = masks.enforcers.get(i).filter(|m| !m.is_empty()) {
            let lower = &slices[i - 1];
            let forced = intersection_ex(&diff_ex(&slices[i], lower), mask);
            layer.enforced = diff_ex(&offset_ex(&forced, 800_000., Join::MITER), lower);
        }
    }
    Ok(out)
}
