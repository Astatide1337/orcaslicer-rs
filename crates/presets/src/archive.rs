//! Local preset interchange (PresetBundle::import_json_presets and ExportPresetBundleDialog.cpp).
use super::*;
use serde_json::json;
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn extension(path: &Path) -> Result<String> {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "orca_printer" | "orca_filament" | "json" | "zip" => Ok(ext),
        _ => Err("unsupported preset format".into()),
    }
}
impl PresetBundle {
    pub fn export_presets(&self, path: &Path, presets: &[(Kind, &str)], version: &str) -> Result<()> {
        let ext = extension(path)?;
        if presets.is_empty() || ext == "json" && presets.len() != 1 {
            return Err("invalid preset count".into());
        }
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let mut manifest = json!({"version":"","bundle_id":format!("offline_{}",Uuid::new_v4()),"bundle_type":"printer config bundle","printer_preset_name":"export","printer_config":[],"filament_config":[],"process_config":[]});
        let mut vendors = BTreeMap::<String, Vec<String>>::new();
        for &(kind, name) in presets {
            let collection = self.collection(kind);
            let p = collection
                .presets
                .get(name)
                .filter(|p| p.vendor.is_none() && valid_name(name))
                .ok_or("unknown user preset")?;
            // Local bundles load before ordinary user profiles. They cannot rely
            // on a user parent being installed on the receiving computer.
            let mut portable = p.clone();
            if collection.find(p.inherits()).is_some_and(|base| base.vendor.is_none()) {
                portable.config.insert("inherits", Value::String(String::new()));
            }
            if kind == Kind::Machine {
                Self::remove_host_settings(&mut portable.config);
            }
            let mut data: Json = serde_json::from_str(&collection.user_json(&portable, version)?)?;
            match kind {
                Kind::Machine => data["printer_settings_id"] = json!(name),
                Kind::Process => data["print_settings_id"] = json!(name),
                Kind::Filament => data["filament_settings_id"] = json!([name]),
            }
            let bytes = serde_json::to_vec_pretty(&data)?;
            if ext == "json" {
                return collection::write_atomic(path, &bytes);
            }
            let directory = if ext == "orca_filament" {
                if kind != Kind::Filament {
                    return Err("expected filament preset".into());
                }
                let vendor = p
                    .config
                    .strings("compatible_printers")
                    .and_then(|v| v.first())
                    .and_then(|n| self.printers.find(n))
                    .and_then(|p| p.vendor.as_deref())
                    .unwrap_or("Generic");
                if !valid_name(vendor) {
                    return Err("invalid vendor".into());
                }
                vendor
            } else if kind == Kind::Machine {
                "printer"
            } else {
                kind.name()
            };
            let file = format!("{directory}/{name}.json");
            if ext == "orca_filament" {
                vendors.entry(directory.into()).or_default().push(file.clone());
            } else {
                manifest[format!("{directory}_config")].as_array_mut().unwrap().push(json!(file));
            }
            writer.start_file(file, SimpleFileOptions::default())?;
            writer.write_all(&bytes)?;
        }
        if ext == "orca_filament" {
            manifest = json!({"version":"","bundle_id":manifest["bundle_id"],"bundle_type":"filament config bundle","filament_name":presets[0].1,"printer_vendor":vendors.into_iter().map(|(vendor,paths)|json!({"vendor":vendor,"filament_path":paths})).collect::<Vec<_>>()});
        }
        if ext != "zip" {
            writer.start_file("bundle_structure.json", SimpleFileOptions::default())?;
            serde_json::to_writer(&mut writer, &manifest)?;
        }
        collection::write_atomic(path, &writer.finish()?.into_inner())
    }

    /// Read entries in memory. Archive paths are never extracted to disk.
    pub fn import_presets(&mut self, path: &Path, ctx: &mut SubstitutionContext) -> Result<Vec<(Kind, String)>> {
        self.import_to(path, None, ctx)
    }

    /// Install into user/<account>, including the metadata used by load_user_presets.
    pub fn install_presets(
        &mut self,
        path: &Path,
        user: &Path,
        ctx: &mut SubstitutionContext,
    ) -> Result<Vec<(Kind, String)>> {
        self.import_to(path, Some(user), ctx)
    }

