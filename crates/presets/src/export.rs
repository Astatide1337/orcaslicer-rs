//! What a user can hand on to others (ExportConfigsDialog in CreatePresetsDialog.cpp).
use super::*;
use crate::archive::{BED_FILES, bed_extension};
use serde_json::json;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

/// The filament and process presets of the user that fit a printer.
#[derive(Default, Debug)]
pub struct Belongings {
    pub filaments: Vec<String>,
    pub processes: Vec<String>,
}

/// The presets of the user as the window sorts them.
#[derive(Default, Debug)]
pub struct Exports {
    /// Printers of the user.
    pub printers: BTreeMap<String, Belongings>,
    /// For each filament name the vendor of the printer and the preset.
    pub filaments: BTreeMap<String, Vec<(String, String)>>,
    /// Processes of the user by the printer of a vendor that they fit.
    pub processes: BTreeMap<String, Vec<String>>,
}

/// Why nothing was exported, in the words of the original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Start,
    File,
    Manifest,
    Finish,
}
impl Failure {
    pub fn text(self) -> &'static str {
        match self {
            Self::Start => "initialize fail",
            Self::File => "add file fail",
            Self::Manifest => "add bundle structure file fail",
            Self::Finish => "finalize fail",
        }
    }
}
type Written = std::result::Result<(), Failure>;

impl PresetCollection {
    /// `Preset::is_user`: neither from a vendor nor from a project or a bundle.
    pub fn is_user(&self, p: &Preset) -> bool {
        p.vendor.is_none() && !self.is_embedded(&p.name) && !p.name.contains('/')
    }
    /// `get_preset_base`: the preset at the root of what this one is made from.
    pub(super) fn base_of<'a>(&'a self, p: &'a Preset) -> Option<&'a Preset> {
        let mut p = p;
        for _ in 0..=self.presets.len() {
            if p.vendor.is_some() || p.inherits().is_empty() {
                return Some(p);
            }
            p = self.find_parent(p.inherits())?;
        }
        None
    }
}

/// `get_filament_name`: what is before the last `@`, without the space between them.
fn filament_name(preset: &str) -> &str {
    match preset.rfind('@') {
        None | Some(0) => preset,
        Some(at) => preset.get(..at - 1).unwrap_or(&preset[..at]),
    }
}
/// `get_vendor_name`: the first word of the printer after the last `@`.
fn printer_vendor(preset: &str) -> &str {
    let Some((_, machine)) = preset.rsplit_once('@') else { return "" };
    machine.trim_start_matches(' ').split(' ').next().unwrap_or_default()
}

impl Exports {
    /// `visible` tells which printers of vendors are installed.
    pub fn new(b: &PresetBundle, visible: impl Fn(&Preset) -> bool) -> Self {
        let mut out = Self::default();
        for printer in b.printers.ordered() {
            let user = b.printers.is_user(printer);
            if !user && (printer.vendor.is_none() || !visible(printer)) {
                continue;
            }
            let fits = |p: &&Preset| p.compatible_with(printer);
            let processes = b.prints.ordered().filter(|p| b.prints.is_user(p)).filter(fits);
            let processes: Vec<_> = processes.map(|p| p.name.clone()).collect();
            if !user {
                if !processes.is_empty() {
                    out.processes.insert(printer.name.clone(), processes);
                }
                continue;
            }
            // The process that the printer brings along decides about filaments too.
            let preferred = printer.config.string("default_print_profile").unwrap_or_default();
            let process = b.prints.replacement(printer, b.prints.edited.as_ref(), preferred);
            let filaments = b.filaments.ordered().filter(|p| b.filaments.is_user(p)).filter(fits);
            let filaments = filaments.filter(|p| process.is_none_or(|process| p.compatible_with(process)));
            let filaments = filaments.map(|p| p.name.clone()).collect();
            out.printers.insert(printer.name.clone(), Belongings { filaments, processes });
        }
        for p in b.filaments.ordered().filter(|p| b.filaments.is_user(p)) {
            let Some(base) = b.filaments.base_of(p) else { continue };
            // Variants of the user's own filament are one filament.
            let name = if b.filaments.is_user(base) { &base.name } else { &p.name };
            let vendor = printer_vendor(&base.name).to_owned();
            out.filaments.entry(filament_name(name).into()).or_default().push((vendor, p.name.clone()));
        }
        out
    }

