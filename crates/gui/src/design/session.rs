//! The sketch that is open: what each tool makes of its clicks, as DesignSketchTool does.
use super::*;
use glam::DVec2 as V;
use orca_cad::{
    Reject, SketchConstraintType as Constraint, SketchEntityConstraintDef as Relation, SketchPointRole as Role,
    inference, plan_constraint,
};
use std::{
    f64::consts::{PI, TAU},
    ops::Range,
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Mode {
    #[default]
    Select,
    Line,
    Polyline,
    Rect,
    CenterRect,
    Circle,
    Arc,
    Slot,
    Polygon,
    Ellipse,
    Spline,
    Point,
    ObliqueRect,
    RoundedRect,
    TwoPointCircle,
    ThreePointCircle,
    TangentArc,
    CenterArc,
    ArcSlot,
    EllipseArc,
    Trim,
    Extend,
    Fillet,
    Chamfer,
    Offset,
    Mirror,
    Move,
    Rotate,
    Scale,
    Array,
    PolarArray,
    Dimension,
}

impl Mode {
    /// The letters that arm the tools while a sketch is open.
    pub const KEYS: [(Key, Self); 15] = [
        (Key::L, Self::Line),
        (Key::R, Self::Rect),
        (Key::C, Self::Circle),
        (Key::A, Self::Arc),
        (Key::S, Self::Slot),
        (Key::E, Self::Ellipse),
        (Key::B, Self::Spline),
        (Key::P, Self::Point),
        (Key::D, Self::Dimension),
        (Key::T, Self::Trim),
        (Key::X, Self::Extend),
        (Key::O, Self::Offset),
        (Key::M, Self::Mirror),
        (Key::F, Self::Fillet),
        (Key::H, Self::Chamfer),
    ];
    /// How many clicks make the shape. A spline takes as many as it gets.
    fn needs(self) -> usize {
        match self {
            Self::Point => 1,
            Self::Line
            | Self::Polyline
            | Self::Rect
            | Self::CenterRect
            | Self::Circle
            | Self::Polygon
            | Self::TwoPointCircle
            | Self::TangentArc => 2,
            Self::Arc
            | Self::Slot
            | Self::Ellipse
            | Self::ObliqueRect
            | Self::RoundedRect
            | Self::ThreePointCircle
            | Self::CenterArc => 3,
            Self::ArcSlot => 4,
            Self::EllipseArc => 5,
            Self::Spline => usize::MAX,
            // The editing tools take entities, not points.
            _ => 0,
        }
    }
    /// `sketch_step_prompt`
    pub fn prompt(self, step: usize, picks: usize) -> &'static str {
        match (self, step) {
            (Self::Select, _) if picks == 0 => {
                "Select — click an entity to pick it  ·  drag an endpoint or center to move it  ·  Shift-click adds  ·  Del removes"
            }
            (Self::Select, _) => "",
            (Self::Line, 0) => "Line — click the start point",
            (Self::Line, _) => "Line — click the end point; its length and angle can then be typed",
            (Self::Polyline, 0) => "Polyline — click the first point",
            (Self::Polyline, _) => {
                "Polyline — click the next point  ·  click the start point to close it  ·  right-click, double-click or Enter ends the chain"
            }
            (Self::Rect, 0) => "Rectangle — click one corner",
            (Self::Rect, _) => "Rectangle — click the opposite corner",
            (Self::CenterRect, 0) => "Center rectangle — click the center",
            (Self::CenterRect, _) => "Center rectangle — click a corner",
            (Self::Circle, 0) => "Circle — click the center",
            (Self::Circle, _) => "Circle — click to set the radius; it can then be typed",
            (Self::Arc, 0) => "Arc — click the start point",
            (Self::Arc, 1) => "Arc — click the end point",
            (Self::Arc, _) => "Arc — click a point the arc passes through",
            (Self::Slot, 0) => "Slot — click one end of the centerline",
            (Self::Slot, 1) => "Slot — click the other end of the centerline",
            (Self::Slot, _) => "Slot — click to set the width",
            (Self::Polygon, 0) => "Polygon — click the center",
            (Self::Polygon, _) => "Polygon — click a vertex (this sets size and orientation)",
            (Self::Ellipse, 0) => "Ellipse — click the center",
            (Self::Ellipse, 1) => "Ellipse — click the end of the major axis",
            (Self::Ellipse, _) => "Ellipse — click a point on the minor axis",
            (Self::Spline, 0) => "Spline — click the first control point",
            (Self::Spline, _) => {
                "Spline — click the next control point  ·  right-click, double-click or Enter finishes the curve"
            }
            (Self::Point, _) => "Point — click to place one; the tool stays armed for more",
            (Self::ObliqueRect, 0) => "Oblique rectangle — click the start of the base edge",
            (Self::ObliqueRect, 1) => "Oblique rectangle — click the end of the base edge (this sets the angle)",
            (Self::ObliqueRect, _) => "Oblique rectangle — click to set the width",
            (Self::RoundedRect, 0) => "Rounded rectangle — click one corner",
            (Self::RoundedRect, 1) => "Rounded rectangle — click the opposite corner",
            (Self::RoundedRect, _) => "Rounded rectangle — click to set the corner radius",
            (Self::TwoPointCircle, 0) => "Circle (2 points) — click one end of the diameter",
            (Self::TwoPointCircle, _) => "Circle (2 points) — click the other end of the diameter",
            (Self::ThreePointCircle, 0) => "Circle (3 points) — click the first point on the circle",
            (Self::ThreePointCircle, 1) => "Circle (3 points) — click the second point",
            (Self::ThreePointCircle, _) => "Circle (3 points) — click the third point",
            (Self::TangentArc, 0) => "Tangent arc — click the endpoint it leaves from",
            (Self::TangentArc, _) => "Tangent arc — click its far end",
            (Self::CenterArc, 0) => "Center arc — click the center",
            (Self::CenterArc, 1) => "Center arc — click the start point (this sets the radius)",
            (Self::CenterArc, _) => "Center arc — click the end point",
            (Self::ArcSlot, 0) => "Arc slot — click the center the slot curves about",
            (Self::ArcSlot, 1) => "Arc slot — click the start of the centerline (this sets the radius)",
            (Self::ArcSlot, 2) => "Arc slot — click the end of the centerline",
            (Self::ArcSlot, _) => "Arc slot — click to set the width",
            (Self::EllipseArc, 0) => "Elliptical arc — click the center",
            (Self::EllipseArc, 1) => "Elliptical arc — click the end of the major axis",
            (Self::EllipseArc, 2) => "Elliptical arc — click a point on the minor axis",
            (Self::EllipseArc, 3) => "Elliptical arc — click where the arc starts",
            (Self::EllipseArc, _) => "Elliptical arc — click where the arc ends",
            (Self::Dimension, 0) => "Dimension — click an entity, or the first of two points",
            (Self::Dimension, _) => "Dimension — click the second point",
            (Self::Trim, _) => "Trim — click a segment where it crosses another entity  ·  Esc to exit",
            (Self::Extend, _) => "Extend — click a line or arc to grow it out to the nearest entity  ·  Esc to exit",
            (Self::Fillet, 0) => "Fillet — click the first of two lines that meet",
            (Self::Fillet, 1) => "Fillet — click the second line",
            (Self::Fillet, _) => {
                "Fillet — drag the arrow, or click the number to type the radius  ·  Enter applies  ·  Esc cancels"
            }
            (Self::Chamfer, 0) => "Chamfer — click the first of two lines that meet",
            (Self::Chamfer, 1) => "Chamfer — click the second line",
            (Self::Chamfer, _) => {
                "Chamfer — drag the arrow, or click the number to type the setback  ·  Enter applies  ·  Esc cancels"
            }
            (Self::Offset, 0) => "Offset — click a curve; its whole outline is offset",
            (Self::Offset, _) => {
                "Offset — drag the arrow to either side, or click the number to type the distance  ·  Enter applies  ·  Esc cancels"
            }
            (Self::Mirror, 0) => "Mirror — first click the LINE to mirror about (a construction line works)",
            (Self::Mirror, _) => "Mirror — axis set  ·  now click the entities to mirror  ·  Esc cancels",
            (Self::Move, 0) => "Move — click the entities to move",
            (Self::Move, _) => "Move — drag the handle, or click the number to type the distance  ·  Enter applies",
            (Self::Rotate, 0) => "Rotate — click the entities to rotate",
            (Self::Rotate, _) => "Rotate — drag the handle, or click the number to type the angle  ·  Enter applies",
            (Self::Scale, 0) => "Scale — click the entities to scale",
            (Self::Scale, _) => "Scale — drag the handle, or click the number to type the factor  ·  Enter applies",
            (Self::Array, 0) => "Array — click the entities to repeat",
            (Self::Array, _) => "Array — drag the handle to set the step, click the count to type it  ·  Enter applies",
            (Self::PolarArray, 0) => "Polar array — click the entities to repeat",
            (Self::PolarArray, _) => {
                "Polar array — drag the handle to set the sweep, click the count to type it  ·  Enter applies"
            }
        }
    }
}

