//! The tools that change what is drawn: trim, extend, fillet, chamfer, offset,
//! mirror, move, rotate, scale, the arrays and the dimension.
use super::*;
use glam::DVec2 as V;
use orca_cad::{SketchConstraintType as Constraint, SketchEntityConstraintDef as Relation, SketchPointRole as Role};
use session::{Entry, Mode, Quote, Target, number};
use std::f64::consts::{FRAC_PI_4, TAU};

/// What the armed tool holds: its picks and the number that is being set.
#[derive(Default, Clone)]
pub(super) struct Op {
    /// The first line of a corner, the curve to offset or the axis of a mirror.
    pub a: Option<usize>,
    pub b: Option<usize>,
    /// What is mirrored, moved or repeated.
    pub targets: Vec<usize>,
    /// Radius, set-back, distance, angle in radians or factor.
    pub value: f64,
    /// The way of a move or of the step of an array.
    pub delta: V,
    pub count: u32,
    /// The first of two points of a dimension.
    pub point: Option<(usize, Role)>,
}

impl Mode {
    pub fn transforms(self) -> bool {
        matches!(self, Self::Move | Self::Rotate | Self::Scale | Self::Array | Self::PolarArray)
    }
    /// The tool works on the geometry that is there.
    pub fn edits(self) -> bool {
        self.transforms()
            || matches!(
                self,
                Self::Trim
                    | Self::Extend
                    | Self::Fillet
                    | Self::Chamfer
                    | Self::Offset
                    | Self::Mirror
                    | Self::Dimension
            )
    }
}

fn mid(e: &SketchEntity) -> V {
    match e.kind {
        EntityType::Point => e.p0.into(),
        EntityType::Line => (V::from(e.p0) + V::from(e.p1)) / 2.,
        EntityType::BSpline if !e.ctrl.is_empty() => {
            e.ctrl.iter().map(|&p| V::from(p)).sum::<V>() / e.ctrl.len() as f64
        }
        EntityType::BSpline => (V::from(e.p0) + V::from(e.p1)) / 2.,
        _ => e.center.into(),
    }
}

fn point_of(e: &SketchEntity, role: Role) -> V {
    match role {
        Role::P0 => e.p0.into(),
        Role::P1 => e.p1.into(),
        Role::Center => e.center.into(),
    }
}

/// Points that bound the entity.
fn extent(e: &SketchEntity) -> Vec<V> {
    match e.kind {
        EntityType::Line => vec![e.p0.into(), e.p1.into()],
        EntityType::Point => vec![e.p0.into()],
        EntityType::BSpline => e.ctrl.iter().map(|&p| p.into()).collect(),
        EntityType::Circle => vec![V::from(e.center) - e.radius, V::from(e.center) + e.radius],
        _ => tools::curve(e).into_iter().map(V::from).collect(),
    }
}

/// The entities that are joined to `start` end to end.
fn connected(f: &Feature, start: usize) -> Vec<usize> {
    let ends = |e: &SketchEntity| match e.kind {
        EntityType::Line | EntityType::Arc | EntityType::BSpline => vec![V::from(e.p0), V::from(e.p1)],
        _ => vec![],
    };
    let Some(first) = f.entities.get(start) else { return vec![] };
    let mut chain = vec![start];
    let mut next = 0;
    while let Some(&i) = chain.get(next) {
        next += 1;
        let here = ends(&f.entities[i]);
        for (k, e) in f.entities.iter().enumerate() {
            if !chain.contains(&k)
                && e.construction == first.construction
                && ends(e).iter().any(|p| here.iter().any(|q| p.distance(*q) < 1e-6))
            {
                chain.push(k);
            }
        }
    }
    chain.sort_unstable();
    chain
}

impl Op {
    /// The point that turns, scales and repeats go about, and the size of the picks.
    pub fn pivot(&self, f: &Feature) -> (V, f64) {
        let picked: Vec<&SketchEntity> = self.targets.iter().filter_map(|&i| f.entities.get(i)).collect();
        if picked.is_empty() {
            return (V::ZERO, 1.);
        }
        let center = picked.iter().map(|e| mid(e)).sum::<V>() / picked.len() as f64;
        let reach = picked
            .iter()
            .flat_map(|e| match e.kind {
                EntityType::Circle => vec![V::from(e.center) + V::X * e.radius],
                _ => extent(e),
            })
            .map(|p| p.distance(center))
            .fold(0., f64::max);
        (center, reach.max(1.))
    }