    /// One `.orca_printer` file for each printer, with everything of the user that fits it.
    pub fn printer_bundles(
        &self,
        b: &PresetBundle,
        user: &Path,
        names: &BTreeSet<String>,
        dir: &Path,
        with_bed: bool,
        clock: &str,
    ) -> Written {
        for (name, own) in self.printers.iter().filter(|(name, _)| names.contains(*name)) {
            let mut out = Archive::new();
            let entry = format!("printer/{name}.json");
            out.add(&entry, &printer(b, user, name)?)?;
            for (kind, presets) in [(Kind::Filament, &own.filaments), (Kind::Process, &own.processes)] {
                for preset in presets {
                    out.add(&format!("{}/{preset}.json", kind.name()), &stored(b, user, kind, preset)?)?;
                }
            }
            let entries = |kind: Kind, names: &[String]| {
                names.iter().map(|name| format!("{}/{name}.json", kind.name())).collect::<Vec<_>>()
            };
            let mut manifest = json!({
                "version": "",
                "bundle_id": format!("offline_{name}_{clock}"),
                "bundle_type": "printer config bundle",
                "printer_preset_name": name,
                "printer_config": [entry],
                "filament_config": entries(Kind::Filament, &own.filaments),
                "process_config": entries(Kind::Process, &own.processes),
            });
            if with_bed && let Some(p) = b.printers.presets.get(name) {
                let mut assets = serde_json::Map::new();
                for (option, stem) in BED_FILES {
                    let path = p.config.string(option).unwrap_or_default();
                    let Some(ext) = bed_extension(path, option).filter(|_| Path::new(path).is_file()) else { continue };
                    let Ok(bytes) = fs::read(path) else { continue };
                    let file = format!("bed/0/{stem}{ext}");
                    out.add(&file, &bytes)?;
                    assets.insert(option.into(), json!(file));
                }
                if !assets.is_empty() {
                    manifest["printer_asset"] = json!({ entry: assets });
                }
            }
            out.manifest(&manifest)?;
            out.write(&dir.join(format!("{name}.orca_printer")))?;
        }
        Ok(())
    }

    /// One `.orca_filament` file for each filament name.
    pub fn filament_bundles(
        &self,
        b: &PresetBundle,
        user: &Path,
        names: &BTreeSet<String>,
        dir: &Path,
        clock: &str,
    ) -> Written {
        for (name, presets) in self.filaments.iter().filter(|(name, _)| names.contains(*name)) {
            let mut out = Archive::new();
            let mut vendors = BTreeMap::<&str, Vec<String>>::new();
            let unique: BTreeSet<_> = presets.iter().filter(|(vendor, _)| !vendor.is_empty()).collect();
            for (vendor, preset) in unique {
                let file = format!("{vendor}/{preset}.json");
                out.add(&file, &stored(b, user, Kind::Filament, preset)?)?;
                vendors.entry(vendor).or_default().push(file);
            }
            let mut manifest = json!({
                "version": "",
                "bundle_id": format!("offline_{name}_{clock}"),
                "bundle_type": "filament config bundle",
                "filament_name": name,
            });
            let vendors = vendors.into_iter().map(|(vendor, files)| json!({"vendor": vendor, "filament_path": files}));
            let vendors: Vec<_> = vendors.collect();
            if !vendors.is_empty() {
                manifest["printer_vendor"] = vendors.into();
            }
            out.manifest(&manifest)?;
            out.write(&dir.join(format!("{name}.orca_filament")))?;
        }
        Ok(())
    }

    /// The presets behind the chosen names in one ZIP archive. `kind` says what the names are of: printers, filament
    /// names, or printers whose processes to take.
    pub fn zip(&self, b: &PresetBundle, user: &Path, kind: Kind, names: &BTreeSet<String>, path: &Path) -> Written {
        let mut out = Archive::new();
        let chosen: BTreeSet<&String> = match kind {
            Kind::Machine => names.iter().filter(|name| self.printers.contains_key(*name)).collect(),
            Kind::Filament => {
                names.iter().filter_map(|name| self.filaments.get(name)).flatten().map(|(_, name)| name).collect()
            }
            Kind::Process => names.iter().filter_map(|name| self.processes.get(name)).flatten().collect(),
        };
        for name in chosen {
            let bytes = if kind == Kind::Machine { printer(b, user, name)? } else { stored(b, user, kind, name)? };
            out.add(&format!("{name}.json"), &bytes)?;
        }
        out.write(path)
    }
}

/// The file of a preset as it is.
fn stored(b: &PresetBundle, user: &Path, kind: Kind, name: &str) -> std::result::Result<Vec<u8>, Failure> {
    let dir = b.collection(kind).user_folder(&user.join(kind.name()), name);
    fs::read(dir.join(format!("{name}.json"))).map_err(|_| Failure::File)
}
/// A printer with all its settings except how to reach it.
fn printer(b: &PresetBundle, user: &Path, name: &str) -> std::result::Result<Vec<u8>, Failure> {
    let file: Json = serde_json::from_slice(&stored(b, user, Kind::Machine, name)?).unwrap_or_default();
    let version = profile_version(field(&file, "version")).unwrap_or_default();
    let mut config = b.printers.presets.get(name).ok_or(Failure::File)?.config.clone();
    PresetBundle::remove_host_settings(&mut config);
    config.to_json(name, "User", &version).map(String::into_bytes).map_err(|_| Failure::File)
}

