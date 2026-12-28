//! PerimeterGenerator.cpp variable-width wall ordering and extrusion.
use crate::{PerimeterError, PerimeterGenerator, Perimeters, overhang::Support};
use orca_arachne::{ExtrusionLine, WallParams, WallToolPaths};
use orca_clipper2::{libstdcxx_sort::sort_by, z};
use orca_config::enums::{ArcFittingMode, WallDirection, WallSequence};
use orca_fill::thick_polyline_to_multi_path;
use orca_geometry::*;
use orca_toolpath::*;

fn order(lines: &[&ExtrusionLine], outer: bool) -> Vec<usize> {
    let n = lines.len();
    let mut blocked = vec![0; n];
    let mut blocking = vec![vec![]; n];
    for (before, after) in WallToolPaths::region_order(lines, outer) {
        blocked[after] += 1;
        blocking[before].push(after)
    }
    let mut pos = lines.first().and_then(|l| l.junctions.first()).map_or(Point::new(0, 0), |j| j.p);
    let mut out = vec![];
    for _ in 0..n {
        let mut available: Vec<_> = (0..n).filter(|&i| blocked[i] == 0).collect();
        sort_by(&mut available, |&a, &b| lines[a].closed.cmp(&lines[b].closed));
        let best = available
            .into_iter()
            .min_by(|&a, &b| {
                let distance = |i: usize| lines[i].junctions.first().map_or(f64::MAX, |j| pos.distance_to(j.p));
                distance(a).total_cmp(&distance(b))
            })
            .expect("acyclic Arachne region order");
        blocked[best] = usize::MAX;
        for &i in &blocking[best] {
            blocked[i] -= 1
        }
        let path = lines[best];
        if let Some(j) = if path.closed { path.junctions.first() } else { path.junctions.last() } {
            pos = j.p
        }
        out.push(best)
    }
    out
}

fn clip_raw(line: &ExtrusionLine, lower: &z::Paths64, kind: z::ClipType) -> z::Paths64 {
    let subject = line.junctions.iter().map(|j| z::Point64::new_z(j.p.x, j.p.y, j.width)).collect();
    let mut engine = z::Clipper64::new();
    engine.set_preserve_collinear(false);
    engine.set_z_callback(|a, b, c, d, p| {
        if [a, b, c, d].iter().any(|q| q.x == p.x && q.y == p.y) {
            return;
        }
        let (a, b) = if a.z <= 0 && b.z <= 0 { (c, d) } else { (a, b) };
        let squared = |q: &z::Point64| {
            let [x, y, z] = [(q.x - a.x) as f64, (q.y - a.y) as f64, (q.z - a.z) as f64];
            x * x + y * y + z * z
        };
        p.z = a.z + ((b.z - a.z) as f64 * (squared(p) / squared(b)).sqrt()) as Coord;
    });
    engine.add_open_subject(&vec![subject]);
    engine.add_clip(lower);
    let mut paths = vec![];
    engine.execute(kind, z::FillRule::NonZero, &mut vec![], Some(&mut paths));
    paths
        .into_iter()
        .map(|mut path| {
            for p in &mut path {
                if p.z != 0 || line.junctions.len() <= 2 {
                    continue;
                }
                let q = Point::new(p.x, p.y);
                let mut best = f64::MAX;
                for pair in line.junctions.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let projection = q.projection_onto(Line::new(a.p, b.p));
                    let distance = (projection - q).norm_squared();
                    if distance < best {
                        best = distance;
                        p.z = (a.width as f64
                            + projection.distance_to(a.p) / a.p.distance_to(b.p) * (b.width - a.width) as f64)
                            as Coord
                    }
                }
            }
            path
        })
        .collect()
}
fn clip(line: &ExtrusionLine, lower: &z::Paths64, kind: z::ClipType) -> Vec<ThickPolyline> {
    clip_raw(line, lower, kind)
        .into_iter()
        .map(|path| ThickPolyline {
            path: Polyline::new(path.iter().map(|p| Point::new(p.x, p.y)).collect()),
            width: path.windows(2).flat_map(|p| [p[0].z as f64, p[1].z as f64]).collect(),
            endpoints: [false; 2],
        })
        .collect()
}

