//! SupportCommon.cpp. Fill support layers in print order.
use crate::{GeneratorLayer as G, Kind, SupportLayer, SupportParameters as Params};
use orca_config::enums::InfillPattern as Pattern;
use orca_fill::{Fill, FillParams, SurfaceFillOrder, SweepLayer};
use orca_geometry::*;
use orca_slicer::slicing::SlicingParameters;
use orca_toolpath::{
    ExtrusionAttributes as Attr, ExtrusionEntity as Entity, ExtrusionEntityCollection as Collection,
    ExtrusionRole as Role, Flow, FlowError,
};
use rayon::prelude::*;
const SCALE: Scale = Scale::Standard;

struct Filler {
    pattern: Pattern,
    flow: Flow,
    spacing: f64,
    density: f32,
    angle: f32,
    role: Role,
    ironing: Option<(usize, f64)>,
}
impl Filler {
    fn attributes(&self) -> Result<Attr, FlowError> {
        Ok(Attr {
            role: self.role,
            mm3_per_mm: self.flow.mm3_per_mm()?,
            width: self.flow.width,
            height: self.flow.height,
        })
    }
    fn fill(&self, out: &mut Vec<Entity>, regions: Vec<ExPolygon>) -> Result<(), FlowError> {
        self.fill_with_bounds(out, regions, false)
    }
    fn fill_with_bounds(&self, out: &mut Vec<Entity>, regions: Vec<ExPolygon>, local: bool) -> Result<(), FlowError> {
        self.fill_ordered(out, regions, local, false)
    }
    fn fill_ordered(
        &self,
        out: &mut Vec<Entity>,
        regions: Vec<ExPolygon>,
        local: bool,
        dont_sort: bool,
    ) -> Result<(), FlowError> {
        let attrs = self.attributes()?;
        let layer = self.ironing.map_or(usize::from(self.pattern == Pattern::Grid), |v| v.0);
        self.lines(regions, local, dont_sort, layer, |lines| attrs.append_paths(out, &lines, true));
        Ok(())
    }
    fn lines(
        &self,
        regions: Vec<ExPolygon>,
        local: bool,
        dont_sort: bool,
        layer: usize,
        mut emit: impl FnMut(Vec<Polyline>),
    ) {
        let mut f = Fill { spacing: self.spacing, overlap: 0., loop_clipping: 0, scale: SCALE };
        let params = FillParams {
            density: self.density,
            anchor_length: 1000.,
            anchor_length_max: 1000.,
            dont_sort,
            multiline: 1,
            order: SurfaceFillOrder::Default,
            dont_adjust: true,
            smooth_factor: 0.,
            resolution: 0.0125,
        };
        let z = self.ironing.map_or(0., |v| v.1);
        let mut sweep = SweepLayer {
            pattern: self.pattern,
            angle: self.angle,
            layer,
            z,
            bounds: BoundingBox::new(Point::new(-1000000, -1000000), Point::new(1000000, 1000000)),
            lattice_angles: [0.; 2],
            overhang_angle: 0.,
            link_max_length: if self.ironing.is_some() { SCALE.scaled(3. * self.spacing) } else { 0 },
            horizontal_move: 0.,
            symmetry_axis: None,
        };
        for ex in regions {
            if local {
                sweep.bounds = ex.extents();
            }
            let lines = match self.pattern {
                Pattern::Concentric => f.concentric(&ex, params),
                Pattern::SpiralInset => f.spiral_inset(&ex, params),
                Pattern::Honeycomb => f.honeycomb(&ex, params, self.angle, layer, Point::default()),
                Pattern::SupportBase => f.support_base(&ex, params, self.angle, sweep.bounds.center()),
                _ => f.rectilinear(&ex, params, sweep),
            };
            emit(lines);
        }
    }
    fn sheath(&self, out: &mut Vec<Entity>, paths: &[Polygon], wall: bool, group: bool) -> Result<(), FlowError> {
        if paths.is_empty() {
            return Ok(());
        }
        if !wall {
            return self.fill(out, closing_ex(paths, 100., 100., Join::MITER));
        }
        let spacing = self.flow.scaled_spacing(SCALE) as f64;
        let shrink = 100. + 0.5 * self.flow.scaled_width(SCALE) as f32;
        let mut attr = self.attributes()?;
        attr.role = Role::SupportMaterial;
        for ex in closing_ex(paths, 100., shrink, Join::MITER) {
            let mut entities = Vec::new();
            for (i, ring) in ex.contours().enumerate() {
                let mut line = Polyline::new(ring.points.clone());
                line.points.push(line.points[0]);
                if i > 0 {
                    line.reverse();
                }
                line.clip_end(spacing * 0.15);
                attr.append_paths(&mut entities, &[line], true);
            }
            self.fill(&mut entities, offset_ex(std::slice::from_ref(&ex), (-0.4 * spacing) as f32, Join::MITER))?;
            if group && !entities.is_empty() {
                out.push(Entity::Collection(Collection { entities, no_sort: true, ..Default::default() }));
            } else {
                out.extend(entities);
            }
        }
        Ok(())
    }
}

pub struct LayerGroups<'a> {
    pub raft: &'a [G],
    pub bottom: &'a mut [G],
    pub top: &'a mut [G],
    pub base: &'a mut [G],
    pub interfaces: &'a mut [G],
    pub transitions: &'a mut [G],
}
impl LayerGroups<'_> {
    fn list(&mut self, group: usize) -> &mut [G] {
        match group {
            0 => self.bottom,
            1 => self.top,
            2 => self.interfaces,
            3 => self.transitions,
            _ => self.base,
        }
    }
    /// Takes the layer of a group that prints at `z`. `put_back` returns it with the areas it was merged with.
    fn take(&mut self, group: usize, z: f64) -> Part {
        let layers = self.list(group);
        let j = layers.partition_point(|l| l.print_z < z - EPSILON);
        match layers.get_mut(j).filter(|l| l.print_z < z + EPSILON) {
            Some(l) => Part { layer: std::mem::take(l), source: Some((group, j)) },
            None => Part::default(),
        }
    }
    fn put_back(&mut self, part: Part) {
        if let Some((group, j)) = part.source {
            self.list(group)[j] = part.layer;
        }
    }
}

#[derive(Default)]
struct Part {
    layer: G,
    /// Its group and index there.
    source: Option<(usize, usize)>,
}
impl std::ops::Deref for Part {
    type Target = G;
    fn deref(&self) -> &G {
        &self.layer
    }
}
impl std::ops::DerefMut for Part {
    fn deref_mut(&mut self) -> &mut G {
        &mut self.layer
    }
}
fn compatible(a: &G, b: &G) -> bool {
    !a.polygons.is_empty()
        && !b.polygons.is_empty()
        && (a.height - b.height).abs() < EPSILON
        && a.bridging == b.bridging
}
fn merge(a: &mut G, b: &mut G) {
    a.polygons.append(&mut b.polygons);
    a.polygons = union_safety_offset(&a.polygons);
}
fn as_base(base: &mut Part, other: &mut Part) {
    if compatible(base, other) {
        merge(base, other);
    } else if base.polygons.is_empty() && !other.bridging {
        std::mem::swap(base, other);
    }
}

