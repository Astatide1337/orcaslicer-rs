//! SupportCommon.cpp. Normal interfaces and raft geometry.
use super::{GeneratorLayer as G, Kind};
use orca_geometry::*;
use orca_slicer::slicing::SlicingParameters;

#[derive(Clone, Copy, Debug)]
pub struct InterfaceCounts {
    pub top: usize,
    pub bottom: usize,
    pub top_base: usize,
    pub bottom_base: usize,
}

impl crate::SupportParameters {
    fn regularize(&self, paths: &[Polygon], density: f64, scale: Scale) -> Vec<Polygon> {
        if paths.is_empty() {
            return vec![];
        }
        if self.style == orca_config::enums::SupportMaterialStyle::Grid {
            return union_safety_offset(paths);
        }
        let spacing = self.interface.scaled_spacing(scale) as f64;
        let distance = spacing * 1.5;
        let closed = closing(paths, (distance + spacing / density) as f32, distance as f32, Join::SQUARE);
        crate::smooth::smooth_outward(closed, distance as i64)
    }
    fn insert(
        &self,
        scale: Scale,
        mid: &mut G,
        bottom: Vec<Polygon>,
        top: Vec<Polygon>,
        kind: Kind,
        subtract: Option<&G>,
        existing: Option<G>,
    ) -> Option<G> {
        if bottom.is_empty() && top.is_empty() && existing.is_none() {
            return None;
        }
        let mut paths = self.regularize(&bottom, self.bottom_density, scale);
        paths.extend(self.regularize(&top, self.top_density, scale));
        let mut polygons = intersection(&paths, &mid.polygons);
        let mut kind = kind;
        if let Some(mut layer) = existing {
            kind = layer.kind;
            layer.polygons.append(&mut polygons);
            polygons = union(&layer.polygons);
        }
        if polygons.is_empty() {
            return None;
        }
        mid.polygons = diff(&mid.polygons, &polygons);
        if let Some(other) = subtract {
            polygons = diff(&polygons, &other.polygons);
        }
        (!polygons.is_empty()).then_some(G {
            kind,
            print_z: mid.print_z,
            bottom_z: mid.bottom_z,
            height: mid.height,
            bridging: mid.bridging,
            polygons,
            ..G::default()
        })
    }

    pub fn generate_interfaces(&self, scale: Scale, bottom: &[G], top: &[G], mid: &mut [G]) -> (Vec<G>, Vec<G>) {
        self.project_interfaces(scale, bottom, top, mid, vec![], vec![])
    }

    pub(crate) fn project_interfaces(
        &self,
        scale: Scale,
        bottom: &[G],
        top: &[G],
        mid: &mut [G],
        mut roofs: Vec<G>,
        mut transitions: Vec<G>,
    ) -> (Vec<G>, Vec<G>) {
        let counts = self.counts;
        let nt = counts.top.saturating_sub(1);
        let nb = counts
            .bottom
            .saturating_sub(usize::from(self.style != orca_config::enums::SupportMaterialStyle::TreeOrganic));
        let mut dense = Vec::new();
        let mut base = Vec::new();
        for i in 0..mid.len() {
            let l = &mid[i];
            let (mut td, mut tb, mut bd, mut bb) = (vec![], vec![], vec![], vec![]);
            if nt > 0 {
                let high = |n: usize| mid[(i + n - 1).min(mid.len() - 1)].print_z;
                let limit = if counts.top_base == 0 {
                    f64::MAX
                } else if counts.top_base >= nt {
                    f64::MIN
                } else {
                    high(nt - counts.top_base)
                };
                for t in &top[top.partition_point(|t| t.print_z < l.print_z)..] {
                    if t.bottom_z - EPSILON > high(nt) {
                        break;
                    }
                    let dst = if t.bottom_z - EPSILON > limit { &mut tb } else { &mut td };
                    dst.extend_from_slice(if self.style == orca_config::enums::SupportMaterialStyle::Snug {
                        t.overhang.as_deref().unwrap_or_default()
                    } else {
                        &t.polygons
                    });
                }
            }
            if nb > 0 {
                let low = mid[i.saturating_sub(nb - 1)].bottom_z;
                let limit = if counts.bottom_base == 0 {
                    f64::MIN
                } else if counts.bottom_base >= nb {
                    f64::MAX
                } else {
                    mid[i.saturating_sub(nb - counts.bottom_base)].bottom_z
                };
                for b in &bottom[bottom.partition_point(|b| b.print_z < low - EPSILON)..] {
                    if b.print_z - EPSILON > l.bottom_z {
                        break;
                    }
                    let dst = if b.print_z - EPSILON > limit { &mut bd } else { &mut bb };
                    dst.extend_from_slice(&b.polygons);
                }
            }
            let kind = if td.is_empty() { Kind::BottomInterface } else { Kind::TopInterface };
            let take = |layers: &mut Vec<G>| {
                layers.iter().position(|g| (g.print_z - l.print_z).abs() < EPSILON).map(|j| layers.remove(j))
            };
            let roof = take(&mut roofs);
            let transition = take(&mut transitions);
            let interface = self.insert(scale, &mut mid[i], bd, td, kind, None, roof);
            base.extend(self.insert(scale, &mut mid[i], bb, tb, Kind::Base, interface.as_ref(), transition));
            dense.extend(interface);
        }
        for (output, extra) in [(&mut dense, roofs), (&mut base, transitions)] {
            if !extra.is_empty() {
                output.extend(extra);
                output.sort_by(|a, b| a.print_z.partial_cmp(&b.print_z).unwrap())
            }
        }
        (dense, base)
    }
}
pub struct RaftSettings<'a> {
    pub first_layer_gap: f64,
    pub expansion: f64,
    pub scaled_width: i64,
    pub object: &'a [ExPolygon],
    pub brim: &'a [Polygon],
}

