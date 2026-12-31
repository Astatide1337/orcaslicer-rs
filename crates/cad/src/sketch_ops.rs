//! SketchEngine's edit operations: trim, extend, fillet, chamfer, move, turn,
//! scale and array.
use super::{EntityType::*, SketchEntity as Entity};
use glam::DVec2 as V;
use std::f64::consts::{PI, TAU};

fn polar(angle: f64) -> V {
    V::from_angle(angle)
}

fn sync_ends(e: &mut Entity) {
    let at = |t: f64| (V::from(e.center) + e.radius * polar(t)).to_array();
    (e.p0, e.p1) = (at(e.start_angle), at(e.end_angle));
}

/// Whether the direction `phi` lies on an arc.
fn in_sweep(e: &Entity, phi: f64) -> bool {
    let sweep = e.end_angle - e.start_angle;
    let delta = if sweep >= 0. { (phi - e.start_angle).rem_euclid(TAU) } else { (e.start_angle - phi).rem_euclid(TAU) };
    delta <= sweep.abs() + 1e-9 || delta >= TAU - 1e-9
}

/// The places along the endless line `a + t·dir` where `other` crosses it.
fn line_hits(a: V, dir: V, other: &Entity) -> Vec<f64> {
    let length = dir.length_squared();
    if length < 1e-18 {
        return vec![];
    }
    match other.kind {
        Line => {
            let b = V::from(other.p1) - V::from(other.p0);
            let cross = dir.perp_dot(b);
            if cross.abs() < 1e-12 {
                return vec![];
            }
            let to = V::from(other.p0) - a;
            let u = to.perp_dot(dir) / cross;
            if !(-1e-9..=1. + 1e-9).contains(&u) { vec![] } else { vec![to.perp_dot(b) / cross] }
        }
        Circle | Arc => {
            let f = a - V::from(other.center);
            let b = 2. * dir.dot(f);
            let disc = b * b - 4. * length * (f.length_squared() - other.radius * other.radius);
            if disc < -1e-12 {
                return vec![];
            }
            let root = disc.max(0.).sqrt();
            [(-b - root) / (2. * length), (-b + root) / (2. * length)]
                .into_iter()
                .filter(|&t| other.kind == Circle || in_sweep(other, (a + t * dir - V::from(other.center)).to_angle()))
                .collect()
        }
        _ => vec![],
    }
}

/// The directions from the centre of a circle in which `other` crosses it.
fn circle_hits(center: V, radius: f64, other: &Entity) -> Vec<f64> {
    if radius < 1e-12 {
        return vec![];
    }
    let points: Vec<V> = match other.kind {
        Line => {
            let (a, dir) = (V::from(other.p0), V::from(other.p1) - V::from(other.p0));
            let circle = Entity { kind: Circle, center: center.to_array(), radius, ..Default::default() };
            line_hits(a, dir, &circle)
                .into_iter()
                .filter(|t| (-1e-9..=1. + 1e-9).contains(t))
                .map(|t| a + t * dir)
                .collect()
        }
        Circle | Arc => {
            let delta = V::from(other.center) - center;
            let (l, s) = (delta.length(), other.radius);
            if l < 1e-12 || l > radius + s + 1e-9 || l < (radius - s).abs() - 1e-9 {
                return vec![];
            }
            let x = (radius * radius - s * s + l * l) / (2. * l);
            let y = (radius * radius - x * x).max(0.).sqrt();
            let u = delta / l;
            [center + x * u + y * u.perp(), center + x * u - y * u.perp()]
                .into_iter()
                .filter(|&p| other.kind == Circle || in_sweep(other, (p - V::from(other.center)).to_angle()))
                .collect()
        }
        _ => vec![],
    };
    points.into_iter().map(|p| (p - center).to_angle()).collect()
}