/// A dimension that shows on the canvas and takes a new value.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Quote {
    Length(usize),
    Radius(usize),
    Diameter(usize),
}

impl Quote {
    pub fn title(self) -> &'static str {
        match self {
            Self::Length(_) => "Length",
            Self::Radius(_) => "Radius",
            Self::Diameter(_) => "Diameter",
        }
    }
    pub fn value(self, f: &Feature) -> Option<f64> {
        match self {
            Self::Length(i) => f.entities.get(i).map(|e| V::from(e.p0).distance(e.p1.into())),
            Self::Radius(i) => f.entities.get(i).map(|e| e.radius),
            Self::Diameter(i) => f.entities.get(i).map(|e| 2. * e.radius),
        }
    }
}

/// The field over the canvas.
pub(super) struct Entry {
    pub target: Target,
    pub text: String,
    pub focus: bool,
}
pub(super) enum Target {
    Quote(Quote),
    /// The value of a constraint that asks for one.
    Constraint(Vec<Relation>),
    /// The number of the armed tool.
    Op,
    /// The copies of an array.
    Count,
}

#[derive(Default)]
pub(super) struct Session {
    pub mode: Mode,
    pub points: Vec<[f64; 2]>,
    /// The planes are up and one is to be clicked.
    pub choosing: bool,
    pub construction: bool,
    /// What the card calls the face that the sketch is on.
    pub face: Option<String>,
    pub op: op::Op,
    /// The handle of the armed tool is held.
    pub pulling: bool,
    /// The feature that is edited, and not a new one.
    pub index: Option<usize>,
    pub quotes: Vec<Quote>,
    pub entry: Option<Entry>,
    /// The quotes that still want their value.
    queue: Vec<Quote>,
    /// The entities of each shape that was drawn as one, like a rectangle.
    shapes: Vec<Range<usize>>,
    /// What the steps back have replaced, and how many entities and constraints each of them left.
    redo: Vec<(Feature, Vec<Range<usize>>, [usize; 2])>,
    /// The endpoint under the drag: entity and role.
    pub grabbed: Option<(usize, Role)>,
}

fn line(p0: V, p1: V) -> SketchEntity {
    SketchEntity { p0: p0.to_array(), p1: p1.to_array(), ..Default::default() }
}
fn relation(kind: Constraint, ea: usize, ra: Role, eb: usize, rb: Role) -> Relation {
    Relation { kind, ea: ea as i32, ra, eb: eb as i32, rb, ..Default::default() }
}

fn arc(center: V, radius: f64, from: f64, sweep: f64) -> SketchEntity {
    let at = |t: f64| (center + radius * V::from_angle(t)).to_array();
    SketchEntity {
        kind: EntityType::Arc,
        center: center.to_array(),
        radius,
        start_angle: from,
        end_angle: from + sweep,
        p0: at(from),
        p1: at(from + sweep),
        ..Default::default()
    }
}

/// The arc from `a` to `b` through `c`.
fn arc_through(a: V, b: V, c: V) -> Option<SketchEntity> {
    let (u, v) = (b - a, c - a);
    let d = 2. * u.perp_dot(v);
    if d.abs() < 1e-9 {
        return None;
    }
    let off = V::new(
        v.y * u.length_squared() - u.y * v.length_squared(),
        u.x * v.length_squared() - v.x * u.length_squared(),
    ) / d;
    let center = a + off;
    let angle = |p: V| (p - center).to_angle();
    let turn = |to: f64| (to - angle(a)).rem_euclid(TAU);
    let sweep = if turn(angle(c)) < turn(angle(b)) { turn(angle(b)) } else { turn(angle(b)) - TAU };
    Some(arc(center, off.length(), angle(a), sweep))
}

