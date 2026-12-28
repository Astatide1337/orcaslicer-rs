//! SupportMaterial.cpp. Project normal contacts from the roof down to the bed.
use crate::grid::Grid;
use crate::{GeneratorLayer as G, Kind, SupportParameters, base::trim_by_object, smooth::smooth_outward, sync_gap};
use orca_config::enums::SupportMaterialStyle;
use orca_geometry::*;
use orca_slicer::{print::Layer, slicing::SlicingParameters};

pub struct Projection<'a> {
    pub slicing: &'a SlicingParameters,
    pub bridges: &'a [crate::BridgeClearance],
    pub support: &'a SupportParameters,
    pub object: &'a [Layer],
    pub covered: &'a [Vec<Polygon>],
    pub sharp: &'a [Vec<ExPolygon>],
    pub surfaces: &'a [Vec<Polygon>],
}

impl Projection<'_> {
    fn snug(&self, paths: &[Polygon]) -> Vec<Polygon> {
        let closed = closing(paths, 2e6, 2e6, Join::SQUARE);
        let spacing = Scale::Standard.scale(self.support.base.spacing as f64) as f32;
        smooth_outward(closed, spacing as i64)
    }
    fn expansion(&self) -> i64 {
        self.support.base.scaled_spacing(Scale::Standard) / 2 + 5
    }
    pub fn fill_contact(&self, layer: &mut G, margin: &[Polygon], width: f32) {
        if self.support.style == SupportMaterialStyle::Snug {
            layer.polygons = self.snug(&layer.polygons);
            layer.contact = Some(layer.polygons.clone());
            return;
        }
        let grid = Grid::new(self.support, std::mem::take(&mut layer.polygons), margin.to_vec());
        let contact = grid.extract(-3, true);
        let i = layer.above.unwrap();
        if i > 0 && !self.slicing.zero_gap_interface_top {
            let lower: Vec<_> = self.object[i - 1].lslices.iter().flat_map(ExPolygon::contours).cloned().collect();
            let lower = opening(&lower, width * 0.5, width * 1.1, Join::SQUARE);
            let dense = diff(layer.overhang.as_ref().unwrap(), &lower);
            if !dense.is_empty() {
                let dense = diff(&offset(&dense, width * 0.1, Join::MITER), margin);
                let grid = Grid::new(self.support, intersection(&dense, &contact), margin.to_vec());
                layer.polygons = grid.extract(self.expansion(), false);
            }
        } else {
            layer.polygons = grid.extract(self.expansion(), true);
        }
        layer.contact = Some(contact);
    }
    fn project(&self, i: usize, raw: &[Polygon], mask: Option<&Vec<Polygon>>) -> (Vec<Polygon>, Vec<Polygon>) {
        let trim;
        let clip = if let Some(mask) = mask {
            mask
        } else {
            trim = offset(&self.object[i].lslices, 100., Join::MITER);
            &trim
        };
        let mut paths = diff(raw, clip);
        for p in &mut paths {
            p.remove_sticks();
        }
        paths.retain(|p| p.points.len() >= 3);
        if self.support.style == SupportMaterialStyle::Snug {
            let area = self.snug(&paths);
            (area.clone(), area)
        } else {
            let grid = Grid::new(self.support, paths, clip.clone());
            (grid.extract(self.expansion(), true), grid.extract(-3, true))
        }
    }
    fn bottom(&self, i: usize, belt: bool, top: &[G], raw: &[Polygon], areas: &mut [Vec<Polygon>]) -> Option<G> {
        let p = self.slicing;
        let q = self.support;
        let floor;
        let surfaces = if belt {
            floor = vec![q.belt?.half_plane(self.object[i].print_z, true)];
            &floor
        } else {
            &self.surfaces[i]
        };
        if surfaces.is_empty() {
            return None;
        }
        let touching = intersection(surfaces, raw);
        if touching.is_empty() {
            return None;
        }
        let bottom_z = self.object[i].print_z;
        let (mut height, mut print_z) = if belt || q.independent && !p.zero_gap_interface_bottom {
            let h = q.bottom.height as f64;
            (h, bottom_z + h + p.gap_object_support)
        } else {
            let j = if q.independent { i + 1 } else { sync_gap(self.object, i, p.gap_object_support, false)? };
            (self.object[j].height, self.object[j].print_z)
        };
        if !p.zero_gap_interface_bottom {
            for other in top {
                if other.print_z >= print_z + q.min_height + EPSILON {
                    break;
                }
                if other.print_z > print_z - q.min_height - EPSILON {
                    let delta = print_z - other.print_z;
                    if delta > 0. && height - delta <= q.min_height {
                        continue;
                    }
                    print_z = other.print_z;
                    height -= delta;
                    break;
                }
            }
        }
        let polygons = offset(&touching, q.base.scaled_width(Scale::Standard) as f32, Join::SQUARE);
        let trim = offset(&touching, 100., Join::MITER);
        for (l, area) in self.object.iter().zip(areas).skip(i + 1) {
            if l.print_z > print_z - EPSILON {
                break;
            }
            if !area.is_empty() {
                *area = diff(area, &trim);
            }
        }
        Some(G {
            kind: Kind::BottomContact,
            below: Some(i),
            bottom_z,
            height,
            print_z,
            bridging: q.bottom.bridge,
            polygons,
            ..G::default()
        })
    }
    pub fn project_contacts(&self, top: &[G]) -> (Vec<G>, Vec<Vec<Polygon>>) {
        if top.is_empty() {
            return (vec![], vec![]);
        }
        let mut areas = vec![vec![]; self.object.len()];
        let mut bottom = Vec::new();
        let mut paths = Vec::new();
        let mut enforced = Vec::new();
        let mut end = top.len();
        for i in (0..self.object.len().saturating_sub(1)).rev() {
            while end > 0 && top[end - 1].print_z > self.object[i].print_z - EPSILON {
                end -= 1;
                let l = &top[end];
                let mut new = l.contact.clone().unwrap_or_default();
                if self.covered.is_empty()
                    && let Some(e) = &l.enforcer
                {
                    enforced.extend_from_slice(e);
                }
                if let Some(overhang) = &l.overhang {
                    new.extend(offset(overhang, 100., Join::MITER));
                }
                paths.extend(union(&new));
            }
            if paths.is_empty() && enforced.is_empty() {
                continue;
            }
            let raw = union(&paths);
            let forced = union(&enforced);
            let for_bottom = if self.covered.is_empty() { &raw } else { &forced };
            if !for_bottom.is_empty() {
                let above = &top[end.saturating_sub(1)..];
                bottom.extend(self.bottom(i, false, above, for_bottom, &mut areas));
                if self.support.belt.is_some() {
                    bottom.extend(self.bottom(i, true, above, for_bottom, &mut areas));
                }
            }
            (areas[i], paths) = self.project(i, &raw, self.covered.get(i));
            let mut extra = vec![];
            if !enforced.is_empty() {
                (extra, enforced) = self.project(i, &forced, None);
            }
            if let Some(belt) = self.support.belt {
                let valid = vec![belt.half_plane(self.object[i].print_z, false)];
                for ps in [&mut paths, &mut enforced, &mut areas[i], &mut extra] {
                    if !ps.is_empty() {
                        *ps = intersection(ps, &valid);
                    }
                }
            }
            if !extra.is_empty() {
                if areas[i].is_empty() {
                    areas[i] = extra;
                } else {
                    areas[i].extend_from_slice(&extra);
                    areas[i] = union(&areas[i]);
                }
            }
        }
        bottom.reverse();
        trim_by_object(self.slicing, self.object, &mut bottom, self.sharp, self.support.gap_xy, self.bridges);
        if let Some(belt) = self.support.belt {
            belt.trim(&mut bottom);
        }
        (bottom, areas)
    }
}
