//! PrintRegion.cpp and the part of PrintObject.cpp that derives the settings of objects and regions.
use super::{PrintObject, PrintSettings};
use orca_config::enums::FuzzySkinType;
use orca_config::keys::PRINT_OPTIONS_WITH_VARIANT;
use orca_config::static_config::{PrintConfig, PrintObjectConfig, PrintRegionConfig};
use orca_config::variants::{set_variant_override, update_static_print_config_from_dynamic};
use orca_config::{ConfigError, DynamicConfig};
use orca_model::{ModelObject, ModelVolume, ModelVolumeType, ObjectId, TriangleSelector};
use orca_toolpath::{Flow, FlowError, FlowRole};

/// Volumes that print with the same settings.
#[derive(Clone, Debug)]
pub struct PrintRegion {
    pub config: PrintRegionConfig,
    /// Set when the region belongs to one volume, so that a color gradient runs over that part alone.
    pub gradient_volume: Option<ObjectId>,
}

/// The filaments of the features of a region, counted from 1.
pub(super) fn feature_filaments(config: &PrintRegionConfig) -> [i32; 6] {
    [
        config.outer_wall_filament_id,
        config.inner_wall_filament_id,
        config.sparse_infill_filament_id,
        config.internal_solid_filament_id,
        config.top_surface_filament_id,
        config.bottom_surface_filament_id,
    ]
}
pub(super) fn feature_filaments_mut(config: &mut PrintRegionConfig) -> [&mut i32; 6] {
    [
        &mut config.outer_wall_filament_id,
        &mut config.inner_wall_filament_id,
        &mut config.sparse_infill_filament_id,
        &mut config.internal_solid_filament_id,
        &mut config.top_surface_filament_id,
        &mut config.bottom_surface_filament_id,
    ]
}
const FEATURE_KEYS: [&str; 6] = [
    "outer_wall_filament_id",
    "inner_wall_filament_id",
    "sparse_infill_filament_id",
    "internal_solid_filament_id",
    "top_surface_filament_id",
    "bottom_surface_filament_id",
];

/// From a filament counted from 1 to one counted from 0. An unknown one becomes the first.
pub(super) fn existing_filament(filament: i32, count: usize) -> u32 {
    let i = (filament - 1).max(0) as u32;
    if i as usize >= count { 0 } else { i }
}

impl PrintRegion {
    /// The filament that prints a feature, counted from 1.
    pub fn filament(&self, role: FlowRole) -> Option<i32> {
        let config = &self.config;
        Some(match role {
            FlowRole::Perimeter => config.inner_wall_filament_id,
            FlowRole::ExternalPerimeter => config.outer_wall_filament_id,
            FlowRole::Infill => config.sparse_infill_filament_id,
            FlowRole::SolidInfill => config.internal_solid_filament_id,
            FlowRole::TopSolidInfill => config.top_surface_filament_id,
            _ => return None,
        })
    }

    pub fn flow(
        &self,
        print: &PrintSettings,
        object: &PrintObjectConfig,
        role: FlowRole,
        layer_height: f64,
        first_layer: bool,
    ) -> Result<Flow, FlowError> {
        let config = &self.config;
        let unknown = FlowError::Missing("Unknown role");
        let mut width = match role {
            _ if first_layer && print.config.initial_layer_line_width.value > 0. => {
                print.config.initial_layer_line_width
            }
            FlowRole::ExternalPerimeter => config.outer_wall_line_width,
            FlowRole::Perimeter => config.inner_wall_line_width,
            FlowRole::Infill => config.sparse_infill_line_width,
            FlowRole::SolidInfill => config.internal_solid_infill_line_width,
            FlowRole::TopSolidInfill => config.top_surface_line_width,
            _ => return Err(unknown),
        };
        if width.value == 0. {
            width = object.line_width;
        }
        let filament = self.filament(role).ok_or(unknown)?;
        let nozzle = print
            .config
            .nozzle_diameter_for_filament(filament, print.is_bbl_printer)
            .ok_or(FlowError::Missing("nozzle_diameter"))?;
        Flow::new_from_config_width(role, width, nozzle as f32, layer_height as f32)
    }

    /// The mean diameter of the nozzles that print the region.
    pub fn nozzle_diameter_average(&self, print: &PrintConfig) -> f64 {
        let at =
            |filament: i32| *orca_config::option::get_at(&print.nozzle_diameter, filament.wrapping_sub(1) as usize);
        feature_filaments(&self.config).into_iter().fold(0., |sum, f| sum + at(f)) / 6.
    }
    pub fn bridging_height_average(&self, print: &PrintConfig) -> f64 {
        self.nozzle_diameter_average(print) * self.config.bridge_flow.sqrt()
    }
}

/// Appends the filaments that a region prints with, counted from 0.
pub fn collect_printing_filaments(count: usize, config: &PrintRegionConfig, has_brim: bool, out: &mut Vec<u32>) {
    let mut add = |filament| out.push(existing_filament(filament, count));
    if config.wall_loops > 0 || has_brim {
        add(config.outer_wall_filament_id);
        if config.wall_loops > 1 {
            add(config.inner_wall_filament_id);
        }
    }
    if config.sparse_infill_density > 0. {
        add(config.sparse_infill_filament_id);
    }
    if config.sparse_infill_density > 0. || config.top_shell_layers > 0 || config.bottom_shell_layers > 0 {
        add(config.internal_solid_filament_id);
    }
    if config.top_shell_layers > 0 {
        add(config.top_surface_filament_id);
    }
    if config.bottom_shell_layers > 0 {
        add(config.bottom_surface_filament_id);
    }
}

