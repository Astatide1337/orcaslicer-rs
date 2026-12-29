//! PrintApply.cpp: takes over a model and settings, and sets up what has to be printed.
//!
//! Upstream updates the previous state in place to keep the steps that are still valid. Here
//! the objects are always new.
use super::region::{
    collect_printing_filaments, existing_filament, feature_filaments, object_config_from_model_object, sort_dedup,
    volume_filaments,
};
use super::regions::RegionInput;
use super::{Print, PrintInstance, PrintObject, PrintObjectRegions, PrintSettings, Result, Shared};
use crate::slicing::SlicingParameters;
use orca_config::enums::ConfigEnum;
use orca_config::enums::{ExtruderType, FilamentMapMode, NozzleVolumeType, SeamScarfType, TimelapseType};
use orca_config::keys::EXTRUDER_RETRACT_KEYS;
use orca_config::mixer::{expand_mixed_filaments, parse_mixed_components};
use orca_config::option::get_at;
use orca_config::static_config::{PrintObjectConfig, StaticConfig};
use orca_config::variants::{
    Columns, FILAMENT, FilamentVariantUse, MACHINE, PROCESS, compute_filament_override_value,
    effective_physical_extruder_map,
};
use orca_config::{ConfigError, DynamicConfig, Value};
use orca_geometry::{EPSILON, Point, Scale, Transformation, rotation_diff_z, rotation_z};
use orca_model::custom_gcode::Type;
use orca_model::{Model, ModelObject};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Config<T> = std::result::Result<T, ConfigError>;

