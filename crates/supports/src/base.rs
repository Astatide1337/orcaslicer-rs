//! SupportMaterial.cpp. Split the gaps between the contact layers.
use super::{GeneratorLayer as G, Kind};
use orca_geometry::*;
use orca_slicer::{print::Layer, slicing::SlicingParameters};
use rayon::prelude::*;

fn intermediate(bottom_z: f64, print_z: f64, height: f64) -> G {
    G { kind: Kind::Intermediate, bottom_z, print_z, height, ..G::default() }
}

pub fn intermediate_layers(
    p: &SlicingParameters,
    object: &[Layer],
    bottom: &[G],
    top: &mut [G],
    synchronize: bool,
    min_height: f64,
) -> Vec<G> {
    let mut extremes: Vec<_> = top
        .iter()
        .map(|l| (l.extreme_z(), false))
        .chain(bottom.iter().map(|l| (l.extreme_z(), true)))
        .enumerate()
        .collect();
    extremes.sort_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut result = Vec::<G>::new();
    let first = p.first_print_layer_height;
    let mut cursor = 0;
    let mut previous = None;
    let mut low = p.raft_interface_top_z;
    let skip = usize::from(extremes.first().is_some_and(|(_, (z, _))| (*z - low).abs() < EPSILON));
    for (index, (mut high, is_bottom)) in extremes.into_iter().skip(skip) {
        let prev: Option<usize> = previous;
        previous = (!is_bottom).then_some(index);
        if (high - first).abs() < EPSILON {
            if result.last().is_none_or(|l| l.print_z < first) {
                result.push(intermediate(0., first, first));
            }
            low = high;
            continue;
        }
        if low.abs() < EPSILON {
            low = first;
            result.push(intermediate(0., first, first));
        }
        if high == low {
            continue;
        }
        if synchronize {
            while cursor < object.len() && object[cursor].print_z < low + EPSILON {
                cursor += 1;
            }
            if cursor == 0 && low == p.raft_interface_top_z {
                result.push(intermediate(low, p.object_print_z_min, p.object_print_z_min - low));
            }
            while cursor < object.len() && object[cursor].print_z < high + EPSILON {
                let l = &object[cursor];
                let z = if cursor == 0 { l.print_z - l.height } else { object[cursor - 1].print_z };
                result.push(intermediate(z, l.print_z, l.height));
                cursor += 1;
            }
        } else {
            let count = |z: f64| ((high - z - EPSILON) / p.max_support_layer_height).ceil() as usize;
            let mut n = count(low);
            let mut step = (high - low) / n as f64;
            if let Some(i) = prev {
                let l = &top[i];
                if l.print_z + min_height > l.bottom_z + step {
                    result.push(intermediate(l.bottom_z, l.print_z, l.height));
                    low = l.print_z;
                    n = count(low);
                    if n == 0 {
                        low = high;
                        continue;
                    }
                    step = (high - low) / n as f64;
                }
            }
            if !p.zero_gap_interface_top && !is_bottom {
                top[index].height = step;
                high = top[index].print_z - step;
                top[index].bottom_z = high;
                n -= 1;
            }
            for i in 0..n {
                if i + 1 == n {
                    let z = if i == 0 { low } else { result.last().unwrap().print_z };
                    result.push(intermediate(z, high, high - z));
                } else {
                    let z = low + i as f64 * step;
                    result.push(intermediate(z, z + step, step));
                }
            }
        }
        low = high;
    }
    result
}

pub struct BaseAreas<'a> {
    pub projected: &'a [Vec<Polygon>],
    pub sharp_tails: &'a [Vec<ExPolygon>],
    pub gap_xy: f64,
    pub bridges: &'a [BridgeClearance],
}

