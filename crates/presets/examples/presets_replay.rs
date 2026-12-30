#[path = "support/physical.rs"]
mod physical;
use orca_config::{DynamicConfig, Value};
use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_presets::{Kind, PresetBundle, Result};
use orca_project::{EmbeddedPreset, PresetKind};
use std::{collections::BTreeMap, io::Write, path::Path};
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[2])?);
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    if a.len() == 3 {
        let path = Path::new(&a[1]).join("OrcaSlicer.conf");
        return orca_presets::AppConfig::load(&path)?.save(&path);
    }
    if a.len() == 4 {
        if a[3] == "physical" {
            return physical::replay(Path::new(&a[1]), std::io::stdin().lock(), out);
        }
        let path = Path::new(&a[3]);
        let mut bundle = PresetBundle::default();
        let user = Path::new(&a[1]).join("user/default");
        if a[3] == "installed" {
            let errors = bundle.load_user_folder(&user, &mut ctx)?;
            if !errors.is_empty() {
                return Err(errors.join("\n").into());
            }
            if std::env::var_os("COMPLETE_FILES").is_some() {
                bundle.save_completed()?;
            }
            for p in bundle.filaments.ordered() {
                let values: BTreeMap<_, _> = p.config.iter().map(|(k, v)| (k, exact(v))).collect();
                writeln!(out, "{}", serde_json::json!([p.name, values]))?;
            }
            return Ok(());
        }
        if let Ok(answers) = std::env::var("IMPORT_ANSWERS") {
            use orca_presets::{Imported, Overwrite::*};
            bundle.load_user_folder(&user, &mut ctx)?;
            let mut answers = answers.bytes().cycle();
            let mut answer = |name: &str| {
                writeln!(out, "{name}").ok()?;
                Some([No, Yes, NoToAll, YesToAll][usize::from(answers.next()? - b'0')])
            };
            let done = bundle.import_files(&[path.to_owned()], Some(&user), &mut answer, &mut ctx)?;
            let Imported::Done { presets, .. } = done else { unreachable!() };
            writeln!(out, "{}", presets.len())?;
            return Ok(());
        }
        if std::env::var_os("INSTALL_PRESETS").is_some() {
            bundle.install_presets(path, &user, &mut ctx)?;
            return Ok(());
        }
        if a[3].ends_with(".gcode") {
            let c = bundle.config_from_gcode(&std::fs::read(path)?, &mut ctx)?;
            let values: BTreeMap<_, _> = c.iter().map(|(k, v)| (k, exact(v))).collect();
            serde_json::to_writer(&mut out, &values)?;
            return Ok(());
        }
        if a[3].contains("interchange.") {
            let dir = path.parent().ok_or("missing folder")?;
            let presets = [
                (Kind::Machine, "Mine", r#"{"name":"Mine","version":"2.5.5"}"#),
                (
                    Kind::Filament,
                    "Sample @Acme",
                    r#"{"name":"Sample","version":"2.5.5","filament_cost":["17.25"],"filament_type":["PETG"]}"#,
                ),
            ];
            for (kind, name, data) in presets {
                let coll = bundle.collection_mut(kind);
                coll.edited = Some(coll.parse_user(kind, data.as_bytes(), &mut ctx)?);
                coll.save_as(&dir.join(kind.name()), name, "2.5.5", true)?;
            }
            let exports = orca_presets::Exports::new(&bundle, |_| true);
            let names = |name: &str| [name.to_owned()].into();
            let written = match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
                "json" => {
                    // What the archives hold, on its own.
                    std::fs::copy(dir.join("filament/Sample @Acme.json"), path)?;
                    return Ok(());
                }
                "zip" => exports.zip(&bundle, dir, Kind::Filament, &names("Sample"), path),
                "orca_printer" => exports.printer_bundles(&bundle, dir, &names("Mine"), dir, true, "1"),
                _ => exports.filament_bundles(&bundle, dir, &names("Sample"), dir, "1"),
            };
            written.map_err(orca_presets::Failure::text)?;
            for name in ["Mine.orca_printer", "Sample.orca_filament"] {
                if dir.join(name).exists() {
                    std::fs::rename(dir.join(name), path)?;
                }
            }
            return Ok(());
        }
        if a[3].ends_with("returned.json") {
            let p = bundle.filaments.parse_user(Kind::Filament, &std::fs::read(path)?, &mut ctx)?;
            write!(
                out,
                "{}",
                serde_json::json!([
                    p.config.get("filament_cost").unwrap().serialize()?,
                    p.config.get("filament_type").unwrap().serialize()?
                ])
            )?;
            return Ok(());
        }
        let mut c = orca_config::DynamicConfig::default();
        write!(out, "{}", if c.load_json_file(Path::new(&a[3]), &mut ctx, true).is_ok() { "ok" } else { "error" })?;
        return Ok(());
    }
    if let Some(dir) = std::env::var_os("GENERATE_OPC") {
        for id in &a[4..] {
            PresetBundle::generate_vendor_cache(Path::new(&a[3]), id, Path::new(&dir))?;
        }
    }
    let mut b = PresetBundle::load_vendors(Path::new(&a[3]), &a[4..], &mut ctx)?;
    if !b.failed_vendors.is_empty() {
        return Err(format!("{:?}", b.failed_vendors).into());
    }
    for (id, v) in &b.vendors {
        let models: BTreeMap<_, _> = v
            .models
            .iter()
            .map(|(k, m)| {
                (
                    k,
                    serde_json::json!([
                        m.name,
                        m.model_id,
                        m.sla,
                        m.family,
                        m.variants,
                        m.default_materials,
                        m.unsupported_beds,
                        m.bed_model,
                        m.bed_texture,
                        m.image_bed_type,
                        m.bottom_texture_end_name,
                        m.use_double_extruder_default_texture,
                        m.bottom_texture_rect,
                        m.bottom_texture_rect_longer,
                        m.middle_texture_rect,
                        m.hotend_model
                    ]),
                )
            })
            .collect();
        writeln!(out, "{}", serde_json::json!([id, v.name, v.version, v.config_update_url, models]))?;
    }
    for k in Kind::ALL {
        for p in b.collection(k).ordered() {
            let c: BTreeMap<_, _> = p.config.iter().map(|(k, v)| (k, exact(v))).collect();
            serde_json::to_writer(
                &mut out,
                &(k.name(), &p.name, &p.alias, &p.renamed_from, &p.filament_id, &p.setting_id, c),
            )?;
            writeln!(out)?;
        }
    }
    let home = Path::new(&a[1]);
    for line in std::io::stdin().lines() {
        let req: serde_json::Value = serde_json::from_str(&line?)?;
        let s = |i: usize| req[i].as_str().unwrap();
        b.printers.select(s(0), true)?;
        b.filaments.select(s(1), true)?;
        b.prints.select(s(2), true)?;
        b.filament_names = vec![s(1).into()];
        if let Some(extra) = req[5].as_array() {
            b.filament_names.extend(extra.iter().map(|n| n.as_str().unwrap().to_string()));
        }
        b.prints
            .edited
            .as_mut()
            .unwrap()
            .config
            .insert("wall_loops", orca_config::Value::Int(req[3].as_i64().unwrap() as i32));
        let p = b.printers.selected()?;
        let f = b.filaments.selected()?;
        let process = b.prints.selected()?;
        let mut cond = f.clone();
        for (k, expr) in [
            ("compatible_printers", "num_extruders > 1 or nozzle_diameter[0] == 0.4"),
            ("compatible_prints", "wall_loops > 5"),
        ] {
            cond.config.insert(k, orca_config::Value::Strings(vec![]));
            cond.config.insert(&format!("{k}_condition"), orca_config::Value::String(expr.into()));
        }
        writeln!(out, "{}", serde_json::json!([cond.compatible_with(p), cond.compatible_with(process)]))?;
        writeln!(
            out,
            "{}",
            serde_json::json!([
                b.prints.dirty_options(),
                process.compatible_with(p),
                f.compatible_with(p),
                f.compatible_with(process)
            ])
        )?;
        for c in [b.full_config(true)?, b.full_config_secure()?] {
            let values: BTreeMap<_, _> = c.iter().map(|(k, v)| (k, exact(v))).collect();
            serde_json::to_writer(&mut out, &values)?;
            writeln!(out)?;
        }
        if req[4].is_string() {
            let name = s(4);
            let mut app = orca_presets::AppConfig::default();
            app.settings["app"]["slicer_uuid"] = serde_json::json!("00112233-4455-4677-8899-000011112222");
            b.export_selections(&mut app)?;
            writeln!(out, "{}", serde_json::json!(app.encode(false)?))?;
            let version = &b.vendors[process.vendor.as_ref().unwrap()].version;
            let version = version.clone();
            b.prints.save_as(&home.join("rust"), name, &version, false)?;
            if std::env::var_os("PREPARE").is_none() {
                let u = b.prints.parse_user(
                    Kind::Process,
                    &std::fs::read(home.join(format!("cpp/{name}.json")))?,
                    &mut ctx,
                )?;
                writeln!(out, "{}", serde_json::json!([u.name, u.inherits(), u.config.int("wall_loops")]))?;
                b.prints.presets.remove(name);
                b.prints.select(s(2), true)?;
                let mut delta = DynamicConfig::default();
                delta.load_json_file(&home.join(format!("rust/{name}.json")), &mut ctx, true)?;
                let mut material = DynamicConfig::default();
                material.insert("inherits", Value::String(s(1).into()));
                material.insert("filament_settings_id", Value::Strings(vec![name.into()]));
                let mut machine = DynamicConfig::default();
                machine.insert("inherits", Value::String(s(0).into()));
                machine.insert("printer_settings_id", Value::String(name.into()));
                let items =
                    [(PresetKind::Process, delta), (PresetKind::Filament, material), (PresetKind::Machine, machine)]
                        .map(|(kind, config)| EmbeddedPreset {
                            kind,
                            config,
                            name: name.into(),
                            version: String::new(),
                        });
                b.load_project_embedded_presets(&items)?;
                let mut dump = |id: &str, c: &DynamicConfig| -> Result<()> {
                    let values: BTreeMap<_, _> = c.iter().map(|(k, v)| (k, exact(v))).collect();
                    writeln!(out, "{}", serde_json::json!([name, id, values]))?;
                    Ok(())
                };
                let kinds = [Kind::Process, Kind::Filament, Kind::Machine];
                for kind in kinds {
                    let preset = &b.collection(kind).presets[name];
                    dump(&preset.filament_id, &preset.config)?;
                }
                for (kind, preset) in kinds.into_iter().zip(b.project_embedded_presets()?) {
                    dump(&b.collection(kind).presets[name].filament_id, &preset.config)?;
                }
                b.reset_project_embedded_presets();
                b.prints
                    .edited
                    .as_mut()
                    .unwrap()
                    .config
                    .insert("wall_loops", Value::Int(req[3].as_i64().unwrap() as i32));
                b.prints.save_current_preset(&home.join("saved-rust"), name, &version, false)?;
                writeln!(out, "{}", serde_json::json!([b.prints.selected()?.name, b.prints.dirty_options()]))?;
            }
        }
    }
    Ok(())
}

fn exact(opt: &orca_config::ConfigOption) -> String {
    use orca_config::Value::*;
    use std::fmt::Write;
    let mut s = opt.serialize().unwrap();
    let mut add = |x: &f64| write!(s, "#{:016x}", x.to_bits()).unwrap();
    match &opt.value {
        Float(d) | Percent(d) => add(d),
        FloatOrPercent(d) => add(&d.value),
        Floats(ds) | Percents(ds) => ds.iter().for_each(add),
        FloatsOrPercents(ds) => ds.iter().for_each(|d| add(&d.value)),
        Point(p) => p.iter().for_each(add),
        Point3(p) => p.iter().for_each(add),
        Points(ps) => ps.iter().flatten().for_each(add),
        PointsGroups(gs) => gs.iter().flatten().flatten().for_each(add),
        _ => {}
    }
    s
}
