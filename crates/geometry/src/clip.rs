//! ClipperUtils.cpp: boolean operations and offsets of polygons and paths.
//!
//! Where upstream overloads a function for every container of contours, one
//! function here takes any [`PathSource`].
use crate::{
    Aabb, AabbTreeIndirect, BoundingBox, Coord, ExPolygon, Extents, Line, Point, Polygon, Polyline, Scale, Surface,
    chain_points, douglas_peucker,
};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_clipper2::{self as c2, Clipper64, ClipperOffset, Path64, Paths64, Point64, PolyTree64};
pub use orca_clipper2::{ClipType, EndType, FillRule, JoinType};
use rayon::prelude::*;
use std::collections::HashMap;

/// Growth of a clip that has to swallow contours touching it.
pub const SAFETY_OFFSET: f32 = 10.;
/// Edges shorter than this part of an offset are dropped before offsetting.
const SHORTEST_EDGE_FACTOR: f64 = 0.005;

/// How offset corners are joined. For round joins `limit` is the arc tolerance,
/// for the others the miter limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Join {
    pub kind: JoinType,
    pub limit: f64,
}
impl Join {
    pub const MITER: Self = Self::new(JoinType::Miter, 3.);
    /// The default for open lines.
    pub const SQUARE: Self = Self::new(JoinType::Square, 0.);
    pub const fn new(kind: JoinType, limit: f64) -> Self {
        Self { kind, limit }
    }
}
impl Default for Join {
    fn default() -> Self {
        Self::MITER
    }
}

/// Anything made of point sequences.
pub trait PathSource {
    fn paths(&self) -> impl Iterator<Item = &[Point]>;
}
impl PathSource for Polygon {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        std::iter::once(&self.points[..])
    }
}
impl PathSource for Polyline {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        std::iter::once(&self.points[..])
    }
}
impl PathSource for ExPolygon {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        self.contours().map(|c| &c.points[..])
    }
}
impl PathSource for Surface {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        self.expolygon.paths()
    }
}
impl<T: PathSource> PathSource for [T] {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        self.iter().flat_map(T::paths)
    }
}
impl<T: PathSource> PathSource for Vec<T> {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        self[..].paths()
    }
}
impl<T: PathSource + ?Sized> PathSource for &T {
    fn paths(&self) -> impl Iterator<Item = &[Point]> {
        (**self).paths()
    }
}

impl From<Point> for Point64 {
    fn from(p: Point) -> Self {
        Self::new(p.x, p.y)
    }
}
impl From<Point64> for Point {
    fn from(p: Point64) -> Self {
        Self::new(p.x, p.y)
    }
}

fn to_paths64(source: &(impl PathSource + ?Sized)) -> Paths64 {
    source.paths().map(|p| p.iter().map(|&p| p.into()).collect()).collect()
}
fn to_polygon(path: &Path64) -> Polygon {
    Polygon::new(path.iter().map(|&p| p.into()).collect())
}
fn to_polygons(paths: &Paths64) -> Vec<Polygon> {
    paths.iter().map(to_polygon).collect()
}

/// The two shapes a clipping result comes in.
trait Solution: Default {
    fn clip(&mut self, clipper: &mut Clipper64, kind: ClipType, fill: FillRule);
    fn offset(&mut self, offset: &mut ClipperOffset, delta: f64);
}
impl Solution for Paths64 {
    fn clip(&mut self, clipper: &mut Clipper64, kind: ClipType, fill: FillRule) {
        clipper.execute(kind, fill, self, None);
    }
    fn offset(&mut self, offset: &mut ClipperOffset, delta: f64) {
        offset.execute(delta, self)
    }
}
impl Solution for PolyTree64 {
    fn clip(&mut self, clipper: &mut Clipper64, kind: ClipType, fill: FillRule) {
        clipper.execute_tree(kind, fill, self, &mut Paths64::new());
    }
    fn offset(&mut self, offset: &mut ClipperOffset, delta: f64) {
        offset.execute_tree(delta, self)
    }
}

fn clip_paths<S: Solution>(kind: ClipType, subject: &Paths64, clip: &Paths64, fill: FillRule) -> S {
    let mut clipper = Clipper64::new();
    clipper.set_preserve_collinear(false);
    clipper.add_subject(subject);
    if !clip.is_empty() {
        clipper.add_clip(clip)
    }
    let mut out = S::default();
    out.clip(&mut clipper, kind, fill);
    out
}
fn clip_open(kind: ClipType, subject: &Paths64, clip: &Paths64) -> Vec<Polyline> {
    let mut clipper = Clipper64::new();
    clipper.set_preserve_collinear(false);
    clipper.add_open_subject(subject);
    if !clip.is_empty() {
        clipper.add_clip(clip)
    }
    let (mut closed, mut open) = (Paths64::new(), Paths64::new());
    clipper.execute(kind, FillRule::NonZero, &mut closed, Some(&mut open));
    open.into_iter().map(|p| Polyline::new(p.into_iter().map(Point::from).collect())).collect()
}

// Results as expolygons

/// Whether `outer` encloses `inner`, two contours of one result. They may touch
/// but not cross, so the first vertex clear of `outer` decides; when there is
/// none, a point inside `inner` does.
fn path_encloses(outer: &Polygon, inner: &Polygon) -> bool {
    // The rounding of both contours and of the projection.
    const TOUCHING: f64 = 3.;
    let clear = inner.points.iter().copied().find(|&p| !outer.on_boundary(p, TOUCHING));
    clear.or_else(|| interior_point(inner)).is_some_and(|p| outer.contains(p, true))
}

