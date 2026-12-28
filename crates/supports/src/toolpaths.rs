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
const SCALE: Scale = Scale::Standard;

struct Filler {
    pattern: Pattern,
    flow: Flow,
    spacing: f32,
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
        let attrs = self.attributes()?;
        let mut f = Fill { spacing: self.spacing as f64, overlap: 0., loop_clipping: 0, scale: SCALE };
        let params = FillParams {
            density: self.density,
            anchor_length: 1000.,
            anchor_length_max: 1000.,
            dont_sort: false,
            multiline: 1,
            order: SurfaceFillOrder::Default,
            dont_adjust: true,
            smooth_factor: 0.,
            resolution: 0.0125,
        };
        let (layer, z) = self.ironing.unwrap_or((usize::from(self.pattern == Pattern::Grid), 0.));
        let sweep = SweepLayer {
            pattern: self.pattern,
            angle: self.angle,
            layer,
            z,
            bounds: BoundingBox::new(Point::new(-1000000, -1000000), Point::new(1000000, 1000000)),
            lattice_angles: [0.; 2],
            overhang_angle: 0.,
            link_max_length: if self.ironing.is_some() { SCALE.scaled(3. * self.spacing as f64) } else { 0 },
            horizontal_move: 0.,
            symmetry_axis: None,
        };
        for ex in regions {
            let lines = match self.pattern {
                Pattern::Concentric => f.concentric(&ex, params),
                Pattern::SpiralInset => f.spiral_inset(&ex, params),
                Pattern::Honeycomb => f.honeycomb(&ex, params, self.angle, layer, Point::default()),
                Pattern::SupportBase => f.support_base(&ex, params, self.angle, Point::default()),
                _ => f.rectilinear(&ex, params, sweep),
            };
            attrs.append_paths(out, &lines, true);
        }
        Ok(())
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
    fn raft_paths(&self, p: &SlicingParameters, i: usize, l: &mut SupportLayer, raft: &G) -> Result<(), FlowError> {
        let out = &mut l.fills.entities;
        let base = i < p.base_raft_layers;
        if i > 0 {
            let paths = if base { &raft.polygons[..] } else { raft.contact.as_deref().unwrap_or_default() };
            let flow = Flow::new(self.base.width, raft.height as f32, self.base.nozzle_diameter)?;
            Filler {
                pattern: self.base_pattern,
                flow,
                spacing: self.base.spacing,
                density: self.density as f32,
                angle: self.raft_base_angle,
                role: Role::SupportMaterial,
                ironing: None,
            }
            .sheath(out, paths, self.sheath, false)?;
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
            Filler { pattern: self.raft_pattern, flow, spacing, density, angle, role, ironing: None }.sheath(
                out,
                &raft.polygons,
                i == 0,
                i == 0,
            )?;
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
        for (i, l) in layers.iter_mut().enumerate() {
            if i < p.raft_layers().saturating_sub(1) {
                self.raft_paths(p, i, l, &groups.raft[i])?;
                continue;
            }
            let z = l.print_z;
            let mut top = groups.take(1, z);
            let mut bottom = groups.take(0, z);
            let mut base = groups.take(4, z);
            let mut dense = groups.take(2, z);
            let mut transition = groups.take(3, z);
            let raft = p.interface_raft_layers > 0
                && top.kind == Kind::TopContact
                && (top.print_z - p.raft_contact_top_z).abs() < EPSILON;
            let angle = self.support_interface_angle(l.interface_id);
            let base_angle = if self.alternate && i % 2 == 1 { self.interface_angle } else { self.base_angle };
            let mut paths: [Vec<Entity>; 5] = Default::default();
            let mut top_clip = None;
            if top_enabled {
                if self.ironing && !top.polygons.is_empty() {
                    iron.push((i, angle, top.polygons.clone()));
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

            if !bottom_enabled && self.can_merge {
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
                    spacing: source.spacing,
                    density: density as f32,
                    angle: direction,
                    role,
                    ironing: None,
                }
                .fill(&mut paths[j], union_safety_offset_ex(polys))?;
            }
            if !transition.polygons.is_empty() {
                let pattern =
                    if transition_density > 0.95 || self.sheath { Pattern::Rectilinear } else { Pattern::SupportBase };
                Filler {
                    pattern,
                    flow: self.base.with_height(transition.height as f32)?,
                    spacing: self.interface.spacing,
                    density: transition_density as f32,
                    angle,
                    role: Role::SupportMaterial,
                    ironing: None,
                }
                .fill(&mut paths[3], union_safety_offset_ex(&transition.polygons))?;
            }
            if !base.polygons.is_empty() {
                let first = base.bottom_z < EPSILON;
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
                Filler { pattern, flow, spacing, density, angle, role: Role::SupportMaterial, ironing: None }.sheath(
                    &mut paths[4],
                    &base.polygons,
                    first || self.sheath,
                    first,
                )?;
            }
            if compatible(&base, &transition) {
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
            for part in parts {
                groups.put_back(part);
            }
        }
        // The overlaps below a layer include what those layers were merged with.
        for (i, (group, j), mut paths) in unfinished {
            let part = &[&*groups.bottom, groups.top, groups.interfaces, groups.transitions, groups.base][group][j];
            modulate(&mut paths, part, &groups)?;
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
                spacing: self.ironing_spacing,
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
