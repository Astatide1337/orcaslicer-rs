//! Algorithm/RegionExpansion.cpp: grows regions into the boundaries they touch, as a wave that
//! follows the shape of the boundary instead of jumping over its gaps.
use crate::{
    Aabb, AabbTreeIndirect, BoundingBox, Coord, EndType, ExPolygon, FillRule, Join, JoinType, Point, Polygon, Polyline,
    Scale, clip_all_to_bbox, intersection_filled, offset_lines, offset_polygon, union_ex, union_safety_offset_ex,
};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_clipper2::z;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub struct RegionExpansionParameters {
    /// Makes the sources reach into the boundary a little, to find where they touch it.
    pub tiny_expansion: f32,
    pub initial_step: f32,
    pub other_step: f32,
    pub num_other_steps: usize,
    pub arc_tolerance: f64,
    /// Farther from the seeds the boundary does not matter.
    pub max_inflation: f32,
}
impl RegionExpansionParameters {
    pub fn new(full_expansion: f32, expansion_step: f32, max_steps: usize, scale: Scale) -> Self {
        let mut tiny = (0.25 * full_expansion).min(0.05f32 / scale.factor() as f32);
        let mut steps = ((full_expansion - tiny) / expansion_step).ceil() as usize;
        if max_steps > 0 {
            steps = steps.min(max_steps);
        }
        let mut step = (full_expansion - tiny) / steps as f32;
        if steps > 1 && 0.25 * f64::from(step) < f64::from(tiny) {
            steps = ((f64::from(full_expansion - tiny) / (4. * f64::from(tiny))).floor() as usize).max(1);
            step = (full_expansion - tiny) / steps as f32;
        }
        if 0.25 * f64::from(step) < f64::from(tiny) || steps == 1 {
            tiny = 0.2 * full_expansion;
            step = 0.8 * full_expansion;
        }
        Self {
            tiny_expansion: tiny,
            initial_step: step,
            other_step: step,
            num_other_steps: steps.wrapping_sub(1),
            arc_tolerance: scale.scale(0.1),
            max_inflation: (f64::from(tiny + steps as f32 * step) * 1.1) as f32,
        }
    }
}

/// A line along which a source touches a boundary.
#[derive(Clone, Debug)]
pub struct WaveSeed {
    pub src: usize,
    pub boundary: usize,
    pub path: Vec<Point>,
}
/// What a source gains inside one boundary.
#[derive(Clone, Debug)]
pub struct RegionExpansion<T> {
    pub area: T,
    pub src: usize,
    pub boundary: usize,
}

type ZPath = Vec<z::Point64>;
fn xyz(p: &z::Point64) -> (Coord, Coord, Coord) {
    (p.x, p.y, p.z)
}
fn labeled(points: &[Point], label: Coord) -> ZPath {
    points.iter().map(|p| z::Point64::new_z(p.x, p.y, label)).collect()
}

/// Joins the pieces that belong together where the closed contours were cut open.
fn merge_splits(paths: &mut Vec<ZPath>, starts: impl Iterator<Item = z::Point64>) {
    let mut splits: Vec<_> = starts.map(|p| (xyz(&p), None)).collect();
    splits.sort_unstable();
    let mut i = 0;
    while i < paths.len() {
        let (front, back) = (paths[i][0], paths[i][paths[i].len() - 1]);
        let mut merged = false;
        if (front.x, front.y) != (back.x, back.y) {
            let find = |p: &z::Point64| {
                let at = splits.partition_point(|s| s.0 < xyz(p));
                splits.get(at).is_some_and(|s| s.0 == xyz(p)).then_some(at)
            };
            let start = find(&front);
            if let Some(split) = start.or_else(|| find(&back)) {
                match splits[split].1 {
                    None => splits[split].1 = Some(i),
                    Some(other) => {
                        let mut path = paths.swap_remove(i);
                        let other: &mut ZPath = &mut paths[other];
                        match (xyz(&other[0]) == splits[split].0, start.is_some()) {
                            (true, true) => other.reverse(),
                            (true, false) => std::mem::swap(other, &mut path),
                            (false, true) => {}
                            (false, false) => path.reverse(),
                        }
                        other.append(&mut path);
                        merged = true;
                    }
                }
            }
        }
        if !merged {
            i += 1;
        }
    }
}

