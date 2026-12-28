//! Solid layers under tops and over bottoms, from PrintObject.cpp.
use super::perimeters::{polygons, surface_polygons};
use super::surfaces::expolygons;
use super::{LayerRegion, PrintObject, PrintSettings, Result};
use orca_config::enums::EnsureVerticalShellThickness;
use orca_config::static_config::PrintRegionConfig;
use orca_geometry::{
    BoundingBox, EPSILON, Extents, Join, JoinType, Polygon, SAFETY_OFFSET, Safety, SurfaceCollection, SurfaceType,
    clip_all_to_bbox, closing, diff, diff_ex, diff_ex_by_piece, diff_ex_with, intersection, intersection_ex,
    intersection_ex_by_piece, intersection_with, offset, offset_ex, offset2, offset2_ex, opening, union, union_ex,
};
use orca_toolpath::FlowRole;
use rayon::prelude::*;
use std::sync::Arc;

/// The outer surfaces of a layer, and where its walls leave room.
struct ShellSource {
    top: Vec<Polygon>,
    bottom: Vec<Polygon>,
    holes: Vec<Polygon>,
}
/// Merges neighbouring regions reliably, as a part of the width of an infill line.
const EXPANSION: f32 = 0.05;
use SurfaceType::{Bottom, BottomBridge, Internal, InternalSolid, InternalVoid, Top};

impl PrintObject {
    /// Turns infill close to a top or bottom surface into solid infill. Sloped walls get a shell of
    /// the full thickness that way.
    pub fn discover_vertical_shells(&mut self, print: &PrintSettings) -> Result<()> {
        let layers = self.shell_layers(print);
        let ensured =
            |config: &PrintRegionConfig| config.ensure_vertical_shell_thickness == EnsureVerticalShellThickness::All;
        if !self.regions.all.iter().any(|r| ensured(&r.config)) {
            return Ok(());
        }
        let this = &*self;
        // Surfaces of one region are covered by all others too, unless interfaces have shells.
        if self.regions.all.len() > 1 && !self.config.interface_shells {
            let sources: Vec<_> =
                (0..layers).into_par_iter().map(|i| this.shared_shell_source(print, i)).collect::<Result<_>>()?;
            // Regions with the same settings share their shell.
            type Shell = ([f64; 5], Vec<Polygon>, Vec<Polygon>);
            let shells = (0..layers).into_par_iter().map(|layer| -> Result<Vec<Shell>> {
                let mut shells: Vec<Shell> = vec![];
                for (i, region) in this.regions.all.iter().enumerate().filter(|(_, r)| ensured(&r.config)) {
                    let key = this.shell_key(print, layer, i)?;
                    if shells.iter().all(|s| s.0 != key) {
                        let (shell, holes) = this.accumulate_shell(&sources, layer, &region.config, key[4] as f32);
                        shells.push((key, shell, holes));
                    }
                }
                Ok(shells)
            });
            let shells: Vec<_> = shells.collect::<Result<_>>()?;
            return self.change_fill_surfaces(|this, layer, region| {
                if layer >= layers || !ensured(&this.regions.all[region].config) {
                    return Ok(None);
                }
                let key = this.shell_key(print, layer, region)?;
                let (_, shell, holes) = shells[layer].iter().find(|s| s.0 == key).unwrap();
                this.add_vertical_shell(print, layer, region, shell, holes)
            });
        }
        let holes: Vec<_> = self.layers[..layers]
            .par_iter()
            .map(|l| polygons(l.regions.iter().flat_map(|r| &r.fill_expolygons)))
            .collect();
        for region in 0..self.regions.all.len() {
            if !ensured(&self.regions.all[region].config) {
                continue;
            }
            let this = &*self;
            let sources: Vec<_> = (0..layers)
                .into_par_iter()
                .map(|i| {
                    let grow = this.shell_expansion(print, i, region)?;
                    let slices = &this.layers[i].regions[region].slices;
                    Ok(ShellSource {
                        top: grown(slices, &[Top], grow),
                        bottom: grown(slices, &[Bottom, BottomBridge], grow),
                        holes: holes[i].clone(),
                    })
                })
                .collect::<Result<_>>()?;
            self.change_fill_surfaces(|this, layer, r| {
                if r != region || layer >= layers {
                    return Ok(None);
                }
                let spacing = this.shell_key(print, layer, region)?[4] as f32;
                let (shell, holes) = this.accumulate_shell(&sources, layer, &this.regions.all[region].config, spacing);
                this.add_vertical_shell(print, layer, region, &shell, &holes)
            })?;
        }
        Ok(())
    }

