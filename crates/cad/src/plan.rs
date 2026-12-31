//! `plan_entity_constraint` of SketchEngine.cpp: what a constraint button does with the picked entities.
use super::*;
use EntityType::*;
use SketchConstraintType as T;
use SketchPointRole::{Center, P0, P1};

/// Why a constraint can not be made of the pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reject {
    OneEntity,
    TwoEntities,
    ALine,
    TwoLines,
    TwoRounds,
    TangentPair,
    JoinablePoints,
    MeasurablePoints,
    PointAndLine,
    TwoPointsOrLines,
    AxisLine,
    Round,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub defs: Vec<SketchEntityConstraintDef>,
    /// The value to ask for, in millimeters or degrees.
    pub ask: Option<f64>,
}

fn round(e: &SketchEntity) -> bool {
    matches!(e.kind, Circle | Arc)
}
fn ends(e: &SketchEntity) -> Vec<(SketchPointRole, [f64; 2])> {
    match e.kind {
        Line | Arc => vec![(P0, e.p0), (P1, e.p1)],
        Point => vec![(P0, e.p0)],
        Circle => vec![(Center, e.center)],
        _ => vec![],
    }
}
type End = (SketchPointRole, [f64; 2]);
fn closest(a: &SketchEntity, b: &SketchEntity) -> Option<(End, End)> {
    let gap = |(a, b): &(End, End)| (a.1[0] - b.1[0]).powi(2) + (a.1[1] - b.1[1]).powi(2);
    let pairs = ends(a).into_iter().flat_map(|a| ends(b).into_iter().map(move |b| (a, b)));
    pairs.min_by(|x, y| gap(x).total_cmp(&gap(y)))
}