    pub fn ready(&self, mode: Mode) -> bool {
        match mode {
            Mode::Fillet | Mode::Chamfer => self.a.is_some() && self.b.is_some(),
            Mode::Offset => self.a.is_some(),
            Mode::Mirror => self.a.is_some() && !self.targets.is_empty(),
            _ => mode.transforms() && !self.targets.is_empty(),
        }
    }

    /// The step of the prompt.
    pub fn step(&self, mode: Mode) -> usize {
        match mode {
            Mode::Fillet | Mode::Chamfer => usize::from(self.a.is_some()) + usize::from(self.b.is_some()),
            Mode::Offset | Mode::Mirror => usize::from(self.a.is_some()),
            Mode::Dimension => usize::from(self.point.is_some()),
            _ => usize::from(!self.targets.is_empty()),
        }
    }

    fn sources(&self, f: &Feature) -> Vec<SketchEntity> {
        self.targets.iter().filter_map(|&i| f.entities.get(i).cloned()).collect()
    }

    /// What the tool would draw now.
    pub fn ghost(&self, mode: Mode, f: &Feature) -> Vec<SketchEntity> {
        if !self.ready(mode) {
            return vec![];
        }
        let line = |i: Option<usize>| i.and_then(|i| f.entities.get(i));
        match mode {
            Mode::Fillet | Mode::Chamfer => {
                let (Some(a), Some(b)) = (line(self.a), line(self.b)) else { return vec![] };
                let cut = if mode == Mode::Fillet { orca_cad::fillet_lines } else { orca_cad::chamfer_lines };
                cut(a, b, self.value).map_or_else(Vec::new, |v| v.to_vec())
            }
            Mode::Offset => {
                let chain: Vec<_> = self
                    .a
                    .map_or_else(Vec::new, |a| connected(f, a).into_iter().map(|i| f.entities[i].clone()).collect());
                orca_cad::offset_entities(&chain, self.value, true)
            }
            Mode::Mirror => {
                line(self.a).map_or_else(Vec::new, |axis| orca_cad::mirror_entities(self.sources(f), axis.p0, axis.p1))
            }
            _ => {
                let src = self.sources(f);
                let pivot = self.pivot(f).0.to_array();
                let count = self.count.max(2) as usize;
                match mode {
                    Mode::Move => orca_cad::transform_entities(&src, self.delta.to_array(), 0., 1., pivot),
                    Mode::Rotate => orca_cad::transform_entities(&src, [0.; 2], self.value, 1., pivot),
                    Mode::Scale => orca_cad::transform_entities(&src, [0.; 2], 0., self.value, pivot),
                    Mode::Array => orca_cad::array_entities(&src, count, self.delta.to_array(), 0., pivot),
                    _ => orca_cad::array_entities(&src, count, [0.; 2], self.value / count as f64, pivot),
                }
            }
        }
    }

    /// The arrow or handle: from where, and to where.
    pub fn handle(&self, mode: Mode, f: &Feature) -> Option<(V, V)> {
        if !self.ready(mode) || mode == Mode::Mirror {
            return None;
        }
        let at = |i: Option<usize>| i.and_then(|i| f.entities.get(i));
        Some(match mode {
            Mode::Fillet | Mode::Chamfer => {
                let (corner, [ua, ub], _) = orca_cad::corner_of(at(self.a)?, at(self.b)?)?;
                (corner, corner + (ua + ub).try_normalize()? * self.value)
            }
            Mode::Offset => {
                let e = at(self.a)?;
                // A positive distance lies to the left of the way the entity runs.
                let (from, way) = if e.kind == EntityType::Line {
                    (mid(e), (V::from(e.p1) - V::from(e.p0)).try_normalize()?.perp())
                } else {
                    let inward = e.kind == EntityType::Circle || e.end_angle >= e.start_angle;
                    (V::from(e.center) + V::X * e.radius, if inward { -V::X } else { V::X })
                };
                (from, from + way * self.value)
            }
            _ => {
                let (pivot, reach) = self.pivot(f);
                let tip = match mode {
                    Mode::Move | Mode::Array => pivot + self.delta,
                    Mode::Scale => pivot + V::X * self.value * reach,
                    _ => pivot + V::from_angle(self.value) * reach,
                };
                (pivot, tip)
            }
        })
    }