/// Cuts away the part under `pick`, up to where the others cross. False when
/// there is nothing to cut.
pub fn trim_entity(e: &mut Entity, others: &[Entity], pick: [f64; 2]) -> bool {
    let pick = V::from(pick);
    match e.kind {
        Arc => {
            let sweep = e.end_angle - e.start_angle;
            if sweep.abs() < 1e-12 {
                return false;
            }
            let turn = TAU / sweep.abs();
            let part = |phi: f64| {
                let mut u = (phi - e.start_angle) / sweep;
                while u < -1e-9 {
                    u += turn;
                }
                u
            };
            let at = part((pick - V::from(e.center)).to_angle()).clamp(0., 1.);
            let cuts: Vec<f64> = others
                .iter()
                .flat_map(|o| circle_hits(e.center.into(), e.radius, o))
                .map(part)
                .filter(|&u| u > 1e-9 && u < 1. - 1e-9)
                .collect();
            if at <= 0.5 {
                let Some(cut) = cuts.into_iter().filter(|&u| u > at + 1e-9).min_by(f64::total_cmp) else {
                    return false;
                };
                e.start_angle += cut * sweep;
            } else {
                let Some(cut) = cuts.into_iter().filter(|&u| u < at - 1e-9).max_by(f64::total_cmp) else {
                    return false;
                };
                e.end_angle = e.start_angle + cut * sweep;
            }
            sync_ends(e);
            true
        }
        // A circle opens into the arc that leaves out the picked gap.
        Circle => {
            let mut angles: Vec<f64> = others
                .iter()
                .flat_map(|o| circle_hits(e.center.into(), e.radius, o))
                .map(|a| a.rem_euclid(TAU))
                .collect();
            angles.sort_by(f64::total_cmp);
            angles.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
            if angles.len() < 2 {
                return false;
            }
            let at = (pick - V::from(e.center)).to_angle().rem_euclid(TAU);
            let i = angles.iter().rposition(|&a| a <= at).unwrap_or(angles.len() - 1);
            let low = angles[i];
            let high = angles.get(i + 1).copied().unwrap_or(angles[0] + TAU);
            e.kind = Arc;
            (e.start_angle, e.end_angle) = (high, low + TAU);
            sync_ends(e);
            true
        }
        Line => {
            let a = V::from(e.p0);
            let dir = V::from(e.p1) - a;
            if dir.length_squared() < 1e-18 {
                return false;
            }
            let at = ((pick - a).dot(dir) / dir.length_squared()).clamp(0., 1.);
            let cuts: Vec<f64> =
                others.iter().flat_map(|o| line_hits(a, dir, o)).filter(|&t| t > 1e-9 && t < 1. - 1e-9).collect();
            if at <= 0.5 {
                let Some(cut) = cuts.into_iter().filter(|&t| t > at + 1e-9).min_by(f64::total_cmp) else {
                    return false;
                };
                e.p0 = (a + cut * dir).to_array();
            } else {
                let Some(cut) = cuts.into_iter().filter(|&t| t < at - 1e-9).max_by(f64::total_cmp) else {
                    return false;
                };
                e.p1 = (a + cut * dir).to_array();
            }
            true
        }
        _ => false,
    }
}

/// Grows the end nearer to `pick` out to the first of the others.
pub fn extend_entity(e: &mut Entity, others: &[Entity], pick: [f64; 2]) -> bool {
    let pick = V::from(pick);
    match e.kind {
        Arc => {
            let sweep = e.end_angle - e.start_angle;
            let size = sweep.abs();
            let room = TAU - size;
            if size < 1e-12 || room <= 1e-9 {
                return false;
            }
            let sign = sweep.signum();
            let at = (sign * ((pick - V::from(e.center)).to_angle() - e.start_angle)).rem_euclid(TAU) / size;
            let end = at > 0.5;
            let best = others
                .iter()
                .flat_map(|o| circle_hits(e.center.into(), e.radius, o))
                .map(|phi| {
                    let advance = if end { phi - e.end_angle } else { e.start_angle - phi };
                    (sign * advance).rem_euclid(TAU)
                })
                .filter(|&a| a > 1e-9 && a <= room + 1e-9)
                .min_by(f64::total_cmp);
            let Some(best) = best else { return false };
            if end {
                e.end_angle += sign * best;
            } else {
                e.start_angle -= sign * best;
            }
            sync_ends(e);
            true
        }
        Line => {
            let a = V::from(e.p0);
            let dir = V::from(e.p1) - a;
            if dir.length_squared() < 1e-18 {
                return false;
            }
            let hits = others.iter().flat_map(|o| line_hits(a, dir, o));
            if (pick - a).dot(dir) / dir.length_squared() > 0.5 {
                let Some(t) = hits.filter(|&t| t > 1. + 1e-9).min_by(f64::total_cmp) else { return false };
                e.p1 = (a + t * dir).to_array();
            } else {
                let Some(t) = hits.filter(|&t| t < -1e-9).max_by(f64::total_cmp) else { return false };
                e.p0 = (a + t * dir).to_array();
            }
            true
        }
        _ => false,
    }
}

