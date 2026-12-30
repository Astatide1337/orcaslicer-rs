use super::*;
use orca_geometry::{MultiPoint, Point, Safety, clip_all_to_bbox, diff_clipped};

fn contains(paths: &[Polygon], p: Point) -> bool {
    let mut inside = false;
    for a in paths {
        if a.contains(p, true) {
            if !a.contains(p, false) {
                return true;
            }
            inside = !inside
        }
    }
    inside
}
pub(super) fn circle(center: Point, radius: f64) -> Polygon {
    let count = (PI / (1. - CIRCLE_RESOLUTION as f64 / radius).acos()).ceil() as usize;
    let mut polygon = Polygon::circle_segments(radius, count);
    polygon.translate(center);
    polygon
}
fn project(paths: &[Polygon], p: Point) -> Point {
    if contains(paths, p) {
        return p;
    }
    let mut best = p;
    let mut distance = f64::MAX;
    for poly in paths {
        let n = poly.points.len();
        if n < 2 {
            continue;
        }
        let mut a = poly.points[n - 1];
        let prev = a - poly.points[n - 2];
        let mut past = prev.dot(p - poly.points[n - 2]) >= prev.norm_squared();
        for &b in &poly.points {
            let d = b - a;
            let len = d.norm_squared();
            if len > 0. {
                let dot = d.dot(p - a);
                if (dot <= 0. && past) || (dot > 0. && dot < len) {
                    let q = if dot <= 0. { a } else { a + d.mul_trunc(dot / len) };
                    let d2 = (p - q).norm_squared();
                    if d2 < distance {
                        best = q;
                        distance = d2
                    }
                }
                past = dot >= len
            }
            a = b
        }
    }
    best
}
fn grow(ps: &[Polygon], distance: i64, wall: &[Polygon], safe: i64, last: i64, min: i64) -> Paths {
    let mut ret = union(ps);
    let mut step = safe;
    let mut steps = (distance - last).max(0) / step;
    let mut trim = last == 0;
    if distance - steps * step > last {
        if (steps + 1) * step <= distance { steps += 1 } else { trim = true }
    }
    if min > 1 && steps + i64::from(distance < last || distance % step != 0) < min {
        step = (distance / min).max(1).min(safe);
        steps = if step == safe { min } else { distance / step };
    }
    let round = Join::new(JoinType::Round, 10000.);
    // safe_offset_inc clips obstacles once, at the first difference.
    let mut trimmed = Vec::new();
    let mut subtract = |area: &[Polygon], source: &[Polygon]| {
        if trimmed.is_empty() && !wall.is_empty() {
            let mut bounds = source.extents();
            bounds.offset(distance.max(0) as f64 + Scale::Standard.scaled_epsilon());
            trimmed = clip_all_to_bbox(wall, bounds, false);
        }
        diff(area, &trimmed)
    };
    for i in 0..steps {
        ret = subtract(&offset(&ret, step as f32, round), &ret);
        if i % 10 == 7 {
            ret = polygons_simplify(&ret, 15000.)
        }
    }
    let d = distance - steps * step;
    if d > 100 {
        ret = offset(&ret, d as f32, round)
    }
    ret = polygons_simplify(&ret, 15000.);
    if trim {
        ret = subtract(&ret, &ret)
    }
    union(&ret)
}

impl TreeModelVolumes<'_> {
    pub(super) fn status(&self, p: Point, i: usize) -> LineStatus {
        use LineStatus::*;
        let s = self.settings;
        let min = s.xy > s.minimum;
        for (model, kind, status) in [
            (false, Avoidance::FastSafe, ToBuildPlateSafe),
            (false, Avoidance::Fast, ToBuildPlate),
            (true, Avoidance::FastSafe, ToModelGraciousSafe),
            (true, Avoidance::Fast, ToModelGracious),
        ] {
            if (!model || s.on_model) && !contains(&self.avoidance(s.tip, kind, model, min)[i], p) {
                return status;
            }
        }
        if s.on_model && !contains(&self.collision(s.tip, min)[i], p) { ToModel } else { Invalid }
    }
    pub(super) fn can_descend(&self, p: Point, i: usize, status: LineStatus) -> bool {
        use LineStatus::*;
        let s = self.settings;
        let min = s.xy > s.minimum;
        let kind = if status == ToBuildPlateSafe { Avoidance::FastSafe } else { Avoidance::Fast };
        if !contains(&self.avoidance(s.tip, kind, false, min)[i - 1], p) {
            return true;
        }
        match status {
            ToModelGracious | ToModelGraciousSafe => {
                let kind = if status == ToModelGraciousSafe { Avoidance::FastSafe } else { Avoidance::Fast };
                !contains(&self.avoidance(s.tip, kind, true, min)[i - 1], p)
            }
            ToModel => !contains(&self.collision(s.tip, min)[i - 1], p),
            _ => false,
        }
    }
}

