//! Conventional tree branches. Indices in a link refer to the adjacent layer.
use crate::{BeltFloor, TreeContact as Node, TreeLevel};
use orca_config::enums::SupportMaterialStyle as Style;
use orca_geometry::*;
use orca_slicer::print::{PrintObject, PrintSettings, Result};
use rayon::prelude::*;
use std::{
    collections::HashMap,
    f64::consts::{FRAC_PI_2, PI},
    sync::Arc,
};
const RES: f64 = 0.2_f32 as f64;
const SCALE: Scale = Scale::Standard;
fn dist2(p: Point) -> f64 {
    (p.x as f64 * 1e-6).powi(2) + (p.y as f64 * 1e-6).powi(2)
}
fn normal(p: Point, d: f64) -> Point {
    let l = SCALE.scale(dist2(p).sqrt());
    if l < 100. { p } else { p.mul_round(SCALE.scale(d) / l) }
}
fn inside(ps: &[ExPolygon], p: Point) -> bool {
    ps.iter().any(|poly| poly.contains(p, true))
}
fn project(ps: &[ExPolygon], p: Point) -> Point {
    ps.iter()
        .flat_map(ExPolygon::contours)
        .filter_map(|x| x.projection(p))
        .min_by(|&a, &b| (a - p).norm_squared().partial_cmp(&(b - p).norm_squared()).unwrap())
        .unwrap_or_default()
}
fn outside(ps: &[ExPolygon], dilated: &[ExPolygon], p: Point, limit: f64) -> Option<Point> {
    if !inside(dilated, p) {
        return Some(p);
    }
    let q = project(dilated, p);
    let far = p + normal(q - p, limit);
    if !inside(ps, p) {
        Some(if dist2(q - p) > limit * limit { far } else { q })
    } else if !inside(ps, far) {
        Some(far)
    } else {
        None
    }
}

