//! SupportLayer.hpp and the layer operations in SupportMaterial.cpp.
use orca_geometry::{EPSILON, Join, Polygon, diff, offset, union};
use orca_slicer::print::Layer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Unknown,
    RaftBase,
    RaftInterface,
    BottomContact,
    BottomInterface,
    Base,
    TopInterface,
    TopContact,
    Intermediate,
}

#[derive(Clone, Debug, Default)]
pub struct GeneratorLayer {
    pub kind: Kind,
    pub print_z: f64,
    pub bottom_z: f64,
    pub height: f64,
    pub above: Option<usize>,
    pub below: Option<usize>,
    pub bridging: bool,
    pub polygons: Vec<Polygon>,
    pub contact: Option<Vec<Polygon>>,
    pub overhang: Option<Vec<Polygon>>,
    pub enforcer: Option<Vec<Polygon>>,
}

impl GeneratorLayer {
    pub fn bottom_print_z(&self) -> f64 {
        self.print_z - self.height
    }
    pub fn extreme_z(&self) -> f64 {
        if self.kind == Kind::TopContact { self.bottom_z } else { self.print_z }
    }
    pub fn merge(&mut self, other: Self) {
        fn combine(dst: &mut Option<Vec<Polygon>>, src: Option<Vec<Polygon>>) {
            if let Some(dst) = dst.as_mut().filter(|v| !v.is_empty()) {
                if let Some(src) = src.filter(|v| !v.is_empty()) {
                    dst.extend(src);
                    *dst = union(dst);
                }
            } else {
                *dst = src;
            }
        }
        self.polygons.extend(other.polygons);
        self.polygons = union(&self.polygons);
        combine(&mut self.contact, other.contact);
        combine(&mut self.overhang, other.overhang);
        combine(&mut self.enforcer, other.enforcer);
    }
}

/// Only inflate new slices. Repeated offsets would widen older layers.
pub fn buildplate_covered(layers: &[Layer]) -> Vec<Vec<Polygon>> {
    let mut covered = vec![vec![]; layers.len()];
    for i in 1..layers.len() {
        let mut paths = covered[i - 1].clone();
        paths.extend(offset(&layers[i - 1].lslices, 10_000., Join::MITER));
        covered[i] = union(&paths);
    }
    covered
}

pub fn merge_contact_layers(mut layers: Vec<GeneratorLayer>, first: f64, min: f64) -> Vec<GeneratorLayer> {
    layers.sort_by(|a, b| a.print_z.total_cmp(&b.print_z));
    let mut layers = layers.into_iter().peekable();
    let mut out = Vec::new();
    while let Some(mut layer) = layers.next() {
        let snap = layer.print_z < first + min - EPSILON;
        let limit = if snap { first + min - EPSILON } else { layer.print_z + min + EPSILON };
        while let Some(other) = layers.next_if(|l| l.print_z < limit) {
            layer.merge(other);
        }
        if snap {
            layer.print_z = first;
            layer.height = first;
            layer.bottom_z = 0.;
        }
        out.push(layer);
    }
    out
}

pub fn trim_top_contacts(bottom: &[GeneratorLayer], top: &mut [GeneratorLayer]) {
    for layer in top {
        let end = bottom.partition_point(|b| b.bottom_print_z() - EPSILON <= layer.bottom_z);
        for b in bottom[..end].iter().rev() {
            if layer.print_z >= b.print_z + EPSILON {
                break;
            }
            layer.polygons = diff(&layer.polygons, &b.polygons);
        }
    }
}

mod base;
pub use base::*;

/// SupportCommon.cpp. Each occupied print height gets one support layer.
#[derive(Debug)]
pub struct SupportLayer {
    pub islands: Vec<orca_geometry::ExPolygon>,
    pub fills: orca_toolpath::ExtrusionEntityCollection,
    pub print_z: f64,
    pub height: f64,
    pub interface_id: usize,
}

/// Pass each layer once, with a flag for base material used as an interface.
pub fn install_layers(layers: &mut [(&mut GeneratorLayer, bool)]) -> Vec<SupportLayer> {
    layers.sort_by(|(a, _), (b, _)| {
        a.print_z.total_cmp(&b.print_z).then(b.height.total_cmp(&a.height)).then(b.bridging.cmp(&a.bridging))
    });
    let mut out = Vec::<SupportLayer>::new();
    let mut id = 0;
    let mut rest = layers;
    while !rest.is_empty() {
        let max = rest[0].0.print_z + EPSILON;
        let end = rest.partition_point(|(l, _)| l.print_z <= max);
        let (group, tail) = rest.split_at_mut(end);
        rest = tail;
        let print_z = 0.5 * (group[0].0.print_z + group[end - 1].0.print_z);
        let mut height = group[0].0.height;
        let mut occupied = false;
        let mut contact = None;
        let mut other_interface = false;
        for (l, base_interface) in group {
            l.print_z = print_z;
            height = height.min(l.height);
            if l.polygons.is_empty() {
                continue;
            }
            occupied = true;
            if l.kind == Kind::TopContact {
                contact = Some(l.bottom_z);
            } else if *base_interface
                || matches!(
                    l.kind,
                    Kind::RaftInterface | Kind::BottomContact | Kind::BottomInterface | Kind::TopInterface
                )
            {
                other_interface = true;
            }
        }
        if occupied {
            let mut interface_id = id;
            if other_interface {
                id += 1;
            } else if let Some(z) = contact
                && let Some(prev) = out.iter().find(|l| (l.print_z - z).abs() < EPSILON)
            {
                interface_id = prev.interface_id + 1;
            }
            out.push(SupportLayer { print_z, height, interface_id, islands: vec![], fills: Default::default() });
        }
    }
    out
}
mod common;
pub use common::*;
mod detect;
pub use detect::*;
mod parameters;
pub use parameters::*;
mod projection;
mod smooth;
pub use projection::*;
mod grid;
mod toolpaths;
pub use toolpaths::*;
pub mod tree;

mod generate;
pub use generate::*;

mod bed;
pub use bed::BeltFloor;
mod tree_overhang;
pub use tree_overhang::*;
mod tree_contacts;
pub use tree_contacts::*;
mod tree_drop;
pub use tree_drop::drop_nodes;
