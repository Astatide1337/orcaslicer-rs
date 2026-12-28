//! SupportMaterial.cpp. Raw overhangs and contact masks before grid projection.
use orca_geometry::*;

pub struct Region {
    pub slices: Vec<Polygon>,
    pub raw: Vec<ExPolygon>,
    pub width: f32,
    pub overlap: f32,
    /// Bridging extrusions after removing unsupported edges.
    pub bridges: Option<Vec<Polygon>>,
}
pub struct Detection<'a> {
    pub regions: &'a [Region],
    pub blockers: &'a [Polygon],
    pub enforcers: &'a [Polygon],
    pub covered: Option<&'a [Polygon]>,
    pub automatic: bool,
    pub enforce: bool,
    pub angle: i32,
    pub slope: [f64; 2],
    pub expansion: f32,
    pub raft_expansion: f32,
}
#[derive(Default)]
pub struct Contacts {
    pub overhang: Vec<Polygon>,
    pub contact: Vec<Polygon>,
    pub enforced: Vec<Polygon>,
    pub sharp: Vec<ExPolygon>,
    pub margin: Vec<Polygon>,
    pub min_width: f32,
}
fn flatten(ex: &[ExPolygon]) -> Vec<Polygon> {
    ex.iter().flat_map(ExPolygon::contours).cloned().collect()
}

