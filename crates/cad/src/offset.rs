//! SketchEngine::offset_entities: walk open chains before loops and trim
//! adjacent supports to the intersection nearest the original seam.
use super::{EntityType::*, SketchEntity as Entity};
use glam::DVec2 as V;
use std::f64::consts::TAU;

fn offset(e: &Entity, d: f64) -> Option<Entity> {
    let mut out = e.clone();
    match e.kind {
        Line => {
            let t = V::from(e.p1) - V::from(e.p0);
            let len = t.length();
            if len < 1e-12 {
                return None;
            }
            let delta = d * (t / len).perp();
            out.p0 = (V::from(e.p0) + delta).into();
            out.p1 = (V::from(e.p1) + delta).into();
        }
        Circle | Arc => {
            let r = if e.kind == Circle || e.end_angle >= e.start_angle { e.radius - d } else { e.radius + d };
            if r <= 1e-9 {
                return None;
            }
            out.radius = r;
            if e.kind == Circle {
                out.p0 = e.center;
            } else {
                let at = |angle| (V::from(e.center) + r * V::from_angle(angle)).to_array();
                out.p0 = at(e.start_angle);
                out.p1 = at(e.end_angle);
            }
        }
        _ => return None,
    }
    Some(out)
}

fn intersection(a: &Entity, b: &Entity) -> Option<V> {
    let seed = (V::from(a.p1) + V::from(b.p0)) * 0.5;
    let nearest = |p: V, q: V| if q.distance_squared(seed) < p.distance_squared(seed) { q } else { p };
    let dir = |e: &Entity| V::from(e.p1) - V::from(e.p0);
    if a.kind == Line && b.kind == Line {
        let den = dir(a).perp_dot(dir(b));
        if den.abs() < 1e-12 {
            return None;
        }
        let t = (V::from(b.p0) - V::from(a.p0)).perp_dot(dir(b)) / den;
        return Some(V::from(a.p0) + t * dir(a));
    }
    if a.kind == Line || b.kind == Line {
        let (line, arc) = if a.kind == Line { (a, b) } else { (b, a) };
        let d = dir(line);
        let dd = d.length_squared();
        if dd < 1e-18 || arc.radius <= 0. {
            return None;
        }
        let p = V::from(line.p0);
        let f = p - V::from(arc.center);
        let b = 2. * f.dot(d);
        let disc = b * b - 4. * dd * (f.length_squared() - arc.radius * arc.radius);
        if disc < 0. {
            return None;
        }
        let s = disc.sqrt();
        return Some(nearest(p + ((-b - s) / (2. * dd)) * d, p + ((-b + s) / (2. * dd)) * d));
    }
    let p = V::from(a.center);
    let delta = V::from(b.center) - p;
    let l = delta.length();
    let (r, s) = (a.radius, b.radius);
    if l < 1e-12 || l > r + s || l < (r - s).abs() {
        return None;
    }
    let x = (r * r - s * s + l * l) / (2. * l);
    let y = (r * r - x * x).max(0.).sqrt();
    let u = delta / l;
    let center = p + x * u;
    Some(nearest(center + y * u.perp(), center - y * u.perp()))
}

fn set_end(e: &mut Entity, end: bool, p: V) {
    if end {
        e.p1 = p.into();
    } else {
        e.p0 = p.into();
    }
    if e.kind != Arc {
        return;
    }
    let delta = p - V::from(e.center);
    let mut angle = delta.y.atan2(delta.x);
    let fixed = if end { e.start_angle } else { e.end_angle };
    let sign = if end == (e.end_angle >= e.start_angle) { 1. } else { -1. };
    // For extreme caller-supplied angles repeated addition can stop
    // advancing. Reduce whole turns first in that case.
    if (fixed - angle).abs() > 1024. * TAU {
        angle += ((fixed - angle) / TAU).trunc() * TAU;
    }
    for _ in 0..1026 {
        let sweep = sign * (angle - fixed);
        if sweep < 0. {
            angle += sign * TAU;
        } else if sweep > TAU {
            angle -= sign * TAU;
        } else {
            break;
        }
    }
    if end {
        e.end_angle = angle;
    } else {
        e.start_angle = angle;
    }
}
fn join(a: &mut Entity, b: &mut Entity) {
    if let Some(q) = intersection(a, b) {
        set_end(a, true, q);
        set_end(b, false, q);
    }
}

