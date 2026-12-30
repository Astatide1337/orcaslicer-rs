//! Settings that travel with a published 3MF (PublishSettings.cpp).
use orca_config::{
    ConfigOption, DynamicConfig, Value,
    enums::{ConfigEnum, ExtruderType, NozzleVolumeType},
    keys::{FILAMENT_OPTIONS_WITH_VARIANT, PRINT_OPTIONS_WITH_VARIANT},
    variants::{Columns, get_extruder_variant_string},
};
use std::collections::{BTreeMap, BTreeSet};

mod apply;
mod metadata;
pub use apply::{Applied, Published};
pub use metadata::{read, remap_filaments, remap_objects, strip, write};

/// `publish_base_key`: "retraction_length#2" gives "retraction_length".
pub fn base_key(key: &str) -> &str {
    key.split_once('#').map_or(key, |(base, _)| base)
}

/// `publish_key_index`: the number after '#', `None` when missing or malformed.
pub fn key_index(key: &str) -> Option<usize> {
    let (_, digits) = key.split_once('#')?;
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|i| *i <= 1_000_000)
}

/// Never applied to the receiver's presets, as they would rewrite their inheritance.
pub const STRUCTURAL_KEYS: &[&str] = &[
    "printer_settings_id",
    "filament_settings_id",
    "print_settings_id",
    "sla_print_settings_id",
    "sla_material_settings_id",
    "compatible_printers",
    "compatible_prints",
    "compatible_printers_condition",
    "compatible_prints_condition",
    "default_filament_profile",
    "default_print_profile",
    "default_sla_print_profile",
    "default_sla_material_profile",
    "extruder_count",
    "bed_shape",
    "inherits",
    "inherits_group",
    "printer_technology",
    "printer_model",
    "printer_variant",
    "physical_printer_settings_id",
    "filament_ids",
    "different_settings_to_system",
];
/// Definitions of mixed filaments, one element per slot of the project.
pub const MIXED_KEYS: &[&str] = &[
    "filament_is_mixed",
    "filament_mixed_components",
    "filament_mixed_sublayer_ratios",
    "filament_mixed_gradient",
    "filament_mixed_gradient_range",
    "filament_mixed_gradient_curve",
    "filament_mixed_gradient_per_part",
];
/// Printer settings that can be published, with the icon of their line in the printer tab.
pub const RETRACTION_OPTIONS: &[(&str, &str)] = &[
    ("retraction_length", "printer_extruder_retraction#length"),
    ("retract_restart_extra", "printer_extruder_retraction#extra-length-on-restart"),
    ("retraction_speed", "printer_extruder_retraction#retraction-speed"),
    ("deretraction_speed", "printer_extruder_retraction#deretraction-speed"),
    ("retraction_minimum_travel", "printer_extruder_retraction#travel-distance-threshold"),
    ("retract_when_changing_layer", "printer_extruder_retraction#retract-on-layer-change"),
    ("wipe", "printer_extruder_retraction#wipe-while-retracting"),
    ("wipe_distance", "printer_extruder_retraction#wipe-distance"),
    ("retract_before_wipe", "printer_extruder_retraction#retract-amount-before-wipe"),
    ("retract_after_wipe", "printer_extruder_retraction#retract-amount-after-wipe"),
];
pub const Z_HOP_OPTIONS: &[(&str, &str)] = &[
    ("retract_lift_enforce", "printer_extruder_z_hop#on-surfaces"),
    ("z_hop_types", "printer_extruder_z_hop#z-hop-type"),
    ("z_hop", "printer_extruder_z_hop#z-hop-height"),
    ("travel_slope", "printer_extruder_z_hop#traveling-angle"),
    ("retract_lift_above", "printer_extruder_z_hop#only-lift-z-above"),
    ("retract_lift_below", "printer_extruder_z_hop#only-lift-z-below"),
];
pub fn is_printer_key(base: &str) -> bool {
    RETRACTION_OPTIONS.iter().chain(Z_HOP_OPTIONS).any(|(key, _)| *key == base)
}