pub fn raft_base(
    p: &SlicingParameters,
    settings: RaftSettings,
    top: &mut [G],
    interfaces: &mut [G],
    base_interfaces: &mut [G],
    mid: &mut [G],
) -> Vec<G> {
    let fine = if p.raft_layers() > 1 { 500_000. } else { 100. };
    let inflate = if p.belt_floor_shear_factor.abs() > EPSILON {
        0.
    } else {
        (Scale::Standard.scale(settings.expansion) as f32 - fine).max(0.)
    };
    let near = |l: &&mut G| l.bottom_print_z() <= p.raft_interface_top_z + EPSILON;
    let mut heads = [
        top.first_mut().filter(|l| l.print_z <= p.first_print_layer_height.max(p.raft_contact_top_z) + EPSILON),
        interfaces.first_mut().filter(near),
        base_interfaces.first_mut().filter(near),
    ];
    let mut columns = mid.first_mut().filter(near);
    let mut polygons = Vec::new();
    for l in heads.iter().flatten() {
        polygons.extend(offset(&l.polygons, fine, Join::SQUARE));
    }
    if p.raft_layers() <= 1 {
        if let Some(l) = columns.as_mut() {
            let trim = offset(settings.object, Scale::Standard.scale(settings.first_layer_gap) as f32, Join::SQUARE);
            if inflate > 100. {
                let count = ((inflate / settings.scaled_width as f32).ceil() as usize).max(5);
                for _ in 0..count {
                    l.polygons = diff(&offset(&l.polygons, inflate / count as f32, Join::MITER), &trim);
                }
            } else {
                l.polygons = diff(&l.polygons, &trim);
            }
            if !polygons.is_empty() {
                l.polygons = diff(&l.polygons, &polygons);
            }
        }
        if !settings.brim.is_empty() {
            for l in columns.into_iter().chain(heads.iter_mut().flatten().map(|l| &mut **l)) {
                l.polygons = diff(&l.polygons, settings.brim);
            }
        }
        return vec![];
    }
    let mut base = Vec::new();
    let mut first = Vec::new();
    let mut pillars = Vec::new();
    if let Some(l) = columns {
        if l.bottom_print_z() > p.raft_interface_top_z - EPSILON {
            base = l.polygons.clone();
            pillars = if polygons.is_empty() { base.clone() } else { diff(&base, &polygons) };
        } else {
            first = l.polygons.clone();
        }
    }
    if !polygons.is_empty() {
        base.extend_from_slice(&polygons);
        base = union(&base);
    }
    first.extend_from_slice(&base);
    first = union(&first);
    if inflate > 0. {
        first = offset(&first, inflate, Join::MITER);
    }
    let kind = if p.base_raft_layers > 0 { Kind::RaftBase } else { Kind::RaftInterface };
    let mut out = vec![G {
        kind,
        height: p.first_print_layer_height,
        print_z: p.first_print_layer_height,
        polygons: first,
        ..G::default()
    }];
    for (kind, count, height, paths) in [
        (Kind::RaftBase, p.base_raft_layers, p.base_raft_layer_height, &base),
        (Kind::RaftInterface, p.interface_raft_layers, p.interface_raft_layer_height, &polygons),
    ] {
        for _ in 1..count {
            let bottom_z = out.last().unwrap().print_z;
            out.push(G {
                kind,
                height,
                bottom_z,
                print_z: bottom_z + height,
                polygons: paths.clone(),
                contact: (kind == Kind::RaftInterface).then(|| pillars.clone()),
                ..G::default()
            });
        }
    }
    out
}

/// Areas kept clear of the first support layer by the object brim.
pub fn brim_mask(slices: &[ExPolygon], kind: orca_config::enums::BrimType, gap: f32) -> Vec<Polygon> {
    use orca_config::enums::BrimType::*;
    let mut out = vec![];
    let round = Join::new(JoinType::Round, 100_000.);
    for ex in slices {
        if kind == OuterAndInner {
            out.extend(offset(std::slice::from_ref(ex), gap, Join::MITER));
            continue;
        }
        if matches!(kind, OuterOnly | LeadingEdgeOnly) {
            out.extend(offset_polygon(&ex.contour, gap, round));
        } else {
            out.push(ex.contour.clone());
        }
        if kind == InnerOnly {
            let mut holes = ex.holes.clone();
            for h in &mut holes {
                h.points.reverse();
            }
            let mut holes = offset(&holes, -gap, round);
            for h in &mut holes {
                h.points.reverse();
            }
            out.extend(holes);
        } else {
            out.extend_from_slice(&ex.holes);
        }
    }
    union(&out)
}
