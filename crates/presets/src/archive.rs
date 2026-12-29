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
            let mut data: Json = serde_json::from_str(&collection.user_json(p, version)?)?;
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
        let mut entries = vec![];
        let mut bundle_id = None;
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
                    let id = field(&m, "bundle_id");
                    if !valid_name(id) {
                        return Err("invalid bundle id".into());
                    }
                    bundle_id = Some(id.to_owned());
                } else {
                    entries.push(bytes)
                }
            }
        }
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
            if let Some(id) = &bundle_id {
                p.name = format!("_local/{id}/{}", p.name);
            }
            if coll.embedded.contains_key(&p.name) || coll.find(&p.name).is_some_and(|p| p.vendor.is_some()) {
                return Err("protected system preset".into());
            }
            imported.push(p);
        }
        let mut names = vec![];
        for p in imported {
            names.push((p.kind, p.name.clone()));
            self.collection_mut(p.kind).presets.insert(p.name.clone(), p);
        }
        Ok(names)
    }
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