// libstdc++ inserts at the head of each bucket and prepends new buckets.
fn order(nodes: &[Node], group: &[usize]) -> Vec<usize> {
    fn add(l: &mut Vec<usize>, heads: &mut HashMap<usize, usize>, nodes: &[Node], i: usize, n: usize) {
        let p = nodes[i].position;
        let key = ((89 * 31 + p.x) * 31 + p.y) as usize % n;
        let idx = heads.insert(key, i).map_or(0, |old| l.iter().position(|&j| j == old).unwrap());
        l.insert(idx, i)
    }
    let mut unique = HashMap::new();
    let mut heads = HashMap::new();
    let mut list = vec![];
    let mut size = 13;
    for &i in group {
        if unique.insert(nodes[i].position, i).is_some() {
            continue;
        }
        if list.len() == size {
            size = match size {
                13 => 29,
                29 => 59,
                59 => 127,
                127 => 257,
                257 => 541,
                541 => 1109,
                1109 => 2357,
                2357 => 5087,
                5087 => 10273,
                10273 => 20753,
                20753 => 42043,
                42043 => 85229,
                _ => size * 2 + 1,
            };
            heads.clear();
            for j in std::mem::take(&mut list) {
                add(&mut list, &mut heads, nodes, j, size)
            }
        }
        add(&mut list, &mut heads, nodes, i, size)
    }
    list.into_iter().map(|j| unique[&nodes[j].position]).collect()
}
fn spanning_tree(nodes: &[Node], ids: &[usize]) -> Vec<Vec<usize>> {
    let mut edges = vec![vec![]; nodes.len()];
    let Some(&root) = ids.first() else { return edges };
    let pos = |i: usize| nodes[i].position;
    let mut left: Vec<_> = ids[1..].iter().map(|&i| (i, root, dist2(pos(i) - pos(root)))).collect();
    while let Some((j, _)) = left
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.2.partial_cmp(&b.2).unwrap().then_with(|| pos(a.0).cmp(&pos(b.0))))
    {
        let (i, parent, _) = left.swap_remove(j);
        edges[i].push(parent);
        edges[parent].push(i);
        for (other, to, d) in &mut left {
            let next = dist2(pos(*other) - pos(i));
            if next < *d {
                *d = next;
                *to = i
            }
        }
    }
    edges
}
#[derive(Clone)]
struct Region {
    collision: Vec<ExPolygon>,
    avoid: Vec<ExPolygon>,
    margin: Vec<ExPolygon>,
}
struct Volumes<'a> {
    o: &'a PrintObject,
    outlines: Vec<Vec<ExPolygon>>,
    cache: HashMap<(usize, u64), Region>,
    tan: f64,
    max: f64,
}
impl Volumes<'_> {
    fn get(&mut self, layer: usize, r: f64) -> &Region {
        let rem = r - RES * (r / RES).trunc();
        let r = if rem > EPSILON { r + RES - rem } else { r };
        let key = r.to_bits();
        if !self.cache.contains_key(&(layer, key)) {
            let start = (0..=layer).find(|&i| !self.cache.contains_key(&(i, key))).unwrap_or(0);
            let offset = |ps: &[ExPolygon], d: f64| offset_ex(ps, SCALE.scale(d) as f32, Join::MITER);
            let sides: Vec<_> = (start..=layer)
                .into_par_iter()
                .map(|i| {
                    let collision: Vec<_> = offset(&self.outlines[i], r + self.o.config.support_object_xy_distance)
                        .iter()
                        .flat_map(|p| p.simplify(SCALE.scale(RES)))
                        .collect();
                    let margin = union_ex(&offset(&collision, self.max + RES + EPSILON));
                    (collision, margin)
                })
                .collect();
            for (i, (collision, margin)) in (start..).zip(sides) {
                if self.cache.contains_key(&(i, key)) {
                    continue;
                }
                if i >= 2
                    && self.outlines[i] == self.outlines[i - 1]
                    && self.o.layers[i - 1].height == self.o.layers[i - 2].height
                    && self.cache[&(i - 1, key)].avoid == self.cache[&(i - 2, key)].avoid
                {
                    self.cache.insert((i, key), self.cache[&(i - 1, key)].clone());
                    continue;
                }
                let mut avoid = if i == 0 {
                    vec![]
                } else {
                    offset(&self.cache[&(i - 1, key)].avoid, -self.o.layers[i - 1].height * self.tan)
                };
                avoid.extend_from_slice(&collision);
                self.cache.insert((i, key), Region { collision, avoid: union_ex(&avoid), margin });
            }
        }
        &self.cache[&(layer, key)]
    }
}
#[derive(Default, Clone)]
struct Link {
    parent: Option<usize>,
    child: Option<usize>,
    merged: Vec<usize>,
    model: bool,
    removed: bool,
    processed: bool,
}
struct Landing {
    position: Point,
    model: bool,
    radius_limit: Option<f64>,
}
fn descend(
    dst: &mut TreeLevel,
    parents: &mut [Link],
    links: &mut Vec<Link>,
    idx: usize,
    n: &Node,
    growth: f64,
    landing: Landing,
) {
    let Landing { position: p, model, radius_limit: cap } = landing;
    let distance = n.distance_mm + n.height;
    let mut radius = n.radius + (distance - n.distance_mm) * growth;
    if let Some(max) = cap {
        radius = radius.min(max).max(n.radius)
    }
    let j = dst.contacts.len();
    parents[idx].child = Some(j);
    for k in 0..parents[idx].merged.len() {
        let other = parents[idx].merged[k];
        parents[other].child = Some(j)
    }
    links.push(Link { parent: Some(idx), model, ..Default::default() });
    dst.contacts.push(Node {
        position: p,
        movement: p - n.position,
        print_z: dst.print_z,
        height: dst.height,
        radius,
        distance_mm: distance,
        distance_to_top: n.distance_to_top + 1,
        roof_layers: n.roof_layers - i32::from(n.distance_to_top >= 0),
        corner: false,
        ..n.clone()
    });
}

