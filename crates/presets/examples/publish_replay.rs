//! The Rust side of `oracle/publish/main.cpp`.
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule,
    variants::{MACHINE, PROCESS},
};
use orca_presets::{Kind, Preset, PresetBundle, Result, normalize, publish::*};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};

fn dump(c: &DynamicConfig) -> Result<Json> {
    c.iter().map(|(k, o)| Ok((k.to_owned(), json!(o.serialize()?)))).collect()
}
fn diff(before: &Json, after: &Json) -> Result<Json> {
    let (old, new) = (before.as_object().ok_or("before")?, after.as_object().ok_or("after")?);
    let changed = new.iter().filter(|(k, v)| old.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone()));
    let gone = old.keys().filter(|k| !new.contains_key(*k)).map(|k| (k.clone(), Json::Null));
    Ok(changed.chain(gone).collect())
}
fn list(j: &Json) -> Result<Vec<String>> {
    Ok(serde_json::from_value(j.clone())?)
}
fn text(j: &Json) -> String {
    j.as_str().unwrap_or_default().to_owned()
}
fn set(c: &mut DynamicConfig, j: &Json) -> Result<()> {
    for (k, v) in j.as_object().ok_or("config")? {
        c.set_deserialize(k, v.as_str().ok_or("value")?, &mut SubstitutionContext::new(SubstitutionRule::Disable))?;
    }
    Ok(())
}
fn import(j: &Json) -> Result<Json> {
    let mut b = PresetBundle::default();
    let mut hidden = BTreeSet::new();
    let mut source = DynamicConfig::default();
    for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
        source.merge(&kind.defaults());
    }
    let mut add = |kind: Kind, p: &Json| -> Result<()> {
        let mut config = kind.defaults();
        set(&mut config, &p["config"])?;
        let name = text(&p["name"]);
        if p["visible"] == false {
            hidden.insert(name.clone());
        }
        let preset = Preset {
            name: name.clone(),
            kind,
            vendor: None,
            alias: text(&p["alias"]),
            renamed_from: vec![],
            filament_id: text(&p["filament_id"]),
            setting_id: text(&p["setting_id"]),
            description: String::new(),
            version: String::new(),
            config,
            excluded_from: BTreeSet::new(),
        };
        b.collection_mut(kind).presets.insert(name, preset);
        Ok(())
    };
    add(Kind::Machine, &j["printer"])?;
    add(Kind::Process, &j["process"])?;
    for p in j["filaments"].as_array().ok_or("filaments")? {
        add(Kind::Filament, p)?;
    }
    for (kind, name, edits) in [
        (Kind::Machine, &j["printer"]["name"], &j["printer"]["edits"]),
        (Kind::Process, &j["process"]["name"], &j["process"]["edits"]),
        (Kind::Filament, &j["selected"], &j["edits"]),
    ] {
        let all = b.collection_mut(kind);
        all.select(&text(name), true)?;
        set(&mut all.edited.as_mut().ok_or("selected")?.config, edits)?;
    }
    b.filament_names = list(&j["slots"])?;
    set(&mut b.project_config, &j["project"])?;
    set(&mut source, &j["config"])?;
    normalize(&mut source)?;
    set(&mut source, &j["config"])?;
    let layout = |j: &Json| -> Result<ExtruderLayout> {
        Ok(ExtruderLayout { extruder_ids: serde_json::from_value(j[0].clone())?, variants: list(&j[1])? })
    };
    let mut published = Published {
        keys: list(&j["keys"])?,
        materials: vec![],
        printer_layout: layout(&j["printer_layout"])?,
        print_layout: layout(&j["print_layout"])?,
    };
    for m in j["materials"].as_array().ok_or("materials")? {
        published.materials.push(Material {
            filament_type: text(&m["type"]),
            filament_vendor: text(&m["vendor"]),
            filament_id: text(&m["filament_id"]),
            setting_id: text(&m["setting_id"]),
            preset_name: text(&m["name"]),
            required_type: text(&m["required_type"]),
            publish_type: m["publish_type"] == true,
            color: text(&m["color"]),
            publish_color: m["publish_color"] == true,
            ..material(m)?
        });
    }
    let edited = |b: &PresetBundle, kind| dump(&b.collection(kind).selected()?.config);
    let mut before = BTreeMap::new();
    for (name, p) in &b.filaments.presets {
        before.insert(name.clone(), dump(&p.config)?);
    }
    let (printer, process) = (edited(&b, Kind::Machine)?, edited(&b, Kind::Process)?);
    let mut out = json!({});
    if j["full"] == true {
        out["before"] =
            json!([printer, process, edited(&b, Kind::Filament)?, dump(&b.project_config)?, dump(&source)?]);
    }
    let Ok(applied) = b.apply_published(&source, &published, &|p| !hidden.contains(&p.name)) else {
        out["error"] = json!(true);
        return Ok(out);
    };
    let defaults = dump(&Kind::Filament.defaults())?;
    let old = |name: &str| before.get(name).unwrap_or(&defaults);
    let mut filaments = json!({});
    for (name, p) in &b.filaments.presets {
        filaments[name] = json!([
            diff(old(name), &dump(&p.config)?)?,
            p.alias,
            p.filament_id,
            p.setting_id,
            b.filaments.is_embedded(name)
        ]);
    }
    let selected = b.filaments.selected()?;
    let slots: Vec<_> =
        applied.materials.iter().map(|m| json!([m.slot.map_or(-1, |s| s as i64), m.mixed_placeholder])).collect();
    let parts = json!({"skipped": applied.skipped, "replacements": applied.replacements,
        "relocations": applied.relocations.into_iter().collect::<Vec<_>>(), "materials": slots,
        "slots": b.filament_names, "project": dump(&b.project_config)?,
        "printer": diff(&printer, &edited(&b, Kind::Machine)?)?, "process": diff(&process, &edited(&b, Kind::Process)?)?,
        "selected": selected.name, "edited": diff(old(&selected.name), &dump(&selected.config)?)?, "filaments": filaments});
    out.as_object_mut().ok_or("answer")?.extend(parts.as_object().ok_or("parts")?.clone());
    Ok(out)
}
fn material(m: &Json) -> Result<Material> {
    Ok(Material {
        slot: m["slot"].as_u64().map(|s| s as usize),
        keys: list(&m["keys"])?,
        full: m["full"] == true,
        full_keys: list(&m["full_keys"])?,
        ..Default::default()
    })
}
pub fn answer(j: &Json) -> Result<Json> {
    if j.get("slots").is_some() {
        return import(j);
    }
    let mut c = DynamicConfig::default();
    set(&mut c, &j["config"])?;
    let mut materials = vec![];
    for m in j["materials"].as_array().ok_or("materials")? {
        materials.push(material(m)?);
    }
    let keys = list(&j["keys"])?;
    let raw = dump(&filter_config(&c, &keys, &materials))?;
    let notices: Vec<_> = normalize_materials(&mut materials, &c).iter().map(ToString::to_string).collect();
    let columns: Vec<_> = (0..6)
        .map(|slot| {
            let r = resolved_column(&c, slot);
            let all = filament_columns(&c, slot);
            let bowden = match_variant(&c, Some(slot), "Bowden High Flow");
            json!([all, r.column, r.exact, r.required_variant, r.used_variant, bowden, all.get(1)])
        })
        .collect();
    let author =
        ExtruderLayout { extruder_ids: serde_json::from_value(j["ids"].clone())?, variants: list(&j["variants"])? };
    let extruders: Vec<_> = (0..6)
        .map(|i| [MACHINE, PROCESS].map(|t| resolve_extruder(&author, i, &c, &c, &c, t).map_or(-1, |i| i as i64)))
        .collect();
    let names: Vec<_> = list(&j["names"])?
        .iter()
        .map(|s| {
            let index = key_index(s).map_or(-1, |i| i as i64);
            json!([normalize_filament_type(s), material_base_name(s), base_key(s), index])
        })
        .collect();
    let filtered = dump(&filter_config(&c, &keys, &materials))?;
    let direct = match_variant(&c, None, "Direct Drive High Flow");
    make_universal(&mut c);
    let normalized: Vec<_> = materials.into_iter().map(|m| m.keys).collect();
    Ok(json!({"raw": raw, "notices": notices, "normalized": normalized, "filtered": filtered, "columns": columns,
                "match": direct, "extruders": extruders, "names": names, "universal": dump(&c)?}))
}
fn main() -> Result<()> {
    for line in std::io::stdin().lines() {
        println!("{}", answer(&serde_json::from_str(&line?)?)?);
    }
    let sorted = |keys: &[&'static str]| keys.iter().copied().collect::<BTreeSet<_>>();
    println!(
        "{}",
        json!({"structural": sorted(STRUCTURAL_KEYS), "mixed": sorted(MIXED_KEYS), "retraction": RETRACTION_OPTIONS,
            "z_hop": Z_HOP_OPTIONS})
    );
    Ok(())
}