impl Params {
    fn raft_paths(
        &self,
        p: &SlicingParameters,
        i: usize,
        l: &mut SupportLayer,
        raft: &G,
        intermediate: &[G],
    ) -> Result<(), FlowError> {
        let out = &mut l.fills.entities;
        let base = i < p.base_raft_layers;
        let trees = intermediate
            .get(i)
            .filter(|g| i > 0 && (g.print_z - l.print_z).abs() < EPSILON)
            .map_or(&[][..], |g| &g.polygons[..]);
        let trim = |ps: &[Polygon]| if trees.is_empty() { ps.to_vec() } else { diff(ps, trees) };
        if i > 0 {
            let paths = if base { &raft.polygons[..] } else { raft.contact.as_deref().unwrap_or_default() };
            let flow = Flow::new(self.base.width, raft.height as f32, self.base.nozzle_diameter)?;
            Filler {
                pattern: self.base_pattern,
                flow,
                spacing: self.base.spacing as f64,
                density: self.density as f32,
                angle: self.raft_base_angle,
                role: Role::SupportMaterial,
                ironing: None,
            }
            .sheath(out, &trim(paths), self.sheath, false)?;
            if !trees.is_empty() {
                organic_paths(out, trees, flow, self.double_wall_area)?
            }
        }
        if i == 0 || !base {
            let (flow, spacing, density, angle) = if i == 0 {
                (self.first, self.first.spacing, self.first_density, self.raft_first_angle)
            } else {
                (
                    Flow::new(self.raft.width, raft.height as f32, self.raft.nozzle_diameter)?,
                    self.base.spacing,
                    self.raft_density as f32,
                    self.raft_interface_angle(l.interface_id),
                )
            };
            let role = if base { Role::SupportMaterial } else { Role::SupportMaterialInterface };
            Filler { pattern: self.raft_pattern, flow, spacing: spacing as f64, density, angle, role, ironing: None }
                .sheath(out, &trim(&raft.polygons), i == 0, i == 0)?;
        }
        Ok(())
    }
    pub fn toolpaths(
        &self,
        p: &SlicingParameters,
        layers: &mut [SupportLayer],
        mut groups: LayerGroups,
    ) -> Result<(), FlowError> {
        let mut iron = vec![];
        let mut unfinished = vec![];
        let top_enabled = self.counts.top > 0;
        let bottom_enabled = self.counts.bottom > 0;
        let transition_density = if top_enabled || !bottom_enabled { self.top_density } else { self.bottom_density };
        let first = p.raft_layers().saturating_sub(1).min(layers.len());
        for (i, l) in layers[..first].iter_mut().enumerate() {
            self.raft_paths(p, i, l, &groups.raft[i], groups.base)?;
        }
        let taken: Vec<_> =
            layers[first..].iter().map(|l| [0, 1, 2, 3, 4].map(|group| groups.take(group, l.print_z))).collect();
        let generate = |(k, (l, parts)): (usize, (&mut SupportLayer, [Part; 5]))| {
            let i = first + k;
            let [mut bottom, mut top, mut dense, mut transition, mut base] = parts;
            let (mut iron, mut unfinished) = (None, vec![]);
            let raft = p.interface_raft_layers > 0
                && top.kind == Kind::TopContact
                && (top.print_z - p.raft_contact_top_z).abs() < EPSILON;
            let angle = self.support_interface_angle(l.interface_id);
            let base_angle = if self.alternate && i % 2 == 1 { self.interface_angle } else { self.base_angle };
            let mut paths: [Vec<Entity>; 5] = Default::default();
            let mut top_clip = None;
            if top_enabled {
                if self.ironing && !top.polygons.is_empty() {
                    iron = Some((i, angle, top.polygons.clone()));
                }
                if self.interface_loops && !top.polygons.is_empty() {
                    top_clip = Some(contact_loops(&top, self.interface, &mut paths[1])?);
                }
                if !raft && compatible(&top, &dense) {
                    if let Some(ps) = &mut top_clip {
                        ps.extend_from_slice(&dense.polygons);
                        *ps = union_safety_offset(ps);
                    }
                    merge(&mut top, &mut dense);
                }
            } else if self.can_merge && !raft {
                as_base(&mut base, &mut top);
            }
            let mut bottom_clip = None;

            let organic = self.style == orca_config::enums::SupportMaterialStyle::TreeOrganic;
            if organic {
                bottom_clip = Some(Vec::new())
            } else if !bottom_enabled && self.can_merge {
                as_base(&mut base, &mut bottom);
            } else if !raft && compatible(&bottom, &top) {
                if top_enabled && bottom_enabled {
                    if let Some(ps) = &mut top_clip {
                        ps.extend_from_slice(&bottom.polygons);
                        *ps = union_safety_offset(ps);
                    }
                    merge(&mut top, &mut bottom);
                } else if bottom_enabled {
                    top_clip = Some(diff(&top.polygons, &bottom.polygons));
                } else {
                    bottom_clip = Some(diff(&bottom.polygons, &top.polygons));
                }
            } else if compatible(&bottom, &dense) {
                if bottom_enabled && dense.kind == Kind::BottomInterface {
                    merge(&mut bottom, &mut dense);
                } else {
                    bottom_clip = Some(diff(&bottom.polygons, &dense.polygons));
                }
            }

            let keepout = if organic
                && p.zero_gap_interface_top
                && !self.can_merge
                && (!base.polygons.is_empty() || !transition.polygons.is_empty())
            {
                let mut ps = top_clip.as_ref().unwrap_or(&top.polygons).clone();
                ps.extend_from_slice(&dense.polygons);
                let margin = self.base.scaled_width(SCALE).max(self.interface.scaled_width(SCALE));
                offset(&ps, margin as f32, Join::MITER)
            } else {
                vec![]
            };
            let clipped_base = (!keepout.is_empty()).then(|| diff(&base.polygons, &keepout));
            let clipped_transition = (!keepout.is_empty()).then(|| diff(&transition.polygons, &keepout));
            let base_paths = clipped_base.as_ref().unwrap_or(&base.polygons);
            let transition_paths = clipped_transition.as_ref().unwrap_or(&transition.polygons);
            for (j, part) in [&bottom, &top, &dense].into_iter().enumerate() {
                let polys = match j {
                    0 => bottom_clip.as_ref(),
                    1 => top_clip.as_ref(),
                    _ => None,
                }
                .unwrap_or(&part.polygons);
                if polys.is_empty() {
                    continue;
                }
                let is_raft = j == 1 && raft;
                let below = j == 0 || part.kind == Kind::BottomInterface;
                let as_base = !is_raft && !(if below { bottom_enabled } else { top_enabled });
                let (source, density, direction, role) = if is_raft {
                    (
                        self.raft,
                        self.raft_density,
                        self.raft_interface_angle(l.interface_id),
                        Role::SupportMaterialInterface,
                    )
                } else if as_base {
                    (self.base, self.density, base_angle, Role::SupportMaterial)
                } else {
                    (
                        self.interface,
                        if below { self.bottom_density } else { self.top_density },
                        angle,
                        Role::SupportMaterialInterface,
                    )
                };
                let flow = if part.bridging {
                    Flow::bridging_flow(part.height as f32, self.bottom.nozzle_diameter)
                } else {
                    source.with_height(part.height as f32)?
                };
                let pattern = if is_raft && !top_enabled && i == p.raft_layers().saturating_sub(1) {
                    self.raft_pattern
                } else {
                    self.contact_pattern
                };
                Filler {
                    pattern,
                    flow,
                    spacing: source.spacing as f64,
                    density: density as f32,
                    angle: direction,
                    role,
                    ironing: None,
                }
                .fill(&mut paths[j], union_safety_offset_ex(polys))?;
            }
            if !transition_paths.is_empty() {
                let pattern =
                    if transition_density > 0.95 || self.sheath { Pattern::Rectilinear } else { Pattern::SupportBase };
                Filler {
                    pattern,
                    flow: self.base.with_height(transition.height as f32)?,
                    spacing: self.interface.spacing as f64,
                    density: transition_density as f32,
                    angle,
                    role: Role::SupportMaterial,
                    ironing: None,
                }
                .fill(&mut paths[3], union_safety_offset_ex(transition_paths))?;
            }
            if !base_paths.is_empty() {
                let first = self.belt.is_none() && base.bottom_z < EPSILON;
                let (pattern, flow, spacing, density, angle) = if first {
                    (Pattern::Rectilinear, self.first, self.first.spacing, self.first_density, self.interface_angle)
                } else {
                    (
                        self.base_pattern,
                        self.base.with_height(base.height as f32)?,
                        self.base.spacing,
                        self.density as f32,
                        base_angle,
                    )
                };
                if !first && self.organic_walls {
                    organic_paths(&mut paths[4], base_paths, flow, self.double_wall_area)?
                } else {
                    Filler {
                        pattern,
                        flow,
                        spacing: spacing as f64,
                        density,
                        angle,
                        role: Role::SupportMaterial,
                        ironing: None,
                    }
                    .sheath(&mut paths[4], base_paths, first || self.sheath, first)?;
                }
            }
            if !base_paths.is_empty() && !transition_paths.is_empty() && compatible(&base, &transition) {
                merge(&mut base, &mut transition);
                let extra = std::mem::take(&mut paths[3]);
                paths[4].extend(extra);
            }
            let parts = [bottom, top, dense, transition, base];
            let mut order = [0, 1, 2, 3, 4];
            order.sort_by(|&a, &b| parts[b].height.total_cmp(&parts[a].height));
            let mut polygons = Vec::new();
            for j in order {
                polygons.extend_from_slice(&parts[j].polygons);
                if let Some(source) = parts[j].source {
                    unfinished.push((i, source, std::mem::take(&mut paths[j])));
                }
            }
            l.islands = union_ex(&polygons);
            Ok((parts, iron, unfinished))
        };
        let layers_with_parts = layers[first..].par_iter_mut().zip(taken).enumerate();
        for layer in layers_with_parts.map(generate).collect::<Vec<Result<_, FlowError>>>() {
            let (parts, ironed, sources) = layer?;
            iron.extend(ironed);
            unfinished.extend(sources);
            for part in parts {
                groups.put_back(part);
            }
        }
        // The overlaps below a layer include what those layers were merged with.
        let finished: Vec<_> = unfinished
            .into_par_iter()
            .map(|(i, (group, j), mut paths)| {
                let part = &[&*groups.bottom, groups.top, groups.interfaces, groups.transitions, groups.base][group][j];
                modulate(&mut paths, part, &groups).map(|()| (i, paths))
            })
            .collect();
        for layer in finished {
            let (i, mut paths) = layer?;
            layers[i].fills.entities.append(&mut paths);
        }
        for (i, angle, paths) in iron {
            let mut regions = union_safety_offset_ex(&paths);
            let z = layers[i].print_z;
            if let Some(upper) = layers.get(i + 1)
                && !upper.islands.is_empty()
                && upper.print_z - upper.height <= z + EPSILON
            {
                regions = diff_ex(&regions, &upper.islands);
            }
            Filler {
                pattern: self.ironing_pattern,
                flow: self.ironing_flow,
                spacing: self.ironing_spacing as f64,
                density: 1.,
                angle,
                role: Role::Ironing,
                ironing: Some((i, z)),
            }
            .fill(&mut layers[i].fills.entities, regions)?;
        }
        Ok(())
    }
}