/// `picked` are the selected entities in the order of their selection; the third is the axis of Symmetric.
pub fn plan_constraint(entities: &[SketchEntity], picked: &[usize], mut kind: T) -> std::result::Result<Plan, Reject> {
    let get = |i: usize| picked.get(i).and_then(|&n| entities.get(n).map(|e| (n as i32, e)));
    if kind == T::EqualLength
        && let (Some((_, a)), Some((_, b))) = (get(0), get(1))
        && round(a)
        && round(b)
    {
        kind = T::EqualRadius;
    }
    let two = !matches!(kind, T::Horizontal | T::Vertical | T::Fix | T::Radius | T::Diameter)
        && !matches!(kind, T::Distance | T::LockX | T::LockY | T::PointOnLine | T::PointOnObject);
    let (ea, a) = get(0).ok_or(if two { Reject::TwoEntities } else { Reject::OneEntity })?;
    let second = get(1);
    if two && second.is_none() {
        return Err(Reject::TwoEntities);
    }
    let (eb, b) = second.unwrap_or((ea, a));
    let lines = a.kind == Line && b.kind == Line;
    let def = SketchEntityConstraintDef { kind, ea, ..Default::default() };
    let mut plan = Plan { defs: vec![], ask: None };
    let def = match kind {
        T::Horizontal | T::Vertical => {
            if a.kind != Line {
                return Err(Reject::ALine);
            }
            SketchEntityConstraintDef { eb: ea, rb: P1, ..def }
        }
        T::Parallel | T::Perpendicular | T::EqualLength | T::Collinear => {
            if !lines {
                return Err(Reject::TwoLines);
            }
            SketchEntityConstraintDef { eb, ..def }
        }
        T::Coincident => {
            let ((ra, _), (rb, _)) = closest(a, b).ok_or(Reject::JoinablePoints)?;
            SketchEntityConstraintDef { eb, ra, rb, ..def }
        }
        T::DistanceX | T::DistanceY => {
            let ((ra, pa), (rb, pb)) = closest(a, b).ok_or(Reject::MeasurablePoints)?;
            let k = usize::from(kind == T::DistanceY);
            let delta = pb[k] - pa[k];
            plan.ask = Some(delta.abs());
            // The constraint is signed, so the shown value is the positive one.
            if delta < 0. {
                SketchEntityConstraintDef { ea: eb, ra: rb, eb: ea, rb: ra, ..def }
            } else {
                SketchEntityConstraintDef { eb, ra, rb, ..def }
            }
        }
        T::Concentric => {
            if !(round(a) && round(b)) {
                return Err(Reject::TwoRounds);
            }
            SketchEntityConstraintDef { eb, ra: Center, rb: Center, ..def }
        }
        T::EqualRadius => {
            if !(round(a) && round(b)) {
                return Err(Reject::TwoRounds);
            }
            SketchEntityConstraintDef { eb, ..def }
        }
        T::Tangent => {
            if !(round(a) && b.kind == Line || round(b) && a.kind == Line || round(a) && round(b)) {
                return Err(Reject::TangentPair);
            }
            SketchEntityConstraintDef { eb, ..def }
        }
        T::Angle => {
            if !lines {
                return Err(Reject::TwoLines);
            }
            let along = |e: &SketchEntity| glam::DVec2::from(e.p1) - glam::DVec2::from(e.p0);
            let (u, v) = (along(a).normalize_or_zero(), along(b).normalize_or_zero());
            plan.ask = Some(if u == glam::DVec2::ZERO || v == glam::DVec2::ZERO {
                90.
            } else {
                u.dot(v).clamp(-1., 1.).acos().to_degrees()
            });
            SketchEntityConstraintDef { eb, ..def }
        }
        T::Midpoint => {
            let (point, line) = match (a.kind, b.kind) {
                (Point, Line) => (ea, eb),
                (Line, Point) => (eb, ea),
                _ => return Err(Reject::PointAndLine),
            };
            SketchEntityConstraintDef { ea: point, eb: line, ..def }
        }
        T::Symmetric | T::SymmetricAboutY | T::SymmetricAboutX => {
            let axis = match kind {
                T::SymmetricAboutY => AXIS_Y,
                T::SymmetricAboutX => AXIS_X,
                _ => get(2).filter(|(_, e)| e.kind == Line).ok_or(Reject::AxisLine)?.0,
            };
            let pair = SketchEntityConstraintDef { eb, ec: axis, ..def };
            match (a.kind, b.kind) {
                (Point, Point) => pair,
                (Line, Line) => {
                    plan.defs.push(pair.clone());
                    SketchEntityConstraintDef { ra: P1, rb: P1, ..pair }
                }
                _ => return Err(Reject::TwoPointsOrLines),
            }
        }
        T::Fix => {
            let ra = if matches!(a.kind, Circle | Ellipse | Arc | EllipseArc) { Center } else { P0 };
            SketchEntityConstraintDef { ra, ..def }
        }
        T::Radius | T::Diameter => {
            if !round(a) {
                return Err(Reject::Round);
            }
            plan.ask = Some(if kind == T::Diameter { 2. * a.radius } else { a.radius });
            SketchEntityConstraintDef { ra: Center, ..def }
        }
        _ => return Err(Reject::Unsupported),
    };
    plan.defs.push(def);
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_decide_the_constraint() {
        let line = |p0, p1| SketchEntity { p0, p1, ..Default::default() };
        let circle = SketchEntity { kind: Circle, radius: 3., ..Default::default() };
        let e = [line([0., 0.], [10., 0.]), line([10., 1.], [10., 8.]), circle.clone(), circle];
        let join = plan_constraint(&e, &[0, 1], T::Coincident).unwrap();
        assert_eq!((join.defs[0].ra, join.defs[0].rb), (P1, P0));
        assert_eq!(plan_constraint(&e, &[2, 3], T::EqualLength).unwrap().defs[0].kind, T::EqualRadius);
        assert_eq!(plan_constraint(&e, &[2], T::Diameter).unwrap().ask, Some(6.));
        assert_eq!(plan_constraint(&e, &[0, 1], T::Angle).unwrap().ask, Some(90.));
        assert_eq!(plan_constraint(&e, &[0], T::Parallel), Err(Reject::TwoEntities));
        assert_eq!(plan_constraint(&e, &[2], T::Horizontal), Err(Reject::ALine));
        assert_eq!(plan_constraint(&e, &[0, 1], T::Symmetric), Err(Reject::AxisLine));
        assert_eq!(plan_constraint(&e, &[0, 1], T::SymmetricAboutY).unwrap().defs.len(), 2);
    }
}
