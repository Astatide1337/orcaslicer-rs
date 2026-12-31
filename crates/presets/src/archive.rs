//! Local preset interchange (PresetBundle::import_presets).
use super::*;
use serde_json::json;
use std::{io::Read as _, path::PathBuf};
use zip::ZipArchive;

fn extension(path: &Path) -> Result<String> {
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "orca_printer" | "orca_bundle" | "orca_filament" | "json" | "zip" => Ok(ext),
        _ => Err("unsupported preset format".into()),
    }
}
impl PresetBundle {
    /// Read entries in memory. Archive paths are never extracted to disk.
    pub fn import_presets(&mut self, path: &Path, ctx: &mut SubstitutionContext) -> Result<Vec<(Kind, String)>> {
        self.import_all(path, None, ctx)
    }

    /// Install into user/<account>, including the metadata used by load_user_presets.
    pub fn install_presets(
        &mut self,
        path: &Path,
        user: &Path,
        ctx: &mut SubstitutionContext,
    ) -> Result<Vec<(Kind, String)>> {
        self.import_all(path, Some(user), ctx)
    }

    /// Import a file that has to hold presets, over those that exist.
    fn import_all(
        &mut self,
        path: &Path,
        user: Option<&Path>,
        ctx: &mut SubstitutionContext,
    ) -> Result<Vec<(Kind, String)>> {
        extension(path)?;
        let files = [path.to_owned()];
        match self.import_files(&files, user, &mut |_| Some(Overwrite::YesToAll), ctx)? {
            Imported::Done { presets, mut skipped } if presets.is_empty() && !skipped.is_empty() => {
                Err(skipped.swap_remove(0).into())
            }
            Imported::Done { presets, .. } => Ok(presets),
            Imported::Exists(_) => unreachable!("every question has an answer"),
        }
    }

    /// `PresetBundle::import_presets`. Leaves out what cannot be loaded. Without `user` nothing is written, so that
    /// a copy can find out which questions there are.
    pub fn import_files(
        &mut self,
        files: &[PathBuf],
        user: Option<&Path>,
        answer: &mut dyn FnMut(&str) -> Option<Overwrite>,
        ctx: &mut SubstitutionContext,
    ) -> Result<Imported> {
        let mut presets = vec![];
        let mut skipped = vec![];
        let mut last = Overwrite::No;
        for path in files {
            let archive = match extension(path) {
                Ok(ext) if ext == "json" => fs::read(path)
                    .map(|bytes| Archive { entries: vec![(String::new(), bytes)], ..Default::default() })
                    .map_err(Into::into),
                Ok(_) => Archive::open(path),
                Err(_) => continue,
            };
            let archive = match archive {
                Ok(archive) => archive,
                Err(e) => {
                    skipped.push(format!("{}: {e}", path.display()));
                    continue;
                }
            };
            let id = archive.metadata.as_ref().map(|m| field(m, "id"));
            let root = id.map(|id| Path::new("_local").join(id));
            let folder = user.unwrap_or(Path::new("")).join(root.as_deref().unwrap_or(Path::new("")));
            let mut beds_loaded = false;
            for (entry, bytes) in &archive.entries {
                let mut beds = vec![];
                for bed in archive.beds.iter().filter(|bed| bed.printer == *entry) {
                    let file = std::path::absolute(folder.join(&bed.file))?;
                    beds.push((bed.option, file.to_str().ok_or("invalid data directory")?.to_owned()));
                }
                let (p, version) = match self.read_import(bytes, id, &beds, &mut last, answer, ctx) {
                    Ok(Read::Preset(p, version)) => (*p, version),
                    Ok(Read::Kept) => continue,
                    Ok(Read::Exists(name)) => return Ok(Imported::Exists(name)),
                    Err(e) => {
                        skipped.push(format!(
                            "{}: {e}",
                            if entry.is_empty() { path.to_string_lossy() } else { entry.into() }
                        ));
                        continue;
                    }
                };
                beds_loaded |= p.kind == Kind::Machine && !beds.is_empty();
                if let Some(user) = user {
                    self.write_import(user, &folder, &p, id.is_some(), &version)?;
                }
                presets.push((p.kind, p.name.clone()));
                self.collection_mut(p.kind).presets.insert(p.name.clone(), p);
            }
            let Some(user) = user else { continue };
            // An import that the user declined leaves the files of the earlier one alone.
            for bed in archive.beds.iter().filter(|_| beds_loaded) {
                let path = folder.join(&bed.file);
                let file = std::path::absolute(&path)?;
                if self.printers.presets.values().any(|p| p.config.string(bed.option) == file.to_str()) {
                    checked_write(user, &path, &bed.bytes)?;
                }
            }
            if let Some(metadata) = &archive.metadata {
                checked_write(user, &folder.join("bundle_metadata.json"), &pretty(metadata)?)?;
            }
        }
        Ok(Imported::Done { presets, skipped })
    }