/// The corner two lines make: the point, the unit ways along each to its far end,
/// and which end of each is at the corner.
pub fn corner_of(a: &Entity, b: &Entity) -> Option<(V, [V; 2], [bool; 2])> {
    if a.kind != Line || b.kind != Line {
        return None;
    }
    let (da, db) = (V::from(a.p1) - V::from(a.p0), V::from(b.p1) - V::from(b.p0));
    let cross = da.perp_dot(db);
    if cross.abs() < 1e-12 {
        return None;
    }
    let corner = V::from(a.p0) + (V::from(b.p0) - V::from(a.p0)).perp_dot(db) / cross * da;
    let mut far = [V::ZERO; 2];
    let mut at_start = [false; 2];
    for (i, e) in [a, b].into_iter().enumerate() {
        let (p0, p1) = (V::from(e.p0), V::from(e.p1));
        at_start[i] = p0.distance(corner) <= p1.distance(corner);
        far[i] = ((if at_start[i] { p1 } else { p0 }) - corner).try_normalize()?;
    }
    Some((corner, far, at_start))
}

/// Cuts both lines back by `back` from their corner; `None` when that overruns one.
fn cut_back(a: &Entity, b: &Entity, back: f64) -> Option<(Entity, Entity, V, V)> {
    let (corner, far, at_start) = corner_of(a, b)?;
    let mut out = [a.clone(), b.clone()];
    let mut ends = [V::ZERO; 2];
    for i in 0..2 {
        let kept = V::from(if at_start[i] { out[i].p1 } else { out[i].p0 });
        if back > kept.distance(corner) {
            return None;
        }
        ends[i] = corner + back * far[i];
        if at_start[i] {
            out[i].p0 = ends[i].to_array();
        } else {
            out[i].p1 = ends[i].to_array();
        }
    }
    let [a, b] = out;
    Some((a, b, ends[0], ends[1]))
}

/// The two lines cut back and the arc that rounds their corner.
pub fn fillet_lines(a: &Entity, b: &Entity, r: f64) -> Option<[Entity; 3]> {
    let (corner, [ua, ub], _) = corner_of(a, b)?;
    let theta = ua.dot(ub).clamp(-1., 1.).acos();
    if r <= 1e-9 || !(1e-6..=PI - 1e-6).contains(&theta) {
        return None;
    }
    let (a, b, from, to) = cut_back(a, b, r / (theta / 2.).tan())?;
    let center = corner + r / (theta / 2.).sin() * (ua + ub).try_normalize()?;
    let start = (from - center).to_angle();
    let sweep = (from - center).angle_to(to - center);
    let mut arc = Entity {
        kind: Arc,
        center: center.to_array(),
        radius: r,
        start_angle: start,
        end_angle: start + sweep,
        ..Default::default()
    };
    sync_ends(&mut arc);
    Some([a, b, arc])
}

/// The two lines cut back and the line across their corner.
pub fn chamfer_lines(a: &Entity, b: &Entity, d: f64) -> Option<[Entity; 3]> {
    let (_, [ua, ub], _) = corner_of(a, b)?;
    let turn = ua.dot(ub);
    if d <= 1e-9 || !(-1. + 1e-9..=1. - 1e-9).contains(&turn) {
        return None;
    }
    let (a, b, from, to) = cut_back(a, b, d)?;
    Some([a, b, Entity { kind: Line, p0: from.to_array(), p1: to.to_array(), ..Default::default() }])
}

/// Scales and turns about `pivot`, then moves by `shift`.
pub fn transform_entities(src: &[Entity], shift: [f64; 2], angle: f64, scale: f64, pivot: [f64; 2]) -> Vec<Entity> {
    let pivot = V::from(pivot);
    let turn = angle + if scale < 0. { PI } else { 0. };
    let at = |p: [f64; 2]| (pivot + polar(angle).rotate(scale * (V::from(p) - pivot)) + V::from(shift)).to_array();
    src.iter()
        .map(|e| {
            let mut m = e.clone();
            match e.kind {
                Line => (m.p0, m.p1) = (at(e.p0), at(e.p1)),
                Point => m.p0 = at(e.p0),
                Circle | Ellipse => {
                    (m.center, m.radius, m.rminor) = (at(e.center), e.radius * scale.abs(), e.rminor * scale.abs());
                    m.p0 = m.center;
                    m.rotation += turn;
                }
                Arc => {
                    (m.center, m.radius) = (at(e.center), e.radius * scale.abs());
                    m.start_angle += turn;
                    m.end_angle += turn;
                    sync_ends(&mut m);
                }
                EllipseArc => {
                    (m.center, m.radius, m.rminor) = (at(e.center), e.radius * scale.abs(), e.rminor * scale.abs());
                    m.rotation += turn;
                    (m.p0, m.p1) = (at(e.p0), at(e.p1));
                }
                BSpline => {
                    m.ctrl = e.ctrl.iter().map(|&p| at(p)).collect();
                    (m.p0, m.p1) = (at(e.p0), at(e.p1));
                }
            }
            m
        })
        .collect()
}

