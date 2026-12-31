//! Plater background processing. Pass a private project snapshot to our own
//! CLI so validation, warnings, preset loading and export use one code path.
mod archive;
mod history;
mod input;
use crate::{Language, preview::plates::Card, scene::Scene};
pub use history::{Before, History};
pub use input::{Input, complete, labels};
use orca_gcode_viewer::Preview;
use orca_project::{Project, SaveStrategy, store_bbs_3mf};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
};
use tempfile::{NamedTempFile, TempDir};

pub fn save_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.persist_noclobber(path).map_err(|e| e.to_string())?;
    Ok(())
}
impl Scene {
    #[cfg(test)]
    pub fn project(&self) -> Result<Vec<u8>, String> {
        self.project_bytes(false)
    }
    #[cfg(test)]
    pub fn project_bytes(&self, pictures: bool) -> Result<Vec<u8>, String> {
        self.project_snapshot(pictures, None)
    }
    /// Plater collects the current project presets when it writes a 3MF.
    /// The input archive only describes the presets at the time it was opened.
    pub fn project_snapshot(
        &self,
        pictures: bool,
        bundle: Option<&orca_presets::PresetBundle>,
    ) -> Result<Vec<u8>, String> {
        self.project_snapshot_with_strategy(pictures, bundle, SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH)
    }
    pub(super) fn project_snapshot_with_strategy(
        &self,
        pictures: bool,
        bundle: Option<&orca_presets::PresetBundle>,
        strategy: SaveStrategy,
    ) -> Result<Vec<u8>, String> {
        let mut p = self.saved(pictures)?;
        if let Some(bundle) = bundle {
            p.presets = bundle.project_embedded_presets().map_err(|e| e.to_string())?;
        }
        store_bbs_3mf(&p, strategy).map_err(|e| e.to_string())
    }
    /// The project as it is written into a file.
    pub fn saved(&self, pictures: bool) -> Result<Project, String> {
        let mut p = Project {
            model: self.model.clone(),
            config: self.config.clone(),
            plates: self.plates.store_to_3mf_structure()?,
            ..Default::default()
        };
        if let Some(source) = &self.original {
            p.metadata.clone_from(&source.metadata);
            p.presets.clone_from(&source.presets);
            p.parts.clone_from(&source.parts);
        }
        if let Some(bytes) = &self.cad {
            p.parts.insert(crate::design::RECIPE.into(), (**bytes).clone());
        }
        self.details.apply(&mut p);
        if pictures {
            for (i, plate) in self.plates.plates.iter().enumerate() {
                let bed = plate.get_build_volume(false);
                p.render_plate(i, [bed.min, bed.max], orca_project::thumbnails::SaveMode::Project, false);
            }
        }
        Ok(p)
    }
}

pub struct Conflict {
    pub plate: usize,
    pub height: f32,
    pub names: [String; 2],
    pub layer: usize,
}

pub type Processor<'a> = dyn FnMut(&Path) -> Result<(), String> + 'a;

pub(super) fn printer_archive(
    gcode: &Path,
    file: &mut fs::File,
    current: usize,
    process: Option<&mut Processor<'_>>,
) -> Result<(), String> {
    archive::selected(&gcode.with_file_name("sliced.gcode.3mf"), file, current + 1, archive::Scope::Printer, process)
}

pub enum Export {
    Gcode,
    Plate,
    All,
}

