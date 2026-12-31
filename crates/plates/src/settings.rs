//! PartPlate.cpp and Format/bbs_3mf.cpp plate metadata.
use super::*;
use orca_config::{
    DynamicConfig as Config, SubstitutionContext, SubstitutionRule, Value,
    enums::{BedType, FilamentMapMode, PrintSequence},
};
use orca_model::{ModelVolumeType, TriangleSelector, custom_gcode};
use std::collections::{BTreeMap, BTreeSet};
const OPTIONS: &[(&str, &str)] = &[
    ("bed_type", "curr_bed_type"),
    ("print_sequence", "print_sequence"),
    ("spiral_mode", "spiral_mode"),
    ("imex_parallel_mode", "imex_parallel_mode"),
    ("imex_head_filament_map", "imex_head_filament_map"),
    ("filament_maps", "filament_map"),
    ("filament_map_mode", "filament_map_mode"),
    ("filament_volume_maps", "filament_volume_map"),
    ("filament_nozzle_map", "filament_nozzle_map"),
    ("first_layer_print_sequence", "first_layer_print_sequence"),
    ("other_layers_print_sequence", "other_layers_print_sequence"),
    ("other_layers_print_sequence_nums", "other_layers_print_sequence_nums"),
    ("skirt_start_angle", "skirt_start_angle"),
];
impl PartPlate {
    pub(crate) fn load_settings(&mut self, settings: &BTreeMap<String, String>) -> Result<()> {
        self.metadata = settings.clone();
        self.name = settings.get("plater_name").cloned().unwrap_or_default();
        self.locked = settings.get("locked").is_some_and(|v| v == "true");
        let c = &mut self.config;
        for &(key, option) in OPTIONS {
            let Some(v) = self.metadata.remove(key) else { continue };
            if matches!(option, "imex_parallel_mode" | "imex_head_filament_map") {
                // XML attributes already hold the decoded text, not an INI string.
                c.insert(option, Value::String(v));
                continue;
            }
            if option == "filament_map_mode" && v == "Auto" {
                continue;
            }
            if matches!(
                option,
                "filament_map"
                    | "filament_volume_map"
                    | "filament_nozzle_map"
                    | "first_layer_print_sequence"
                    | "other_layers_print_sequence"
            ) {
                let mut ids = v
                    .split_whitespace()
                    .map(str::parse::<i32>)
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                for x in &mut ids {
                    if option == "filament_map" {
                        *x = (*x).max(1)
                    } else if option == "filament_volume_map" && *x > 1 {
                        *x = 0
                    }
                }
                c.set(option, Value::Ints(ids))
            } else if option == "spiral_mode" {
                c.set(option, Value::Bool(v == "true"))
            } else {
                let v = if v == "SuperTack Plate" { "Supertack Plate" } else { &v };
                c.set_deserialize(option, v, &mut SubstitutionContext::new(SubstitutionRule::Disable))
            }
            .map_err(|e| format!("{key}: {e}"))?;
        }
        Ok(())
    }
    pub(crate) fn store_settings(&self) -> Result<BTreeMap<String, String>> {
        let mut s = self.metadata.clone();
        s.insert("plater_id".into(), (self.index + 1).to_string());
        s.insert("plater_name".into(), self.name.clone());
        s.insert("locked".into(), self.locked.to_string());
        for (option, v) in self.config.iter() {
            let key =
                OPTIONS.iter().find(|x| x.1 == option).ok_or_else(|| format!("unsupported plate option {option}"))?.0;
            s.insert(
                key.into(),
                match &v.value {
                    Value::String(text) => text.clone(),
                    Value::Ints(ids) => ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(" "),
                    Value::Bool(x) => x.to_string(),
                    _ => v.serialize().map_err(|e| e.to_string())?,
                },
            );
        }
        Ok(s)
    }
    pub fn get_real_print_seq(&self, g: &Config) -> (PrintSequence, bool) {
        let global = g.enumeration("print_sequence").unwrap_or(PrintSequence::ByLayer);
        let v = self.config.enumeration("print_sequence").filter(|v| *v != PrintSequence::ByDefault).unwrap_or(global);
        (v, v == global)
    }
    pub fn get_real_filament_map_mode(&self, g: &Config) -> (FilamentMapMode, bool) {
        if let Some(v) = self.config.enumeration("filament_map_mode").filter(|v| *v != FilamentMapMode::Default) {
            (v, false)
        } else {
            (g.enumeration("filament_map_mode").unwrap_or(FilamentMapMode::AutoForFlush), true)
        }
    }
    fn maps<'a>(&'a self, g: &'a Config, key: &str) -> (&'a [i32], bool) {
        if let Some(v) = self.config.ints(key).filter(|v| !v.is_empty()) {
            (v, false)
        } else {
            (g.ints(key).unwrap_or_default(), true)
        }
    }
    pub fn get_real_filament_maps<'a>(&'a self, g: &'a Config) -> (&'a [i32], bool) {
        self.maps(g, "filament_map")
    }
    pub fn get_real_filament_volume_maps<'a>(&'a self, g: &'a Config) -> (&'a [i32], bool) {
        self.maps(g, "filament_volume_map")
    }
    pub fn get_filament_nozzle_maps(&self) -> &[i32] {
        self.config.ints("filament_nozzle_map").unwrap_or_default()
    }
    pub fn get_bed_type(&self) -> BedType {
        self.config.enumeration("curr_bed_type").unwrap_or(BedType::Default)
    }
    pub fn get_spiral_vase_mode(&self, g: &Config) -> bool {
        self.config.bool("spiral_mode").or_else(|| g.bool("spiral_mode")).unwrap_or(false)
    }
    pub fn get_first_layer_print_sequence(&self) -> &[i32] {
        self.config.ints("first_layer_print_sequence").unwrap_or_default()
    }
    pub fn get_other_layers_print_sequence(&self) -> Vec<&[i32]> {
        other_layers_print_sequence(&self.config)
    }
    /// `PartPlate::update_first_layer_print_sequence`: the custom orders after the filaments became `count`.
    pub fn update_first_layer_print_sequence(&mut self, count: usize) {
        let resize = |order: &mut Vec<i32>| {
            order.retain(|&id| id <= count as i32);
            order.extend(order.len() as i32 + 1..=count as i32);
        };
        self.change_print_sequences(resize);
    }
    /// `update_first_layer_print_sequence_when_delete_filament`, for the slot from 0.
    pub fn update_first_layer_print_sequence_when_delete_filament(&mut self, slot: usize) {
        self.change_print_sequences(|order| {
            order.retain(|&id| id != slot as i32 + 1);
            order.iter_mut().filter(|id| **id > slot as i32).for_each(|id| *id -= 1);
        });
    }
    fn change_print_sequences(&mut self, change: impl Fn(&mut Vec<i32>)) {
        let ranges: Vec<Vec<i32>> = other_layers_print_sequence(&self.config)
            .iter()
            .map(|range| {
                let mut order = range[2..].to_vec();
                change(&mut order);
                [&range[..2], &order].concat()
            })
            .collect();
        if !ranges.is_empty() {
            self.config.insert("other_layers_print_sequence", Value::Ints(ranges.concat()));
        }
        let mut first = self.get_first_layer_print_sequence().to_vec();
        if first.first().is_some_and(|&id| id != 0) {
            change(&mut first);
            self.config.insert("first_layer_print_sequence", Value::Ints(first));
        }
    }
    pub fn check_tpu_printable_status(&self, _: &Config, _: &[i32]) -> bool {
        true
    }
    pub fn get_extruders(&self, m: &Model, c: &Config, custom: bool) -> Result<Vec<i32>> {
        self.extruders(m, c, custom, true, false)
    }
    pub fn get_extruders_under_cli(&self, m: &Model, c: &Config, custom: bool, expand: bool) -> Result<Vec<i32>> {
        self.extruders(m, c, custom, expand, true)
    }
    pub(crate) fn extruders(&self, m: &Model, c: &Config, custom: bool, expand: bool, cli: bool) -> Result<Vec<i32>> {
        if !cli && m.objects.is_empty() && self.metadata.contains_key("gcode_file") {
            return Err("G-code-only plates need slice filament metadata".into());
        }
        let mut ids = BTreeSet::new();
        let colors = c.strings("filament_colour");
        let count = colors.map_or(i32::MAX, |v| v.len() as i32);
        let printed = |id| if id > count { 1 } else { id };
        let mut seen = BTreeSet::new();
        for k in self.instances() {
            let (obj, inst) = lookup(m, k)?;
            if (if cli { !inst.printable } else { !self.contain_instance_totally(k) }) || !seen.insert(k.0) {
                continue;
            }
            const FEATURES: [&str; 6] = [
                "outer_wall_filament_id",
                "inner_wall_filament_id",
                "sparse_infill_filament_id",
                "internal_solid_filament_id",
                "top_surface_filament_id",
                "bottom_surface_filament_id",
            ];
            let o = &obj.config;
            for v in &obj.volumes {
                if !matches!(v.kind, ModelVolumeType::ModelPart | ModelVolumeType::ParameterModifier) {
                    continue;
                }
                let own = v.extruder_id(o);
                if own > 0 {
                    ids.insert(printed(own));
                }
                if !v.mmu_segmentation_facets.is_empty() {
                    let sel = TriangleSelector::new(&v.mesh, &v.mmu_segmentation_facets);
                    for id in 1..=32 {
                        if sel.has_facets(id) {
                            ids.insert(if id as i32 == own { printed(own) } else { id as i32 });
                        }
                    }
                }
                ids.extend(FEATURES.iter().filter_map(|k| v.config.int(k)).filter(|&id| id > 0).map(printed));
            }
            for (_, range) in obj.layer_config_ranges.iter() {
                ids.extend(
                    FEATURES
                        .into_iter()
                        .chain(["extruder"])
                        .filter_map(|k| range.int(k))
                        .filter(|&id| id > 0)
                        .map(printed),
                );
            }
            let support = if o.has("enable_support") || o.has("raft_layers") { o } else { c };
            let enabled =
                support.bool("enable_support").unwrap_or(false) || support.int("raft_layers").unwrap_or(0) > 0;
            for (j, key) in FEATURES.into_iter().chain(["support_interface_filament", "support_filament"]).enumerate() {
                if j >= 6 && !enabled {
                    break;
                }
                let get = |cfg: &Config| {
                    cfg.int(key)
                        .filter(|&v| v != 0)
                        .or_else(|| if j < 2 { cfg.int(FEATURES[1 - j]).filter(|&v| v != 0) } else { None })
                };
                if let Some(id) = get(o).or_else(|| get(c)) {
                    ids.insert(printed(id));
                }
            }
        }
        if custom
            && colors.is_some()
            && let Some(info) = m.plates_custom_gcodes.get(&self.index)
        {
            for item in &info.gcodes {
                if item.kind == custom_gcode::Type::ToolChange && item.extruder <= count as u32 {
                    ids.insert(item.extruder as i32);
                }
            }
        }
        let ids = ids.into_iter().collect::<Vec<_>>();
        Ok(
            if expand
                && c.has("filament_mixed_components")
                && c.bools("filament_is_mixed").is_some_and(|v| v.contains(&1))
            {
                c.expand_mixed_filament_ids(&ids)
            } else {
                ids
            },
        )
    }
}

/// `get_other_layers_print_sequence`: each range as its first layer, its last and the filament order.
pub fn other_layers_print_sequence(c: &Config) -> Vec<&[i32]> {
    let nums = c.int("other_layers_print_sequence_nums").unwrap_or(0).max(0) as usize;
    let v = c.ints("other_layers_print_sequence").unwrap_or_default();
    if nums == 0 || !v.len().is_multiple_of(nums) || v.len() / nums < 3 {
        return vec![];
    }
    v.chunks(v.len() / nums).collect()
}
