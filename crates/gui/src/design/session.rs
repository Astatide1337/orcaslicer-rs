//! The sketch that is open: what each tool makes of its clicks, as DesignSketchTool does.
use super::*;
use glam::DVec2 as V;
use orca_cad::{
    Reject, SketchConstraintType as Constraint, SketchEntityConstraintDef as Relation, SketchPointRole as Role,
    inference, plan_constraint,
};
use std::f64::consts::{PI, TAU};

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
}

impl Mode {
    /// The letters that arm the tools while a sketch is open.
    pub const KEYS: [(Key, Self); 8] = [
        (Key::L, Self::Line),
        (Key::R, Self::Rect),
        (Key::C, Self::Circle),
        (Key::A, Self::Arc),
        (Key::S, Self::Slot),
        (Key::E, Self::Ellipse),
        (Key::B, Self::Spline),
        (Key::P, Self::Point),
    ];
    /// How many clicks make the shape. A spline takes as many as it gets.
    fn needs(self) -> usize {
        match self {
            Self::Select => 0,
            Self::Point => 1,
            Self::Line | Self::Polyline | Self::Rect | Self::CenterRect | Self::Circle | Self::Polygon => 2,
            Self::Arc | Self::Slot | Self::Ellipse => 3,
            Self::Spline => usize::MAX,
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
    /// The feature that is edited, and not a new one.
    pub index: Option<usize>,
    pub quotes: Vec<Quote>,
    pub entry: Option<Entry>,
    /// The quotes that still want their value.
    queue: Vec<Quote>,
    undo: Vec<Feature>,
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

/// The geometry of one finished shape, with the constraints that hold it together.
/// `base` is the number of the entities that are there already.
pub(super) fn shape(mode: Mode, points: &[[f64; 2]], base: usize) -> Option<(Vec<SketchEntity>, Vec<Relation>)> {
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
            let corners: Vec<V> = (0..6).map(|i| c + V::from_angle(f64::from(i) * PI / 3.).rotate(at - c)).collect();
            closed(&corners, &mut out, &mut relations, base);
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
    f.entities = shape(mode, &points, 0)?.0;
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

impl Design {
    pub(super) fn keep(&mut self) {
        if let Some(f) = &self.draft {
            self.session.undo.push(f.clone());
        }
    }

    pub(super) fn open_sketch(&mut self, f: Feature, index: Option<usize>) {
        self.draft = Some(f);
        self.selection.clear();
        self.tools.selection.clear();
        self.session = Session { index, construction: self.session.construction, ..Default::default() };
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
        let Some((mut entities, mut relations)) = shape(mode, &points, base) else { return };
        self.keep();
        let Some(f) = &mut self.draft else { return };
        for e in &mut entities {
            e.construction = self.session.construction;
        }
        let count = entities.len();
        f.entities.append(&mut entities);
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
        let quotes = match mode {
            Mode::Rect | Mode::CenterRect => vec![Quote::Length(base), Quote::Length(base + 1)],
            Mode::Line => vec![Quote::Length(base)],
            Mode::Circle => vec![Quote::Diameter(base)],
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
            if let Some((mut entities, _)) = shape(Mode::Spline, &points, 0) {
                self.keep();
                if let Some(f) = &mut self.draft {
                    entities[0].construction = self.session.construction;
                    f.entities.append(&mut entities);
                }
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
        let value = tools::parse(&entry.text).filter(|v| *v > 0.);
        let result = match (value, entry.target) {
            (None, _) => Ok(()),
            (Some(v), Target::Quote(q)) => {
                // The answered value becomes a driving dimension, changed or not.
                self.keep();
                self.draft.as_mut().map_or(Ok(()), |f| drive(f, q, v))
            }
            (Some(v), Target::Constraint(mut defs)) => {
                for d in &mut defs {
                    d.value = if d.kind == Constraint::Angle { v.to_radians() } else { v };
                }
                self.keep();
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
        self.keep();
        self.draft.as_mut().map_or(Ok(()), |f| constrain(f, plan.defs))?;
        Ok(true)
    }

    pub(super) fn delete_picked(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        self.keep();
        if let Some(f) = &mut self.draft {
            remove(f, &self.selection);
        }
        self.selection.clear();
        self.session.quotes.clear();
        self.cancel_entry();
    }

    pub(super) fn delete_constraint(&mut self, i: usize) {
        self.keep();
        if let Some(f) = &mut self.draft {
            self.tools.selection.remove(f, i);
        }
    }

    /// The Construction box: it turns the picked geometry when the Select tool is on, and else sets the mode.
    pub(super) fn toggle_construction(&mut self) -> usize {
        if self.session.mode == Mode::Select && !self.selection.is_empty() {
            self.keep();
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

    pub(super) fn undo_sketch(&mut self) {
        if let Some(f) = self.session.undo.pop() {
            self.draft = Some(f);
            self.selection.clear();
            self.session.quotes.clear();
            self.session.points.clear();
            self.cancel_entry();
        }
    }

    pub(super) fn grab(&mut self, at: [f64; 2], tolerance: f64) {
        let Some(f) = &self.draft else { return };
        let hit = inference::snap(&f.entities, at, tolerance, false)
            .filter(|s| matches!(s.kind, inference::Kind::Endpoint | inference::Kind::Center));
        self.session.grabbed = hit.and_then(|s| Some((s.entity?, s.role)));
        if self.session.grabbed.is_some() {
            self.keep();
        }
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
        d.undo_sketch();
        // Undo takes back the last answer only.
        assert_eq!(d.draft.unwrap().entity_constraints.len(), 9);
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