fn modulate(paths: &mut Vec<Entity>, part: &G, groups: &LayerGroups) -> Result<(), FlowError> {
    let Some(Entity::Path(first)) = paths.first() else {
        return Ok(());
    };
    fn below<'a>(layers: &'a [G], part: &G) -> impl Iterator<Item = &'a G> {
        let end = layers.partition_point(|l| l.print_z < part.print_z - EPSILON);
        let bottom = part.bottom_print_z() + EPSILON;
        layers[..end].iter().rev().take_while(move |l| l.print_z > bottom)
    }
    let mut overlaps: Vec<_> = below(groups.top, part).collect();
    if part.kind == Kind::BottomContact {
        for layers in [&*groups.base, &*groups.interfaces, &*groups.transitions] {
            overlaps.extend(below(layers, part));
        }
    }
    if overlaps.is_empty() {
        return Ok(());
    }
    overlaps.sort_by(|a, b| {
        a.print_z.total_cmp(&b.print_z).then(b.height.total_cmp(&a.height)).then(b.bridging.cmp(&a.bridging))
    });
    let original = Attr { role: first.role, mm3_per_mm: first.mm3_per_mm, width: first.width, height: first.height };
    let mut ends = vec![];
    let mut lines = vec![];
    for path in paths.drain(..) {
        let Entity::Path(path) = path else { unreachable!() };
        let points: Vec<_> = path.polyline.points.iter().map(|p| Point::new(p.x, p.y)).collect();
        ends.push((points[0], *points.last().unwrap()));
        lines.push(Polyline::new(points));
    }
    let mut pieces = Vec::new();
    for other in overlaps.into_iter().rev() {
        let trim = offset(&union_ex(&other.polygons), SCALE.scale(0.5 * original.width as f64) as f32, Join::MITER);
        let height = (part.print_z - other.print_z) as f32;
        let mm3_per_mm = Flow::new(original.width, height, -1.)?.mm3_per_mm()?;
        pieces.push((Attr { height, mm3_per_mm, ..original }, intersection_pl(&lines, &trim)));
        lines = diff_pl(&lines, &trim);
    }
    pieces.reverse();
    pieces.push((original, lines));
    let mut fragments = Vec::new();
    let mut map = ClosestPointInRadiusLookup::new(7);
    for (attr, lines) in pieces {
        for line in lines {
            if line.points.len() < 2 {
                continue;
            }
            let id = fragments.len() * 2;
            map.insert(id, line.points[0]);
            map.insert(id + 1, *line.points.last().unwrap());
            fragments.push((attr, line));
        }
    }
    for (mut point, end) in ends {
        let mut parts = Vec::<orca_toolpath::ExtrusionPath>::new();
        while let Some((id, _)) = map.find(point) {
            let (attr, line) = &mut fragments[id / 2];
            map.erase(id & !1, line.points[0]);
            map.erase(id | 1, *line.points.last().unwrap());
            if id % 2 == 1 {
                line.reverse();
            }
            line.points[0] = point;
            point = *line.points.last().unwrap();
            let path = attr.path(line);
            if let Some(last) = parts.last_mut()
                && last.height == attr.height
                && last.mm3_per_mm == attr.mm3_per_mm
            {
                last.polyline.points.pop();
                last.polyline.points.extend(path.polyline.points);
            } else {
                parts.push(path);
            }
            line.points.clear();
            if point == end {
                break;
            }
        }
        match parts.len() {
            0 => (),
            1 => paths.push(Entity::Path(parts.pop().unwrap())),
            _ => paths.push(Entity::MultiPath { paths: parts, can_reverse: true, inset_idx: -1 }),
        }
    }
    for (attr, line) in fragments {
        if line.is_valid() {
            paths.push(Entity::Path(attr.path(&line)));
        }
    }
    Ok(())
}

/// Cut small hexagons out of the top contour to make the contact break away.
fn contact_loops(top: &G, source: Flow, out: &mut Vec<Entity>) -> Result<Vec<Polygon>, FlowError> {
    let flow = source.with_height(top.height as f32)?;
    let radius = 1.5 * source.scaled_width(SCALE) as f64;
    let distance = radius * 3.;
    let separation = (distance - SCALE.scaled_epsilon()) as i64;
    let hex: Vec<_> = (0..6)
        .map(|i| {
            let angle = i as f64 * std::f64::consts::PI / 3.;
            Point::new((radius * angle.cos()).round() as i64, (radius * angle.sin()).round() as i64)
        })
        .collect();
    let half = 0.5 * flow.scaled_width(SCALE) as f32;
    let overhang = top.overhang.as_deref().unwrap_or_default();
    let margin = offset(&union_ex(overhang), half, Join::MITER);
    let mut contours = vec![];
    let mut circles = vec![];
    for ex in offset_ex(&union_ex(&top.polygons), -half, Join::MITER) {
        let mut centers = vec![];
        let mut last = Point::new(0, 0);
        for p in ex.contours() {
            if intersection_pl(&p.split_at_index(0).unwrap(), &margin).is_empty() {
                continue;
            }
            if centers.is_empty() {
                last = p.points[0];
                centers.push(last);
            }
            for edge in p.points.windows(2) {
                let start = edge[0];
                let v = edge[1] - start;
                let mut t0 = 0.;
                loop {
                    let u = start - last;
                    let a = v.norm_squared();
                    let b = 2. * v.dot(u);
                    let c = u.norm_squared() - distance * distance;
                    let disc = b * b - 4. * a * c;
                    if disc > 0. {
                        let t1 = (-b - disc.sqrt()) / (2. * a);
                        let t2 = (-b + disc.sqrt()) / (2. * a);
                        let t = if t0 <= t1 {
                            t0
                        } else if t2 <= 1. {
                            t2
                        } else {
                            break;
                        };
                        let next = start + Point::new((v.x as f64 * t) as i64, (v.y as f64 * t) as i64);
                        if next == last {
                            break;
                        }
                        last = next;
                        t0 = t;
                        if centers.iter().any(|&p| (p - last).norm_squared() < (separation as f64).powi(2)) {
                            continue;
                        }
                    } else {
                        last = start;
                    }
                    centers.push(last);
                    break;
                }
            }
            contours.push(p.clone());
            for &center in &centers {
                circles.push(Polygon { points: hex.iter().map(|&p| p + center).collect() });
            }
        }
    }
    let loops = diff(&contours, &circles);
    let mut splits = std::collections::HashMap::<Point, Option<usize>>::new();
    let lines: Vec<_> = loops
        .iter()
        .map(|p| {
            splits.insert(p.points[0], None);
            p.split_at_index(0).unwrap()
        })
        .collect();
    let mut lines = intersection_pl(&lines, &offset(overhang, 1_500_000., Join::MITER));
    for i in 0..lines.len() {
        let pts = &lines[i].points;
        let Some(pt) = [pts[0], *pts.last().unwrap()].into_iter().find(|p| splits.contains_key(p)) else { continue };
        let entry = splits.get_mut(&pt).unwrap();
        if let Some(j) = *entry {
            let mut second = std::mem::take(&mut lines[i].points);
            let first = &mut lines[j].points;
            if first[0] == pt {
                first.reverse();
            }
            if second[0] != pt {
                second.reverse();
            }
            first.extend_from_slice(&second[1..]);
        } else {
            *entry = Some(i);
        }
    }
    lines.retain(|l| l.points.len() >= 2);
    let clip = offset_lines(&lines, (radius * 1.1) as f32, Join::SQUARE, EndType::Butt, 0.);
    Attr {
        role: Role::SupportMaterialInterface,
        mm3_per_mm: flow.mm3_per_mm()?,
        width: flow.width,
        height: flow.height,
    }
    .append_paths(out, &lines, true);
    Ok(diff(&top.polygons, &clip))
}

