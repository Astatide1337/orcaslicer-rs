//! Finds out what each part of a layer is, from PrintObject.cpp and LayerRegion.cpp.
use super::perimeters::{polygons, surface_polygons};
use super::{PrintObject, PrintRegion, PrintSettings, Result};
use orca_config::enums::{
    CounterboreHoleBridgingOption, EnableExtraBridgeLayer, SupportType, TopSurfaceExpansionDirection,
};
use orca_geometry::{
    BoundingBox, EPSILON, ExPolygon, Extents, Join, JoinType, Safety, Surface, SurfaceCollection, SurfaceType,
    clip_all_to_bbox, diff_ex, diff_ex_by_piece, diff_ex_with, intersection, intersection_ex, intersection_ex_by_piece,
    intersection_ex_with, offset_ex, opening_ex, union_ex, union_ex_pair, union_safety_offset_ex,
};
use orca_toolpath::FlowRole;
use rayon::prelude::*;
use std::sync::Arc;

pub(super) fn expolygons<'a>(src: impl IntoIterator<Item = &'a Surface>) -> Vec<ExPolygon> {
    src.into_iter().map(|s| s.expolygon.clone()).collect()
}
pub(super) fn typed(src: impl IntoIterator<Item = ExPolygon>, kind: SurfaceType) -> Vec<Surface> {
    src.into_iter().map(|expolygon| Surface { surface_type: kind, expolygon, ..Surface::default() }).collect()
}
pub(super) fn of_type(src: &[Surface], kind: SurfaceType) -> impl Iterator<Item = &Surface> {
    src.iter().filter(move |s| s.surface_type == kind)
}
pub(super) fn inflated(mut bbox: BoundingBox, delta: f64) -> BoundingBox {
    bbox.offset(delta);
    bbox
}

impl PrintObject {
    /// Computes something for each region of each layer.
    pub(super) fn map_regions<T: Send>(&self, f: impl Fn(usize, usize) -> Result<T> + Sync) -> Result<Vec<Vec<T>>> {
        let regions = self.regions.all.len();
        (0..self.layers.len())
            .into_par_iter()
            .map(|layer| (0..regions).into_par_iter().map(|region| f(layer, region)).collect())
            .collect()
    }

    /// The layers with a solid bottom in vase mode, otherwise all of them.
    pub(super) fn shell_layers(&self, print: &PrintSettings) -> usize {
        let all = self.layers.len();
        match self.regions.all.first() {
            Some(region) if print.config.spiral_mode => (region.config.bottom_shell_layers as usize).min(all),
            _ => all,
        }
    }

    /// Splits the slices of every region into top, bottom, bridge and internal surfaces, then the
    /// areas for the infill alike.
    pub fn detect_surfaces_type(&mut self, print: &PrintSettings) -> Result<()> {
        use EnableExtraBridgeLayer::{ApplyToAll, ExternalBridgeOnly};
        let spiral = print.config.spiral_mode;
        let layers = self.shell_layers(print);
        // The last layer of the bottom of a vase becomes the top surface.
        let typed_layers = if spiral && layers > 1 { layers - 1 } else { layers };
        let this = &*self;
        let slices = self.map_regions(|layer, region| {
            if layer < typed_layers {
                return this.region_surfaces(print, layer, region);
            }
            let mut slices = this.layers[layer].regions[region].slices.clone();
            slices.set_type(if layer < layers { SurfaceType::Top } else { SurfaceType::Internal });
            Ok(slices.surfaces)
        })?;
        for (layer, slices) in self.layers.iter_mut().zip(slices) {
            for (region, slices) in layer.regions.iter_mut().zip(slices) {
                region.slices.surfaces = slices;
            }
        }
        if matches!(self.config.enable_extra_bridge_layer, ApplyToAll | ExternalBridgeOnly) {
            self.add_second_bridges(print)?;
        }
        self.layers.par_iter_mut().flat_map(|l| &mut l.regions).for_each(|region| {
            // Clips the slices of each type to the area inside of the walls.
            let boundaries = polygons(&region.fill_expolygons);
            region.fill_surfaces.surfaces.clear();
            for kind in SurfaceType::ALL {
                let own = expolygons(of_type(&region.slices.surfaces, kind));
                if !own.is_empty() {
                    let own = intersection_ex_by_piece(&own, &boundaries, Safety::None, print.scale);
                    region.fill_surfaces.append(own, kind);
                }
            }
        });
        Ok(())
    }