// libstdc++ inserts at the front of the bucket, or the whole list for a new bucket.
pub(crate) fn hash_order<T: Copy>(items: impl IntoIterator<Item = T>, hash: impl Fn(T) -> usize) -> Vec<T> {
    let mut primes = [
        13, 29, 59, 127, 257, 541, 1109, 2357, 5087, 10273, 20753, 42043, 85229, 172933, 351061, 712697, 1447153,
        2938679, 5967347, 12117689, 24607243, 49969847, 101473717, 206062531, 418451333, 849749479, 1725587117,
        3504151727,
    ]
    .into_iter();
    // libstdc++ prepends each new bucket and prepends within a bucket.
    let mut items = items.into_iter().peekable();
    let mut list = vec![];
    while items.peek().is_some() {
        let size = primes.next().unwrap();
        let count = size - list.len();
        let mut heads = vec![usize::MAX; size];
        let mut buckets = Vec::new();
        let mut nodes = Vec::new();
        for item in list.drain(..).chain(items.by_ref().take(count)) {
            let bucket = hash(item) % size;
            if heads[bucket] == usize::MAX {
                buckets.push(bucket)
            }
            nodes.push((item, heads[bucket]));
            heads[bucket] = nodes.len() - 1;
        }
        for bucket in buckets.into_iter().rev() {
            let mut pos = heads[bucket];
            while pos != usize::MAX {
                list.push(nodes[pos].0);
                pos = nodes[pos].1;
            }
        }
    }
    list
}
fn start_point(paths: &[ExtrusionPath], closed: bool) -> Point {
    let mut start = paths[0].polyline.points[0].xy();
    if !closed {
        let mut points = Vec::<(Point, usize, bool)>::new();
        for path in paths {
            for p in [path.polyline.points[0].xy(), path.polyline.points.last().unwrap().xy()] {
                let overhang = path.role == ExtrusionRole::OverhangPerimeter;
                if let Some(entry) = points.iter_mut().find(|v| v.0 == p) {
                    entry.1 += 1;
                    entry.2 |= overhang
                } else {
                    points.push((p, 1, overhang))
                }
            }
        }
        for (p, count, overhang) in hash_order(points, |(p, _, _)| ((89 * 31 + p.x) * 31 + p.y) as usize) {
            if count == 1 {
                start = p;
                if !overhang {
                    break;
                }
            }
        }
    }
    start
}
impl PerimeterGenerator<'_> {
    fn wall_paths(
        &self,
        line: &ExtrusionLine,
        contour: bool,
        support: &mut Support<'_>,
    ) -> Result<Vec<ExtrusionPath>, FlowError> {
        let (role, flow) = if line.inset == 0 {
            (ExtrusionRole::ExternalPerimeter, self.outer)
        } else {
            (ExtrusionRole::Perimeter, self.inner)
        };
        let reverse = self.region.overhang_reverse && self.layer % 2 == 1 && self.layer > self.object.raft_layers;
        let Some(grown) = &support.grown else {
            if reverse {
                support.steep = [true; 2]
            }
            return thick_polyline_to_multi_path(&line.to_thick_polyline(), role, flow, self.scale);
        };
        let mut bbox = BoundingBox::from_points(&line.to_points(), true);
        bbox.offset(self.scale.scaled_epsilon());
        let lower = clip_all_to_bbox(grown, bbox, false)
            .into_iter()
            .map(|p| p.points.into_iter().map(|q| z::Point64::new_z(q.x, q.y, 0)).collect())
            .collect();
        let mut paths = vec![];
        for part in clip(line, &lower, z::ClipType::Intersection) {
            paths.extend(thick_polyline_to_multi_path(&part, role, flow, self.scale)?)
        }
        let steep = &mut support.steep[usize::from(!contour)];
        if reverse && support.fuzzy.contour && (contour || support.fuzzy.hole) {
            *steep = true
        }
        if reverse && !*steep {
            let mut groups: Vec<_> = paths.iter().collect();
            groups.sort_by(|a, b| a.width.total_cmp(&b.width));
            for group in groups.chunk_by(|a, b| a.width == b.width) {
                let width = group[0].width as f64;
                let threshold = self.region.overhang_reverse_threshold.abs_value(width);
                let lines: Vec<_> = group.iter().map(|p| p.polyline.to_polyline()).collect();
                let mut bbox = BoundingBox::default();
                for line in &lines {
                    for &p in &line.points {
                        bbox.merge(p)
                    }
                }
                let chopped = clip_all_to_bbox(support.lower, bbox, true);
                if threshold < EPSILON
                    || !diff_pl(
                        &lines,
                        &offset(&chopped, self.scale.scale(threshold - 0.5 * width) as f32, Join::MITER),
                    )
                    .is_empty()
                {
                    *steep = true;
                    break;
                }
            }
        }
        for part in clip(line, &lower, z::ClipType::Difference) {
            paths.extend(thick_polyline_to_multi_path(
                &part,
                ExtrusionRole::OverhangPerimeter,
                self.overhang,
                self.scale,
            )?)
        }
        if !paths.is_empty() {
            let start = start_point(&paths, line.closed);
            chain_and_reorder_extrusion_paths(&mut paths, Some(start), self.scale);
            if reverse && paths.iter().any(|p| p.role == ExtrusionRole::OverhangPerimeter) {
                *steep = true
            }
        }
        Ok(paths)
    }
    pub fn process_arachne(&self) -> Result<Perimeters, PerimeterError> {
        let mut support = self.support();
        let s = self.scale;
        let cfg = self.region;
        let mut out = Perimeters::default();
        let es = self.outer.scaled_spacing(s);
        let ew = self.outer.scaled_width(s);
        let inner = self.inner.scaled_spacing(s);
        let between = s.scaled_f32(0.5 * (self.inner.spacing + self.outer.spacing));
        let precise = cfg.precise_outer_wall && cfg.wall_sequence == WallSequence::InnerOuter;
        let brim = self.layer == 0 && super::brim_puts_outer_walls_first(self.object.brim_type, self.object.brim_width);
        let outer = brim
            || cfg.wall_sequence == WallSequence::OuterInner
            || self.layer > 0 && cfg.wall_sequence == WallSequence::InnerOuterInner;
        let resolution = s.scale(self.print.resolution.max(EPSILON));
        let tolerance = if self.print.enable_arc_fitting == ArcFittingMode::Enabled && !support.fuzzy.contour {
            0.2 * resolution
        } else {
            resolution
        };
        let mut params = WallParams::from_config(self.layer, self.object, self.print, s)
            .ok_or(FlowError::Missing("nozzle_diameter"))?;
        params.is_top_or_bottom_layer = self.upper.is_none() || self.layer == self.object.raft_layers;
        let all = self.counterbores(&mut out.fill);
        for surface in all.iter() {
            let mut count = cfg.wall_loops + i32::from(surface.extra_perimeters);
            if cfg.alternate_extra_wall && self.layer % 2 == 1 && !self.spiral && cfg.sparse_infill_density as i32 > 0 {
                count += 1
            }
            if self.layer == self.object.raft_layers && cfg.only_one_wall_first_layer && cfg.bottom_shell_layers > 0 {
                count = 1
            }
            let requested = count;
            if cfg.only_one_wall_top && cfg.top_shell_layers > 0 {
                count = count.min(1)
            }
            let mut p = surface.expolygon.clone();
            p.douglas_peucker(tolerance);
            let last = offset_ex(&union(&p), -(ew - es) as f32 / if precise { 1. } else { 2. }, Join::MITER);
            let polygons: Vec<_> = last.iter().flat_map(ExPolygon::contours).cloned().collect();
            let inset = if precise { -(ew / 2 - es / 2) } else { 0 };
            let mut walls = WallToolPaths::generate(
                &polygons,
                [es, inner],
                count.max(0) as usize,
                inset,
                self.layer_height,
                &params,
                s,
            )?;
            let mut fill = union_ex(&walls.inner_contour);
            let mut top = vec![];
            if requested > count && self.upper.is_some() {
                (walls, fill, top) = self.top_walls(&last, requested as usize, inset, &params, walls, fill)?;
            }
            let n = walls.toolpaths.len();
            if !outer {
                walls.toolpaths.reverse()
            }
            let lines: Vec<_> = walls.toolpaths.iter().flatten().collect();
            let mut ordered: Vec<_> = order(&lines, outer).into_iter().map(|i| lines[i]).collect();
            if cfg.wall_sequence == WallSequence::InnerOuterInner && self.layer > 0 && ordered.len() > 2 {
                proximity(&mut ordered, (es + inner) / 2, inner)
            }
            let mut entities = vec![];
            support.steep = [false; 2];
            for line in &ordered {
                let contour = line.is_contour();
                let mut line = std::borrow::Cow::Borrowed(*line);
                if support.fuzzy.contour || support.fuzzy.hole {
                    let apply = !line.closed || contour;
                    support.fuzzy.line(line.to_mut(), apply);
                }
                let mut paths = self.wall_paths(&line, contour, &mut support)?;
                if paths.is_empty() {
                    continue;
                }
                let inset_idx = line.inset as i32;
                if line.closed {
                    let l = ExtrusionLoop {
                        paths,
                        inset_idx,
                        loop_role: if contour { 0 } else { ExtrusionLoop::HOLE },
                        ..Default::default()
                    };
                    let ccw =
                        (cfg.wall_direction == WallDirection::CounterClockwise) == (contour || ordered.len() == 2);
                    let reverse = l.polygon().is_counter_clockwise() != ccw;
                    let mut e = ExtrusionEntity::Loop(l);
                    if reverse {
                        e.reverse()
                    }
                    entities.push(e);
                    if !contour && ordered.len() == 2 && cfg.wall_sequence != WallSequence::OuterInner && !brim {
                        entities.reverse()
                    }
                } else {
                    while !paths.is_empty() {
                        let cut = paths
                            .windows(2)
                            .position(|p| p[0].polyline.points.last() != p[1].polyline.points.first())
                            .map_or(paths.len(), |i| i + 1);
                        let rest = paths.split_off(cut);
                        entities.push(ExtrusionEntity::MultiPath { paths, can_reverse: true, inset_idx });
                        paths = rest;
                    }
                }
            }
            self.reorient(&mut entities, support.steep);
            self.defer(&mut entities);
            if !entities.is_empty() {
                out.loops
                    .entities
                    .push(ExtrusionEntity::Collection(ExtrusionEntityCollection { entities, ..Default::default() }))
            }

            let spacing = if n == 1 { between } else { inner };
            if offset_ex(&fill, -(spacing as f32 / 2.), Join::MITER).is_empty() {
                fill.clear();
            }
            let inset = match n {
                0 => 0,
                1 => es,
                _ => inner,
            };
            let top_overlap = s.scaled(s.unscaled(inset) * cfg.top_bottom_infill_wall_overlap / 100.);
            let overlap = if params.is_top_or_bottom_layer {
                top_overlap
            } else {
                s.scaled(s.unscaled(inset) * cfg.infill_wall_overlap / 100.)
            };
            let mut pp = vec![];
            for p in &mut fill {
                p.douglas_peucker(resolution);
                pp.extend(union(p))
            }
            let rest = union_ex(&pp);
            let min = (self.solid.scaled_spacing(s) as f64 * 0.6) as Coord;
            let mut infill = offset2_ex(&rest, -(min as f32 / 2.), overlap as f32 + min as f32 / 2., Join::MITER);
            let mut without = offset2_ex(&rest, -(min as f32 / 2.), min as f32 / 2., Join::MITER);
            if !top.is_empty() {
                infill = union_ex_pair(&infill, &offset_ex(&top, top_overlap as f32, Join::MITER));
                without = union_ex_pair(&without, &top)
            }
            self.append_fill(&mut out, infill, support.grown.as_deref())?;
            out.no_overlap.extend(without);
        }
        Ok(out)
    }
}

