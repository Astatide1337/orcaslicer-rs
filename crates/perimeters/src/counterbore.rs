//! PerimeterGenerator::process_no_bridge. Move counterbore spans into the fill before generating walls.
use crate::{BridgeDetector, PerimeterGenerator};
use orca_config::enums::CounterboreHoleBridgingOption as Mode;
use orca_geometry::*;
use std::borrow::Cow;
impl PerimeterGenerator<'_> {
    pub(crate) fn counterbores(&self, fill: &mut SurfaceCollection) -> Cow<'_, [Surface]> {
        let cfg = self.region;
        let Some(lower) = self.lower.filter(|p| !p.is_empty() && cfg.counterbore_hole_bridging != Mode::None) else {
            return Cow::Borrowed(self.slices);
        };
        let spacing = self.inner.scaled_spacing(self.scale);
        let width = self.outer.scaled_width(self.scale);
        let margin = self.scale.scale(1.);
        let anchor = margin.min(spacing as f64).min(width as f64) as f32;
        let angle = if cfg.bridge_angle > 0. && !cfg.relative_bridge_angle {
            deg2rad(cfg.bridge_angle) + if cfg.align_infill_direction_to_model { self.model_rotation_rad } else { 0. }
        } else {
            0.
        };
        let mut all = self.slices.to_vec();
        let mut i = 0;
        while i < all.len() {
            if all[i].expolygon.holes.is_empty() {
                i += 1;
                continue;
            }
            let mut last = vec![all[i].expolygon.clone()];
            let unsupported = diff_ex_with(&last, lower, Safety::Offset);
            let mut areas = opening_ex(&unsupported, spacing as f32, Join::MITER);
            if areas.is_empty() {
                i += 1;
                continue;
            }
            let support = diff_ex_with(&last, &unsupported, Safety::Offset);
            let mut bridgeable = vec![];
            for area in &areas {
                let mut detector = BridgeDetector::new(std::slice::from_ref(area), &support, spacing / 4);
                if detector.detect_angle(angle) {
                    bridgeable.extend(union_ex(&detector.coverage(-1., true)))
                }
            }
            if bridgeable.is_empty() {
                i += 1;
                continue;
            }
            if cfg.counterbore_hole_bridging == Mode::Filled {
                areas = offset_ex(&areas, -(spacing as f32), Join::MITER);
                let allowed =
                    union_ex_pair(&last, &offset_ex(&bridgeable, (margin + (spacing / 2) as f64) as f32, Join::MITER));
                areas.retain(|p| {
                    let mut simplified = p.contour.clone();
                    simplified.douglas_peucker(spacing as f64);
                    let simple = union(&simplified);
                    let mut grown = offset_polygon(&p.contour, margin as f32, Join::MITER);
                    if simple.len() != 1
                        || grown.len() != 1
                        || !simple[0].angle_points(0., false).is_empty()
                        || intersection_ex(&bridgeable, p).is_empty()
                    {
                        return false;
                    }
                    let expanded = ExPolygon { contour: grown.pop().unwrap(), holes: p.holes.clone() };
                    diff_ex_with(&expanded, &allowed, Safety::Offset).is_empty()
                });
                areas = intersection_ex(&last, &offset_ex(&areas, spacing as f32 + anchor, Join::MITER));
                for area in &mut areas {
                    let mut j = 0;
                    while j < area.holes.len() {
                        let mut hole = area.holes[j].clone();
                        hole.set_counter_clockwise(true);
                        let ring = diff_ex_with(
                            &offset_ex(std::slice::from_ref(&hole), (width / 2) as f32, Join::MITER),
                            &hole,
                            Safety::Offset,
                        );
                        let wall = intersection_ex_with(&ring, area, Safety::Offset);
                        if !wall.is_empty() && intersection_ex_with(&wall, lower, Safety::Offset).is_empty() {
                            area.holes.remove(j);
                        } else {
                            j += 1
                        }
                    }
                    let mut j = 0;
                    while j < all.len() {
                        if j == i || intersection_ex(area, &all[j].expolygon).is_empty() {
                            j += 1;
                            continue;
                        }
                        let parts = offset2_ex(
                            std::slice::from_ref(&all[j].expolygon),
                            -(margin + spacing as f64) as f32,
                            spacing as f32,
                            Join::MITER,
                        );
                        for p in &parts {
                            let mut hole = p.contour.clone();
                            hole.set_counter_clockwise(false);
                            area.holes.push(hole)
                        }
                        if parts.len() == 1 {
                            all[j].expolygon = parts.into_iter().next().unwrap();
                            j += 1
                        } else {
                            let template = all.remove(j);
                            if j < i {
                                i -= 1
                            }
                            all.extend(parts.into_iter().map(|p| template.with_expolygon(p)))
                        }
                    }
                }
            } else {
                let remaining = diff_ex_with(&last, &areas, Safety::Offset);
                let mut filtered = vec![];
                for mut p in bridgeable {
                    p.douglas_peucker(spacing as f64);
                    filtered.extend(union_ex(&union(&p)))
                }
                let step = spacing as f32;
                filtered = opening_ex(&filtered, width as f32, Join::MITER);
                filtered = union_ex_pair(&offset_ex(&remaining, step, Join::MITER), &filtered);
                filtered = diff_ex_with(&offset_ex(&filtered, -step, Join::MITER), &remaining, Safety::Offset);
                filtered = opening_ex(&filtered, (width / 2) as f32, Join::MITER);
                filtered =
                    diff_ex(&offset_ex(&filtered, step, Join::MITER), &offset_ex(&remaining, -anchor, Join::MITER));
                let anchors = intersection_ex(&remaining, &offset_ex(&areas, anchor, Join::MITER));
                areas = opening_ex(&union_ex_pair(&filtered, &anchors), anchor, Join::MITER);
                if !areas.is_empty() {
                    last = remaining
                }
            }
            if areas.is_empty() {
                i += 1;
                continue;
            }
            last = diff_ex_with(&last, &areas, Safety::Offset);
            fill.append(areas, SurfaceType::Internal);
            let mut parts = last.into_iter().filter(|p| {
                if intersection_ex(&support, p).is_empty() {
                    fill.append([p.clone()], SurfaceType::Internal);
                    false
                } else {
                    true
                }
            });
            if let Some(p) = parts.next() {
                all[i].expolygon = p;
                let template = all[i].clone();
                all.extend(parts.map(|p| template.with_expolygon(p)));
                i += 1
            } else {
                all.remove(i);
            }
        }
        Cow::Owned(all)
    }
}