use orca_geometry::{Aabb, AabbTreeIndirect, Extents};
#[derive(Default)]
pub(super) struct Node {
    pub point: Point,
    pub layer: usize,
    pub radius: i64,
    pub parents: Vec<usize>,
    pub child: Option<usize>,
    pub pending: usize,
    pub recovery: usize,
    area: Paths,
    allowed: Paths,
    landing: Paths,
    added_radius: i64,
    pub roof: bool,
    lock: usize,
    fixed: bool,
    bypass: bool,
    min: bool,
    safe: bool,
    pub model: bool,
    pub gracious: bool,
    depth: usize,
    height: usize,
    foot: f64,
}
fn descend(v: &TreeModelVolumes<'_>, parent: &Node, id: usize) -> Option<Node> {
    use Avoidance::*;
    let s = v.settings;
    let i = parent.layer;
    let depth = parent.depth + 1;
    let min = parent.min;
    let safe = parent.safe;
    let area = &parent.area;
    let height = parent.height;
    let mut foot = parent.foot;
    let r = s.radius(height, foot);
    let increased = s.radius(height + 1, foot);
    let same = v.ceil_radius(r, min) == v.ceil_radius(increased, min);
    let mut extra = 5;
    let mut slow = 0;
    if same || increased < s.branch {
        extra += increased - r
    } else {
        slow = (increased - r).min(s.fast + extra - s.slow)
    }
    if s.bed_start > i as i64 && s.recommended_min_radius(i - 1) < increased {
        if v.ceil_radius(r, min) == v.ceil_radius(s.radius(height + 1, foot + 1.), min) {
            extra += s.bed_growth as i64;
        } else {
            slow += (s.bed_growth as i64).min(s.fast - s.slow - slow)
        }
    }
    let step = if min { s.minimum } else { s.xy } + if s.top.min(s.bottom) > 0 { s.min_feature_size } else { 0 };
    let step = if step == 0 { 100000 } else { step };
    let independent = r / step - i64::from(s.fast + extra < r + step) > (s.slow + extra + slow + step - 1) / step;
    let wall = v.wall(r, i, min);
    let regular = grow(area, s.slow + extra + slow, &wall, step, if independent { step + r } else { 0 }, 2);
    let mut fast = None;

    let choices = if safe {
        [
            (Slow, true, false, true),
            (Slow, false, false, true),
            (FastSafe, true, false, depth < s.tip_layers),
            (FastSafe, true, true, true),
            (FastSafe, false, true, true),
        ]
    } else {
        [
            (Slow, true, false, true),
            (Fast, true, false, depth < s.tip_layers.div_ceil(2)),
            (FastSafe, true, true, true),
            (FastSafe, false, true, true),
            (Fast, false, true, true),
        ]
    };
    let locked = depth < parent.lock && safe;
    for (k, (kind, bigger, quick, enabled)) in
        std::iter::once((Slow, true, false, locked)).chain(choices).chain([(Fast, false, true, true)]).enumerate()
    {
        if !enabled {
            continue;
        }
        let fixed = k == 0 || (!safe && bigger);
        let fallback = k == 6;
        let expanded = if fallback {
            if parent.model && (!parent.gracious || !intersection(area, &v.placeable(r)[i]).is_empty()) {
                continue;
            }
            let lines: Vec<_> = area.iter().filter_map(|q| q.split_at_index(0)).collect();
            let mut ps = orca_geometry::offset_lines(&lines, 5000., MITER, orca_geometry::EndType::Butt, 0.);
            ps.extend_from_slice(area);
            grow(&union(&ps), ((s.fast + extra) as f64 * 1.5) as i64, &v.wall(r, i, min), step, step + r, 1)
        } else if fixed {
            area.to_vec()
        } else if quick {
            fast.get_or_insert_with(|| {
                let wall = v.wall(r, i, min);
                if independent {
                    grow(area, s.fast + extra, &wall, step, step + r, 1)
                } else {
                    grow(&regular, s.fast - s.slow - slow, &wall, step, step + r, 1)
                }
            })
            .clone()
        } else {
            regular.clone()
        };
        for minimum in [false, true].into_iter().take(1 + usize::from(min)) {
            if (fallback && minimum != min) || (k == 0 && minimum) {
                continue;
            }
            let mut next = height + usize::from(bigger);
            let mut radius = s.radius(next, foot);
            let available = |v: &TreeModelVolumes<'_>, radius, model| {
                let blocked = v.avoidance(radius, kind, model, minimum);
                diff_clipped(&expanded, &blocked[i - 1], Safety::None, Scale::Standard)
            };
            let mut bp = union(&available(v, radius, false));
            let model = parent.model && !large(&bp);
            let mut landing = if s.on_model { union(&available(v, radius, true)) } else { vec![] };
            let gracious = parent.gracious || large(&landing);
            if s.on_model && !gracious {
                landing =
                    union(&diff_clipped(&expanded, &v.collision(radius, minimum)[i - 1], Safety::None, Scale::Standard))
            }
            if !large(if model { &landing } else { &bp }) {
                continue;
            }
            let before = radius;
            let valid = |v: &TreeModelVolumes<'_>, rad| {
                if v.ceil_radius(rad, minimum) <= v.ceil_radius(radius, minimum) {
                    true
                } else if model && !gracious {
                    large(&diff_clipped(&expanded, &v.collision(rad, minimum)[i - 1], Safety::None, Scale::Standard))
                } else {
                    large(&available(v, rad, model))
                }
            };
            let real = s.radius(next.max(depth.min(s.tip_layers)), foot);
            if bigger {
                if radius < s.branch && radius < real {
                    let mut ceil = v.next_radius(radius, minimum);
                    while ceil < real.min(s.branch) {
                        let larger = v.next_radius(ceil + 1, minimum);
                        if larger <= ceil || !valid(v, larger) {
                            break;
                        }
                        ceil = larger;
                    }
                    while next + 1 < depth && s.radius(next + 1, foot) <= ceil.min(real) {
                        next += 1
                    }
                }
                if !model && real >= s.branch && s.bed_growth > s.growth {
                    let delta = ((s.recommended_min_radius(i - 1) - real) as f64
                        / ((s.bed_growth - s.growth) as i64) as f64)
                        .min(1.);
                    if delta > 0. && valid(v, s.radius(next, foot + delta)) {
                        foot += delta
                    }
                }
                radius = s.radius(next, foot);
            }
            if v.ceil_radius(before, minimum) != v.ceil_radius(radius, minimum) {
                if !model {
                    bp = union(&available(v, radius, false))
                }
                if s.on_model {
                    landing = if gracious {
                        union(&available(v, radius, true))
                    } else {
                        union(&diff_clipped(
                            &expanded,
                            &v.collision(radius, minimum)[i - 1],
                            Safety::None,
                            Scale::Standard,
                        ))
                    };
                }
            }
            let mut ps = diff_clipped(&expanded, &v.collision(radius, minimum)[i - 1], Safety::None, Scale::Standard);
            let mut both = bp.clone();
            both.extend_from_slice(&landing);
            ps.extend(union(&both));
            let allowed = bp;
            let radius = s.radius(next.max(depth.min(s.tip_layers)), foot);
            let area = union(&ps);
            return Some(Node {
                area,
                allowed,
                landing,
                added_radius: parent.added_radius,
                roof: parent.roof,
                fixed: fixed && parent.fixed,
                bypass: fixed,
                lock: if fixed { parent.lock } else { 0 },
                point: parent.point,
                layer: i - 1,
                radius,
                parents: vec![id],
                child: None,
                pending: parent.pending.saturating_sub(1),
                recovery: parent.recovery + usize::from(parent.pending > 0),
                min: minimum,
                safe: kind != Fast,
                model,
                gracious,
                depth,
                height: next,
                foot,
            });
        }
    }
    None
}
fn large(ps: &[Polygon]) -> bool {
    ps.iter().map(Polygon::area).sum::<f64>() > TINY_AREA
}
fn merge(v: &TreeModelVolumes<'_>, a: &mut Node, b: &mut Node) -> bool {
    let s = v.settings;
    if a.min != b.min || a.gracious != b.gracious || (a.min && a.depth.min(b.depth) < s.tip_layers) {
        return false;
    }
    let (small, big) = if s.radius(a.height, a.foot) > s.radius(b.height, b.foot) { (&*b, &*a) } else { (&*a, &*b) };
    if !big.safe && small.safe {
        return false;
    }
    let delta = (a.radius - b.radius).abs();
    let mut bounds = small.area.extents();
    bounds.offset((delta + 200) as f64);
    if !bounds.overlap(big.area.extents()) {
        return false;
    }
    let r = s.radius(small.height, small.foot);
    let column = v.collision(r, a.min);
    let collision = &column[a.layer];
    let overlap = |x: &[Polygon], y: &[Polygon]| {
        let grown = if delta == 0 {
            diff_clipped(&union(x), collision, Safety::None, Scale::Standard)
        } else {
            grow(x, delta, collision, (2 * (s.xy + r - 3)).max(1), 0, 0)
        };
        intersection(&grown, y)
    };
    let model = a.model || b.model;
    let mut increase = 0;
    if model {
        if a.model != b.model {
            let (on_model, on_bed) = if a.model { (&*a, &*b) } else { (&*b, &*a) };
            if on_model.radius < on_bed.radius {
                increase = on_model.added_radius + on_bed.radius - on_model.radius
            }
            if increase > s.max_model_growth {
                return false;
            }
        }
        if !a.roof && !b.roof && a.depth.max(b.depth) < s.min_distance_to_model {
            return false;
        }
    }
    let shared = if model { overlap(&small.landing, &big.landing) } else { overlap(&small.allowed, &big.allowed) };
    if !large(&shared) || !large(&offset(&shared, -25000., MITER)) {
        return false;
    }
    let mut area = overlap(&small.area, &big.area);
    area.extend_from_slice(&shared);
    let target = s.radius(big.height, big.foot);
    let area = union(&area);
    let landing = if model {
        shared.clone()
    } else if !s.on_model {
        vec![]
    } else if small.gracious {
        let mut both = overlap(&small.landing, &big.landing);
        both.extend_from_slice(&shared);
        union(&both)
    } else {
        area.clone()
    };
    a.model = model;
    a.landing = landing;
    a.roof |= b.roof;
    a.added_radius = if increase > 0 { increase } else { a.added_radius.max(b.added_radius) };
    a.area = area;
    a.point = project(&shared, a.point);
    a.allowed = shared;
    a.parents.append(&mut b.parents);
    a.height = a.height.max(b.height);
    a.depth = a.depth.max(b.depth);
    a.pending = a.pending.max(b.pending);
    a.recovery = if a.pending > 0 { a.recovery.max(b.recovery) } else { 0 };
    a.safe |= b.safe;
    if s.bed_growth > s.growth {
        a.foot = (target - s.radius(a.height, 0.)).abs() as f64 / (s.bed_growth - s.growth)
    }
    a.radius = s.radius(a.height.max(a.depth.min(s.tip_layers)), a.foot);
    true
}
fn merge_layer(v: &TreeModelVolumes<'_>, nodes: Vec<Node>) -> Vec<Node> {
    if nodes.len() < 2 {
        return nodes;
    }
    let boxes: Vec<_> = nodes
        .iter()
        .map(|n| {
            let b = n.area.extents();
            let c = b.center();
            let xy = |p: Point| [p.x as f64, p.y as f64];
            (Aabb { min: xy(b.min), max: xy(b.max) }, xy(c))
        })
        .collect();
    let tree = AabbTreeIndirect::new(&boxes);
    let mut nodes: Vec<_> = nodes.into_iter().map(Some).collect();
    let mut ordered = vec![];
    tree.visit(|_| true, |i| ordered.push(nodes[i].take().unwrap()));
    let mut groups = vec![];
    let mut iter = ordered.into_iter();
    loop {
        let group: Vec<_> = iter.by_ref().take(4).collect();
        if group.is_empty() {
            break;
        }
        groups.push(group)
    }
    groups.par_iter_mut().for_each(|group| {
        let mut i = 0;
        while i + 1 < group.len() {
            let mut j = i + 1;
            while j < group.len() {
                let (left, right) = group.split_at_mut(j);
                if merge(v, &mut left[i], &mut right[0]) {
                    break;
                }
                j += 1
            }
            if j < group.len() {
                group.swap_remove(j);
            } else {
                i += 1
            }
        }
    });
    while groups.len() > 1 {
        let mut it = groups.into_iter();
        let mut pairs = vec![];
        while let Some(dst) = it.next() {
            pairs.push((dst, it.next()))
        }
        let join = |(mut dst, src): (Vec<Node>, Option<Vec<Node>>)| {
            if let Some(mut src) = src {
                let mut first = 0;
                for i in 0..src.len() {
                    if let Some(k) = dst.iter_mut().position(|n| merge(v, n, &mut src[i])) {
                        src.swap(i, first);
                        first += 1;
                        let mut j = k + 1;
                        while j < dst.len() {
                            let (left, right) = dst.split_at_mut(j);
                            if merge(v, &mut left[k], &mut right[0]) {
                                dst.swap_remove(j);
                            } else {
                                j += 1
                            }
                        }
                    }
                }
                dst.extend(src.into_iter().skip(first));
            }
            dst
        };
        groups = pairs.into_par_iter().map(join).collect();
    }
    groups.pop().unwrap()
}
pub(super) fn route(v: &TreeModelVolumes<'_>, tips: Vec<(Point, usize, LineStatus, usize, usize, bool)>) -> Vec<Node> {
    let s = v.settings;
    let count = tips.iter().map(|t| t.1 + 1).max().unwrap_or_default();
    let mut levels: Vec<Vec<Node>> = (0..count).map(|_| vec![]).collect();
    for (point, layer, status, depth, lock, force) in tips {
        levels[layer].push(Node {
            point,
            layer,
            radius: s.tip,
            pending: if force { lock } else { 0 },
            recovery: if force && lock > 0 { depth } else { 0 },
            roof: depth > 0,
            lock,
            fixed: true,
            area: vec![circle(point, 10000.)],
            min: s.xy > s.minimum,
            safe: matches!(status, LineStatus::ToBuildPlateSafe | LineStatus::ToModelGraciousSafe),
            model: !matches!(status, LineStatus::ToBuildPlateSafe | LineStatus::ToBuildPlate),
            gracious: status != LineStatus::ToModel,
            ..Default::default()
        })
    }
    let mut nodes = vec![];
    for i in (0..levels.len()).rev() {
        let mut level = std::mem::take(&mut levels[i]);
        let start = nodes.len();
        nodes.append(&mut level);
        if i == 0 {
            break;
        }
        let mut next = vec![];
        let below: Vec<_> =
            nodes[start..].par_iter().enumerate().map(|(k, parent)| descend(v, parent, start + k)).collect();
        for (parent, below) in nodes[start..].iter_mut().zip(below) {
            if let Some(n) = below {
                next.push(n)
            } else {
                parent.gracious = false;
                parent.fixed = false;
            }
        }
        let mut free = vec![];
        next.retain_mut(|n| {
            if n.bypass || n.min && n.depth < s.tip_layers {
                free.push(std::mem::take(n));
                false
            } else {
                true
            }
        });
        free.par_extend(merge_layer(v, next).into_par_iter().map(|mut n| {
            n.area = union(&n.area);
            n
        }));
        levels[i - 1].append(&mut free);
    }
    for i in (0..nodes.len()).rev() {
        let (upper, rest) = nodes.split_at_mut(i);
        let n = &mut rest[0];
        if n.child.is_none() {
            if n.layer > 0 && (!n.model || !n.roof && n.depth < s.min_distance_to_model) && !n.fixed {
                for &j in &n.parents {
                    upper[j].fixed = false
                }
                n.parents.clear();
                continue;
            }
            if n.layer > 0 && n.model && n.gracious {
                let valid = |v: &TreeModelVolumes<'_>, e: &Node| {
                    !intersection(&e.area, &v.placeable(s.radius(e.height, e.foot))[e.layer]).is_empty()
                };
                if valid(v, n) {
                    if n.parents.len() == 1 && valid(v, &upper[n.parents[0]]) {
                        n.parents.clear();
                        continue;
                    }
                } else {
                    n.gracious = false
                }
            }
            n.point = project(&n.area, n.point);
        }
        for &j in &n.parents {
            let p = &mut upper[j];
            p.child = Some(i);
            if !p.fixed {
                p.point = project(&p.area, n.point)
            }
        }
        n.area.clear();
        n.allowed.clear()
    }
    nodes
}
