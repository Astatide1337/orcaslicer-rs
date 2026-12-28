//! Flow.cpp. Spacing uses a float coefficient, while area uses a double.
use orca_config::FloatOrPercent;
use orca_geometry::{Coord, EPSILON, Scale};
use std::f64::consts::PI;
const LOSS: f64 = 1. - 0.25 * PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowRole {
    ExternalPerimeter,
    Perimeter,
    Infill,
    SolidInfill,
    TopSolidInfill,
    SupportMaterial,
    SupportMaterialInterface,
    SupportTransition,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowError {
    NegativeSpacing,
    NegativeFlow,
    InvalidHeight,
    InvalidSpacing,
    Missing(&'static str),
    InvalidKey,
}
impl std::fmt::Display for FlowError {
    /// The messages of the reference, which the user sees.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NegativeSpacing => {
                "Flow::spacing() produced negative spacing. Did you set some extrusion width too small?"
            }
            Self::NegativeFlow => {
                "Flow::mm3_per_mm() produced negative flow. Did you set some extrusion width too small?"
            }
            Self::InvalidHeight => "Invalid flow height supplied to new_from_config_width().",
            Self::InvalidSpacing => {
                "Invalid spacing supplied to Flow::with_spacing(), check your layer height and extrusion width."
            }
            Self::InvalidKey => "opt_key_to_flow_role: invalid argument",
            Self::Missing(key) => return write!(f, "Cannot get value of \"{key}\"."),
        })
    }
}
impl std::error::Error for FlowError {}
type Result<T> = std::result::Result<T, FlowError>;

