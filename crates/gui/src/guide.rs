//! The setup guide: printers and filaments that the user wants to work with
//! (GuideFrame in WebGuideDialog.cpp and its pages in resources/web/guide).
use crate::{App, desktop::Desktop, settings, settings::Settings};
use orca_config::{SubstitutionContext, SubstitutionRule, escape};
use orca_presets::{AppConfig, Kind, Preset, PresetBundle, Result, vendor_names, vendor_version};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};

mod browser;
mod new_printers;
pub(crate) mod pages;
use browser::Browser;

const LIBRARY: &str = "OrcaFilamentLibrary";
const CUSTOM: &str = "Custom";
const DEFAULT_MODEL: &str = "MyKlipper 0.4 nozzle";
const DEFAULT_VARIANT: &str = "0.4";

/// Nozzles of each installed model of each vendor (`AppConfig::VendorMap`).
type Installed = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Welcome,
    Region,
    Printers,
    Filaments,
    Stealth,
    Plugins,
}
#[derive(Clone, Debug, PartialEq)]
struct Model {
    vendor: String,
    id: String,
    name: String,
    nozzles: Vec<String>,
    materials: Vec<String>,
    cover: PathBuf,
    /// The nozzles that are installed.
    selected: Vec<String>,
}
#[derive(Clone, Debug, PartialEq)]
struct Filament {
    vendor: String,
    material: String,
    /// `[model++nozzle]` of each printer it is made for, or nothing if it fits them all.
    models: String,
    selected: bool,
}
/// What the vendors offer (`m_ProfileJson`).
#[derive(Default, Debug, PartialEq)]
struct Catalogue {
    models: Vec<Model>,
    filaments: BTreeMap<String, Filament>,
}
impl Catalogue {
    /// A vendor in the user's folder takes the place of the one that comes with the program.
    fn load(system: &Path, resources: &Path) -> Result<Self> {
        let names = |root: &Path| if root.is_dir() { vendor_names(root) } else { Ok(vec![]) };
        let own = names(system)?;
        let shipped = resources.join("profiles");
        let mut rest = names(&shipped)?;
        rest.retain(|name| name == LIBRARY || !own.contains(name));
        let mut context = SubstitutionContext::new(SubstitutionRule::EnableSilent);
        let mut bundles = vec![];
        for (root, names) in [(system, &own), (&shipped, &rest)] {
            if !names.is_empty() {
                bundles.push(PresetBundle::load_vendors(root, names, &mut context)?);
            }
        }
        Ok(Self::new(&bundles, resources))
    }
    /// `BuildProfileJson`
    fn new(bundles: &[PresetBundle], resources: &Path) -> Self {
        let mut c = Self::default();
        let mut machines = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for b in bundles {
            for (vendor, profile) in b.vendors.iter().filter(|(vendor, _)| seen.insert(*vendor)) {
                for id in &profile.order {
                    let m = &profile.models[id];
                    let file = format!("{id}_cover.png");
                    let own = resources.join("profiles").join(vendor).join(&file);
                    c.models.push(Model {
                        vendor: vendor.clone(),
                        id: id.clone(),
                        name: m.name.clone(),
                        nozzles: m.variants.clone(),
                        materials: m.default_materials.clone(),
                        cover: if own.exists() { own } else { resources.join("web/image/printer").join(file) },
                        selected: vec![],
                    });
                }
            }
            for p in b.printers.presets.values() {
                if let (Some(model), Some(nozzle)) = (p.config.string("printer_model"), variant(p)) {
                    machines.entry(p.name.clone()).or_insert_with(|| format!("[{model}++{nozzle}]"));
                }
            }
        }
        c.models.sort_by(|a, b| a.vendor.cmp(&b.vendor));
        for p in bundles.iter().flat_map(|b| b.filaments.presets.values()) {
            let first = |key| p.config.strings(key).and_then(|v| v.first()).cloned().unwrap_or_default();
            let printers = p.config.strings("compatible_printers").unwrap_or_default();
            c.filaments.entry(p.name.clone()).or_insert_with(|| Filament {
                vendor: first("filament_vendor"),
                material: first("filament_type"),
                models: printers.iter().filter_map(|name| machines.get(name)).map(String::as_str).collect(),
                selected: false,
            });
        }
        c
    }
    /// `SaveProfileData`: marks what is installed.
    fn mark(&mut self, installed: &Installed, filaments: &BTreeSet<String>) {
        for m in &mut self.models {
            let have = installed.get(&m.vendor).and_then(|models| models.get(&m.id));
            m.selected = m.nozzles.iter().filter(|n| have.is_some_and(|have| have.contains(*n))).cloned().collect();
        }
        if let [only] = &mut self.models[..] {
            only.selected.clone_from(&only.nozzles);
        }
        for (name, f) in &mut self.filaments {
            f.selected = filaments.contains(name);
        }
    }
    /// `save_userguide_models`: every nozzle of the chosen models, with their usual filaments.
    fn choose(&mut self, models: &BTreeSet<String>) {
        for m in &mut self.models {
            m.selected.clear();
            if models.contains(&m.id) {
                m.selected.clone_from(&m.nozzles);
                for name in &m.materials {
                    if let Some(f) = self.filaments.get_mut(name) {
                        f.selected = true;
                    }
                }
            }
        }
    }
    fn installed(&self) -> Installed {
        let mut all = Installed::new();
        for m in self.models.iter().filter(|m| !m.selected.is_empty()) {
            all.entry(m.vendor.clone())
                .or_default()
                .entry(m.id.clone())
                .or_default()
                .extend(m.selected.iter().cloned());
        }
        all
    }
    fn chosen_filaments(&self) -> BTreeSet<String> {
        self.filaments.iter().filter(|(_, f)| f.selected).map(|(name, _)| name.clone()).collect()
    }
}

