//! MultiMaterialSegmentation.cpp. Inputs are the slice-time view of an object.
mod graph;
mod project;
mod shells;
use orca_geometry::*;
use orca_model::{ModelVolume, TriangleSelector};
use rayon::prelude::*;

pub struct Region<'a> {
    pub slices: &'a [ExPolygon],
    pub outer_wall_filament_id: usize,
    /// Effective external perimeter width in mm after nozzle and object defaults.
    pub outer_wall_width: f64,
    pub gap_infill_speed: f64,
    /// Color penetration counts, with zero settings resolved to shell counts.
    pub top_layers: usize,
    pub bottom_layers: usize,
}
pub struct Layer<'a> {
    pub slice_z: f64,
    pub print_z: f64,
    pub height: f64,
    pub regions: Vec<Region<'a>>,
}
pub struct Painting<'a> {
    pub layers: &'a [Layer<'a>],
    pub volumes: &'a [ModelVolume],
    pub centered: Transformation,
    pub filaments: usize,
    pub max_width: f32,
    pub interlocking_depth: f32,
    pub interlocking_beam: bool,
    pub scale: Scale,
}
pub type Segmentation = Vec<Vec<Vec<ExPolygon>>>;
struct PaintedVolume {
    selector: TriangleSelector,
    transform: Transformation,
}
#[derive(Clone, Copy)]
struct Colored {
    line: Line,
    color: usize,
}

pub fn multi_material_segmentation_by_painting(input: &Painting<'_>) -> Segmentation {
    segment(input, false)
}
pub fn fuzzy_skin_segmentation_by_painting(input: &Painting<'_>) -> Segmentation {
    segment(input, true)
}

