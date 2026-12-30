//! SketchInference.cpp. Priority wins over distance, then first hit wins ties.
use super::*;
use EntityType::*;
use SketchConstraintType::*;
use glam::DVec2 as V;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Endpoint,
    Center,
    Origin,
    Midpoint,
    OnEdge,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    pub kind: Kind,
    pub entity: Option<usize>,
    pub role: SketchPointRole,
    pub point: [f64; 2],
}
pub fn snap(entities: &[SketchEntity], point: [f64; 2], tol: f64, origin: bool) -> Option<Snap> {
    use SketchPointRole::*;
    let query = V::from(point);
    let mut best: Option<(Snap, f64)> = None;
    let mut offer = |kind, entity, role, p: V| {
        let d = p.distance(query);
        if d <= tol && best.is_none_or(|(b, dist)| kind < b.kind || (kind == b.kind && d < dist)) {
            best = Some((Snap { kind, entity, role, point: p.to_array() }, d))
        }
    };
    for (i, e) in entities.iter().enumerate() {
        let (a, b, c) = (V::from(e.p0), V::from(e.p1), V::from(e.center));
        if matches!(e.kind, Line | Arc | Point | EllipseArc | BSpline) {
            offer(Kind::Endpoint, Some(i), P0, a)
        }
        if matches!(e.kind, Line | Arc | EllipseArc | BSpline) {
            offer(Kind::Endpoint, Some(i), P1, b)
        }
        if matches!(e.kind, Circle | Arc | EllipseArc | Ellipse) {
            offer(Kind::Center, Some(i), Center, c)
        }
        match e.kind {
            Line => {
                offer(Kind::Midpoint, Some(i), P0, (a + b) * 0.5);
                let delta = b - a;
                if delta.length_squared() > 1e-12 {
                    let t = (query - a).dot(delta) / delta.length_squared();
                    if t > 0.02 && t < 0.98 {
                        offer(Kind::OnEdge, Some(i), P0, a + t * delta)
                    }
                }
            }
            Arc | Circle => {
                let v = query - c;
                if e.kind == Arc {
                    offer(
                        Kind::Midpoint,
                        Some(i),
                        P0,
                        c + e.radius * V::from_angle((e.start_angle + e.end_angle) * 0.5),
                    );
                    let sweep = e.end_angle - e.start_angle;
                    if sweep.abs() <= 1e-9 {
                        continue;
                    }
                    let mut u = (v.y.atan2(v.x) - e.start_angle) / sweep;
                    if u < 0. {
                        u = u.rem_euclid(TAU / sweep.abs())
                    }
                    if !(u > 0.02 && u < 0.98) {
                        continue;
                    }
                }
                if v.length() > 1e-9 && e.radius > 1e-9 {
                    offer(Kind::OnEdge, Some(i), Center, c + v * (e.radius / v.length()))
                }
            }
            _ => {}
        }
    }
    if origin {
        offer(Kind::Origin, None, P0, V::ZERO)
    }
    best.map(|(s, _)| s)
}
pub const TOL: f64 = 3. * PI / 180.;
pub fn axis(start: [f64; 2], end: [f64; 2]) -> Option<SketchConstraintType> {
    axis_with_tolerance(start, end, TOL)
}
fn axis_with_tolerance(start: [f64; 2], end: [f64; 2], tol: f64) -> Option<SketchConstraintType> {
    let v = V::from(end) - V::from(start);
    if v.length_squared() < 1e-12 {
        return None;
    }
    let angle = v.y.abs().atan2(v.x.abs());
    if angle <= tol {
        Some(Horizontal)
    } else if angle >= FRAC_PI_2 - tol {
        Some(Vertical)
    } else {
        None
    }
}
pub fn relations(entities: &[SketchEntity], index: usize, join: f64) -> Vec<SketchEntityConstraintDef> {
    relations_with_tolerance(entities, index, join, TOL, 0.01)
}
fn relations_with_tolerance(
    entities: &[SketchEntity],
    index: usize,
    join: f64,
    angle_tol: f64,
    length_tol: f64,
) -> Vec<SketchEntityConstraintDef> {
    let Some(n) = entities.get(index) else { return vec![] };
    let dir = |e: &SketchEntity| V::from(e.p1) - V::from(e.p0);
    let valid = |e: &SketchEntity| match e.kind {
        Line => dir(e).length_squared() >= 1e-18,
        Arc | Circle => e.radius >= 1e-9,
        _ => false,
    };
    if !valid(n) {
        return vec![];
    }
    let angle = |a: V, b: V| a.perp_dot(b).abs().atan2(a.dot(b));
    let weld = join.max(1e-7);
    let near = |a, b| V::from_array(a).distance(V::from_array(b)) <= weld;
    let mut best = [const { None }; 3];
    let mut score = [f64::INFINITY; 3];
    for (i, o) in entities[..index].iter().enumerate().filter(|(_, e)| valid(e)) {
        let (k, kind, err) = if n.kind == Line && o.kind == Line {
            if ![n.p0, n.p1].iter().any(|&p| near(p, o.p0) || near(p, o.p1)) {
                continue;
            }
            let a = angle(dir(n), dir(o));
            let par = a.min(PI - a);
            let perp = (a - FRAC_PI_2).abs();
            if par <= angle_tol {
                (0, Parallel, par)
            } else if perp <= angle_tol {
                (0, Perpendicular, perp)
            } else {
                continue;
            }
        } else if n.kind != Line && o.kind != Line {
            let err = (n.radius - o.radius).abs() / n.radius.max(o.radius);
            if err > length_tol {
                continue;
            }
            (1, EqualRadius, err)
        } else {
            let (l, c) = if n.kind == Line { (n, o) } else { (o, n) };
            let tangent = |p| {
                let r = V::from_array(p) - V::from(c.center);
                r.length_squared() >= 1e-18 && (angle(dir(l), r) - FRAC_PI_2).abs() <= angle_tol
            };
            if ![l.p0, l.p1].into_iter().any(|p| {
                if c.kind == Circle {
                    (V::from(p).distance(c.center.into()) - c.radius).abs() <= weld && tangent(p)
                } else {
                    [c.p0, c.p1].into_iter().any(|q| near(p, q) && tangent(q))
                }
            }) {
                continue;
            }
            (2, Tangent, 0.)
        };
        if err < score[k] {
            score[k] = err;
            best[k] = Some(SketchEntityConstraintDef { kind, ea: i as i32, eb: index as i32, ..Default::default() })
        }
    }
    best.into_iter().flatten().collect()
}