pub struct Guide {
    page: Page,
    /// Opened from a preset list, for this page alone.
    only: bool,
    loading: Option<mpsc::Receiver<std::result::Result<Catalogue, String>>>,
    catalogue: Catalogue,
    /// Vendor and model of the marked printers.
    marked: BTreeSet<(String, String)>,
    search: String,
    layout: pages::Layout,
    scroll: Option<String>,
    browser: Browser,
    custom: bool,
    /// The list of vendors over the printers page.
    sidebar: bool,
    check: new_printers::Check,
    /// The question whether to take the default filaments, or what is missing.
    notice: bool,
    region: String,
    stealth: bool,
    /// Unsaved changes need a decision before the presets are loaded again.
    unsaved: bool,
    error: String,
    covers: HashMap<PathBuf, Option<eframe::egui::TextureHandle>>,
}
impl Guide {
    pub fn new(page: Page, only: bool, data: &Path, resources: &Path, app: &AppConfig) -> Self {
        let (tx, rx) = mpsc::channel();
        let (system, resources) = (data.join("system"), resources.to_owned());
        std::thread::spawn(move || {
            _ = tx.send(Catalogue::load(&system, &resources).map_err(|e| e.to_string()));
        });
        Self {
            page,
            only,
            loading: Some(rx),
            catalogue: Catalogue::default(),
            marked: BTreeSet::new(),
            search: String::new(),
            layout: pages::Layout::Large,
            scroll: None,
            browser: Browser::default(),
            custom: false,
            sidebar: false,
            check: Default::default(),
            notice: false,
            region: app.settings["app"]["region"].as_str().unwrap_or_default().to_owned(),
            stealth: stealth(app),
            unsaved: false,
            error: String::new(),
            covers: HashMap::new(),
        }
    }
    /// Reads the catalogue again after vendors were installed, and keeps the marks.
    fn reload(&mut self, data: &Path, resources: &Path) {
        let (tx, rx) = mpsc::channel();
        let (system, resources) = (data.join("system"), resources.to_owned());
        std::thread::spawn(move || {
            _ = tx.send(Catalogue::load(&system, &resources).map_err(|e| e.to_string()));
        });
        self.loading = Some(rx);
    }
    /// Takes over the catalogue once it is there. Returns whether it still loads.
    fn wait(&mut self, app: &AppConfig) -> bool {
        let Some(rx) = &self.loading else { return false };
        match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return true,
            Err(e) => self.error = e.to_string(),
            Ok(Err(e)) => self.error = e,
            Ok(Ok(catalogue)) => {
                let again = !self.catalogue.models.is_empty();
                self.catalogue = catalogue;
                self.catalogue.mark(&installed(app), &filaments(app));
                // What was marked before the list was read again stays marked.
                if again {
                    self.loading = None;
                    return false;
                }
            }
        }
        self.loading = None;
        self.open(self.page);
        false
    }
    fn open(&mut self, page: Page) {
        self.page = page;
        self.notice = false;
        match page {
            Page::Printers => {
                let selected = self.catalogue.models.iter().filter(|m| !m.selected.is_empty());
                self.marked = selected.map(|m| (m.vendor.clone(), m.id.clone())).collect();
                self.search.clear();
            }
            Page::Filaments => self.browser = Browser::new(&self.catalogue),
            Page::Region if !pages::REGIONS.contains(&&*self.region) => self.region = pages::REGIONS[0].into(),
            Page::Stealth => self.stealth = false,
            _ => {}
        }
    }
    /// Leaves the printers page. At least one printer has to be marked.
    fn take_printers(&mut self) -> bool {
        let ids = self.marked.iter().map(|(_, id)| id.clone()).collect();
        self.catalogue.choose(&ids);
        self.notice = self.marked.is_empty();
        !self.notice
    }
    fn take_filaments(&mut self) -> bool {
        let names = self.browser.chosen();
        self.notice = names.is_empty();
        if !self.notice {
            for (name, f) in &mut self.catalogue.filaments {
                f.selected = names.contains(name);
            }
        }
        !self.notice
    }
}

