//! `WipeTowerIntegration` of GCode.cpp: puts the prime tower between the objects.
use crate::exporter::{Exporter, Tag, fail};
use crate::tower_plan::{self, Tower, combines_sparse_layers, place, skips_sparse_layers};
use orca_config::cxx::format_g;
use orca_config::enums::{TimelapseType, WipeTowerType, WipeTowerWallType};
use orca_config::option::get_at;
use orca_config::static_config::PrintConfig;
use orca_geometry::*;
use orca_slicer::print::Result;
use orca_toolpath::ExtrusionRole;
use orca_wipetower::{NozzleChange, ToolChangeResult, compact_z, sparse, use_gap_wall};
use std::fmt::Write;

/// A place on the bed or on the tower, in millimeters.
pub(crate) type Place = [f32; 2];

/// How far travels to the tower stay away from it.
const CLEARANCE: f64 = 2.;

/// How far the tower is printed.
pub(crate) struct TowerState {
    /// The layer of the tower, once there is one.
    layer: Option<usize>,
    /// The next change of the layer.
    change: usize,
    /// The layer of the objects goes on with the layer of the tower that the one below began.
    pub joined: bool,
    /// Nothing of this layer is printed yet.
    first_print: bool,
    last_z: f64,
    /// Where the layers lie when those without a change are left out.
    compact: Vec<f32>,
}
impl TowerState {
    pub fn new(c: &PrintConfig, tower: &Tower) -> Self {
        let skips = skips_sparse_layers(c);
        let compact = if skips { compact_z(&tower.data.layers, c.z_offset as f32) } else { vec![] };
        Self { layer: None, change: 0, joined: false, first_print: true, last_z: c.z_offset, compact }
    }
    pub fn enter(&mut self, joins: bool) {
        self.joined = joins;
        if !joins {
            self.layer = Some(self.layer.map_or(0, |l| l + 1));
            self.change = 0;
        }
    }
    pub fn begin_layer(&mut self) {
        self.first_print = true;
    }
}

pub(crate) fn turn(angle: f32, [x, y]: Place) -> Place {
    let (sin, cos) = angle.sin_cos();
    [cos * x - sin * y, sin * x + cos * y]
}
pub(crate) fn add([a, b]: Place, [x, y]: Place) -> Place {
    [a + x, b + y]
}

/// The box around the first layer of the tower as a polygon.
fn box_of([min, max]: [[f64; 2]; 2], scale: Scale) -> Polygon {
    BoundingBox::new(Point::new_scale(scale, min[0], min[1]), Point::new_scale(scale, max[0], max[1])).polygon()
}

/// Reads a number as a C++ stream does, which takes a broken number for 0 and then stops reading.
fn read_float(text: &str) -> (Option<f32>, usize) {
    let b = text.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let sign = |i: usize| i + usize::from(matches!(b.get(i), Some(b'+' | b'-')));
    let start = sign(0);
    let mut end = digits(start);
    let mut mantissa = end > start;
    if b.get(end) == Some(&b'.') {
        let after = digits(end + 1);
        mantissa |= after > end + 1;
        end = after;
    }
    if mantissa && matches!(b.get(end), Some(b'e' | b'E')) {
        end = digits(sign(end + 1));
    }
    (text[..end].parse().ok(), end)
}