fn tree_walls(
    out: &mut Vec<Entity>,
    area: &ExPolygon,
    count: usize,
    filler: &Filler,
    boxes: &[BoundingBox],
) -> Result<(), FlowError> {
    let mut attr = filler.attributes()?;
    attr.mm3_per_mm = attr.mm3_per_mm as f32 as f64;
    let spacing = filler.flow.scaled_spacing(SCALE) as f32;
    let mut walls = offset_ex(std::slice::from_ref(area), -0.5 * spacing, Join::SQUARE);
    if count == 0 {
        let width = filler.flow.scaled_width(SCALE) as f32;
        for mut bbox in boxes.iter().copied() {
            if filler.angle.cos() >= filler.angle.sin() {
                bbox.min.x -= 10_000_000;
                bbox.max.x += 10_000_000;
            } else {
                bbox.min.y -= 10_000_000;
                bbox.max.y += 10_000_000;
            }
            walls = diff_ex(&walls, &offset_ex(std::slice::from_ref(&bbox.polygon()), 0.5 * width, Join::MITER));
        }
        walls.retain(|p| !offset_ex(std::slice::from_ref(p), -width, Join::MITER).is_empty());
    }
    let mut stack = walls.into_iter().rev().map(|p| (p, 0)).collect::<Vec<_>>();
    while let Some((ex, depth)) = stack.pop() {
        for ring in ex.contours() {
            attr.append_loops(out, std::slice::from_ref(ring));
        }
        if depth + 1 < count {
            stack.extend(
                offset2_ex(
                    std::slice::from_ref(&ex),
                    (-1.4 * spacing as f64) as f32,
                    (0.4 * spacing as f64) as f32,
                    Join::MITER,
                )
                .into_iter()
                .map(|p| (p, depth + 1)),
            );
        }
    }
    Ok(())
}

fn tree_fill(
    entities: &mut Vec<Entity>,
    ex: &ExPolygon,
    walls: usize,
    filler: &Filler,
    local: bool,
) -> Result<(), FlowError> {
    let inner =
        offset_ex(std::slice::from_ref(ex), -(walls as f32) * filler.flow.scaled_spacing(SCALE) as f32, Join::SQUARE);
    let mut infill = vec![];
    let mut boxes = vec![];
    for region in inner {
        let start = infill.len();
        filler.fill_with_bounds(&mut infill, vec![region], local)?;
        if walls == 0 && infill.len() > start {
            let mut bbox = BoundingBox::default();
            for path in infill[start..].iter().flat_map(Entity::paths) {
                for point in &path.polyline.points {
                    bbox.merge(point.xy())
                }
            }
            boxes.push(bbox);
        }
    }
    let mut loops = vec![];
    tree_walls(&mut loops, ex, walls, filler, &boxes)?;
    loops.append(entities);
    *entities = loops;
    entities.extend(infill);
    Ok(())
}

fn lightning_layers(
    print: &orca_slicer::print::PrintSettings,
    o: &orca_slicer::print::PrintObject,
    q: &Params,
    drawings: &[BranchAreas],
    w: f32,
) -> std::collections::BTreeMap<usize, orca_fill::lightning::Layer> {
    use orca_fill::lightning;
    use orca_toolpath::FlowRole;
    let mut indices = vec![];
    let mut contours = vec![];
    let mut overhangs = vec![];
    let active: Vec<_> = drawings.iter().filter(|l| l.regions().next().is_some()).collect();
    for pair in active.windows(2) {
        let lower = pair[0];
        if lower.index == 0 {
            continue;
        }
        let overhang = diff_ex(&offset_ex(&lower.base, -2. * w, Join::MITER), &pair[1].base);
        indices.push(lower.index);
        contours.push(lower.base.iter().flat_map(ExPolygon::contours).cloned().collect());
        overhangs.push(overhang.iter().flat_map(ExPolygon::contours).cloned().collect());
    }
    let nozzle = print.config.nozzle_diameter.iter().copied().fold(0., f64::max);
    let mut width = o.regions.all[0].config.sparse_infill_line_width.abs_value(nozzle);
    if SCALE.scale(width) < EPSILON {
        width = o.config.line_width.abs_value(nozzle);
        if width < EPSILON {
            width = Flow::auto_extrusion_width(FlowRole::Infill, nozzle as f32) as f64
        }
    }
    let distance = (SCALE.scale(o.config.layer_height) * std::f64::consts::FRAC_PI_4.tan()) as i64;
    let density = ((q.density * 2.).min(1.) as f32).max(0.15);
    let settings = lightning::Settings {
        radius: (SCALE.scaled_f32(width as f32) as f32 / density) as i64,
        wall: distance,
        prune: distance,
        straighten: distance,
        scale: SCALE,
    };
    indices.into_iter().zip(lightning::generate_with_overhangs(&contours, &overhangs, settings)).collect()
}

// TreeSupport::generate_toolpaths resolves percentages before rounding the nozzle to float.
fn tree_width(q: &Params) -> f32 {
    if q.width > 0. { q.width as f32 } else { q.base.width }
}

// TreeSupport::draw_circles tests each boundary separately. A shared edge can
// require a second wall even when the intersection has no area.
fn tree_overlaps(base: &ExPolygon, regions: &[ExPolygon]) -> bool {
    let bounds = base.extents();
    regions.iter().any(|region| bounds.overlap(region.extents()) && base.overlaps(region))
}

#[test]
fn tree_wall_reinforcement_on_a_shared_edge() {
    let square = |x| ExPolygon {
        contour: BoundingBox::new(Point::new(x, 0), Point::new(x + 1000, 1000)).polygon(),
        holes: vec![],
    };
    let base = square(0);
    assert!(tree_overlaps(&base, &[square(1000)]));
    assert!(!tree_overlaps(&base, &[square(1001)]));
}