pub fn object_config_from_model_object(
    defaults: &PrintObjectConfig,
    object: &ModelObject,
    filaments: usize,
    variants: &[i32],
) -> Result<PrintObjectConfig, ConfigError> {
    let mut config = defaults.clone();
    let mut own = object.config.clone();
    own.normalize_fdm(0);
    update_static_print_config_from_dynamic(&mut config, &own, variants, PRINT_OPTIONS_WITH_VARIANT, 1)?;
    for filament in [&mut config.support_filament, &mut config.support_interface_filament] {
        if *filament > filaments as i32 {
            *filament = 1;
        }
    }
    Ok(config)
}

/// Overlays the settings of an object, volume or height range. `explicit` tells which features
/// have a filament of their own, so that the base filament of the scope leaves them alone.
fn overlay(
    config: &mut PrintRegionConfig,
    scope: &DynamicConfig,
    explicit: &mut [bool; 6],
    variants: &[i32],
) -> Result<(), ConfigError> {
    for (key, theirs) in scope.iter().filter(|(key, _)| *key != "extruder") {
        if let Some(feature) = FEATURE_KEYS.iter().position(|k| *k == key) {
            let filament = theirs.get_int()?;
            explicit[feature] = filament > 0;
            if filament > 0 {
                *feature_filaments_mut(config)[feature] = filament;
            }
            continue;
        }
        let Some(mut mine) = config.option(key) else { continue };
        if mine.equals(theirs)? {
            continue;
        }
        if mine.is_vector() && !variants.is_empty() && PRINT_OPTIONS_WITH_VARIANT.contains(&key) {
            set_variant_override(&mut mine, theirs, variants, 1)?;
        } else {
            mine.set(theirs)?;
        }
        config.set(key, &mine)?;
    }
    if let Some(base) = scope.int("extruder").filter(|f| *f > 0) {
        for (filament, _) in feature_filaments_mut(config).into_iter().zip(explicit).filter(|(_, own)| !**own) {
            *filament = base;
        }
    }
    Ok(())
}

/// The settings of a part over the defaults, or of a modifier over the region it modifies.
pub fn region_config_from_model_volume(
    parent: &PrintRegionConfig,
    range: Option<&DynamicConfig>,
    (object, volume): (&ModelObject, &ModelVolume),
    materials: &impl Fn(&str) -> Option<DynamicConfig>,
    filaments: usize,
    variants: &[i32],
) -> Result<PrintRegionConfig, ConfigError> {
    let mut config = parent.clone();
    let mut explicit = [false; 6];
    if volume.is_model_part() {
        explicit = feature_filaments(&config).map(|f| f > 0);
        overlay(&mut config, &object.config, &mut explicit, variants)?;
    }
    overlay(&mut config, &volume.config, &mut explicit, variants)?;
    if !volume.material_id.is_empty()
        && let Some(material) = materials(&volume.material_id)
    {
        overlay(&mut config, &material, &mut explicit, variants)?;
    }
    if let Some(range) = range {
        overlay(&mut config, range, &mut explicit, variants)?;
    }
    for filament in feature_filaments_mut(&mut config) {
        if *filament <= 0 || *filament > filaments as i32 {
            *filament = 1;
        }
    }
    config.sparse_infill_density =
        if config.sparse_infill_density < 0.00011f32 as f64 { 0. } else { config.sparse_infill_density.min(100.) };
    // Without a visible effect the skin is not even fuzzy where it is painted.
    if config.fuzzy_skin_point_distance < 0.01 || config.fuzzy_skin_thickness < 0.001 {
        config.fuzzy_skin = FuzzySkinType::DisabledFuzzy;
    }
    Ok(config)
}

/// The filaments of a volume, painted ones included, counted from 1.
pub fn volume_filaments(object: &ModelObject, volume: &ModelVolume) -> Vec<i32> {
    if !matches!(volume.kind, ModelVolumeType::ModelPart | ModelVolumeType::ParameterModifier) {
        return vec![];
    }
    let mut out = vec![];
    if !volume.mmu_segmentation_facets.is_empty() {
        let selector = TriangleSelector::new(&volume.mesh, &volume.mmu_segmentation_facets);
        out.extend((1..=32).filter(|&state| selector.has_facets(state)).map(i32::from));
    }
    let own = |config: &DynamicConfig| config.get("extruder").and_then(|o| o.get_int().ok());
    let filament = own(&volume.config).filter(|f| *f != 0).or_else(|| own(&object.config)).unwrap_or(1);
    out.extend(Some(filament).filter(|f| *f > 0));
    out
}

pub(super) fn sort_dedup(v: &mut Vec<u32>) {
    v.sort_unstable();
    v.dedup();
}

impl PrintObject {
    /// The filaments of the object without brim and support, counted from 0.
    pub fn object_filaments(&self, count: usize, any_brim: bool) -> Vec<u32> {
        let mut out = vec![];
        for region in &self.regions.all {
            collect_printing_filaments(count, &region.config, any_brim, &mut out);
        }
        for volume in &self.model.volumes {
            out.extend(volume_filaments(&self.model, volume).into_iter().map(|f| f as u32 - 1));
        }
        sort_dedup(&mut out);
        out
    }
}
