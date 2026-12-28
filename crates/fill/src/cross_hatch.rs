//! FillCrossHatch.cpp
use super::*;

fn layers(mut z: f64, ratio: f64, grid: f64, size: Point) -> Vec<Polyline> {
    let trans = grid * 0.4;
    let repeat = grid * ratio;
    z += repeat / 2. + trans;
    let period = trans + repeat;
    let transition = z - (z / period).floor() * period - repeat;
    let phase = (z % (period * 2.) - (period - 1.)) as i32;
    let mut swap = phase <= 0;
    let progress = (transition % trans) / trans;
    let progress = if progress < 0.5 {
        (progress + 0.1) * 2.
    } else {
        swap = !swap;
        (1.1 - progress) * 2.
    };
    let (w, h) = if swap { (size.y as f64, size.x as f64) } else { (size.x as f64, size.y as f64) };
    let mut lines = vec![];
    if transition < 0. {
        for i in 0..(h / grid + 1.) as usize {
            let y = grid * i as f64;
            lines.push(Polyline::new(vec![Point::rounded(0., y), Point::rounded(w, y)]));
        }
    } else {
        let period = grid * 2.;
        let off = progress / 8. * period;
        let cycle = [
            Point::rounded(0.25 * period - off, off),
            Point::rounded(0.25 * period + off, off),
            Point::rounded(0.75 * period - off, -off),
            Point::rounded(0.75 * period + off, -off),
        ];
        let mut row = vec![];
        for i in 0..(w / period + 2.) as usize {
            let shift = Point::rounded(i as f64 * period, 0.);
            row.extend(cycle.map(|p| p + shift));
        }
        for half in [0., 0.5] {
            for i in 0..(h / period + 2.) as usize {
                let shift = Point::rounded(-half * period, (i as f64 + half) * period);
                lines.push(Polyline::new(row.iter().map(|&p| p + shift).collect()))
            }
        }
    }
    if swap {
        for l in &mut lines {
            for p in &mut l.points {
                std::mem::swap(&mut p.x, &mut p.y)
            }
        }
    }
    lines
}

impl Fill {
    pub fn cross_hatch_unanchored(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        angle: f32,
        z: f64,
        origin: Point,
    ) -> Vec<Polyline> {
        let density = (params.density / params.multiline as f32) as f64;
        if density <= 0. {
            return vec![];
        }
        let mut d = (self.scale.scale(self.spacing) / density) as Coord;
        if (params.density as f64) < 0.999 {
            d = (d as f64 * 1.08) as Coord
        }
        if d <= 0 {
            return vec![];
        }
        let repeat =
            if (params.density as f64) < 0.3 { (1. - (-5. * params.density).exp() as f64).clamp(0.2, 1.) } else { 1. };
        let angle = angle as f64;
        let mut out = vec![];
        for mut region in self.regions(surface) {
            region.translate(-origin);
            if angle.abs() >= EPSILON {
                region.rotate(-angle, Point::new(0, 0))
            }
            let mut bb = region.extents();
            bb.merge(Point::new(align_to_grid(bb.min.x, d * 4, 0), align_to_grid(bb.min.y, d * 4, 0)));
            let mut paths = layers(self.scale.scale(z), repeat, d as f64, bb.size());
            for p in &mut paths {
                p.translate(bb.min);
                smooth_corners(
                    &mut p.points,
                    false,
                    params.smooth_factor,
                    self.scale.scale(params.resolution.max(0.005)),
                    0.,
                    |_, _| true,
                );
            }
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, self.scale);
            let mut paths = intersection_pl(&paths, &region);
            if params.multiline > 1 {
                join_close_ends(&mut paths, self.scale.scaled_epsilon(), true, self.scale)
            }
            paths.retain(|l| l.length() >= self.scale.scale(0.8 * self.spacing));
            if paths.len() > 1 {
                paths = chain_polylines(paths, None, self.scale)
            }
            for mut p in paths {
                if angle.abs() >= EPSILON {
                    p.rotate(angle, Point::new(0, 0))
                }
                p.translate(origin);
                out.push(p)
            }
        }
        out
    }
}