fn closed(corners: &[V], out: &mut Vec<SketchEntity>, relations: &mut Vec<Relation>, base: usize) {
    let n = corners.len();
    // The joint that closes the shape comes first, as the original lists it.
    relations.push(relation(Constraint::Coincident, base, Role::P0, base + n - 1, Role::P1));
    for (i, &a) in corners.iter().enumerate() {
        out.push(line(a, corners[(i + 1) % n]));
        if i + 1 < n {
            relations.push(relation(Constraint::Coincident, base + i, Role::P1, base + i + 1, Role::P0));
        }
    }
}

/// What a shape takes besides its points.
#[derive(Default)]
pub(super) struct With<'a> {
    /// Sides of a polygon, 0 for the hexagon; measured to its flats when `around`.
    pub sides: u32,
    pub around: bool,
    /// The entity a tangent arc leaves.
    pub last: Option<&'a SketchEntity>,
}

/// The arc about `center` from `a` to `b` the way that passes `via`.
fn arc_via(center: V, radius: f64, a: V, b: V, via: V) -> SketchEntity {
    let angle = |p: V| (p - center).to_angle();
    let turn = |to: V| (angle(to) - angle(a)).rem_euclid(TAU);
    let sweep = if turn(via) < turn(b) { turn(b) } else { turn(b) - TAU };
    arc(center, radius, angle(a), sweep)
}

fn open_arc(center: V, start: V, toward: V) -> Option<SketchEntity> {
    let radius = center.distance(start);
    let sweep = ((toward - center).to_angle() - (start - center).to_angle()).rem_euclid(TAU);
    (radius > 1e-9).then(|| arc(center, radius, (start - center).to_angle(), sweep))
}

/// The geometry of one finished shape, with the constraints that hold it together.
/// `base` is the number of the entities that are there already.
pub(super) fn shape(
    mode: Mode,
    points: &[[f64; 2]],
    base: usize,
    with: &With,
) -> Option<(Vec<SketchEntity>, Vec<Relation>)> {
    let p: Vec<V> = points.iter().copied().map(V::from).collect();
    let (mut out, mut relations) = (vec![], vec![]);
    let apart = |a: V, b: V| (a.distance(b) > 1e-9).then_some(());
    match (mode, p.as_slice()) {
        (Mode::Point, &[a]) => {
            out.push(SketchEntity { kind: EntityType::Point, p0: a.to_array(), ..Default::default() })
        }
        (Mode::Line | Mode::Polyline, &[a, b]) => {
            apart(a, b)?;
            out.push(line(a, b));
        }
        (Mode::Rect | Mode::CenterRect, &[a, b]) => {
            let a = if mode == Mode::CenterRect { 2. * a - b } else { a };
            if (a.x - b.x).abs() < 1e-9 || (a.y - b.y).abs() < 1e-9 {
                return None;
            }
            closed(&[a, V::new(b.x, a.y), b, V::new(a.x, b.y)], &mut out, &mut relations, base);
            for i in 0..4 {
                let kind = if i % 2 == 0 { Constraint::Horizontal } else { Constraint::Vertical };
                relations.push(relation(kind, base + i, Role::P0, base + i, Role::P1));
            }
        }
        (Mode::Circle, &[c, at]) => {
            apart(c, at)?;
            out.push(SketchEntity {
                kind: EntityType::Circle,
                center: c.to_array(),
                radius: c.distance(at),
                ..Default::default()
            });
        }
        (Mode::Arc, &[a, b, c]) => out.push(arc_through(a, b, c)?),
        (Mode::Slot, &[a, b, at]) => {
            apart(a, b)?;
            let side = (b - a).normalize().perp();
            let radius = (at - a).dot(side).abs();
            apart(a, a + side * radius)?;
            let up = side.to_angle();
            out.push(line(a + side * radius, b + side * radius));
            out.push(arc(b, radius, up, -PI));
            out.push(line(b - side * radius, a - side * radius));
            out.push(arc(a, radius, up + PI, -PI));
        }
        (Mode::Polygon, &[c, at]) => {
            apart(c, at)?;
            let sides = if with.sides < 3 { 6 } else { with.sides };
            let half = PI / f64::from(sides);
            // Measured to its flats, the click is the middle of an edge.
            let (radius, first) = if with.around {
                (c.distance(at) / half.cos(), (at - c).to_angle() - half)
            } else {
                (c.distance(at), (at - c).to_angle())
            };
            let corners: Vec<V> =
                (0..sides).map(|i| c + radius * V::from_angle(first + f64::from(i) * 2. * half)).collect();
            closed(&corners, &mut out, &mut relations, base);
        }
        (Mode::ObliqueRect, &[a, b, at]) => {
            apart(a, b)?;
            let side = (b - a).normalize().perp();
            let width = side.dot(at - a);
            apart(a, a + side * width)?;
            closed(&[a, b, b + side * width, a + side * width], &mut out, &mut relations, base);
        }
        (Mode::RoundedRect, &[a, b, at]) => {
            let (low, high) = (a.min(b), a.max(b));
            let size = high - low;
            if size.min_element() < 1e-6 {
                return None;
            }
            let corners = [low, V::new(high.x, low.y), high, V::new(low.x, high.y)];
            let nearest = corners.iter().map(|c| at.distance(*c)).fold(f64::MAX, f64::min);
            let r = nearest.min(size.min_element() / 2.);
            if r < 1e-6 {
                closed(&corners, &mut out, &mut relations, base);
            } else {
                for (i, &corner) in corners.iter().enumerate() {
                    let ahead = (corners[(i + 1) % 4] - corner).normalize();
                    let next = (corners[(i + 2) % 4] - corners[(i + 1) % 4]).normalize();
                    let end = corners[(i + 1) % 4];
                    out.push(line(corner + ahead * r, end - ahead * r));
                    let center = end - ahead * r + next * r;
                    out.push(arc(center, r, (-next).to_angle(), PI / 2.));
                }
            }
        }
        (Mode::TwoPointCircle, &[a, b]) => {
            apart(a, b)?;
            return shape(Mode::Circle, &[((a + b) / 2.).to_array(), points[1]], base, with);
        }
        (Mode::ThreePointCircle, &[a, b, c]) => {
            let round = arc_through(a, b, c)?;
            out.push(SketchEntity {
                kind: EntityType::Circle,
                center: round.center,
                radius: round.radius,
                ..Default::default()
            });
        }
        (Mode::TangentArc, &[a, b]) => {
            apart(a, b)?;
            let tangent = with.last.and_then(|e| match e.kind {
                EntityType::Line => (V::from(e.p1) - V::from(e.p0)).try_normalize(),
                EntityType::Arc => {
                    let out = (V::from(e.p1) - V::from(e.center)).try_normalize()?;
                    Some(if e.end_angle >= e.start_angle { out.perp() } else { -out.perp() })
                }
                _ => None,
            });
            // With nothing to leave from, or straight ahead, it is a line.
            match tangent.map(|t| (t.perp(), 2. * t.perp().dot(b - a))) {
                Some((normal, under)) if under.abs() > 1e-9 => {
                    let radius = (b - a).length_squared() / under;
                    let center = a + normal * radius;
                    let via = center + ((a + b) / 2. - center).normalize_or(normal) * radius.abs();
                    out.push(arc_via(center, radius.abs(), a, b, via));
                }
                _ => out.push(line(a, b)),
            }
        }
        (Mode::CenterArc, &[c, start, toward]) => out.push(open_arc(c, start, toward)?),
        (Mode::ArcSlot, &[c, start, toward, at]) => {
            let radius = c.distance(start);
            let width = (at.distance(c) - radius).abs();
            if radius < 1e-6 || width < 1e-6 || width >= radius {
                return None;
            }
            let (from, to) = ((start - c).normalize(), (toward - c).try_normalize()?);
            let sweep = (to.to_angle() - from.to_angle()).rem_euclid(TAU);
            out.push(arc(c, radius + width, from.to_angle(), sweep));
            out.push(arc(c + radius * to, width, to.to_angle(), PI));
            out.push(arc(c, radius - width, from.to_angle() + sweep, -sweep));
            out.push(arc(c + radius * from, width, from.to_angle() + PI, PI));
        }
        (Mode::EllipseArc, &[c, major, minor, start, end]) => {
            let (ellipse, _) = shape(Mode::Ellipse, &[c.to_array(), major.to_array(), minor.to_array()], base, with)?;
            let mut e = ellipse.into_iter().next()?;
            let turn = V::from_angle(-e.rotation);
            let param = |q: V| {
                let d = turn.rotate(q - c);
                (d.y / e.rminor).atan2(d.x / e.radius)
            };
            let from = param(start);
            let mut to = param(end);
            while to <= from {
                to += TAU;
            }
            let point = |t: f64| {
                (c + V::from_angle(e.rotation).rotate(V::new(e.radius * t.cos(), e.rminor * t.sin()))).to_array()
            };
            (e.kind, e.start_angle, e.end_angle) = (EntityType::EllipseArc, from, to);
            (e.p0, e.p1) = (point(from), point(to));
            out.push(e);
        }
        (Mode::Ellipse, &[c, major, minor]) => {
            apart(c, major)?;
            let along = major - c;
            let across = (minor - c).dot(along.normalize().perp()).abs();
            apart(c, c + V::X * across)?;
            out.push(SketchEntity {
                kind: EntityType::Ellipse,
                center: c.to_array(),
                radius: along.length(),
                rminor: across,
                rotation: along.to_angle(),
                ..Default::default()
            });
        }
        (Mode::Spline, [a, .., b]) => out.push(SketchEntity {
            kind: EntityType::BSpline,
            p0: a.to_array(),
            p1: b.to_array(),
            ctrl: points.to_vec(),
            ..Default::default()
        }),
        _ => return None,
    }
    Some((out, relations))
}