    fn shell_expansion(&self, print: &PrintSettings, layer: usize, region: usize) -> Result<f32> {
        let flow = self.flow(print, &self.layers[layer], region, FlowRole::SolidInfill)?;
        Ok(flow.scaled_spacing(print.scale) as f32 * EXPANSION)
    }

    fn shared_shell_source(&self, print: &PrintSettings, index: usize) -> Result<ShellSource> {
        let scale = print.scale;
        let layer = &self.layers[index];
        let (mut top, mut bottom, mut holes) = (vec![], vec![], vec![]);
        // Imitates a single set of walls around all regions.
        let (mut walls, mut min_spacing) = (0f32, f32::MAX);
        for (i, region) in layer.regions.iter().enumerate() {
            let grow = self.shell_expansion(print, index, i)?;
            top.extend(grown(&region.slices, &[Top], grow));
            bottom.extend(grown(&region.slices, &[Bottom, BottomBridge], grow));
            let loops = self.regions.all[i].config.wall_loops;
            if loops > 0 {
                let outer = self.flow(print, layer, i, FlowRole::ExternalPerimeter)?;
                let inner = self.flow(print, layer, i, FlowRole::Perimeter)?;
                let (outer_spacing, spacing) = (outer.scaled_spacing(scale), inner.scaled_spacing(scale));
                walls = walls.max(
                    0.5 * (outer.scaled_width(scale) + outer_spacing) as f32 + (loops as f32 - 1.) * spacing as f32,
                );
                min_spacing = min_spacing.min(outer_spacing.min(spacing) as f32);
            }
            holes.extend(polygons(&region.fill_expolygons));
        }
        if walls > 0. {
            // The islands have to grow to merge.
            let grow = 0.3 * min_spacing;
            holes.extend(offset2(&layer.lslices, grow, -walls - 0.3 * min_spacing, Join::MITER));
        }
        Ok(ShellSource { top: union(&top), bottom: union(&bottom), holes: union(&holes) })
    }

    /// The settings that a shell depends on, the last one being the spacing of outer walls.
    fn shell_key(&self, print: &PrintSettings, layer: usize, region: usize) -> Result<[f64; 5]> {
        let config = &self.regions.all[region].config;
        let flow = self.flow(print, &self.layers[layer], region, FlowRole::ExternalPerimeter)?;
        Ok([
            config.top_shell_layers.into(),
            config.top_shell_thickness,
            config.bottom_shell_layers.into(),
            config.bottom_shell_thickness,
            flow.scaled_spacing(print.scale) as f64,
        ])
    }

