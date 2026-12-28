//! WipeTowerWriter::extrude_arc_explicit and the fitted wall traversal.
use super::*;
impl Writer {
    pub(super) fn fitted_wall(
        &mut self,
        paths: &mut [Vec<Point>],
        speed: f32,
        c: &DynamicConfig,
        tool: usize,
        s: Scale,
    ) {
        let xy = |p: Point| [s.unscaled_f32(p.x), s.unscaled_f32(p.y)];
        let mut segments = vec![];
        for points in paths {
            for fit in arc_fitting_and_simplify(points, s.scale(0.1), s) {
                if let Some(arc) = fit.arc {
                    segments.push((xy(points[fit.start]), xy(points[fit.end]), Some(arc)));
                } else {
                    for line in points[fit.start..=fit.end].windows(2) {
                        segments.push((xy(line[0]), xy(line[1]), None));
                    }
                }
            }
        }
        let sq = |q: Pos| (q[0] - self.pos[0]).powi(2) + (q[1] - self.pos[1]).powi(2);
        let Some((i, _)) = segments.iter().enumerate().min_by(|(_, a), (_, b)| sq(a.0).total_cmp(&sq(b.0))) else {
            return;
        };
        self.movement(segments[i].0, 0., false);
        for &(a, b, arc) in segments[i..].iter().chain(&segments[..i]) {
            if distance(a, self.pos) as f64 > EPSILON {
                let retract = float(c, "retraction_length", tool);
                let rate = float(c, "retraction_speed", tool) * 60.;
                self.load(-retract, rate);
                self.movement(a, 600., false);
                self.load(retract, rate);
            }
            if let Some(arc) = arc { self.arc(arc, speed, s) } else { self.movement(b, speed, true) }
        }
    }
    fn arc(&mut self, arc: ArcSegment, mut speed: f32, s: Scale) {
        let end = [s.unscaled(arc.end.x) as f32, s.unscaled(arc.end.y) as f32];
        let len = arc.length as f32 * s.factor() as f32;
        let e = len * self.flow;
        let origin = self.rot.apply(self.pos);
        let to = self.rot.apply(end);
        let xy = |p: Point| self.rot.apply([s.unscaled_f32(p.x), s.unscaled_f32(p.y)]);
        let center = xy(arc.circle.center);
        let r = &mut self.result;
        let width = e * self.area / (len * r.layer_height) + r.layer_height * EDGE;
        let tool = r.new_tool;
        if r.extrusions.last().is_none_or(|x| x.pos != origin) {
            r.extrusions.push(Extrusion { pos: origin, width: 0., tool });
        }
        for j in 0..20 {
            let mut angle = (arc.polar_start + (j as f32 / 20.) as f64 * arc.angle) as f32;
            if angle as f64 > 2. * PI {
                angle = (angle as f64 - 2. * PI) as f32;
            } else if angle < 0. {
                angle = (angle as f64 + 2. * PI) as f32;
            }
            let coord = |v: f32| (arc.circle.radius * v as f64).round() as i64;
            let p = arc.circle.center + Point::new(coord(angle.cos()), coord(angle.sin()));
            r.extrusions.push(Extrusion { pos: xy(p), width, tool });
        }
        r.extrusions.push(Extrusion { pos: to, width, tool });
        let g = &mut r.gcode;
        self.acceleration.emit(g, false);
        write!(
            g,
            "G{} X{:.3} Y{:.3} I{:.3} J{:.3} E{e:.4}",
            if arc.ccw { 3 } else { 2 },
            to[0],
            to[1],
            center[0] - origin[0],
            center[1] - origin[1]
        )
        .unwrap();
        if speed != 0. && speed != self.feed {
            speed /= 1f32.max(e / (len / speed * 60.) / self.speed_limit);
            write!(g, " F{}", (speed + 0.5).floor() as i32).unwrap();
            self.feed = speed;
        }
        g.push('\n');
        self.pos = end;
        r.elapsed += len / self.feed * 60.;
    }
}
