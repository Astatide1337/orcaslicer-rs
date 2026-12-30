//! Print.cpp: estimated prime tower before slicing and compacted tower clearance.
use super::*;
use orca_config::static_config::PrintConfig;
use orca_geometry::diff;
use orca_wipetower::{footprint, outline, resolve_type};

const COMPACTED_CLEARANCE_ERROR: &str = "The relative position of the model and the prime tower does not meet the requirements of the \"No sparse layers\" feature. Please adjust their relative positions, lower the model height, or turn off \"No sparse layers\".";

impl Print {
    /// `Print::wipe_tower_data` before the tower is generated: sized for the
    /// tallest object and the thinnest layer height of any object.
    pub fn estimated_tower_footprint(&self) -> orca_wipetower::Footprint {
        let config = &self.settings.full_config;
        let height = self.objects.iter().map(|o| self.settings.scale.unscaled(o.size[2])).fold(0., f64::max);
        let layer = self.objects.iter().map(|o| o.config.layer_height).fold(f64::MAX, f64::min);
        footprint(config, resolve_type(config), &self.filaments(true), layer, height)
    }

    pub(super) fn tower(&self, hulls: &[Polygon], wrap: &Polygon, w: &mut Issue, v: &mut Validation) -> Check {
        let settings = &self.settings;
        let s = settings.scale;
        let c = &settings.config;
        let config = &settings.full_config;
        let kind = resolve_type(config);
        let mut f = self.estimated_tower_footprint();
        let x = *get_at(&c.wipe_tower_x, settings.plate_index) + settings.origin[0];
        let y = *get_at(&c.wipe_tower_y, settings.plate_index) + settings.origin[1];
        let angle = c.wipe_tower_rotation_angle;
        let (a, b) = (x as f32, y as f32);
        let (width, depth) = (f.width as f32, f.depth as f32);
        f.width = width.into();
        f.depth = depth.into();
        f.brim_width = f.brim_width as f32 as f64;
        let p = |x: f32, y: f32| Point::rounded(s.scale(x.into()), s.scale(y.into()));
        let origin = p(a, b);
        let mut body = Polygon::new(vec![origin, p(a + width, b), p(a + width, b + depth), p(a, b + depth)]);
        let rot = (angle as f32 as f64).to_radians();
        body.rotate(rot, origin);
        if !intersection(hulls, &body).is_empty() {
            w.message.push_str("Prime tower is too close to others, and collisions may be caused.\n")
        }
        let brim = s.scale(f.brim_width) as f32;
        let checked =
            if c.prime_tower_brim_width >= 0. { offset(from_ref(&body), brim, Join::MITER) } else { vec![body] };
        let mut base = outline(config, kind, f, s);
        base.rotate(rot, Point::default());
        base.translate(origin);
        let estimated = offset(from_ref(&base), brim, Join::MITER);
        let exclude: Vec<_> =
            config.get_bed_excluded_regions().iter().filter(|r| !r.has_z_range).map(|r| self.region(r)).collect();
        let error = |msg| Err(issue(msg, "").kind(Kind::Layered));
        if !exclude.is_empty() && !intersection(&exclude, &checked).is_empty() {
            return error("Prime tower is too close to an exclusion area, and collisions will be caused.\n");
        }
        if c.enable_wrapping_detection && !intersection(wrap, &checked).is_empty() {
            return error("Prime tower is too close to the clumping detection area, and collisions will be caused.\n");
        }
        if !exclude.is_empty() && !intersection(&exclude, &estimated).is_empty() {
            w.message
                .push_str("Prime tower is too close to an exclusion area. There may be collisions when printing.\n")
        }
        if c.enable_wrapping_detection && !intersection(wrap, &estimated).is_empty() {
            w.message.push_str(
                "Prime tower is too close to the clumping detection area. There may be collisions when printing.\n",
            )
        }
        let areas = &c.extruder_printable_area;
        let bed = |a: &[[f64; 2]]| poly(s, a, settings.origin);
        let shared = if c.nozzle_diameter.len() < 2 || areas.is_empty() || areas.iter().any(|a| a.len() < 3) {
            vec![bed(&c.printable_area)]
        } else {
            areas[1..].iter().fold(vec![bed(&areas[0])], |common, a| intersection(&common, &bed(a)))
        };
        let outside = "Prime tower is partially outside the printable area, and it cannot be printed.\n";
        if !diff(&checked, &shared).is_empty() {
            return error(if shared.is_empty() {
                "The extruder printable areas share no common area, so the prime tower cannot be printed.\n"
            } else {
                outside
            });
        }
        if estimated != checked && !diff(&estimated, &shared).is_empty() {
            w.message.push_str(outside)
        }
        if !w.message.is_empty() {
            v.warn(std::mem::take(w))
        }
        if c.wipe_tower_no_sparse_layers
            && c.timelapse_type != TimelapseType::Smooth
            && !c.enable_wrapping_detection
            && c.print_sequence == PrintSequence::ByLayer
            && self.tower_certain()
            && f.depth >= EPSILON
        {
            let pad = f.brim_width.max(0.) + 2. * c.nozzle_diameter[0];
            let width = if c.wipe_tower_wall_type == WipeTowerWallType::Rib { f.depth } else { c.prime_tower_width };
            let right = -pad + (width + 2. * pad);
            let top = -pad + (f.depth + 2. * pad);
            let (sin, cos) = angle.to_radians().sin_cos();
            let points = [(-pad, -pad), (right, -pad), (right, top), (-pad, top)]
                .into_iter()
                .map(|(u, t)| Point::rounded(s.scale(cos * u - sin * t + x), s.scale(sin * u + cos * t + y)))
                .collect();
            self.compacted(Polygon::new(points), v)?
        }
        Ok(())
    }
    fn grow_tower_for_lift(c: &PrintConfig, s: Scale, tower: &mut Polygon) {
        let reach = c
            .z_hop
            .iter()
            .zip(&c.travel_slope)
            .filter(|&(&h, &a)| h >= EPSILON && a >= EPSILON)
            .map(|(&h, &a)| 2. * h.min(5.) / (2. * std::f64::consts::PI * a.atan()))
            .fold(0., f64::max);
        if reach > EPSILON {
            let grown = grow(tower, reach, s);
            if !grown.is_empty() {
                *tower = convex_hull(grown.into_iter().flat_map(|p| p.points).collect())
            }
        }
    }