/// Turns a tower and puts it in its place. The nozzle may lie elsewhere after the change of the filament.
struct Mover {
    angle: f32,
    shift: Place,
    offset: Place,
    last: Place,
}
const NOWHERE: Place = [-1000.1, -1000.1];
const NEVER_SKIP: &str = "_GCODE_WIPE_TOWER_NEVER_SKIP_TAG";
impl Mover {
    fn place(&self, p: Place) -> Place {
        add(turn(self.angle, p), self.shift)
    }
    /// Coordinates are only written when they change.
    fn line(&mut self, line: &str, pos: &mut Place) -> String {
        let code = &line[..3];
        let mut always = false;
        let mut text = line.to_string();
        if let Some(at) = line.find(NEVER_SKIP) {
            always = true;
            // Upstream takes the end of the tag for its length.
            text.replace_range(at..(at + at + NEVER_SKIP.len()).min(line.len()), "");
        }
        let mut rest = String::new();
        let mut left = &text[..];
        while let Some(c) = left.chars().next() {
            left = &left[c.len_utf8()..];
            if c != 'X' && c != 'Y' {
                rest.push(c);
                continue;
            }
            let (value, read) = read_float(left);
            pos[usize::from(c == 'Y')] = value.unwrap_or(0.);
            if value.is_none() {
                break;
            }
            left = &left[read..];
        }
        let to = self.place(*pos);
        if to == self.last && !always {
            return rest;
        }
        let mut moved = String::from(code);
        for (axis, name) in ["X", "Y"].into_iter().enumerate() {
            if to[axis] != self.last[axis] || always {
                let _ = write!(moved, " {name}{:.3}", to[axis] - self.offset[axis]);
            }
        }
        self.last = to;
        moved + " " + &rest[3..]
    }
}

/// Finds the way around the tower. Everything is in the coordinates of the object.
struct Router {
    scale: Scale,
    corners: [Point; 4],
}
#[derive(Clone, Copy)]
struct Crossing {
    edge: usize,
    at: Point,
}
impl Router {
    fn mm(&self, p: Point) -> [f64; 2] {
        [self.scale.unscaled(p.x), self.scale.unscaled(p.y)]
    }
    fn edge(&self, i: usize) -> Linef {
        Linef { a: self.mm(self.corners[i]), b: self.mm(self.corners[(i + 1) % 4]) }
    }
    fn ray(&self, from: [f64; 2], way: [f64; 2]) -> Option<Crossing> {
        let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        (0..4).find_map(|edge| {
            let Linef { a, b } = self.edge(edge);
            let along = [b[0] - a[0], b[1] - a[1]];
            let denominator = cross(way, along);
            if denominator.abs() < EPSILON {
                return None;
            }
            let between = [from[0] - a[0], from[1] - a[1]];
            let t = cross(along, between) / denominator;
            let s = cross(way, between) / denominator;
            let point = Point::new_scale(self.scale, from[0] + t * way[0], from[1] + t * way[1]);
            (t >= 0. && (0. ..=1.).contains(&s)).then_some(Crossing { edge, at: point })
        })
    }
    /// The way along the corners from one crossing to the other, and the sum of the squared lengths.
    fn around(&self, from: Crossing, to: Crossing, forward: bool) -> (Vec<Point>, f64) {
        let square = |a: Point, b: Point| {
            let (a, b) = (self.mm(a), self.mm(b));
            let (x, y) = (a[0] - b[0], a[1] - b[1]);
            x * x + y * y
        };
        let next = |edge: usize| (edge + 1) % 4;
        let (mut i, end) = if forward { (next(from.edge), to.edge) } else { (from.edge, next(to.edge)) };
        let mut path = vec![from.at];
        let mut length = square(from.at, self.corners[i]);
        while i != end {
            let after = if forward { (i + 1) % 4 } else { (i + 3) % 4 };
            length += square(self.corners[i], self.corners[after]);
            path.push(self.corners[i]);
            i = after;
        }
        path.extend([self.corners[end], to.at]);
        length += square(to.at, self.corners[end]);
        (path, length)
    }
}

/// `generate_path_to_wipe_tower`: around the box and into it from the side that is closer.
fn route(from: Point, to: Point, mut around: BoundingBox, bed: &[Polygon], scale: Scale) -> Vec<Point> {
    around.offset(scale.scaled(CLEARANCE) as f64);
    let router = Router { scale, corners: around.corners() };
    let inside = |p: &Point| {
        !bed.iter().any(|b| b.contains(*p, true) != b.contains(*p, false))
            && bed.iter().filter(|b| b.contains(*p, false)).count() % 2 == 1
    };
    if !router.corners.iter().all(inside) {
        return vec![to];
    }
    let width = around.max.x - around.min.x;
    let way = if (to.x - around.min.x).abs() < width / 2 { -1. } else { 1. };
    let Some(entry) = router.ray(router.mm(to), [way, 0.]) else { return vec![to] };
    let direct = Linef { a: router.mm(from), b: router.mm(entry.at) };
    let crossing = (0..4).filter(|edge| *edge != entry.edge).find_map(|edge| {
        let [x, y] = direct.intersection(router.edge(edge))?;
        Some(Crossing { edge, at: Point::new_scale(scale, x, y) })
    });
    let mut path = match crossing {
        None => vec![entry.at],
        Some(crossing) => {
            let (forward, backward) = (router.around(crossing, entry, true), router.around(crossing, entry, false));
            if forward.1 < backward.1 { forward.0 } else { backward.0 }
        }
    };
    path.push(to);
    path
}