    /// The preset of one file. `last` is what the user said to the file before it.
    fn read_import(
        &self,
        bytes: &[u8],
        bundle: Option<&str>,
        beds: &[(&str, String)],
        last: &mut Overwrite,
        answer: &mut dyn FnMut(&str) -> Option<Overwrite>,
        ctx: &mut SubstitutionContext,
    ) -> Result<Read> {
        let mut j: Json = serde_json::from_slice(bytes)?;
        let kind = [
            ("printer_settings_id", Kind::Machine),
            ("print_settings_id", Kind::Process),
            ("filament_settings_id", Kind::Filament),
        ];
        let kind = kind.into_iter().find(|(key, _)| j.get(key).is_some()).ok_or("unknown preset type")?.1;
        let version = profile_version(field(&j, "version")).ok_or("invalid version")?;
        let name = field(&j, "name");
        if !valid_name(name) {
            return Err("invalid preset name".into());
        }
        let name = bundle.map_or(name.to_owned(), |id| format!("_local/{id}/{name}"));
        let coll = self.collection(kind);
        if *last == Overwrite::No {
            *last = Overwrite::Yes;
        }
        if let Some(p) = coll.find(&name) {
            if coll.embedded.contains_key(&name) || p.vendor.is_some() {
                return Err("protected system preset".into());
            }
            if *last == Overwrite::Yes {
                match answer(&name) {
                    Some(given) => *last = given,
                    None => return Ok(Read::Exists(name)),
                }
            }
        }
        // "No to All" also leaves out presets that do not exist yet.
        if matches!(last, Overwrite::No | Overwrite::NoToAll) {
            return Ok(Read::Kept);
        }
        if kind == Kind::Machine {
            for (option, file) in beds {
                j[option] = json!(orca_config::escape::escape_string(file));
            }
        }
        let mut p = coll.parse_user(kind, &serde_json::to_vec(&j)?, ctx)?;
        p.name = name;
        Ok(Read::Preset(Box::new(p), version))
    }

    fn write_import(&self, user: &Path, folder: &Path, p: &Preset, bundle: bool, version: &str) -> Result<()> {
        let name = p.name.rsplit('/').next().unwrap();
        let mut dir = folder.join(p.kind.name());
        if !bundle && p.inherits().is_empty() {
            dir.push("base");
        }
        let path = dir.join(format!("{name}.json"));
        let coll = self.collection(p.kind);
        let bytes = coll.delta(p)?.to_json(name, if bundle { "Bundle" } else { "User" }, version)?;
        checked_write(user, &path, bytes.as_bytes())?;
        if !bundle && !path.with_extension("info").try_exists()? {
            let base = coll.find(p.inherits()).map_or("", |v| v.setting_id.as_str());
            checked_write(user, &path.with_extension("info"), collection::local_info("", base).as_bytes())?;
        }
        Ok(())
    }
}

/// What the user says when a preset of an import exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    No,
    Yes,
    NoToAll,
    YesToAll,
}

#[derive(Debug)]
pub enum Imported {
    /// The presets that were loaded, and why others were left out.
    Done { presets: Vec<(Kind, String)>, skipped: Vec<String> },
    /// The user has to say whether to replace this preset.
    Exists(String),
}

enum Read {
    Preset(Box<Preset>, String),
    Kept,
    Exists(String),
}