    fn region_surfaces(&self, print: &PrintSettings, layer_index: usize, region: usize) -> Result<Vec<Surface>> {
        let scale = print.scale;
        let config = &self.config;
        let region_config = &self.regions.all[region].config;
        let layer = &self.layers[layer_index];
        let upper = self.layers.get(layer_index + 1);
        let lower = layer_index.checked_sub(1).map(|i| &self.layers[i]);
        let interface_shells = !print.config.spiral_mode && config.interface_shells;
        let width = |role| -> Result<_> { Ok(self.flow(print, layer, region, role)?.scaled_width(scale)) };

        // Bridges are not needed where soluble support carries the overhang.
        let mut supported = self.has_support()
            && config.support_top_z_distance == 0.
            && matches!(config.support_type, SupportType::NormalAuto | SupportType::TreeAuto);
        if config.support_type == SupportType::NormalAuto {
            supported &= !config.bridge_no_support;
        } else if config.support_type == SupportType::TreeAuto {
            supported &= config.support_interface_top_layers > 0
                && config.max_bridge_length == 0.
                && !config.support_critical_regions_only;
        }
        let overhang = if supported { SurfaceType::Bottom } else { SurfaceType::BottomBridge };

        let own = &layer.regions[region].slices.surfaces;
        // Collapses very narrow parts.
        let narrow = width(FlowRole::ExternalPerimeter)? as f32 / 10.;
        let mut slices = expolygons(own);
        // The walls add area where they close a counterbore hole.
        if region_config.counterbore_hole_bridging == CounterboreHoleBridgingOption::Filled {
            slices = union_ex_pair(&slices, &expolygons(&layer.regions[region].fill_surfaces.surfaces));
        }

        let whole = |kind| own.iter().map(|s| Surface { surface_type: kind, ..s.clone() }).collect::<Vec<_>>();
        let mut top = if let Some(upper) = upper {
            let uncovered = if interface_shells {
                diff_ex_with(&slices, &upper.regions[region].slices.surfaces, Safety::Offset)
            } else {
                diff_ex_by_piece(&slices, &polygons(&upper.lslices), Safety::Offset, scale)
            };
            typed(opening_ex(&uncovered, narrow, Join::MITER), SurfaceType::Top)
        } else {
            whole(SurfaceType::Top)
        };
        let mut bottom = if let Some(lower) = lower {
            let hanging = diff_ex_by_piece(&slices, &polygons(&lower.lslices), Safety::Offset, scale);
            let mut bottom = typed(opening_ex(&hanging, narrow, Join::MITER), overhang);
            if interface_shells {
                // What lies on another region is a bottom, but no bridge.
                let on_others = diff_ex_with(
                    &intersection(&slices, &lower.lslices),
                    &lower.regions[region].slices.surfaces,
                    Safety::Offset,
                );
                bottom.extend(typed(opening_ex(&on_others, narrow, Join::MITER), SurfaceType::Bottom));
            }
            bottom
        } else {
            whole(SurfaceType::Bottom)
        };

        // A thin membrane is a top and a bottom. It counts as a bottom, which may be a bridge.
        if !top.is_empty() && !bottom.is_empty() {
            let cracks = intersection_ex_by_piece(&expolygons(&top), &surface_polygons(&bottom), Safety::None, scale);
            if !cracks.is_empty() {
                if lower.is_some() {
                    let threshold = (-width(FlowRole::ExternalPerimeter)? as f64 * 1.5) as f32;
                    for crack in &cracks {
                        if offset_ex(crack, threshold, Join::MITER).is_empty() {
                            remove_small_crack(&mut bottom, crack, threshold, scale.scaled_epsilon());
                        }
                    }
                }
                let rest = diff_ex_by_piece(&expolygons(&top), &surface_polygons(&bottom), Safety::None, scale);
                top = typed(rest, SurfaceType::Top);
            }
        }

        if region_config.top_surface_expansion > 0.
            && region_config.top_shell_layers > 0
            && region_config.top_surface_density > 0.
            && !top.is_empty()
        {
            top = self.expand_top(print, layer_index, region, &slices, &top, &bottom)?;
        }

        let mut solid = surface_polygons(&top);
        solid.extend(surface_polygons(&bottom));
        let previous = if interface_shells { slices } else { expolygons(own) };
        let mut out = typed(diff_ex_by_piece(&previous, &solid, Safety::None, scale), SurfaceType::Internal);
        out.extend(top);
        out.extend(bottom);
        Ok(out)
    }

