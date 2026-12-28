//! FillLine.cpp. Odd strokes lean in opposite directions at the two ends.
use super::*;
impl Fill {
    pub fn line(
        &mut self,
        surface: &ExPolygon,
        params: FillParams,
        angle: f32,
        layer: usize,
        reference: Point,
    ) -> Vec<Polyline> {
        let half_pi = std::f32::consts::FRAC_PI_2;
        let angle = (angle + if layer % 2 == 1 { half_pi } else { 0. } + half_pi) as f64;
        let origin = Point::new(0, 0);
        let mut out: Vec<Polyline> = vec![];
        for mut region in self.regions(surface) {
            region.rotate(-angle, origin);
            let min = self.scale.scaled(self.spacing);
            if min <= 0 || params.density <= 0. {
                continue;
            }
            let mut step = (min as f64 / params.density as f64) as Coord;
            let diagonal = 2 * step;
            let oscillation = step - min;
            let mut bbox = region.extents();
            if params.density > 0.9999 && !params.dont_adjust {
                step = adjust_solid_spacing(bbox.size().x, step);
                self.spacing = self.scale.unscaled(step);
            } else {
                let base = reference.rotated(-angle);
                bbox.merge(Point::new(
                    align_to_grid(bbox.min.x, step, base.x),
                    align_to_grid(bbox.min.y, step, base.y),
                ));
            }
            let mut lines = vec![];
            let xmax = (bbox.max.x as f64 + self.scale.scaled_epsilon()) as Coord;
            for x in (bbox.min.x..=xmax).step_by(step as usize) {
                let d = if lines.len() % 2 == 1 { oscillation } else { 0 };
                lines.push(Polyline::new(vec![Point::new(x - d, bbox.min.y), Point::new(x + d, bbox.max.y)]));
            }
            let mut paths = intersection_pl(&lines, &offset(&region, self.scale.scale(0.02) as f32, Join::MITER));
            let extra = (min as f32 * 0.3 + 0.5).floor() as Coord;
            for p in &mut paths {
                let j = p.points.len() - 1;
                let (a, b) = if p.points[0].y > p.points[j].y { (j, 0) } else { (0, j) };
                p.points[a].y -= extra;
                p.points[b].y += extra;
            }
            if paths.is_empty() {
                continue;
            }
            let expanded = offset_ex(&region, (min / 2) as f32, Join::MITER);
            let first = out.len();
            let tol = (10. * self.scale.scaled_epsilon()) as Coord;
            for p in chain_polylines(paths, None, self.scale) {
                if out.len() > first {
                    let prev = &mut out.last_mut().unwrap().points;
                    let a = *prev.last().unwrap();
                    let b = p.points[0];
                    let d = a - b;
                    if (step - oscillation - tol..=step + oscillation + tol).contains(&d.x.abs())
                        && d.y.abs() <= diagonal
                        && expanded.first().is_some_and(|r| {
                            r.extents().overlap(BoundingBox::from_points(&[a, b], true))
                                && diff_pl(&Polyline::new(vec![a, b]), r).is_empty()
                        })
                    {
                        prev.extend(p.points);
                        continue;
                    }
                }
                out.push(p);
            }
            for p in &mut out[first..] {
                p.rotate(angle, origin)
            }
        }
        out
    }
}