    /// The outer surfaces of the layers within the thickness of the shell, and what is inside of the
    /// walls on all of them.
    fn accumulate_shell(
        &self,
        sources: &[ShellSource],
        index: usize,
        config: &PrintRegionConfig,
        wall_spacing: f32,
    ) -> (Vec<Polygon>, Vec<Polygon>) {
        let layer = &self.layers[index];
        let (mut shell, mut holes) = (vec![], sources[index].holes.clone());
        let combine_holes = |holes: &mut Vec<Polygon>, other: &[Polygon]| {
            *holes = if holes.is_empty() || other.is_empty() { vec![] } else { intersection(&*holes, other) }
        };
        let combine_shells = |shell: &mut Vec<Polygon>, other: &[Polygon]| {
            if shell.is_empty() {
                *shell = other.to_vec();
            } else if !other.is_empty() {
                shell.extend_from_slice(other);
                *shell = union(&*shell);
            }
        };
        // A shell of one layer still needs a neighbour to rest on.
        let anchor = |surfaces: &[Polygon], neighbour: usize| {
            intersection(&offset(surfaces, wall_spacing, Join::MITER), &polygons(&self.layers[neighbour].lslices))
        };
        if config.top_shell_layers > 0 {
            let last = index as i64 + i64::from(config.top_shell_layers);
            let within = |&i: &usize| {
                (i as i64) < last || self.layers[i].print_z - layer.print_z < config.top_shell_thickness - EPSILON
            };
            let above = (index + 1..sources.len()).take_while(within);
            let mut any = false;
            for i in above {
                any = true;
                combine_holes(&mut holes, &sources[i].holes);
                combine_shells(&mut shell, &sources[i].top);
            }
            if !any && index + 1 < sources.len() {
                combine_shells(&mut shell, &anchor(&sources[index].top, index + 1));
            }
        }
        if config.bottom_shell_layers > 0 {
            let bottom_z = layer.print_z - layer.height;
            let last = index as i64 - i64::from(config.bottom_shell_layers);
            let within = |&i: &usize| {
                let below = &self.layers[i];
                i as i64 > last || bottom_z - (below.print_z - below.height) < config.bottom_shell_thickness - EPSILON
            };
            let mut any = false;
            for i in (0..index).rev().take_while(within) {
                any = true;
                combine_holes(&mut holes, &sources[i].holes);
                combine_shells(&mut shell, &sources[i].bottom);
            }
            if !any && index > 0 {
                combine_shells(&mut shell, &anchor(&sources[index].bottom, index - 1));
            }
        }
        (shell, holes)
    }

    fn add_vertical_shell(
        &self,
        print: &PrintSettings,
        layer: usize,
        region: usize,
        shell: &[Polygon],
        holes: &[Polygon],
    ) -> Result<Option<SurfaceCollection>> {
        let scale = print.scale;
        let fill = &self.layers[layer].regions[region].fill_surfaces;
        let of = |kinds: &[SurfaceType]| surface_polygons(fill.filter_by_types(kinds));
        let internal = of(&[Internal, InternalVoid, InternalSolid]);
        let mut shell = intersection_with(shell, &internal, Safety::Offset);
        shell.extend(diff(&internal, holes));
        if shell.is_empty() {
            return Ok(None);
        }
        shell.extend(of(&[InternalSolid]));

        let flow = self.flow(print, &self.layers[layer], region, FlowRole::SolidInfill)?;
        let spacing = flow.scaled_spacing(scale) as f32 * 1.05;
        // Drops what is narrower than a line, closes gaps that sparse infill cannot fill and overlaps
        // with the other regions a little.
        let narrow_shell = 0.5 * 0.65 * spacing;
        let narrow_sparse = 0.5 * 1.2 * spacing;
        let overlap = 0.2 * spacing;
        let opened = offset2_ex(&union_ex(&shell), -narrow_shell, narrow_shell + narrow_sparse, Join::SQUARE);
        let mut regular = offset_ex(&opened, -(narrow_sparse - overlap), Join::SQUARE);

        // Tiny drops go, unless they cover an internal surface.
        let object_volume = match (layer.checked_sub(1), self.layers.get(layer + 1)) {
            (Some(lower), Some(upper)) => polygons(&intersection_ex_by_piece(
                &self.layers[lower].lslices,
                &polygons(&upper.lslices),
                Safety::None,
                scale,
            )),
            _ => vec![],
        };
        let epsilon = scale.scaled_epsilon();
        let internal_volume = closing(&internal, epsilon as f32, epsilon as f32, Join::MITER);
        let bboxes: Vec<BoundingBox> = internal_volume.iter().map(|p| [p.clone()].extents()).collect();
        let area = |mm: f64| f64::from(spacing * scale.scaled(mm) as f32);
        regular.retain(|e| {
            let hidden = || {
                let mut near = e.extents();
                near.offset(epsilon);
                diff(e, &clip_all_to_bbox(&object_volume, near, false)).is_empty()
            };
            if !(e.area() < area(1.5) || e.area() < area(8.) && hidden()) {
                return true;
            }
            let expanded = offset(&polygons([e]), spacing, Join::MITER);
            let bbox = expanded.extents();
            let near: Vec<_> =
                internal_volume.iter().zip(&bboxes).filter(|(_, b)| b.overlap(bbox)).map(|(p, _)| p.clone()).collect();
            diff(&near, &expanded).len() < near.len()
        });
        if regular.is_empty() {
            return Ok(None);
        }

        let solid = intersection_ex(&internal, &regular);
        let regular = polygons(&regular);
        let rest = |kind| diff_ex_by_piece(&expolygons(fill.filter_by_types(&[kind])), &regular, Safety::None, scale);
        let (sparse, void) = (rest(Internal), rest(InternalVoid));
        let mut out = fill.clone();
        out.keep_types(&[Top, Bottom, BottomBridge]);
        out.append(sparse, Internal);
        out.append(void, InternalVoid);
        out.append(solid, InternalSolid);
        Ok(Some(out))
    }

