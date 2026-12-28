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