/// Turns a result tree into expolygons. Clipper2 sometimes puts a contour at the
/// wrong level, so its orientation decides what it is: clockwise contours found
/// where an outline belongs are kept aside and given to the outline around them.
struct Nesting<'a> {
    tree: &'a PolyTree64,
    strays: Vec<&'a Path64>,
}
impl<'a> Nesting<'a> {
    fn new(tree: &'a PolyTree64) -> Self {
        Self { tree, strays: vec![] }
    }
    fn append(&mut self, node: usize, out: &mut Vec<ExPolygon>) {
        let tree = self.tree;
        let node = &tree.nodes[node];
        if c2::area(node.polygon()) < 0. {
            self.strays.push(node.polygon());
            for &island in node.children() {
                self.append(island, out)
            }
            return;
        }
        let at = out.len();
        out.push(ExPolygon { contour: to_polygon(node.polygon()), holes: vec![] });
        for &child in node.children() {
            let hole = &tree.nodes[child];
            if c2::area(hole.polygon()) > 0. {
                self.append(child, out)
            } else {
                out[at].holes.push(to_polygon(hole.polygon()));
                for &island in hole.children() {
                    self.append(island, out)
                }
            }
        }
    }
    /// Gives each stray hole to the smallest outline in `out` around it.
    fn attach_strays(self, out: &mut Vec<ExPolygon>) {
        if self.strays.is_empty() {
            return;
        }
        // Touching contours overlap by less than two units.
        const SLACK: f64 = 10.;
        let boxed = |contour: &Polygon, grow: f64| {
            let b = BoundingBox::from_points(&contour.points, false);
            Aabb {
                min: [b.min.x as f64 - grow, b.min.y as f64 - grow],
                max: [b.max.x as f64 + grow, b.max.y as f64 + grow],
            }
        };
        let boxes: Vec<_> = out
            .iter()
            .map(|e| {
                let b = boxed(&e.contour, SLACK);
                let center = [0, 1].map(|d| ((b.min[d] + b.max[d]) / 2.).trunc());
                (b, center)
            })
            .collect();
        let tree = AabbTreeIndirect::new(&boxes);
        let mut areas = vec![None; out.len()];
        for path in self.strays {
            let hole = to_polygon(path);
            let hole_area = -c2::area(path);
            let hole_box = boxed(&hole, 0.);
            let mut candidates = vec![];
            tree.visit(
                |b| (0..2).all(|d| b.min[d] <= hole_box.min[d] && hole_box.max[d] <= b.max[d]),
                |i| candidates.push((*areas[i].get_or_insert_with(|| out[i].contour.area()), i)),
            );
            sort_by(&mut candidates, |a, b| a.0.total_cmp(&b.0));
            let larger = candidates.partition_point(|c| c.0 <= hole_area);
            match candidates[larger..].iter().find(|&&(_, i)| path_encloses(&out[i].contour, &hole)) {
                Some(&(_, i)) => out[i].holes.push(hole),
                None => out.push(ExPolygon { contour: hole, holes: vec![] }),
            }
        }
    }
}
fn to_expolygons(tree: &PolyTree64) -> Vec<ExPolygon> {
    let mut out = vec![];
    let mut nesting = Nesting::new(tree);
    for &outer in tree.root().children() {
        nesting.append(outer, &mut out)
    }
    nesting.attach_strays(&mut out);
    out
}

// Offsets

/// Appends a path without the vertices closer than `shortest` to the last kept one.
fn append_offset_path<P: Copy + Into<Point64>>(out: &mut Paths64, path: &[P], shortest: f64, end: EndType) -> bool {
    let Some(&first) = path.first() else { return false };
    let first = first.into();
    let shortest2 = shortest * shortest;
    let same = |a: Point64, b: Point64| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        if shortest2 > 0. { dx * dx + dy * dy < shortest2 } else { dx == 0. && dy == 0. }
    };
    let mut len = path.len();
    if matches!(end, EndType::Polygon | EndType::Joined) {
        while len > 1 && same(path[len - 1].into(), first) {
            len -= 1
        }
    }
    let mut dst = Vec::with_capacity(len);
    dst.push(first);
    let mut last = first;
    for &p in &path[1..len] {
        let p = p.into();
        if !same(p, last) {
            dst.push(p);
            last = p
        }
    }
    if end == EndType::Polygon && dst.len() < 3 {
        return false;
    }
    out.push(dst);
    true
}
fn shortest_edge(delta: f32) -> f64 {
    (delta as f64 * SHORTEST_EDGE_FACTOR).abs()
}
/// Without a round join, a positive `cap_tolerance` sets the precision of round caps.
fn offset_setup(delta: f32, join: Join, cap_tolerance: f64) -> ClipperOffset {
    let mut offset = ClipperOffset::new_default();
    let max_arc_tolerance = delta.abs() as f64 * 0.25;
    if join.kind == JoinType::Round {
        offset.set_arc_tolerance(if join.limit > 0. { join.limit.min(max_arc_tolerance) } else { 0.25 })
    } else {
        offset.set_miter_limit(join.limit.max(2.));
        offset.set_arc_tolerance(if cap_tolerance > 0. { cap_tolerance } else { 0.25 }.min(max_arc_tolerance))
    }
    offset
}
/// Whether every clockwise path lies in the box of a counter-clockwise one, so
/// that all paths can be offset together.
fn offsets_as_group(paths: &Paths64, areas: &[f64]) -> bool {
    let boxes = |hole: bool| {
        let wanted = move |&(_, a): &(&Path64, &f64)| if hole { *a < 0. } else { *a > 0. };
        paths.iter().zip(areas).filter(wanted).map(|(p, _)| c2::get_bounds_path(p))
    };
    let outlines: Vec<_> = boxes(false).collect();
    boxes(true)
        .all(|h| outlines.iter().any(|r| r.left < h.left && r.right > h.right && r.top < h.top && r.bottom > h.bottom))
}
fn offset_closed<'a, S: Solution, P: Copy + Into<Point64> + 'a>(
    src: impl Iterator<Item = &'a [P]>,
    delta: f32,
    join: Join,
) -> S {
    let mut paths = Paths64::new();
    for path in src {
        append_offset_path(&mut paths, path, shortest_edge(delta), EndType::Polygon);
    }
    let areas: Vec<f64> = paths.iter().map(c2::area).collect();
    let mut offset = offset_setup(delta, join, 0.);
    let mut out = S::default();
    if offsets_as_group(&paths, &areas) {
        // Clipper2 would grow degenerate paths even for a negative offset.
        if delta < 0. && areas.iter().all(|&a| a == 0.) {
            return out;
        }
        offset.add_paths(&paths, join.kind, EndType::Polygon);
        out.offset(&mut offset, delta as f64);
        return out;
    }
    let (mut all, mut single) = (Paths64::new(), Paths64::new());
    for (path, area) in paths.iter().zip(areas) {
        if area == 0. && delta < 0. {
            continue;
        }
        offset.clear();
        offset.add_path(path, join.kind, EndType::Polygon);
        // A lone clockwise path is reversed by Clipper2; the flipped sign shrinks it as a hole.
        offset.execute(if area < 0. { -delta } else { delta } as f64, &mut single);
        all.append(&mut single)
    }
    clip_paths(ClipType::Union, &all, &vec![], if delta > 0. { FillRule::NonZero } else { FillRule::Positive })
}
/// Offsets contours and holes whatever their orientation.
fn offset_expolygons<'a, S: Solution>(src: impl Iterator<Item = &'a ExPolygon>, delta: f32, join: Join) -> S {
    let shortest = shortest_edge(delta);
    let mut paths = Paths64::new();
    for poly in src {
        if !append_offset_path(&mut paths, &poly.contour.points, shortest, EndType::Polygon) {
            continue;
        }
        let contour = paths.last_mut().expect("just appended");
        let area = c2::area(contour);
        if area == 0. {
            // A degenerate contour vanishes when shrunk and has no holes when grown.
            if delta < 0. {
                paths.pop();
            }
            continue;
        }
        if area < 0. {
            contour.reverse()
        }
        for hole in &poly.holes {
            if append_offset_path(&mut paths, &hole.points, shortest, EndType::Polygon) {
                let hole = paths.last_mut().expect("just appended");
                let area = c2::area(hole);
                if area == 0. {
                    paths.pop();
                } else if area > 0. {
                    hole.reverse()
                }
            }
        }
    }
    let mut offset = offset_setup(delta, join, 0.);
    offset.add_paths(&paths, join.kind, EndType::Polygon);
    let mut out = S::default();
    out.offset(&mut offset, delta as f64);
    out
}
fn offset_again<S: Solution>(first: &Paths64, delta: f32, join: Join) -> S {
    offset_closed(first.iter().map(Vec::as_slice), delta, join)
}

