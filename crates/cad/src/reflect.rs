//! SketchEngine::mirror_entities. Reflection changes handedness, so a
//! connected chain must also be walked in reverse.
use super::{EntityType::*, SketchEntity};
use glam::DVec2 as V;
use std::f64::consts::TAU;

pub fn mirror_entities(mut entities: Vec<SketchEntity>, a: [f64; 2], b: [f64; 2]) -> Vec<SketchEntity> {
    let a = V::from(a);
    let d = V::from(b) - a;
    let length = d.length();
    if length < 1e-12 {
        return entities;
    }
    let dir = d / length;
    let reflect = |p: [f64; 2]| {
        let v = V::from(p) - a;
        (a + 2. * v.dot(dir) * dir - v).to_array()
    };
    entities.reverse();
    for e in &mut entities {
        match e.kind {
            Point => e.p0 = reflect(e.p0),
            Circle => {
                e.center = reflect(e.center);
                e.p0 = e.center;
            }
            Line | BSpline => {
                (e.p0, e.p1) = (reflect(e.p1), reflect(e.p0));
                if e.kind == BSpline {
                    e.ctrl.reverse();
                    for p in &mut e.ctrl {
                        *p = reflect(*p);
                    }
                }
            }
            Arc => {
                let old = e.end_angle - e.start_angle;
                e.center = reflect(e.center);
                (e.p0, e.p1) = (reflect(e.p1), reflect(e.p0));
                let angle = |p: [f64; 2]| (p[1] - e.center[1]).atan2(p[0] - e.center[0]);
                e.end_angle = angle(e.p1);
                let mut sweep = angle(e.p0) - e.end_angle;
                if sweep <= -TAU {
                    sweep += TAU;
                }
                if sweep >= TAU {
                    sweep -= TAU;
                }
                if old * sweep > 0. {
                    sweep -= TAU.copysign(sweep);
                }
                e.start_angle = e.end_angle + sweep;
            }
            Ellipse | EllipseArc => {
                let axis = V::from(e.center) + V::from_angle(e.rotation);
                e.center = reflect(e.center);
                let unit = V::from(reflect(axis.to_array())) - V::from(e.center);
                e.rotation = unit.y.atan2(unit.x);
                if e.kind == Ellipse {
                    e.p0 = e.center;
                    continue;
                }
                (e.p0, e.p1) = (reflect(e.p1), reflect(e.p0));
                let (s, c) = e.rotation.sin_cos();
                let angle = |p: [f64; 2]| {
                    let v = V::from(p) - V::from(e.center);
                    let x = (v.x * c + v.y * s) / e.radius.max(1e-9);
                    let y = (-v.x * s + v.y * c) / e.rminor.max(1e-9);
                    y.atan2(x)
                };
                e.start_angle = angle(e.p0);
                e.end_angle = angle(e.p1);
                while e.start_angle >= e.end_angle {
                    e.start_angle -= TAU;
                }
            }
        }
    }
    entities
}
