//! Print.hpp: what is printed and with which settings, and the results of every step.
mod apply;
mod bridge_infill;
mod combine;
pub mod contour_z;
pub mod curled;
mod external;
mod fills;
mod group_fills;
pub mod grouping;
mod infill_data;
mod ironing;
mod layer;
mod narrow;
mod paint;
mod perimeters;
mod region;
mod regions;
mod rotation;
mod shared;
mod shells;
mod simplify;
mod slice;
mod surfaces;
pub mod tool_ordering;
pub mod validate;

pub use combine::connected_bodies;
pub use fills::InfillData;
pub use group_fills::SurfaceFill;
pub use layer::{CurledLine, Layer, LayerRegion, SupportLayer, TreeSupport};
pub use region::{
    PrintRegion, collect_printing_filaments, object_config_from_model_object, region_config_from_model_volume,
    volume_filaments,
};
pub use regions::{
    FuzzySkinParent, FuzzySkinRegion, LayerRangeRegions, PaintedRegion, PrintObjectRegions, VolumeRegion,
};
pub use rotation::calculate_infill_rotation_angle;
pub use shared::Shared;
pub use slice::{VolumeGroup, VolumeSlices};

use crate::slicing::SlicingParameters;
use orca_config::enums::{BeltRotationAxis, BrimType};
use orca_config::static_config::{PrintConfig, PrintObjectConfig, PrintRegionConfig};
use orca_config::{ConfigError, DynamicConfig};
use orca_geometry::{BoundingBox, Coord, Point, Scale, Transformation, Vec3d};
use orca_mesh::HullMergeRequired;
use orca_model::{Model, ModelObject};
use orca_perimeters::PerimeterError;
use orca_toolpath::FlowError;
use std::sync::Arc;