/// `PublishedMaterialEntry`: what the author publishes of one filament slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Material {
    pub filament_type: String,
    pub filament_vendor: String,
    pub filament_id: String,
    pub setting_id: String,
    pub preset_name: String,
    /// `None` only in files written by hand.
    pub slot: Option<usize>,
    pub keys: Vec<String>,
    /// The whole preset travels, as `full_keys`.
    pub full: bool,
    pub full_keys: Vec<String>,
    /// Material the author requires for this slot.
    pub required_type: String,
    /// Whether a filament of another type has to be replaced.
    pub publish_type: bool,
    pub color: String,
    pub publish_color: bool,
    /// Set while loading: the printer has no room for this slot, so it becomes an empty mix.
    pub mixed_placeholder: bool,
}
impl Material {
    fn required_color(&self) -> Option<&str> {
        Some(&*self.color).filter(|c| self.publish_color && !c.is_empty())
    }
    pub fn is_mixed(&self) -> bool {
        self.keys.iter().any(|key| MIXED_KEYS.contains(&base_key(key)))
    }
}

/// Extruder number, from 1, and variant of each column of the author's settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtruderLayout {
    pub extruder_ids: Vec<i32>,
    pub variants: Vec<String>,
}

// MaterialType::all
const MATERIALS: &str = " ABS ABS-CF ABS-GF ASA ASA-CF ASA-GF ASA-AERO BVOH CoPE EVA FLEX HIPS PA PA-CF PA-GF PA6 \
    PA6-CF PA6-GF PA11 PA11-CF PA11-GF PA12 PA12-CF PA12-GF PAHT PAHT-CF PAHT-GF PC PC-ABS PC-CF PC-PBT PCL PCTG PE \
    PE-CF PE-GF PEI-1010 PEI-1010-CF PEI-1010-GF PEI-9085 PEI-9085-CF PEI-9085-GF PEEK PEEK-CF PEEK-GF PEKK PEKK-CF \
    PES PET PET-CF PET-GF PETG PETG-CF PETG-GF PHA PI PLA PLA-AERO PLA-CF POM PP PP-CF PP-GF PPA-CF PPA-GF PPS PPS-CF \
    PPSU PSU PVA PVB PVDF SBS TPI TPS TPU ";
pub fn material_types() -> impl Iterator<Item = &'static str> {
    MATERIALS.split_ascii_whitespace()
}
/// `normalize_filament_type`: "PLA High Speed" gives "PLA".
pub fn normalize_filament_type(name: &str) -> &str {
    let known = |name| material_types().any(|t| t == name);
    match name.split_once(' ') {
        Some((base, _)) if !known(name) && known(base) => base,
        _ => name,
    }
}

pub(crate) fn enums<'a>(c: &'a DynamicConfig, key: &str) -> Option<&'a [i32]> {
    match &c.get(key)?.value {
        Value::Enums(v) => Some(v),
        _ => None,
    }
}
fn variant_list(c: &DynamicConfig) -> Option<&[String]> {
    c.strings("filament_extruder_variant")
}

/// `publish_filament_columns` of a list of slot numbers from 1.
pub fn columns_of(self_index: &[i32], slot: usize) -> Vec<usize> {
    (0..self_index.len()).filter(|c| i64::from(self_index[*c]) == slot as i64 + 1).collect()
}
/// `publish_filament_columns`: the columns of a filament slot in `full_config(false)`.
pub fn filament_columns(c: &DynamicConfig, slot: usize) -> Vec<usize> {
    match c.ints("filament_self_index") {
        Some(index) => columns_of(index, slot),
        None if variant_list(c).is_some_and(|v| slot < v.len()) => vec![slot],
        None => vec![],
    }
}
/// `publish_match_variant`: the column with exactly this variant, in one slot of a full
/// configuration or in a single preset.
pub fn match_variant(c: &DynamicConfig, slot: Option<usize>, variant: &str) -> Option<usize> {
    let names = variant_list(c)?;
    let is = |i: &usize| names.get(*i).is_some_and(|n| n == variant);
    match slot {
        Some(slot) => filament_columns(c, slot).into_iter().find(is),
        None => (0..names.len()).find(is),
    }
}