mod sealed {
    use super::*;
    pub struct Paths(pub(super) Paths64);
    pub struct Tree(pub(super) PolyTree64);
    pub trait Areas {
        fn grow(&self, delta: f32, join: Join) -> Paths;
        fn grow_tree(&self, delta: f32, join: Join) -> Tree;
    }
}
use sealed::Areas;

macro_rules! areas {
    ($t:ty, |$s:ident| $iter:expr, $offset:ident) => {
        impl Areas for $t {
            fn grow(&self, delta: f32, join: Join) -> sealed::Paths {
                let $s = self;
                sealed::Paths($offset($iter, delta, join))
            }
            fn grow_tree(&self, delta: f32, join: Join) -> sealed::Tree {
                let $s = self;
                sealed::Tree($offset($iter, delta, join))
            }
        }
    };
}
// Plain polygons keep their meaning as contours or holes by orientation.
areas!([Polygon], |s| s.paths(), offset_closed);
areas!(ExPolygon, |s| std::iter::once(s), offset_expolygons);
areas!([ExPolygon], |s| s.iter(), offset_expolygons);
areas!([Surface], |s| s.iter().map(|s| &s.expolygon), offset_expolygons);
areas!([&Surface], |s| s.iter().map(|s| &s.expolygon), offset_expolygons);
impl<T> Areas for Vec<T>
where
    [T]: Areas,
{
    fn grow(&self, delta: f32, join: Join) -> sealed::Paths {
        self[..].grow(delta, join)
    }
    fn grow_tree(&self, delta: f32, join: Join) -> sealed::Tree {
        self[..].grow_tree(delta, join)
    }
}

/// Grows (or shrinks, when `delta` is negative) polygons, expolygons or surfaces.
pub fn offset(src: &(impl Areas + ?Sized), delta: f32, join: Join) -> Vec<Polygon> {
    to_polygons(&src.grow(delta, join).0)
}
pub fn offset_ex(src: &(impl Areas + ?Sized), delta: f32, join: Join) -> Vec<ExPolygon> {
    to_expolygons(&src.grow_tree(delta, join).0)
}
/// Offsets one polygon on its own: a clockwise one shrinks as a hole and stays clockwise.
pub fn offset_polygon(polygon: &Polygon, delta: f32, join: Join) -> Vec<Polygon> {
    let mut paths = Paths64::new();
    if !append_offset_path(&mut paths, &polygon.points, shortest_edge(delta), EndType::Polygon) {
        return vec![];
    }
    let area = c2::area(&paths[0]);
    if area == 0. && delta < 0. {
        return vec![];
    }
    let mut offset = offset_setup(delta, join, 0.);
    offset.add_paths(&paths, join.kind, EndType::Polygon);
    let mut out = Paths64::new();
    offset.execute(if area < 0. { -delta } else { delta } as f64, &mut out);
    to_polygons(&out)
}
/// The area within `delta` of open lines. A positive `cap_tolerance` sets the
/// precision of round caps; 0 takes the default.
pub fn offset_lines(
    lines: &(impl PathSource + ?Sized),
    delta: f32,
    join: Join,
    end: EndType,
    cap_tolerance: f64,
) -> Vec<Polygon> {
    if end == EndType::Polygon {
        return to_polygons(&offset_closed(lines.paths(), delta, join));
    }
    let mut paths = Paths64::new();
    for path in lines.paths() {
        append_offset_path(&mut paths, path, shortest_edge(delta), end);
    }
    let mut offset = offset_setup(delta, join, cap_tolerance);
    offset.add_paths(&paths, join.kind, end);
    let mut out = Paths64::new();
    offset.execute(delta as f64, &mut out);
    to_polygons(&out)
}
/// The band of `line_width` along closed contours.
pub fn contour_to_polygons(contours: &(impl PathSource + ?Sized), line_width: f32, join: Join) -> Vec<Polygon> {
    offset_lines(contours, line_width / 2., join, EndType::Joined, 0.)
}
pub fn offset2(src: &(impl Areas + ?Sized), delta1: f32, delta2: f32, join: Join) -> Vec<Polygon> {
    to_polygons(&offset_again(&src.grow(delta1, join).0, delta2, join))
}
pub fn offset2_ex(src: &(impl Areas + ?Sized), delta1: f32, delta2: f32, join: Join) -> Vec<ExPolygon> {
    to_expolygons(&offset_again(&src.grow(delta1, join).0, delta2, join))
}
/// Grows by `delta1`, then shrinks by `delta2`.
pub fn closing(polygons: &[Polygon], delta1: f32, delta2: f32, join: Join) -> Vec<Polygon> {
    offset2(polygons, delta1, -delta2, join)
}
pub fn closing_ex(src: &(impl Areas + ?Sized), delta1: f32, delta2: f32, join: Join) -> Vec<ExPolygon> {
    offset2_ex(src, delta1, -delta2, join)
}
/// Shrinks by `delta1`, then grows by `delta2`. Takes expolygons as plain
/// oriented contours, unlike [`opening_ex`].
pub fn opening(src: &(impl PathSource + ?Sized), delta1: f32, delta2: f32, join: Join) -> Vec<Polygon> {
    to_polygons(&offset_again(&offset_closed(src.paths(), -delta1, join), delta2, join))
}
pub fn opening_ex(src: &(impl Areas + ?Sized), delta: f32, join: Join) -> Vec<ExPolygon> {
    offset2_ex(src, -delta, delta, join)
}
pub fn union_safety_offset(src: &(impl Areas + ?Sized)) -> Vec<Polygon> {
    offset(src, SAFETY_OFFSET, Join::MITER)
}
pub fn union_safety_offset_ex(src: &(impl Areas + ?Sized)) -> Vec<ExPolygon> {
    offset_ex(src, SAFETY_OFFSET, Join::MITER)
}