    pub fn drag(&mut self, mode: Mode, f: &Feature, to: V) {
        let Some((from, tip)) = self.handle(mode, f) else { return };
        match mode {
            Mode::Fillet | Mode::Chamfer | Mode::Offset => {
                let Some(way) = (tip - from).try_normalize() else { return };
                let way = if self.value < 0. { -way } else { way };
                let v = (to - from).dot(way);
                self.value = if mode == Mode::Offset { v } else { v.max(0.001) };
            }
            Mode::Move | Mode::Array => self.delta = to - from,
            Mode::Scale => self.value = (to.distance(from) / self.pivot(f).1).max(1e-3),
            _ => self.value = (to - from).to_angle(),
        }
    }

    /// The number as the label and the field have it.
    pub fn shown(&self, mode: Mode) -> f64 {
        match mode {
            Mode::Rotate | Mode::PolarArray => self.value.to_degrees(),
            Mode::Move | Mode::Array => self.delta.length(),
            _ => self.value,
        }
    }

    pub fn title(mode: Mode) -> &'static str {
        match mode {
            Mode::Fillet => "Radius",
            Mode::Chamfer => "Size",
            Mode::Rotate | Mode::PolarArray => "Angle (°)",
            Mode::Scale => "Scale factor",
            _ => "Distance",
        }
    }
}

fn relation(kind: Constraint, ea: usize, ra: Role, eb: usize, rb: Role) -> Relation {
    Relation { kind, ea: ea as i32, ra, eb: eb as i32, rb, ..Default::default() }
}

/// Adds the first of the sets that the solver can hold.
fn hold(f: &mut Feature, ladder: &[Vec<Relation>]) {
    for set in ladder {
        let before = f.clone();
        f.entity_constraints.extend(set.iter().cloned());
        if f.solve_sketch().is_ok() {
            return;
        }
        *f = before;
    }
}