impl Detection<'_> {
    pub(crate) fn overhangs(
        &self,
        lower: &[Polygon],
        below: &[ExPolygon],
        height: f64,
        sharp: &mut Vec<ExPolygon>,
        cantilevers: &mut Vec<ExPolygon>,
    ) -> Vec<ExPolygon> {
        let rad = std::f64::consts::PI * (self.angle + 1).min(89) as f64 / 180.;
        let mut all = vec![];
        let supported = std::cell::OnceCell::new();

        let mut shifted;
        let lower = if self.slope.iter().any(|v| v.abs() > EPSILON) {
            shifted = lower.to_vec();
            let shift = Point::new_scale(Scale::Standard, self.slope[0] * height, self.slope[1] * height);
            for p in &mut shifted {
                for pt in &mut p.points {
                    *pt += shift;
                }
            }
            shifted.as_slice()
        } else {
            lower
        };
        let mut last_offset = 0.;
        for r in self.regions {
            let w = r.width;
            let d = if self.enforce {
                0.
            } else if self.angle > 0 {
                Scale::Standard.scale(height / rad.tan()) as f32
            } else {
                w - r.overlap
            };
            last_offset = d;
            let mut paths = if d == 0. {
                diff(&r.slices, lower)
            } else if self.automatic {
                diff(&r.slices, &offset(lower, d, Join::SQUARE))
            } else {
                continue;
            };
            if let Some(mask) = self.covered
                && (d == 0. || !mask.is_empty())
            {
                paths = diff(&paths, mask);
            }
            if d != 0. {
                if !paths.is_empty() {
                    paths = diff(&intersection(&offset(&paths, d, Join::SQUARE), &r.slices), lower);
                }
                for ex in &r.raw {
                    let one = std::slice::from_ref(ex);
                    if ex.area() >= 36e12 || offset_ex(one, -0.5 * w, Join::MITER).is_empty() {
                        continue;
                    }
                    let printable = supported.get_or_init(|| {
                        below
                            .iter()
                            .filter(|e| {
                                !offset_ex(std::slice::from_ref(*e), -0.5 * self.regions[0].width, Join::MITER)
                                    .is_empty()
                            })
                            .cloned()
                            .collect::<Vec<_>>()
                    });
                    if !offset_ex(one, 0.5 * w, Join::MITER).iter().any(|x| printable.iter().any(|y| x.overlaps(y)))
                        && !offset_ex(one, -0.1 * w, Join::MITER).is_empty()
                    {
                        sharp.push(ex.clone());
                        paths.extend(flatten(&offset_ex(&diff_ex(one, printable), 0.05 * w, Join::MITER)));
                    }
                }
            }
            if paths.is_empty() {
                continue;
            }
            if !self.blockers.is_empty() {
                paths = diff(&paths, self.blockers);
                *sharp = diff_ex(sharp, self.blockers);
            }
            if let Some(bridges) = &r.bridges {
                paths = diff_with(&paths, bridges, Safety::Offset);
            }
            if paths.is_empty() || offset(&paths, -0.1 * w, Join::MITER).is_empty() {
                continue;
            }
            if self.expansion != 0. {
                paths = offset(&paths, self.expansion, Join::SQUARE);
            }
            all.extend(paths);
        }
        let areas = union_ex(&all);
        if !areas.is_empty() {
            let distance = self.regions[0].width.max(last_offset) + 100_000.;
            let grown = offset_ex(below, distance, Join::MITER);
            for area in &areas {
                let boundary = flatten(&intersection_ex(std::slice::from_ref(area), &grown));
                if !boundary.is_empty()
                    && area
                        .contour
                        .points
                        .iter()
                        .any(|&pt| boundary.iter().all(|p| p.point_projection(pt).distance_to(pt) > 3_000_000.))
                {
                    cantilevers.push(area.clone());
                }
            }
        }
        areas
    }

    pub fn detect(&self, slices: &[ExPolygon], lower: Option<(&[ExPolygon], f64)>) -> Contacts {
        let mut sharp = vec![];
        let overhang = if let Some((below, height)) = lower {
            self.overhangs(&flatten(below), below, height, &mut sharp, &mut vec![])
        } else {
            sharp = slices
                .iter()
                .filter(|ex| {
                    let size = ex.extents().size();
                    size.x <= 6_000_000 || size.y <= 6_000_000
                })
                .cloned()
                .collect();
            union_ex(&flatten(slices))
        };
        let mut contacts = self.contacts(slices, lower.map(|(b, _)| b), flatten(&overhang));
        contacts.sharp = sharp;
        contacts
    }

    pub(crate) fn contacts(
        &self,
        slices: &[ExPolygon],
        below: Option<&[ExPolygon]>,
        overhang: Vec<Polygon>,
    ) -> Contacts {
        let Some(below) = below else {
            let contact = if self.raft_expansion > 0. {
                offset(&overhang, self.raft_expansion, Join::MITER)
            } else {
                overhang.clone()
            };
            return Contacts { overhang, contact, ..Default::default() };
        };
        if self.regions.is_empty() {
            return Contacts::default();
        }
        let lower = flatten(below);
        let min_width = self.regions.iter().map(|r| r.width).fold(f32::MAX, f32::min);
        let mut margin = lower.clone();
        if let Some(mask) = self.covered
            && !mask.is_empty()
        {
            margin.extend_from_slice(mask);
            margin = union(&margin);
        }
        let mut contact = vec![];
        for r in self.regions {
            let paths = intersection(&overhang, &r.slices);
            if !paths.is_empty() {
                contact.extend(diff(&paths, &margin));
            }
        }
        let mut enforced = Vec::new();
        if !self.enforcers.is_empty() {
            enforced = diff(&intersection(slices, self.enforcers), &offset(&lower, 0.05 * min_width, Join::SQUARE));
            if let Some(mask) = self.covered
                && !mask.is_empty()
            {
                enforced = diff(&enforced, mask);
            }
            if !enforced.is_empty() {
                contact.extend(diff(&enforced, &margin));
            }
        }
        Contacts { overhang, contact, enforced, min_width, margin, ..Default::default() }
    }
}

use crate::{GeneratorLayer, Kind};
use orca_slicer::{print::Layer, slicing::SlicingParameters};

/// Round the requested gap to whole object layers. Accumulate in float like upstream.
pub fn sync_gap(layers: &[Layer], index: usize, gap: f64, top: bool) -> Option<usize> {
    let step = if top { -1 } else { 1 };
    let next = |i: usize| i.checked_add_signed(step).filter(|&j| j < layers.len());
    let mut last = next(index)?;
    let mut pos = Some(last);
    let mut sum = 0f32;
    while let Some(i) = pos
        && (sum as f64) < gap
    {
        last = i;
        sum = (sum as f64 + layers[i].height) as f32;
        pos = next(i);
    }
    if (sum as f64 - layers[last].height - gap).abs() < (sum as f64 - gap).abs() {
        last = last.checked_add_signed(-step)?;
    }
    if !top && gap <= 0. { pos } else { Some(next(last).unwrap_or(last)) }
}