    /// Print.cpp: compare the actual compacted tower to the height the part has reached at each visit.
    pub fn validate_compacted_tower_clearance(
        &self,
        mut tower: Polygon,
        visits: &[(f64, f64)],
    ) -> crate::print::Result<()> {
        if tower.points.is_empty() {
            return Ok(());
        }
        let c = &self.settings.config;
        let s = self.settings.scale;
        Self::grow_tower_for_lift(c, s, &mut tower);
        let ring = |p: &Polygon, diameter| grow(p, 0.5 * (diameter - 0.2), s);
        let nozzle = ring(&tower, 4.);
        let body = ring(&tower, c.extruder_clearance_radius);
        let bed = bounds(&tower);
        let rod = 2 * s.scaled(c.extruder_clearance_dist_to_rod * 0.5);
        for inst in self.copies() {
            let top = s.unscaled(inst.o.max_z);
            let rise = visits.iter().map(|&(print_z, tower_z)| top.min(print_z) - tower_z).fold(0., f64::max);
            let hull = convex_hull(inst.hulls(s).into_iter().flat_map(|p| p.points).collect());
            if hull.points.is_empty() {
                continue;
            }
            let at = bounds(&hull);
            let overlaps_rod = at.max.y.min(bed.max.y) - at.min.y.max(bed.min.y) + rod > 0;
            let mut allowed =
                if overlaps_rod { c.extruder_clearance_height_to_rod } else { c.extruder_clearance_height_to_lid };
            if !intersection(&nozzle, &ring(&hull, 4.)).is_empty() {
                allowed = 0.;
            } else if rise > c.nozzle_height + EPSILON
                && !intersection(&body, &ring(&hull, c.extruder_clearance_radius)).is_empty()
            {
                allowed = allowed.min(c.nozzle_height);
            }
            if rise > allowed + EPSILON {
                return Err(crate::print::Error::Slicing(COMPACTED_CLEARANCE_ERROR.into()));
            }
        }
        Ok(())
    }

    fn compacted(&self, mut tower: Polygon, v: &mut Validation) -> Check {
        let c = &self.settings.config;
        let s = self.settings.scale;
        Self::grow_tower_for_lift(c, s, &mut tower);
        let ring = |p: &Polygon, d: f64| grow(p, 0.5 * (d - 0.2), s);
        let radius = c.extruder_clearance_radius;
        let nozzle = ring(&tower, 4.);
        let body = ring(&tower, radius);
        let mut offenders = vec![];
        let mut both = false;
        let mut object = None;
        for inst in self.copies() {
            let h = convex_hull(inst.hulls(s).into_iter().flat_map(|p| p.points).collect());
            if h.points.is_empty() {
                continue;
            }
            let short = s.unscaled(inst.o.max_z) <= c.nozzle_height + EPSILON;
            let outline = ring(&h, 4.);
            let near = !intersection(&nozzle, &outline).is_empty();
            let outline = if short { outline } else { ring(&h, radius) };
            if !near && (short || intersection(&body, &outline).is_empty()) {
                continue;
            }
            let clearance = if short { 4. } else { radius };
            both |= clearance > 4.;
            let a = bounds(&h);
            let b = bounds(&tower);
            let overlap =
                a.max.y.min(b.max.y) - a.min.y.max(b.min.y) + 2 * s.scaled(c.extruder_clearance_dist_to_rod * 0.5) > 0;
            let limit = if near {
                0.
            } else if overlap {
                c.extruder_clearance_height_to_rod
            } else {
                c.extruder_clearance_height_to_lid
            };
            let p = outline.into_iter().next().unwrap_or(h);
            object = offenders.is_empty().then(|| inst.target());
            v.heights.push((p.clone(), limit.min(c.nozzle_height) as f32));
            offenders.push(p)
        }
        if offenders.is_empty() {
            return Ok(());
        }
        v.collisions.extend(nozzle);
        if both {
            v.collisions.extend(body)
        }
        v.collisions.extend(offenders);
        let mut e = issue(COMPACTED_CLEARANCE_ERROR, "").kind(Kind::Layered);
        e.object = object;
        Err(e)
    }
}