/// The copies of a row or a ring; the original counts as the first.
pub fn array_entities(src: &[Entity], count: usize, step: [f64; 2], angle: f64, pivot: [f64; 2]) -> Vec<Entity> {
    (1..count)
        .flat_map(|i| {
            let i = i as f64;
            transform_entities(src, [step[0] * i, step[1] * i], angle * i, 1., pivot)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(p0: [f64; 2], p1: [f64; 2]) -> Entity {
        Entity { p0, p1, ..Default::default() }
    }
    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        V::from(a).distance(b.into()) < 1e-9
    }

    #[test]
    fn trim_cuts_to_the_crossing_and_extend_grows_to_it() {
        let cross = [line([6., -5.], [6., 5.])];
        let mut e = line([0., 0.], [10., 0.]);
        assert!(trim_entity(&mut e, &cross, [8., 0.]));
        assert!(near(e.p1, [6., 0.]) && near(e.p0, [0., 0.]));
        let mut e = line([0., 0.], [4., 0.]);
        assert!(extend_entity(&mut e, &cross, [3., 0.]));
        assert!(near(e.p1, [6., 0.]));
        assert!(!trim_entity(&mut e, &[], [3., 0.]));
        // A circle opens where it is picked.
        let mut c = Entity { kind: Circle, radius: 5., ..Default::default() };
        assert!(trim_entity(&mut c, &[line([0., -9.], [0., 9.])], [5., 0.]));
        assert_eq!(c.kind, Arc);
        assert!(near(c.p0, [0., 5.]) && near(c.p1, [0., -5.]) && (c.end_angle - c.start_angle - PI).abs() < 1e-9);
        assert!(extend_entity(&mut c, &[line([0., 0.], [9., 0.])], [0., -5.]));
        assert!(near(c.p1, [5., 0.]));
    }

    #[test]
    fn a_corner_is_rounded_or_bevelled() {
        let (a, b) = (line([0., 0.], [10., 0.]), line([0., 0.], [0., 10.]));
        let [c, d, arc] = fillet_lines(&a, &b, 2.).unwrap();
        assert!(near(c.p0, [2., 0.]) && near(d.p0, [0., 2.]) && near(arc.center, [2., 2.]));
        assert!(near(arc.p0, [2., 0.]) && near(arc.p1, [0., 2.]));
        assert!((arc.end_angle - arc.start_angle + PI / 2.).abs() < 1e-9);
        let [_, _, seg] = chamfer_lines(&a, &b, 3.).unwrap();
        assert!(near(seg.p0, [3., 0.]) && near(seg.p1, [0., 3.]));
        assert!(fillet_lines(&a, &b, 20.).is_none());
        assert!(fillet_lines(&a, &line([0., 1.], [10., 1.]), 1.).is_none());
    }

    #[test]
    fn moved_turned_scaled_and_repeated() {
        let src = [line([1., 0.], [2., 0.])];
        let at = |v: Vec<Entity>| v[0].p1;
        assert!(near(at(transform_entities(&src, [3., 4.], 0., 1., [0., 0.])), [5., 4.]));
        assert!(near(at(transform_entities(&src, [0., 0.], PI / 2., 1., [0., 0.])), [0., 2.]));
        assert!(near(at(transform_entities(&src, [0., 0.], 0., 3., [1., 0.])), [4., 0.]));
        let row = array_entities(&src, 3, [0., 5.], 0., [0., 0.]);
        assert!(row.len() == 2 && near(row[1].p1, [2., 10.]));
        let ring = array_entities(&src, 4, [0., 0.], TAU / 4., [0., 0.]);
        assert!(ring.len() == 3 && near(ring[1].p1, [-2., 0.]));
    }
}
