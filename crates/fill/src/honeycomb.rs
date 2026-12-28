//! FillHoneycomb.cpp and the epsilon-gap case of FillBase.cpp::join_close_ends.
use super::*;

// For cut outlines all gaps are at most epsilon. Neither trailing-end
// preference nor the crossing test applies at that distance.
pub(super) fn join_cut_outlines(lines: &mut Vec<Polyline>, eps: f64) {
    let ends: Vec<_> = lines.iter().flat_map(|l| [l.points[0], *l.points.last().unwrap()]).collect();
    let mut gaps = vec![];
    for (i, &a) in ends.iter().enumerate() {
        for (j, &b) in ends.iter().enumerate().skip((i / 2 + 1) * 2) {
            let d = a.distance_to(b);
            if d <= eps {
                gaps.push((d, i, j))
            }
        }
    }
    if gaps.is_empty() {
        return;
    }
    gaps.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
    let mut partner = vec![None; ends.len()];
    let mut parent: Vec<_> = (0..lines.len()).collect();
    fn root(parent: &[usize], mut i: usize) -> usize {
        while parent[i] != i {
            i = parent[i]
        }
        i
    }
    for (_, a, b) in gaps {
        if partner[a].is_some() || partner[b].is_some() {
            continue;
        }
        let (i, j) = (root(&parent, a / 2), root(&parent, b / 2));
        if i != j {
            parent[i] = j;
            partner[a] = Some(b);
            partner[b] = Some(a);
        }
    }
    let mut out = vec![];
    let mut done = vec![false; lines.len()];
    for side in 0..2 {
        for i in 0..lines.len() {
            let mut e = i * 2 + side;
            if done[i] || partner[e].is_some() {
                continue;
            }
            let mut points = vec![];
            loop {
                done[e / 2] = true;
                let line = &mut lines[e / 2];
                if e % 2 == 1 {
                    line.reverse()
                }
                let skip = usize::from(points.last() == line.points.first());
                points.extend_from_slice(&line.points[skip..]);
                let Some(next) = partner[e ^ 1] else { break };
                e = next;
            }
            out.push(Polyline::new(points));
        }
    }
    *lines = out;
}
impl Fill {
    /// Anchor-free honeycomb. The object box center shifts the world grid.
    pub fn honeycomb_unanchored(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        angle: f32,
        layer: usize,
        origin: Point,
    ) -> Vec<Polyline> {
        let min = self.scale.scaled(self.spacing) * params.multiline as Coord;
        let distance = (min as f32 / params.density) as Coord;
        if params.density <= 0. || distance <= 0 {
            return vec![];
        }
        let sqrt3 = 3f64.sqrt();
        let side = (distance as f64 / (sqrt3 / 2.)) as Coord;
        let short = (distance as f64 * sqrt3 / 3.) as Coord;
        let dx = min / 2;
        let dy = (dx as f64 * sqrt3 / 3.) as Coord;
        let center = Point::new(distance, side);
        let angle = (angle + std::f32::consts::FRAC_PI_3 * (layer % 3) as f32 + std::f32::consts::FRAC_PI_2) as f64;
        let mut out = vec![];
        for mut region in self.regions(surface) {
            region.translate(-origin);
            let mut poly = region.extents().polygon();
            poly.rotate(angle, center);
            let bbox = BoundingBox::from_points(&poly.points, true);
            let mut x = align_to_grid(bbox.min.x, 2 * distance, 0);
            let y0 = align_to_grid(bbox.min.y, 3 * side, 0);
            let mut lines = vec![];
            while x <= bbox.max.x {
                let mut pts = vec![];
                let (mut a, mut b) = (x + dx, x + distance - dx);
                for _ in 0..2 {
                    pts.reverse();
                    let mut y = y0;
                    while y <= bbox.max.y {
                        pts.extend([
                            Point::new(b, y + dy),
                            Point::new(a, y + short - dy),
                            Point::new(a, y + short + side + dy),
                            Point::new(b, y + 2 * short + side - dy),
                            Point::new(b, y + 2 * short + 2 * side + dy),
                        ]);
                        y += 2 * (short + side);
                    }
                    (a, b) = (b + distance, a + distance);
                    x += distance;
                }
                let mut p = Polyline::new(pts);
                p.rotate(-angle, center);
                smooth_corners(
                    &mut p.points,
                    false,
                    params.smooth_factor,
                    self.scale.scale(params.resolution.max(0.005)),
                    0.,
                    |_, _| true,
                );
                lines.push(p);
            }
            multiline_fill(&mut lines, params.multiline, self.spacing as f32, self.scale);
            let mut cut = intersection_pl(&lines, &region);
            if params.multiline > 1 {
                join_cut_outlines(&mut cut, self.scale.scaled_epsilon())
            }
            if cut.len() > 1 {
                cut = chain_polylines(cut, None, self.scale)
            }
            for l in &mut cut {
                l.translate(origin)
            }
            out.extend(cut);
        }
        out
    }
}
