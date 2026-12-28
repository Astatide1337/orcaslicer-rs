//! Surface.hpp and SurfaceCollection.hpp
use crate::ExPolygon;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SurfaceType {
    Top,
    Bottom,
    BottomBridge,
    InternalAfterExternalBridge,
    #[default]
    Internal,
    InternalSolid,
    InternalBridge,
    SecondInternalBridge,
    InternalVoid,
    Perimeter,
}
use SurfaceType::*;
impl SurfaceType {
    pub const ALL: [Self; 10] = [
        Top,
        Bottom,
        BottomBridge,
        InternalAfterExternalBridge,
        Internal,
        InternalSolid,
        InternalBridge,
        SecondInternalBridge,
        InternalVoid,
        Perimeter,
    ];
    pub fn is_top(self) -> bool {
        self == Top
    }
    pub fn is_bottom(self) -> bool {
        matches!(self, Bottom | BottomBridge)
    }
    pub fn is_bridge(self) -> bool {
        matches!(self, BottomBridge | InternalBridge)
    }
    pub fn is_external(self) -> bool {
        self.is_top() || self.is_bottom()
    }
    pub fn is_internal(self) -> bool {
        !self.is_external()
    }
    pub fn is_solid(self) -> bool {
        self.is_external() || matches!(self, InternalSolid | InternalBridge)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub surface_type: SurfaceType,
    pub expolygon: ExPolygon,
    pub thickness: f64,
    pub thickness_layers: u16,
    pub bridge_angle: f64,
    pub extra_perimeters: u16,
}
impl Default for Surface {
    fn default() -> Self {
        Self {
            surface_type: Internal,
            expolygon: ExPolygon::default(),
            thickness: -1.,
            thickness_layers: 1,
            bridge_angle: -1.,
            extra_perimeters: 0,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceCollection {
    pub surfaces: Vec<Surface>,
}
impl SurfaceCollection {
    pub fn has(&self, t: SurfaceType) -> bool {
        self.surfaces.iter().any(|s| s.surface_type == t)
    }
    pub fn set_type(&mut self, t: SurfaceType) {
        for s in &mut self.surfaces {
            s.surface_type = t
        }
    }
    pub fn change_to_new_type(&mut self, old: SurfaceType, new: SurfaceType) {
        for s in &mut self.surfaces {
            if s.surface_type == old {
                s.surface_type = new
            }
        }
    }
    pub fn keep_types(&mut self, types: &[SurfaceType]) {
        self.surfaces.retain(|s| types.contains(&s.surface_type))
    }
    pub fn remove_types(&mut self, types: &[SurfaceType]) {
        self.surfaces.retain(|s| !types.contains(&s.surface_type))
    }
}

impl SurfaceType {
    pub fn is_internal_bridge(self) -> bool {
        self == InternalBridge
    }
    pub fn is_solid_infill(self) -> bool {
        self == InternalSolid
    }
}
impl Surface {
    pub fn could_merge(&self, other: &Self) -> bool {
        self.surface_type == other.surface_type
            && self.thickness == other.thickness
            && self.thickness_layers == other.thickness_layers
            && self.bridge_angle == other.bridge_angle
    }
    pub fn with_expolygon(&self, expolygon: ExPolygon) -> Self {
        Self { expolygon, ..*self }
    }
}
impl crate::Extents for [Surface] {
    fn extents(&self) -> crate::BoundingBox {
        let mut boxes = self.iter().map(|s| s.expolygon.extents());
        let mut result = boxes.next().unwrap_or_default();
        for b in boxes {
            result.merge_box(b)
        }
        result
    }
}
impl SurfaceCollection {
    pub fn append(&mut self, regions: impl IntoIterator<Item = ExPolygon>, kind: SurfaceType) {
        self.append_from(regions, &Surface { surface_type: kind, ..Surface::default() })
    }
    pub fn append_from(&mut self, regions: impl IntoIterator<Item = ExPolygon>, template: &Surface) {
        self.surfaces.extend(regions.into_iter().map(|p| template.with_expolygon(p)))
    }
    pub fn filter_by_types<'a>(&'a self, types: &'a [SurfaceType]) -> impl Iterator<Item = &'a Surface> {
        self.surfaces.iter().filter(move |s| types.contains(&s.surface_type))
    }
    pub fn group(&self) -> Vec<Vec<&Surface>> {
        let mut groups: Vec<Vec<&Surface>> = vec![];
        for surface in &self.surfaces {
            if let Some(group) = groups.iter_mut().find(|g| g[0].could_merge(surface)) {
                group.push(surface)
            } else {
                groups.push(vec![surface])
            }
        }
        groups
    }
    pub fn simplify(&mut self, tolerance: f64) {
        for mut surface in std::mem::take(&mut self.surfaces) {
            surface.expolygon.douglas_peucker(tolerance);
            self.append_from(crate::union_ex(&crate::union(&surface.expolygon)), &surface);
        }
    }
}
