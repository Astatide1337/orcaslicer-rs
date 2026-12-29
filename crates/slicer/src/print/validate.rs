//! Print.cpp: validation of an applied plate, in upstream diagnostic order.
mod clearance;
mod filament;
mod settings;
use super::{Print, PrintObject, slice::layer_height_profile};
use crate::slicing::{check_object_layers_fixed, generate_object_layers};
pub use filament::{
    Compatibility, FilamentTempType, check_multi_filaments_compatibility, get_compatible_filament_type,
    is_filaments_compatible,
};
use orca_config::{enums::*, option::get_at};
use orca_geometry::{EPSILON, Polygon};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Kind {
    #[default]
    Other,
    Bed,
    Temperature,
    Sequential,
    Layered,
    LayerHeight,
}
/// Indices into Print.objects or Print.model.objects and its instances.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Print(usize),
    Model(usize),
    Instance(usize, usize),
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Issue {
    pub message: String,
    pub object: Option<Target>,
    pub opt_key: &'static str,
    pub kind: Kind,
    pub is_warning: bool,
    pub params: Vec<String>,
}
fn issue(message: impl Into<String>, opt_key: &'static str) -> Issue {
    Issue { message: message.into(), opt_key, ..Default::default() }
}
impl Issue {
    fn at(mut self, t: Target) -> Self {
        self.object = Some(t);
        self
    }
    fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Validation {
    pub error: Option<Issue>,
    pub warnings: Vec<Issue>,
    /// Clearance outlines in scaled plate coordinates, including tower rings.
    pub collisions: Vec<Polygon>,
    /// Outlines of offending instances and their allowed height in millimeters.
    pub heights: Vec<(Polygon, f32)>,
}
impl Validation {
    fn warn(&mut self, mut w: Issue) {
        w.is_warning = true;
        self.warnings.push(w)
    }
}
type Check = Result<(), Issue>;
fn organic(o: &PrintObject) -> bool {
    matches!(o.config.support_type, SupportType::Tree | SupportType::TreeAuto)
        && matches!(o.config.support_style, SupportMaterialStyle::Default | SupportMaterialStyle::TreeOrganic)
}
fn column_id(ids: &[i32], count: usize, i: usize) -> usize {
    if ids.len() == count { ids[i].wrapping_sub(1) as usize } else { i }
}
impl Print {
    /// Check a plate after apply and before slicing. Return the first blocking issue
    /// together with warnings and collision geometry accumulated up to that point.
    pub fn validate(&self) -> Validation {
        self.validate_with_mixed_temperatures(false)
    }
    /// The preferences switch demotes an incompatible temperature to a warning.
    /// Invalid ranges still stop validation.
    pub fn validate_with_mixed_temperatures(&self, allow: bool) -> Validation {
        let mut result = Validation::default();
        result.error = self.check_plate(&mut result, allow).err();
        result
    }
    fn model_index(&self, o: &PrintObject) -> usize {
        self.model.objects.iter().position(|m| m.id == o.model.id).expect("applied model object")
    }
    fn check_plate(&self, v: &mut Validation, allow: bool) -> Check {
        let c = &self.settings.config;
        if self.objects.is_empty() {
            return Ok(());
        }
        let ids = self.filaments(false);
        if ids.is_empty() {
            return Err(issue("No extrusions under current settings.", ""));
        }
        for (i, &ratio) in c.filament_flow_ratio.iter().enumerate() {
            let id = column_id(&c.filament_self_index, c.filament_flow_ratio.len(), i);
            if ratio <= 0. && ids.contains(&(id as u32)) {
                return Err(issue(
                    "The flow ratio of filament %1% must be greater than 0.".replace("%1%", &(id + 1).to_string()),
                    "filament_flow_ratio",
                ));
            }
        }
        self.check_imex()?;
        self.check_belt(v)?;
        let mixed = |id: u32| c.filament_is_mixed.get(id as usize) == Some(&1);
        if !c.enable_mixed_color_sublayer
            && ids.iter().any(|&id| mixed(id) && c.filament_mixed_gradient.get(id as usize) == Some(&1))
        {
            v.warn(issue(
                "A gradient mixed filament is used, but 'Mixed color sublayer' is disabled. The gradient will not be printed.",
                "enable_mixed_color_sublayer",
            ))
        }
        let by_object = c.print_sequence == PrintSequence::ByObject;
        if c.nozzle_diameter.len() < 2 && ids.len() > 1 {
            self.check_temperatures(&ids, by_object, allow, v)?
        }
        if by_object && self.instance_count() > 1 {
            if c.timelapse_type == TimelapseType::Smooth {
                return Err(issue(
                    "Smooth mode of timelapse is not supported when \"by object\" sequence is enabled.",
                    "",
                ));
            }
            if c.enable_wrapping_detection {
                return Err(issue(
                    "Clumping detection is not supported when \"by object\" sequence is enabled.",
                    "enable_wrapping_detection",
                ));
            }
            self.sequential(v)?;
        } else {
            self.layered(v)?
        }
        let belt = c.belt_printer && c.enable_belt_purge_tower;
        let prisms = self.objects.iter().filter(|o| o.config.belt_purge_tower_object).count();
        let purge = belt && !c.spiral_mode && c.filament_diameter.len() > 1 && prisms > 0;
        if belt && by_object && ids.len() > 1 {
            v.warn(issue(
                "The belt purge tower is not generated in \"By object\" print sequence; filament changes will not be purged.",
                "enable_belt_purge_tower",
            ))
        }
        if belt && !by_object && !c.spiral_mode && self.object_filaments().len() > 1 && !purge {
            v.warn(issue(
                "The belt purge tower is enabled but the project has no purge tower object; filament changes will not be purged. Open the project in the application to generate the tower.",
                "enable_belt_purge_tower",
            ))
        }
        if belt && prisms > 1 {
            return Err(issue(
                "The project contains multiple managed belt purge towers. Reload the plate or toggle the belt purge tower off and on to regenerate it.",
                "",
            ));
        }
        if c.enable_prime_tower {
            if self.objects.iter().any(|o| o.config.precise_z_height) {
                v.warn(issue(
                    "Enabling both precise Z height and the prime tower may cause slicing errors.",
                    "precise_z_height",
                ))
            }
        } else if c.enable_wrapping_detection {
            v.warn(issue(
                "A prime tower is required for clumping detection; otherwise, there may be flaws on the model.",
                "enable_prime_tower",
            ))
        }
        if c.spiral_mode {
            if self.instance_count() > 1 && !by_object {
                return Err(issue(
                    "Please select \"By object\" print sequence to print multiple objects in spiral vase mode.",
                    "spiral_mode",
                ));
            }
            for o in &self.objects {
                let parts = || o.model.volumes.iter().filter(|v| v.is_model_part());
                let b = &o.config;
                let used = if (b.interlocking_beam
                    || b.mmu_segmented_region_max_width == 0. && b.mmu_segmented_region_interlocking_depth == 0.)
                    && parts().all(|v| v.is_mm_painted_everywhere())
                {
                    let mut ids: Vec<_> = parts()
                        .flat_map(|v| v.get_extruders_from_multi_material_painting())
                        .map(|id| id as u32)
                        .collect();
                    ids.sort_unstable();
                    ids.dedup();
                    ids
                } else {
                    o.object_filaments(c.filament_diameter.len(), self.has_brim())
                };
                if used.len() > 1 || used.into_iter().any(mixed) {
                    return Err(issue(
                        "Spiral (vase) mode does not work when an object contains more than one material.",
                        "spiral_mode",
                    ));
                }
            }
        }
        self.check_height()?;
        let wipe = self.settings.has_wipe_tower();
        if wipe || purge {
            if wipe && c.wipe_tower_filament > 0 && mixed(c.wipe_tower_filament as u32 - 1) {
                return Err(issue("The wipe tower filament cannot be a mixed filament.", "wipe_tower_filament"));
            }
            let d = |values: &[f64], id: u32| *get_at(values, id as usize);
            let n = d(&c.nozzle_diameter, ids[0]);
            let f = d(&c.filament_diameter, ids[0]);
            for &id in &ids {
                let x = d(&c.nozzle_diameter, id);
                if x - EPSILON > n || x + EPSILON < n || ((d(&c.filament_diameter, id) - f) / f).abs() > 0.1 {
                    v.warn(issue(
                        "Different nozzle diameters and different filament diameters may not work well when the prime tower is enabled. It's very experimental, so please proceed with caution.",
                        "nozzle_diameter",
                    ));
                    break;
                }
            }
            if wipe {
                if !c.use_relative_e_distances {
                    return Err(issue(
                        "The Wipe Tower is currently only supported with the relative extruder addressing (use_relative_e_distances=1).",
                        "",
                    ));
                }
                if c.ooze_prevention && c.single_extruder_multi_material {
                    return Err(issue(
                        "Ooze prevention is only supported with the wipe tower when 'single_extruder_multi_material' is off.",
                        "",
                    ));
                }
            }
            if self.objects.len() > 1 && (purge || self.tower_certain()) {
                self.check_layering()?
            }
        }
        self.check_objects(&ids, v)?;
        self.check_templates()?;
        self.check_bed(&ids, v)?;
        self.motion_warnings(&ids, v);
        if !self.settings.same_shrinkage {
            v.warn(issue(
                "Filament shrinkage will not be used because filament shrinkage for the used filaments does not match.",
                "",
            ))
        }
        Ok(())
    }
    fn tower_certain(&self) -> bool {
        let c = &self.settings.config;
        if !self.settings.has_wipe_tower() {
            return false;
        }
        if c.enable_wrapping_detection && c.wrapping_exclude_area.len() > 2 || c.timelapse_type == TimelapseType::Smooth
        {
            return true;
        }
        let mut ids = self.object_filaments();
        self.settings.tool_change_filaments(&self.model, &mut ids);
        ids.iter().any(|id| *id != ids[0])
    }
    fn check_height(&self) -> Check {
        let c = &self.settings.config;
        let limit = c.printable_height + EPSILON;
        let z = self.settings.shrinkage_compensation[2];
        for o in &self.objects {
            let s = &o.slicing;
            let (height, raw, last) = if c.belt_printer {
                let h = o.model.min_max_z().unwrap_or_default()[1];
                (h * z, h, false)
            } else {
                let layers = generate_object_layers(s, &layer_height_profile(&o.model, s), o.config.precise_z_height);
                let Some(&top) = layers.last() else { continue };
                (
                    s.object_print_z_min + top,
                    s.object_print_z_uncompensated_max,
                    layers.len() >= 2 && s.object_print_z_min + 0.5 * (layers[layers.len() - 2] + top) <= limit,
                )
            };
            if height > limit {
                let msg = if z != 1. && raw <= limit {
                    "While the object %1% itself fits the build volume, it exceeds the maximum build volume height because of material shrinkage compensation."
                } else if last {
                    concat!(
                        "While the object %1% itself fits the build volume, its last layer exceeds the maximum build volume height.",
                        " ",
                        "You might want to reduce the size of your model or change current print settings and retry."
                    )
                } else {
                    "The object %1% exceeds the maximum build volume height."
                };
                return Err(issue(msg.replace("%1%", &o.model.name), "").at(Target::Model(self.model_index(o))));
            }
        }
        for o in &self.objects {
            if o.has_support_material()
                && organic(o)
                && custom(o)
                && !check_object_layers_fixed(&o.slicing, &layer_height_profile(&o.model, &o.slicing))
            {
                return Err(issue("Variable layer height is not supported with Organic supports.", ""));
            }
        }
        Ok(())
    }
    /// `Print::_make_wipe_tower` checks layering once support actually triggers a tower.
    pub fn validate_support_wipe_tower_layering(&self) -> super::Result<()> {
        if self.objects.len() > 1 && !self.tower_certain() {
            self.check_layering().map_err(|issue| super::Error::Slicing(issue.message))?;
        }
        Ok(())
    }

