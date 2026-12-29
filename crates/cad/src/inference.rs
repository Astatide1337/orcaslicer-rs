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
    let v = V::from(end) - V::from(start);
    if v.length_squared() < 1e-12 {
        return None;
    }
    let angle = v.y.abs().atan2(v.x.abs());
    if angle <= TOL {
        Some(Horizontal)
    } else if angle >= FRAC_PI_2 - TOL {
        Some(Vertical)
    } else {
        None
    }
}
pub fn relations(entities: &[SketchEntity], index: usize, join: f64) -> Vec<SketchEntityConstraintDef> {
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
            if par <= TOL {
                (0, Parallel, par)
            } else if perp <= TOL {
                (0, Perpendicular, perp)
            } else {
                continue;
            }
        } else if n.kind != Line && o.kind != Line {
            let err = (n.radius - o.radius).abs() / n.radius.max(o.radius);
            if err > 0.01 {
                continue;
            }
            (1, EqualRadius, err)
        } else {
            let (l, c) = if n.kind == Line { (n, o) } else { (o, n) };
            let tangent = |p| {
                let r = V::from_array(p) - V::from(c.center);
                r.length_squared() >= 1e-18 && (angle(dir(l), r) - FRAC_PI_2).abs() <= TOL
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