/// The place of the tower in single precision, as the G-code uses it.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub angle: f32,
    pub place: Place,
    pub rib: Place,
    pub plate: Place,
    /// Towers of the first type do not turn the offset of their ribs with them.
    pub type2: bool,
}
impl Frame {
    /// From the tower to the plate.
    pub fn apply(&self, p: Place) -> Place {
        if self.type2 {
            add(turn(self.angle, add(p, self.rib)), self.place)
        } else {
            add(turn(self.angle, p), add(self.place, self.rib))
        }
    }
    /// Where the tower with its ribs starts.
    pub fn shift(&self) -> Place {
        if self.type2 { add(self.place, turn(self.angle, self.rib)) } else { add(self.place, self.rib) }
    }
}

impl<'a> Exporter<'a> {
    pub(crate) fn tower(&self) -> &'a Tower {
        self.plate.tower.as_ref().expect("a plan for the tower that prints")
    }
    pub(crate) fn frame(&self) -> Frame {
        let (settings, tower) = (&self.print.settings, self.tower());
        let (_, place) = place(settings);
        Frame {
            angle: self.c.wipe_tower_rotation_angle as f32 / 180. * std::f32::consts::PI,
            place: place.map(|v| v as f32),
            rib: tower.data.rib_offset,
            plate: [settings.origin[0] as f32, settings.origin[1] as f32],
            type2: tower.kind == WipeTowerType::Type2,
        }
    }
    /// From the bed to the object that prints.
    pub(crate) fn tower_point(&self, p: Place) -> Point {
        let f = |i: usize| self.scale.scale(f64::from(p[i]) - self.origin[i]).round() as Coord;
        Point::new(f(0), f(1))
    }
    /// The area that all extruders reach, seen from the object that prints.
    fn shared_bed(&self) -> Vec<Polygon> {
        let mut bed = self.tower().shared_bed.clone();
        let shift = self.tower_point(self.frame().plate);
        bed.iter_mut().for_each(|p| p.translate(shift));
        bed
    }
    fn tower_box(&self, bounds: [[f64; 2]; 2]) -> Polygon {
        let frame = self.frame();
        let mut out = box_of(bounds, self.scale);
        for p in &mut out.points {
            let mm = [self.scale.unscaled(p.x) as f32, self.scale.unscaled(p.y) as f32];
            *p = self.tower_point(add(frame.apply(mm), frame.plate));
        }
        out
    }
    /// The way that the first type of tower takes after the filament changed.
    pub(crate) fn route_to_tower(&self, from: Point, to: Point) -> Vec<Point> {
        let bounds = BoundingBox::from_points(&self.tower_box(self.tower().data.bounds).points, false);
        route(from, to, bounds, &self.shared_bed(), self.scale)
    }

    /// Goes around the tower and to the gap in its wall, but not into it yet.
    pub(crate) fn travel_to_tower_gap(&mut self, out: &mut String, from: Point, to: Point) -> Result<()> {
        if !use_gap_wall(&self.print.settings.full_config) {
            return Ok(());
        }
        let data = &self.tower().data;
        let ribs = self.c.wipe_tower_wall_type == WipeTowerWallType::Rib;
        let width = if ribs { data.depth } else { self.c.prime_tower_width as f32 };
        let body = self.tower_box([[0.; 2], [width.into(), data.depth.into()]]);
        if body.contains(from, true) {
            return Ok(());
        }
        let bed = self.shared_bed();
        let extents = |polygons: &[Polygon]| {
            let mut out = BoundingBox::default();
            polygons.iter().for_each(|p| out.merge_box(BoundingBox::from_points(&p.points, false)));
            out
        };
        let mut around = extents(&[self.tower_box(data.bounds)]);
        let mut limit = extents(&bed);
        limit.offset(-((self.scale.scaled(CLEARANCE)) as f64 + self.scale.scaled_epsilon()));
        around.min = Point::new(around.min.x.max(limit.min.x), around.min.y.max(limit.min.y));
        around.max = Point::new(around.max.x.min(limit.max.x), around.max.y.min(limit.max.y));
        if around.min.x >= around.max.x || around.min.y >= around.max.y {
            return Ok(());
        }
        let path = route(from, to, around, &bed, self.scale);
        for p in &path[..path.len() - 1] {
            self.travel_to(out, *p, ExtrusionRole::Mixed, "Travel to a Wipe Tower", None)?;
        }
        Ok(())
    }

    /// The height of a layer that others joined, unless the tower wrote it.
    pub(crate) fn tower_height(&mut self, out: &mut String, change: &ToolChangeResult, gcode: &str) {
        let tag = format!(";{}", self.tag(Tag::Height));
        if !combines_sparse_layers(self.c)
            || f64::from((self.last_height - change.layer_height).abs()) <= EPSILON
            || gcode.contains(&tag)
        {
            return;
        }
        self.last_height = change.layer_height;
        let _ = writeln!(out, "{tag}{}", format_g(change.layer_height.into(), 6));
    }

    /// `post_process_wipe_tower_moves`
    pub(crate) fn place_tower_moves(&self, change: &ToolChangeResult) -> String {
        let (c, frame) = (self.c, self.frame());
        // A filament without a nozzle has the offset of the main one.
        let offset = |filament: usize| {
            let nozzle = c.filament_map.get(filament).unwrap_or(&c.master_extruder_id) - 1;
            get_at(&c.extruder_offset, nozzle.max(0) as usize).map(|v| v as f32)
        };
        let single = c.single_extruder_multi_material;
        let first = offset(if single { 0 } else { change.initial_tool });
        let (angle, shift) = match (change.priming, frame.type2) {
            (true, true) => (0., [0.; 2]),
            (true, false) => (0., frame.rib),
            (false, _) => (frame.angle, frame.shift()),
        };
        let mut mover = Mover { angle, shift, offset: first, last: NOWHERE };
        let mut pos = change.start;
        let mut out = String::with_capacity(change.gcode.len() * 2);
        for line in change.gcode.split('\n') {
            if ["G1 ", "G2 ", "G3 "].iter().any(|code| line.starts_with(code)) {
                out.push_str(&mover.line(line, &mut pos));
            } else {
                out.push_str(line);
            }
            out.push('\n');
            if line == "[change_filament_gcode]" {
                if !single {
                    mover.offset = offset(change.new_tool);
                    if mover.offset != first {
                        let [x, y] = mover.place(pos);
                        let _ = writeln!(out, "G1 X{:.3} Y{:.3}", x - mover.offset[0], y - mover.offset[1]);
                    }
                }
                mover.last = NOWHERE;
                pos = change.change_start;
            }
        }
        if !change.gcode.is_empty() && !change.gcode.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    /// `transform_gcode`: moves the lines that empty a nozzle to the place of the tower.
    pub(crate) fn place_nozzle_change(&self, change: &NozzleChange, start: Place) -> String {
        let frame = self.frame();
        let mut mover = Mover { angle: frame.angle, shift: frame.shift(), offset: [0.; 2], last: NOWHERE };
        let mut pos = start;
        let mut out = String::with_capacity(change.gcode.len() * 2);
        for line in change.gcode.split('\n') {
            let before = mover.last;
            let moved = line.starts_with("G1 ").then(|| mover.line(line, &mut pos));
            // Lines that stay in place keep what they had.
            out.push_str(moved.as_deref().filter(|_| mover.last != before).unwrap_or(line));
            out.push('\n');
        }
        out
    }

    /// The lines at the edge of the bed that load every filament once.
    pub(crate) fn prime(&mut self) -> Result<String> {
        let mut out = String::new();
        for change in self.tower().data.priming.iter().filter(|c| !c.extrusions.is_empty()) {
            self.print_on_tower(&mut out, change, Some(change.new_tool), None)?;
        }
        Ok(out)
    }

    fn change_on_tower(
        &mut self,
        out: &mut String,
        change: &ToolChangeResult,
        filament: Option<usize>,
        z: Option<f64>,
    ) -> Result<()> {
        if self.tower().kind == WipeTowerType::Type2 {
            self.print_on_tower(out, change, filament, z)
        } else {
            self.print_on_bambu_tower(out, change, filament, z)
        }
    }

    /// Smooth timelapses need the tower on every layer, before anything else.
    fn prints_tower_first(&self) -> bool {
        let state = self.tower_state.as_ref().is_some_and(|s| s.first_print);
        state && self.tower().kind == WipeTowerType::Type1 && self.c.timelapse_type == TimelapseType::Smooth
    }

    /// Whether the layer prints nothing on the tower before this filament. `last` finishes the layer of the tower.
    pub(crate) fn tower_is_idle(&self, filament: usize, last: bool) -> Result<bool> {
        let layers = &self.tower().data.layers;
        let state = self.tower_state.as_ref().expect("a tower that prints");
        let Some(changes) = state.layer.and_then(|l| layers.get(l)) else { return Ok(true) };
        if state.first_print && self.c.timelapse_type == TimelapseType::Smooth {
            return Ok(false);
        }
        if !self.writer.need_toolchange(filament) && !last {
            return Ok(true);
        }
        if state.change >= changes.len() {
            return Err(fail("Wipe tower generation failed, possibly due to empty first layer."));
        }
        Ok(if skips_sparse_layers(self.c) { sparse(changes) } else { changes[0].combined_away })
    }

    /// `WipeTowerIntegration::tool_change`
    pub(crate) fn change_with_tower(&mut self, filament: usize, last: bool) -> Result<String> {
        let mut out = String::new();
        let tower = self.tower();
        let first = self.prints_tower_first();
        let state = self.tower_state.as_mut().expect("a tower that prints");
        let Some((layer, changes)) = state.layer.and_then(|l| Some((l, tower.data.layers.get(l)?))) else {
            return Ok(out);
        };
        let skips = skips_sparse_layers(self.c);
        let type2 = tower.kind == WipeTowerType::Type2;
        let mut idle = changes.first().is_some_and(|c| c.combined_away);
        let mut z = None;
        if skips {
            idle = sparse(changes) && !(type2 && layer == 0);
            z = Some(if !type2 {
                f64::from(state.compact[layer])
            } else if state.change == 0 && !idle {
                state.last_z + f64::from(changes[0].layer_height)
            } else {
                state.last_z
            });
        } else if state.joined {
            z = Some(f64::from(changes[0].print_z) + self.c.z_offset);
        }
        if first {
            state.change += 1;
            state.first_print = false;
            self.change_on_tower(&mut out, &changes[0], Some(changes[0].new_tool), z)?;
        }
        if !self.writer.need_toolchange(filament) && !last {
            return Ok(out);
        }
        let state = self.tower_state.as_mut().expect("a tower that prints");
        let Some(change) = changes.get(state.change) else {
            return Err(fail("Wipe tower generation failed, possibly due to empty first layer."));
        };
        if !idle {
            state.change += 1;
            if let Some(z) = z {
                state.last_z = z;
            }
            self.change_on_tower(&mut out, change, Some(filament), z)?;
        }
        Ok(out)
    }

    /// Takes the last filament out over the tower.
    pub(crate) fn finish_tower(&mut self) -> Result<String> {
        let mut out = String::new();
        let tower = self.tower();
        let purge = tower.data.final_purge.as_ref();
        let Some(purge) = purge.filter(|p| tower.kind == WipeTowerType::Type2 && !p.gcode.is_empty()) else {
            return Ok(out);
        };
        let z = f64::from(purge.print_z);
        if (self.writer.position[2] - z).abs() > EPSILON {
            self.change_layer(&mut out, z);
        }
        self.print_on_tower(&mut out, purge, None, None)?;
        Ok(out)
    }

    /// Whether the lines that primed the filaments may touch the first two layers.
    pub(crate) fn priming_is_in_the_way(&self, top: f64) -> bool {
        let data = &self.tower().data;
        let (angle, place) = tower_plan::place(&self.print.settings);
        let origin = self.print.settings.origin;
        let mut print = Extents::default();
        for skirt in self.plate.skirts.iter().flat_map(|g| &g.skirt) {
            print.merge_paths(&skirt.paths, self.scale, [0.; 2]);
        }
        for o in &self.print.objects {
            for layer in o.layers.iter().take_while(|l| l.print_z <= top) {
                for instance in &o.instances {
                    let shift = [self.scale.unscaled(instance.shift.x), self.scale.unscaled(instance.shift.y)];
                    for r in &layer.regions {
                        for e in r.perimeters.entities.iter().chain(&r.fills.entities) {
                            print.merge_entity(e, self.scale, shift);
                        }
                    }
                }
            }
        }
        let (sin, cos) = angle.sin_cos();
        let placed = |[x, y]: Place| {
            let (x, y) = (f64::from(x) + f64::from(data.rib_offset[0]), f64::from(y) + f64::from(data.rib_offset[1]));
            [cos * x - sin * y + place[0] + origin[0], sin * x + cos * y + place[1] + origin[1]]
        };
        for changes in data.layers.iter().take_while(|c| c.first().is_none_or(|c| f64::from(c.print_z) <= top)) {
            print.merge_tower(changes, placed);
        }
        let mut prime = Extents::default();
        prime.merge_tower(&data.priming, |p| p.map(f64::from));
        let ([min, max], [a, b]) = (prime.0.unwrap_or_default(), print.0.unwrap_or_default());
        !(0..2).any(|i| max[i] + 0.5 < a[i] || min[i] - 0.5 > b[i])
    }
}