pub(crate) fn tree_columns(
    print: &orca_slicer::print::PrintSettings,
    o: &orca_slicer::print::PrintObject,
    q: &Params,
    levels: &[crate::TreeLevel],
    contour_layers: usize,
    sharp: &[Vec<ExPolygon>],
) -> orca_slicer::print::Result<Vec<SupportLayer>> {
    use orca_config::enums::{SupportMaterialInterfacePattern as Interface, SupportMaterialPattern as Base};
    use orca_toolpath::chain_and_reorder_extrusion_entities;
    let c = &o.config;
    let Some(first) = o.instances.first() else { return Ok(vec![]) };
    let bed = crate::bed::tree_bed(print, first.shift);
    let w = SCALE.scale(c.support_line_width.abs_value(print.config.nozzle_diameter[0])) as f32;
    let xy = SCALE.scale(c.support_object_xy_distance) as f32;
    let mut out = vec![];
    let bridges: Vec<_> = o
        .regions
        .all
        .iter()
        .filter(|_| c.thick_bridges)
        .map(|r| crate::BridgeClearance { height: r.bridging_height_average(&print.config), walls: false })
        .collect();
    let branch = c.tree_support_branch_diameter * 0.5;
    let circle: Vec<_> = (0..100)
        .map(|i| {
            let (sn, cs) = (i as f64 / 100. * std::f64::consts::TAU).sin_cos();
            Point::rounded(cs * SCALE.scale(branch), sn * SCALE.scale(branch))
        })
        .collect();
    let hybrid = q.style == orca_config::enums::SupportMaterialStyle::TreeHybrid;
    let mut roof_id = 0;
    let mut floor_id = 0;
    let mut iron = vec![];
    let bands: Vec<_> = o
        .layers
        .iter()
        .map(|layer| {
            let mut polygons = vec![];
            for kind in [SurfaceType::Top, SurfaceType::Bottom] {
                for r in &layer.regions {
                    for surface in &r.slices.surfaces {
                        if surface.surface_type == kind {
                            polygons.extend(surface.expolygon.contours().cloned())
                        }
                    }
                }
            }
            (layer.print_z, polygons)
        })
        .collect();
    let outlines: Vec<Vec<_>> =
        o.layers.iter().map(|l| l.lslices.iter().flat_map(|x| x.simplify(200000.)).collect()).collect();
    let draw = |(i, level): (usize, &crate::TreeLevel)| {
        if level.contacts.is_empty() || level.height < EPSILON {
            return None;
        }
        let obj = level.object_layer;
        let gap = if obj == 0 { SCALE.scale(c.support_object_first_layer_gap) as f32 } else { xy };
        let mut collision = offset_ex(&outlines[obj], gap, Join::MITER);
        let z_gap = if c.support_top_z_distance > EPSILON {
            (c.support_top_z_distance as f32).max(o.slicing.min_layer_height as f32)
        } else {
            0.
        };
        let mut sharp_collision = level
            .contacts
            .iter()
            .any(|n| n.sharp && n.distance_to_top <= 0)
            .then(|| offset_ex(&outlines[obj], SCALE.scale(z_gap as f64) as f32, Join::MITER));
        let mut accumulated = 0_f32;
        for (l, above) in o.layers.iter().zip(&outlines).skip(obj + 1) {
            accumulated = (accumulated as f64 + l.height) as f32;
            if accumulated > z_gap {
                break;
            }
            let expanded = offset_ex(above, SCALE.scale(z_gap as f64) as f32, Join::MITER);
            collision = union_ex_pair(&collision, &expanded);
            if let Some(sc) = &mut sharp_collision {
                *sc = union_ex_pair(sc, &expanded);
            }
        }
        let mut base = vec![];
        let mut roofs = vec![];
        let mut first_roof = vec![];
        let mut base_roofs = vec![];
        let transition = q.counts.top_base.min(q.counts.top.saturating_sub(1)) as i32;
        let mut gaps = vec![];
        let mut columns = vec![];
        let mut extra = vec![];
        let collision_box = collision.extents();
        let mut expanded_cache = std::collections::HashMap::new();
        for n in &level.contacts {
            let ex = n.overhang.as_ref();
            let mut expanded = || {
                expanded_cache
                    .entry(std::sync::Arc::as_ptr(&n.overhang))
                    .or_insert_with(|| {
                        if ex.contour.points.len() > 100 || ex.holes.len() > 1 {
                            vec![ex.clone()]
                        } else {
                            offset_ex(std::slice::from_ref(ex), xy, Join::MITER)
                        }
                    })
                    .clone()
            };
            let areas = if n.polygon || (n.distance_to_top < 0 && !n.sharp) {
                let area = diff_ex_clipped(&expanded(), &collision, Safety::None, SCALE);
                if n.polygon {
                    columns.extend_from_slice(&area)
                }
                area
            } else {
                let scale = n.radius / branch;
                let x = n.movement.x as f64 / (scale * SCALE.scale(branch));
                let y = n.movement.y as f64 / (scale * SCALE.scale(branch));
                let inv = 0.5 / (0.01 + (x * x + y * y).sqrt());
                let mut ring = Polygon::new(
                    circle
                        .iter()
                        .map(|&v| {
                            n.position
                                + if x.abs() > 0.001 && y.abs() > 0.001 {
                                    Point::rounded(
                                        scale * (1. + x * x * inv) * v.x as f64 + scale * (x * y * inv) * v.y as f64,
                                        scale * (x * y * inv) * v.x as f64 + scale * (1. + y * y * inv) * v.y as f64,
                                    )
                                } else {
                                    v.mul_round(scale)
                                }
                        })
                        .collect(),
                );
                if obj == 0 && q.belt.is_none() && !o.slicing.has_raft() {
                    let brim = if c.tree_support_auto_brim {
                        ((n.radius + n.distance_mm / (scale * branch) * 0.5).min(12.) - n.radius).max(2.)
                    } else {
                        c.tree_support_brim_width as f32 as f64
                    };
                    if let Some(p) =
                        offset(std::slice::from_ref(&ring), SCALE.scale(brim) as f32, Join::MITER).into_iter().next()
                    {
                        ring = p
                    }
                }
                let region = ExPolygon { contour: ring, holes: vec![] };
                let (clip, bounds) = if n.sharp && n.distance_to_top <= 0 {
                    let sc = sharp_collision.as_ref().unwrap();
                    (sc, sc.extents())
                } else {
                    (&collision, collision_box)
                };
                let mut areas: Vec<_> = if !region.extents().overlap(bounds) {
                    vec![region]
                } else {
                    diff_ex_clipped(std::slice::from_ref(&region), clip, Safety::None, SCALE)
                        .into_iter()
                        .max_by(|a, b| a.area().partial_cmp(&b.area()).unwrap())
                        .into_iter()
                        .collect()
                };
                if q.counts.top > 0 && n.roof_layers > 0 && !c.support_on_build_plate_only && !n.sharp {
                    areas.extend(expanded())
                }
                areas
            };
            if n.smoothed && n.movement.norm_squared() > SCALE.scale(c.support_line_width.value * 0.5).powi(2) {
                extra.extend_from_slice(&areas)
            }
            if obj > 0 && n.distance_to_top < 0 {
                gaps.extend(areas)
            } else if obj > 0 && !n.sharp && n.roof_layers == 1 {
                first_roof.extend(areas)
            } else if obj > 0 && !n.sharp && n.roof_layers > 1 {
                if n.roof_layers <= transition { base_roofs.extend(areas) } else { roofs.extend(areas) }
            } else {
                base.extend(areas)
            }
        }
        let close =
            |ex: &[ExPolygon]| diff_ex_clipped(&closing_ex(ex, w, w, Join::MITER), &collision, Safety::None, SCALE);
        let mut roofs = intersection_ex(&close(&roofs), &bed);
        let mut base_roofs = diff_ex(&intersection_ex(&close(&base_roofs), &bed), &roofs);
        let mut lower = intersection_ex(&diff_ex(&diff_ex(&close(&first_roof), &roofs), &base_roofs), &bed);
        gaps.extend_from_slice(&base_roofs);
        gaps.extend_from_slice(&roofs);
        gaps.extend_from_slice(&lower);
        let mut base = intersection_ex(&diff_ex(&base, &gaps), &bed);
        if let Some(b) = q.belt {
            let surface = vec![b.half_plane(level.print_z, true)];
            let first_base = roofs.len();
            roofs.append(&mut base_roofs);
            for region in [&mut base, &mut roofs, &mut lower] {
                *region = diff_ex(region, &surface)
            }
            base_roofs = roofs.split_off(first_base.min(roofs.len()));
        }
        let mut floors = vec![];
        let mut floor_base = false;
        if !c.support_on_build_plate_only && !base.is_empty() {
            let gap = o.slicing.gap_object_support;
            let floor_h = q.counts.bottom as f64 * o.slicing.layer_height;
            let bottom = level.print_z - level.height;
            let mut kept = vec![];
            for part in base {
                let mut comp = vec![part];
                let mut found = false;
                for (z, band) in &bands[..=obj] {
                    if band.is_empty()
                        || level.print_z < *z - EPSILON
                        || bottom >= z + gap + floor_h - EPSILON
                        || intersection_ex(&comp, band).is_empty()
                    {
                        continue;
                    }
                    let start = z + gap;
                    if gap > EPSILON && bottom < start - EPSILON {
                        comp = diff_ex(&comp, band)
                    }
                    if q.counts.bottom > 0 && bottom >= start - EPSILON && bottom < start + floor_h - EPSILON {
                        if !found && q.counts.bottom_base > 0 {
                            let first = levels[..i].partition_point(|l| l.print_z <= start + EPSILON);
                            floor_base = i - first >= q.counts.bottom.saturating_sub(q.counts.bottom_base);
                        }
                        found = true;
                        let margin = offset_ex(
                            &comp,
                            if w > 0. {
                                w
                            } else {
                                SCALE.scale(c.line_width.abs_value(print.config.nozzle_diameter[0])) as f32
                            },
                            Join::MITER,
                        );
                        let area = intersection_ex(&comp, &intersection_ex(&union_ex(band), &margin));
                        if !area.is_empty() {
                            comp = diff_ex(&comp, &offset_ex(&area, 10., Join::MITER));
                            floors.extend(area)
                        }
                    }
                }
                kept.extend(comp)
            }
            base = kept;
        }
        if hybrid && i == 0 && q.belt.is_none() && !o.slicing.has_raft() && c.raft_first_layer_expansion > 0. {
            let d = SCALE.scale(c.raft_first_layer_expansion) as f32;
            let steps = ((d / q.first.scaled_width(SCALE) as f32).ceil() as usize).max(5);
            let trim = offset(&o.layers[0].lslices, SCALE.scale(q.first_gap) as f32, Join::SQUARE);
            let mut expanded = vec![];
            for ex in base {
                if !tree_overlaps(&ex, &columns) {
                    expanded.push(ex);
                    continue;
                }
                let mut ps: Vec<_> = ex.contours().cloned().collect();
                for _ in 0..steps {
                    ps = diff(&offset(&ps, d / steps as f32, Join::MITER), &trim)
                }
                expanded.extend(union_ex(&ps));
            }
            base = intersection_ex(&expanded, &bed);
        }
        if !base.is_empty() {
            let layer = G {
                height: level.height,
                print_z: level.print_z,
                bottom_z: level.print_z - level.height,
                ..Default::default()
            };
            let trim = crate::base::trim_regions(&o.slicing, &o.layers, &layer, sharp, 0., &bridges, 0.);
            if !trim.is_empty() {
                base = diff_ex(&base, &trim)
            }
        }
        for ex in base.iter_mut().chain(&mut roofs).chain(&mut base_roofs).chain(&mut floors).chain(&mut lower) {
            ex.holes.retain(|ring| {
                let sz = BoundingBox::from_points(&ring.points, false).size();
                sz.x >= 2_000_000 || sz.y >= 2_000_000
            });
        }
        Some(BranchAreas { index: i, base, roofs, base_roofs, lower, floors, floor_base, columns, extra })
    };
    let mut drawings: Vec<_> = levels.par_iter().enumerate().filter_map(draw).collect();
    // TreeSupport::draw_circles copies these contours before hole propagation.
    let slices = drawings
        .par_iter()
        .map(|d| if d.index < contour_layers { union_ex(&d.regions().cloned().collect::<Vec<_>>()) } else { vec![] })
        .collect::<Vec<_>>();
    if c.support_base_pattern == Base::None || (!hybrid && c.support_base_pattern == Base::Default) {
        propagate_holes(&mut drawings, w)
    }
    let transition = q.counts.top_base.min(q.counts.top.saturating_sub(1));
    let covered: Vec<Vec<ExPolygon>> =
        if q.ironing { drawings.iter().map(|l| l.regions().cloned().collect()).collect() } else { vec![] };
    if o.slicing.has_raft() {
        out = tree_raft(o, q, drawings.first().map_or(&[], |l| l.base.as_slice()))?
    }
    let trees = if c.support_base_pattern == Base::Lightning {
        lightning_layers(print, o, q, &drawings, w)
    } else {
        Default::default()
    };
    let raft_layers = out.len();
    let mut ids = vec![];
    for d in &drawings {
        ids.push((roof_id, floor_id));
        roof_id += usize::from(!d.roofs.is_empty() || !d.lower.is_empty() || !d.base_roofs.is_empty());
        floor_id += usize::from(!d.floors.is_empty());
    }
    let fill = |(k, ((areas, lslices), (roof_id, floor_id)))| {
        let BranchAreas { index: i, base, roofs, base_roofs, lower, floors, floor_base, columns, extra } = areas;
        let mut iron = vec![];
        let bottom = k == 0 && raft_layers == 0;
        let level = &levels[i];
        let mut fills = Collection::default();
        let height = level.height as f32;
        let flow = Flow::new(tree_width(q), height, q.base.nozzle_diameter)?;
        let interface = Flow::new(q.raft.width, height, q.raft.nozzle_diameter)?;
        let spacing = c.support_base_pattern_spacing + flow.spacing as f64;
        let density = (flow.spacing as f64 / spacing).min(1.);
        let count = c.tree_support_wall_count.max(0) as usize;
        for ex in &base {
            let mut entities = vec![];
            let filler = Filler {
                pattern: if bottom && q.belt.is_none() && !o.slicing.has_raft() {
                    Pattern::Rectilinear
                } else {
                    q.base_pattern
                },
                flow: if bottom && q.belt.is_none() && !o.slicing.has_raft() { q.first } else { flow },
                angle: c.support_angle.to_radians() as f32,
                spacing: if bottom && q.belt.is_none() && !o.slicing.has_raft() {
                    q.first.spacing as f64
                } else {
                    spacing * density
                },
                density: if bottom && q.belt.is_none() && !o.slicing.has_raft() {
                    q.first_density
                } else {
                    density as f32
                },
                role: Role::SupportMaterial,
                ironing: None,
            };
            if bottom && q.belt.is_none() && !o.slicing.has_raft() {
                filler.sheath(&mut entities, &ex.contours().cloned().collect::<Vec<_>>(), true, false)?;
            } else {
                let column = tree_overlaps(ex, &columns);
                let infill = match c.support_base_pattern {
                    Base::Default => hybrid && column,
                    Base::None | Base::Lightning => false,
                    _ => true,
                };
                if !infill {
                    let threshold =
                        if count == 0 && !column && tree_overlaps(ex, &extra) { 0.1 } else { q.double_wall_area };
                    organic_paths(&mut entities, &ex.contours().cloned().collect::<Vec<_>>(), flow, threshold)?;
                } else {
                    let walls = if count > 0 {
                        count
                    } else {
                        let d = SCALE.scale(spacing * 1.5) as f32;
                        let size = ex.extents().size();
                        usize::from(
                            (size.x.min(size.y) as f32) < 2. * d
                                || offset_ex(std::slice::from_ref(ex), -d, Join::MITER).is_empty(),
                        )
                    };
                    tree_fill(&mut entities, ex, walls, &filler, false)?;
                }
            }
            if let Some(layer) = trees.get(&i) {
                for area in offset_ex(std::slice::from_ref(ex), -(flow.scaled_spacing(SCALE) as f32), Join::MITER) {
                    let mut lines = layer.convert(&area, 0);
                    lines.retain(|p| p.length() >= 1e6);
                    let lines = chain_polylines(lines, None, SCALE);
                    filler.attributes()?.append_paths(&mut entities, &lines, true)
                }
            }
            if !entities.is_empty() {
                fills.entities.push(Entity::Collection(Collection { entities, no_sort: true, ..Default::default() }))
            }
        }
        let id = if q.interface_mode == Interface::RectilinearInterlaced { roof_id } else { 0 };
        let fid = if q.interface_mode == Interface::RectilinearInterlaced { floor_id } else { 0 };
        for (areas, first, as_base, floor) in [
            (roofs, false, false, false),
            (base_roofs, false, true, false),
            (floors, false, floor_base, true),
            (lower, true, transition > 0, false),
        ] {
            for ex in areas {
                let filler = Filler {
                    pattern: if first { Pattern::Rectilinear } else { q.contact_pattern },
                    flow: if as_base { flow } else { interface },
                    spacing: interface.spacing as f64,
                    density: if floor { q.bottom_density } else { q.top_density } as f32,
                    angle: q.support_interface_angle(if floor { fid } else { id }),
                    role: if as_base { Role::SupportMaterial } else { Role::SupportMaterialInterface },
                    ironing: None,
                };
                let ironing = if q.ironing && !floor && !as_base {
                    offset_ex(&ex, -0.5 * interface.scaled_spacing(SCALE) as f32, Join::SQUARE)
                } else {
                    vec![]
                };
                if first {
                    let mut entities = vec![];
                    tree_walls(&mut entities, &ex, 1, &filler, &[])?;
                    filler.fill(
                        &mut entities,
                        offset_ex(std::slice::from_ref(&ex), -(filler.flow.scaled_spacing(SCALE) as f32), Join::SQUARE),
                    )?;
                    if !entities.is_empty() {
                        fills.entities.push(Entity::Collection(Collection {
                            entities,
                            no_sort: true,
                            ..Default::default()
                        }))
                    }
                } else {
                    filler.fill_ordered(
                        &mut fills.entities,
                        vec![ex],
                        false,
                        matches!(q.interface_mode, Interface::Grid | Interface::RectilinearInterlaced),
                    )?
                }
                if !ironing.is_empty() {
                    iron.push((raft_layers + k, raft_layers + i, fills.entities.len(), filler.angle, ironing))
                }
            }
        }
        let layer = SupportLayer {
            id: raft_layers + i,
            tree: Some(orca_slicer::print::TreeSupport { base_areas: base, lslices }),
            print_z: level.print_z,
            height: level.height,
            interface_id: 0,
            islands: vec![],
            fills,
        };
        orca_slicer::print::Result::Ok((layer, iron))
    };
    let filled: Vec<_> = drawings.into_par_iter().zip(slices).zip(ids).enumerate().map(fill).collect();
    for layer in filled {
        let (layer, ironed) = layer?;
        out.push(layer);
        iron.extend(ironed);
    }
    for (i, layer_id, at, angle, mut areas) in iron.into_iter().rev() {
        let z = out[i].print_z;
        if let Some(upper) = out.get(i + 1)
            && upper.print_z - upper.height <= z + EPSILON
            && let Some(ps) = covered.get(i + 1 - raft_layers)
            && !ps.is_empty()
        {
            areas = diff_ex(&areas, ps)
        }
        let mut entities = vec![];
        Filler {
            pattern: q.ironing_pattern,
            flow: q.ironing_flow,
            spacing: q.ironing_spacing as f64,
            density: 1.,
            angle,
            role: Role::Ironing,
            ironing: Some((layer_id, z)),
        }
        .fill(&mut entities, areas)?;
        out[i].fills.entities.splice(at..at, entities);
    }
    out[raft_layers..].par_iter_mut().for_each(|layer| {
        chain_and_reorder_extrusion_entities(&mut layer.fills.entities, None, false, SCALE);
    });
    Ok(out)
}

