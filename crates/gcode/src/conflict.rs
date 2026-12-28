//! GCode/ConflictChecker.cpp
use orca_geometry::{Line, Point, Scale};
use orca_toolpath::{ExtrusionEntity, ExtrusionRole};
use rayon::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub struct Segment {
    pub line: Line,
    pub instance: Option<usize>,
    pub role: ExtrusionRole,
}
impl Segment {
    pub fn conflicts(self, other: Self, scale: Scale) -> bool {
        if self.instance == other.instance {
            return false;
        }
        let (a, b) = (self.line, other.line);
        if a.overlap(b, scale).is_some_and(|n| n > scale.scaled(0.01) as f64) {
            return true;
        }
        let Some(p) = a.intersection(b) else { return false };
        let threshold = if self.role.is_support() && other.role.is_support() { 100. } else { 0.01 };
        [a.a, a.b, b.a, b.b].into_iter().all(|q| {
            let v = q - p;
            let x = scale.unscaled(v.x);
            let y = scale.unscaled(v.y);
            (x * x + y * y).sqrt() > threshold
        })
    }
}
// Match truncation toward zero on negative coordinates and visit Y first on ties.
fn cells(l: Line, scale: Scale) -> impl Iterator<Item = [i64; 2]> {
    let size = scale.scale(1.) as i64;
    let cell = |p: Point| [p.x / size, p.y / size];
    let mut at = cell(l.a);
    let end = cell(l.b);
    let v = l.vector();
    let delta = [v.x, v.y];
    let start = [l.a.x, l.a.y];
    let step = delta.map(|d| if d < 0 { -1 } else { 1 });
    let mut next: [f64; 2] = std::array::from_fn(|i| {
        let wall = (at[i] + i64::from(step[i] > 0)) * size;
        if delta[i] == 0 { f64::MAX } else { (wall - start[i]) as f64 / delta[i] as f64 }
    });
    let stride = delta.map(|d| size as f64 / (d as f64).abs());
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let here = at;
        if at == end {
            done = true;
        } else {
            let i = usize::from(at[0] == end[0] || at[1] != end[1] && next[0] >= next[1]);
            at[i] += step[i];
            next[i] += stride[i];
        }
        Some(here)
    })
}
pub type Pair = (Option<usize>, Option<usize>);
pub fn first_intersection(lines: &[Segment], scale: Scale) -> Option<Pair> {
    let mut cells_seen: HashMap<[i64; 2], Vec<usize>> = HashMap::new();
    for (i, &a) in lines.iter().enumerate() {
        for cell in cells(a.line, scale) {
            let seen = cells_seen.entry(cell).or_default();
            for &j in seen.iter() {
                let b = lines[j];
                if a.conflicts(b, scale) {
                    return Some((a.instance, b.instance));
                }
            }
            seen.push(i);
        }
    }
    None
}
pub struct Layer<'a> {
    pub bottom_z: f32,
    pub entities: &'a [ExtrusionEntity],
}
pub struct Bucket<'a> {
    /// One bucket per instance for perimeters and fills, another for supports. None denotes the wipe tower.
    pub instance: Option<usize>,
    pub shift: Point,
    pub layers: &'a [Layer<'a>],
}
fn collect(lines: &mut Vec<Segment>, bucket: &Bucket<'_>, entities: &[ExtrusionEntity]) {
    for e in entities {
        if let ExtrusionEntity::Collection(c) = e {
            collect(lines, bucket, &c.entities);
        }
        for path in e.paths().iter().filter(|p| !p.no_extrusion) {
            let poly = path.polyline.to_polyline();
            lines.extend(poly.points.windows(2).map(|ab| Segment {
                line: Line::new(ab[0] + bucket.shift, ab[1] + bucket.shift),
                role: path.role,
                instance: bucket.instance,
            }));
        }
    }
}
/// The first height at which paths of two instances meet.
pub fn check(buckets: &[Bucket<'_>], scale: Scale) -> Option<(Pair, f32)> {
    let mut cursors = vec![(0, 0f32); buckets.len()];
    // What prints at the same time: a bucket and its layers.
    let mut steps = vec![];
    loop {
        let z = cursors.iter().map(|&(_, z)| z).min_by(f32::total_cmp)?;
        if !z.is_finite() {
            break;
        }
        let mut step = vec![];
        for (b, (i, h)) in buckets.iter().zip(&mut cursors) {
            let Some(layer) = b.layers.get(*i) else {
                *h = f32::INFINITY;
                continue;
            };
            let mut j = *i;
            while j < b.layers.len() && b.layers[j].bottom_z == layer.bottom_z {
                j += 1;
            }
            step.push((b, *i..j));
            if ((*h - z).abs() as f64) < crate::EPSILON {
                *i = j;
                *h = b.layers.get(j).map_or(f32::INFINITY, |l| l.bottom_z);
            }
        }
        steps.push((z, step));
    }
    steps.into_par_iter().find_map_first(|(z, step)| {
        let mut lines = vec![];
        for (b, layers) in step {
            b.layers[layers].iter().for_each(|l| collect(&mut lines, b, l.entities));
        }
        let (a, b) = first_intersection(&lines, scale)?;
        Some((if b.is_none() { (b, a) } else { (a, b) }, z))
    })
}