fn variant(p: &Preset) -> Option<&str> {
    p.config.string("printer_variant")
}
fn installed(app: &AppConfig) -> Installed {
    let mut all = Installed::new();
    for m in app.settings["models"].as_array().into_iter().flatten() {
        let text = |key: &str| m[key].as_str().unwrap_or_default();
        let mut variants = vec![];
        if escape::unescape_strings(text("nozzle_diameter"), &mut variants) {
            let models = all.entry(text("vendor").to_owned()).or_default();
            models.entry(text("model").to_owned()).or_default().extend(variants);
        }
    }
    all
}
fn filaments(app: &AppConfig) -> BTreeSet<String> {
    let names = app.settings["filaments"].as_array().into_iter().flatten();
    names.filter_map(|name| Some(name.as_str()?.to_owned())).collect()
}
/// Whether the user chose a filament of a vendor (`Preset::set_visible_from_appconfig`).
pub fn has_filament(desktop: &Desktop, p: &Preset) -> bool {
    let Some(names) = desktop.config.settings["filaments"].as_array() else { return true };
    names.is_empty() || std::iter::once(&p.name).chain(&p.renamed_from).any(|name| names.iter().any(|n| *n == **name))
}
fn store(app: &mut AppConfig, models: &Installed, filaments: &BTreeSet<String>) {
    let mut rows = vec![];
    for (vendor, models) in models {
        for (model, variants) in models.iter().filter(|(_, variants)| !variants.is_empty()) {
            let variants: Vec<_> = variants.iter().cloned().collect();
            let nozzles = escape::escape_strings(&variants);
            rows.push(serde_json::json!({"vendor": vendor, "model": model, "nozzle_diameter": nozzles}));
        }
    }
    app.settings["models"] = rows.into();
    app.settings["filaments"] = filaments.iter().cloned().collect::<Vec<_>>().into();
}
/// Whether a printer of a vendor is installed (`Preset::set_visible_from_appconfig`).
fn visible(p: &Preset, models: &Installed) -> bool {
    let (Some(vendor), Some(model), Some(variant)) = (&p.vendor, p.config.string("printer_model"), variant(p)) else {
        return true;
    };
    let variants = models.get(vendor).and_then(|models| models.get(model));
    variants.is_some_and(|variants| variants.contains(variant))
}
/// Tells which printers are installed.
pub fn is_installed(desktop: &Desktop) -> impl Fn(&Preset) -> bool + use<> {
    let models = installed(&desktop.config);
    move |p| visible(p, &models)
}
/// `get_preferred_printer_model`: the first printer that was not there before.
fn preferred(new: &Installed, old: &Installed, b: Option<&PresetBundle>) -> Option<(String, String, String)> {
    let vendors = new.iter().filter(|(v, _)| *v == CUSTOM).chain(new.iter().filter(|(v, _)| *v != CUSTOM));
    for (vendor, models) in vendors {
        for (model, variants) in models {
            let Some(mut variant) = variants.first() else { continue };
            if variants.len() > 1 {
                let known = b.and_then(|b| b.vendors.get(vendor)).filter(|v| !v.models.is_empty());
                if let Some(vendor) = known {
                    let listed = vendor.models.get(model).into_iter().flat_map(|m| &m.variants);
                    variant = listed.filter_map(|v| variants.get(v)).next().unwrap_or(variant);
                } else {
                    variant = variants.get(DEFAULT_VARIANT).unwrap_or(variant);
                }
            }
            let added = match old.get(vendor).and_then(|models| models.get(model)) {
                None => Some(variant),
                Some(had) => variants.difference(had).next(),
            };
            if let Some(variant) = added {
                return Some((vendor.clone(), model.clone(), variant.clone()));
            }
        }
    }
    None
}