#[cfg(test)]
pub(super) fn fixture(mode: Mode, a: [f64; 2], b: [f64; 2]) -> Option<Feature> {
    let mut f = Feature { name: "Sketch".into(), ..Default::default() };
    if mode == Mode::Rect {
        if a[0] == b[0] || a[1] == b[1] {
            return None;
        }
        f.profile.closed = true;
        f.profile.points = vec![a, [b[0], a[1]], b, [a[0], b[1]]];
        return Some(f);
    }
    if mode == Mode::Circle {
        f.shape = SketchShape::Circle;
        f.radius = V::from(a).distance(b.into());
    }
    let through = [b[0], a[1] - (b[1] - a[1])];
    let points = match mode {
        Mode::Slot => vec![[a[0], a[1]], [b[0], a[1]], b],
        Mode::Arc | Mode::Ellipse => vec![a, b, through],
        _ => vec![a, b],
    };
    f.entities = shape(mode, &points, 0, &With::default())?.0;
    Some(f)
}

/// Takes the picked entities out, with the constraints that name them.
pub(super) fn remove(f: &mut Feature, picked: &[usize]) {
    let mut place = 0;
    let moved: Vec<Option<i32>> = (0..f.entities.len())
        .map(|i| {
            (!picked.contains(&i)).then(|| {
                place += 1;
                place - 1
            })
        })
        .collect();
    let at = |i: i32| if i < 0 { Some(i) } else { moved.get(i as usize).copied().flatten() };
    f.entity_constraints.retain_mut(|c| {
        let (Some(a), Some(b), Some(third)) = (at(c.ea), at(c.eb), at(c.ec)) else { return false };
        (c.ea, c.eb, c.ec) = (a, b, third);
        true
    });
    let mut i = 0;
    f.entities.retain(|_| {
        i += 1;
        !picked.contains(&(i - 1))
    });
}

