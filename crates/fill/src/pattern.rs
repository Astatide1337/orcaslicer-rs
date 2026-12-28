//! FillBase pattern properties and angle selection.
use super::*;
use orca_config::enums::{
    ConfigEnum,
    InfillPattern::{self, *},
};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_3};

pub fn pattern_from_name(name: &str) -> Option<InfillPattern> {
    InfillPattern::from_i32(InfillPattern::MAP.value(name)?)
}

pub trait Pattern {
    fn no_sort(self) -> bool;
    fn aligned_to_origin(self) -> bool;
    fn is_self_crossing(&self) -> bool;
    fn has_consistent_pattern(self) -> bool;
    fn use_bridge_flow(self) -> bool;
    fn layer_angle(self, index: usize) -> f32;
    fn direction(self, angle: f32, index: usize) -> f32;
}
impl Pattern for InfillPattern {
    fn no_sort(self) -> bool {
        matches!(self, Monotonic | MonotonicLine | Concentric | ConcentricInternal | SpiralInset)
    }
    fn aligned_to_origin(self) -> bool {
        matches!(self, Honeycomb | N3DHoneycomb | Gyroid | TpmsD | TpmsFk | CrossHatch)
    }
    fn is_self_crossing(&self) -> bool {
        matches!(self, Grid | Triangles | Stars | Cubic | AdaptiveCubic | SupportCubic)
    }
    fn has_consistent_pattern(self) -> bool {
        matches!(self, ZigZag | CrossZag | LockedZag)
    }
    fn use_bridge_flow(self) -> bool {
        false
    }
    fn layer_angle(self, index: usize) -> f32 {
        match self {
            Honeycomb => FRAC_PI_3 * (index % 3) as f32,
            AlignedRectilinear | Grid | LateralLattice | Triangles | Stars | Cubic | QuarterCubic
            | LateralHoneycomb | SupportBase | HilbertCurve | ArchimedeanChords | OctagramSpiral => 0.,
            _ => {
                if index % 2 == 1 {
                    FRAC_PI_2
                } else {
                    0.
                }
            }
        }
    }
    fn direction(self, angle: f32, index: usize) -> f32 {
        (if angle == f32::MAX { 0. } else { angle }) + self.layer_angle(index) + FRAC_PI_2
    }
}
/// Compute the angle and reference point passed to a single-region generator.
pub fn infill_direction(
    pattern: InfillPattern,
    surface: &Surface,
    bounds: BoundingBox,
    angle: f32,
    layer: Option<usize>,
    alternate: bool,
) -> (f32, Point) {
    let center = if bounds.defined { bounds.center() } else { surface.expolygon.extents().center() };
    let angle = if surface.bridge_angle >= 0. {
        surface.bridge_angle as f32 + FRAC_PI_2
    } else {
        let index = layer.filter(|_| alternate).unwrap_or(0) / usize::from(surface.thickness_layers.max(1));
        pattern.direction(angle, index)
    };
    (angle, center)
}
#[test]
fn bridge_and_layer_angles() {
    assert_eq!(pattern_from_name("tri-hexagon"), Some(Stars));
    assert_eq!(pattern_from_name("unknown"), None);
    let mut surface = Surface { thickness_layers: 2, ..Default::default() };
    let bounds = BoundingBox::new(Point::new(1, 3), Point::new(5, 7));
    assert_eq!(
        infill_direction(Rectilinear, &surface, bounds, 0., Some(2), true),
        (std::f32::consts::PI, Point::new(3, 5))
    );
    surface.bridge_angle = 0.25;
    assert_eq!(infill_direction(Honeycomb, &surface, bounds, 1., Some(2), true).0, 0.25 + FRAC_PI_2);
}
