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