    fn check_layering(&self) -> Check {
        let base = &self.objects[0].slicing;
        for (i, o) in self.objects.iter().enumerate().skip(1) {
            let s = &o.slicing;
            if (s.first_print_layer_height - base.first_print_layer_height).abs() > EPSILON
                || (s.layer_height - base.layer_height).abs() > EPSILON
            {
                return Err(issue(
                    "A prime tower requires that all objects have the same layer height.",
                    "initial_layer_print_height",
                )
                .at(Target::Print(i)));
            }
            if s.raft_layers() != base.raft_layers() {
                return Err(issue(
                    "A prime tower requires that all objects are printed over the same number of raft layers.",
                    "raft_layers",
                )
                .at(Target::Print(i)));
            }
            if !s.equal_layering(base) {
                return Err(issue(
                    "A prime tower requires that all objects are sliced with the same layer height.",
                    "",
                )
                .at(Target::Print(i)));
            }
        }
        if self.objects.iter().any(custom) {
            let profiles: Vec<_> = self.objects.iter().map(|o| layer_height_profile(&o.model, &o.slicing)).collect();
            let mut tallest = &profiles[0];
            for p in &profiles[1..] {
                if p.iter().rev().nth(1) > tallest.iter().rev().nth(1) {
                    tallest = p
                }
            }
            if profiles.iter().any(|p| p.iter().zip(tallest).any(|(a, b)| (a - b).abs() > 0.5 * EPSILON)) {
                return Err(issue(
                    "The prime tower is only supported if all objects have the same variable layer height.",
                    "",
                ));
            }
        }
        Ok(())
    }
}
fn custom(o: &PrintObject) -> bool {
    !o.model.layer_height_profile.is_empty() || !o.model.layer_config_ranges.is_empty()
}