/// `PublishResolvedColumn`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedColumn {
    pub column: Option<usize>,
    /// The preset defines the variant the printer needs.
    pub exact: bool,
    pub required_variant: String,
    pub used_variant: String,
}
/// `publish_resolved_column`: the column a slot prints with.
pub fn resolved_column(c: &DynamicConfig, slot: usize) -> ResolvedColumn {
    let mut out = ResolvedColumn::default();
    let Some(&first) = filament_columns(c, slot).first() else { return out };
    out.column = Some(first);
    out.used_variant = variant_list(c).and_then(|v| v.get(first)).cloned().unwrap_or_default();
    let (Some(drives), Some(volumes)) = (enums(c, "extruder_type"), enums(c, "nozzle_volume_type")) else {
        return out;
    };
    let extruder = c.ints("filament_map").and_then(|m| m.get(slot)).map_or(1, |e| *e);
    let Some(e) = usize::try_from(extruder).ok().and_then(|e| e.checked_sub(1)) else { return out };
    let (Some(drive), Some(volume)) = (drives.get(e), volumes.get(e)) else { return out };
    // A map of another length is out of date and means Standard for every slot.
    let count = match c.strings("filament_colour") {
        Some(colors) => colors.len(),
        None => c.floats("filament_diameter").map_or(0, <[f64]>::len),
    };
    let standard = NozzleVolumeType::Standard;
    let own = c
        .ints("filament_volume_map")
        .filter(|m| m.len() == count)
        .and_then(|m| m.get(slot))
        .and_then(|v| NozzleVolumeType::from_i32(*v))
        .filter(|v| *v != NozzleVolumeType::Hybrid)
        .unwrap_or(standard);
    let (Some(drive), Some(mut volume)) = (ExtruderType::from_i32(*drive), NozzleVolumeType::from_i32(*volume)) else {
        return out;
    };
    if volume == NozzleVolumeType::Hybrid {
        volume = own;
    }
    out.required_variant = get_extruder_variant_string(drive, volume);
    if let Some(column) = match_variant(c, Some(slot), &out.required_variant) {
        out.column = Some(column);
        out.exact = true;
        out.used_variant.clone_from(&out.required_variant);
    }
    out
}

/// A filament whose preset lacks the variant the printer needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingVariant {
    pub slot: usize,
    pub required: String,
    pub used: String,
}
impl std::fmt::Display for MissingVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "Slot {}: the printer needs the \"{}\" variant, which the filament does not define. Publishing the \
             values printed with \"{}\".",
            self.slot + 1,
            self.required,
            self.used
        )
    }
}

/// `publish_normalize_material_entries`: names the column in the keys that have several.
pub fn normalize_materials(entries: &mut [Material], c: &DynamicConfig) -> Vec<MissingVariant> {
    let mut notices = vec![];
    for entry in entries {
        let Some(slot) = entry.slot else { continue };
        if entry.full || entry.is_mixed() {
            continue;
        }
        let columns = filament_columns(c, slot);
        let resolved = resolved_column(c, slot);
        let Some(column) = resolved.column else { continue };
        let varies = |key: &str| FILAMENT_OPTIONS_WITH_VARIANT.contains(&base_key(key));
        if !resolved.exact && entry.keys.iter().any(|k| varies(k)) {
            notices.push(MissingVariant { slot, required: resolved.required_variant, used: resolved.used_variant });
        }
        let mut seen = BTreeSet::new();
        entry.keys = std::mem::take(&mut entry.keys)
            .into_iter()
            .filter_map(|key| match key_index(&key) {
                _ if !varies(&key) => Some(key),
                Some(i) => columns.contains(&i).then_some(key),
                None => Some(format!("{}#{column}", base_key(&key))),
            })
            .filter(|key| seen.insert(key.clone()))
            .collect();
    }
    notices
}

/// `make_publish_universal`: compatible with every printer and process.
pub fn make_universal(c: &mut DynamicConfig) {
    for key in
        ["compatible_printers", "compatible_prints", "compatible_printers_condition", "compatible_prints_condition"]
    {
        match c.get_mut(key).map(|o| &mut o.value) {
            Some(Value::Strings(v)) => v.clear(),
            Some(Value::String(s)) => s.clear(),
            _ => {}
        }
    }
}

/// `publish_material_base_name`: "Generic PLA @System" gives "Generic PLA".
pub fn material_base_name(name: &str) -> &str {
    match name.split_once('@') {
        Some((base, _)) => base.trim_end_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']),
        None => name.trim_end_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']),
    }
}

#[derive(Default)]
struct Mask {
    /// The whole value travels.
    whole: bool,
    /// Elements that travel. The others become the default.
    keep: BTreeSet<usize>,
    /// From a filament: an element the author does not have drops the key.
    material: bool,
    /// `keep` counts columns, so the length has to match the layout of the file.
    columns: bool,
}