/// Column by column, as `transform3d_lower`.
fn compare_transforms(a: &Transformation, b: &Transformation) -> Ordering {
    (0..4)
        .flat_map(|column| (0..3).map(move |row| (row, column)))
        .map(|(row, column)| a.matrix[row][column].partial_cmp(&b.matrix[row][column]).unwrap_or(Ordering::Equal))
        .find(|o| o.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// Groups the instances that differ in their place on the plate only.
fn group_instances(object: &ModelObject, settings: &PrintSettings) -> Vec<(Transformation, Vec<PrintInstance>)> {
    let mut groups: Vec<(Transformation, Vec<PrintInstance>)> = vec![];
    let mut separate = 0;
    for (i, instance) in object.instances.iter().enumerate().filter(|(_, i)| i.is_printable(object)) {
        let mut trafo = instance.transform.with_shrinkage_compensation(settings.shrinkage_compensation);
        let [x, y, mut z] = trafo.offset();
        if settings.config.belt_printer {
            // Each copy lies at another height of the belt and needs layers of its own.
            separate += 1;
            z += 1e-10 * f64::from(separate);
        }
        trafo.set_offset([0., 0., z]);
        let print_instance =
            PrintInstance { instance: i, shift: Point::new(settings.scale.scaled(x), settings.scale.scaled(y)) };
        match groups.binary_search_by(|(t, _)| compare_transforms(t, &trafo)) {
            Ok(at) => groups[at].1.push(print_instance),
            Err(at) => groups.insert(at, (trafo, vec![print_instance])),
        }
    }
    groups
}

impl PrintObject {
    fn new(
        model: Arc<ModelObject>,
        trafo: Transformation,
        mut instances: Vec<PrintInstance>,
        config: PrintObjectConfig,
        scale: Scale,
    ) -> Self {
        // The first instance of the model object gives the bounding box, turned to fit this one.
        let mut bbox = model.raw_bounding_box().unwrap_or_default();
        let mut center = bbox.center();
        let angles = |i: usize| model.instances[i].transform.decompose().map_or([0.; 3], |d| d.angles());
        let turn = rotation_diff_z(angles(0), angles(instances[0].instance));
        if turn.abs() > EPSILON {
            let turn = rotation_z(turn);
            bbox = bbox.transformed(turn);
            center = turn.transform_point(center);
        }
        let center_offset = Point::new(scale.scaled(center[0]), scale.scaled(center[1]));
        for instance in &mut instances {
            instance.shift += center_offset;
        }
        let max_z = model.instance_bounding_box(&model.instances[0], false).max[2];
        Self {
            config,
            trafo,
            belt_trafo: None,
            belt_global_z: 0.,
            belt_prologue: vec![],
            instances,
            center_offset,
            size: bbox.size().map(|v| (v * (1. / scale.factor())) as i64),
            max_z: scale.scaled(max_z),
            regions: Arc::default(),
            slicing: SlicingParameters::default(),
            layers: Shared::default(),
            support_layers: Shared::default(),
            shared: None,
            first_layer_slices: vec![],
            first_layer_groups: vec![],
            separated_body_bboxes: vec![],
            warnings: vec![],
            model,
        }
    }
}

impl PrintSettings {
    pub fn belt(&self) -> orca_slices::belt::BeltConfig {
        use orca_config::enums::BeltRotationAxis;
        use orca_geometry::Axis;
        let c = &self.config;
        let max = |i: usize| c.printable_area.iter().map(|p| p[i]).reduce(f64::max).unwrap_or_default();
        orca_slices::belt::BeltConfig {
            enabled: c.belt_printer,
            infinite_y: c.belt_printer_infinite_y,
            axis: match c.belt_slice_rotation {
                BeltRotationAxis::None => None,
                BeltRotationAxis::X => Some(Axis::X),
                BeltRotationAxis::Y => Some(Axis::Y),
                BeltRotationAxis::Z => Some(Axis::Z),
            },
            angle_deg: c.belt_slice_rotation_angle,
            frame_tilt_deg: c.belt_frame_tilt_decouple.then_some(c.belt_frame_tilt_angle),
            remap: [c.gcode_remap_x, c.gcode_remap_y, c.gcode_remap_z].map(|r| r as u8),
            printable_max: [max(0), max(1), c.printable_height],
        }
    }

    pub fn has_wipe_tower(&self) -> bool {
        let c = &self.config;
        if c.belt_printer || !c.enable_prime_tower {
            return false;
        }
        c.enable_wrapping_detection && c.wrapping_exclude_area.len() > 2
            || c.timelapse_type == TimelapseType::Smooth
            || !c.spiral_mode && c.filament_diameter.len() > 1
    }

    /// Appends the filaments of support and its interface. True when one of them is that of the object.
    fn support_filaments(config: &PrintObjectConfig, count: usize, out: &mut Vec<u32>) -> bool {
        let mut current = false;
        for filament in [config.support_filament, config.support_interface_filament] {
            if filament == 0 {
                current = true;
            } else {
                out.push(existing_filament(filament, count));
            }
        }
        current
    }

    fn wipe_tower_filament(&self, out: &mut Vec<u32>) {
        if self.has_wipe_tower() && self.config.wipe_tower_filament != 0 && out.len() > 1 {
            out.push(self.config.wipe_tower_filament as u32 - 1);
        }
    }

    pub(super) fn tool_change_filaments(&self, model: &Model, out: &mut Vec<u32>) {
        let count = self.config.filament_colour.len();
        let custom = model.plates_custom_gcodes.get(&self.plate_index).unwrap_or(&model.custom_gcode);
        let changes = custom.gcodes.iter().filter(|g| g.kind == Type::ToolChange);
        out.extend(changes.filter(|g| g.extruder as usize <= count).map(|g| g.extruder.wrapping_sub(1)));
    }

    /// Mixed filaments whose gradient of two components runs over each part alone.
    fn gradient_per_part(&self) -> Vec<bool> {
        let c = &self.config;
        let on = |v: &[u8], i: usize| v.get(i).is_some_and(|&b| b != 0);
        (0..c.filament_is_mixed.len())
            .map(|i| {
                on(&c.filament_is_mixed, i)
                    && parse_mixed_components(c.filament_mixed_components.get(i).map_or("", String::as_str)).len() == 2
                    && on(&c.filament_mixed_gradient, i)
                    && on(&c.filament_mixed_gradient_per_part, i)
            })
            .collect()
    }

    /// The options that change, and the values that filaments override in the printer's options.
    fn changes(&self, new: &DynamicConfig, filament_map: &[i32]) -> Config<(Vec<&'static str>, DynamicConfig)> {
        let machine: Vec<i32> = filament_map.iter().map(|m| m.wrapping_sub(1)).collect();
        let mut overrides = DynamicConfig::default();
        let mut diff = vec![];
        for key in orca_config::static_config::PrintConfig::keys() {
            let (Some(old), Some(theirs)) = (self.config.option(key), new.get(key)) else { continue };
            let filament = EXTRUDER_RETRACT_KEYS.contains(&key).then(|| new.get(&format!("filament_{key}"))).flatten();
            if let Some(filament) = filament {
                if let Some(value) = compute_filament_override_value(key, &old, theirs, filament, new, &machine)? {
                    diff.push(key);
                    overrides.insert(key, value);
                }
            } else if !old.equals(theirs)? {
                if let (true, Value::Floats(a), Value::Floats(b)) =
                    (matches!(key, "wipe_tower_x" | "wipe_tower_y"), &old.value, &theirs.value)
                {
                    // Only the place on the current plate counts.
                    let at = |v: &[f64]| v.get(self.plate_index).map(|x| *x as f32);
                    if at(a) == at(b) {
                        continue;
                    }
                }
                diff.push(key);
            }
        }
        diff.retain(|k| *k != "filament_map_2");
        Ok((diff, overrides))
    }

    /// Drops what the automatic grouping of filaments decides, or what no used filament depends on.
    fn settle_filament_maps(
        &mut self,
        new: &DynamicConfig,
        diff: &mut Vec<&'static str>,
        used: &BTreeSet<u32>,
    ) -> Config<()> {
        if diff.is_empty() || diff.contains(&"filament_map_mode") {
            return Ok(());
        }
        let mode: FilamentMapMode = new.enumeration("filament_map_mode").unwrap_or(self.config.filament_map_mode);
        if (mode as i32) < FilamentMapMode::Manual as i32 {
            for key in ["filament_map", "filament_volume_map", "filament_nozzle_map"] {
                if let Some(at) = diff.iter().position(|k| *k == key) {
                    diff.remove(at);
                    self.config.apply_only(new, &[key])?;
                }
            }
            return Ok(());
        }
        diff.retain(|k| {
            *k != "extruder_ams_count" && !(mode == FilamentMapMode::Manual && *k == "filament_nozzle_map")
        });
        let old_map = &self.config.filament_map;
        let new_map = new.ints("filament_map").unwrap_or_default();
        let same = old_map.len() == new_map.len()
            && old_map.iter().zip(new_map).enumerate().all(|(i, (a, b))| a == b || !used.contains(&(i as u32)));
        if same {
            let machine: Vec<i32> = old_map.iter().map(|m| m.wrapping_sub(1)).collect();
            let mut unchanged = vec!["filament_map"];
            for &key in EXTRUDER_RETRACT_KEYS.iter().filter(|k| diff.contains(k)) {
                if let (Some(old), Some(theirs), Some(filament)) =
                    (self.config.option(key), new.get(key), new.get(&format!("filament_{key}")))
                {
                    let mut value = theirs.clone();
                    value.apply_override(filament, &machine)?;
                    if old.equals(&value)? {
                        unchanged.push(key);
                    }
                }
            }
            diff.retain(|k| !unchanged.contains(k));
        }
        Ok(())
    }

    /// `filament_map_2`: the column of the process settings that each filament prints with.
    fn process_columns(&self, new: &DynamicConfig, map: &[i32], extruders: usize, variants: usize) -> Vec<i32> {
        let mut out: Vec<i32> = map.iter().map(|m| m.wrapping_sub(1)).collect();
        let (Some(types), Some(volumes)) = (new.enums("extruder_type"), new.enums("nozzle_volume_type")) else {
            return out;
        };
        let own = new.ints("filament_volume_map").filter(|v| variants > extruders && v.len() == map.len());
        for (i, column) in out.iter_mut().enumerate() {
            let nozzle = *column as usize;
            let drive = ExtruderType::from_i32(*get_at(types, nozzle));
            let volume = NozzleVolumeType::from_i32(own.map_or_else(|| *get_at(volumes, nozzle), |v| v[i]));
            if let (Some(drive), Some(volume)) = (drive, volume)
                && let Some(at) = new.get_index_for_extruder(map[i], PROCESS, drive, volume, 1)
            {
                *column = at as i32;
            }
        }
        out
    }
}

impl PrintSettings {
    /// `Print::update_filament_maps_to_config`: takes the settings that fit the nozzles of the filaments.
    pub(super) fn update_filament_maps(&mut self, map: Vec<i32>, volumes: Vec<i32>, nozzles: Vec<i32>) -> Config<()> {
        let original = &mut self.original_full_config;
        for (key, value) in
            [("filament_map", &map), ("filament_volume_map", &volumes), ("filament_nozzle_map", &nozzles)]
        {
            original.insert(key, Value::Ints(value.clone()));
        }
        let (different, extruders) = original.support_different_extruders();
        let (total, _) = original.get_extruder_nozzle_volume_count(extruders);
        let expands = extruders > 1 || different || original.has_multi_variant_filament();
        let columns = self.process_columns(&self.original_full_config, &map, extruders, total);
        let mut keys = FILAMENT.keys.to_vec();
        keys.push(FILAMENT.id);
        let mut full = self.original_full_config.clone();
        if expands {
            let columns = Columns { keys: &keys, ..FILAMENT };
            full.update_values_to_printer_extruders_for_multiple_filaments(
                &self.original_full_config,
                columns,
                extruders,
                total,
            )?;
        }
        let mut overrides = DynamicConfig::default();
        for &key in EXTRUDER_RETRACT_KEYS {
            if let (Some(old), Some(theirs), Some(filament)) =
                (self.config.option(key), full.get(key), full.get(&format!("filament_{key}")))
                && let Some(value) = compute_filament_override_value(key, &old, theirs, filament, &full, &columns)?
            {
                overrides.insert(key, value);
            }
        }
        if expands {
            self.config.apply_only(&full, &keys)?;
        }
        self.config.apply(&overrides)?;
        self.filament_overrides.merge(&overrides);
        self.full_config = full;
        self.config.filament_map = map;
        self.config.filament_volume_map = volumes;
        self.config.filament_nozzle_map = nozzles;
        self.config.filament_map_2 = columns;
        Ok(())
    }
}

impl PrintSettings {
    /// `Print::update_to_config_by_nozzle_group_result` when filaments move: each one gets the settings of all kinds
    /// of nozzles that it prints with.
    pub(super) fn update_filament_variants(
        &mut self,
        map: Vec<i32>,
        uses: &BTreeMap<usize, Vec<FilamentVariantUse>>,
    ) -> Config<()> {
        self.original_full_config.insert("filament_map", Value::Ints(map.clone()));
        self.config.filament_map = map;
        let original = &self.original_full_config;
        let (_, extruders) = original.support_different_extruders();
        let (total, _) = original.get_extruder_nozzle_volume_count(extruders);
        let mut keys = FILAMENT.keys.to_vec();
        keys.push(FILAMENT.id);
        let mut full = original.clone();
        let columns = Columns { keys: &keys, ..FILAMENT };
        let machine =
            full.update_filament_config_values_for_multiple_extruders(original, columns, extruders, total, uses)?;
        let mut overrides = DynamicConfig::default();
        for &key in EXTRUDER_RETRACT_KEYS {
            if let (Some(old), Some(theirs), Some(filament)) =
                (self.config.option(key), full.get(key), full.get(&format!("filament_{key}")))
                && let Some(value) = compute_filament_override_value(key, &old, theirs, filament, &full, &machine)?
            {
                overrides.insert(key, value);
            }
        }
        self.config.apply_only(&full, &keys)?;
        self.config.apply(&overrides)?;
        self.filament_overrides.merge(&overrides);
        self.full_config = full;
        Ok(())
    }
}

/// Settings of a new print that depend on each other. Returns the columns of the process
/// settings to use for each nozzle, and the number of nozzles and of their variants.
fn expand_variants(new: &mut DynamicConfig, original: &mut DynamicConfig) -> Config<(Vec<i32>, usize, usize)> {
    let (different, extruders) = new.support_different_extruders();
    let (total, volumes) = new.get_extruder_nozzle_volume_count(extruders);
    let columns = if extruders > 1 || different {
        let printer = new.clone();
        new.update_values_to_printer_extruders(&printer, MACHINE, &volumes, total, None)?;
        let printer = new.clone();
        new.update_values_to_printer_extruders(&printer, PROCESS, &volumes, total, None)?
    } else {
        vec![0]
    };
    *original = new.clone();
    if extruders > 1 || different || new.has_multi_variant_filament() {
        let mut keys = FILAMENT.keys.to_vec();
        // Afterwards each filament has one column again.
        if new.ints(FILAMENT.id).is_some_and(|ids| !ids.is_empty()) {
            keys.push(FILAMENT.id);
        }
        let columns = Columns { keys: &keys, ..FILAMENT };
        new.update_values_to_printer_extruders_for_multiple_filaments(original, columns, extruders, total)?;
    }
    if new.bool("is_imex") == Some(true) {
        let map = effective_physical_extruder_map(new.ints("physical_extruder_map"), extruders as i32);
        new.insert("physical_extruder_map", Value::Ints(map.clone()));
        original.insert("physical_extruder_map", Value::Ints(map));
    }
    Ok((columns, extruders, total))
}

fn normalize_filament_maps(new: &mut DynamicConfig) {
    let filaments = new.floats("filament_diameter").map_or(0, <[f64]>::len);
    let nozzles = new.floats("nozzle_diameter").map_or(1, |v| v.len().max(1)) as i32;
    for key in ["filament_map", "filament_volume_map", "filament_nozzle_map"] {
        if let Some(Value::Ints(map)) = new.get_mut(key).map(|o| &mut o.value) {
            if filaments > 0 {
                map.truncate(filaments);
            }
            if key == "filament_map" {
                map.iter_mut().filter(|n| !(1..=nozzles).contains(n)).for_each(|n| *n = 1);
            }
        }
    }
}

fn has_scarf_seam(model: &Model, new: &DynamicConfig) -> bool {
    let scarf =
        |c: &DynamicConfig| c.enumeration("seam_slope_type").is_some_and(|t: SeamScarfType| t != SeamScarfType::None);
    model.objects.iter().any(|o| {
        scarf(if o.config.has("seam_slope_type") { &o.config } else { new })
            || o.volumes.iter().any(|v| scarf(&v.config))
            || o.layer_config_ranges.iter().any(|(_, c)| scarf(c))
    })
}

/// The filaments of the volumes and height ranges of an object.
fn model_object_filaments(object: &ModelObject, out: &mut Vec<u32>) {
    for volume in &object.volumes {
        out.extend(volume_filaments(object, volume).into_iter().map(|f| f as u32 - 1));
    }
    let ranges = object.layer_config_ranges.iter().filter_map(|(_, c)| c.get("extruder")?.get_int().ok());
    out.extend(ranges.filter(|f| *f > 0).map(|f| f as u32 - 1));
}

impl Print {
    pub fn has_brim(&self) -> bool {
        self.objects.iter().any(PrintObject::has_brim)
    }
    /// BeltPurge.cpp: a belt purge tower requires a managed object in the model.
    pub fn has_belt_purge_tower(&self) -> bool {
        let c = &self.settings.config;
        c.belt_printer
            && c.enable_belt_purge_tower
            && !c.spiral_mode
            && c.filament_diameter.len() > 1
            && self.objects.iter().any(|o| o.config.belt_purge_tower_object)
    }

    pub fn instance_count(&self) -> usize {
        self.objects.iter().map(|o| o.instances.len()).sum()
    }

    /// The filaments of all objects without support, counted from 0.
    pub fn object_filaments(&self) -> Vec<u32> {
        let (count, brim) = (self.settings.config.filament_diameter.len(), self.has_brim());
        let mut out = vec![];
        for object in &self.objects {
            for region in &object.regions.all {
                collect_printing_filaments(count, &region.config, brim, &mut out);
            }
            model_object_filaments(&object.model, &mut out);
        }
        sort_dedup(&mut out);
        out
    }

    /// All filaments that the print uses, counted from 0.
    pub fn filaments(&self, custom_gcode: bool) -> Vec<u32> {
        let mut out = self.object_filaments();
        let count = self.settings.config.filament_diameter.len();
        let mut support = vec![];
        for object in self.objects.iter().filter(|o| o.has_support_material()) {
            if PrintSettings::support_filaments(&object.config, count, &mut support) {
                support.extend(&out);
            }
        }
        // Duplicates count for the wipe tower below.
        sort_dedup(&mut support);
        out.append(&mut support);
        if custom_gcode {
            self.settings.tool_change_filaments(&self.model, &mut out);
        }
        self.settings.wipe_tower_filament(&mut out);
        sort_dedup(&mut out);
        out
    }

    /// Shrinkage is part of the transformations, so it has to be known before the objects.
    /// Filaments that disagree switch the compensation off.
    fn update_shrinkage(&mut self, variants: &[i32]) -> Result<()> {
        let settings = &self.settings;
        let count = settings.config.filament_diameter.len();
        let shrinkage = |f: u32| {
            let at = |v: &[f64]| *get_at(v, f as usize);
            [at(&settings.config.filament_shrink), at(&settings.config.filament_shrinkage_compensation_z)]
        };
        let compensation = |f: u32| {
            let [xy, z] = shrinkage(f).map(|s| 100. / s);
            [xy, xy, z]
        };
        if (1..count as u32).all(|f| shrinkage(f) == shrinkage(0)) {
            self.settings.shrinkage_compensation = compensation(0);
            self.settings.same_shrinkage = true;
            return Ok(());
        }
        let mut used = vec![];
        for object in &self.model.objects {
            if !object.instances.iter().any(|i| i.is_printable(object)) {
                continue;
            }
            let config = object_config_from_model_object(&settings.default_object_config, object, count, variants)?;
            if config.enable_support || config.enforce_support_layers > 0 || config.raft_layers > 0 {
                PrintSettings::support_filaments(&config, count, &mut used);
            }
            let whole = config.interlocking_beam
                || config.mmu_segmented_region_max_width == 0. && config.mmu_segmented_region_interlocking_depth == 0.;
            let parts = || object.volumes.iter().filter(|v| v.is_model_part());
            if whole && parts().all(|v| v.is_mm_painted_everywhere()) {
                // Nothing of the object's own filament is left to see.
                used.extend(parts().flat_map(|v| v.get_extruders_from_multi_material_painting()).map(|f| f as u32));
                continue;
            }
            let input = self.region_input(object, variants);
            let mut add = |c: &_| used.extend(feature_filaments(c).into_iter().map(|f| existing_filament(f, count)));
            for part in parts() {
                let ranges = object.layer_config_ranges.iter().map(|(_, c)| Some(c));
                for range in std::iter::once(None).chain(ranges) {
                    let parent = input.volume_config(&settings.default_region_config, range, part)?;
                    add(&parent);
                    for modifier in
                        object.volumes.iter().filter(|v| v.kind == orca_model::ModelVolumeType::ParameterModifier)
                    {
                        add(&input.volume_config(&parent, None, modifier)?);
                    }
                }
            }
            model_object_filaments(object, &mut used);
        }
        settings.tool_change_filaments(&self.model, &mut used);
        let expand = |used: &[u32]| {
            expand_mixed_filaments(used, &settings.config.filament_is_mixed, &settings.config.filament_mixed_components)
        };
        used = expand(&used);
        settings.wipe_tower_filament(&mut used);
        used = expand(&used);
        let same = used.first().filter(|&&first| used.iter().all(|&f| shrinkage(f) == shrinkage(first)));
        let value = same.map_or([1.; 3], |&f| compensation(f));
        self.settings.same_shrinkage = same.is_some();
        self.settings.shrinkage_compensation = value;
        Ok(())
    }

    fn region_input<'a>(&'a self, object: &'a ModelObject, variants: &'a [i32]) -> RegionInput<'a> {
        RegionInput {
            model: &self.model,
            object,
            settings: &self.settings,
            variants,
            trafo: Transformation::default(),
            xy_contour_compensation: 0.,
            painting_filaments: &[],
            fuzzy_skin_painted: false,
            gradient_per_part: &[],
        }
    }

    fn update_objects(&mut self, variants: &[i32]) -> Result<()> {
        let settings = &self.settings;
        let count = settings.config.filament_diameter.len();
        let gradient_per_part = settings.gradient_per_part();
        let mut objects: Vec<PrintObject> = vec![];
        for object in &self.model.objects {
            let groups = group_instances(object, settings);
            if groups.is_empty() {
                continue;
            }
            let config = object_config_from_model_object(&settings.default_object_config, object, count, variants)?;
            let painted = object.volumes.iter().any(|v| !v.mmu_segmentation_facets.is_empty());
            let painting_filaments: Vec<u32> = if painted && count > 1 {
                (1..=32u8)
                    .filter(|&s| object.volumes.iter().any(|v| v.mmu_segmentation_facets.uses_state(s)))
                    .map(u32::from)
                    .collect()
            } else {
                vec![]
            };
            let regions: Arc<PrintObjectRegions> = Arc::new(
                RegionInput {
                    trafo: groups[0].0,
                    xy_contour_compensation: if painted { 0. } else { config.xy_contour_compensation as f32 },
                    painting_filaments: &painting_filaments,
                    fuzzy_skin_painted: object.volumes.iter().any(|v| !v.fuzzy_skin_facets.is_empty()),
                    gradient_per_part: &gradient_per_part,
                    ..self.region_input(object, variants)
                }
                .generate()?,
            );
            let model = Arc::new(object.clone());
            objects.extend(groups.into_iter().map(|(trafo, instances)| {
                let mut object = PrintObject::new(model.clone(), trafo, instances, config.clone(), settings.scale);
                object.regions = regions.clone();
                object
            }));
        }
        self.objects = objects;
        Ok(())
    }

    fn update_slicing_parameters(&mut self) {
        let (count, brim) = (self.settings.config.filament_diameter.len(), self.has_brim());
        for object in &mut self.objects {
            let mut height = object.model.min_max_z().map_or(0., |[_, max]| max);
            let floor = self.settings.config.belt_printer.then(|| {
                let mut bounds = orca_geometry::BoundingBoxf3::default();
                let centered = object.trafo_centered(self.settings.scale);
                for v in object.model.volumes.iter().filter(|v| v.is_model_part()) {
                    let t = centered.compose(v.transform);
                    for p in v.mesh.vertices() {
                        bounds.merge(t.transform_point(p.map(f64::from)));
                    }
                }
                let z = self.settings.shrinkage_compensation[2];
                let (h, floor) = self.settings.belt().compute_belt_height_and_floor(bounds, height * z);
                height = h / z;
                floor
            });
            let filaments = object.object_filaments(count, brim);
            object.slicing = SlicingParameters::from_config(
                &self.settings.config,
                &object.config,
                height,
                &filaments,
                self.settings.shrinkage_compensation,
            );
            if let Some(f) = floor {
                use crate::slicing::BeltAxis;
                object.slicing.belt_floor_shear_factor = f.shear_factor;
                object.slicing.belt_floor_from_axis = if f.from_axis == 0 { BeltAxis::X } else { BeltAxis::Y };
                object.slicing.belt_floor_z_shift = f.z_shift;
            }
            self.settings.support_used |= object.config.enable_support;
        }
    }

    pub fn apply(&mut self, model: Model, mut new: DynamicConfig) -> Result<()> {
        for key in ["print_settings_id", "filament_settings_id", "printer_settings_id"] {
            new.get_or_create(key);
        }
        let used = self.filaments(true);
        let mut used_set: BTreeSet<u32> = used.iter().copied().collect();
        if let (Some(mixed), Some(components)) =
            (new.bools("filament_is_mixed"), new.strings("filament_mixed_components"))
        {
            used_set.extend(expand_mixed_filaments(&used, mixed, components));
        }
        new.normalize_fdm_1();
        // The objects are still those of the previous model. A second pass below uses the new ones.
        let mut unnormalized = new.clone();
        let changed = new.normalize_fdm_2(self.instance_count() as i32, used.len() as i32);
        if new.bool("belt_printer") == Some(true)
            && let Some(axis) = new.enumeration::<orca_config::enums::BeltRotationAxis>("belt_slice_rotation")
            && let Some(angle) = new.float("belt_slice_rotation_angle")
        {
            use orca_config::enums::BeltRotationAxis::{X, Y};
            for (key, a) in [("build_plate_tilt_x", X), ("build_plate_tilt_y", Y)] {
                new.insert(key, Value::Float(if axis == a { angle.abs() } else { 0. }));
            }
        }
        self.settings.support_used = new.bool("enable_support") == Some(true);
        if has_scarf_seam(&model, &new) {
            new.insert("has_scarf_joint_seam", Value::Bool(true));
        }
        normalize_filament_maps(&mut new);
        let mut original = DynamicConfig::default();
        let (variants, extruders, total) = expand_variants(&mut new, &mut original)?;
        let map = new.ints("filament_map").unwrap_or_default().to_vec();

        let settings = &mut self.settings;
        let (mut diff, overrides) = settings.changes(&new, &map)?;
        settings.settle_filament_maps(&new, &mut diff, &used_set)?;
        settings.config.filament_map_2 = settings.process_columns(&new, &map, extruders, total);
        settings.config.apply_only(&new, &diff)?;
        settings.config.apply(&overrides)?;
        settings.filament_overrides = overrides;
        settings.nozzle_groups = None;
        let diff = settings.default_object_config.diff(&new)?;
        settings.default_object_config.apply_only(&new, &diff)?;
        let diff = settings.default_region_config.diff(&new)?;
        settings.default_region_config.apply_only(&new, &diff)?;

        self.model = model;
        self.update_shrinkage(&variants)?;
        self.update_objects(&variants)?;

        let used = self.filaments(true).len();
        let mut again = unnormalized.normalize_fdm_2(self.instance_count() as i32, used as i32);
        again.extend(changed);
        let differs = |key: &str| match (new.get(key), unnormalized.get(key)) {
            (Some(a), Some(b)) => a.equals(b).map(|same| !same),
            _ => Ok(false),
        };
        let mut late = vec![];
        for key in again {
            if differs(key)? {
                late.push(key);
            }
        }
        let settings = &mut self.settings;
        new.apply_only(&unnormalized, late.iter().copied(), false)?;
        original.apply_only(&new, late.iter().copied(), true)?;
        settings.config.apply_only(&new, &late)?;
        settings.default_object_config.apply_only(&new, &late)?;
        settings.default_region_config.apply_only(&new, &late)?;
        settings.full_config = new;
        settings.original_full_config = original;
        self.update_slicing_parameters();
        Ok(())
    }
}