    fn import_to(
        &mut self,
        path: &Path,
        user: Option<&Path>,
        ctx: &mut SubstitutionContext,
    ) -> Result<Vec<(Kind, String)>> {
        let mut entries = vec![];
        let mut manifest = None;
        if extension(path)? == "json" {
            entries.push(fs::read(path)?)
        } else {
            let mut archive = ZipArchive::new(fs::File::open(path)?)?;
            let mut remaining = 64 * 1024 * 1024;
            for i in 0..archive.len() {
                let entry = archive.by_index(i)?;
                let file = entry.enclosed_name().ok_or("unsafe archive entry")?;
                if file.extension().is_none_or(|s| !s.eq_ignore_ascii_case("json")) {
                    continue;
                }
                let mut bytes = Vec::new();
                entry.take(remaining + 1).read_to_end(&mut bytes)?;
                remaining = remaining.checked_sub(bytes.len() as u64).ok_or("preset archive exceeds 64 MiB")?;
                if file == Path::new("bundle_structure.json") {
                    let m: Json = serde_json::from_slice(&bytes)?;
                    manifest = Some(bundle_metadata(&m)?);
                } else {
                    entries.push(bytes)
                }
            }
        }
        let bundle_id = manifest.as_ref().map(|m| field(m, "id"));
        let mut imported = vec![];
        for bytes in entries {
            let j: Json = serde_json::from_slice(&bytes)?;
            let kind = if j.get("printer_settings_id").is_some() {
                Kind::Machine
            } else if j.get("print_settings_id").is_some() {
                Kind::Process
            } else if j.get("filament_settings_id").is_some() {
                Kind::Filament
            } else {
                return Err("unknown preset type".into());
            };
            let coll = self.collection(kind);
            let mut p = coll.parse_user(kind, &bytes, ctx)?;
            let version = profile_version(field(&j, "version")).ok_or("invalid version")?;
            if let Some(id) = bundle_id {
                p.name = format!("_local/{id}/{}", p.name);
            }
            if coll.embedded.contains_key(&p.name) || coll.find(&p.name).is_some_and(|p| p.vendor.is_some()) {
                return Err("protected system preset".into());
            }
            imported.push((p, version));
        }
        if let Some(user) = user {
            let mut root = user.to_path_buf();
            if let Some(id) = bundle_id {
                root = root.join("_local").join(id);
            }
            for (p, version) in &imported {
                let name = p.name.rsplit('/').next().unwrap();
                let mut dir = root.join(p.kind.name());
                if bundle_id.is_none() && p.inherits().is_empty() {
                    dir.push("base");
                }
                let path = dir.join(format!("{name}.json"));
                let coll = self.collection(p.kind);
                let from = if bundle_id.is_some() { "Bundle" } else { "User" };
                let bytes = coll.delta(p)?.to_json(name, from, version)?;
                checked_write(user, &path, bytes.as_bytes())?;
                if bundle_id.is_none() && !path.with_extension("info").try_exists()? {
                    let base = coll.find(p.inherits()).map_or("", |v| v.setting_id.as_str());
                    checked_write(user, &path.with_extension("info"), collection::local_info("", base).as_bytes())?;
                }
            }
            if let Some(metadata) = manifest {
                use serde::Serialize;
                let mut bytes = vec![];
                let format = serde_json::ser::PrettyFormatter::with_indent(b"    ");
                metadata.serialize(&mut serde_json::Serializer::with_formatter(&mut bytes, format))?;
                checked_write(user, &root.join("bundle_metadata.json"), &bytes)?;
            }
        }
        let mut names = vec![];
        for (p, _) in imported {
            names.push((p.kind, p.name.clone()));
            self.collection_mut(p.kind).presets.insert(p.name.clone(), p);
        }
        Ok(names)
    }
}