fn reject(reason: Reject, kind: Constraint) -> &'static str {
    match reason {
        Reject::OneEntity => "Pick an entity first",
        Reject::TwoEntities => "Pick two entities first",
        Reject::ALine => "Horizontal and Vertical apply to a line",
        Reject::TwoLines if kind == Constraint::Angle => "Angle applies between two lines",
        Reject::TwoLines if kind == Constraint::Collinear => "Collinear needs two lines",
        Reject::TwoLines => "Parallel, perpendicular and equal length apply to two lines",
        Reject::TwoRounds if kind == Constraint::EqualRadius => "Equal radius needs two circles or arcs",
        Reject::TwoRounds => "Concentric needs two circles or arcs",
        Reject::TangentPair => "Tangent needs a line and a circle/arc, or two circles/arcs",
        Reject::JoinablePoints => "This constraint needs two entities with a point to join",
        Reject::MeasurablePoints => "This dimension needs two entities with a point to measure between",
        Reject::PointAndLine => "Midpoint needs a point and a line",
        Reject::TwoPointsOrLines if kind == Constraint::Symmetric => {
            "Symmetric needs two points or two lines + an axis"
        }
        Reject::TwoPointsOrLines => "Symmetric needs two points or two lines",
        Reject::AxisLine => "Symmetric: pick two entities, then an axis line",
        Reject::Round => "Radius/Diameter needs a circle or arc",
        Reject::Unsupported => "Unsupported constraint",
    }
}

const REJECTED: &str = "Constraint rejected (over-constrained)";

/// Adds constraints and solves; the sketch stays as it was when they can not hold.
fn constrain(f: &mut Feature, defs: Vec<Relation>) -> Result<(), &'static str> {
    let before = f.clone();
    f.entity_constraints.extend(defs);
    if f.solve_sketch().is_err() {
        *f = before;
        return Err(REJECTED);
    }
    Ok(())
}

/// `DesignSketchTool::rebuild_features_from_entities`: the slots, rectangles and polygons of a sketch opened again.
fn shapes(entities: &[SketchEntity]) -> Vec<Range<usize>> {
    use EntityType::{Arc, Line};
    let start = |i: usize| V::from(entities[i].p0);
    let end = |i: usize| V::from(if matches!(entities[i].kind, Line | Arc) { entities[i].p1 } else { entities[i].p0 });
    let near = |a: V, b: V| a.distance(b) <= 0.05 + 1e-3 * a.length().max(b.length());
    let (mut found, mut i) = (vec![], 0);
    while i < entities.len() {
        let mut j = i;
        let mut closed = false;
        while !closed && j + 1 < entities.len() && near(end(j), start(j + 1)) {
            j += 1;
            closed = j - i >= 2 && near(end(j), start(i));
        }
        if !closed {
            i += 1;
            continue;
        }
        let e = &entities[i..=j];
        let like = |a: usize, b: usize| (e[a].radius - e[b].radius).abs() <= 0.02 * e[a].radius.max(1e-6);
        let whole = match e.iter().map(|e| e.kind).collect::<Vec<_>>()[..] {
            [Line, Arc, Line, Arc] => true,
            [Arc, Arc, Arc, Arc] => {
                near(e[0].center.into(), e[2].center.into()) && like(1, 3) && e[0].radius > e[2].radius
            }
            [Line, Arc, Line, Arc, Line, Arc, Line, Arc] => {
                e[1].radius > 1e-6 && [3, 5, 7].into_iter().all(|k| like(1, k))
            }
            _ if e.iter().all(|e| e.kind == Line) => {
                let sides: Vec<V> = e.iter().map(|e| V::from(e.p1) - V::from(e.p0)).collect();
                let short = sides.iter().map(|s| s.length()).fold(f64::INFINITY, f64::min);
                let long = sides.iter().map(|s| s.length()).fold(0., f64::max);
                let right = (0..sides.len()).all(|k| {
                    let (u, v) = (sides[k], sides[(k + 1) % sides.len()]);
                    u.length() >= 1e-9 && v.length() >= 1e-9 && u.normalize().dot(v.normalize()).abs() <= 0.06
                });
                (sides.len() == 4 && right) || (short > 1e-6 && (long - short) / long < 0.02)
            }
            _ => false,
        };
        if whole {
            found.push(i..j + 1);
        }
        i = j + 1;
    }
    found
}

impl Design {
    pub(super) fn open_sketch(&mut self, f: Feature, index: Option<usize>) {
        let shapes = shapes(&f.entities);
        self.draft = Some(f);
        self.selection.clear();
        self.tools.selection.clear();
        self.session = Session { index, shapes, construction: self.session.construction, ..Default::default() };
    }

    pub(super) fn close_sketch(&mut self) -> Option<(Feature, Option<usize>)> {
        let index = self.session.index;
        let f = self.draft.take();
        self.selection.clear();
        self.session = Session { construction: self.session.construction, ..Default::default() };
        f.map(|f| (f, index))
    }

    /// A click on the plane, at a point that has snapped already.
    pub(super) fn place(&mut self, at: [f64; 2], tolerance: f64) {
        let mode = self.session.mode;
        // A chain ends when its start is clicked again.
        self.session.points.push(at);
        if self.session.points.len() < mode.needs() {
            return;
        }
        let points = std::mem::take(&mut self.session.points);
        let Some(f) = &self.draft else { return };
        let base = f.entities.len();
        let (sides, around) = self.polygon;
        let with = With { sides, around, last: f.entities.last() };
        let Some((mut entities, mut relations)) = shape(mode, &points, base, &with) else { return };
        let Some(f) = &mut self.draft else { return };
        for e in &mut entities {
            e.construction = self.session.construction;
        }
        let count = entities.len();
        f.entities.append(&mut entities);
        // Curves and slots are held where their ends meet.
        if matches!(
            mode,
            Mode::Arc | Mode::TangentArc | Mode::CenterArc | Mode::Slot | Mode::ArcSlot | Mode::RoundedRect
        ) {
            relations.extend(inference::relations(&f.entities, base, tolerance.max(1e-7)));
        }
        if matches!(mode, Mode::Line | Mode::Polyline) {
            let axis = inference::axis(points[0], points[1]);
            relations.extend(inference::relations(&f.entities, base, tolerance.max(1e-7)));
            if let Some(kind) = axis
                && !relations.iter().any(|r| r.kind == kind && r.ea == base as i32)
            {
                relations.push(relation(kind, base, Role::P0, base, Role::P1));
            }
        }
        let before = f.clone();
        f.entity_constraints.append(&mut relations);
        if f.solve_sketch().is_err() {
            *f = before;
        }
        self.selection = (base..base + count).collect();
        // `DesignSketchTool::begin_feature`
        if count > 1 {
            self.session.shapes.push(base..base + count);
        }
        let quotes = match mode {
            Mode::Rect | Mode::CenterRect => vec![Quote::Length(base), Quote::Length(base + 1)],
            Mode::Line => vec![Quote::Length(base)],
            Mode::Circle | Mode::TwoPointCircle | Mode::ThreePointCircle => vec![Quote::Diameter(base)],
            Mode::Arc => vec![Quote::Radius(base)],
            _ => vec![],
        };
        self.session.quotes.extend(&quotes);
        self.session.queue = quotes;
        self.next_entry();
        if mode == Mode::Polyline && points[0] != points[1] {
            self.session.points = vec![points[1]];
        }
    }