/// Finds the expolygon around a point.
struct Locator<'a> {
    expolygons: &'a [ExPolygon],
    tree: Option<AabbTreeIndirect<2>>,
}
impl<'a> Locator<'a> {
    fn new(expolygons: &'a [ExPolygon]) -> Self {
        Self { expolygons, tree: None }
    }
    fn find(&mut self, p: Point) -> Option<usize> {
        let tree = self.tree.get_or_insert_with(|| {
            let boxes = self.expolygons.iter().map(|e| {
                let b = BoundingBox::from_points(&e.contour.points, false);
                let xy = |p: Point| [p.x as f64, p.y as f64];
                let center = b.center();
                (Aabb { min: xy(b.min), max: xy(b.max) }, xy(center))
            });
            AabbTreeIndirect::new(&boxes.collect::<Vec<_>>())
        });
        tree.candidates([p.x as f64, p.y as f64]).into_iter().find(|&i| self.expolygons[i].contains(p, true))
    }
}

/// Finds where the sources touch the boundaries. The seeds are sorted by boundary, then by source.
pub fn wave_seeds(src: &[ExPolygon], boundary: &[ExPolygon], tiny_expansion: f32) -> Vec<WaveSeed> {
    if src.is_empty() || boundary.is_empty() {
        return vec![];
    }
    // Points carry the index of their boundary counted from 1, and then those of the sources.
    let src_begin = boundary.len() as Coord + 1;
    let src_end = src_begin + src.len() as Coord;
    let is_src = |z: Coord| (src_begin..src_end).contains(&z);
    let is_boundary = |z: Coord| (1..src_begin).contains(&z);
    let clip: z::Paths64 = boundary
        .iter()
        .enumerate()
        .flat_map(|(i, e)| e.contours().map(move |c| labeled(&c.points, i as Coord + 1)))
        .collect();
    let mut subject = z::Paths64::new();
    for (i, expolygon) in src.iter().enumerate() {
        for (contour, delta) in std::iter::once((&expolygon.contour, tiny_expansion))
            .chain(expolygon.holes.iter().map(|h| (h, -tiny_expansion)))
        {
            let mut contour = contour.clone();
            contour.set_counter_clockwise(true);
            for grown in offset_polygon(&contour, delta, Join::new(JoinType::Square, 3.)) {
                let mut path = labeled(&grown.points, src_begin + i as Coord);
                path.push(path[0]);
                subject.push(path);
            }
        }
    }
    let crossings = Rc::new(RefCell::new(vec![]));
    let mut clipper = z::Clipper64::new();
    clipper.set_preserve_collinear(false);
    clipper.set_z_callback({
        let crossings = crossings.clone();
        move |a, b, c, d, p| {
            let ends = [a, b, c, d];
            if ends.iter().any(|q| q.x == p.x && q.y == p.y) {
                return;
            }
            let mut labels = ends.map(|q| q.z).to_vec();
            labels.sort_unstable();
            labels.dedup();
            p.z = match labels[..] {
                [label] => label,
                _ => {
                    let mut crossings = crossings.borrow_mut();
                    crossings.push((labels[0], labels[1]));
                    -(crossings.len() as Coord)
                }
            };
        }
    });
    clipper.add_open_subject(&subject);
    clipper.add_clip(&clip);
    let (mut segments, mut open) = (z::Paths64::new(), z::Paths64::new());
    clipper.execute(z::ClipType::Intersection, z::FillRule::NonZero, &mut segments, Some(&mut open));
    segments.append(&mut open);
    merge_splits(&mut segments, subject.iter().map(|p| p[0]));

    let crossings = crossings.borrow();
    let mut locator = Locator::new(boundary);
    let mut out = vec![];
    for path in segments {
        let (mut front, mut back) = (path[0], path[path.len() - 1]);
        let points = || path.iter().map(|p| Point::new(p.x, p.y)).collect();
        let source = |z: Coord| (z - src_begin) as usize;
        let start = Point::new(front.x, front.y);
        let closed = xyz(&front) == xyz(&back);
        if !closed && front.z >= 0 && back.z >= 0 {
            // Both ends are vertices of the input, so no crossing was recorded.
            let Some(src) = path.iter().find(|p| is_src(p.z)) else { continue };
            let boundary = path.iter().find(|p| is_boundary(p.z)).map(|p| p.z as usize - 1);
            if let Some(boundary) = boundary.or_else(|| locator.find(start)) {
                out.push(WaveSeed { src: source(src.z), boundary, path: points() });
            }
            continue;
        }
        if closed
            && front.z < src_begin
            && let Some(p) = path.iter().rfind(|p| p.z >= src_begin)
        {
            (front, back) = (*p, *p);
        }
        let crossing = |p: z::Point64| {
            let (boundary, src) = *(p.z < 0).then(|| &crossings[(-p.z - 1) as usize])?;
            (is_boundary(boundary) && is_src(src)).then_some((boundary, src))
        };
        if let Some((boundary, src)) = crossing(front).or_else(|| crossing(back)) {
            out.push(WaveSeed { src: source(src), boundary: boundary as usize - 1, path: points() });
        } else if let Some(boundary) = locator.find(Point::new(front.x, front.y)) {
            // A closed contour inside a boundary.
            out.push(WaveSeed { src: source(front.z), boundary, path: points() });
        }
    }
    sort_by(&mut out, |a, b| (a.boundary, a.src).cmp(&(b.boundary, b.src)));
    out
}