/// A custom bed file that belongs to one printer of a bundle.
struct Bed {
    printer: String,
    option: &'static str,
    /// `bed/<number>/texture.png` in the archive and in the folder of the bundle.
    file: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Archive {
    metadata: Option<Json>,
    beds: Vec<Bed>,
    entries: Vec<(String, Vec<u8>)>,
}

impl Archive {
    fn open(path: &Path) -> Result<Self> {
        let mut zip = ZipArchive::new(fs::File::open(path)?)?;
        let mut remaining = 64 * 1024 * 1024;
        let mut files = vec![];
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            let name = String::from_utf8_lossy(entry.name_raw()).replace('\\', "/");
            let mut bytes = Vec::new();
            entry.take(remaining + 1).read_to_end(&mut bytes)?;
            remaining = remaining.checked_sub(bytes.len() as u64).ok_or("preset archive exceeds 64 MiB")?;
            files.push((name, bytes));
        }
        const MANIFEST: &str = "bundle_structure.json";
        let manifest = files.iter().find(|(name, _)| name == MANIFEST);
        let manifest: Option<Json> = manifest.and_then(|(_, bytes)| serde_json::from_slice(bytes).ok());
        let metadata = manifest.as_ref().filter(|m| is_metadata(m)).map(bundle_metadata).transpose()?;
        let mut beds = vec![];
        for (printer, assets) in manifest.iter().filter_map(|m| m["printer_asset"].as_object()).flatten() {
            if metadata.is_none() || !files.iter().any(|(name, _)| name == printer) {
                continue;
            }
            for (option, stem) in BED_FILES {
                let Some(file) = assets[option].as_str().map(|f| f.replace('\\', "/")) else { continue };
                if !is_bed_file(&file, option, stem) {
                    continue;
                }
                // Several printers can share a file.
                if let Some((_, bytes)) = files.iter().find(|(name, _)| *name == file) {
                    let bytes = bytes.clone();
                    beds.push(Bed { printer: printer.clone(), option, file, bytes });
                }
            }
        }
        let is_preset = |name: &str| {
            let last = name.rsplit('/').next().unwrap_or_default();
            !matches!(last, "" | "." | ".." | MANIFEST) && !beds.iter().any(|bed| bed.file == name)
        };
        files.retain(|(name, _)| is_preset(name));
        Ok(Self { metadata, beds, entries: files })
    }
}

/// The options of a printer that name a file of the bed, and what the file is called in a bundle.
pub(super) const BED_FILES: [(&str, &str); 2] = [("bed_custom_texture", "texture"), ("bed_custom_model", "model")];

/// The extension with its dot, when the bed can use such a file for the option.
pub(super) fn bed_extension<'a>(path: &'a str, option: &str) -> Option<&'a str> {
    let name = path.rsplit(['/', '\\']).next()?;
    let ext = &name[name.rfind('.')?..];
    let known: &[&str] = if option == "bed_custom_texture" { &[".png", ".svg"] } else { &[".stl"] };
    known.iter().any(|k| ext.eq_ignore_ascii_case(k)).then_some(ext)
}

fn is_bed_file(file: &str, option: &str, stem: &str) -> bool {
    let Some((number, name)) = file.strip_prefix("bed/").and_then(|rest| rest.split_once('/')) else { return false };
    !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && !name.contains(['/'])
        && !name.contains("..")
        && bed_extension(name, option).is_some_and(|ext| name.strip_suffix(ext) == Some(stem))
}

/// Whether `BundleMetadata::load_from_json` reads it: a value of another type makes the archive a plain one.
fn is_metadata(m: &Json) -> bool {
    let all = |keys: &[&str], fits: fn(&Json) -> bool| keys.iter().all(|k| m.get(k).is_none_or(fits));
    let texts = |v: &Json| v.as_array().is_some_and(|v| v.iter().all(Json::is_string));
    let name = if m.get("name").is_some() { "name" } else { "bundle_id" };
    let description = if m.get("description").is_some() { "description" } else { "bundle_type" };
    m.is_object()
        && all(&["id", name, "version", description, "author"], Json::is_string)
        && all(&["imported_time", "updated_time"], |v| v.is_number() || v.is_boolean())
        && all(&["print_presets", "filament_presets", "printer_presets"], texts)
}

fn pretty(value: &Json) -> Result<Vec<u8>> {
    use serde::Serialize;
    let mut bytes = vec![];
    let format = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    value.serialize(&mut serde_json::Serializer::with_formatter(&mut bytes, format))?;
    Ok(bytes)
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