/// SupportMaterial.cpp, new_contact_layer. A thick bridge may need a lower contact.
pub fn top_contact_layers(
    p: &SlicingParameters,
    layers: &[Layer],
    i: usize,
    independent: bool,
    min_height: f64,
    bridge_height: Option<f64>,
) -> Vec<GeneratorLayer> {
    let layer = &layers[i];
    let make = |print_z, bottom_z, height| GeneratorLayer {
        kind: Kind::TopContact,
        print_z,
        bottom_z,
        height,
        above: Some(i),
        ..Default::default()
    };
    if i == 0 {
        return vec![make(p.raft_contact_top_z, p.raft_interface_top_z, p.contact_raft_layer_height)];
    }
    let z = layer.print_z - layer.height;
    if p.zero_gap_interface_top {
        return vec![make(z, if i == 1 { p.object_print_z_min } else { layers[i - 2].print_z }, layers[i - 1].height)];
    }
    let (z, h) = if independent {
        (z - p.gap_support_object, 0.)
    } else {
        let l = &layers[sync_gap(layers, i, p.gap_support_object, true).unwrap()];
        (l.print_z, l.height)
    };
    if z < p.first_print_layer_height - EPSILON {
        return vec![];
    }
    let raft = p.raft_layers() > 1;
    let floor = if raft { p.raft_contact_top_z } else { p.first_print_layer_height };
    let regular = if z >= floor + min_height {
        make(z, z - h, h)
    } else if raft {
        make(floor, p.raft_interface_top_z, p.contact_raft_layer_height)
    } else {
        make(floor, 0., floor)
    };
    let mut out = vec![regular];
    if independent && let Some(height) = bridge_height {
        let mut z = layer.print_z - height - p.gap_support_object;
        if z >= floor {
            if out[0].print_z < floor + min_height {
                z = floor;
            }
            if z < out[0].print_z - EPSILON {
                let h = if z == p.first_print_layer_height { z } else { 0. };
                out.push(make(z, z - h, h));
            }
        }
    }
    out
}

/// Remove small groups only when they contain neither a sharp tail nor a cantilever.
pub(crate) fn remove_small(
    layers: &mut [Vec<ExPolygon>],
    sharp: &[Vec<ExPolygon>],
    cantilevers: &[Vec<ExPolygon>],
    width: f64,
) {
    #[derive(Default)]
    struct Cluster {
        members: Vec<(usize, usize)>,
        merged: Vec<ExPolygon>,
        cantilever: bool,
    }
    let overlaps = |a: &[ExPolygon], b: &[ExPolygon]| a.iter().any(|x| b.iter().any(|y| x.overlaps(y)));
    let mut groups = Vec::<Cluster>::new();
    for (i, layer) in layers.iter().enumerate() {
        for (j, ex) in layer.iter().enumerate() {
            let one = std::slice::from_ref(ex);
            let grown = if width > EPSILON { offset_ex(one, width as f32, Join::MITER) } else { one.to_vec() };
            let index = groups
                .iter()
                .position(|g| i > 0 && i <= g.members.last().unwrap().0 + 1 && overlaps(&grown, &g.merged))
                .unwrap_or_else(|| {
                    groups.push(Cluster::default());
                    groups.len() - 1
                });
            let g = &mut groups[index];
            g.members.push((i, j));
            g.merged = union_ex_pair(&g.merged, &grown);
            g.cantilever |= overlaps(one, &cantilevers[i]);
        }
    }
    for g in groups {
        let range = g.members[0].0..=g.members.last().unwrap().0;
        if g.cantilever || sharp[range].iter().any(|tails| overlaps(tails, &g.merged)) {
            continue;
        }
        let eroded = offset_ex(&g.merged, -(width as f32), Join::MITER);
        let size = eroded.extents().size();
        if (size.x as f64) < 2. * width || (size.y as f64) < 2. * width {
            for (i, j) in g.members {
                // The emptied outline stays: its layer still gets a contact, which places the layers below.
                layers[i][j] = ExPolygon::default();
            }
        }
    }
}
