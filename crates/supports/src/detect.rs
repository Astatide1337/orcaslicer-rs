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
    fn overhangs(
        &self,
        lower: &[Polygon],
        below: &[ExPolygon],
        height: f64,
        sharp: &mut Vec<ExPolygon>,
    ) -> Vec<Polygon> {
        let rad = std::f64::consts::PI * (self.angle + 1).min(89) as f64 / 180.;
        let mut all = vec![];
        let supported = std::cell::OnceCell::new();

        for r in self.regions {
            let w = r.width;
            let d = if self.enforce {
                0.
            } else if self.angle > 0 {
                Scale::Standard.scale(height / rad.tan()) as f32
            } else {
                w - r.overlap
            };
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
        flatten(&union_ex(&all))
    }

    pub fn detect(&self, slices: &[ExPolygon], lower: Option<(&[ExPolygon], f64)>) -> Contacts {
        let Some((below, height)) = lower else {
            let overhang = flatten(&union_ex(&flatten(slices)));
            let contact = if self.raft_expansion > 0. {
                offset(&overhang, self.raft_expansion, Join::MITER)
            } else {
                overhang.clone()
            };
            let sharp = slices
                .iter()
                .filter(|ex| {
                    let size = ex.extents().size();
                    size.x <= 6_000_000 || size.y <= 6_000_000
                })
                .cloned()
                .collect();
            return Contacts { overhang, contact, sharp, ..Default::default() };
        };
        if self.regions.is_empty() {
            return Contacts::default();
        }
        let lower = flatten(below);
        let mut sharp = Vec::new();
        let overhang = self.overhangs(&lower, below, height, &mut sharp);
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
        Contacts { overhang, contact, enforced, sharp, min_width, margin }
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