/// Base projection and flat-bed clearance for ordinary object slices.
pub fn generate_base_layers(
    p: &SlicingParameters,
    object: &[Layer],
    bottom: &[G],
    top: &[G],
    mid: &mut [G],
    input: BaseAreas,
) {
    if top.is_empty() {
        return;
    }
    mid.par_iter_mut().for_each(|l| {
        let mut trim = Vec::new();
        let end = top.partition_point(|t| t.bottom_z <= l.print_z - EPSILON);
        for t in top[..end].iter().rev() {
            if t.print_z < l.bottom_z + EPSILON {
                break;
            }
            if l.print_z <= t.print_z + EPSILON && l.bottom_z >= t.bottom_z - EPSILON {
                trim.extend_from_slice(&t.polygons);
            }
        }
        let i = object.partition_point(|o| o.print_z <= l.print_z + EPSILON);
        let mut paths = input.projected[i.saturating_sub(1)].clone();
        if i == 0 {
            for t in &top[end..] {
                if t.print_z > object[0].print_z + EPSILON {
                    break;
                }
                paths.extend_from_slice(&t.polygons);
            }
        }
        let end = bottom.partition_point(|b| b.bottom_print_z() <= l.print_z - EPSILON);
        for b in bottom[..end].iter().rev() {
            if b.print_z < l.bottom_print_z() + EPSILON {
                break;
            }
            if l.print_z <= b.print_z + EPSILON && l.bottom_z >= b.bottom_print_z() - EPSILON {
                trim.extend_from_slice(&b.polygons);
            }
        }
        l.kind = Kind::Base;
        l.polygons = if trim.is_empty() { paths } else { diff_with(&paths, &trim, Safety::Offset) };
    });
    trim_by_object(p, object, mid, input.sharp_tails, input.gap_xy, input.bridges);
}

pub(crate) fn trim_by_object(
    p: &SlicingParameters,
    object: &[Layer],
    layers: &mut [G],
    sharp_tails: &[Vec<ExPolygon>],
    gap_xy: f64,
    bridges: &[BridgeClearance],
) {
    layers.par_iter_mut().for_each(|l| {
        if l.polygons.is_empty() || l.print_z < p.raft_contact_top_z + EPSILON {
            return;
        }
        let trim = trim_regions(p, object, l, sharp_tails, gap_xy, bridges, p.gap_support_object);
        l.polygons = diff(&l.polygons, &trim);
    });
}

pub(crate) fn trim_regions(
    p: &SlicingParameters,
    object: &[Layer],
    l: &G,
    sharp_tails: &[Vec<ExPolygon>],
    gap_xy: f64,
    bridges: &[BridgeClearance],
    above: f64,
) -> Vec<Polygon> {
    let mut trim = Vec::new();
    let start = object.partition_point(|o| o.print_z < l.bottom_print_z() - p.gap_object_support + EPSILON);
    let mut end = start;
    for (j, o) in object.iter().enumerate().skip(start) {
        if o.print_z - o.height > l.print_z + above - EPSILON {
            break;
        }
        end = j + 1;
        let overlap = (l.print_z - o.print_z).abs() < EPSILON
            || (l.print_z < o.print_z && l.print_z > o.print_z - o.height)
            || (l.print_z > o.print_z && l.bottom_z < o.print_z - EPSILON);

        for ex in &o.lslices {
            let sharp = sharp_tails
                .get(j)
                .is_some_and(|tails| !tails.is_empty() && !intersection_ex(std::slice::from_ref(ex), tails).is_empty());
            let gap = if overlap && !sharp { gap_xy } else { 0.2f32 as f64 };
            trim.extend(offset(std::slice::from_ref(ex), Scale::Standard.scale(gap) as f32, Join::SQUARE));
        }
    }
    if !p.zero_gap_interface_top && !bridges.is_empty() {
        for o in &object[end..] {
            let mut found = false;
            for (region, b) in o.regions.iter().zip(bridges) {
                if o.print_z - b.height > l.print_z + above - EPSILON {
                    break;
                }
                found = true;
                let overlap = (l.print_z - o.print_z).abs() < EPSILON
                    || (l.print_z < o.print_z && l.print_z > o.print_z - b.height)
                    || (l.print_z > o.print_z && l.bottom_z < o.print_z - EPSILON);
                let gap = Scale::Standard.scale(if overlap { gap_xy } else { 0.2f32 as f64 }) as f32;
                let surfaces: Vec<_> = region
                    .fill_surfaces
                    .surfaces
                    .iter()
                    .filter(|s| s.surface_type == SurfaceType::BottomBridge)
                    .map(|s| s.expolygon.clone())
                    .collect();
                trim.extend(offset(&surfaces, gap, Join::SQUARE));
                if b.walls {
                    for e in &region.perimeters.entities {
                        bridge_walls(e, Scale::Standard.scale(gap_xy) as f32, &mut trim);
                    }
                }
            }
            if !found {
                break;
            }
        }
    }
    trim
}