pub(crate) fn tree_raft(
    o: &orca_slicer::print::PrintObject,
    q: &Params,
    columns: &[ExPolygon],
) -> Result<Vec<SupportLayer>, FlowError> {
    let p = &o.slicing;
    let c = &o.config;
    let mut heights = vec![p.first_print_layer_height];
    heights.extend(std::iter::repeat_n(p.base_raft_layer_height, p.base_raft_layers.saturating_sub(1)));
    heights.extend(std::iter::repeat_n(p.interface_raft_layer_height, p.interface_raft_layers));
    let gap = p.object_print_z_min - heights.iter().sum::<f64>();
    if gap > EPSILON {
        let steps = ((gap - EPSILON) / p.max_support_layer_height).ceil() as usize;
        heights.extend(std::iter::repeat_n(gap / steps as f64, steps));
    }
    let expansion = SCALE.scale(c.raft_first_layer_expansion) as f32;
    let mut combined = o.layers[0].lslices.clone();
    combined.extend_from_slice(columns);
    let footprint = offset_ex(&combined, expansion, Join::MITER);
    let columns = offset_ex(columns, tree_width(q), Join::MITER);
    let column_area = intersection_ex(&footprint, &columns);
    let interface = diff_ex(&footprint, &column_area);
    let interface_density = (q.raft.spacing as f64 / (c.support_interface_spacing + q.raft.spacing as f64)).min(1.);
    let mut print_z = 0.;
    let mut layers = vec![];
    for (i, height) in heights.into_iter().enumerate() {
        print_z += height;
        let mut fills = Collection::default();
        let flow = Flow::new(tree_width(q), height as f32, q.base.nozzle_diameter)?;
        let base = i < p.base_raft_layers;
        let iron = q.ironing && i + 1 == p.raft_layers();
        let density = if base {
            if i == 0 {
                q.first_density
            } else {
                (flow.spacing as f64 / (c.support_base_pattern_spacing + flow.spacing as f64)).min(1.) as f32
            }
        } else if iron {
            q.raft_density as f32
        } else {
            interface_density as f32
        };
        let fill = Filler {
            pattern: Pattern::Rectilinear,
            flow,
            spacing: flow.spacing as f64,
            density,
            angle: if i > 0 && base { 0. } else { std::f32::consts::FRAC_PI_2 },
            role: if base { Role::SupportMaterial } else { Role::SupportMaterialInterface },
            ironing: None,
        };
        if base {
            let mut areas = offset_ex(&footprint, if i == 0 { expansion } else { 0. }, Join::MITER);
            if i == 0 {
                let mut attr = fill.attributes()?;
                attr.mm3_per_mm = attr.mm3_per_mm as f32 as f64;
                attr.append_loops(
                    &mut fills.entities,
                    &areas.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>(),
                );
                areas = offset_ex(&areas, -0.5 * flow.scaled_spacing(SCALE) as f32, Join::MITER);
            }
            fill.fill_with_bounds(&mut fills.entities, areas, true)?;
        } else if i < p.raft_layers() {
            fill.fill_with_bounds(&mut fills.entities, interface.clone(), true)?;
            Filler { role: Role::SupportMaterial, density: q.first_density, ..fill }.fill_with_bounds(
                &mut fills.entities,
                column_area.clone(),
                true,
            )?;
            if iron {
                let regions = offset_ex(
                    &intersection_ex(&interface, &offset_ex(&o.layers[0].lslices, expansion, Join::MITER)),
                    -0.5 * flow.scaled_spacing(SCALE) as f32,
                    Join::SQUARE,
                );
                Filler {
                    pattern: q.ironing_pattern,
                    flow: q.ironing_flow,
                    spacing: q.ironing_spacing as f64,
                    density: 1.,
                    angle: q.support_interface_angle(0),
                    role: Role::Ironing,
                    ironing: Some((i, print_z)),
                }
                .fill(&mut fills.entities, regions)?;
            }
        } else {
            let filler = Filler { role: Role::SupportMaterial, ..fill };
            for ex in &columns {
                tree_fill(&mut fills.entities, ex, usize::from(c.tree_support_wall_count > 0), &filler, true)?
            }
        }
        layers.push(SupportLayer {
            id: i,
            tree: Some(Default::default()),
            print_z,
            height,
            interface_id: 0,
            islands: vec![],
            fills,
        });
    }
    Ok(layers)
}