/// The smallest box around some lines, in millimeters.
#[derive(Default)]
struct Extents(Option<[[f64; 2]; 2]>);
impl Extents {
    fn merge(&mut self, min: [f64; 2], max: [f64; 2]) {
        let own = self.0.get_or_insert([min, max]);
        for i in 0..2 {
            own[0][i] = own[0][i].min(min[i]);
            own[1][i] = own[1][i].max(max[i]);
        }
    }
    fn merge_paths(&mut self, paths: &[orca_toolpath::ExtrusionPath], scale: Scale, shift: [f64; 2]) {
        for path in paths.iter().filter(|p| !p.polyline.points.is_empty()) {
            let points: Vec<_> = path.polyline.points.iter().map(|p| p.xy()).collect();
            let bounds = BoundingBox::from_points(&points, true);
            let radius = scale.scale(0.5 * f64::from(path.width)) as Coord;
            let mm = |x: Coord, y: Coord| [scale.unscaled(x) + shift[0], scale.unscaled(y) + shift[1]];
            self.merge(
                mm(bounds.min.x - radius, bounds.min.y - radius),
                mm(bounds.max.x + radius, bounds.max.y + radius),
            );
        }
    }
    fn merge_entity(&mut self, e: &orca_toolpath::ExtrusionEntity, scale: Scale, shift: [f64; 2]) {
        match e {
            orca_toolpath::ExtrusionEntity::Collection(c) => {
                c.entities.iter().for_each(|e| self.merge_entity(e, scale, shift));
            }
            _ => self.merge_paths(e.paths(), scale, shift),
        }
    }
    fn merge_tower(&mut self, changes: &[ToolChangeResult], place: impl Fn(Place) -> [f64; 2]) {
        for change in changes {
            for pair in change.extrusions.windows(2).filter(|p| p[1].width > 0.) {
                let radius = 0.5 * f64::from(pair[1].width);
                let (a, b) = (place(pair[0].pos), place(pair[1].pos));
                self.merge(
                    [a[0].min(b[0]) - radius, a[1].min(b[1]) - radius],
                    [a[0].max(b[0]) + radius, a[1].max(b[1]) + radius],
                );
            }
        }
    }
}