    /// Projects tops down and bottoms up, one layer after another, where the thickness of the shell
    /// along slopes is not ensured.
    pub fn discover_horizontal_shells(&mut self, print: &PrintSettings) -> Result<()> {
        // Regions do not depend on each other.
        let this = &*self;
        let changed = (0..self.regions.all.len()).into_par_iter().map(|region| {
            let mut fill = this.layers.iter().map(|l| l.regions[region].fill_surfaces.clone()).collect::<Vec<_>>();
            this.region_horizontal_shells(print, region, &mut fill)?;
            Ok(fill)
        });
        for (region, fill) in changed.collect::<Result<Vec<_>>>()?.into_iter().enumerate() {
            for (layer, fill) in self.layers.iter_mut().zip(fill) {
                layer.regions[region].fill_surfaces = fill;
            }
        }
        Ok(())
    }

    fn region_horizontal_shells(
        &self,
        print: &PrintSettings,
        region: usize,
        fill: &mut [SurfaceCollection],
    ) -> Result<()> {
        use EnsureVerticalShellThickness as Ensure;
        let regions = Arc::clone(&self.regions);
        let config = &regions.all[region].config;
        let ensure = config.ensure_vertical_shell_thickness;
        for (i, layer) in self.layers.iter().enumerate() {
            if matches_layer_pattern(&config.extra_solid_infills, i as i32) {
                fill[i].change_to_new_type(Internal, InternalSolid);
            }
            // The vertical shells are enough then.
            if ensure == Ensure::All {
                continue;
            }
            for kind in [Top, Bottom, BottomBridge] {
                let down = kind == Top;
                let count = if down { config.top_shell_layers } else { config.bottom_shell_layers };
                if count == 0 {
                    continue;
                }
                let LayerRegion { slices, .. } = &layer.regions[region];
                let mut solid =
                    surface_polygons(slices.filter_by_types(&[kind]).chain(fill[i].filter_by_types(&[kind])));
                if solid.is_empty() {
                    continue;
                }
                let bottom_z = |i: usize| self.layers[i].print_z - self.layers[i].height;
                let within = |&n: &usize| {
                    if down {
                        ((i - n) as i64) < i64::from(count)
                            || layer.print_z - self.layers[n].print_z < config.top_shell_thickness - EPSILON
                    } else {
                        ((n - i) as i64) < i64::from(count)
                            || bottom_z(n) - bottom_z(i) < config.bottom_shell_thickness - EPSILON
                    }
                };
                let neighbours: Vec<_> = if down {
                    (0..i).rev().take_while(within).collect()
                } else {
                    (i + 1..self.layers.len()).take_while(within).collect()
                };
                for n in neighbours {
                    let internal = surface_polygons(
                        fill[n].surfaces.iter().filter(|s| matches!(s.surface_type, Internal | InternalSolid)),
                    );
                    let mut new_solid = intersection_with(&solid, &internal, Safety::Offset);
                    let hollow = config.sparse_infill_density == 0.;
                    if new_solid.is_empty() {
                        // In hollow objects a shell only continues what the last layer has.
                        if hollow || matches!(ensure, Ensure::CriticalOnly | Ensure::None) {
                            break;
                        }
                        continue;
                    }
                    let too_narrow = |solid: &[Polygon], margin: f32| {
                        let join = Join::new(JoinType::Miter, 5.);
                        diff(solid, &opening(solid, margin, margin + SAFETY_OFFSET, join))
                    };
                    let factor = match ensure {
                        _ if hollow => 1f32,
                        Ensure::None => 0.5,
                        Ensure::CriticalOnly => 0.2,
                        _ => 0.,
                    };
                    if factor > 0. {
                        // Thinner than a wall it probably only crosses a sloped wall.
                        let wall = self.flow(print, &self.layers[n], region, FlowRole::ExternalPerimeter)?;
                        let narrow = too_narrow(&new_solid, wall.scaled_width(print.scale) as f32 * factor);
                        if !narrow.is_empty() {
                            solid = diff(&new_solid, &narrow);
                            new_solid = solid.clone();
                        }
                    }
                    // The infill needs some width, or it might collapse.
                    let line = self.flow(print, layer, region, FlowRole::SolidInfill)?.scaled_width(print.scale);
                    let margin = if ensure != Ensure::None { 3f32 } else { 1. } * line as f32;
                    let narrow = too_narrow(&new_solid, margin);
                    if !narrow.is_empty() {
                        // Bridges grew into their anchors, which have to stay.
                        let internal = surface_polygons(
                            fill[n]
                                .surfaces
                                .iter()
                                .filter(|s| s.surface_type.is_internal() && !s.surface_type.is_bridge()),
                        );
                        new_solid.extend(intersection(&offset(&narrow, margin, Join::MITER), &internal));
                    }

                    let mut old = std::mem::take(&mut fill[n]);
                    new_solid.extend(surface_polygons(old.filter_by_types(&[InternalSolid])));
                    let internal_solid = union_ex(&new_solid);
                    let mut covered = polygons(&internal_solid);
                    fill[n].set(internal_solid, InternalSolid);
                    let sparse: Vec<_> = old.filter_by_types(&[Internal]).collect();
                    let internal = diff_ex_with(&sparse, &covered, Safety::Offset);
                    covered.extend(polygons(&internal));
                    fill[n].append(internal, Internal);
                    old.keep_types(&[Top, Bottom, BottomBridge]);
                    for group in old.group() {
                        fill[n].append_from(diff_ex(&group, &covered), group[0]);
                    }
                }
            }
        }
        Ok(())
    }
}