/// `filter_published_config`: the published values, and what a 3MF needs to be read.
/// Elements that are not published hold the default, so they reveal nothing.
pub fn filter_config(c: &DynamicConfig, keys: &[String], materials: &[Material]) -> DynamicConfig {
    let mut masks: BTreeMap<&str, Mask> = BTreeMap::new();
    for key in [
        "filament_colour",
        "filament_type",
        "filament_vendor",
        "filament_ids",
        "filament_diameter",
        "filament_self_index",
        "filament_extruder_variant",
        "wipe_tower_x",
        "wipe_tower_y",
        "wipe_tower_rotation_angle",
    ] {
        masks.entry(key).or_default().whole = true;
    }
    for key in keys {
        let base = base_key(key);
        if base.is_empty() {
            continue;
        }
        let mask = masks.entry(base).or_default();
        match key_index(key) {
            Some(i) if is_printer_key(base) || PRINT_OPTIONS_WITH_VARIANT.contains(&base) => {
                mask.keep.insert(i);
            }
            _ => mask.whole = true,
        }
    }
    let self_index = c.ints("filament_self_index");
    let identity = self_index.is_none_or(|v| v.iter().zip(1..).all(|(id, i)| *id == i));
    for entry in materials {
        let columns = entry.slot.map(|slot| filament_columns(c, slot)).unwrap_or_default();
        for key in entry.keys.iter().chain(&entry.full_keys) {
            let base = base_key(key);
            if base.is_empty() {
                continue;
            }
            let Some(slot) = entry.slot else {
                masks.entry(base).or_default();
                continue;
            };
            let varies = FILAMENT_OPTIONS_WITH_VARIANT.contains(&base);
            let supplied = key_index(key).filter(|_| varies);
            let foreign = |i| if columns.is_empty() { i != slot } else { !columns.contains(&i) };
            if varies && (supplied.is_some_and(foreign) || columns.is_empty() && !identity) {
                continue;
            }
            let mask = masks.entry(base).or_default();
            mask.material = true;
            if !varies || columns.is_empty() {
                mask.keep.insert(slot);
                continue;
            }
            mask.columns = true;
            if entry.full {
                mask.keep.extend(&columns);
            } else {
                mask.keep.extend(supplied.or_else(|| resolved_column(c, slot).column));
            }
        }
    }
    let layout = self_index.map_or_else(|| variant_list(c).map_or(0, <[String]>::len), <[i32]>::len);
    let mut out = DynamicConfig::default();
    for (key, mask) in masks {
        let Some(option) = c.get(key) else { continue };
        let mut option = option.clone();
        if !mask.whole && !mask.keep.is_empty() && mask.apply(key, c, &mut option, layout).is_none() {
            continue;
        }
        out.insert(key, option);
    }
    out
}
impl Mask {
    /// `None` when the values cannot be published.
    fn apply(&self, key: &str, c: &DynamicConfig, option: &mut ConfigOption, layout: usize) -> Option<()> {
        let def = c.def().get(key).filter(|d| d.default.is_some())?.default_option();
        let len = option.len().filter(|n| *n > 0)?;
        if def.option_type() != option.option_type() || def.is_empty() {
            return None;
        }
        if self.columns && layout > 0 && len != layout || self.material && self.keep.iter().any(|i| *i >= len) {
            return None;
        }
        for i in (0..len).filter(|i| !self.keep.contains(i)) {
            option.set_at(&def, i, 0).ok()?;
        }
        Some(())
    }
}

/// `collect_dirty_settings_keys`: what the user changed in the selected presets.
pub fn dirty_keys(b: &crate::PresetBundle) -> BTreeSet<String> {
    [&b.prints, &b.printers, &b.filaments].into_iter().flat_map(|c| c.dirty_elements()).collect()
}

/// `resolve_published_extruder_slot`: the receiver's column for a column of the author, when the
/// extruder of that number has the same nozzle.
pub fn resolve_extruder(
    author: &ExtruderLayout,
    column: usize,
    printer: &DynamicConfig,
    project: &DynamicConfig,
    target: &DynamicConfig,
    columns: Columns,
) -> Option<usize> {
    let (id, variant) = (*author.extruder_ids.get(column)?, author.variants.get(column)?);
    let e = usize::try_from(id).ok()?.checked_sub(1)?;
    printer.floats("nozzle_diameter")?.get(e)?;
    let drive = ExtruderType::from_i32(*enums(printer, "extruder_type")?.get(e)?)?;
    let volume = NozzleVolumeType::from_i32(*enums(project, "nozzle_volume_type")?.get(e)?)?;
    if volume == NozzleVolumeType::Hybrid || *variant != get_extruder_variant_string(drive, volume) {
        return None;
    }
    target.get_index_for_extruder(id, columns, drive, volume, 1)
}