    /// Grows the top surfaces under what rises from them. Every island grows on its own.
    fn expand_top(
        &self,
        print: &PrintSettings,
        layer_index: usize,
        region: usize,
        slices: &[ExPolygon],
        top: &[Surface],
        bottom: &[Surface],
    ) -> Result<Vec<Surface>> {
        let scale = print.scale;
        let layer = &self.layers[layer_index];
        let config = &self.regions.all[region].config;
        let flow = |role| self.flow(print, layer, region, role);
        let top = union_ex(top);
        let loops = if config.only_one_wall_top { config.wall_loops.min(1) } else { config.wall_loops };
        let walls = if loops <= 0 {
            0.
        } else {
            flow(FlowRole::ExternalPerimeter)?.scaled_width(scale) as f64
                + flow(FlowRole::Perimeter)?.scaled_spacing(scale) as f64 * f64::from(loops - 1)
        };
        let margin = scale.scale(config.top_surface_expansion_margin);
        // Thinner than about two lines there is no infill to extend.
        let min_top = flow(FlowRole::TopSolidInfill)?.scaled_width(scale) as f32;
        let mut grown = vec![];
        for island in union_ex(slices) {
            let infill =
                if walls > 0. { offset_ex(&island, -(walls as f32), Join::MITER) } else { vec![island.clone()] };
            let near = clip_all_to_bbox(&top, inflated(island.extents(), scale.scaled_epsilon()), false);
            let island_top = intersection_ex(&near, &infill);
            if opening_ex(&island_top, min_top, Join::MITER).is_empty() {
                continue;
            }
            let delta = scale.scale(config.top_surface_expansion) as f32;
            let mut expanded = offset_ex(&island_top, delta, Join::new(JoinType::Miter, 2.));
            if config.top_surface_expansion_direction != TopSurfaceExpansionDirection::InwardAndOutward {
                let outline: Vec<_> = island_top.iter().map(|e| e.contour.clone()).collect();
                let outline = union_ex(&outline);
                expanded = if config.top_surface_expansion_direction == TopSurfaceExpansionDirection::Inward {
                    intersection_ex(&expanded, &outline)
                } else {
                    diff_ex(&expanded, &diff_ex(&outline, &island_top))
                };
            }
            let allowed = if margin > 0. { offset_ex(&infill, -(margin as f32), Join::MITER) } else { infill };
            grown.extend(intersection_ex(&expanded, &allowed));
        }
        Ok(typed(diff_ex(&union_ex_pair(&top, &grown), bottom), SurfaceType::Top))
    }