fn propagate_wave(seeds: &[WaveSeed], boundary: &ExPolygon, p: &RegionExpansionParameters) -> Vec<Polygon> {
    let mut near = BoundingBox::default();
    for seed in seeds {
        near.merge_box(BoundingBox::from_points(&seed.path, true));
    }
    near.offset(f64::from(p.max_inflation));
    let clip = clip_all_to_bbox(boundary, near, false);
    let join = Join::new(JoinType::Round, p.arc_tolerance);
    let mut wave = vec![];
    for WaveSeed { path, .. } in seeds {
        let end = if path.first() == path.last() { EndType::Joined } else { EndType::Round };
        wave.extend(offset_lines(&Polyline::new(path.clone()), p.initial_step, join, end, 0.));
    }
    wave = intersection_filled(&wave, &clip, FillRule::Positive);
    for _ in 0..p.num_other_steps {
        let grown: Vec<_> = wave.iter().flat_map(|w| offset_polygon(w, p.other_step, join)).collect();
        wave = intersection_filled(&grown, &clip, FillRule::Positive);
    }
    wave
}

/// The waves from sorted seeds, in the order of the seeds.
pub fn propagate_waves(
    seeds: &[WaveSeed],
    boundary: &[ExPolygon],
    parameters: &RegionExpansionParameters,
) -> Vec<RegionExpansion<Polygon>> {
    seeds
        .chunk_by(|a, b| (a.boundary, a.src) == (b.boundary, b.src))
        .flat_map(|seeds| {
            let WaveSeed { src, boundary: b, .. } = seeds[0];
            let wave = propagate_wave(seeds, &boundary[b], parameters);
            wave.into_iter().map(move |area| RegionExpansion { area, src, boundary: b })
        })
        .collect()
}

/// [`propagate_waves`] with the contours of each source in each boundary made into expolygons.
pub fn propagate_waves_ex(
    seeds: &[WaveSeed],
    boundary: &[ExPolygon],
    parameters: &RegionExpansionParameters,
) -> Vec<RegionExpansion<ExPolygon>> {
    propagate_waves(seeds, boundary, parameters)
        .chunk_by(|a, b| (a.boundary, a.src) == (b.boundary, b.src))
        .flat_map(|group| {
            let &RegionExpansion { src, boundary, .. } = &group[0];
            let areas = if let [one] = group {
                vec![ExPolygon { contour: one.area.clone(), holes: vec![] }]
            } else {
                union_ex(&group.iter().map(|e| e.area.clone()).collect::<Vec<_>>())
            };
            areas.into_iter().map(move |area| RegionExpansion { area, src, boundary })
        })
        .collect()
}

pub fn merge_expansions_into_expolygons(
    src: Vec<ExPolygon>,
    mut expanded: Vec<RegionExpansion<Polygon>>,
) -> Vec<ExPolygon> {
    sort_by(&mut expanded, |a, b| a.src.cmp(&b.src));
    let mut expanded = expanded.into_iter().peekable();
    let mut out = vec![];
    for (i, expolygon) in src.into_iter().enumerate() {
        let mut all = vec![];
        while let Some(e) = expanded.next_if(|e| e.src == i) {
            all.push(e.area);
        }
        if all.is_empty() {
            out.push(expolygon);
            continue;
        }
        let sample = expolygon.contour.points[0];
        all.push(expolygon.contour);
        all.extend(expolygon.holes);
        let mut merged = union_safety_offset_ex(&all);
        // Growing should keep one piece. If not, the piece around the source counts.
        let keep =
            if merged.len() > 1 { Locator::new(&merged).find(sample) } else { (!merged.is_empty()).then_some(0) };
        out.extend(keep.map(|i| merged.swap_remove(i)));
    }
    out
}