// Boolean operations

/// Whether the clip is grown a little first, to swallow slivers along shared edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Safety {
    #[default]
    None,
    Offset,
}

fn clip_with<S: Solution>(
    kind: ClipType,
    subject: &(impl PathSource + ?Sized),
    clip: &(impl PathSource + ?Sized),
    safety: Safety,
) -> S {
    let clip = match safety {
        Safety::None => to_paths64(clip),
        Safety::Offset => offset_closed(clip.paths(), SAFETY_OFFSET, Join::MITER),
    };
    clip_paths(kind, &to_paths64(subject), &clip, FillRule::NonZero)
}

macro_rules! boolean {
    ($($(#[$doc:meta])* $kind:ident $name:ident $safe:ident $ex:ident $safe_ex:ident;)*) => {$(
        $(#[$doc])*
        pub fn $name(subject: &(impl PathSource + ?Sized), clip: &(impl PathSource + ?Sized)) -> Vec<Polygon> {
            $safe(subject, clip, Safety::None)
        }
        pub fn $safe(
            subject: &(impl PathSource + ?Sized),
            clip: &(impl PathSource + ?Sized),
            safety: Safety,
        ) -> Vec<Polygon> {
            to_polygons(&clip_with(ClipType::$kind, subject, clip, safety))
        }
        pub fn $ex(subject: &(impl PathSource + ?Sized), clip: &(impl PathSource + ?Sized)) -> Vec<ExPolygon> {
            $safe_ex(subject, clip, Safety::None)
        }
        pub fn $safe_ex(
            subject: &(impl PathSource + ?Sized),
            clip: &(impl PathSource + ?Sized),
            safety: Safety,
        ) -> Vec<ExPolygon> {
            to_expolygons(&clip_with(ClipType::$kind, subject, clip, safety))
        }
    )*};
}
boolean! {
    /// `subject` without `clip`.
    Difference diff diff_with diff_ex diff_ex_with;
    /// The part of `subject` inside `clip`.
    Intersection intersection intersection_with intersection_ex intersection_ex_with;
    Xor xor xor_with xor_ex xor_ex_with;
}

/// `diff(subject, expand(clip, delta))`, skipping the exact offset of the clip
/// when a coarse one already covers the subject.
pub fn diff_expanded(subject: &[Polygon], clip: &[Polygon], delta: f32) -> Vec<Polygon> {
    if subject.is_empty() {
        return vec![];
    }
    let mut coarse = vec![];
    for path in clip {
        let simplified = polygons_simplify(std::slice::from_ref(path), delta as f64 / 8.);
        let area = simplified.iter().fold(0., |s, p| s + p.area());
        if !simplified.is_empty() && (area > 0.) != path.is_counter_clockwise() {
            coarse.push(path.clone())
        } else {
            coarse.extend(simplified)
        }
    }
    let round = Join::new(JoinType::Round, 0.01 * delta as f64);
    if diff(subject, &offset(&coarse, 0.7f32 * delta, round)).is_empty() {
        return vec![];
    }
    diff(subject, &offset(clip, delta, Join::MITER))
}
pub fn intersection_filled(subject: &[Polygon], clip: &[Polygon], fill: FillRule) -> Vec<Polygon> {
    to_polygons(&clip_paths(ClipType::Intersection, &to_paths64(subject), &to_paths64(clip), fill))
}
pub fn union(subject: &(impl PathSource + ?Sized)) -> Vec<Polygon> {
    union_filled(subject, FillRule::NonZero)
}
pub fn union_filled(subject: &(impl PathSource + ?Sized), fill: FillRule) -> Vec<Polygon> {
    to_polygons(&clip_paths(ClipType::Union, &to_paths64(subject), &vec![], fill))
}
pub fn union_ex(subject: &(impl PathSource + ?Sized)) -> Vec<ExPolygon> {
    union_ex_filled(subject, FillRule::NonZero)
}
pub fn union_ex_filled(subject: &(impl PathSource + ?Sized), fill: FillRule) -> Vec<ExPolygon> {
    to_expolygons(&clip_paths(ClipType::Union, &to_paths64(subject), &vec![], fill))
}
/// ClipperUtils combines two ExPolygons lists as subjects, keeping their winding counts together.
pub fn union_ex_pair(a: &[ExPolygon], b: &[ExPolygon]) -> Vec<ExPolygon> {
    let mut subject = to_paths64(a);
    subject.extend(to_paths64(b));
    to_expolygons(&clip_paths(ClipType::Union, &subject, &vec![], FillRule::NonZero))
}
/// The union of expolygons with polygons.
pub fn union_ex_with(subject: &(impl PathSource + ?Sized), other: &(impl PathSource + ?Sized)) -> Vec<ExPolygon> {
    to_expolygons(&clip_with(ClipType::Union, subject, other, Safety::None))
}

// Clips reduced to the neighbourhood of the subject

/// Drops the runs of vertices that lie outside `bbox` on one side, which changes
/// nothing inside it. With `entire`, keeps or drops the polygon as a whole.
pub fn clip_to_bbox(src: &[Point], bbox: BoundingBox, entire: bool) -> Vec<Point> {
    if src.len() < 3 {
        return vec![];
    }
    let sides = |p: Point| {
        u8::from(p.x < bbox.min.x)
            + u8::from(p.x > bbox.max.x) * 2
            + u8::from(p.y > bbox.max.y) * 4
            + u8::from(p.y < bbox.min.y) * 8
    };
    let last = src.len() - 1;
    let mut out = vec![];
    let mut previous = sides(src[last]);
    let mut this = sides(src[0]);
    for i in 0..last {
        let next = sides(src[i + 1]);
        if this == 0 || previous & this & next == 0 {
            out.push(src[i]);
            previous = this
        }
        this = next
    }
    // Never produce a single point.
    if let Some(&first) = out.first() {
        if entire {
            return src.to_vec();
        }
        if this == 0 || previous & this & sides(first) == 0 {
            out.push(src[last])
        }
    }
    out
}
pub fn clip_all_to_bbox(src: &(impl PathSource + ?Sized), bbox: BoundingBox, entire: bool) -> Vec<Polygon> {
    src.paths().map(|p| Polygon::new(clip_to_bbox(p, bbox, entire))).filter(|p| !p.points.is_empty()).collect()
}
fn inflated_extents(src: &(impl Extents + ?Sized), scale: Scale) -> BoundingBox {
    let mut bbox = src.extents();
    bbox.offset(scale.scaled_epsilon());
    bbox
}
/// [`diff_with`] for a clip that lies mostly away from the subject.
pub fn diff_clipped(subject: &[Polygon], clip: &[Polygon], safety: Safety, scale: Scale) -> Vec<Polygon> {
    diff_with(subject, &clip_all_to_bbox(clip, inflated_extents(subject, scale), false), safety)
}
pub fn diff_ex_clipped(
    subject: &[ExPolygon],
    clip: &(impl PathSource + ?Sized),
    safety: Safety,
    scale: Scale,
) -> Vec<ExPolygon> {
    diff_ex_with(subject, &clip_all_to_bbox(clip, inflated_extents(subject, scale), false), safety)
}
pub fn intersection_clipped(subject: &[Polygon], clip: &[Polygon], safety: Safety, scale: Scale) -> Vec<Polygon> {
    intersection_with(subject, &clip_all_to_bbox(clip, inflated_extents(subject, scale), false), safety)
}

/// Expolygons whose centers share a tile of a grid.
#[derive(Clone, Debug, Default)]
pub struct Tile {
    pub bbox: BoundingBox,
    pub members: Vec<usize>,
}
pub fn tile_expolygons(expolygons: &[ExPolygon], per_tile: usize) -> Vec<Tile> {
    let boxes: Vec<_> = expolygons.iter().map(|e| BoundingBox::from_points(&e.contour.points, false)).collect();
    let mut extent = BoundingBox::default();
    for &b in &boxes {
        extent.merge_box(b)
    }
    if !extent.defined {
        return vec![];
    }
    let tiles = ((expolygons.len() as f64 / per_tile.max(1) as f64).sqrt() as Coord).clamp(1, 32);
    let size = extent.size();
    let (w, h) = ((size.x / tiles + 1).max(1), (size.y / tiles + 1).max(1));
    let mut out = vec![Tile::default(); (tiles * tiles) as usize];
    for (i, &b) in boxes.iter().enumerate() {
        let c = b.center() - extent.min;
        let tile = (c.y / h).clamp(0, tiles - 1) * tiles + (c.x / w).clamp(0, tiles - 1);
        let tile = &mut out[tile as usize];
        tile.members.push(i);
        tile.bbox.merge_box(b)
    }
    out.retain(|t| !t.members.is_empty());
    out
}
fn clip_by_piece(
    kind: ClipType,
    subject: &[ExPolygon],
    clip: &[Polygon],
    safety: Safety,
    scale: Scale,
) -> Vec<ExPolygon> {
    let tiles = tile_expolygons(subject, 32);
    if tiles.len() <= 1 {
        return to_expolygons(&clip_with(kind, subject, clip, safety));
    }
    let boxes: Vec<_> = clip.iter().map(|p| BoundingBox::from_points(&p.points, false)).collect();
    let pieces: Vec<Vec<ExPolygon>> = tiles
        .par_iter()
        .map(|tile| {
            let members: Vec<&ExPolygon> = tile.members.iter().map(|&i| &subject[i]).collect();
            // Grown so that the cut edges stay clear of the subject.
            let mut bbox = tile.bbox;
            bbox.offset(scale.scaled_epsilon());
            let near: Vec<&Polygon> =
                clip.iter().zip(&boxes).filter(|(_, b)| b.overlap(bbox)).map(|(p, _)| p).collect();
            to_expolygons(&clip_with(kind, &members, &clip_all_to_bbox(&near, bbox, false), safety))
        })
        .collect();
    pieces.into_iter().flatten().collect()
}
/// [`diff_ex_with`] split into tiles worked on in parallel, for thousands of small subjects.
pub fn diff_ex_by_piece(subject: &[ExPolygon], clip: &[Polygon], safety: Safety, scale: Scale) -> Vec<ExPolygon> {
    clip_by_piece(ClipType::Difference, subject, clip, safety, scale)
}
pub fn intersection_ex_by_piece(
    subject: &[ExPolygon],
    clip: &[Polygon],
    safety: Safety,
    scale: Scale,
) -> Vec<ExPolygon> {
    clip_by_piece(ClipType::Intersection, subject, clip, safety, scale)
}

/// A point strictly inside a polygon: the middle of the widest span in the
/// tallest band between vertex heights that has one.
pub fn interior_point(polygon: &Polygon) -> Option<Point> {
    let points = &polygon.points;
    let mut heights: Vec<Coord> = points.iter().map(|p| p.y).collect();
    heights.sort_unstable();
    heights.dedup();
    let mut bands: Vec<_> = heights.windows(2).map(|h| (h[0], h[1])).filter(|(low, high)| high - low >= 2).collect();
    sort_by(&mut bands, |a, b| (b.1 - b.0).cmp(&(a.1 - a.0)));
    bands.into_iter().find_map(|(low, high)| {
        let y = low + (high - low) / 2;
        let mut crossings = vec![];
        let mut a = *points.last()?;
        for &b in points {
            if (a.y > y) != (b.y > y) {
                crossings.push(a.x as f64 + (y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64)
            }
            a = b
        }
        crossings.sort_unstable_by(f64::total_cmp);
        let (mut left, mut right) = (0., 0.);
        for c in crossings.chunks_exact(2) {
            if c[1] - c[0] > right - left {
                (left, right) = (c[0], c[1])
            }
        }
        let p = Point::new((0.5 * (left + right)).round() as Coord, y);
        (right > left && polygon.contains(p, false)).then_some(p)
    })
}

// Open paths

/// Joins the pieces of closed contours that were cut only at their first point.
fn recombine(polylines: &mut Vec<Polyline>) {
    let mut i = 0;
    while i < polylines.len() {
        let mut j = i + 1;
        while j < polylines.len() {
            let (head, tail) = polylines.split_at_mut(j);
            let (a, b) = (&mut head[i].points, &mut tail[0].points);
            let ends = |p: &[Point]| (p[0], p[p.len() - 1]);
            let ((a0, a1), (b0, b1)) = (ends(a), ends(b));
            if a1 == b0 {
                a.extend_from_slice(&b[1..])
            } else if a0 == b1 {
                a.splice(0..0, b[..b.len() - 1].iter().copied());
            } else if a0 == b0 {
                a.splice(0..0, b[1..].iter().rev().copied());
            } else if a1 == b1 {
                a.extend(b[..b.len() - 1].iter().rev())
            } else {
                j += 1;
                continue;
            }
            polylines.remove(j);
        }
        i += 1
    }
}
fn clip_closed_lines(
    kind: ClipType,
    subject: &(impl PathSource + ?Sized),
    clip: &(impl PathSource + ?Sized),
) -> Vec<Polyline> {
    let mut paths = to_paths64(subject);
    for path in &mut paths {
        path.extend(path.first().copied())
    }
    let mut out = clip_open(kind, &paths, &to_paths64(clip));
    recombine(&mut out);
    out
}
/// The parts of open lines outside `clip`.
pub fn diff_pl(subject: &(impl PathSource + ?Sized), clip: &(impl PathSource + ?Sized)) -> Vec<Polyline> {
    clip_open(ClipType::Difference, &to_paths64(subject), &to_paths64(clip))
}
/// The parts of open lines inside `clip`.
pub fn intersection_pl(subject: &(impl PathSource + ?Sized), clip: &(impl PathSource + ?Sized)) -> Vec<Polyline> {
    clip_open(ClipType::Intersection, &to_paths64(subject), &to_paths64(clip))
}
/// The parts of polygon outlines outside `clip`.
pub fn diff_outlines(subject: &[Polygon], clip: &[Polygon]) -> Vec<Polyline> {
    clip_closed_lines(ClipType::Difference, subject, clip)
}
/// The parts of polygon outlines inside `clip`.
pub fn intersection_outlines(subject: &[Polygon], clip: &[Polygon]) -> Vec<Polyline> {
    clip_closed_lines(ClipType::Intersection, subject, clip)
}
fn clip_lines(kind: ClipType, subject: &[Line], clip: &[Polygon]) -> Vec<Line> {
    let paths = subject.iter().map(|l| vec![l.a.into(), l.b.into()]).collect();
    let pieces = clip_open(kind, &paths, &to_paths64(clip));
    pieces
        .iter()
        .filter(|p| p.points.len() >= 2)
        .map(|p| Line::new(p.points[0], p.points[p.points.len() - 1]))
        .collect()
}
pub fn diff_ln(subject: &[Line], clip: &[Polygon]) -> Vec<Line> {
    clip_lines(ClipType::Difference, subject, clip)
}
pub fn intersection_ln(subject: &[Line], clip: &[Polygon]) -> Vec<Line> {
    clip_lines(ClipType::Intersection, subject, clip)
}

/// Puts the pieces that clipping left of `source` back in its order and direction.
pub fn restore_source_path_order(source: &Polyline, fragments: &mut Vec<Polyline>) {
    let src = &source.points;
    if src.len() < 2 || fragments.is_empty() {
        return;
    }
    let mut index = HashMap::with_capacity(src.len());
    for (i, &p) in src.iter().enumerate() {
        index.entry(p).or_insert(i);
    }
    let mut keyed: Vec<_> = std::mem::take(fragments)
        .into_iter()
        .map(|mut piece| {
            let first = piece.points[0];
            let along = piece.points[piece.points.len() - 1] - first;
            let front = piece.points.iter().find_map(|p| index.get(p).copied());
            let back = piece.points.iter().rev().find_map(|p| index.get(p).copied());
            let (front, back, direction) = match (front, back) {
                (Some(front), Some(back)) => {
                    (front, back, src[(back + 1).min(src.len() - 1)] - src[front.saturating_sub(1)])
                }
                // Clipping made every vertex, so the piece lies on a single segment.
                _ => {
                    let (mut best, mut at) = (f64::MAX, 0);
                    for i in 0..src.len() - 1 {
                        let d = Line::new(src[i], src[i + 1]).distance_to_squared(first);
                        if d < best {
                            (best, at) = (d, i)
                        }
                    }
                    (at, at, src[at + 1] - src[at])
                }
            };
            if front > back || front == back && along.dot(direction) < 0. {
                piece.reverse()
            }
            let front = front.min(back);
            let segment = src[(front + 1).min(src.len() - 1)] - src[front];
            ((front, (piece.points[0] - src[front]).dot(segment)), piece)
        })
        .collect();
    sort_by(&mut keyed, |a, b| a.0.0.cmp(&b.0.0).then(a.0.1.partial_cmp(&b.0.1).expect("finite offsets")));
    fragments.extend(keyed.into_iter().map(|(_, piece)| piece));
}

// Nested loops

/// Lists loops of one level of a tree, each followed by the loops inside it. A
/// loop turning the wrong way for its level goes under the smallest one around it.
fn traverse_outside_in(tree: &PolyTree64, nodes: &[usize], holes: bool, out: &mut Vec<Polygon>) {
    struct Loop {
        polygon: Polygon,
        area: f64,
        next: Vec<usize>,
        moved: bool,
    }
    let mut loops: Vec<Loop> = nodes
        .iter()
        .map(|&n| {
            let node = &tree.nodes[n];
            Loop {
                polygon: to_polygon(node.polygon()),
                area: c2::area(node.polygon()),
                next: node.children().to_vec(),
                moved: false,
            }
        })
        .collect();
    let (mut fitting, misfits): (Vec<usize>, Vec<usize>) =
        (0..loops.len()).partition(|&i| (loops[i].area < 0.) == holes);
    if !misfits.is_empty() {
        sort_by(&mut fitting, |&a, &b| loops[a].area.abs().total_cmp(&loops[b].area.abs()));
        for misfit in misfits {
            let inner = &loops[misfit];
            let around = fitting
                .iter()
                .copied()
                .find(|&i| loops[i].area.abs() > inner.area.abs() && path_encloses(&loops[i].polygon, &inner.polygon));
            if let Some(i) = around {
                loops[i].next.push(nodes[misfit]);
                loops[misfit].moved = true
            }
        }
    }
    loops.retain(|l| !l.moved);
    let starts: Vec<Point> = loops.iter().map(|l| l.polygon.points[0]).collect();
    for i in chain_points(&starts, None) {
        let mut polygon = std::mem::take(&mut loops[i].polygon);
        if loops[i].area < 0. {
            polygon.points.reverse()
        }
        out.push(polygon);
        traverse_outside_in(tree, &loops[i].next, loops[i].area > 0., out)
    }
}
/// The even-odd union as counter-clockwise loops from the outside in, the loops
/// of a level in a short path along their first points.
pub fn union_pt_chained_outside_in(subject: &[Polygon]) -> Vec<Polygon> {
    let tree: PolyTree64 = clip_paths(ClipType::Union, &to_paths64(subject), &vec![], FillRule::EvenOdd);
    let mut out = vec![];
    traverse_outside_in(&tree, tree.root().children(), false, &mut out);
    out
}
/// The outlines of the even-odd union that lie in no other.
pub fn top_level_islands(polygons: &[Polygon]) -> Vec<Polygon> {
    let tree: PolyTree64 = clip_paths(ClipType::Union, &to_paths64(polygons), &vec![], FillRule::EvenOdd);
    tree.root().children().iter().map(|&n| to_polygon(tree.nodes[n].polygon())).collect()
}
/// The top level expolygons of the even-odd union, and those nested in their holes.
pub fn top_level_expolygons(expolygons: &[ExPolygon]) -> (Vec<ExPolygon>, Vec<ExPolygon>) {
    let tree: PolyTree64 = clip_paths(ClipType::Union, &to_paths64(expolygons), &vec![], FillRule::EvenOdd);
    let mut nested = vec![];
    let mut nesting = Nesting::new(&tree);
    let polygon = |n: usize| to_polygon(tree.nodes[n].polygon());
    let top = tree
        .root()
        .children()
        .iter()
        .map(|&outer| {
            let holes = tree.nodes[outer].children();
            for &island in holes.iter().flat_map(|&h| tree.nodes[h].children()) {
                nesting.append(island, &mut nested)
            }
            ExPolygon { contour: polygon(outer), holes: holes.iter().map(|&h| polygon(h)).collect() }
        })
        .collect();
    nesting.attach_strays(&mut nested);
    (top, nested)
}

impl Polygon {
    fn decimate(&self, tolerance: f64) -> Polygon {
        let mut open = self.points.clone();
        open.extend(self.points.first());
        let mut points = douglas_peucker(&open, tolerance);
        points.pop();
        Polygon::new(points)
    }

    pub fn simplify(&self, tolerance: f64) -> Vec<Polygon> {
        union(&self.decimate(tolerance))
    }
}

impl ExPolygon {
    pub fn simplify_p(&self, tolerance: f64) -> Vec<Polygon> {
        // Repair the rings together so holes keep their winding.
        let rings: Vec<_> = std::iter::once(&self.contour).chain(&self.holes).map(|p| p.decimate(tolerance)).collect();
        union(&rings)
    }

    pub fn simplify(&self, tolerance: f64) -> Vec<ExPolygon> {
        union_ex(&self.simplify_p(tolerance))
    }
}

/// Simplifies contours one by one and repairs what that made intersect.
pub fn polygons_simplify(polygons: &[Polygon], tolerance: f64) -> Vec<Polygon> {
    let mut out = vec![];
    for polygon in polygons {
        let decimated = polygon.decimate(tolerance);
        let ccw = decimated.area() > 0.;
        out.extend(union(&decimated).into_iter().map(|mut p| {
            // The union turns every outline counter-clockwise.
            if !ccw {
                p.points.reverse()
            }
            p
        }))
    }
    out
}

// Offsets that vary along a contour

type Vec2 = [f64; 2];
fn add(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn mul(a: Vec2, k: f64) -> Vec2 {
    [a[0] * k, a[1] * k]
}
fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn perp(v: Vec2) -> Vec2 {
    [v[1], -v[0]]
}
fn normalized(v: Vec2) -> Vec2 {
    let z = dot(v, v);
    if z > 0. { [v[0] / z.sqrt(), v[1] / z.sqrt()] } else { v }
}

/// Moves a contour outwards by one distance per vertex, with mitered corners.
pub fn mitered_offset_path(contour: &[Point], deltas: &[f32], miter_limit: f64) -> Vec<Point> {
    assert_eq!(contour.len(), deltas.len());
    let mut out = vec![];
    if deltas.len() <= 2 {
        return out;
    }
    let miter_limit = if miter_limit > 2. { 2. / (miter_limit * miter_limit) } else { 0.5 };
    let mut push = |p: Vec2| {
        let round = |x: f64| (x + if x < 0. { -0.5 } else { 0.5 }) as Coord;
        out.push(Point::new(round(p[0]), round(p[1])))
    };
    let at = |i: usize| [contour[i].x as f64, contour[i].y as f64];
    let lmin = deltas.iter().copied().fold(f32::MIN, f32::max) as f64 * SHORTEST_EDGE_FACTOR;
    let l2min = lmin * lmin;
    let far = |a: Vec2, b: Vec2| dot(sub(a, b), sub(a, b)) > l2min;
    let mut pt = at(0);
    let Some(ilast) = (1..contour.len()).rev().find(|&i| far(at(i), pt)) else { return out };
    let mut nprev = normalized(perp(sub(pt, at(ilast))));
    let mut i = 0;
    loop {
        let next = (i + 1..=ilast).find(|&j| far(at(j), pt));
        // An edge that is too short at the end merges with the previous one.
        let ptnext = match next {
            Some(j) => at(j),
            None => {
                i = ilast;
                at(0)
            }
        };
        let nnext = normalized(perp(sub(ptnext, pt)));
        let delta = deltas[i] as f64;
        let sin_a = (nprev[0] * nnext[1] - nprev[1] * nnext[0]).clamp(-1., 1.);
        let convex = sin_a * delta;
        let cos_a = dot(nprev, nnext);
        if convex <= -1. {
            push(add(pt, mul(nprev, delta)));
            push(pt);
            push(add(pt, mul(nnext, delta)))
        } else if convex < 1. && cos_a > 0. {
            push(add(pt, mul(nprev, delta)))
        } else {
            let r = 1. + cos_a;
            if r >= miter_limit {
                push(add(pt, mul(add(nprev, nnext), delta / r)))
            } else {
                let dx = (sin_a.atan2(cos_a) / 4.).tan();
                push(add(pt, mul(sub(nprev, mul(perp(nprev), dx)), delta)));
                push(add(pt, mul(add(nnext, mul(perp(nnext), dx)), delta)))
            }
        }
        if i == ilast {
            return out;
        }
        nprev = nnext;
        pt = ptnext;
        i = next.unwrap_or(ilast)
    }
}
/// `deltas` holds the distances of the contour, then those of each hole.
fn variable_offset_paths<S: Solution>(poly: &ExPolygon, deltas: &[Vec<f32>], miter_limit: f64) -> S {
    let unite = |contour: &Polygon, deltas: &[f32], fill| -> Paths64 {
        let raw = Polygon::new(mitered_offset_path(&contour.points, deltas, miter_limit));
        if raw.points.is_empty() { vec![] } else { clip_paths(ClipType::Union, &to_paths64(&raw), &vec![], fill) }
    };
    let contours = unite(&poly.contour, &deltas[0], FillRule::Positive);
    let holes = poly.holes.iter().zip(&deltas[1..]).flat_map(|(hole, d)| unite(hole, d, FillRule::Negative)).collect();
    clip_paths(ClipType::Difference, &contours, &holes, FillRule::NonZero)
}
pub fn variable_offset(poly: &ExPolygon, deltas: &[Vec<f32>], miter_limit: f64) -> Vec<Polygon> {
    to_polygons(&variable_offset_paths(poly, deltas, miter_limit))
}
pub fn variable_offset_ex(poly: &ExPolygon, deltas: &[Vec<f32>], miter_limit: f64) -> Vec<ExPolygon> {
    to_expolygons(&variable_offset_paths(poly, deltas, miter_limit))
}

/// ClipperUtils.cpp tests winding after truncation to the printer grid.
pub fn make_counter_clockwise(points: &[[f64; 2]], scale: Scale) -> Vec<[f64; 2]> {
    let mut result = points.to_vec();
    if !Polygon::new(points.iter().map(|&[x, y]| Point::new_scale(scale, x, y)).collect()).is_counter_clockwise() {
        result.reverse();
    }
    result
}

fn closed_lines<'a>(rings: impl Iterator<Item = &'a Polygon>) -> Vec<Polyline> {
    rings.filter_map(|p| p.split_at_index(0)).collect()
}

impl Polygon {
    pub fn overlaps(&self, other: &[Polygon]) -> bool {
        self.points.first().is_some_and(|&p| {
            !other.is_empty()
                && (!intersection_pl(&closed_lines(other.iter()), self).is_empty()
                    || other.iter().any(|q| q.contains(p, true)))
        })
    }
}

impl ExPolygon {
    pub fn contains_line(&self, line: Line) -> bool {
        self.contains_polyline(&Polyline::new(vec![line.a, line.b]))
    }

    pub fn contains_polyline(&self, line: &Polyline) -> bool {
        // ExPolygon.cpp discards the result of bbox2.inflated(1).
        BoundingBox::from_points(&self.contour.points, false).overlap(BoundingBox::from_points(&line.points, false))
            && diff_pl(line, self).is_empty()
    }

    pub fn contains_polylines(&self, lines: &[Polyline]) -> bool {
        diff_pl(lines, self).is_empty()
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.contour.points.first().is_some_and(|&p| {
            !other.contour.points.is_empty()
                && (!intersection_pl(&closed_lines(other.contours()), self).is_empty() || other.contains(p, true))
        })
    }
}