fn touches(a: &ExtrusionLine, b: &ExtrusionLine, limit: Coord) -> bool {
    let one_way = |a: &ExtrusionLine, b: &ExtrusionLine| {
        a.junctions.iter().any(|j| {
            b.junctions.windows(2).any(|pair| {
                let (u, v) = (pair[0], pair[1]);
                let delta = v.p - u.p;
                let l2 = delta.norm_squared();
                let t = if l2 > 0. { ((j.p - u.p).dot(delta) / l2).clamp(0., 1.) } else { 0. };
                let width = u.width as f64 + t * (v.width - u.width) as f64;
                let x = u.p.x as f64 + t * delta.x as f64 - j.p.x as f64;
                let y = u.p.y as f64 + t * delta.y as f64 - j.p.y as f64;
                (x * x + y * y).sqrt() <= (limit as f64).max(0.5 * (width + j.width as f64))
            })
        })
    };
    one_way(a, b) || one_way(b, a)
}
fn proximity(lines: &mut Vec<&ExtrusionLine>, external: Coord, internal: Coord) {
    lines.sort_by_key(|l| !(l.inset == 0 && l.is_contour()));
    let mut used = vec![false; lines.len()];
    let mut result = vec![];
    for root in 0..lines.len() {
        if used[root] || lines[root].inset != 0 {
            continue;
        }
        let mut outer = vec![root];
        let mut first = vec![];
        let mut i = 0;
        while i < outer.len() {
            let neighbors = lines
                .iter()
                .enumerate()
                .filter_map(|(id, l)| (l.inset == 1 && touches(lines[outer[i]], l, external)).then_some(id));
            for id in hash_order(neighbors, |id| id) {
                let l = lines[id];
                if !first.contains(&id) {
                    first.push(id);
                    for (k, other) in lines.iter().enumerate() {
                        if other.inset == 0 && !used[k] && !outer.contains(&k) && touches(other, l, external) {
                            outer.push(k)
                        }
                    }
                }
            }
            i += 1;
        }
        outer.sort_by_key(|&i| !lines[i].closed || lines[i].is_contour());
        for i in outer {
            used[i] = true;
            result.push(lines[i])
        }
        let mut level = first;
        let mut depth = 1;
        while !level.is_empty() {
            let longest =
                level.iter().enumerate().min_by_key(|&(_, &id)| std::cmp::Reverse(lines[id].length())).unwrap().0;
            let target = if depth == 1 { level.len() - 1 } else { 0 };
            level.swap(longest, target);
            for &id in &level {
                if !used[id] {
                    result.push(lines[id]);
                    used[id] = true
                }
            }
            depth += 1;
            let mut next = vec![];
            for id in hash_order(level, |id| id) {
                for (k, l) in lines.iter().enumerate() {
                    if l.inset == depth && !next.contains(&k) && touches(lines[id], l, internal) {
                        next.push(k)
                    }
                }
            }
            level = hash_order(next, |id| id);
            level.retain(|&id| !used[id]);
        }
    }
    result.extend(lines.iter().enumerate().filter_map(|(i, &l)| (!used[i]).then_some(l)));
    let mut pos = 0;
    while pos < result.len() {
        let mut outer = false;
        let mut first = false;
        let mut second = None;
        let mut end = result.len();
        for (i, l) in result.iter().enumerate().skip(pos) {
            match l.inset {
                0 if outer && first => {
                    end = i;
                    break;
                }
                0 => outer = true,
                1 if outer => first = true,
                2 if outer && second.is_none() => second = Some(i),
                _ => {}
            }
        }
        if let Some(mid) = second.filter(|_| first) {
            result[mid..end].reverse();
            result[pos..end].rotate_right(end - mid)
        }
        pos = end;
    }
    *lines = result;
}

mod top;