fn organic_anchor(line: &mut Polyline, ex: &ExPolygon, index: usize, width: f32, length: f64) {
    let seam = *line.points.last().unwrap();
    let join = Join::new(JoinType::Miter, 1.2);
    let mut candidates = offset(std::slice::from_ref(&ex.contour), -width, join);
    if candidates.is_empty() {
        return;
    }
    let mut labels = std::collections::HashMap::new();
    if !ex.holes.is_empty() {
        for p in &candidates {
            for a in &p.points {
                labels.insert(*a, 0);
            }
        }
        let mut holes = vec![];
        for (i, h) in ex.holes.iter().enumerate() {
            let mut h = h.clone();
            h.points.reverse();
            for p in offset(std::slice::from_ref(&h), width, join) {
                for a in &p.points {
                    labels.insert(*a, i + 1);
                }
                holes.push(p)
            }
        }
        candidates = diff(&candidates, &holes)
    }
    let belongs = |p: &Point| labels.get(p).map_or(labels.is_empty() && index == 0, |&j| j == index);
    let mut best = (3. * width as f64).powi(2);
    let mut found = None;
    for poly in &mut candidates {
        if poly.area() > 0. {
            poly.points.reverse()
        }
        let ps = &poly.points;
        for (i, (&a, &b)) in ps.iter().zip(ps.iter().cycle().skip(1)).enumerate() {
            let v = b - a;
            if !belongs(&a) && !belongs(&b) {
                continue;
            }
            let t = if a == b { 0. } else { (v.dot(seam - a) / v.norm_squared()).clamp(0., 1.) };
            if !belongs(&a) && t <= EPSILON || !belongs(&b) && t >= 1. - EPSILON {
                continue;
            }
            let x = a.x as f64 + t * v.x as f64;
            let y = a.y as f64 + t * v.y as f64;
            let d = (x - seam.x as f64).powi(2) + (y - seam.y as f64).powi(2);
            if d < best {
                best = d;
                found = Some((ps, i, t, x, y))
            }
        }
    }
    let Some((ps, i, t, x, y)) = found else { return };
    let mut left = length - best.sqrt();
    line.points.push(Point::new(x as i64, y as i64));
    for k in 0..ps.len() {
        let (a, b) = (ps[(i + k) % ps.len()], ps[(i + k + 1) % ps.len()]);
        if k > 0 && (!belongs(&a) || left <= 0.) {
            break;
        }
        let len = a.distance_to(b);
        if (k == 0 && left < (1. - t) * len) || (k > 0 && left <= len) {
            let (x, y) = if k == 0 { (x, y) } else { (a.x as f64, a.y as f64) };
            let v = b - a;
            line.points
                .push(Point::new((x + v.x as f64 * (left / len)) as i64, (y + v.y as f64 * (left / len)) as i64));
            break;
        }
        line.points.push(b);
        if k > 0 {
            left -= len
        }
    }
}