#[derive(Clone, Copy, Default, Debug)]
pub struct Flow {
    pub width: f32,
    pub height: f32,
    pub spacing: f32,
    pub nozzle_diameter: f32,
    pub bridge: bool,
}
impl PartialEq for Flow {
    fn eq(&self, r: &Self) -> bool {
        self.width == r.width
            && self.height == r.height
            && self.nozzle_diameter == r.nozzle_diameter
            && self.bridge == r.bridge
    }
}
impl Flow {
    pub fn new(width: f32, height: f32, nozzle_diameter: f32) -> Result<Self> {
        let spacing = Self::rounded_rectangle_extrusion_spacing(width, height)?;
        Ok(Self { width, height, nozzle_diameter, spacing, bridge: false })
    }
    pub fn rounded_rectangle_extrusion_spacing(width: f32, height: f32) -> Result<f32> {
        let s = width - height * LOSS as f32;
        if s <= 0. { Err(FlowError::NegativeSpacing) } else { Ok(s) }
    }
    pub fn rounded_rectangle_extrusion_width_from_spacing(spacing: f32, height: f32) -> f32 {
        (spacing as f64 + height as f64 * LOSS) as f32
    }
    pub fn bridge_extrusion_spacing(d: f32) -> f32 {
        (d as f64 + 0.05) as f32
    }
    pub fn bridging_flow(d: f32, nozzle_diameter: f32) -> Self {
        Self { width: d, height: d, spacing: Self::bridge_extrusion_spacing(d), nozzle_diameter, bridge: true }
    }
    pub fn auto_extrusion_width(role: FlowRole, nozzle: f32) -> f32 {
        use FlowRole::*;
        match role {
            ExternalPerimeter | Perimeter | Infill | SolidInfill => 1.125 * nozzle,
            _ => nozzle,
        }
    }
    pub fn extrusion_width(
        key: &str,
        mut width: FloatOrPercent,
        nozzle: f32,
        lookup: impl Fn(&str) -> Option<FloatOrPercent>,
    ) -> Result<f64> {
        let mut key = key;
        if key == "bridge_line_width" {
            let w = width.abs_value(nozzle.into());
            if w > 0. {
                return Ok(w);
            }
            key = "internal_solid_infill_line_width";
            width = lookup(key).ok_or(FlowError::Missing("internal_solid_infill_line_width"))?;
        }
        if width.value == 0. {
            width = lookup("line_width").ok_or(FlowError::Missing("line_width"))?;
        }
        if width.percent || width.value != 0. {
            return Ok(width.abs_value(nozzle.into()));
        }
        use FlowRole::*;
        let role = match key {
            "inner_wall_line_width" | "line_width" | "initial_layer_line_width" => Perimeter,
            "outer_wall_line_width" => ExternalPerimeter,
            "sparse_infill_line_width" => Infill,
            "internal_solid_infill_line_width" => SolidInfill,
            "top_surface_line_width" => TopSolidInfill,
            "support_line_width" => SupportMaterial,
            _ => return Err(FlowError::InvalidKey),
        };
        Ok(Self::auto_extrusion_width(role, nozzle).into())
    }
    pub fn new_from_config_width(role: FlowRole, width: FloatOrPercent, nozzle: f32, height: f32) -> Result<Self> {
        if height <= 0. {
            return Err(FlowError::InvalidHeight);
        }
        let w = if !width.percent && width.value <= 0. {
            Self::auto_extrusion_width(role, nozzle)
        } else {
            width.abs_value(nozzle.into()) as f32
        };
        Self::new(w, height, nozzle)
    }
    pub fn scaled_width(self, s: Scale) -> Coord {
        s.scaled(self.width.into())
    }
    pub fn scaled_spacing(self, s: Scale) -> Coord {
        s.scaled(self.spacing.into())
    }
    pub fn scaled_elephant_foot_spacing(self, s: Scale) -> Coord {
        (0.5 * (self.scaled_width(s) as f32 + 0.6 * self.scaled_spacing(s) as f32)) as Coord
    }
    pub fn mm3_per_mm(self) -> Result<f64> {
        let h = self.height as f64;
        let area =
            if self.bridge { (self.width * self.width) as f64 * 0.25 * PI } else { h * (self.width as f64 - h * LOSS) }
                as f32;
        if area <= 0. { Err(FlowError::NegativeFlow) } else { Ok(area.into()) }
    }
    pub fn with_width(self, w: f32) -> Result<Self> {
        Self::new(w, self.height, self.nozzle_diameter)
    }
    pub fn with_height(self, h: f32) -> Result<Self> {
        Self::new(self.width, h, self.nozzle_diameter)
    }
    pub fn with_spacing(mut self, s: f32) -> Result<Self> {
        if self.bridge {
            self.width = s - (self.spacing - self.width);
            self.height = self.width;
        } else {
            self.width += s - self.spacing;
            if self.width < self.height {
                return Err(FlowError::InvalidSpacing);
            }
        }
        self.spacing = s;
        Ok(self)
    }
    pub fn with_flow_ratio(self, r: f64) -> Result<Self> {
        self.with_cross_section((self.mm3_per_mm()? * r) as f32)
    }
    pub fn with_cross_section(self, a: f32) -> Result<Self> {
        let old = self.mm3_per_mm()? as f32;
        if a as f64 > old as f64 + EPSILON {
            if a / self.height > self.spacing {
                let height = a / self.spacing;
                return Ok(Self {
                    height,
                    width: Self::rounded_rectangle_extrusion_width_from_spacing(self.spacing, height),
                    ..self
                });
            }
            return self
                .with_width(Self::rounded_rectangle_extrusion_width_from_spacing(old / self.height, self.height));
        }
        if (a as f64) < old as f64 - EPSILON {
            let w = self.width - (old - a) / self.height;
            if w > self.height {
                return self.with_width(w);
            }
            let d = (2. * (a as f64 / PI).sqrt()) as f32;
            return Ok(Self { width: d, height: d, ..self });
        }
        Ok(self)
    }
}

/// Pass the selected filament's nozzle and the appropriate layer defaults.
pub fn support_flow(
    role: FlowRole,
    nozzle: f32,
    height: f32,
    default_height: f32,
    widths: &[FloatOrPercent],
) -> Result<Flow> {
    if role == FlowRole::SupportTransition {
        return Ok(Flow::bridging_flow(nozzle, nozzle));
    }
    let width = widths.iter().find(|w| w.value > 0.).or(widths.last()).ok_or(FlowError::Missing("line_width"))?;
    Flow::new_from_config_width(role, *width, nozzle, if height > 0. { height } else { default_height })
}
