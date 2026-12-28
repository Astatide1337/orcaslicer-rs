use super::*;
use orca_mesh::slicer::{MeshSlicingParams, slice_mesh, slice_mesh_slabs};
use orca_toolpath::Flow;

#[derive(Default)]
struct Stat {
    threshold: f32,
    width: f32,
    spacing: f32,
    top: usize,
    bottom: usize,
}
fn stats(layer: &Layer<'_>, color: usize, scale: Scale) -> Stat {
    let mut s = Stat::default();
    for r in &layer.regions {
        if color > 0 && r.outer_wall_filament_id != color {
            continue;
        }
        let width = r.outer_wall_width;
        let spacing = Flow::rounded_rectangle_extrusion_spacing(width as f32, layer.height as f32).unwrap_or_default();
        let threshold = if r.gap_infill_speed > 0. { 0.5 * width } else { width + (0.7 * spacing) as f64 };
        s.threshold = (threshold as f32 * 0.5) / scale.factor() as f32;
        s.spacing = spacing / scale.factor() as f32;
        s.width = s.width.max(width as f32);
        s.top = s.top.max(r.top_layers);
        s.bottom = s.bottom.max(r.bottom_layers);
    }
    s.width /= scale.factor() as f32;
    s
}

fn project(
    ex: &[ExPolygon],
    islands: &[Vec<ExPolygon>],
    source: usize,
    targets: Vec<usize>,
    stat: &Stat,
    scale: Scale,
    out: &mut [Vec<ExPolygon>],
) {
    let mut offset = 0.;
    let offsets: Vec<_> = targets
        .iter()
        .map(|_| {
            offset -= stat.spacing + stat.width;
            offset
        })
        .collect();
    if offsets.is_empty() {
        return;
    }
    let reach = (3. * offset.abs()).ceil() as f64 + 10. * scale.scaled_epsilon();
    for tile in tile_expolygons(ex, 16) {
        let mut b = tile.bbox;
        b.offset(reach);
        let parts: Vec<_> = tile.members.iter().map(|&i| ex[i].clone()).collect();
        let mut clipped = clip_all_to_bbox(&islands[source], b, false);
        for (&i, &delta) in targets.iter().zip(&offsets) {
            if clipped.is_empty() {
                break;
            }
            let trimmed = intersection_ex(&clipped, &clip_all_to_bbox(&islands[i], b, false));
            let area = intersection_ex(&parts, &offset_ex(&trimmed, delta, Join::default()));
            out[i].extend(opening_ex(&area, stat.threshold, Join::default()));
            clipped = trimmed.into_iter().flat_map(|e| std::iter::once(e.contour).chain(e.holes)).collect();
        }
    }
}

pub(super) fn surfaces(
    input: &Painting<'_>,
    volumes: &[PaintedVolume],
    islands: &[Vec<ExPolygon>],
    states: usize,
) -> Segmentation {
    let n = input.layers.len();
    let scale = input.scale;
    let zs: Vec<_> = input.layers.iter().map(|l| l.slice_z as f32).collect();
    let mut result = vec![vec![vec![]; states]; n];
    let mut shells = [result.clone(), result.clone()];
    let regions = input.layers.iter().flat_map(|l| &l.regions);
    let top = regions.clone().any(|r| r.top_layers > 0);
    let bottom = regions.clone().any(|r| r.bottom_layers > 0);
    if !(top || bottom) || n == 0 {
        return result;
    }
    for color in 0..states {
        let mut raw = [vec![vec![]; n], vec![vec![]; n]];
        for v in volumes {
            let mesh = v.selector.get_facets_strict(color as u8).0;
            if mesh.indices().is_empty() {
                continue;
            }
            let params = MeshSlicingParams { trafo: v.transform, scale, ..Default::default() };
            let sinking = mesh.vertices().iter().any(|&p| v.transform.transform_point_f32(p)[2] < -0.001);
            let mut planes = vec![];
            if sinking {
                planes.push(0.)
            }
            planes.extend_from_slice(&zs);
            let mut slabs = slice_mesh_slabs(&mesh, &planes, params);
            if sinking {
                slabs.top.remove(0);
                slabs.bottom.remove(0);
                slabs.bottom[0].extend(slice_mesh(&mesh, &zs[..1], params).remove(0));
                slabs.bottom[0] = union(&slabs.bottom[0]);
            }
            for (dst, src) in raw.iter_mut().zip([slabs.bottom, slabs.top]) {
                for (d, s) in dst.iter_mut().zip(src) {
                    d.extend(s)
                }
            }
        }
        for (side, layers) in raw.iter_mut().enumerate() {
            if !(if side == 0 { bottom } else { top }) {
                continue;
            }
            let mut projected = vec![vec![]; n];
            for (i, polys) in layers.iter_mut().enumerate() {
                polys.retain(|p| p.area().abs() >= scale.scale(0.1f32.into()).powi(2));
                if polys.is_empty() {
                    continue;
                }
                if let Some(other) = if side == 0 { i.checked_sub(1) } else { (i + 1 < n).then_some(i + 1) } {
                    *polys = diff(polys, &islands[other]);
                }
                let s = stats(&input.layers[i], color, scale);
                let ex = opening_ex(&union_ex(polys), s.threshold, Join::default());
                if ex.is_empty() {
                    continue;
                }
                let targets = if side == 0 {
                    (i + 1..n.min(i + s.bottom)).collect()
                } else {
                    (i.saturating_sub(s.top) + 1..i).rev().collect()
                };
                project(&ex, islands, i, targets, &s, scale, &mut projected);
                result[i][color].extend(ex);
            }
            for (dest, p) in shells[side].iter_mut().zip(projected) {
                dest[color] = p
            }
        }
    }
    for (i, layer) in result.iter_mut().enumerate() {
        for area in layer.iter_mut() {
            *area = union_ex(area)
        }
        let all = union_ex(&layer.iter().flatten().cloned().collect::<Vec<_>>());
        for (color, area) in layer.iter_mut().enumerate() {
            for side in [1, 0] {
                area.extend(diff_ex(&union_ex(&shells[side][i][color]), &all))
            }
            *area = union_ex(area);
        }
        let mut painted = Vec::<ExPolygon>::new();
        for area in &mut layer[1..] {
            *area = diff_ex(area, &painted);
            painted.extend_from_slice(area)
        }
        layer[0] = diff_ex(&layer[0], &painted);
    }
    result
}