fn gone(removed: std::io::Result<()>) -> std::io::Result<()> {
    removed.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}
/// Copies a vendor of the program. What an older version left would be loaded in its place.
fn install_vendor(shipped: &Path, folder: &Path, id: &str) -> Result<()> {
    let name = format!("{id}.opc");
    let bytes = fs::read(shipped.join(&name)).map_err(|e| format!("Missing system preset cache {id}: {e}"))?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.persist(folder.join(name))?;
    gone(fs::remove_file(folder.join(format!("{id}.json"))))?;
    gone(fs::remove_dir_all(folder.join(id)))?;
    Ok(())
}

impl Settings {
    /// `install_vendor_bundles_from_resources`
    fn install_vendors<'a>(&self, root: &Path, vendors: impl Iterator<Item = &'a String>) -> Result<()> {
        let folder = self.profiles.data.as_ref().ok_or("Missing data directory")?.join("system");
        fs::create_dir_all(&folder)?;
        for id in std::iter::once(LIBRARY).chain(vendors.map(String::as_str)) {
            let has = |ext: &str| folder.join(format!("{id}.{ext}")).is_file();
            if !has("opc") && !has("json") {
                install_vendor(&root.join("profiles"), &folder, id)?;
            }
        }
        Ok(())
    }
    /// `check_installed_vendor_profiles`: installs the vendors in use that are missing, damaged or older than
    /// those of the program, and removes the other vendors of the program.
    pub fn renew_vendors(&self, root: &Path, app: &AppConfig) -> Result<()> {
        let folder = self.profiles.data.as_ref().ok_or("Missing data directory")?.join("system");
        let (shipped, models) = (root.join("profiles"), installed(app));
        fs::create_dir_all(&folder)?;
        let renew = |id: &str| -> Result<()> {
            if ![CUSTOM, LIBRARY].contains(&id) && !models.contains_key(id) {
                for ext in ["json", "opc"] {
                    gone(fs::remove_file(folder.join(format!("{id}.{ext}"))))?;
                }
                gone(fs::remove_dir_all(folder.join(id)))?;
            } else {
                let have = vendor_version(&folder, id);
                if have.is_none() || have < vendor_version(&shipped, id) {
                    install_vendor(&shipped, &folder, id)?;
                }
            }
            Ok(())
        };
        // One vendor that fails does not keep the others from being renewed.
        let mut result = Ok(());
        for id in vendor_names(&shipped)? {
            result = result.and(renew(&id));
        }
        result
    }
}
impl App {
    pub fn start_guide(&mut self, page: Page, only: bool) {
        let Some(data) = &self.settings.profiles.data else { return };
        self.settings.profiles.wizard = Some(Guide::new(page, only, data, &self.root, &self.desktop.config));
    }
    /// Adds filaments for installed printers that have none.
    pub fn complete_filaments(&mut self) -> Result<()> {
        let Some(b) = &self.settings.bundle else { return Ok(()) };
        let (models, mut names) = (installed(&self.desktop.config), filaments(&self.desktop.config));
        let more = b.default_filaments(|p| visible(p, &models), &names);
        if !more.is_subset(&names) {
            names.extend(more);
            self.desktop.save_with(|app| {
                store(app, &models, &names);
                Ok(())
            })?;
        }
        Ok(())
    }
    /// Presets with changes that are not saved.
    fn unsaved_kinds(&self) -> Vec<Kind> {
        let Some(b) = &self.settings.bundle else { return vec![] };
        Kind::ALL.into_iter().filter(|kind| b.collection(*kind).current_is_dirty()).collect()
    }
    /// `apply_config`: installs the choice and loads the presets again. `keep` takes unsaved changes over.
    fn install_choice(&mut self, models: &Installed, names: &BTreeSet<String>, keep: bool) -> Result<()> {
        let data = self.settings.profiles.data.clone().ok_or("Missing data directory")?;
        let old = installed(&self.desktop.config);
        if *models == old && *names == filaments(&self.desktop.config) {
            return Ok(());
        }
        let target = preferred(models, &old, self.settings.bundle.as_ref());
        let mut edits = vec![];
        if keep && let Some(b) = &self.settings.bundle {
            for kind in Kind::ALL {
                let coll = b.collection(kind);
                let keys = coll.dirty_options();
                if !keys.is_empty() {
                    edits.push((kind, keys, coll.selected()?.config.clone()));
                }
            }
        }
        // AppConfig only records profile selections and a subset of the
        // project settings. Reloading it resets the tower and nozzle maps.
        let previous = if let Some(b) = &self.settings.bundle {
            let mut project = b.project_config.clone();
            let scene = &self.editor.scene.config;
            project.apply_only(
                scene,
                b.project_config.iter().map(|(key, _)| key).filter(|key| scene.has(key)),
                true,
            )?;
            b.printers.selected().ok().map(|p| (p.name.clone(), b.filament_names.clone(), project))
        } else {
            None
        };
        self.settings.install_vendors(&self.root, models.keys())?;
        self.desktop.save_with(|app| {
            store(app, models, names);
            Ok(())
        })?;
        let scene = &mut self.editor.scene;
        self.settings.restore(&data, &self.desktop.config, scene)?;
        self.complete_filaments()?;
        let names = filaments(&self.desktop.config);
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        let wanted = |p: &&Preset| {
            let (vendor, model, nozzle) = target.as_ref().unwrap();
            p.vendor.as_ref() == Some(vendor)
                && p.config.string("printer_model") == Some(model)
                && variant(p) == Some(nozzle)
        };
        let current = b.printers.edited.as_ref();
        let next = match target {
            Some(_) => b.printers.presets.values().find(wanted).map(|p| p.name.clone()),
            None if current.is_some_and(|p| visible(p, models)) => None,
            None => b.printers.presets.values().find(|p| visible(p, models)).map(|p| p.name.clone()),
        };
        if let Some(name) = next {
            b.select_printer(&name)?;
            b.restore_bed(&self.desktop.config)?;
        }
        // The active filament is one that was chosen.
        let machine = b.printers.selected()?;
        if !b.filament_names.first().is_some_and(|name| names.contains(name)) {
            let fits = |p: &&Preset| {
                p.compatible_with(machine) && b.prints.edited.as_ref().is_some_and(|s| p.compatible_with(s))
            };
            if let Some(p) = names.iter().filter_map(|name| b.filaments.find(name)).find(fits) {
                let name = p.name.clone();
                b.filaments.select(&name, true)?;
                if let Some(first) = b.filament_names.first_mut() {
                    *first = name;
                }
            }
        }
        if let Some((printer, filaments, project)) = previous
            && b.printers.selected()?.name == printer
            && b.filament_names == filaments
        {
            b.project_config = project;
        }
        for (kind, keys, c) in edits {
            if let Some(p) = b.collection_mut(kind).edited.as_mut() {
                p.config.apply_only(&c, keys.iter().map(String::as_str), true)?;
            }
        }
        self.settings.profiles.filament = 0;
        self.refresh_profiles()?;
        let scene = &mut self.editor.scene;
        scene.artwork = settings::artwork(&self.root, self.settings.bundle.as_ref().unwrap(), &scene.config);
        self.fit = Some(crate::camera::Fit::Bed);
        Ok(())
    }
    /// One more printer, as if the user had chosen it.
    #[cfg(test)]
    pub fn install_printer(&mut self, vendor: &str, model: &str, nozzle: &str) -> Result<()> {
        let mut models = installed(&self.desktop.config);
        models.entry(vendor.into()).or_default().entry(model.into()).or_default().insert(nozzle.into());
        let names = filaments(&self.desktop.config);
        self.install_choice(&models, &names, false)
    }
    /// `SaveProfile` and what follows after the last page.
    fn finish_guide(&mut self, guide: &Guide, keep: bool) -> Result<()> {
        self.desktop.save_with(|app| {
            app.settings["app"]["region"] = guide.region.clone().into();
            app.settings["app"]["stealth_mode"] = guide.stealth.into();
            app.settings["firstguide"]["finish"] = true.into();
            Ok(())
        })?;
        self.install_choice(&guide.catalogue.installed(), &guide.catalogue.chosen_filaments(), keep)
    }
    /// Closing the guide without any printer installs a generic one.
    fn cancel_guide(&mut self) -> Result<()> {
        if self.settings.bundle.as_ref().is_some_and(|b| b.printers.edited.is_some()) {
            return Ok(());
        }
        let mut models = installed(&self.desktop.config);
        let custom = models.entry(CUSTOM.into()).or_default();
        custom.entry(DEFAULT_MODEL.into()).or_default().insert(DEFAULT_VARIANT.into());
        self.install_choice(&models, &BTreeSet::new(), false)
    }
}
fn stealth(app: &AppConfig) -> bool {
    let value = &app.settings["app"]["stealth_mode"];
    value == true || matches!(value.as_str(), Some("true" | "1"))
}

#[cfg(test)]
mod tests;