fn organic_paths(out: &mut Vec<Entity>, paths: &[Polygon], flow: Flow, threshold: f64) -> Result<(), FlowError> {
    let width = flow.scaled_width(SCALE) as f32;
    let spacing = flow.scaled_spacing(SCALE) as f64;
    let attrs =
        Attr { role: Role::SupportMaterial, mm3_per_mm: flow.mm3_per_mm()?, width: flow.width, height: flow.height };
    for ex in closing_ex(paths, 100., 100. + width * 0.5, Join::MITER) {
        let double = threshold > 0. && ex.area() > threshold;
        let mut entities = vec![];
        let inner =
            if double { offset2_ex(std::slice::from_ref(&ex), -1.5 * width, 0.5 * width, Join::MITER) } else { vec![] };
        let mut walls = |ex: &ExPolygon, anchor: bool| {
            for (i, ring) in ex.contours().enumerate() {
                let mut line = Polyline::new(ring.points.clone());
                if anchor && i == 0 {
                    line.reverse()
                }
                line.points.push(line.points[0]);
                if !anchor && i > 0 {
                    line.reverse()
                }
                line.clip_end(spacing * 0.15);
                if line.points.len() < 2 {
                    continue;
                }
                if anchor {
                    organic_anchor(&mut line, ex, i, width, 6. * spacing);
                    line.reverse()
                }
                attrs.append_paths(&mut entities, &[line], false);
            }
        };
        walls(&ex, inner.is_empty());
        for region in &inner {
            walls(region, true)
        }
        if double && !entities.is_empty() {
            entities.reverse();
            out.push(Entity::Collection(Collection { entities, no_sort: true, ..Default::default() }))
        } else {
            out.extend(entities)
        }
    }
    Ok(())
}

struct BranchAreas {
    index: usize,
    base: Vec<ExPolygon>,
    roofs: Vec<ExPolygon>,
    base_roofs: Vec<ExPolygon>,
    floors: Vec<ExPolygon>,
    lower: Vec<ExPolygon>,
    floor_base: bool,
    columns: Vec<ExPolygon>,
    extra: Vec<ExPolygon>,
}
impl BranchAreas {
    fn regions(&self) -> impl Iterator<Item = &ExPolygon> {
        self.base.iter().chain(&self.roofs).chain(&self.base_roofs).chain(&self.floors).chain(&self.lower)
    }
}

fn hole_shift(hole: &Polygon, area: &ExPolygon, width: f32) -> Option<(Point, Point)> {
    let lines: Vec<_> = area
        .contours()
        .map(|p| {
            let mut ps = p.points.clone();
            ps.push(ps[0]);
            Polyline::new(ps)
        })
        .collect();
    let (mut min, mut max) = (f32::MAX, 0f32);
    let (mut direction, mut far) = (Point::default(), Point::default());
    if !intersection_pl(&lines, std::slice::from_ref(hole)).is_empty() {
        for &p in &hole.points {
            for path in area.contours() {
                let d = p.nearest_point(&path.points)? - p;
                let dist = (d.x as f64 * 1e-6).powi(2) + (d.y as f64 * 1e-6).powi(2);
                if dist < 0.01f32 as f64 {
                    return None;
                }
                if dist < min as f64 {
                    min = dist as f32;
                    direction = d.mul_round(width as f64 * 0.5 / SCALE.scale(dist.sqrt()))
                }
                if dist > max as f64 {
                    max = dist as f32;
                    far = p
                }
            }
        }
    }
    Some((direction, far))
}

fn propagate_holes(layers: &mut [BranchAreas], width: f32) {
    let mut history = std::collections::HashMap::new();
    for i in (1..layers.len()).rev() {
        let (below, above) = layers.split_at_mut(i);
        let Some(lower) = below.iter_mut().rev().find(|l| l.regions().next().is_some()) else { continue };
        let previous = std::mem::take(&mut history);
        for (index, region) in above[0].base.iter().enumerate() {
            for (slot, hole) in region.holes.iter().enumerate() {
                let info = previous.get(&(index, slot)).copied();
                for (area_id, area) in lower
                    .base
                    .iter_mut()
                    .chain(&mut lower.roofs)
                    .chain(&mut lower.base_roofs)
                    .chain(&mut lower.floors)
                    .chain(&mut lower.lower)
                    .enumerate()
                {
                    let propagation =
                        if area.contour.contains(hole.points[0], true) { hole_shift(hole, area, width) } else { None };
                    let (depth, direction, far, delta) = if let Some((direction, far)) = propagation {
                        (25, direction, far, -0.25 * width)
                    } else if let Some((depth, direction, far)) = info
                        && depth > 0
                        && area.contour.contains(far, true)
                    {
                        (depth - 1, direction, far + direction + direction, width * 0.5)
                    } else {
                        continue;
                    };
                    let mut shifted = hole.clone();
                    shifted.translate(direction);
                    if let Some(next) = offset_polygon(&shifted, delta, Join::SQUARE).into_iter().next() {
                        // The reference indexes holes by address. Vector growth invalidates earlier entries.
                        if area.holes.len().is_power_of_two() {
                            history.retain(|&(id, _), _| id != area_id);
                        }
                        history.insert((area_id, area.holes.len()), (depth, direction, far));
                        area.holes.push(next)
                    }
                    break;
                }
            }
        }
    }
}

pub(crate) fn organic_lines(q: &Params, region: &[Polygon], roof: bool, layer: usize, distance: i64) -> Vec<Polyline> {
    let flow = if roof { q.interface } else { q.base };
    let width = flow.spacing * 1e6;
    let filler = Filler {
        pattern: if roof { q.interface_pattern } else { q.base_pattern },
        flow,
        spacing: flow.spacing as f64,
        density: if roof { q.top_density as f32 } else { width / (width + distance as f32) },
        angle: if roof {
            q.interface_angle + if layer % 2 == 1 { -std::f32::consts::FRAC_PI_4 } else { std::f32::consts::FRAC_PI_4 }
        } else {
            q.base_angle
        },
        role: Role::SupportMaterial,
        ironing: None,
    };
    let mut lines = vec![];
    filler.lines(union_ex(region), true, false, layer, |ls| lines.extend(ls));
    lines
}
