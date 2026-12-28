//! Gap selection and travel-aware placement for fixed-order fills.
use super::*;
use orca_config::enums::GapFillTarget;
use orca_toolpath::ExtrusionEntity;
use rayon::prelude::*;

#[derive(Debug)]
pub enum GapFillError {
    Flow(FlowError),
    Geometry(orca_voronoi::BvError),
}
impl From<FlowError> for GapFillError {
    fn from(e: FlowError) -> Self {
        Self::Flow(e)
    }
}

pub struct GapFill<'a> {
    pub target: GapFillTarget,
    pub internal_solid: bool,
    pub no_overlap: &'a [ExPolygon],
    pub filter_length: f64,
    pub density: f32,
    pub role: ExtrusionRole,
    pub flow: Flow,
}
impl Fill {
    /// Geometry provides one medial axis per simplified gap polygon, in scaled units.
    pub fn fill_gaps(&self, out: &mut ExtrusionEntityCollection, g: GapFill<'_>) -> Result<(), GapFillError> {
        if g.target == GapFillTarget::Nowhere
            || g.internal_solid && g.target != GapFillTarget::Everywhere
            || g.density < 1.
            || g.role.is_bridge()
        {
            return Ok(());
        }
        let mut covered = vec![];
        for e in &out.entities {
            covered.extend(e.covered(true, 10., self.scale)?)
        }
        let areas = intersection_ex(&union_ex(&diff_ex(g.no_overlap, &union_ex(&covered))), g.no_overlap);
        let spacing = g.flow.scaled_spacing(self.scale) as f64;
        let min = 0.2 * spacing * (1. - 0.4);
        let max = 2. * spacing;
        let mut gaps = diff_ex(
            &opening_ex(&areas, (min / 2.) as f32, Join::MITER),
            &offset2_ex(&areas, -((max / 2.) as f32), (max / 2. + 10.) as f32, Join::MITER),
        );

        // Skeletons are independent. Consume the results in travel order so
        // that ties, the first error and the final extrusion order stay stable.
        let skeleton = |gap: &mut ExPolygon| {
            gap.douglas_peucker(self.scale.scale(RESOLUTION) * 0.1);
            gap.medial_axis(min, max, self.scale).map_err(GapFillError::Geometry)
        };
        let mut lines = if gaps.len() == 1 {
            skeleton(&mut gaps[0])?
        } else {
            let points: Vec<_> = gaps.iter().map(|p| p.contour.points[0]).collect();
            let mut paths: Vec<_> = gaps.par_iter_mut().map(|p| Some(skeleton(p))).collect();
            let mut lines = vec![];
            for i in chain_points(&points, None) {
                lines.extend(paths[i].take().unwrap()?);
            }
            lines
        };
        lines.retain(|p| p.path.length() >= self.scale.scale(g.filter_length));
        if !out.no_sort || out.entities.is_empty() {
            out.entities.extend(variable_width(&lines, ExtrusionRole::GapFill, g.flow, self.scale)?);
            return Ok(());
        }
        if lines.is_empty() {
            return Ok(());
        }
        let order = placement(&lines, &out.entities, spacing);
        for item in &order {
            if let Some(i) = item.gap
                && item.reversed
            {
                lines[i].reverse();
            }
        }
        let mut paths = lines
            .iter()
            .map(|line| variable_width(std::slice::from_ref(line), ExtrusionRole::GapFill, g.flow, self.scale))
            .collect::<Result<Vec<_>, _>>()?;
        let mut current = std::mem::take(&mut out.entities).into_iter();
        for item in order {
            if let Some(i) = item.gap {
                out.entities.append(&mut paths[i])
            } else {
                out.entities.push(current.next().unwrap())
            }
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Item {
    a: Point,
    b: Point,
    gap: Option<usize>,
    reversed: bool,
}
fn nearest(line: &ThickPolyline, p: Point) -> Point {
    *line.path.points.iter().min_by_key(|&&q| q.distance_to(p).to_bits()).unwrap()
}
fn placement(gaps: &[ThickPolyline], entities: &[ExtrusionEntity], spacing: f64) -> Vec<Item> {
    let mut lines = vec![];
    let mut owners = vec![];
    let mut items = vec![];
    for (i, e) in entities.iter().enumerate() {
        let (a, b) = e.endpoints().unwrap();
        items.push(Item { a, b, gap: None, reversed: false });
        let mut paths = vec![];
        e.collect_polylines(&mut paths);
        for l in paths.iter().flat_map(MultiPoint::lines) {
            lines.push(Linef { a: [l.a.x as f64, l.a.y as f64], b: [l.b.x as f64, l.b.y as f64] });
            owners.push(i)
        }
    }
    let tree = AabbTreeLines::new(&lines);
    let mut appended = items.clone();
    for (i, gap) in gaps.iter().enumerate() {
        let mut after = None;
        if let Some(&width) = gap.width.iter().max_by(|x, y| x.total_cmp(y)) {
            let r = 0.5 * width + spacing;
            for l in gap.path.lines() {
                let n = ((l.length() / (0.5 * spacing)).ceil() as usize).max(1);
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let d = l.vector();
                    let q = [(l.a.x as f64 + t * d.x as f64).trunc(), (l.a.y as f64 + t * d.y as f64).trunc()];
                    for j in tree.all_in_radius_squared(q, r * r) {
                        after = after.max(Some(owners[j]))
                    }
                }
            }
        }
        let a = gap.path.points[0];
        let b = *gap.path.points.last().unwrap();
        let mut chosen = Item { a, b, gap: Some(i), reversed: false };
        appended.push(chosen);
        let mut best = f64::MAX;
        let mut index = 0;
        let mut before = 0;
        for slot in 0..=items.len() {
            let prev = slot.checked_sub(1).map(|j| items[j]);
            let next = items.get(slot);
            if prev.is_some_and(|p| p.gap.is_none()) {
                before += 1
            }
            if after.is_some_and(|j| before <= j) {
                continue;
            }
            let mut consider = |a: Point, b: Point, reversed| {
                let added = prev.map_or(0., |p| p.b.distance_to(a)) + next.map_or(0., |n| b.distance_to(n.a))
                    - prev.zip(next).map_or(0., |(p, n)| p.b.distance_to(n.a));
                if added < best {
                    best = added;
                    index = slot;
                    chosen = Item { a, b, gap: Some(i), reversed }
                }
            };
            if a == b {
                let entry = nearest(gap, prev.map_or_else(|| next.unwrap().a, |p| p.b));
                consider(entry, entry, false)
            } else {
                consider(a, b, false);
                consider(b, a, true)
            }
        }
        items.insert(index, chosen)
    }
    let travel = |seq: &[Item]| {
        let mut at = seq[0].b;
        let mut sum = 0.;
        for p in &seq[1..] {
            if let Some(i) = p.gap
                && p.a == p.b
            {
                let q = nearest(&gaps[i], at);
                sum += at.distance_to(q);
                at = q
            } else {
                sum += at.distance_to(p.a);
                at = p.b
            }
        }
        sum
    };
    if travel(&appended) <= travel(&items) { appended } else { items }
}