    /// Enter, a double click or the right button end a chain of points.
    pub(super) fn finish_chain(&mut self) -> bool {
        if self.session.mode == Mode::Spline && self.session.points.len() >= 2 {
            let points = std::mem::take(&mut self.session.points);
            if let Some((mut entities, _)) = shape(Mode::Spline, &points, 0, &With::default())
                && let Some(f) = &mut self.draft
            {
                entities[0].construction = self.session.construction;
                f.entities.append(&mut entities);
            }
            true
        } else if self.session.mode == Mode::Polyline && !self.session.points.is_empty() {
            self.session.points.clear();
            true
        } else {
            false
        }
    }

    fn next_entry(&mut self) {
        self.session.entry = (!self.session.queue.is_empty()).then(|| self.session.queue.remove(0)).and_then(|q| {
            let value = q.value(self.draft.as_ref()?)?;
            Some(Entry { target: Target::Quote(q), text: number(value), focus: true })
        });
    }

    pub(super) fn edit_quote(&mut self, q: Quote) {
        self.session.queue = vec![q];
        self.next_entry();
    }

    /// Takes the typed value. An unchanged one adds no constraint.
    pub(super) fn accept_entry(&mut self) -> Result<(), &'static str> {
        let Some(entry) = self.session.entry.take() else { return Ok(()) };
        if let Target::Op | Target::Count = entry.target {
            // An offset, a move and a turn take a sign.
            return tools::parse(&entry.text)
                .map_or(Ok(()), |v| self.accept_op(matches!(entry.target, Target::Count), v));
        }
        let value = tools::parse(&entry.text).filter(|v| *v > 0.);
        let result = match (value, entry.target) {
            (None, _) | (_, Target::Op | Target::Count) => Ok(()),
            (Some(v), Target::Quote(q)) => {
                // The answered value becomes a driving dimension, changed or not.
                self.draft.as_mut().map_or(Ok(()), |f| drive(f, q, v))
            }
            (Some(v), Target::Constraint(mut defs)) => {
                for d in &mut defs {
                    d.value = if d.kind == Constraint::Angle { v.to_radians() } else { v };
                }
                self.draft.as_mut().map_or(Ok(()), |f| constrain(f, defs))
            }
        };
        self.next_entry();
        result
    }

    pub(super) fn cancel_entry(&mut self) {
        self.session.queue.clear();
        self.session.entry = None;
    }

    /// A button of the CONSTRAIN group on the picked entities.
    pub(super) fn apply_constraint(&mut self, kind: Constraint) -> Result<bool, &'static str> {
        let Some(f) = &self.draft else { return Ok(false) };
        let plan = plan_constraint(&f.entities, &self.selection, kind).map_err(|r| reject(r, kind))?;
        if let Some(value) = plan.ask {
            self.session.entry =
                Some(Entry { target: Target::Constraint(plan.defs), text: number(value), focus: true });
            return Ok(false);
        }
        self.draft.as_mut().map_or(Ok(()), |f| constrain(f, plan.defs))?;
        Ok(true)
    }

    /// Lets go of what the armed tool holds: its numbers name entities that may be gone.
    pub(super) fn drop_op(&mut self) {
        if self.session.mode.edits() {
            self.selection.clear();
        }
        self.session.op = Default::default();
        self.session.pulling = false;
    }

    pub(super) fn delete_picked(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        if let Some(f) = &mut self.draft {
            remove(f, &self.selection);
        }
        // A shape that has lost a part is one no longer.
        let gone = &self.selection;
        self.session.shapes.retain_mut(|s| {
            let before = gone.iter().filter(|&&i| i < s.start).count();
            let whole = !gone.iter().any(|i| s.contains(i));
            *s = s.start - before..s.end - before;
            whole
        });
        self.drop_op();
        self.selection.clear();
        self.session.quotes.clear();
        self.cancel_entry();
    }

    pub(super) fn delete_constraint(&mut self, i: usize) {
        if let Some(f) = &mut self.draft {
            self.tools.selection.remove(f, i);
        }
    }

    /// The Construction box: it turns the picked geometry when the Select tool is on, and else sets the mode.
    pub(super) fn toggle_construction(&mut self) -> usize {
        if self.session.mode == Mode::Select && !self.selection.is_empty() {
            if let Some(f) = &mut self.draft {
                for &i in &self.selection {
                    if let Some(e) = f.entities.get_mut(i) {
                        e.construction = !e.construction;
                    }
                }
            }
            return self.selection.len();
        }
        self.session.construction = !self.session.construction;
        0
    }

    pub(super) fn can_step_sketch(&self, redo: bool) -> bool {
        self.draft.as_ref().is_some_and(|f| {
            // The sketch moved on since the last step back: there is nothing to do again.
            let size = [f.entities.len(), f.entity_constraints.len()];
            if redo { self.session.redo.last().is_some_and(|(.., left)| *left == size) } else { size[0] > 0 }
        })
    }
    /// `DesignSketchTool::undo_last_entity`: the shape drawn last goes away, and comes back.
    pub(super) fn step_sketch(&mut self, redo: bool) -> bool {
        if !self.can_step_sketch(true) {
            self.session.redo.clear();
        }
        if !self.can_step_sketch(redo) {
            return false;
        }
        if redo {
            if let Some((f, shapes, _)) = self.session.redo.pop() {
                self.draft = Some(f);
                self.session.shapes = shapes;
            }
            self.drop_op();
            self.selection.clear();
            self.session.quotes.clear();
        } else if let Some(before) = self.draft.clone() {
            let count = before.entities.len();
            let shapes = self.session.shapes.clone();
            let first = shapes.iter().filter(|s| s.end == count).map(|s| s.start).min();
            self.selection = (first.unwrap_or(count - 1)..count).collect();
            self.delete_picked();
            let left = self.draft.as_ref().map_or([0; 2], |f| [f.entities.len(), f.entity_constraints.len()]);
            self.session.redo.push((before, shapes, left));
        }
        self.tools.selection.clear();
        self.session.points.clear();
        self.cancel_entry();
        true
    }

    pub(super) fn grab(&mut self, at: [f64; 2], tolerance: f64) {
        let Some(f) = &self.draft else { return };
        let hit = inference::snap(&f.entities, at, tolerance, false)
            .filter(|s| matches!(s.kind, inference::Kind::Endpoint | inference::Kind::Center));
        self.session.grabbed = hit.and_then(|s| Some((s.entity?, s.role)));
        if self.session.grabbed.is_some() {}
    }

    /// Drags the grabbed point; the solver pulls the rest along.
    pub(super) fn pull(&mut self, to: [f64; 2]) {
        let (Some((i, role)), Some(f)) = (self.session.grabbed, &mut self.draft) else { return };
        let before = f.clone();
        let Some(e) = f.entities.get(i) else { return };
        let old = V::from(match role {
            Role::P0 => e.p0,
            Role::P1 => e.p1,
            Role::Center => e.center,
        });
        let shift = V::from(to) - old;
        // Everything that lies on the point goes with it, so that joints stay joined.
        let same = |p: [f64; 2]| V::from(p).distance(old) < 1e-7;
        for e in &mut f.entities {
            if matches!(e.kind, EntityType::Circle | EntityType::Ellipse) {
                if same(e.center) {
                    e.center = to;
                }
            } else if role == Role::Center && same(e.center) {
                for p in [&mut e.center, &mut e.p0, &mut e.p1] {
                    *p = (V::from(*p) + shift).to_array();
                }
            } else {
                for p in [&mut e.p0, &mut e.p1] {
                    if same(*p) {
                        *p = to;
                    }
                }
            }
        }
        // The solver holds the dragged point where the pointer is, and moves the others.
        let mut hold = relation(Constraint::Fix, i, role, i, role);
        hold.eb = -1;
        f.entity_constraints.push(hold);
        let solved = f.solve_sketch();
        f.entity_constraints.pop();
        if solved.is_err() {
            *f = before;
        }
    }
}