fn grown(slices: &SurfaceCollection, kinds: &[SurfaceType], delta: f32) -> Vec<Polygon> {
    offset(&slices.filter_by_types(kinds).collect::<Vec<_>>(), delta, Join::MITER)
}

/// `std::stoi`: the number at the start of a text.
fn leading_int(text: &str) -> Option<i32> {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    text[..text.len() - digits.len() + end].parse().ok()
}

/// Whether a layer, counted from 0, is in a list of layers "1,7,9#2" or in a period "5#1", which
/// both count from 1. The number after `#` is how many layers match in a row.
fn matches_layer_pattern(pattern: &str, layer: i32) -> bool {
    let layer = layer + 1;
    let text: String = pattern.chars().filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r')).collect();
    let text = text.strip_prefix(['"', '\'']).unwrap_or(&text);
    let text = text.strip_suffix(['"', '\'']).unwrap_or(text);
    let parse = |text: &str| {
        let Some((first, count)) = text.split_once('#') else { return Some((leading_int(text)?, 1)) };
        Some((leading_int(first)?, if count.is_empty() { 1 } else { leading_int(count)? }))
    };
    if text.contains(',') {
        return text.split(',').filter_map(|t| Some((parse(t)?, t.contains('#')))).any(|((first, count), counted)| {
            (!counted || first > 0 && count > 0)
                && layer >= first
                && i64::from(layer) < i64::from(first) + i64::from(count)
        });
    }
    parse(text).is_some_and(|(period, count)| period > 0 && count > 0 && layer >= period && layer % period < count)
}