    /// Internal surfaces above a bridge become a bridge as well.
    fn add_second_bridges(&mut self, print: &PrintSettings) -> Result<()> {
        use SurfaceType::{BottomBridge, Internal, Top};
        let scale = print.scale;
        let this = &*self;
        let changed = self.map_regions(|upper, region| {
            let Some(layer) = upper.checked_sub(1).map(|i| &this.layers[i]) else { return Ok(None) };
            let bridges = surface_polygons(of_type(&layer.regions[region].slices.surfaces, BottomBridge));
            if bridges.is_empty() {
                return Ok(None);
            }
            // Bridges no wider than the walls on both sides have no infill to repeat.
            let inner_walls = i64::from((this.regions.all[region].config.wall_loops - 1).max(0));
            let width = |role| -> Result<_> { Ok(this.flow(print, layer, region, role)?.scaled_width(scale)) };
            let walls = (width(FlowRole::ExternalPerimeter)? + width(FlowRole::Perimeter)? * inner_walls) as f32;
            let surfaces = &this.layers[upper].regions[region].slices.surfaces;
            // Small islands within a top surface would show.
            let top = offset_ex(&expolygons(of_type(surfaces, Top)), walls, Join::MITER);
            let mut out = vec![];
            for surface in surfaces {
                if surface.surface_type != Internal {
                    out.push(surface.clone());
                    continue;
                }
                let own = surface_polygons([surface]);
                let mut overlap = intersection_ex_with(&own, &bridges, Safety::Offset);
                overlap = offset_ex(&offset_ex(&overlap, -walls, Join::MITER), walls, Join::MITER);
                if !top.is_empty() && !overlap.is_empty() {
                    overlap = diff_ex_with(&overlap, &top, Safety::Offset);
                }
                let rest = diff_ex_with(&own, &overlap, Safety::Offset);
                out.extend(typed(union_safety_offset_ex(&rest), Internal));
                out.extend(typed(union_safety_offset_ex(&overlap), BottomBridge));
            }
            Ok(Some(out))
        })?;
        for (layer, changed) in self.layers.iter_mut().zip(changed) {
            for (region, changed) in layer.regions.iter_mut().zip(changed) {
                if let Some(surfaces) = changed {
                    region.slices.surfaces = surfaces;
                }
            }
        }
        Ok(())
    }

    /// Without solid layers the top and bottom are infill, and at full density all infill is solid.
    pub fn prepare_fill_surfaces(&mut self, print: &PrintSettings) {
        let spiral = print.config.spiral_mode;
        let regions = Arc::clone(&self.regions);
        for layer in &mut self.layers {
            for (region, PrintRegion { config, .. }) in layer.regions.iter_mut().zip(&regions.all) {
                let dense = !spiral && (config.sparse_infill_density - 100.).abs() < EPSILON;
                for surface in &mut region.fill_surfaces.surfaces {
                    let kind = &mut surface.surface_type;
                    if !spiral && config.top_shell_layers == 0 && kind.is_top()
                        || config.bottom_shell_layers == 0 && kind.is_bottom()
                    {
                        *kind = SurfaceType::Internal;
                    }
                    if dense && *kind == SurfaceType::Internal {
                        *kind = SurfaceType::InternalSolid;
                    }
                }
            }
        }
    }

    /// Replaces the areas for the infill where `f` returns new ones.
    pub(super) fn change_fill_surfaces(
        &mut self,
        f: impl Fn(&Self, usize, usize) -> Result<Option<SurfaceCollection>> + Sync,
    ) -> Result<()> {
        let this = &*self;
        let changed = self.map_regions(|layer, region| f(this, layer, region))?;
        for (layer, changed) in self.layers.iter_mut().zip(changed) {
            for (region, changed) in layer.regions.iter_mut().zip(changed) {
                if let Some(surfaces) = changed {
                    region.fill_surfaces = surfaces;
                }
            }
        }
        Ok(())
    }
}

/// Leaves a crack to the top surface, unless it is a part of a large bottom surface.
fn remove_small_crack(bottom: &mut Vec<Surface>, crack: &ExPolygon, threshold: f32, epsilon: f64) {
    let bbox = crack.extents();
    let part_of_large = bottom.iter().any(|s| {
        let near = inflated(s.expolygon.extents(), epsilon);
        near.contains(bbox.min)
            && near.contains(bbox.max)
            // The reference asks for a safety offset here, but this overload of its diff_ex ignores that.
            && diff_ex(crack, &s.expolygon).is_empty()
            && s.expolygon.area() > crack.area() * 2.
            && !offset_ex(&diff_ex(&s.expolygon, crack), threshold, Join::MITER).is_empty()
    });
    if part_of_large {
        return;
    }
    let grown = offset_ex(crack, -threshold, Join::MITER);
    let bbox = grown.extents();
    *bottom = std::mem::take(bottom)
        .into_iter()
        .flat_map(|s| {
            if s.expolygon.extents().overlap(bbox) {
                typed(diff_ex(&s.expolygon, &grown), s.surface_type)
            } else {
                vec![s]
            }
        })
        .collect();
}
