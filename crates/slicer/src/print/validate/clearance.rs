//! Print.cpp: instance clearance, in model order for layered prints.
use super::*;
use crate::print::PrintInstance;
use orca_config::bed::{BedExcludeRegion, bed_exclusion_extruder_for_filament};
use orca_config::mixer::expand_mixed_filaments;
use orca_geometry::{BoundingBox, Join, JoinType, MultiPoint, Point, Scale, convex_hull, intersection, offset};
use std::slice::from_ref;
mod exclusion;
mod tower;

struct Instance<'a> {
    o: &'a PrintObject,
    model: usize,
    copy: PrintInstance,
}
impl Instance<'_> {
    fn target(&self) -> Target {
        Target::Instance(self.model, self.copy.instance)
    }
    fn hulls(&self, s: Scale) -> Vec<Polygon> {
        // The original puts these together from the turn, size and mirroring of the copy.
        let t = self.o.model.instances[self.copy.instance].transform.without_skew();
        self.o
            .model
            .volumes
            .iter()
            .filter(|m| m.is_model_part())
            .map(|m| {
                let mut p = m.convex_hull_2d(t, s).unwrap_or_else(|_| {
                    let transform = t.compose(m.transform);
                    convex_hull(
                        m.mesh
                            .vertices()
                            .iter()
                            .map(|v| {
                                let [x, y, _] = transform.transform_point(v.map(f64::from));
                                Point::new_scale(s, x, y)
                            })
                            .collect(),
                    )
                });
                p.translate(self.copy.shift - self.o.center_offset);
                p
            })
            .collect()
    }
    fn close(&self) -> String {
        format!("{} is too close to others, and collisions may be caused.", self.o.model.name)
    }
}
fn append(e: &mut Issue, msg: String, t: Target, clear: bool) {
    if e.message.is_empty() {
        e.object = Some(t)
    } else {
        e.message.push('\n');
        if clear {
            e.object = None
        }
    }
    e.message.push_str(&msg)
}
fn grow(p: &Polygon, d: f64, s: Scale) -> Vec<Polygon> {
    offset(from_ref(p), s.scale(d) as f32, Join::new(JoinType::Round, s.scale(0.1)))
}
fn bounds(p: &Polygon) -> BoundingBox {
    BoundingBox::from_points(&p.points, false)
}
fn poly(s: Scale, points: &[[f64; 2]], origin: [f64; 3]) -> Polygon {
    Polygon::new(points.iter().map(|p| Point::new_scale(s, p[0] + origin[0], p[1] + origin[1])).collect())
}
impl Print {
    /// Object and copy in the order in which they print one after another. Copies that are turned differently go by
    /// their transforms, as `objects` does, and not by their place in the model.
    pub fn copies_in_turn(&self) -> Vec<(usize, usize)> {
        let copies = self.objects.iter().enumerate().flat_map(|(i, o)| (0..o.instances.len()).map(move |j| (i, j)));
        let mut copies: Vec<_> = copies.collect();
        orca_clipper2::libstdcxx_sort::sort_by(&mut copies, |a, b| {
            self.model_index(&self.objects[a.0]).cmp(&self.model_index(&self.objects[b.0]))
        });
        copies
    }
    fn copies(&self) -> Vec<Instance<'_>> {
        self.objects
            .iter()
            .flat_map(|o| {
                let model = self.model_index(o);
                o.instances.iter().map(move |&copy| Instance { o, model, copy })
            })
            .collect()
    }
    fn excluded(&self) -> Vec<Vec<BedExcludeRegion>> {
        let c = &self.settings.config;
        if c.bed_exclude_area.is_empty()
            && c.bed_exclude_volumes.is_empty()
            && c.extruder_bed_exclude_volumes.iter().all(String::is_empty)
        {
            return vec![];
        }
        self.settings.full_config.get_bed_excluded_regions_by_extruder()
    }
    fn region(&self, r: &BedExcludeRegion) -> Polygon {
        let [x, y, _] = self.settings.origin;
        let s = self.settings.scale;
        let shift = Point::new_scale(s, x, y);
        Polygon::new(r.polygon.iter().map(|&[x, y]| Point::new(x.into(), y.into()) + shift).collect())
    }
    /// PrintObject.cpp, printing_extruders: include explicit support assignments.
    pub(in crate::print) fn printing_filaments(&self, o: &PrintObject) -> Vec<u32> {
        let n = self.settings.config.filament_diameter.len();
        let mut ids = o.object_filaments(n, self.has_brim());
        if o.has_support_material() {
            for f in [o.config.support_filament, o.config.support_interface_filament] {
                if f > 0 {
                    ids.push((f as u32 - 1).min(n.saturating_sub(1) as u32))
                }
            }
        }
        if ids.is_empty() {
            ids.push(0)
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }
    pub(in crate::print) fn intersects_exclusions(&self, o: &PrintObject, regions: &[BedExcludeRegion]) -> bool {
        o.instances.iter().any(|&copy| {
            let inst = Instance { o, model: self.model_index(o), copy };
            regions.iter().any(|r| inst.intersects(self.region(r), r, self.settings.scale))
        })
    }
    fn exclusion(&self, inst: &Instance, regions: &[Vec<BedExcludeRegion>]) -> Option<String> {
        let first = regions.first()?;
        let hits = |rs: &[BedExcludeRegion], volume| {
            rs.iter().any(|r| r.collision == volume && inst.intersects(self.region(r), r, self.settings.scale))
        };
        let name = &inst.o.model.name;
        if hits(first, false) {
            return Some(format!("{name} is too close to exclusion area. There may be collisions when printing."));
        }
        let c = &self.settings.config;
        if self.settings.is_bbl_printer && c.filament_map_mode < FilamentMapMode::Manual {
            return regions
                .iter()
                .all(|rs| hits(rs, true))
                .then(|| format!("{name} intersects collision volumes for every available extruder."));
        }
        let ids = self.printing_filaments(inst.o);
        for id in expand_mixed_filaments(&ids, &c.filament_is_mixed, &c.filament_mixed_components) {
            if let Some(i) = bed_exclusion_extruder_for_filament(
                id as usize,
                &c.filament_map,
                c.filament_map_mode,
                self.settings.is_bbl_printer,
                true,
                regions.len(),
            ) && hits(&regions[i], true)
            {
                return Some(format!("{name} intersects a collision volume for extruder {}.", i + 1));
            }
        }
        None
    }
    /// All objects are lower than the nozzle.
    fn short(&self) -> bool {
        let s = self.settings.scale;
        self.objects.iter().all(|o| (o.size[2] as f64) < s.scale(self.settings.config.nozzle_height))
    }
    /// Each copy's convex hull, grown by half of the room the toolhead needs.
    fn outlines(&self, copies: &[Instance]) -> Vec<Polygon> {
        let s = self.settings.scale;
        let short = self.short();
        let skirt = self.skirt_offset(short);
        let d = if short { skirt.max(2.) } else { self.settings.config.extruder_clearance_radius * 0.5 + skirt };
        let mut hulls: Vec<Polygon> = vec![];
        for (i, inst) in copies.iter().enumerate() {
            let shift = inst.copy.shift - inst.o.center_offset;
            // Copies grouped into one PrintObject share their local transform.
            let p = if i > 0 && std::ptr::eq(copies[i - 1].o, inst.o) {
                let mut p = hulls[i - 1].clone();
                p.translate(inst.copy.shift - copies[i - 1].copy.shift);
                p
            } else {
                let hull = convex_hull(inst.hulls(s).into_iter().flat_map(|p| p.points).map(|q| q - shift).collect());
                let mut p = grow(&hull, d - 0.1, s).into_iter().next().unwrap_or_default();
                p.translate(shift);
                p
            };
            hulls.push(p)
        }
        hulls
    }
    /// The outlines shown while objects that print one by one are moved, in the order of printing: model object,
    /// copy, outline and height in mm.
    pub fn clearance_outlines(&self) -> Vec<(usize, usize, Polygon, f64)> {
        if self.objects.is_empty() {
            return vec![];
        }
        let copies = self.copies();
        let mut outlines = self.outlines(&copies);
        let first = |o: usize| self.objects[..o].iter().map(|o| o.instances.len()).sum::<usize>();
        self.copies_in_turn()
            .into_iter()
            .map(|(o, i)| {
                let at = first(o) + i;
                let inst = &copies[at];
                (inst.model, inst.copy.instance, std::mem::take(&mut outlines[at]), inst.o.max_z as f64)
            })
            .collect()
    }
    pub(super) fn sequential(&self, v: &mut Validation) -> Check {
        let c = &self.settings.config;
        let s = self.settings.scale;
        let mut e = Issue::default().kind(Kind::Sequential);
        let short = self.short();
        let radius = c.extruder_clearance_radius * 0.5;
        let skirt = self.skirt_offset(short);
        let regions = self.excluded();
        let copies = self.copies();
        let outlines = self.outlines(&copies);
        let mut hulls: Vec<Polygon> = vec![];
        let mut hit = vec![false; copies.len()];
        let mut boxes: Vec<BoundingBox> = Vec::with_capacity(copies.len());
        for (i, (inst, p)) in copies.iter().zip(outlines).enumerate() {
            if let Some(msg) = self.exclusion(inst, &regions) {
                append(&mut e, msg, inst.target(), true)
            }
            let bbox = bounds(&p);
            if let Some(j) =
                hulls.iter().zip(&boxes).position(|(other, b)| b.overlap(bbox) && !intersection(other, &p).is_empty())
            {
                append(&mut e, inst.close(), inst.target(), false);
                hit[j] = true;
                hit[i] = true
            }
            boxes.push(bbox);
            hulls.push(p)
        }
        // Upstream iterates a map keyed by instance pointers. Across separately
        // allocated objects that order depends on the allocator. Use print order.
        let inset = s.scaled(radius + skirt);
        v.collisions.extend(hulls.iter().zip(&hit).filter(|(_, hit)| **hit).map(|(p, _)| p.clone()));
        let first = |o: usize| self.objects[..o].iter().map(|o| o.instances.len()).sum::<usize>();
        let turns: Vec<_> = self.copies_in_turn().into_iter().map(|(o, i)| first(o) + i).collect();
        for (at, &i) in turns.iter().enumerate() {
            let inst = &copies[i];
            let b = boxes[i];
            let mut later = turns[at + 1..].iter().map(|&i| boxes[i]);
            let limit = if at + 1 == turns.len() {
                c.printable_height
            } else if later.any(|p| (b.max.y - inset).min(p.max.y) > (b.min.y + inset).max(p.min.y)) {
                c.extruder_clearance_height_to_rod
            } else {
                c.extruder_clearance_height_to_lid
            };
            if s.scale(limit) < inst.o.max_z as f64 {
                append(
                    &mut e,
                    format!("{} is too tall, and collisions will be caused.", inst.o.model.name),
                    Target::Model(inst.model),
                    true,
                );
                v.heights.push((hulls[i].clone(), limit as f32))
            }
        }
        if e.message.is_empty() { Ok(()) } else { Err(e) }
    }
    fn skirt_offset(&self, short: bool) -> f64 {
        let c = &self.settings.config;
        if c.skirt_loops == 0 || c.skirt_type != SkirtType::PerObject {
            return 0.;
        }
        let width = c.initial_layer_line_width.abs_value(c.nozzle_diameter.iter().copied().fold(0., f64::max)) as f32;
        let b = &self.objects[0].config;
        let w = if c.initial_layer_line_width.value > 0. { c.initial_layer_line_width } else { b.line_width };
        let Ok(f) = orca_toolpath::Flow::new_from_config_width(
            orca_toolpath::FlowRole::Perimeter,
            w,
            c.nozzle_diameter_for_filament(b.support_filament, self.settings.is_bbl_printer)
                .unwrap_or(c.nozzle_diameter[0]) as f32,
            c.initial_layer_print_height as f32,
        ) else {
            return 0.;
        };
        let total = c.skirt_distance + (f.width + (c.skirt_loops - 1) as f32 * f.spacing) as f64;
        let h = c.max_layer_height.iter().copied().fold(0., f64::max) as f32;
        let offset = if short {
            total
        } else if c.draft_shield == DraftShield::Enabled || (c.skirt_height as f32 * h) as f64 > c.nozzle_height {
            c.skirt_distance + width as f64
        } else {
            (total - c.extruder_clearance_radius * 0.5).max(0.)
        };
        offset as f32 as f64
    }
    pub(super) fn layered(&self, v: &mut Validation) -> Check {
        let s = self.settings.scale;
        let c = &self.settings.config;
        let regions = self.excluded();
        if self.instance_count() == 1
            && !self.settings.has_wipe_tower()
            && !c.enable_wrapping_detection
            && regions.is_empty()
        {
            return Ok(());
        }
        let mut w = Issue::default();
        let mut hulls = vec![];
        let mut copies = self.copies();
        copies.sort_by_key(|i| (i.model, i.copy.instance));
        let wrap = poly(s, &c.wrapping_exclude_area, self.settings.origin);
        for inst in &copies {
            let mut h = inst.hulls(s);
            if c.enable_wrapping_detection && h.iter().any(|p| !intersection(&wrap, p).is_empty()) {
                return Err(issue(
                    format!(
                        "{} is too close to the clumping detection area. There may be collisions when printing.\n",
                        inst.o.model.name
                    ),
                    "",
                )
                .at(inst.target())
                .kind(Kind::Layered));
            }
            if let Some(msg) = self.exclusion(inst, &regions) {
                return Err(issue(msg + "\n", "").at(inst.target()).kind(Kind::Layered));
            }
            if !hulls.is_empty() && !intersection(&hulls, &h).is_empty() {
                append(&mut w, inst.close(), inst.target(), false);
                w.kind = Kind::Layered
            }
            hulls.append(&mut h)
        }
        if self.settings.has_wipe_tower() {
            self.tower(&hulls, &wrap, &mut w, v)?
        }
        if !w.message.is_empty() {
            v.warn(w)
        }
        Ok(())
    }
}