pub struct Output {
    pub conflicts: Vec<Conflict>,
    checks: BTreeMap<usize, orca_export::check::PreviewCheck>,
    /// Refreshed PA commands by zero-based plate index.
    pub patterns: BTreeMap<usize, orca_model::custom_gcode::Info>,
    pub warnings: String,
    dir: Arc<TempDir>,
    plates: Vec<usize>,
    // A later single-plate job may share an earlier batch directory with several plates.
    retained: BTreeMap<usize, Arc<TempDir>>,
    pub names: BTreeMap<usize, Result<String, String>>,
    /// The finished prime towers by plate number, as triangles.
    pub towers: Vec<(usize, Vec<[[f32; 3]; 3]>)>,
    /// The whole project was sliced, not one plate.
    pub all: bool,
    /// Gaps and scarf joints of all seams by plate number. The toolpaths alone don't tell them.
    seams: BTreeMap<usize, f32>,
    /// What each plate was sliced from.
    pub inputs: BTreeMap<usize, Input>,
    /// What the archives call the plates.
    pub labels: input::Labels,
    /// What the plate toolbar shows of each plate.
    cards: BTreeMap<usize, Card>,
    /// The toolpaths of the selected plate, until Preview takes them.
    preview: RefCell<Option<(usize, Box<Preview>)>>,
}
fn open(path: &Path, plate: usize, seam: f32) -> Result<Preview, String> {
    let mut preview = Preview::open(path, plate).map_err(|e| e.to_string())?;
    preview.set_seams(seam);
    Ok(preview)
}
impl Output {
    /// What slicing warned about, each message once.
    pub fn warned(&self) -> Vec<&str> {
        let mut lines = vec![];
        for line in self.warnings.lines() {
            let line = line.strip_prefix("Serious warning:").unwrap_or(line).trim();
            if !line.is_empty() && !lines.contains(&line) {
                lines.push(line);
            }
        }
        lines
    }
    pub(crate) fn new(dir: TempDir, plates: Vec<usize>, all: bool) -> Self {
        Self {
            dir: Arc::new(dir),
            plates,
            all,
            conflicts: vec![],
            checks: Default::default(),
            patterns: Default::default(),
            warnings: String::new(),
            retained: Default::default(),
            names: Default::default(),
            towers: vec![],
            seams: Default::default(),
            inputs: Default::default(),
            labels: Default::default(),
            cards: Default::default(),
            preview: Default::default(),
        }
    }
    /// The toolpaths of a plate by its number.
    pub fn preview(&self, plate: usize) -> Result<Preview, String> {
        if let Some(preview) = self.preview.borrow_mut().take_if(|p| p.0 == plate) {
            return Ok(*preview.1);
        }
        open(&self.path(plate - 1), plate, self.seam(plate))
    }
    pub fn card(&self, plate: usize) -> Result<Card, String> {
        self.cards.get(&plate).map_or_else(|| Ok(Card::from_preview(&self.preview(plate)?)), |card| Ok(card.clone()))
    }
    fn seam(&self, plate: usize) -> f32 {
        self.seams.get(&plate).copied().unwrap_or_default()
    }
    /// Reads the finished toolpaths before the window needs them.
    fn read(&mut self, current: usize, control: &Mutex<Control>) -> Result<(), String> {
        let sources: Vec<_> = self.plates.iter().map(|&p| (p, self.path(p - 1), self.seam(p))).collect();
        for sources in sources.chunks(2) {
            if control.lock().unwrap().cancelled {
                return Err("Slicing cancelled".into());
            }
            let read = std::thread::scope(|scope| {
                let open = |(plate, path, seam): &(usize, PathBuf, f32)| {
                    let preview = open(path, *plate, *seam)?;
                    let layers: Vec<_> = preview.layers.iter().map(|l| l.z).collect();
                    let card = Card::from_preview(&preview);
                    Ok((*plate, layers, card, (*plate == current).then_some(preview)))
                };
                let threads: Vec<_> = sources.iter().map(|source| scope.spawn(move || open(source))).collect();
                threads.into_iter().map(|t| t.join().unwrap()).collect::<Result<Vec<_>, String>>()
            })?;
            for (plate, layers, card, preview) in read {
                // GCodeViewer::load uses the layers actually written, including Z offsets.
                for conflict in self.conflicts.iter_mut().filter(|c| c.plate == plate) {
                    conflict.layer = layers.partition_point(|&z| z <= conflict.height);
                }
                self.cards.insert(plate, card);
                if let Some(preview) = preview {
                    self.preview = RefCell::new(Some((plate, Box::new(preview))));
                }
            }
        }
        Ok(())
    }
    pub fn path(&self, current: usize) -> std::path::PathBuf {
        let dir = self.retained.get(&(current + 1)).unwrap_or(&self.dir);
        dir.path().join(format!("plate_{}.gcode", current + 1))
    }
    /// The numbers of the plates with a result.
    pub fn finished(&self) -> Vec<usize> {
        self.plates.iter().chain(self.retained.keys()).copied().collect()
    }
    pub fn contains(&self, current: usize) -> bool {
        self.plates.contains(&(current + 1)) || self.retained.contains_key(&(current + 1))
    }
    /// A finished slice usable for printing. Like `contains`, takes a zero-based plate index.
    pub fn ready(&self, plate: usize) -> bool {
        self.contains(plate) && self.check(plate).is_none_or(orca_export::check::PreviewCheck::ready)
    }
    pub fn check(&self, plate: usize) -> Option<&orca_export::check::PreviewCheck> {
        self.checks.get(&(plate + 1))
    }
    pub fn all_ready(&self) -> bool {
        self.all && self.finished().into_iter().all(|plate| self.ready(plate - 1))
    }
    pub fn invalidate_plate(&mut self, current: usize) {
        let plate = current + 1;
        self.all = false;
        self.plates.retain(|&p| p != plate);
        self.retained.remove(&plate);
        self.names.remove(&plate);
        self.seams.remove(&plate);
        self.inputs.remove(&plate);
        self.cards.remove(&plate);
        self.preview.get_mut().take_if(|p| p.0 == plate);
        self.conflicts.retain(|c| c.plate != plate);
        self.checks.remove(&plate);
        self.towers.retain(|(p, _)| *p != plate);
    }
    pub fn keep_other_plates(&mut self, old: Self) {
        let dir = old.dir;
        self.retained = old.retained;
        for plate in old.plates {
            self.retained.insert(plate, dir.clone());
        }
        self.retained.retain(|p, _| !self.plates.contains(p));
        self.names.extend(old.names.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
        self.inputs.extend(old.inputs.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
        self.seams.extend(old.seams.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
        self.cards.extend(old.cards.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
        self.towers.extend(old.towers.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
        self.conflicts.extend(old.conflicts.into_iter().filter(|c| self.retained.contains_key(&c.plate)));
        self.checks.extend(old.checks.into_iter().filter(|(p, _)| self.retained.contains_key(p)));
    }
    /// Writes new names of plates into the archives. The G-code stays as it is.
    pub fn relabel(&mut self, labels: input::Labels) -> Result<(), String> {
        if self.labels == labels {
            return Ok(());
        }
        let plates = self.finished();
        let packages: BTreeSet<_> = plates
            .iter()
            .map(|p| self.path(p - 1).with_file_name("sliced.gcode.3mf"))
            .filter(|p| p.is_file())
            .collect();
        for package in packages {
            archive::relabel(&package, &labels)?;
        }
        self.labels = labels;
        Ok(())
    }
    /// Give the upload worker an independent handle at byte zero, even when the
    /// user starts another slice immediately after clicking Print.
    pub fn upload(
        &self,
        current: usize,
        bundle: bool,
        process: Option<&mut Processor<'_>>,
    ) -> Result<fs::File, String> {
        use std::io::Seek;
        if !self.contains(current) {
            return Err("Slice again before export".into());
        }
        let path = self.path(current);
        if bundle {
            let mut file = tempfile::tempfile().map_err(|e| e.to_string())?;
            printer_archive(&path, &mut file, current, process)?;
            file.rewind().map_err(|e| e.to_string())?;
            return Ok(file);
        }
        let Some(process) = process else {
            return fs::File::open(path).map_err(|e| e.to_string());
        };
        let tmp = tempfile::Builder::new().suffix(".gcode").tempfile().map_err(|e| e.to_string())?.into_temp_path();
        fs::copy(path, &tmp).map_err(|e| e.to_string())?;
        process(&tmp)?;
        fs::File::open(&tmp).map_err(|e| e.to_string())
    }
    pub fn all_printer_archive(&self, current: usize) -> Result<NamedTempFile, String> {
        if !self.all_ready() || !self.contains(current) {
            return Err("Slice again before printing".into());
        }
        let package = self.path(current).with_file_name("sliced.gcode.3mf");
        let mut file =
            tempfile::Builder::new().suffix(".gcode.3mf").tempfile_in(self.dir.path()).map_err(|e| e.to_string())?;
        archive::selected(&package, file.as_file_mut(), current + 1, archive::Scope::PrinterAll, None)?;
        Ok(file)
    }

    /// The folder of a plate's files, which stays as long as it is held.
    pub fn hold(&self, current: usize) -> Arc<TempDir> {
        self.retained.get(&(current + 1)).unwrap_or(&self.dir).clone()
    }
    pub fn exportable(&self, kind: &Export, current: usize) -> bool {
        match kind {
            Export::Gcode => self.contains(current),
            Export::Plate => self.ready(current),
            Export::All => self.contains(current) && self.all_ready(),
        }
    }
}
/// Writes the archive of a sliced plate, or of all, that lies beside its G-code.
pub fn export_archive(
    gcode: &Path,
    path: &Path,
    current: usize,
    all: bool,
    process: &mut Processor<'_>,
) -> Result<(), String> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(folder).map_err(|e| e.to_string())?;
    let scope = if all { archive::Scope::All } else { archive::Scope::Plate };
    archive::selected(
        &gcode.with_file_name("sliced.gcode.3mf"),
        file.as_file_mut(),
        current + 1,
        scope,
        Some(process),
    )?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
/// Bambu printers get their G-code post-processed where it lies, so that Preview shows the result.
fn post_process(dir: &TempDir, plates: &[usize], scene: &Scene, cat: Option<&Language>) -> Result<(), String> {
    let Some(cat) = cat else { return Ok(()) };
    for plate in plates {
        let mut config = scene.config.clone();
        config.apply(&scene.plates.plates[plate - 1].config, false).map_err(|e| e.to_string())?;
        // The plug-ins live in the window and work on what is exported.
        config.set("slicing_pipeline_plugin", orca_config::Value::Strings(vec![])).map_err(|e| e.to_string())?;
        let mut path = dir.path().join(format!("plate_{plate}.gcode"));
        let mut name = path.to_string_lossy().into_owned();
        let tr = |text: &str| cat.tr(text).to_owned();
        let none = |_: &[String], _: &Path, _: &str, _: &str, _: &orca_config::DynamicConfig| Ok(());
        orca_gcode::post::run_post_process_scripts(&mut path, false, "File", &mut name, &config, &tr, none)
            .map_err(|e| e.0)?;
    }
    archive::refresh(&dir.path().join("sliced.gcode.3mf"), plates)
}
pub enum Event {
    Postprocess(String),
    Lifecycle(String),
    Slicing,
    Progress(usize, u32, String),
    PlateChecked(usize, bool),
    Done(Box<Result<Output, String>>),
}
/// What a job knows besides the scene.
#[derive(Default)]
pub struct Options {
    pub inventory: Option<orca_slicer::print::grouping::AmsSlots>,
    pub filename_base: String,
    pub allow_mixed_temperatures: bool,
    pub before: BTreeMap<usize, Before>,
    /// Set when scripts change the G-code as soon as it is there. Their messages are in this language.
    pub scripts: Option<Language>,
}
pub struct Job {
    pub all: bool,
    pub revision: (u64, usize),
    /// The plates it slices, by number.
    pub inputs: BTreeMap<usize, Input>,
    pub labels: input::Labels,
    pub events: mpsc::Receiver<Event>,
    pub progress: Option<(usize, u32, String)>,
    /// Completed plates and whether their toolpaths are printable, by one-based number.
    pub checked: BTreeMap<usize, bool>,
    control: Arc<Mutex<Control>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
struct Control {
    cancelled: bool,
    child: Option<Child>,
}

fn progress(line: &str) -> Option<Event> {
    let mut fields = line.strip_prefix("ORCA_PROGRESS ")?.splitn(3, ' ');
    Some(Event::Progress(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.to_owned()))
}

fn slice(
    scene: Scene,
    mut command: Command,
    tx: &mpsc::Sender<Event>,
    all: bool,
    options: Options,
    control: &Mutex<Control>,
) -> Result<Output, String> {
    let Options { inventory, filename_base, before, scripts, .. } = options;
    let dir = tempfile::Builder::new().prefix("orca-gui-").tempdir().map_err(|e| e.to_string())?;
    if scene.calibration.is_some() {
        tx.send(Event::Slicing).map_err(|e| e.to_string())?;
        let check = || {
            if control.lock().unwrap().cancelled { Err("Slicing cancelled".to_owned()) } else { Ok(()) }
        };
        check()?;
        let range = if all { 0..scene.plates.plates.len() } else { scene.current..scene.current + 1 };
        let mut project = orca_project::Project {
            model: scene.model.clone(),
            config: scene.config.clone(),
            plates: scene.plates.store_to_3mf_structure()?,
            export_plate: (!all).then_some(scene.current),
            ..Default::default()
        };
        let mut patterns = BTreeMap::new();
        let mut names = BTreeMap::new();
        let mut seams = BTreeMap::new();
        let mut plates = vec![];
        let mut warnings = String::new();
        for current in range {
            let part = &scene.plates.plates[current];
            if all && part.instances().next().is_none() {
                continue;
            }
            let plate = current + 1;
            let got = crate::calibration::slice(&scene, current, &filename_base, inventory.clone(), |p, text| {
                check()?;
                tx.send(Event::Progress(plate, p, text.into())).map_err(|e| e.to_string())
            })?;
            check()?;
            for warning in got.postprocess {
                let _ = tx.send(Event::Postprocess(warning));
            }
            if plates.is_empty() {
                project.config = got.config;
            }
            project.plates[current].sliced = Some(got.sliced);
            project.plates[current].settings.insert("gcode_file".into(), format!("Metadata/plate_{plate}.gcode"));
            if let Some(pattern) = got.pattern {
                project.model.plates_custom_gcodes.insert(current, pattern.clone());
                patterns.insert(current, pattern);
            }
            let bed = part.get_build_volume(false);
            project.render_plate(current, [bed.min, bed.max], orca_project::thumbnails::SaveMode::Sliced, false);
            save_new(&dir.path().join(format!("plate_{plate}.gcode")), got.gcode.as_bytes())?;
            plates.push(plate);
            if all {
                let _ = tx.send(Event::PlateChecked(plate, true));
            }
            seams.insert(plate, got.seams);
            names.insert(plate, got.filename);
            if !got.warnings.is_empty() {
                if !warnings.is_empty() {
                    warnings.push('\n');
                }
                warnings.push_str(&got.warnings);
            }
        }
        if plates.is_empty() {
            return Err("Nothing to slice on this plate".into());
        }
        use orca_project::SaveStrategy as Save;
        let archive = orca_project::store_bbs_3mf(&project, Save::WITH_GCODE | Save::SKIP_MODEL | Save::SILENCE)
            .map_err(|e| e.to_string())?;
        check()?;
        save_new(&dir.path().join("sliced.gcode.3mf"), &archive)?;
        post_process(&dir, &plates, &scene, scripts.as_ref())?;
        let mut output = Output { patterns, names, warnings, seams, ..Output::new(dir, plates, all) };
        output.read(scene.current + 1, control)?;
        return Ok(output);
    }
    let path = dir.path().join("project.3mf");
    let mut scene = scene.clone();
    crate::nozzles::seed(&mut scene.config);
    let flags = SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH | SaveStrategy::EXACT;
    save_new(&path, &scene.project_snapshot_with_strategy(false, None, flags)?)?;
    let plate = scene.current + 1;
    let stdout = dir.path().join("stdout");
    command.env_remove("ORCA_GUI_AMS_SLOTS");
    if let Some(inventory) = inventory {
        let path = dir.path().join("ams-slots.json");
        save_new(&path, &serde_json::to_vec(&inventory).map_err(|e| e.to_string())?)?;
        command.env("ORCA_GUI_AMS_SLOTS", path);
    }
    let older = dir.path().join("before.json");
    save_new(&older, &serde_json::to_vec(&before).map_err(|e| e.to_string())?)?;
    command.env("ORCA_GUI_BEFORE", older);
    command.env("ORCA_GUI_THUMBNAIL_SIZES", scene.config.string("thumbnails").unwrap_or_default());
    // Project settings serialize decimal coordinates for 3MF. The slice worker needs the live
    // positions so that a value close to a G-code rounding boundary keeps its original side.
    let positions = ["wipe_tower_x", "wipe_tower_y"].map(|key| scene.config.floats(key).unwrap_or_default());
    command.env("ORCA_GUI_TOWER_POSITIONS", serde_json::to_string(&positions).map_err(|e| e.to_string())?);
    let stderr = {
        let mut state = control.lock().unwrap();
        if state.cancelled {
            return Err("Slicing cancelled".into());
        }
        let mut child = command
            .env("ORCA_GUI_FILENAME_BASE", filename_base)
            .env("ORCA_GUI_PROGRESS", "1")
            .env("ORCA_GUI_CONFLICTS", "1")
            .env("ORCA_GUI_CHECKS", "1")
            .env("ORCA_GUI_THUMBNAILS", "1")
            .stdout(fs::File::create(&stdout).map_err(|e| e.to_string())?)
            .stderr(Stdio::piped())
            .current_dir(dir.path())
            .arg("--slice")
            .arg(if all { 0 } else { plate }.to_string())
            .args(["--export-3mf", "sliced.gcode.3mf"])
            .arg("--outputdir")
            .arg(dir.path())
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        let stderr = child.stderr.take().unwrap();
        state.child = Some(child);
        stderr
    };
    let mut names = BTreeMap::new();
    let mut warnings = String::new();
    let mut towers = vec![];
    let mut seams = BTreeMap::new();
    let mut conflicts = vec![];
    let mut checks = BTreeMap::new();
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if let Some(event @ ("SliceStarted" | "SliceGeometryFinished" | "GCodeExportStarted" | "GCodeExportFinished")) =
            line.strip_prefix("ORCA_LIFECYCLE ")
        {
            let _ = tx.send(Event::Lifecycle(event.into()));
        } else if let Some((plate, shape)) = line.strip_prefix("ORCA_TOWER ").and_then(|v| v.split_once(' ')) {
            towers.extend(plate.parse().ok().zip(serde_json::from_str(shape).ok()));
        } else if let Some(warning) = line.strip_prefix("ORCA_POSTPROCESS ").and_then(|s| serde_json::from_str(s).ok())
        {
            let _ = tx.send(Event::Postprocess(warning));
        } else if let Some(details) = line.strip_prefix("ORCA_FILENAME ")
            && let Ok((plate, name)) = serde_json::from_str::<(usize, Result<String, String>)>(details)
        {
            names.insert(plate, name);
        } else if let Some(seam) = line.strip_prefix("ORCA_SEAMS ").and_then(|s| serde_json::from_str(s).ok()) {
            let (plate, length): (usize, f32) = seam;
            seams.insert(plate, length);
        } else if let Some(details) = line.strip_prefix("ORCA_CONFLICT ") {
            conflicts.push(serde_json::from_str::<(usize, f32, [String; 2])>(details));
        } else if let Some((plate, check)) =
            line.strip_prefix("ORCA_SLICE_CHECK ").and_then(|v| serde_json::from_str(v).ok())
        {
            let check: orca_export::check::PreviewCheck = check;
            let _ = tx.send(Event::PlateChecked(plate, check.ready()));
            checks.insert(plate, check);
        } else if let Some(event) = progress(&line) {
            let _ = tx.send(event);
        } else {
            warnings.push_str(&line);
            warnings.push('\n');
        }
    }
    let mut child = control.lock().unwrap().child.take().unwrap();
    let status = child.wait().map_err(|e| e.to_string())?;
    if control.lock().unwrap().cancelled {
        return Err("Slicing cancelled".into());
    }

    let report = fs::read(dir.path().join("result.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .unwrap_or_default();
    if !status.success() {
        return Err(format!(
            "{}\n{}\n{}",
            report["error_string"].as_str().unwrap_or("Slice failed"),
            warnings,
            fs::read_to_string(stdout).unwrap_or_default()
        ));
    }

    if let Some(items) = report["warnings"].as_array() {
        for item in items {
            warnings.push_str(item["text"].as_str().or_else(|| item.as_str()).unwrap_or(&item.to_string()));
            warnings.push('\n');
        }
    }
    if let Some(items) = report["sliced_plates"].as_array() {
        for item in items {
            warnings.push_str(item["warning_message"].as_str().unwrap_or_default());
        }
    }
    let plates: Vec<_> =
        (1..=scene.plates.plates.len()).filter(|n| dir.path().join(format!("plate_{n}.gcode")).is_file()).collect();
    if plates.is_empty() {
        return Err("Slice produced no G-code".into());
    }
    if plates.iter().any(|plate| !checks.contains_key(plate)) {
        return Err("Missing checks for finished G-code".into());
    }
    post_process(&dir, &plates, &scene, scripts.as_ref())?;
    let mut output = Output { names, warnings, towers, seams, checks, ..Output::new(dir, plates, all) };
    for details in conflicts {
        let (plate, height, names) = details.map_err(|e| e.to_string())?;
        if !output.plates.contains(&plate) {
            return Err("Missing preview for conflicting paths".into());
        }
        output.conflicts.push(Conflict { plate, height, names, layer: 0 });
    }
    output.read(plate, control)?;
    Ok(output)
}
impl Job {
    pub fn cancelled(&self) -> bool {
        self.control.lock().unwrap().cancelled
    }

    pub fn cancel(&self) {
        let mut state = self.control.lock().unwrap();
        state.cancelled = true;
        if let Some(child) = &mut state.child {
            let _ = child.kill();
        }
    }
    #[cfg(test)]
    pub fn start(scene: Scene, revision: u64, exe: PathBuf, all: bool) -> Self {
        Self::with_options(scene, revision, exe, all, Options::default())
    }

    pub fn with_options(scene: Scene, revision: u64, exe: PathBuf, all: bool, options: Options) -> Self {
        let (tx, events) = mpsc::channel();
        let revision = (revision, scene.current);
        let control = Arc::new(Mutex::new(Control::default()));
        let handle = control.clone();
        let worker = std::thread::spawn(move || {
            let mut command = Command::new(exe);
            if options.allow_mixed_temperatures {
                command.arg("--allow-mix-temp");
            }
            let result = slice(scene, command, &tx, all, options, &handle);
            let _ = tx.send(Event::Done(Box::new(result)));
        });
        Self {
            all,
            revision,
            inputs: Default::default(),
            labels: Default::default(),
            events,
            progress: None,
            checked: Default::default(),
            control,
            worker: Some(worker),
        }
    }
}

// Finish an in-flight export before dropping its private directory on exit.
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_equal_those_of_the_original() {
        use orca_project::thumbnails::{Scene as Pictures, View};
        let mut editor = crate::Editor::default();
        editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        let colors = orca_config::Value::Strings(vec!["#26A69A".into()]);
        editor.scene.config.set("filament_colour", colors).unwrap();
        let mut scene = Pictures::default();
        scene.add(&editor.scene.model.objects[0], 0, &editor.scene.config, false);
        for size in [48, 96, 160] {
            let file = std::fs::read(format!("../../oracle/thumbnails/cube_{size}.png")).unwrap();
            let ours = scene.render(size, size, View::Plate, [[0.; 3]; 2]).to_png();
            let [ours, theirs] = [ours, file].map(|png| image::load_from_memory(&png).unwrap().into_rgba8());
            let differs = ours.enumerate_pixels().filter(|&(x, y, p)| p != theirs.get_pixel(x, y)).collect::<Vec<_>>();
            assert!(differs.is_empty(), "{size}: {differs:?}");
        }
    }

    #[test]
    fn sidebar_switch_uses_finished_toolpaths() {
        use eframe::egui;
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("add_plate").unwrap();
        app.editor.command("add_plate").unwrap();
        let out = Output::new(tempfile::tempdir().unwrap(), vec![1, 2], true);
        for (i, name) in ["small", "offset"].iter().enumerate() {
            std::fs::copy(format!("../gcode-viewer/tests/{name}.gcode"), out.path(i)).unwrap();
        }
        app.home = false;
        app.editor.scene.current = 0;
        app.preview.sliced(&out, &app.editor).unwrap();
        app.output = Some(((app.editor.revision, 0), out));
        let path = root.path().join("toolpaths.obj");
        app.write_file("export_toolpaths", &path).unwrap();
        let first = std::fs::read(&path).unwrap();
        let ctx = egui::Context::default();
        let draw = |app: &mut crate::App| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.show_preview(ui, None));
            });
        };
        app.editor.scene.current = 1;
        draw(&mut app);
        assert!(app.enabled("export_toolpaths"));
        app.write_file("export_toolpaths", &path).unwrap();
        let second = std::fs::read(&path).unwrap();
        assert!(first != second, "export still shows plate one");
        app.preview.sliced(&app.output.as_ref().unwrap().1, &app.editor).unwrap();
        app.write_file("export_toolpaths", &path).unwrap();
        assert!(second == std::fs::read(&path).unwrap());
        app.editor.scene.current = 2;
        draw(&mut app);
        assert!(!app.enabled("export_toolpaths"));
        assert!(app.write_file("export_toolpaths", &path).is_err());
        app.editor.scene.current = 0;
        draw(&mut app);
        app.write_file("export_toolpaths", &path).unwrap();
        assert!(first == std::fs::read(&path).unwrap());
        assert!(app.job.is_none());
        app.editor.revision += 1;
        draw(&mut app);
        assert!(!app.enabled("export_toolpaths"));
        assert!(app.write_file("export_toolpaths", &path).is_err());
    }

    #[test]
    fn reslicing_one_plate_invalidates_only_its_own_paths() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("add_plate").unwrap();
        let out = Output::new(tempfile::tempdir().unwrap(), vec![1, 2], true);
        for i in 0..2 {
            fs::copy("../gcode-viewer/tests/small.gcode", out.path(i)).unwrap();
        }
        let other = out.path(1);
        app.home = false;
        app.editor.scene.current = 0;
        app.preview.sliced(&out, &app.editor).unwrap();
        app.output = Some(((app.editor.revision, 0), out));
        app.start_slicing("slice_plate");
        app.job.as_ref().unwrap().cancel();
        drop(app.job.take());
        app.editor.scene.current = 1;
        assert!(app.enabled("export_sliced_file"), "cancel discarded the other plate");
        assert!(other.exists());
        assert!(!app.enabled("export_all_archive"));
        app.editor.scene.current = 0;
        assert!(!app.enabled("export_sliced_file"));
        assert!(!app.enabled("export_toolpaths"));
    }

    #[test]
    fn a_plate_with_a_new_command_is_not_shown_as_another() {
        use eframe::egui;

        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("add_plate").unwrap();
        let out = Output::new(tempfile::tempdir().unwrap(), vec![1, 2], true);
        for plate in 0..2 {
            fs::copy("../gcode-viewer/tests/small.gcode", out.path(plate)).unwrap();
        }
        app.output = Some(((app.editor.revision, 0), out));
        let ctx = egui::Context::default();
        let show = |app: &mut crate::App, plate| {
            app.editor.scene.current = plate;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.show_preview(ui, None));
            });
            app.preview.plate
        };
        assert_eq!(show(&mut app, 0), 1);
        // A command on the first plate keeps its old paths in view.
        app.editor
            .edit(|s| {
                s.model.plates_custom_gcodes.entry(0).or_default().check_mode();
                Ok(())
            })
            .unwrap();
        app.preview.stale = Some((app.editor.revision, 0));
        assert_eq!([show(&mut app, 0), show(&mut app, 1), show(&mut app, 0)], [1, 2, 1]);
    }

    #[test]
    fn completed_but_unprintable_plate_keeps_its_raw_export() {
        use eframe::egui;

        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("add_plate").unwrap();
        let mut out = Output::new(tempfile::tempdir().unwrap(), vec![1, 2], true);
        out.checks
            .insert(1, orca_export::check::PreviewCheck { first_layer_incompatible: vec![0], ..Default::default() });
        for plate in 0..2 {
            fs::copy("../gcode-viewer/tests/small.gcode", out.path(plate)).unwrap();
        }
        app.editor.scene.current = 0;
        app.output = Some(((app.editor.revision, 0), out));
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.show_preview(ui, None));
        });
        assert_eq!(app.plate_items()[0].state, crate::preview::plates::State::Failed);
        assert!(app.sliced());
        assert!(!app.enabled("print_plate"));
        assert!(crate::device::printable(&app.output, &app.editor).is_none());
        assert!(!app.enabled("export_gcode"));
        assert!(!app.enabled("export_sliced_file"));
        assert!(app.enabled("export_toolbar_gcode"));
        let saved = root.path().join("plate.gcode");
        app.write_file("export_toolbar_gcode", &saved).unwrap();
        assert!(saved.is_file());
        app.editor.scene.current = 1;
        assert!(crate::device::printable(&app.output, &app.editor).is_some());
        assert!(app.enabled("export_sliced_file"));
        assert!(!app.enabled("export_all_archive"));

        let (_, old) = app.output.take().unwrap();
        let mut next = Output::new(tempfile::tempdir().unwrap(), vec![2], false);
        next.keep_other_plates(old);
        assert!(next.contains(0));
        assert!(!next.ready(0));
        next.invalidate_plate(0);
        assert!(next.check(0).is_none());
    }

    #[test]
    fn an_edit_drops_only_the_results_that_it_touches() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.editor.load(cube).unwrap();
        app.editor.command("add_plate").unwrap();
        app.editor.scene.current = 1;
        app.editor.load(cube).unwrap();
        let places = [0, 1].map(|i| app.editor.scene.plates.plates[i].instances().count());
        assert_eq!(places, [1, 1]);
        let kept = |app: &mut crate::App, edit: &dyn Fn(&mut Scene)| {
            let mut out = Output::new(tempfile::tempdir().unwrap(), vec![1, 2], true);
            out.inputs = [1, 2].map(|i| (i, Input::new(&app.editor.scene, i - 1).unwrap())).into();
            app.output = Some(((app.editor.revision, 0), out));
            app.editor
                .edit(|s| {
                    edit(s);
                    Ok(())
                })
                .unwrap();
            app.keep_results();
            let ((revision, _), out) = app.output.as_ref().unwrap();
            assert_eq!(*revision, app.editor.revision);
            assert!(!out.all || out.contains(0) && out.contains(1));
            [out.contains(0), out.contains(1)]
        };
        assert_eq!(kept(&mut app, &|s| s.model.objects[0].name = "Renamed".into()), [true, true]);
        assert_eq!(kept(&mut app, &|s| s.plates.plates[1].locked = true), [true, true]);
        assert_eq!(kept(&mut app, &|s| s.plates.plates[1].name = "Other".into()), [true, true]);
        assert_eq!(app.output.as_ref().unwrap().1.labels[1], ("Other".into(), true));
        let named = orca_config::Value::String("; {plate_name}".into());
        app.editor.scene.config.set("machine_start_gcode", named).unwrap();
        assert_eq!(kept(&mut app, &|s| s.plates.plates[1].name = "Printed".into()), [true, false]);
        // A plate that comes after the start of "Slice all" has no result.
        let mut out = Output::new(tempfile::tempdir().unwrap(), vec![1], true);
        assert!(!input::complete(&app.editor.scene, &out));
        out.plates.push(2);
        assert!(input::complete(&app.editor.scene, &out));
        let shift = |s: &mut Scene, o: usize| {
            let t = &mut s.model.objects[o].instances[0].transform;
            let [x, y, z] = t.offset();
            t.set_offset([x + 5., y, z]);
        };
        assert_eq!(kept(&mut app, &|s| shift(s, 1)), [true, false]);
        assert_eq!(kept(&mut app, &|s| shift(s, 0)), [false, true]);
        assert_eq!(kept(&mut app, &|s| s.model.objects[1].printable = false), [true, false]);
        let layers = |s: &mut Scene, value| s.config.set("layer_height", orca_config::Value::Float(value)).unwrap();
        assert_eq!(kept(&mut app, &|s| layers(s, 0.13)), [false, false]);
        let walls = |c: &mut orca_config::DynamicConfig| c.set("wall_loops", orca_config::Value::Int(7)).unwrap();
        assert_eq!(kept(&mut app, &|s| walls(&mut s.model.objects[0].config)), [false, true]);
        assert_eq!(kept(&mut app, &|s| walls(&mut s.model.objects[1].volumes[0].config)), [true, false]);
        // The places of all towers are one setting.
        let tower =
            |s: &mut Scene, at| s.config.set("wipe_tower_x", orca_config::Value::Floats(vec![15., at])).unwrap();
        tower(&mut app.editor.scene, 20.);
        assert_eq!(kept(&mut app, &|s| tower(s, 30.)), [true, false]);
        // Undo is an edit too.
        app.output.as_mut().unwrap().1.inputs.clear();
        app.editor.command("undo").unwrap();
        app.keep_results();
        assert!(!app.output.as_ref().unwrap().1.contains(0));
    }
    #[test]
    fn replacing_individual_slices_keeps_the_right_files_until_the_last_user() {
        let batch = |numbers: Vec<usize>| Output::new(tempfile::tempdir().unwrap(), numbers, false);
        let mut all = batch(vec![1, 2, 3]);
        all.all = true;
        all.names.insert(1, Ok("first.gcode".into()));
        all.names.insert(2, Ok("obsolete.gcode".into()));
        let original = all.dir.path().to_owned();
        for plate in 0..3 {
            fs::write(all.path(plate), format!("old {plate}")).unwrap();
        }
        all.invalidate_plate(1);
        let mut two = batch(vec![2]);
        fs::write(two.path(1), "new 1").unwrap();
        two.names.insert(2, Ok("new.gcode".into()));
        two.keep_other_plates(all);
        let mut three = batch(vec![3]);
        two.invalidate_plate(2);
        fs::write(three.path(2), "new 2").unwrap();
        three.keep_other_plates(two);
        assert_eq!(three.names[&1].as_deref(), Ok("first.gcode"));
        assert_eq!(three.names[&2].as_deref(), Ok("new.gcode"));
        for (plate, expected) in ["old 0", "new 1", "new 2"].into_iter().enumerate() {
            assert!(three.exportable(&Export::Gcode, plate));
            assert_eq!(fs::read_to_string(three.path(plate)).unwrap(), expected);
        }
        assert!(!three.all);
        three.invalidate_plate(0);
        assert!(!original.exists());
        assert!(three.contains(1) && three.contains(2));
    }

    #[test]
    fn milestones_and_non_progress_diagnostics() {
        assert!(matches!(progress("ORCA_PROGRESS 2 70 Generating skirt & brim"),
          Some(Event::Progress(2,70,text)) if text=="Generating skirt & brim"));
        assert!(progress("Generating skirt & brim").is_none());
        assert!(progress("ORCA_PROGRESS 2 invalid").is_none());
    }

    #[test]
    fn progress_never_rewinds_within_a_plate() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        let (tx, events) = mpsc::channel();
        app.job = Some(Job {
            all: false,
            revision: (app.editor.revision, 0),
            inputs: Default::default(),
            labels: Default::default(),
            events,
            progress: None,
            checked: Default::default(),
            control: Default::default(),
            worker: None,
        });
        for (plate, p, text, shown) in [
            (1, 71, "Detect overhangs for auto-lift", "Detect overhangs for auto-lift"),
            (1, 70, "Generating skirt & brim", "Detect overhangs for auto-lift"),
            (1, 75, "Optimizing toolpath", "Optimizing toolpath"),
            (2, 5, "Slicing mesh", "Slicing mesh"),
        ] {
            tx.send(Event::Progress(plate, p, text.into())).unwrap();
            app.poll_job();
            let progress = app.job.as_ref().unwrap().progress.as_ref().unwrap();
            assert_eq!(progress.2, shown);
            assert_eq!(progress.1, if p == 70 { 71 } else { p });
        }
    }

    #[test]
    fn cancel_before_publish_discards_a_finished_slice() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        let (tx, events) = mpsc::channel();
        let output = Output::new(tempfile::tempdir().unwrap(), vec![1], false);
        let dir = output.dir.path().to_owned();
        tx.send(Event::Done(Box::new(Ok(output)))).unwrap();
        let job = Job {
            all: false,
            revision: (app.editor.revision, 0),
            inputs: Default::default(),
            labels: Default::default(),
            events,
            progress: None,
            checked: Default::default(),
            control: Default::default(),
            worker: None,
        };
        job.cancel();
        app.job = Some(job);
        app.poll_job();
        assert!(app.job.is_none());
        assert!(app.output.is_none());
        assert!(!dir.exists());
        assert!(!app.preview.active);
    }

    #[test]
    fn cancel_before_calibration() {
        let (tx, _rx) = mpsc::channel();
        let control = Mutex::new(Control { cancelled: true, child: None });
        let scene = Scene {
            calibration: Some((orca_calibration::Mode::PressureTower, Default::default())),
            ..Default::default()
        };
        assert_eq!(
            slice(scene, Command::new("unused"), &tx, false, Options::default(), &control).err().as_deref(),
            Some("Slicing cancelled")
        );
    }

    #[test]
    fn cancel_before_spawn() {
        let (tx, _) = mpsc::channel();
        let control = Mutex::new(Control { cancelled: true, child: None });
        assert_eq!(
            slice(Scene::default(), Command::new("unused"), &tx, false, Options::default(), &control).err().as_deref(),
            Some("Slicing cancelled")
        );
    }
}