impl Design {
    /// A click of an editing tool on the entity `hit`, or on nothing.
    pub(super) fn op_click(&mut self, at: [f64; 2], hit: Option<usize>, tolerance: f64) -> Result<(), &'static str> {
        let mode = self.session.mode;
        let Some(f) = &self.draft else { return Ok(()) };
        if mode == Mode::Dimension {
            self.dimension_click(at, hit, tolerance);
            return Ok(());
        }
        let Some(i) = hit else {
            return if self.session.op.ready(mode) { self.confirm_op() } else { Ok(()) };
        };
        let kind = f.entities[i].kind;
        match mode {
            Mode::Trim | Mode::Extend => {
                let others: Vec<_> =
                    f.entities.iter().enumerate().filter(|&(k, _)| k != i).map(|(_, e)| e.clone()).collect();
                let mut e = f.entities[i].clone();
                let cut = if mode == Mode::Trim { orca_cad::trim_entity } else { orca_cad::extend_entity };
                if cut(&mut e, &others, at) {
                    self.keep();
                    if let Some(f) = &mut self.draft {
                        f.entities[i] = e;
                        // Its moved end no longer holds what was said about it.
                        let i = i as i32;
                        f.entity_constraints.retain(|c| c.ea != i && c.eb != i && c.ec != i);
                        self.session.quotes.clear();
                    }
                }
                return Ok(());
            }
            Mode::Fillet | Mode::Chamfer => {
                if kind != EntityType::Line {
                    return Ok(());
                }
                match self.session.op.a {
                    None => self.session.op.a = Some(i),
                    Some(a) if a != i => {
                        let (first, second) = (&f.entities[a], &f.entities[i]);
                        if orca_cad::corner_of(first, second).is_none() {
                            return Err("Those two lines do not meet at a corner — pick two lines that do");
                        }
                        let length = |e: &SketchEntity| V::from(e.p0).distance(e.p1.into());
                        self.session.op.value = (0.2 * length(first).min(length(second))).max(0.001);
                        self.session.op.b = Some(i);
                    }
                    Some(_) => {}
                }
            }
            Mode::Offset => {
                let points: Vec<V> = connected(f, i).into_iter().flat_map(|k| extent(&f.entities[k])).collect();
                let low = points.iter().copied().fold(V::INFINITY, V::min);
                let high = points.iter().copied().fold(V::NEG_INFINITY, V::max);
                let size = if points.is_empty() { 1_f64 } else { (high - low).max_element() };
                self.session.op.a = Some(i);
                self.session.op.value = (0.05 * size).max(0.001);
            }
            Mode::Mirror => match self.session.op.a {
                None if kind == EntityType::Line => self.session.op.a = Some(i),
                Some(a) if a != i => toggle(&mut self.session.op.targets, i),
                _ => {}
            },
            _ => {
                toggle(&mut self.session.op.targets, i);
                let reach = self.session.op.pivot(f).1;
                let op = &mut self.session.op;
                let step = (reach * 1.5).max(1.);
                if !op.targets.is_empty() {
                    match mode {
                        Mode::Move if op.delta.length() < 1e-9 => op.delta = V::X * step,
                        Mode::Array if op.delta.length() < 1e-9 => {
                            // Beside a single line, else along X.
                            op.delta = match op.targets[..] {
                                [only] if f.entities[only].kind == EntityType::Line => {
                                    let e = &f.entities[only];
                                    (V::from(e.p1) - V::from(e.p0)).normalize_or(V::X).perp() * step
                                }
                                _ => V::X * step,
                            };
                        }
                        Mode::Rotate if op.value.abs() < 1e-9 => op.value = FRAC_PI_4,
                        Mode::PolarArray if op.value.abs() < 1e-9 => op.value = TAU,
                        Mode::Scale if op.value.abs() < 1e-9 => op.value = 2.,
                        _ => {}
                    }
                }
                op.count = op.count.max(3);
            }
        }
        let op = &self.session.op;
        self.selection = op.a.into_iter().chain(op.b).chain(op.targets.iter().copied()).collect();
        Ok(())
    }

    /// Writes what the tool shows into the sketch.
    pub(super) fn confirm_op(&mut self) -> Result<(), &'static str> {
        let mode = self.session.mode;
        let op = std::mem::take(&mut self.session.op);
        if !op.ready(mode) {
            return Ok(());
        }
        let Some(f) = &self.draft else { return Ok(()) };
        let ghost = op.ghost(mode, f);
        if ghost.is_empty() {
            return Err(match mode {
                Mode::Fillet => "Fillet: the radius overruns a leg, or the two lines do not meet at a corner",
                Mode::Chamfer => "Chamfer: the distance overruns a leg, or the two lines do not meet at a corner",
                _ => "Offset: an ellipse or a spline has no parallel of its own kind — pick lines, arcs or circles",
            });
        }
        self.keep();
        self.selection.clear();
        self.session.quotes.clear();
        let Some(f) = &mut self.draft else { return Ok(()) };
        match (mode, op.a, op.b) {
            (Mode::Fillet | Mode::Chamfer, Some(a), Some(b)) => corner(f, mode, a, b, ghost),
            (Mode::Offset, Some(a), _) => {
                let single = connected(f, a).len() == 1;
                let copy = f.entities.len();
                f.entities.extend(ghost);
                let kind = match f.entities[a].kind {
                    EntityType::Line => Some(Constraint::Parallel),
                    EntityType::Arc | EntityType::Circle => Some(Constraint::Concentric),
                    _ => None,
                };
                if let Some(kind) = kind.filter(|_| single) {
                    hold(f, &[vec![relation(kind, a, Role::P0, copy, Role::P0)]]);
                }
            }
            (Mode::Mirror, Some(axis), _) => {
                let ends = (f.entities[axis].p0, f.entities[axis].p1);
                for &i in &op.targets {
                    let copy = f.entities.len();
                    let source = f.entities[i].clone();
                    f.entities.extend(orca_cad::mirror_entities(vec![source.clone()], ends.0, ends.1));
                    let bind =
                        |role| Relation { ec: axis as i32, ..relation(Constraint::Symmetric, i, role, copy, role) };
                    let ladder = match source.kind {
                        EntityType::Circle => vec![vec![bind(Role::Center)]],
                        EntityType::Point => vec![vec![bind(Role::P0)]],
                        _ => vec![],
                    };
                    // A mirror may not move what it copied.
                    let before = f.clone();
                    hold(f, &ladder);
                    if f.entities != before.entities {
                        *f = before;
                    }
                }
            }
            _ if matches!(mode, Mode::Array | Mode::PolarArray) => f.entities.extend(ghost),
            _ => {
                // What ties a moved entity to one that stays, or to the axes, no longer holds.
                let picked = |i: i32| op.targets.contains(&(i as usize));
                f.entity_constraints.retain(|c| {
                    let touched = picked(c.ea) || picked(c.eb) || picked(c.ec);
                    let within = [c.ea, c.eb, c.ec].into_iter().all(|i| i < 0 || picked(i));
                    let placed = matches!(c.kind, Constraint::Fix | Constraint::LockX | Constraint::LockY);
                    let turned = mode == Mode::Rotate
                        && matches!(
                            c.kind,
                            Constraint::Horizontal
                                | Constraint::Vertical
                                | Constraint::DistanceX
                                | Constraint::DistanceY
                                | Constraint::SymmetricAboutX
                                | Constraint::SymmetricAboutY
                        );
                    let sized = mode == Mode::Scale
                        && matches!(
                            c.kind,
                            Constraint::Distance
                                | Constraint::DistanceX
                                | Constraint::DistanceY
                                | Constraint::Radius
                                | Constraint::Diameter
                        );
                    !touched || (within && !placed && !turned && !sized)
                });
                for (&i, e) in op.targets.iter().zip(ghost) {
                    f.entities[i] = e;
                }
            }
        }
        Ok(())
    }

    /// Opens the field on the number of the tool, or on the count of an array.
    pub(super) fn edit_op(&mut self, count: bool) {
        let mode = self.session.mode;
        let op = &self.session.op;
        let (target, value) = if count { (Target::Count, f64::from(op.count)) } else { (Target::Op, op.shown(mode)) };
        self.session.entry = Some(Entry { target, text: number(value), focus: true });
    }

    /// Enter in that field writes the number and applies the tool.
    pub(super) fn accept_op(&mut self, count: bool, value: f64) -> Result<(), &'static str> {
        let mode = self.session.mode;
        let op = &mut self.session.op;
        if count {
            if value < 2. || value.fract() != 0. || value > 999. {
                return Err("The number of copies must be a whole number, 2 or more");
            }
            op.count = value as u32;
        } else {
            match mode {
                Mode::Fillet | Mode::Chamfer if value <= 0. => return Err("The size must be greater than zero"),
                Mode::Scale if value <= 0. => return Err("The scale factor must be greater than zero"),
                Mode::Rotate | Mode::PolarArray => op.value = value.to_radians(),
                Mode::Move | Mode::Array => op.delta = op.delta.normalize_or(V::X) * value,
                _ => op.value = value,
            }
        }
        self.confirm_op()
    }

    /// The Dimension tool: a line, a circle, an arc, two points or a point and a line.
    fn dimension_click(&mut self, at: [f64; 2], hit: Option<usize>, tolerance: f64) {
        let Some(f) = &self.draft else { return };
        let point = orca_cad::inference::snap(&f.entities, at, tolerance, false)
            .filter(|s| matches!(s.kind, orca_cad::inference::Kind::Endpoint | orca_cad::inference::Kind::Center))
            .and_then(|s| Some((s.entity?, s.role)));
        let line = hit.filter(|&i| f.entities[i].kind == EntityType::Line);
        let ask = |kind, (a, ra): (usize, Role), b: usize, rb, value: f64| {
            let defs = vec![relation(kind, a, ra, b, rb)];
            Entry { target: Target::Constraint(defs), text: number(value), focus: true }
        };
        match self.session.op.point {
            None => {
                if point.is_some() {
                    self.session.op.point = point;
                } else if let Some(i) = hit {
                    let quote = match f.entities[i].kind {
                        EntityType::Line => Quote::Length(i),
                        EntityType::Circle => Quote::Diameter(i),
                        EntityType::Arc => Quote::Radius(i),
                        _ => return,
                    };
                    if !self.session.quotes.contains(&quote) {
                        self.session.quotes.push(quote);
                    }
                    self.edit_quote(quote);
                }
            }
            Some(first) => {
                let from = point_of(&f.entities[first.0], first.1);
                if let Some(second) = point.filter(|&p| p != first) {
                    let value = from.distance(point_of(&f.entities[second.0], second.1));
                    self.session.entry = Some(ask(Constraint::Distance, first, second.0, second.1, value));
                } else if let Some(i) = line {
                    let e = &f.entities[i];
                    let along = (V::from(e.p1) - V::from(e.p0)).normalize_or(V::X);
                    let value = along.perp_dot(from - V::from(e.p0)).abs();
                    self.session.entry = Some(ask(Constraint::PointOnLine, first, i, Role::P0, value));
                }
                self.session.op.point = None;
            }
        }
    }

    /// V: types the number that says most about what is picked.
    pub(super) fn edit_value(&mut self) -> Result<(), &'static str> {
        const NOTHING: &str = "Nothing here has a value to type — pick a line, an arc, a circle, or two entities";
        let Some(f) = &self.draft else { return Ok(()) };
        match self.selection[..] {
            [i] => {
                let quote = match f.entities.get(i).map(|e| e.kind) {
                    Some(EntityType::Line) => Quote::Length(i),
                    Some(EntityType::Circle) => Quote::Diameter(i),
                    Some(EntityType::Arc) => Quote::Radius(i),
                    _ => return Err(NOTHING),
                };
                self.edit_quote(quote);
                Ok(())
            }
            [a, b] => {
                let line = |i: usize| f.entities.get(i).is_some_and(|e| e.kind == EntityType::Line);
                let kind = if line(a) && line(b) { Constraint::Angle } else { Constraint::Distance };
                self.apply_constraint(kind).map(|_| ())
            }
            _ => Err(NOTHING),
        }
    }
}

