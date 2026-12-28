//! PerimeterGenerator.cpp support geometry.
use orca_arachne::WallParams;
use orca_config::{
    enums::{BrimType, PerimeterGeneratorType},
    static_config::{PrintConfig, PrintObjectConfig},
};
use orca_geometry::*;

pub fn brim_puts_outer_walls_first(kind: BrimType, width: f64) -> bool {
    width > 0. && matches!(kind, BrimType::OuterOnly | BrimType::OuterAndInner | BrimType::LeadingEdgeOnly)
}

pub fn printable_slices(
    slices: &[ExPolygon],
    layer: i32,
    object: &PrintObjectConfig,
    print: &PrintConfig,
    scale: Scale,
) -> Option<Vec<ExPolygon>> {
    let mut width = print.nozzle_diameter.iter().copied().reduce(f64::min)? / 3.;
    if object.wall_generator == PerimeterGeneratorType::Arachne {
        let min = WallParams::from_config(layer, object, print, scale)?.min_feature_size as f64;
        width = if print.spiral_mode { width.min(min) } else { min };
    }
    Some(if width > EPSILON {
        opening_ex(slices, scale.scale(width / 2.) as f32, Join::MITER)
    } else {
        slices.to_vec()
    })
}

pub fn generate_lower_polygons_series(
    lower: Option<&[ExPolygon]>,
    width: f32,
    nozzle: f32,
    scale: Scale,
) -> Vec<Vec<Polygon>> {
    let Some(lower) = lower else { return vec![] };
    let start = -0.5 * width;
    let end = 0.5 * nozzle;
    let first = (start as f64 + 0.5 * (end - start) as f64 / 5.) as f32;
    [first, end].into_iter().map(|d| offset(lower, scale.scale(d as f64) as f32, Join::MITER)).collect()
}

pub fn reconnect_polylines(mut lines: Vec<Polyline>, limit: f64) -> Vec<Polyline> {
    let near = |a: Point, b: Point| (a - b).norm_squared() < limit * limit;
    for i in 0..lines.len() {
        let (head, tail) = lines.split_at_mut(i + 1);
        let base = &mut head[i].points;
        if base.is_empty() {
            continue;
        }
        for line in tail {
            let next = &mut line.points;
            let Some(&last) = next.last() else { continue };
            let end = *base.last().unwrap();
            if near(end, next[0]) {
                if next.len() > 1 {
                    base.extend_from_slice(&next[usize::from(base.last() == next.first())..])
                }
            } else if near(end, last) {
                base.extend(next.iter().rev());
            } else if near(base[0], last) {
                if base.len() > 1 {
                    next.extend_from_slice(&base[usize::from(next.last() == base.first())..])
                }
                std::mem::swap(base, next);
                base.reverse();
            } else if near(base[0], next[0]) {
                base.reverse();
                if next.len() > 1 {
                    base.extend_from_slice(&next[usize::from(base.last() == next.first())..])
                }
                base.reverse();
            } else {
                continue;
            }
            next.clear();
        }
    }
    // reserve(n) gives distinct buckets for keys 0..n, visited newest first.
    lines.into_iter().rev().filter(|l| !l.points.is_empty()).collect()
}
mod bridge;
pub use bridge::{BridgeDetector, bridging_direction_from_edges, detect_bridging_direction};
mod classic;
pub mod fuzzy;
pub use classic::*;
mod arachne;
mod counterbore;
mod extra;
pub mod interlocking;
mod overhang;