struct Archive(ZipWriter<Cursor<Vec<u8>>>);
impl Archive {
    fn new() -> Self {
        Self(ZipWriter::new(Cursor::new(vec![])))
    }
    fn add(&mut self, name: &str, bytes: &[u8]) -> Written {
        self.0.start_file(name, SimpleFileOptions::default()).map_err(|_| Failure::File)?;
        self.0.write_all(bytes).map_err(|_| Failure::File)
    }
    fn manifest(&mut self, manifest: &Json) -> Written {
        self.add("bundle_structure.json", manifest.to_string().as_bytes()).map_err(|_| Failure::Manifest)
    }
    fn write(self, path: &Path) -> Written {
        let bytes = self.0.finish().map_err(|_| Failure::Finish)?.into_inner();
        collection::write_atomic(path, &bytes).map_err(|_| Failure::Start)
    }
}

#[test]
fn exports_import_again() -> Result<()> {
    let user = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    let mut b = PresetBundle::default();
    fs::create_dir_all(&user)?;
    let texture = user.join("logo.PNG");
    fs::write(&texture, "picture")?;
    // Presets keep this path escaped.
    let texture = texture.to_str().ok_or("path")?.replace('\\', "\\\\");
    for (kind, name, more) in [
        (
            Kind::Machine,
            "Mine",
            json!({"bed_custom_texture": texture, "print_host": "private-marker", "printhost_apikey": "private-marker"}),
        ),
        (Kind::Filament, "Blue PLA @Acme One", json!({"filament_cost": ["17.25"]})),
        (Kind::Filament, "Red", json!({"filament_cost": ["3"]})),
        (Kind::Process, "Fine", json!({"wall_loops": "7"})),
    ] {
        let mut data = json!({"name": name, "version": "2.5.5"});
        data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let coll = b.collection_mut(kind);
        coll.edited = Some(coll.parse_user(kind, data.to_string().as_bytes(), &mut ctx)?);
        coll.save_as(&user.join(kind.name()).join("base"), name, "2.5.5", false)?;
    }
    let exports = Exports::new(&b, |_| true);
    assert_eq!(exports.filaments.keys().collect::<Vec<_>>(), ["Blue PLA", "Red"]);
    assert_eq!(exports.filaments["Blue PLA"], [("Acme".to_owned(), "Blue PLA @Acme One".to_owned())]);
    let out = user.join("out");
    let names = |name: &str| BTreeSet::from([name.to_owned()]);
    exports.printer_bundles(&b, &user, &names("Mine"), &out, true, "1").map_err(Failure::text)?;
    exports.filament_bundles(&b, &user, &names("Blue PLA"), &out, "1").map_err(Failure::text)?;
    exports.zip(&b, &user, Kind::Filament, &names("Red"), &out.join("Filament presets.zip")).map_err(Failure::text)?;
    let other = user.join("other");
    for (file, count) in [("Mine.orca_printer", 4), ("Blue PLA.orca_filament", 1), ("Filament presets.zip", 1)] {
        assert!(!fs::read(out.join(file))?.windows(14).any(|w| w == b"private-marker"));
        let mut loaded = PresetBundle::default();
        let names = loaded.install_presets(&out.join(file), &other, &mut ctx)?;
        assert_eq!(names.len(), count, "{file}");
        for p in names.iter().map(|(kind, name)| &loaded.collection(*kind).presets[name]) {
            assert_eq!(p.config.string("print_host").unwrap_or_default(), "");
            if p.kind == Kind::Machine {
                let path = p.config.string("bed_custom_texture").unwrap();
                assert!(
                    Path::new(path).ends_with("bed/0/texture.PNG") && Path::new(path).starts_with(&other),
                    "{path}"
                );
                assert_eq!(fs::read(path)?, b"picture");
            }
        }
    }
    let mut loaded = PresetBundle::default();
    assert!(loaded.load_user_folder(&other, &mut ctx)?.is_empty());
    let bundles = loaded.bundles(&other);
    assert_eq!(bundles.iter().map(|b| b.presets.len()).collect::<BTreeSet<_>>(), [1, 4].into());
    for bundle in &bundles {
        loaded.delete_bundle(bundle)?;
        assert!(!bundle.folder.exists());
    }
    assert!(loaded.bundles(&other).is_empty() && loaded.printers.presets.is_empty());
    assert_eq!(loaded.filaments.presets.keys().collect::<Vec<_>>(), ["Red"]);
    fs::remove_dir_all(user)?;
    Ok(())
}