fn toggle(list: &mut Vec<usize>, i: usize) {
    match list.iter().position(|&v| v == i) {
        Some(k) => {
            list.remove(k);
        }
        None => list.push(i),
    }
}

/// Writes a rounded or bevelled corner: the two lines cut back and what joins them.
fn corner(f: &mut Feature, mode: Mode, a: usize, b: usize, ghost: Vec<SketchEntity>) {
    let Ok([first, second, mut joint]) = <[SketchEntity; 3]>::try_from(ghost) else { return };
    let near = |e: &SketchEntity, p: [f64; 2]| {
        if V::from(e.p0).distance_squared(p.into()) <= V::from(e.p1).distance_squared(p.into()) {
            Role::P0
        } else {
            Role::P1
        }
    };
    joint.construction = first.construction;
    let (ra, rb) = (near(&first, joint.p0), near(&second, joint.p1));
    f.entities[a] = first;
    f.entities[b] = second;
    let new = f.entities.len();
    f.entities.push(joint);
    // The old corner and the old lengths are gone.
    let (ia, ib) = (a as i32, b as i32);
    f.entity_constraints.retain(|c| {
        let at = |e: i32, r: Role| (c.ea == e && c.ra == r) || (c.eb == e && c.rb == r);
        let corner = c.kind == Constraint::Coincident && at(ia, ra) && at(ib, rb);
        let length = c.kind == Constraint::Distance && c.ea == c.eb && (c.ea == ia || c.ea == ib);
        !corner && !length
    });
    let joined = vec![
        relation(Constraint::Coincident, new, Role::P0, a, ra),
        relation(Constraint::Coincident, new, Role::P1, b, rb),
    ];
    let tangent = |line| relation(Constraint::Tangent, new, Role::P0, line, Role::P0);
    let mut ladder = vec![];
    if mode == Mode::Fillet {
        ladder.push([joined.clone(), vec![tangent(a), tangent(b)]].concat());
        ladder.push([joined.clone(), vec![tangent(a)]].concat());
    }
    ladder.push(joined);
    hold(f, &ladder);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(p0: [f64; 2], p1: [f64; 2]) -> SketchEntity {
        SketchEntity { p0, p1, ..Default::default() }
    }

    fn open(mode: Mode, entities: Vec<SketchEntity>) -> Design {
        let mut d = Design::default();
        d.open_sketch(Feature { entities, ..Default::default() }, None);
        d.tool(mode).unwrap();
        d
    }

    fn click(d: &mut Design, x: f64, y: f64) {
        let f = d.draft.as_ref().unwrap();
        let hit = orca_cad::inference::snap(&f.entities, [x, y], 0.5, false).and_then(|s| s.entity);
        d.op_click([x, y], hit, 0.5).unwrap();
    }

    fn entities(d: &Design) -> &[SketchEntity] {
        &d.draft.as_ref().unwrap().entities
    }

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        V::from(a).distance(b.into()) < 1e-6
    }

    fn square_corner() -> Vec<SketchEntity> {
        vec![line([0., 0.], [10., 0.]), line([0., 10.], [0., 0.])]
    }

    #[test]
    fn trim_and_extend_act_on_the_click() {
        let mut d = open(Mode::Trim, vec![line([0., 0.], [10., 0.]), line([6., -5.], [6., 5.])]);
        click(&mut d, 8., 0.);
        assert!(near(entities(&d)[0].p1, [6., 0.]));
        d.tool(Mode::Extend).unwrap();
        // `undo_last_entity` knows shapes and not cuts: the last line goes, and the cut stays.
        assert!(d.step_sketch(false));
        assert_eq!((entities(&d).len(), entities(&d)[0].p1), (1, [6., 0.]));
        let mut d = open(Mode::Extend, vec![line([0., 0.], [4., 0.]), line([6., -5.], [6., 5.])]);
        click(&mut d, 3., 0.);
        assert!(near(entities(&d)[0].p1, [6., 0.]));
    }

    #[test]
    fn a_fillet_and_a_chamfer_cut_the_corner_of_two_lines() {
        for (mode, joint) in [(Mode::Fillet, EntityType::Arc), (Mode::Chamfer, EntityType::Line)] {
            let mut d = open(mode, square_corner());
            click(&mut d, 5., 0.);
            click(&mut d, 0., 5.);
            // A fifth of the shorter line to start with; the typed value applies.
            assert!((d.session.op.value - 2.).abs() < 1e-9);
            d.accept_op(false, 3.).unwrap();
            let e = entities(&d);
            assert_eq!((e.len(), e[2].kind), (3, joint));
            assert!(near(e[0].p0, [3., 0.]) && near(e[1].p1, [0., 3.]), "{e:?}");
        }
    }

    #[test]
    fn offset_takes_the_whole_outline() {
        let square = [[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
        let sides = (0..4).map(|i| line(square[i], square[(i + 1) % 4])).collect();
        let mut d = open(Mode::Offset, sides);
        click(&mut d, 5., 0.);
        d.accept_op(false, 1.).unwrap();
        let e = entities(&d);
        assert_eq!(e.len(), 8);
        let low = e[4..].iter().map(|e| e.p0[0].min(e.p0[1])).fold(f64::MAX, f64::min);
        assert!((low - 1.).abs() < 1e-9, "{low}");
    }

    #[test]
    fn mirror_takes_the_axis_first() {
        let mut d = open(Mode::Mirror, vec![line([0., -10.], [0., 10.]), line([2., 1.], [5., 1.])]);
        click(&mut d, 0., 5.);
        click(&mut d, 3., 1.);
        d.confirm_op().unwrap();
        let e = entities(&d);
        assert!(e.len() == 3 && near(e[2].p0, [-5., 1.]) && near(e[2].p1, [-2., 1.]), "{e:?}");
    }

    #[test]
    fn move_rotate_scale_and_the_arrays() {
        let source = || vec![line([1., 0.], [3., 0.])];
        let done = |mode, count, value| {
            let mut d = open(mode, source());
            click(&mut d, 2.5, 0.);
            if count {
                d.session.op.count = value as u32;
                d.confirm_op().unwrap();
            } else {
                d.accept_op(false, value).unwrap();
            }
            entities(&d).to_vec()
        };
        assert!(near(done(Mode::Move, false, 4.)[0].p0, [5., 0.]));
        assert!(near(done(Mode::Rotate, false, 90.)[0].p1, [2., 1.]));
        assert!(near(done(Mode::Scale, false, 3.)[0].p0, [-1., 0.]));
        // Beside the line, a step of one and a half of its reach.
        let row = done(Mode::Array, true, 3.);
        assert!(row.len() == 3 && near(row[2].p0, [1., 3.]), "{row:?}");
        let ring = done(Mode::PolarArray, true, 4.);
        assert!(ring.len() == 4 && near(ring[2].p0, [3., 0.]), "{ring:?}");
    }

    #[test]
    fn a_dimension_holds_a_length_or_two_points() {
        let mut d = open(Mode::Dimension, vec![line([0., 0.], [10., 0.]), line([0., 5.], [10., 5.])]);
        click(&mut d, 4., 0.);
        d.session.entry.as_mut().unwrap().text = "8".into();
        d.accept_entry().unwrap();
        assert!((Quote::Length(0).value(d.draft.as_ref().unwrap()).unwrap() - 8.).abs() < 1e-6);
        // The solve may have slid the line: click where its ends are now.
        for i in [0, 1] {
            let [x, y] = entities(&d)[i].p0;
            click(&mut d, x, y);
        }
        d.session.entry.as_mut().unwrap().text = "7".into();
        d.accept_entry().unwrap();
        let e = entities(&d);
        assert!((V::from(e[0].p0).distance(e[1].p0.into()) - 7.).abs() < 1e-6, "{e:?}");
    }

    #[test]
    fn undo_and_delete_let_go_of_what_the_tool_holds() {
        let two = || vec![line([0., 0.], [10., 0.])];
        let armed = |mode| {
            let mut d = open(Mode::Line, two());
            d.place([0., 10.], 0.1);
            d.place([0., 0.], 0.1);
            d.cancel_entry();
            d.tool(mode).unwrap();
            // The newer line: undo and delete take it away.
            click(&mut d, 0., 5.);
            assert!(mode == Mode::Dimension || d.session.op.step(mode) == 1, "{mode:?}");
            d.session.pulling = true;
            d
        };
        for mode in [Mode::Fillet, Mode::Chamfer, Mode::Offset, Mode::Mirror, Mode::Move, Mode::Array, Mode::Dimension]
        {
            let undo = |d: &mut Design| assert!(d.step_sketch(false));
            for take in [undo as fn(&mut Design), Design::delete_picked] {
                let mut d = armed(mode);
                if mode == Mode::Dimension {
                    d.cancel_entry();
                    d.session.op.point = Some((1, Role::P0));
                    d.selection = vec![1];
                }
                take(&mut d);
                assert_eq!((entities(&d).len(), d.session.op.step(mode), d.session.pulling), (1, 0, false), "{mode:?}");
                click(&mut d, 5., 0.);
                d.confirm_op().unwrap();
            }
        }
    }

    #[test]
    fn another_tool_applies_the_ready_one_and_starts_afresh() {
        let mut d = open(Mode::Rotate, vec![line([1., 0.], [3., 0.])]);
        click(&mut d, 2.5, 0.);
        d.session.op.value = std::f64::consts::FRAC_PI_2;
        d.tool(Mode::Scale).unwrap();
        assert!(near(entities(&d)[0].p1, [2., 1.]), "{:?}", entities(&d));
        assert_eq!((d.session.mode, d.selection.len(), d.session.op.value), (Mode::Scale, 0, 0.));
        click(&mut d, 2., 0.5);
        assert_eq!(d.session.op.value, 2.);
        // What was typed counts, also when the field is still open.
        d.edit_op(false);
        d.session.entry.as_mut().unwrap().text = "3".into();
        d.tool(Mode::Line).unwrap();
        assert!(near(entities(&d)[0].p1, [2., 3.]) && d.session.entry.is_none(), "{:?}", entities(&d));
        // A pick that is not ready is dropped.
        let mut d = open(Mode::Fillet, square_corner());
        click(&mut d, 5., 0.);
        d.tool(Mode::Chamfer).unwrap();
        assert_eq!((entities(&d).len(), d.session.op.step(Mode::Chamfer)), (2, 0));
        // One that can not be applied is reported, and dropped too.
        let mut d = open(Mode::Fillet, square_corner());
        click(&mut d, 5., 0.);
        click(&mut d, 0., 5.);
        d.session.op.value = 50.;
        assert!(d.tool(Mode::Line).is_err());
        assert_eq!((d.session.mode, d.session.op.step(Mode::Fillet)), (Mode::Line, 0));
    }

    #[test]
    fn a_rectangle_with_rounded_corners_is_extruded() {
        let mut d = open(Mode::Rect, vec![]);
        d.place([0., 0.], 0.1);
        d.place([30., 20.], 0.1);
        d.cancel_entry();
        let corners = [([15., 0.], [30., 10.]), ([0., 10.], [15., 20.])];
        for (n, ([ax, ay], [bx, by])) in corners.into_iter().enumerate() {
            d.tool(Mode::Fillet).unwrap();
            click(&mut d, ax, ay);
            click(&mut d, bx, by);
            d.accept_op(false, 4.).unwrap();
            let mut doc = Document::default();
            doc.recipe.features = vec![
                d.draft.clone().unwrap(),
                Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 5., ..Default::default() },
            ];
            let volume = doc.recompute().unwrap()[0].volume;
            let right = 5. * (600. - (n + 1) as f64 * 16. * (1. - FRAC_PI_4));
            assert!((volume - right).abs() < 1e-3, "{volume}, not {right}");
        }
    }
}