pub fn drop_nodes(print: &PrintSettings, o: &PrintObject, levels: &mut [TreeLevel]) -> Result<()> {
    let belt = BeltFloor::new(&o.slicing, print.config.belt_support_floor_offset);
    if levels.iter().flat_map(|l| &l.contacts).all(|n| n.polygon) {
        return crate::drop_columns(o, levels, belt);
    }
    let c = &o.config;
    let angle = (c.tree_support_branch_angle * PI / 180.).tan();
    let max = angle * c.layer_height * c.tree_support_wall_count.max(1) as f64;
    let growth = (c.tree_support_branch_diameter_angle * PI / 180.).clamp(0., FRAC_PI_2 - EPSILON);
    let nozzle = print.config.nozzle_diameter[0];
    let mut width = c.support_line_width.abs_value(nozzle);
    if width <= 0. {
        width = c.line_width.abs_value(nozzle)
    }
    let step = |n: &Node| (angle * n.height).min(width);
    let base = (c.tree_support_branch_diameter * 0.5).max(0.4);
    let radius = |d: f64| {
        let r = if d > base { base + (d - base) * growth } else { d };
        r.clamp(if c.support_interface_top_layers > 0 { base } else { 0.4 }, 10.)
    };
    let slim = c.support_style == Style::TreeSlim;
    let strong = c.support_style == Style::TreeStrong;
    let fixed = if slim { 0. } else { 5. };
    let outlines =
        o.layers.iter().map(|l| l.lslices.iter().flat_map(|p| p.simplify(SCALE.scale(RES))).collect()).collect();
    let mut volumes = Volumes { o, outlines, cache: HashMap::new(), tan: angle, max };
    let mut links: Vec<_> = levels.iter().map(|l| vec![Link::default(); l.contacts.len()]).collect();
    let mut prune = vec![];
    for i in (1..levels.len()).rev() {
        let (below, above) = levels.split_at_mut(i);
        let dst = &mut below[i - 1];
        let (src, upper) = above.split_first_mut().unwrap();
        if src.contacts.is_empty() {
            continue;
        }
        let (low, high) = links.split_at_mut(i);
        let (down, up) = (&mut low[i - 1], &mut high[0]);
        let (cur, next) = (src.object_layer, dst.object_layer);
        let nodes = &mut src.contacts;
        for node in nodes.iter_mut().filter(|n| n.radius == 0.) {
            node.radius = radius(node.distance_mm)
        }
        let mut groups = vec![vec![]];
        let mut parts = vec![];
        for (idx, l) in up.iter().enumerate() {
            if !l.model {
                groups[0].push(idx);
                continue;
            }
            if c.support_on_build_plate_only {
                prune.push((i, idx));
                continue;
            }
            if parts.is_empty() {
                for layer in &volumes.outlines[..=cur] {
                    parts = union_ex_pair(&parts, layer)
                }
                groups.resize_with(parts.len() + 1, Vec::new)
            }
            let pos = nodes[idx].position;
            let part = parts.iter().position(|x| x.contains(pos, false)).or_else(|| {
                parts
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, x)| x.contour.points.iter().map(|&q| dist2(q - pos).to_bits()).min())
                    .map(|(k, _)| k)
            });
            groups[part.map_or(0, |j| j + 1)].push(idx)
        }
        let contours: Vec<_> = volumes.outlines[cur].iter().flat_map(ExPolygon::contours).cloned().collect();
        let bounds = contours.extents();
        let crosses = |a, b| {
            bounds.overlap(BoundingBox::from_points(&[a, b], false))
                && !intersection_pl(&[Polyline::new(vec![b, a])][..], &contours).is_empty()
        };
        let mut valid = vec![true; nodes.len()];
        for (group, ids) in groups.iter().enumerate() {
            let ids = order(nodes, ids);
            let edges = spanning_tree(nodes, &ids);
            for &j in &ids {
                if !valid[j] {
                    continue;
                }
                let ns = &edges[j];
                if nodes[j].polygon {
                    for &k in ns {
                        let other = &nodes[k];
                        if !valid[k] || other.polygon {
                            continue;
                        }
                        let p = other.position;
                        let r = SCALE.scaled(other.radius);
                        if [p, p + Point::new(r, 0), p - Point::new(r, 0), p + Point::new(0, r), p - Point::new(0, r)]
                            .into_iter()
                            .all(|p| nodes[j].overhang.contains(p, false))
                        {
                            nodes[j].distance_to_top = nodes[j].distance_to_top.max(nodes[k].distance_to_top);
                            nodes[j].distance_mm = nodes[j].distance_mm.max(nodes[k].distance_mm);
                            nodes[j].roof_layers = nodes[j].roof_layers.max(nodes[k].roof_layers);
                            merge(up, j, k);
                            valid[k] = false
                        }
                    }
                } else if ns.len() == 1
                    && edges[ns[0]].len() == 1
                    && !nodes[ns[0]].polygon
                    && dist2(nodes[j].position - nodes[ns[0]].position) < step(&nodes[j]).powi(2)
                {
                    let k = ns[0];
                    let mut pos = (nodes[j].position + nodes[k].position).mul_trunc(0.5);
                    if group == 0 {
                        let avoid = &volumes.get(next, radius(nodes[j].distance_mm + dst.height)).avoid;
                        let margin = union_ex(&offset_ex(avoid, SCALE.scale(RES + EPSILON) as f32, Join::MITER));
                        pos = outside(avoid, &margin, pos, max + RES + EPSILON).unwrap_or(pos)
                    }
                    let (parent, other) = if up[j].parent.is_some()
                        && (up[k].parent.is_none() || nodes[j].distance_mm >= nodes[k].distance_mm)
                    {
                        (j, k)
                    } else {
                        (k, j)
                    };
                    up[parent].merged.push(other);
                    if belt.is_some_and(|b| b.node_landed(pos, nodes[j].radius.max(nodes[k].radius), dst.print_z)) {
                        up[parent].model = true;
                        valid[j] = false;
                        valid[k] = false;
                        continue;
                    }
                    descend(
                        dst,
                        up,
                        down,
                        parent,
                        &nodes[parent],
                        growth,
                        Landing {
                            position: pos,
                            model: inside(&volumes.get(next, 0.).collision, pos),
                            radius_limit: None,
                        },
                    );
                    valid[j] = false;
                    valid[k] = false;
                } else if ns.len() > 1 {
                    for &k in ns {
                        if !nodes[k].polygon
                            && nodes[j].distance_mm >= nodes[k].distance_mm
                            && dist2(nodes[k].position - nodes[j].position) < step(&nodes[j]).powi(2)
                        {
                            merge(up, j, k);
                            valid[k] = false
                        }
                    }
                }
            }
            for &j in &ids {
                if !valid[j] {
                    continue;
                }
                let n = &nodes[j];
                if n.polygon {
                    for poly in diff_ex_clipped(
                        std::slice::from_ref(n.overhang.as_ref()),
                        &volumes.get(next, 0.).collision,
                        Safety::None,
                        SCALE,
                    ) {
                        if belt.is_some_and(|b| b.polygon_landed(&poly, dst.print_z)) {
                            up[j].model = true;
                            continue;
                        }
                        let Some(p) = poly.contour.centroid() else { continue };
                        descend(dst, up, down, j, n, growth, Landing { position: p, model: false, radius_limit: None });
                        dst.contacts.last_mut().unwrap().overhang = Arc::new(poly)
                    }
                    continue;
                }
                let p = n.position;
                if group > 0 {
                    let ps = &volumes.get(cur, 0.).collision;
                    if inside(ps, p)
                        && (dist2(p - project(ps, p)) >= n.radius * n.radius
                            || up[j].parent.is_some_and(|k| crosses(p, upper[0].contacts[k].position)))
                    {
                        continue;
                    }
                }
                let mut sum = Point::default();
                let ns = &edges[j];
                if n.print_z > fixed
                    && (ns.len() > 1
                        || ns.len() == 1 && dist2(nodes[ns[0]].position - p) as f32 as f64 >= step(n).powi(2))
                {
                    for &k in ns {
                        if !valid[k] {
                            continue;
                        }
                        let other = &nodes[k];
                        let v = other.position - p;
                        let d = dist2(v) as f32;
                        let reach = angle * (n.print_z - fixed)
                            + radius(n.distance_mm + n.print_z).max(radius(other.distance_mm + other.print_z));
                        if d as f64 > reach * reach || crosses(p, other.position) {
                            continue;
                        }
                        sum += if strong { v } else { v.mul_round((1. / d) as f64) };
                    }
                    if strong && dist2(sum) > step(n).powi(2) {
                        sum = normal(sum, step(n))
                    }
                }
                let region = volumes.get(next, radius(n.distance_mm + dst.height));
                let v = if inside(&region.avoid, p)
                    && let q = project(&region.avoid, p)
                    && dist2(q - p) <= max * max * (cur as f64).powi(2)
                    && !crosses(p, q)
                {
                    q - p
                } else {
                    outside(&region.collision, &region.margin, p, max + RES + EPSILON).unwrap_or(p) - p
                };
                let movement = if n.sharp && n.distance_mm < 3. {
                    normal(n.skin_direction, step(n))
                } else {
                    normal(if v == Point::default() { sum } else { v }, step(n))
                };
                let pos = p + movement;
                if belt.is_some_and(|b| b.node_landed(pos, n.radius, dst.print_z)) {
                    up[j].model = true;
                    continue;
                }
                let ps = &volumes.get(next, 0.).collision;
                descend(
                    dst,
                    up,
                    down,
                    j,
                    n,
                    growth,
                    Landing {
                        position: pos,
                        model: inside(ps, pos),
                        radius_limit: Some((project(ps, pos) - p).norm_squared().sqrt() * 1e-6),
                    },
                )
            }
        }
    }
    while let Some((i, j)) = prune.pop() {
        let l = &mut links[i][j];
        if l.removed {
            continue;
        }
        l.removed = true;
        if let Some(k) = l.parent {
            prune.push((i + 1, k))
        }
        prune.extend(l.merged.iter().map(|&k| (i, k)))
    }
    smooth(levels, &mut links);
    Ok(())
}
fn merge(links: &mut [Link], j: usize, k: usize) {
    let others = links[k].merged.clone();
    links[j].merged.push(k);
    links[j].merged.extend(others)
}