fn preprocess(layer: &Layer<'_>, scale: Scale) -> Vec<ExPolygon> {
    let eps = scale.scaled_epsilon();
    let expanded: Vec<_> = layer
        .regions
        .iter()
        .flat_map(|r| r.slices)
        .flat_map(|s| offset_ex(s, (10. * eps) as f32, Join::default()))
        .collect();
    let mut union = union_ex(&expanded);
    remove_small_and_small_holes(&mut union, scale.scale(0.1f32.into()).powi(2));
    let mut polys: Vec<_> =
        offset_ex(&union, (-10. * eps) as f32, Join::default()).iter().flat_map(|s| s.simplify(5. * eps)).collect();
    for e in &mut polys {
        for ring in e.contours_mut() {
            let p = &mut ring.points;
            let mut i = 1;
            while i < p.len() {
                let a = p[i] - p[i - 1];
                let b = p[(i + 1) % p.len()] - p[i - 1];
                if a.norm_squared() < scale.scale(0.01).powi(2)
                    && a.dot(b).powi(2)
                        > std::f64::consts::FRAC_PI_6.cos().powi(2) * a.norm_squared() * b.norm_squared()
                {
                    p.remove(i);
                } else {
                    i += 1
                }
            }
        }
        e.holes.retain(MultiPoint::is_valid);
    }
    polys.retain(|e| e.contour.is_valid());
    polys
}
fn segment(input: &Painting<'_>, fuzzy: bool) -> Segmentation {
    let scale = input.scale;
    let states = if fuzzy { 2 } else { input.filaments + 1 };
    let volumes: Vec<_> = input
        .volumes
        .iter()
        .filter(|v| v.is_model_part())
        .map(|v| PaintedVolume {
            selector: TriangleSelector::new(
                &v.mesh,
                if fuzzy { &v.fuzzy_skin_facets } else { &v.mmu_segmentation_facets },
            ),
            transform: input.centered.compose(v.transform),
        })
        .collect();
    let islands: Vec<_> = input.layers.par_iter().map(|l| preprocess(l, scale)).collect();
    let bounds: Vec<_> = input
        .layers
        .iter()
        .zip(&islands)
        .map(|(l, p)| {
            let mut b = p.extents();
            for r in &l.regions {
                b.merge_box(r.slices.extents())
            }
            b
        })
        .collect();
    let paint = project::project(input, &volumes, states);
    let width = if fuzzy {
        input.layers.iter().flat_map(|l| &l.regions).map(|r| r.outer_wall_width as f32).fold(0., f32::max)
    } else {
        input.max_width
    };
    let tops = (!fuzzy).then(|| shells::surfaces(input, &volumes, &islands, states));
    islands
        .par_iter()
        .enumerate()
        .map(|(i, p)| {
            let mut b = bounds[i];
            if i > 1 {
                b.merge_box(bounds[i - 1])
            }
            if let Some(&next) = bounds.get(i + 1) {
                b.merge_box(next)
            }
            let mut sides = project::sides(p, &paint[i], states, scale, b);
            let cut =
                if !fuzzy && i % 2 == 0 && input.interlocking_depth != 0. { input.interlocking_depth } else { width };
            if cut > 0. && (fuzzy || !input.interlocking_beam) {
                let inner = offset_ex(p, -(scale.scale(cut.into()) as f32), Join::default());
                for s in &mut sides[1..] {
                    if !s.is_empty() {
                        *s = diff_ex(s, &inner)
                    }
                }
            }
            merge(p, sides, tops.as_ref().map(|t| t[i].as_slice()).unwrap_or_default(), scale)
        })
        .collect()
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i]
    }
    i
}
fn merge(
    islands: &[ExPolygon],
    mut sides: Vec<Vec<ExPolygon>>,
    tops: &[Vec<ExPolygon>],
    scale: Scale,
) -> Vec<Vec<ExPolygon>> {
    sides[0].clear();
    if tops.iter().all(Vec::is_empty) {
        return sides.into_iter().skip(1).collect();
    }
    let mut parent: Vec<_> = (0..=islands.len()).collect();
    let bbox = |e: &ExPolygon| BoundingBox::from_points(&e.contour.points, false);
    let boxes: Vec<_> = islands.iter().map(bbox).collect();
    let mut ids = vec![];
    for piece in sides.iter().chain(tops).flatten() {
        let b = bbox(piece);
        let mut hits: Vec<_> = (0..islands.len()).filter(|&i| boxes[i].overlap(b)).collect();
        if hits.len() > 1 {
            hits.retain(|&i| !intersection(piece, &islands[i]).is_empty())
        }
        let id = hits.first().copied().unwrap_or(islands.len());
        for i in hits {
            let j = root(&mut parent, i);
            parent[j] = root(&mut parent, id)
        }
        ids.push(id);
    }
    let mut roots = vec![];
    let buckets: Vec<_> = (0..parent.len())
        .map(|i| {
            let r = root(&mut parent, i);
            if let Some(idx) = roots.iter().position(|&x| x == r) {
                idx
            } else {
                roots.push(r);
                roots.len() - 1
            }
        })
        .collect();
    let mut ids = ids.into_iter();
    let mut group = |sets: &[Vec<ExPolygon>]| {
        let mut groups = vec![vec![vec![]; sets.len()]; roots.len()];
        for (i, set) in sets.iter().enumerate() {
            for e in set {
                groups[buckets[ids.next().unwrap()]][i].push(e.clone())
            }
        }
        groups
    };
    let mut groups = group(&sides);
    let mut surfaces = group(tops);
    for (g, t) in groups.iter_mut().zip(&surfaces) {
        let all: Vec<_> = t.iter().flatten().flat_map(ExPolygon::contours).cloned().collect();
        if !all.is_empty() {
            for s in &mut g[1..] {
                if !s.is_empty() {
                    *s = diff_ex_by_piece(s, &all, Safety::None, scale)
                }
            }
        }
    }
    let eps = scale.scaled_epsilon() as f32;
    (1..sides.len())
        .map(|i| {
            let close = !tops[i].is_empty() && groups.iter().any(|g| !g[i].is_empty());
            let mut out = vec![];
            for (g, t) in groups.iter_mut().zip(&mut surfaces) {
                g[i].append(&mut t[i]);
                if close && !g[i].is_empty() {
                    out.extend(offset2_ex(&union_ex(&g[i]), eps, -eps, Join::default()))
                } else {
                    out.append(&mut g[i])
                }
            }
            out
        })
        .collect()
}