#[derive(Debug)]
pub enum Error {
    Config(ConfigError),
    Flow(FlowError),
    Hull(HullMergeRequired),
    Perimeters(PerimeterError),
    /// A message for the user.
    Slicing(String),
    /// Messages about single objects, each with the name of its object.
    Objects(String),
    /// A message for the user after a line that only the log gets.
    Logged {
        line: String,
        message: String,
    },
    /// A part of the reference that is not ported yet.
    Unported(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(e) => write!(f, "{e}"),
            Self::Flow(e) => write!(f, "{e}"),
            Self::Hull(e) => write!(f, "{e:?}"),
            Self::Perimeters(e) => write!(f, "{e:?}"),
            Self::Slicing(e) | Self::Objects(e) | Self::Logged { message: e, .. } => f.write_str(e),
            Self::Unported(what) => write!(f, "{what} is not ported yet"),
        }
    }
}
impl std::error::Error for Error {}
impl From<ConfigError> for Error {
    fn from(e: ConfigError) -> Self {
        Self::Config(e)
    }
}
impl From<FlowError> for Error {
    fn from(e: FlowError) -> Self {
        Self::Flow(e)
    }
}
impl From<HullMergeRequired> for Error {
    fn from(e: HullMergeRequired) -> Self {
        Self::Hull(e)
    }
}
impl From<PerimeterError> for Error {
    fn from(e: PerimeterError) -> Self {
        Self::Perimeters(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

/// Everything that all objects of a plate share.
#[derive(Clone, Debug)]
pub struct PrintSettings {
    pub config: PrintConfig,
    pub default_object_config: PrintObjectConfig,
    pub default_region_config: PrintRegionConfig,
    /// With one value per printed variant of a filament, as it goes into the G-code.
    pub full_config: DynamicConfig,
    /// The values that filaments put in place of those of the printer.
    pub filament_overrides: DynamicConfig,
    /// The window of the original applies the settings again after every change. Overrides that a former time put
    /// in place no longer count as a difference then, and custom G-code sees the values of the printer.
    pub applied_before: bool,
    /// Before the values of filaments were expanded.
    pub original_full_config: DynamicConfig,
    pub is_bbl_printer: bool,
    pub ams_slots: Option<grouping::AmsSlots>,
    /// Skips checks that only lead to warnings.
    pub no_check: bool,
    pub scale: Scale,
    pub plate_index: usize,
    pub plate_name: String,
    /// Where the plate lies in the scene.
    pub origin: Vec3d,
    /// All filaments in use shrink alike.
    pub same_shrinkage: bool,
    pub shrinkage_compensation: Vec3d,
    pub support_used: bool,
    /// Where every filament prints, once that is decided.
    pub nozzle_groups: Option<grouping::NozzleGroups>,
}

/// A plate that is being sliced.
#[derive(Clone, Debug)]
pub struct Print {
    pub model: Model,
    pub settings: PrintSettings,
    pub objects: Vec<PrintObject>,
}
impl Default for Print {
    fn default() -> Self {
        Self {
            model: Model::default(),
            settings: PrintSettings {
                config: PrintConfig::default(),
                default_object_config: PrintObjectConfig::default(),
                default_region_config: PrintRegionConfig::default(),
                filament_overrides: DynamicConfig::default(),
                applied_before: false,
                full_config: DynamicConfig::default(),
                original_full_config: DynamicConfig::default(),
                is_bbl_printer: false,
                ams_slots: None,
                no_check: false,
                scale: Scale::Standard,
                plate_index: 0,
                plate_name: String::new(),
                origin: [0.; 3],
                same_shrinkage: false,
                shrinkage_compensation: [1.; 3],
                support_used: false,
                nozzle_groups: None,
            },
            objects: vec![],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintInstance {
    /// The instance of the model object.
    pub instance: usize,
    /// From the centered object to its place in the scene.
    pub shift: Point,
}

/// Instances of a model object that differ in their place on the plate only.
#[derive(Clone, Debug)]
pub struct PrintObject {
    pub model: Arc<ModelObject>,
    pub config: PrintObjectConfig,
    /// Without the place on the plate.
    pub trafo: Transformation,
    /// Rotation and floor lift applied to the centered object before slicing.
    pub belt_trafo: Option<Transformation>,
    /// Translation from the local support grid to the shared layer heights.
    pub belt_global_z: f64,
    /// Apron bands below the object grid, in increasing print Z.
    pub belt_prologue: Vec<Layer>,
    pub instances: Vec<PrintInstance>,
    /// The center of the bounding box, which slicing moves to the origin.
    pub center_offset: Point,
    pub size: [Coord; 3],
    pub max_z: Coord,
    /// Shared by all print objects of a model object.
    pub regions: Arc<PrintObjectRegions>,
    pub slicing: SlicingParameters,
    /// Equal objects share their layers, see `Print::share_layers`.
    pub layers: Shared<Layer>,
    pub support_layers: Shared<SupportLayer>,
    /// The earlier object whose layers this one uses.
    pub shared: Option<usize>,
    /// The slices of each volume, for the brim.
    pub first_layer_slices: Vec<VolumeSlices>,
    /// Volumes that touch each other on the first layer.
    pub first_layer_groups: Vec<VolumeGroup>,
    /// The bounding box of each connected body, for infills that are centered on bodies.
    pub separated_body_bboxes: Vec<BoundingBox>,
    pub warnings: Vec<String>,
}

impl PrintObject {
    pub fn trafo_sliced(&self, scale: Scale) -> Transformation {
        self.belt_trafo.unwrap_or_else(|| self.trafo_centered(scale))
    }
    pub fn trafo_centered(&self, scale: Scale) -> Transformation {
        let mut t = self.trafo;
        let [x, y, z] = t.offset();
        t.set_offset([x + -scale.unscaled(self.center_offset.x), y + -scale.unscaled(self.center_offset.y), z + 0.]);
        t
    }
    pub fn has_raft(&self) -> bool {
        self.config.raft_layers > 0
    }
    pub fn has_support(&self) -> bool {
        self.config.enable_support || self.config.enforce_support_layers > 0
    }
    pub fn has_support_material(&self) -> bool {
        self.has_support() || self.has_raft()
    }
    /// PrintObject.cpp: whether this object requests a brim on a tilted belt.
    pub fn has_belt_brim(&self, printer: &PrintConfig) -> bool {
        printer.belt_printer
            && matches!(printer.belt_slice_rotation, BeltRotationAxis::X | BeltRotationAxis::Y)
            && (1.0..=85.).contains(&printer.belt_slice_rotation_angle.abs())
            && !self.config.belt_purge_tower_object
            && !self.has_raft()
            && self.wants_belt_brim()
    }
    fn wants_belt_brim(&self) -> bool {
        let brim = &self.config;
        brim.brim_type != BrimType::NoBrim
            && (brim.brim_width > 0.
                || brim.brim_type != BrimType::InnerOnly
                    && (brim.leading_brim_length > 0. || brim.extra_brim_width > 0.))
    }
    pub fn has_brim(&self) -> bool {
        let kind = self.config.brim_type;
        (kind != BrimType::NoBrim && self.config.brim_width > 0.
            || kind == BrimType::AutoBrim
            || kind == BrimType::Painted && !self.model.brim_points.is_empty())
            && !self.has_raft()
    }
    pub fn is_mm_painted(&self) -> bool {
        self.model.volumes.iter().any(|v| !v.mmu_segmentation_facets.is_empty())
    }
    pub fn is_fuzzy_skin_painted(&self) -> bool {
        self.model.volumes.iter().any(|v| !v.fuzzy_skin_facets.is_empty())
    }
}