#[test]
fn export_includes_local_parent_values() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    for json in [
        r#"{"name":"Source","version":"2.5.5","filament_cost":["17.25"]}"#,
        r#"{"name":"Copy","version":"2.5.5","inherits":"Source","filament_type":["PETG"]}"#,
    ] {
        let p = b.filaments.parse_user(Kind::Filament, json.as_bytes(), &mut ctx)?;
        b.filaments.presets.insert(p.name.clone(), p);
    }
    let path = std::env::temp_dir().join(format!("parent-{}.orca_filament", std::process::id()));
    b.export_presets(&path, &[(Kind::Filament, "Copy")], "2.5.5")?;
    let mut loaded = PresetBundle::default();
    let names = loaded.import_presets(&path, &mut ctx)?;
    fs::remove_file(path)?;
    let p = &loaded.filaments.presets[&names[0].1];
    assert_eq!(p.config.floats("filament_cost").unwrap(), [17.25]);
    assert_eq!(p.config.strings("filament_type").unwrap(), ["PETG"]);
    assert_eq!(b.filaments.presets["Copy"].inherits(), "Source");
    Ok(())
}
#[test]
fn local_bundle_formats() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    let p = b.filaments.parse_user(
        Kind::Filament,
        br#"{"name":"Blue","version":"2.5.5","filament_cost":["17.25"]}"#,
        &mut ctx,
    )?;
    b.filaments.presets.insert(p.name.clone(), p);
    for ext in ["json", "zip", "orca_printer", "orca_filament"] {
        let path = std::env::temp_dir().join(format!("blue-{}.{ext}", std::process::id()));
        b.export_presets(&path, &[(Kind::Filament, "Blue")], "2.5.5")?;
        let mut loaded = PresetBundle::default();
        let names = loaded.import_presets(&path, &mut ctx)?;
        let name = &names[0].1;
        assert_eq!(name.starts_with("_local/"), ext.starts_with("orca_"));
        fs::remove_file(path)?;
        assert_eq!(loaded.filaments.presets[name].config.floats("filament_cost").unwrap(), [17.25]);
    }
    Ok(())
}

fn checked_write(root: &Path, path: &Path, data: &[u8]) -> Result<()> {
    let mut dir = root.to_owned();
    for component in path.strip_prefix(root)?.parent().ok_or("missing parent")?.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err("invalid preset path".into());
        }
        dir.push(component);
        if dir.is_symlink() {
            return Err("symlink in preset destination".into());
        }
    }
    collection::write_atomic(path, data)
}

fn bundle_metadata(m: &Json) -> Result<Json> {
    let id = match field(m, "id") {
        "" => Uuid::new_v4().to_string(),
        s if valid_name(s) => s.to_owned(),
        _ => return Err("invalid bundle id".into()),
    };
    let imported = match m["imported_time"].as_i64().unwrap_or_default() {
        0 => std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs() as i64,
        n => n,
    };
    let mut data = json!({
        "id":id,"version":field(m,"version"),"author":field(m,"author"),
        "name":m["name"].as_str().unwrap_or_else(||field(m,"bundle_id")),
        "description":m["description"].as_str().unwrap_or_else(||field(m,"bundle_type")),
        "updated_time":m["updated_time"].as_i64().unwrap_or_default(),"imported_time":imported
    });
    for key in ["print_presets", "filament_presets", "printer_presets"] {
        data[key] = json!(
            m[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .filter_map(|s| s.rsplit('/').next())
                .collect::<Vec<_>>()
        );
    }
    Ok(data)
}

#[test]
fn installed_files_match_reference_and_reload() -> Result<()> {
    let user = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    let mut b = PresetBundle::default();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/presets/cases/sample.orca_filament");
    let names = b.install_presets(&path, &user, &mut ctx)?;
    let folder = user.join("_local/c9137d04-fd66-417e-a74e-21869387a709");
    assert_eq!(
        fs::read_to_string(folder.join("bundle_metadata.json"))?,
        include_str!("../../../oracle/presets/cases/metadata.json")
    );
    assert_eq!(
        fs::read_to_string(folder.join("filament/Sample.json"))?,
        include_str!("../../../oracle/presets/cases/sample.json")
    );
    let mut loaded = PresetBundle::default();
    assert!(loaded.load_user_folder(&user, &mut ctx)?.is_empty());
    fs::remove_dir_all(user)?;
    let name = &names[0].1;
    let original = &b.filaments.presets[name].config;
    let restored = &loaded.filaments.presets[name].config;
    assert_eq!(original.to_json(name, "Bundle", "")?, restored.to_json(name, "Bundle", "")?);
    Ok(())
}