/// Holds a quote at a value with a constraint of its own, in place of the one it had.
fn drive(f: &mut Feature, q: Quote, value: f64) -> Result<(), &'static str> {
    let (kind, i) = match q {
        Quote::Length(i) => (Constraint::Distance, i),
        Quote::Radius(i) => (Constraint::Radius, i),
        Quote::Diameter(i) => (Constraint::Diameter, i),
    };
    let before = f.clone();
    f.entity_constraints.retain(|c| !(c.kind == kind && c.ea == i as i32));
    let mut def = relation(kind, i, Role::Center, i, Role::P0);
    if kind == Constraint::Distance {
        (def.ra, def.rb) = (Role::P0, Role::P1);
    } else {
        def.eb = -1;
        // The solver has no place for a circle that only its constraint moves.
        if let Some(e) = f.entities.get_mut(i) {
            e.radius = value;
        }
    }
    def.value = value;
    constrain(f, vec![def]).inspect_err(|_| *f = before)
}

/// `en_format`: a length in the sketch, with no zeros at its end.
pub(super) fn number(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(mode: Mode, points: &[[f64; 2]]) -> Design {
        let mut d = Design::default();
        d.open_sketch(Feature::default(), None);
        d.session.mode = mode;
        for &p in points {
            d.place(p, 0.1);
        }
        d
    }

    #[test]
    fn a_rectangle_is_four_held_lines_and_asks_for_its_sides() {
        let mut d = drawn(Mode::Rect, &[[0., 0.], [30., 20.]]);
        let f = d.draft.as_ref().unwrap();
        let kinds: Vec<_> = f.entity_constraints.iter().map(|c| c.kind).collect();
        use Constraint::{Coincident as C, Horizontal as H, Vertical as V};
        assert_eq!(kinds, [C, C, C, C, H, V, H, V]);
        // Every answered value becomes a dimension, as in the original.
        d.accept_entry().unwrap();
        d.session.entry.as_mut().unwrap().text = "12".into();
        d.accept_entry().unwrap();
        assert!(d.session.entry.is_none());
        let f = d.draft.as_ref().unwrap();
        assert_eq!(f.entity_constraints.len(), 10);
        assert!((Quote::Length(1).value(f).unwrap() - 12.).abs() < 1e-6);
        // Undo takes the whole shape with its answers, and redo brings it back, as seen in the original.
        for (redo, size) in [(false, [0, 0]), (true, [4, 10])] {
            assert!(d.step_sketch(redo));
            let f = d.draft.as_ref().unwrap();
            assert_eq!([f.entities.len(), f.entity_constraints.len()], size);
        }
    }

    #[test]
    fn undo_takes_the_newest_shape_whatever_was_deleted() {
        let mut d = drawn(Mode::Rect, &[[0., 0.], [30., 20.]]);
        d.cancel_entry();
        d.session.mode = Mode::Circle;
        d.place([60., 0.], 0.1);
        d.place([65., 0.], 0.1);
        d.selection = vec![1];
        d.delete_picked();
        // The circle, and then one by one the sides of what is a rectangle no longer.
        for left in [3, 2, 1, 0] {
            assert!(d.step_sketch(false));
            assert_eq!(d.draft.as_ref().unwrap().entities.len(), left);
        }
        for left in [1, 2, 3, 4] {
            assert!(d.step_sketch(true));
            assert_eq!(d.draft.as_ref().unwrap().entities.len(), left);
        }
    }

    #[test]
    fn a_sketch_opened_again_knows_its_shapes() {
        for (mode, points) in [
            (Mode::Rect, &[[0., 0.], [30., 20.]][..]),
            (Mode::ObliqueRect, &[[0., 0.], [10., 10.], [0., 4.]][..]),
            (Mode::RoundedRect, &[[0., 0.], [20., 10.], [2., 0.]][..]),
            (Mode::Slot, &[[0., 0.], [10., 10.], [0., 3.]][..]),
            (Mode::ArcSlot, &[[0., 0.], [10., 0.], [0., 10.], [12., 0.]][..]),
            (Mode::Polygon, &[[0., 0.], [8., 0.]][..]),
        ] {
            let e = drawn(mode, points).draft.unwrap().entities;
            let found = shapes(&e);
            assert_eq!((found.len(), &found[0]), (1, &(0..e.len())), "{mode:?}");
            assert!(shapes(&e[1..]).is_empty(), "{mode:?}");
        }
    }

    #[test]
    fn each_tool_takes_its_clicks() {
        for (mode, points, count) in [
            (Mode::Line, &[[0., 0.], [10., 0.]][..], 1),
            (Mode::Circle, &[[0., 0.], [5., 0.]][..], 1),
            (Mode::Arc, &[[5., 0.], [-5., 0.], [0., 5.]][..], 1),
            (Mode::Slot, &[[0., 0.], [10., 10.], [0., 3.]][..], 4),
            (Mode::Polygon, &[[0., 0.], [8., 0.]][..], 6),
            (Mode::Ellipse, &[[0., 0.], [9., 0.], [0., 4.]][..], 1),
            (Mode::Point, &[[1., 2.]][..], 1),
        ] {
            let d = drawn(mode, points);
            assert_eq!(d.draft.unwrap().entities.len(), count, "{mode:?}");
            assert!(d.session.points.is_empty(), "{mode:?}");
        }
        let arc = drawn(Mode::Arc, &[[5., 0.], [-5., 0.], [0., 5.]]).draft.unwrap().entities[0].clone();
        assert!((arc.radius - 5.).abs() < 1e-9 && (arc.end_angle - arc.start_angle - PI).abs() < 1e-9);
    }

    #[test]
    fn every_variant_draws_its_shape() {
        use EntityType::{Arc, Circle, EllipseArc, Line};
        for (mode, points, kinds) in [
            (Mode::ObliqueRect, &[[0., 0.], [10., 10.], [0., 4.]][..], vec![Line; 4]),
            (Mode::RoundedRect, &[[0., 0.], [20., 10.], [2., 0.]][..], [Line, Arc].repeat(4)),
            (Mode::TwoPointCircle, &[[0., 0.], [10., 0.]][..], vec![Circle]),
            (Mode::ThreePointCircle, &[[5., 0.], [-5., 0.], [0., 5.]][..], vec![Circle]),
            (Mode::CenterArc, &[[0., 0.], [5., 0.], [0., 9.]][..], vec![Arc]),
            (Mode::ArcSlot, &[[0., 0.], [10., 0.], [0., 10.], [12., 0.]][..], vec![Arc; 4]),
            (Mode::EllipseArc, &[[0., 0.], [9., 0.], [0., 4.], [9., 0.], [0., 4.]][..], vec![EllipseArc]),
        ] {
            let e = drawn(mode, points).draft.unwrap().entities;
            assert_eq!(e.iter().map(|e| e.kind).collect::<Vec<_>>(), kinds, "{mode:?}");
            // A closed outline meets itself end to end.
            if e.len() > 1 {
                for (i, a) in e.iter().enumerate() {
                    let b = &e[(i + 1) % e.len()];
                    assert!(V::from(a.p1).distance(b.p0.into()) < 1e-6, "{mode:?} {i}");
                }
            }
        }
        let round = drawn(Mode::TwoPointCircle, &[[0., 0.], [10., 0.]]).draft.unwrap().entities[0].clone();
        assert_eq!((round.center, round.radius), ([5., 0.], 5.));
        // A tangent arc leaves along the line before it.
        let mut d = drawn(Mode::Line, &[[0., 0.], [10., 0.]]);
        d.session.mode = Mode::TangentArc;
        d.place([10., 0.], 0.1);
        d.place([15., 5.], 0.1);
        let arc = d.draft.unwrap().entities[1].clone();
        assert!(V::from(arc.center).distance(V::new(10., 5.)) < 1e-6 && (arc.radius - 5.).abs() < 1e-6);
        for (sides, around, reach) in [(3, false, 8.), (8, true, 8. / (PI / 8.).cos())] {
            let mut d = Design { polygon: (sides, around), ..Default::default() };
            d.open_sketch(Feature::default(), None);
            d.session.mode = Mode::Polygon;
            d.place([0., 0.], 0.1);
            d.place([8., 0.], 0.1);
            let e = d.draft.unwrap().entities;
            assert_eq!(e.len(), sides as usize);
            assert!((V::from(e[0].p0).length() - reach).abs() < 1e-6, "{sides}");
        }
    }

    #[test]
    fn chains_end_on_demand() {
        let mut d = drawn(Mode::Polyline, &[[0., 0.], [10., 0.], [10., 10.]]);
        assert_eq!(d.draft.as_ref().unwrap().entities.len(), 2);
        assert!(d.finish_chain() && d.session.points.is_empty());
        let mut d = drawn(Mode::Spline, &[[0., 0.], [5., 9.], [10., 0.]]);
        assert!(d.finish_chain());
        assert_eq!(d.draft.unwrap().entities[0].ctrl.len(), 3);
    }

    #[test]
    fn deleting_renumbers_and_constraining_reports() {
        let mut d = drawn(Mode::Rect, &[[0., 0.], [30., 20.]]);
        d.selection = vec![0];
        assert_eq!(d.apply_constraint(Constraint::Parallel), Err("Pick two entities first"));
        d.delete_picked();
        let f = d.draft.unwrap();
        assert_eq!(f.entities.len(), 3);
        assert_eq!(f.entity_constraints.len(), 5);
        assert!(f.entity_constraints.iter().all(|c| c.ea < 3 && c.eb < 3));
    }

    #[test]
    fn a_dragged_corner_keeps_the_rectangle() {
        let mut d = drawn(Mode::Rect, &[[0., 0.], [30., 20.]]);
        d.grab([30., 20.], 1.);
        d.pull([40., 25.]);
        let e = d.draft.unwrap().entities;
        assert!((e[0].p1[0] - 40.).abs() < 1e-6 && (e[2].p0[1] - 25.).abs() < 1e-6, "{e:?}");
        assert!((e[1].p0[0] - e[1].p1[0]).abs() < 1e-6);
    }
}