/// SupportMaterial.cpp, top_contact_layers. Follow narrow raft islands upwards.
pub fn raft_sharp_tails(object: &[Layer], width: f64) -> Vec<Vec<ExPolygon>> {
    let mut tails = vec![Vec::new(); object.len()];
    let Some(first) = object.first() else { return tails };
    let narrow = |size: Point| size.x <= 6_000_000 || size.y <= 6_000_000;
    tails[0].extend(first.lslices.iter().filter(|e| narrow(e.extents().size())).cloned());
    propagate(object, width, &mut tails, &[], &mut []);
    tails
}
pub(crate) fn propagate(
    object: &[Layer],
    width: f64,
    tails: &mut [Vec<ExPolygon>],
    blockers: &[Vec<Polygon>],
    areas: &mut [Vec<ExPolygon>],
) {
    let narrow = |size: Point| size.x <= 6_000_000 || size.y <= 6_000_000;
    let mut heights = vec![object[0].height as f32; tails[0].len()];
    for (i, l) in object.iter().enumerate().skip(1) {
        let (below, current) = tails.split_at_mut(i);
        let lower = &below[i - 1];
        let mut next = vec![l.height as f32; current[0].len()];
        if lower.is_empty() {
            heights = next;
            continue;
        }
        for ex in &l.lslices {
            let one = std::slice::from_ref(ex);
            let supported = intersection_ex(one, lower);
            if supported.is_empty() || !narrow(supported.extents().size()) {
                continue;
            }
            let height = l.height as f32 + lower.iter().position(|e| e.overlaps(ex)).map_or(0., |j| heights[j]);
            if height > 16. {
                continue;
            }
            let overhang = diff_ex(one, lower);
            let delta = overhang.extents().size() - lower.extents().size();
            if (delta.x > 5_000_000 && delta.y > 5_000_000)
                || !offset_ex(&overhang, (-5. * width) as f32, Join::MITER).is_empty()
            {
                continue;
            }
            if let Some(area) = areas.get_mut(i) {
                let mut added = diff_ex(one, &object[i - 1].lslices);
                if let Some(mask) = blockers.get(i).filter(|m| !m.is_empty()) {
                    added = diff_ex(&added, mask);
                }
                area.extend(added);
            }
            current[0].push(ex.clone());
            next.push(height);
        }
        heights = next;
    }
}

/// Thickness and overhang-wall settings of each printing region.
#[derive(Clone, Copy)]
pub struct BridgeClearance {
    pub height: f64,
    pub walls: bool,
}
fn bridge_walls(e: &orca_toolpath::ExtrusionEntity, gap: f32, trim: &mut Vec<Polygon>) {
    use orca_toolpath::{ExtrusionEntity as Entity, ExtrusionRole};
    match e {
        Entity::Collection(c) => {
            for e in &c.entities {
                bridge_walls(e, gap, trim);
            }
        }
        Entity::Loop(l) => {
            for path in &l.paths {
                if path.role != ExtrusionRole::OverhangPerimeter || path.polyline.points.len() < 2 {
                    continue;
                }
                let expand = 0.5 * Scale::Standard.scale(path.width as f64) as f32 + gap;
                let mut line = path.polyline.to_polyline();
                if line.points.first() != line.points.last() {
                    trim.extend(offset_lines(&line, expand, Join::SQUARE, EndType::Butt, 0.));
                } else if line.points.len() >= 3 {
                    line.points.pop();
                    let mut p = Polygon { points: line.points };
                    p.set_counter_clockwise(true);
                    trim.extend(offset_polygon(&p, expand, Join::SQUARE));
                    let mut holes = offset_polygon(&p, -expand, Join::SQUARE);
                    for h in &mut holes {
                        h.points.reverse();
                    }
                    trim.extend(holes);
                }
            }
        }
        _ => {}
    }
}
