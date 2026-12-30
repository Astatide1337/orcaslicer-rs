//! Reads and writes the published settings in the metadata of a 3MF
//! (`Plater::load_files` and `Plater::export_published_3mf`).
use super::*;
use crate::Result;
use orca_config::SubstitutionContext;
use orca_model::Model;
use serde_json::{Value as Json, json};

const FLAG: &str = "orca_published";
const KEYS: &str = "orca_published_keys";
const MATERIALS: &str = "orca_published_material_keys";
const CONFIG: &str = "orca_published_config";
const LAYOUT: &str = "orca_published_extruder_layout";
type Metadata = BTreeMap<String, String>;

fn strings(j: &Json) -> Vec<String> {
    j.as_array().into_iter().flatten().filter_map(|k| Some(k.as_str()?.to_owned())).collect()
}
fn material(j: &Json) -> Material {
    let text = |j: &Json| j.as_str().unwrap_or_default().to_owned();
    let m = &j["material"];
    Material {
        filament_type: text(&m["filament_type"]),
        filament_vendor: text(&m["filament_vendor"]),
        filament_id: text(&m["filament_id"]),
        setting_id: text(&m["setting_id"]),
        preset_name: text(&m["name"]),
        slot: j["slot"].as_u64().map(|s| s as usize),
        keys: strings(&j["keys"]),
        full: j["full"] == true,
        full_keys: strings(&j["full_keys"]),
        publish_type: j["publish_type"] == true,
        required_type: text(&j["type"]),
        publish_color: j["publish_color"] == true,
        color: text(&j["color"]),
        mixed_placeholder: false,
    }
}
fn layout(j: &Json, ids: &str, variants: &str) -> Option<ExtruderLayout> {
    Some(ExtruderLayout {
        extruder_ids: serde_json::from_value(j.get(ids)?.clone()).ok()?,
        variants: serde_json::from_value(j.get(variants)?.clone()).ok()?,
    })
}

/// The author's selection and values, or `None` for a normal project. What cannot be read is left
/// out. Without values only the geometry can be imported.
pub fn read(metadata: &Metadata, ctx: &mut SubstitutionContext) -> Option<(Published, DynamicConfig)> {
    metadata.get(FLAG).filter(|v| *v == "1")?;
    let json = |key: &str| metadata.get(key).and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Json::Null);
    let layouts = json(LAYOUT);
    let printer_layout = layout(&layouts, "extruder_ids", "variants");
    // The second layout follows the first, so a damaged first one hides it.
    let print_layout = printer_layout.as_ref().and_then(|_| layout(&layouts, "print_extruder_ids", "print_variants"));
    let published = Published {
        keys: strings(&json(KEYS)),
        materials: json(MATERIALS).as_array().into_iter().flatten().filter(|m| m.is_object()).map(material).collect(),
        printer_layout: printer_layout.unwrap_or_default(),
        print_layout: print_layout.unwrap_or_default(),
    };
    let mut config = DynamicConfig::default();
    if let Some(text) = metadata.get(CONFIG) {
        // A damaged value ends the reading, and those before it stay.
        let _ = config.load_ini(text, ctx);
    }
    Some((published, config))
}

/// A saved copy of an imported project is a normal one.
pub fn strip(metadata: &mut Metadata) {
    for key in [FLAG, KEYS, MATERIALS, CONFIG, LAYOUT] {
        metadata.remove(key);
    }
}

/// Adds the selected values of `full` (`full_config_secure`). Returns what could not be published.
pub fn write(
    metadata: &mut Metadata,
    full: &DynamicConfig,
    keys: &[String],
    mut materials: Vec<Material>,
) -> Result<Vec<MissingVariant>> {
    let notices = normalize_materials(&mut materials, full);
    let entries: Vec<_> = materials
        .iter()
        .map(|m| {
            json!({
                "material": {"filament_type": m.filament_type, "filament_vendor": m.filament_vendor,
                    "filament_id": m.filament_id, "setting_id": m.setting_id, "name": m.preset_name},
                "slot": m.slot.map_or(-1, |s| s as i64), "keys": m.keys, "full": m.full, "full_keys": m.full_keys,
                "publish_type": m.publish_type, "type": m.required_type,
                "publish_color": m.publish_color, "color": m.color,
            })
        })
        .collect();
    let mut values = String::new();
    for (key, option) in filter_config(full, keys, &materials).iter() {
        let value = option.serialize()?;
        // A line break would end the value early and spoil the rest.
        if !value.contains('\n') {
            values += &format!("{key} = {value}\n");
        }
    }
    strip(metadata);
    metadata.insert(FLAG.into(), "1".into());
    metadata.insert(KEYS.into(), json!(keys).to_string());
    metadata.insert(MATERIALS.into(), json!(entries).to_string());
    metadata.insert(CONFIG.into(), values);
    if let (Some(ids), Some(variants), Some(print_ids), Some(print_variants)) = (
        full.ints("printer_extruder_id"),
        full.strings("printer_extruder_variant"),
        full.ints("print_extruder_id"),
        full.strings("print_extruder_variant"),
    ) {
        let layouts = json!({"extruder_ids": ids, "variants": variants, "print_extruder_ids": print_ids,
            "print_variants": print_variants});
        metadata.insert(LAYOUT.into(), layouts.to_string());
    }
    Ok(notices)
}

/// `remap_model_filament_slots`: follows filaments that moved during the import.
pub fn remap_filaments(model: &mut Model, moves: &BTreeMap<usize, usize>) {
    remap_objects(&mut model.objects, moves);
}

pub fn remap_objects(objects: &mut [orca_model::ModelObject], moves: &BTreeMap<usize, usize>) {
    if moves.is_empty() {
        return;
    }
    let mut states: [u8; 33] = std::array::from_fn(|i| i as u8);
    for (from, to) in moves {
        if let Some(state) = states.get_mut(from + 1) {
            *state = (to + 1) as u8;
        }
    }
    let extruder = |c: &mut DynamicConfig| {
        let old = c.int("extruder").and_then(|e| usize::try_from(e - 1).ok());
        if let Some(to) = old.and_then(|slot| moves.get(&slot)) {
            c.insert("extruder", Value::Int(*to as i32 + 1));
        }
    };
    for object in objects {
        extruder(&mut object.config);
        for range in object.layer_config_ranges.configs_mut() {
            extruder(range);
        }
        for v in &mut object.volumes {
            extruder(&mut v.config);
            v.mmu_segmentation_facets.remap_states(&v.mesh, &states);
        }
    }
}