pub fn offset_entities(src: &[Entity], distance: f64, auto_close: bool) -> Vec<Entity> {
    let tol = if auto_close { 1e-3 } else { 1e-6 };
    let same = |a: [f64; 2], b: [f64; 2]| V::from(a).distance_squared(b.into()) <= tol * tol;
    let mut out = Vec::new();
    let mut open = Vec::new();
    for e in src {
        if matches!(e.kind, Line | Arc) {
            open.push(e);
        } else if let Some(o) = offset(e, distance) {
            out.push(o);
        }
    }
    let mut used = vec![false; open.len()];
    for loops in [false, true] {
        for (seed, first) in open.iter().enumerate() {
            if used[seed] {
                continue;
            }
            let free =
                |p| !open.iter().enumerate().any(|(i, e)| i != seed && !used[i] && (same(p, e.p0) || same(p, e.p1)));
            let reverse = !free(first.p0) && free(first.p1);
            if !loops && !reverse && !free(first.p0) {
                continue;
            }
            let start = if reverse { first.p1 } else { first.p0 };
            let base = out.len();
            let mut next = Some((seed, reverse));
            let mut end = start;
            while let Some((i, backward)) = next {
                used[i] = true;
                let e = open[i];
                end = if backward { e.p0 } else { e.p1 };
                if let Some(mut part) = offset(e, if backward { -distance } else { distance }) {
                    if backward {
                        std::mem::swap(&mut part.p0, &mut part.p1);
                        if part.kind == Arc {
                            std::mem::swap(&mut part.start_angle, &mut part.end_angle);
                        }
                    }
                    if out.len() > base {
                        join(out.last_mut().unwrap(), &mut part);
                    }
                    out.push(part);
                }
                next = open.iter().enumerate().find_map(|(i, e)| {
                    if used[i] {
                        None
                    } else if same(end, e.p0) {
                        Some((i, false))
                    } else if same(end, e.p1) {
                        Some((i, true))
                    } else {
                        None
                    }
                });
            }
            if out.len() > base + 1 && same(start, end) {
                let (first, rest) = out[base..].split_first_mut().unwrap();
                join(rest.last_mut().unwrap(), first);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_auto_close_keeps_a_half_micron_gap_open() {
        let src = [
            Entity { p0: [0., 0.], p1: [10., 0.], ..Default::default() },
            Entity { p0: [10.0005, 0.], p1: [10.0005, 10.], ..Default::default() },
        ];
        let together = offset_entities(&src, 1., true);
        assert_eq!(together[0].p1, [9.0005, 1.]);
        assert_eq!(together[1].p0, together[0].p1);
        let separate = offset_entities(&src, 1., false);
        assert_eq!(separate[0].p1, [10., 1.]);
        assert_eq!(separate[1].p0, [9.0005, 0.]);
    }
    #[test]
    fn reversed_segments_and_circles_keep_the_left_side() {
        let e = |p0, p1| Entity { p0, p1, ..Default::default() };
        let circle = Entity { kind: Circle, center: [4., 7.], radius: 3., ..Default::default() };
        let result = offset_entities(&[e([5., 0.], [5., 4.]), e([0., 0.], [5., 0.]), circle], 1., true);
        assert_eq!(result.len(), 3);
        assert_eq!(result[0].kind, Circle);
        assert_eq!(result[0].radius, 2.);
        assert_eq!(result[1].p0, [6., 4.]);
        assert_eq!(result[1].p1, [6., -1.]);
        assert_eq!(result[2].p0, result[1].p1);
        assert_eq!(result[2].p1, [0., -1.]);
    }

    #[test]
    fn trim_a_line_to_the_nearer_intersection() {
        let mut line = Entity { p0: [-10., 3.], p1: [-5., 3.], ..Default::default() };
        let mut arc = Entity {
            kind: Arc,
            p0: [-5., 0.],
            p1: [5., 0.],
            radius: 5.,
            start_angle: TAU / 2.,
            end_angle: 0.,
            ..Default::default()
        };
        join(&mut line, &mut arc);
        assert_eq!(line.p1, [-4., 3.]);
        assert_eq!(arc.p0, line.p1);
        assert_eq!(arc.start_angle, 3f64.atan2(-4.));
    }
}