// DesignSketchTool::add_entities_scripted uses zero angular and weld
// tolerance. Preserve insertion order, including new-to-old pairs.
pub fn scripted(
    entities: &[SketchEntity],
    base: usize,
    existing: &[SketchEntityConstraintDef],
    auto_close: bool,
) -> Result<Vec<SketchEntityConstraintDef>> {
    use SketchPointRole::{P0, P1};
    let endpoints = |e: &SketchEntity| {
        let n = match e.kind {
            Point => 1,
            Line | Arc | BSpline | EllipseArc => 2,
            _ => 0,
        };
        [(P0, e.p0), (P1, e.p1)].into_iter().take(n)
    };
    let mut out = Vec::new();
    for (i, e) in entities.iter().enumerate().skip(base) {
        for (ra, p) in endpoints(e) {
            for (j, f) in entities.iter().enumerate() {
                if j >= base && j <= i {
                    continue;
                }
                for (rb, q) in endpoints(f) {
                    if V::from(p).distance_squared(V::from(q)) == 0. {
                        // Bound coincident cliques before allocating a quadratic recipe.
                        if out.len() >= 65536 {
                            return Err("Too many sketch constraints");
                        }
                        out.push(SketchEntityConstraintDef {
                            kind: Coincident,
                            ea: i as i32,
                            eb: j as i32,
                            ra,
                            rb,
                            ..Default::default()
                        });
                    }
                }
            }
        }
    }
    // try_add_constraints rolls the whole coincidence batch back on
    // TOO_MANY_UNKNOWNS, then attempts H/V as a separate batch.
    if entities.len() > 170
        && !out.is_empty()
        && super::solver::endpoint_counts(entities, existing.iter().chain(&out))
            .is_some_and(|(_, largest)| largest > 1024)
    {
        out.clear();
    }
    for (i, e) in entities.iter().enumerate().skip(base) {
        if e.kind == Line
            && let Some(kind) = axis_with_tolerance(e.p0, e.p1, 0.)
        {
            out.push(SketchEntityConstraintDef {
                kind,
                ea: i as i32,
                eb: i as i32,
                ra: P0,
                rb: P1,
                ..Default::default()
            });
        }
    }
    // A scripted gesture gets one attempt at the complete relation batch.
    // Orthogonal or parallel axes already fixed by H/V would make the
    // solver Jacobian redundant, so reject the batch in that case.
    if entities.len().saturating_sub(base) <= 16 {
        let candidates: Vec<_> = (base..entities.len())
            .flat_map(|i| relations_with_tolerance(entities, i, if auto_close { 1e-3 } else { 0. }, 0., 0.))
            .collect();
        let aligned = |e: &SketchEntity| axis_with_tolerance(e.p0, e.p1, 0.).is_some();
        let redundant = candidates.iter().any(|c| {
            if !matches!(c.kind, Parallel | Perpendicular) {
                return false;
            }
            let a = &entities[c.ea as usize];
            let b = &entities[c.eb as usize];
            (aligned(a) && aligned(b)) || (a.p0 == b.p0 && a.p1 == b.p1) || (a.p0 == b.p1 && a.p1 == b.p0)
        });
        if !redundant
            && (entities.len() <= 170
                || super::solver::endpoint_counts(entities, existing.iter().chain(&out).chain(&candidates))
                    .is_none_or(|(_, largest)| largest <= 1024))
        {
            out.extend(candidates);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod scripted_tests {
    use super::*;

    #[test]
    fn repeated_origin_substitutions_match_slvs() {
        let mut f = Feature::default();
        for x in [1., 2., 3.] {
            f.entities.push(SketchEntity { p1: [x, 0.], ..Default::default() });
        }
        f.entity_constraints = scripted(&f.entities, 0, &[], true).unwrap();
        assert_eq!(f.entity_constraints.len(), 6);
        assert_eq!(f.endpoint_dof(), Some(4));
    }

    #[test]
    fn typed_endpoints_do_not_snap_to_nearby_lines() {
        let old = SketchEntity { p1: [1., 0.], ..Default::default() };
        let almost = SketchEntity { p0: [1., 1e-8], p1: [2., 0.], ..Default::default() };
        assert!(scripted(&[old, almost], 1, &[], true).unwrap().is_empty());
    }

    #[test]
    fn exact_relations_on_small_batches() {
        let mut f = Feature::default();
        f.entities = vec![
            SketchEntity { p1: [1., 1.], ..Default::default() },
            SketchEntity { p0: [1., 1.], p1: [2., 2.], ..Default::default() },
        ];
        f.entity_constraints = scripted(&f.entities, 0, &[], true).unwrap();
        assert_eq!(f.entity_constraints.len(), 2);
        assert_eq!(f.entity_constraints[1].kind, Parallel);
        assert_eq!(f.endpoint_dof(), Some(5));
        f.solve_sketch().unwrap();
    }
    #[test]
    fn connected_limit_precedes_axis_inference() {
        let mut f = Feature::default();
        let point = |i: i32| [i as f64, (i % 2) as f64];
        for i in 0..512 {
            f.entities.push(SketchEntity { p0: point(i), p1: point(i + 1), ..Default::default() });
        }
        assert!(scripted(&f.entities, 0, &[], true).unwrap().is_empty());
        f.entities.pop();
        f.entity_constraints = scripted(&f.entities, 0, &[], true).unwrap();
        assert_eq!(f.entity_constraints.len(), 510);
        assert_eq!(f.endpoint_dof(), Some(1024));
        f.entities.push(SketchEntity { p0: point(511), p1: point(512), ..Default::default() });
        let last = scripted(&f.entities, 511, &f.entity_constraints, true).unwrap();
        assert!(last.is_empty(), "{last:?}");
        assert_eq!(f.endpoint_dof(), Some(1028));
    }

    #[test]
    fn large_satisfied_profile_needs_no_dense_matrix() {
        let mut f = Feature::default();
        for i in 0..520 {
            let x = i as f64 * 3.;
            let pts = [[x, 0.], [x + 1., 0.], [x + 1., 1.], [x, 1.]];
            for j in 0..4 {
                f.entities.push(SketchEntity { p0: pts[j], p1: pts[(j + 1) % 4], ..Default::default() });
            }
        }
        f.entity_constraints = scripted(&f.entities, 0, &[], true).unwrap();
        assert_eq!(f.entity_constraints.len(), 4160);
        assert_eq!(f.endpoint_dof(), Some(2080));
        let original = f.entities.clone();
        f.solve_sketch().unwrap();
        assert_eq!(original, f.entities);
    }
}