fn smooth(levels: &mut [TreeLevel], links: &mut [Vec<Link>]) {
    for i in 0..levels.len() {
        for j in 0..levels[i].contacts.len() {
            if links[i][j].removed || links[i][j].processed {
                continue;
            }
            let mut path = vec![];
            let mut add = |layer: usize, k: usize| {
                let n = &levels[layer].contacts[k];
                path.push((layer, k, n.position, n.radius))
            };
            if let Some(k) = links[i][j].child
                && !levels[i - 1].contacts[k].polygon
            {
                add(i - 1, k)
            }
            let mut k = j;
            for (layer, list) in links.iter().enumerate().skip(i) {
                if list[k].processed {
                    break;
                }
                add(layer, k);
                let Some(parent) = list[k].parent else { break };
                k = parent
            }
            if path.len() < 3 {
                continue;
            }
            let mut next = path.clone();
            for iter in 0..100 {
                for k in 1..path.len() - 1 {
                    let (layer, idx, pos, r) = path[k];
                    next[k].2 = (path[k - 1].2 + pos + path[k + 1].2).mul_trunc(1. / 3.);
                    next[k].3 = (path[k - 1].3 + r + path[k + 1].3) / 3.;
                    if iter == 99 {
                        let n = &mut levels[layer].contacts[idx];
                        n.smoothed = true;
                        n.position = next[k].2;
                        n.radius = next[k].3;
                        n.movement = (path[k + 1].2 - path[k - 1].2).mul_trunc(0.5);
                        links[layer][idx].processed = true;
                    }
                }
                std::mem::swap(&mut path, &mut next)
            }
        }
    }
    for (l, ls) in levels.iter_mut().zip(links) {
        let mut it = ls.iter();
        l.contacts.retain(|_| !it.next().unwrap().removed)
    }
}

#[test]
fn a_branch_on_the_avoidance_boundary_is_inside() {
    let contour = Polygon::new(vec![Point::new(0, 0), Point::new(10, 0), Point::new(10, 10), Point::new(0, 10)]);
    let area = [ExPolygon { contour, holes: vec![] }];
    assert!(inside(&area, Point::new(5, 0)));
    assert!(!inside(&area, Point::new(5, -1)));
}
