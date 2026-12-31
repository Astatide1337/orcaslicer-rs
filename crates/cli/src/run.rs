//! What the program does with its arguments (`CLI::setup` and `CLI::run`).

use crate::presets::Presets;
use crate::project::{self, is_smooth_timelapse};
use crate::report::{
    CONFIG_FILE_ERROR, Exit, FILE_NOT_FOUND, INVALID_PARAMS, Report, Result, SUCCESS, UNSUPPORTED_OPERATION, message,
};
use crate::settings;
use crate::slice::{self, Limits};
use crate::{export, export_3mf, models};
use orca_config::defs::{CLI_ACTIONS, CLI_MISC, CLI_TRANSFORM, PRINT_AND_CLI};
use orca_config::enums::PrintSequence;
use orca_config::{DynamicConfig, Value};
use orca_export::plate::StageTimer;
use orca_model::Model;
use orca_plates::{ArrangeOptions, PartPlateList, arrange_cli};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const VERSION: &str = "2.5.5";

/// The arguments and what has been made of them so far.
#[derive(Debug)]
pub struct Run {
    /// Options as typed, with defaults for those that are not settings.
    pub given: DynamicConfig,
    /// The names of the typed options.
    pub typed: Vec<&'static str>,
    pub inputs: Vec<String>,
    pub actions: Vec<&'static str>,
    pub transforms: Vec<&'static str>,
    /// The typed settings, which win over those of files.
    pub extra: DynamicConfig,
    pub report: Report,
    pub resources: PathBuf,
    pub presets: Presets,
    pub pipe: crate::pipe::Pipe,
    log: std::sync::OnceLock<Option<std::fs::File>>,
}
impl Run {
    /// Boost.Log writes errors to 00000.log unless --logfile is given.
    /// Never truncate an existing file or follow a pre-existing symlink.
    pub fn log_error(&self, message: &str) {
        self.write_log(1, message);
    }
    pub fn log_warning(&self, message: &str) {
        self.write_log(2, message);
    }
    pub fn log_info(&self, message: &str) {
        self.write_log(3, message);
    }
    fn write_log(&self, level: i32, message: &str) {
        use std::io::Write;
        if self.given.int("debug").unwrap_or(1) < level {
            return;
        }
        let file = self.log.get_or_init(|| {
            let path = self.text("logfile");
            std::fs::File::create_new(if path.is_empty() { "00000.log" } else { path }).ok()
        });
        if let Some(mut file) = file.as_ref()
            && file.write_all(ended(message).as_bytes()).is_ok()
        {
            return;
        }
        eprintln!("{message}");
    }

    pub fn text(&self, key: &str) -> &str {
        self.given.string(key).unwrap_or_default()
    }
    pub fn list(&self, key: &str) -> Vec<String> {
        self.given.strings(key).unwrap_or_default().to_vec()
    }
    pub fn numbers(&self, key: &str) -> &[i32] {
        self.given.ints(key).unwrap_or_default()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.given.bool(key).unwrap_or(false)
    }
    /// The number of the plate to slice, 0 for all.
    pub fn chosen(&self) -> i32 {
        if self.typed.contains(&"slice") { self.given.int("slice").unwrap_or(0) } else { 0 }
    }
}

fn help() {
    println!("OrcaSlicer-{VERSION}:\nUsage: orca-slicer [ OPTIONS ] [ file.3mf/file.stl ... ]\n\nOPTIONS:");
    for def in [&CLI_MISC, &CLI_TRANSFORM, &CLI_ACTIONS] {
        print!("{}", def.cli_help(false, |_| true).expect("the defaults can be written"));
    }
    println!(
        "\nPrint setting priorities:\n\t1) setting values from the command line (highest priority)\n\
         \t2) setting values loaded with --load-settings and --load-filaments\n\
         \t3) setting values loaded from 3mf(lowest priority)"
    );
}

/// OrcaSlicer.cpp: ZIP, app bundle and Linux bin/ or bin/Release layouts.
fn resources() -> PathBuf {
    let program = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
    if cfg!(windows) {
        return program.with_file_name("resources");
    }
    if cfg!(target_os = "macos") {
        return program.parent().and_then(Path::parent).unwrap_or(Path::new("")).join("Resources");
    }
    let mut found = program.ancestors().skip(2).take(2).map(|dir| dir.join("resources"));
    let near = found.next().unwrap_or_default();
    if near.exists() { near } else { found.next().unwrap_or_default() }
}

fn absolute(path: &str) -> String {
    // Desktop launchers pass %U as local paths or escaped file URLs.
    if path.starts_with("file://")
        && let Ok(url) = url::Url::parse(path)
        && url.host().is_none()
        && let Ok(file) = url.to_file_path()
    {
        return file.to_string_lossy().into_owned();
    }
    let is_link = path.starts_with("http://");
    if path.is_empty() || orca_gui::is_link(path) || is_link || Path::new(path).is_absolute() {
        return path.into();
    }
    let Ok(joined) = std::env::current_dir().map(|dir| dir.join(path)) else { return path.into() };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            std::path::Component::ParentDir => _ = out.pop(),
            std::path::Component::CurDir => {}
            part => out.push(part),
        }
    }
    out.to_string_lossy().into_owned()
}

fn setup(args: &[String]) -> Option<Run> {
    let mut given = DynamicConfig::new(&PRINT_AND_CLI);
    let found = match given.read_cli(args) {
        Ok(found) => found,
        Err(message) => {
            eprintln!("{message}\n");
            help();
            return None;
        }
    };
    let errors = given.validate(true);
    for def in [&CLI_ACTIONS, &CLI_TRANSFORM, &CLI_MISC] {
        def.iter().for_each(|d| _ = given.get_or_create(d.key));
    }
    let data = given.string("datadir").unwrap_or_default();
    if !data.is_empty() && std::fs::create_dir_all(data).is_err() && !Path::new(data).exists() {
        eprintln!("Could not create data directory: {data}");
        return None;
    }
    if !errors.is_empty() {
        eprintln!("Params in command line error: ");
        errors.iter().for_each(|(key, error)| eprintln!("{key}: {error}"));
        return None;
    }
    let mut extra = DynamicConfig::default();
    extra.insert("has_filament_switcher", Value::Bool(false));
    extra.insert("enable_filament_dynamic_map", Value::Bool(false));
    extra.apply(&given, true).expect("options have the type of their definition");
    extra.normalize_fdm(0);
    let report = Report {
        directory: given.string("outputdir").unwrap_or_default().into(),
        strict: given.bool("strict").unwrap_or(false),
        ..Report::default()
    };
    let resources = resources();
    let presets = Presets::new(given.string("datadir").unwrap_or_default().into(), resources.join("profiles"));
    Some(Run {
        inputs: found.extra.iter().map(|p| absolute(p)).collect(),
        typed: found.keys.to_vec(),
        actions: found.keys.iter().copied().filter(|k| CLI_ACTIONS.has(k)).collect(),
        transforms: found.keys.iter().copied().filter(|k| !CLI_ACTIONS.has(k) && CLI_TRANSFORM.has(k)).collect(),
        given,
        extra,
        report,
        resources,
        presets,
        pipe: Default::default(),
        log: Default::default(),
    })
}

pub fn main(args: Vec<String>) -> i32 {
    let Some(mut run) = setup(&args) else {
        eprintln!("setup params error");
        return INVALID_PARAMS;
    };
    let code = finish(&mut run);
    // The program ends now, and taking thousands of presets apart takes a tenth of its time.
    std::mem::forget(std::mem::take(&mut run.presets));
    code
}

fn finish(run: &mut Run) -> i32 {
    match run.execute() {
        Ok(plate) => {
            run.pipe.progress(100, "All done, Success");
            run.report.write(SUCCESS, plate, message(SUCCESS));
            SUCCESS
        }
        Err(Stop::Quiet(code)) => code,
        Err(Stop::Reported(exit)) => {
            run.report.write(exit.code, exit.plate, &exit.message);
            println!("run found error, return {}, exit...", exit.code);
            exit.code
        }
    }
}

/// How the program ends early.
pub enum Stop {
    Reported(Exit),
    /// Without `result.json`.
    Quiet(i32),
}
impl From<Exit> for Stop {
    fn from(exit: Exit) -> Self {
        Self::Reported(exit)
    }
}
impl From<i32> for Stop {
    fn from(code: i32) -> Self {
        Self::Reported(code.into())
    }
}

/// Actions that only tune how a file is loaded and leave the standard output alone.
const SILENT: &[&str] =
    &["uptodate", "load_defaultfila", "min_save", "mtcpp", "mstpp", "no_check", "normative_check", "pipe"];

impl Run {
    pub fn has_action(&self, key: &str) -> bool {
        self.actions.contains(&key)
    }

    /// `--name` works with none of `keys` except those that write nothing.
    fn alone(&self, name: &str, key: &str, keys: &[&str]) -> Result<()> {
        match keys.iter().find(|k| **k != key && !SILENT.contains(k)) {
            None => Ok(()),
            Some(other) => {
                eprintln!("--{name} cannot be combined with --{}", other.replace('_', "-"));
                Err(INVALID_PARAMS.into())
            }
        }
    }

    fn check_arguments(&self) -> Result<()> {
        if self.report.strict && self.flag("no_check") {
            eprintln!("--strict cannot be combined with --no-check");
            return Err(INVALID_PARAMS.into());
        }
        for key in ["inspect_mesh", "inspect_paint"].into_iter().filter(|k| self.has_action(k)) {
            let name = key.replace('_', "-");
            self.alone(&name, key, &self.actions)?;
            if self.inputs.is_empty() && self.text("load_assemble_list").is_empty() {
                eprintln!("--{name} needs an input file or --load-assemble-list");
                return Err(INVALID_PARAMS.into());
            }
        }
        if self.has_action("export_settings") && self.text("export_settings") == "-" {
            self.alone("export-settings -", "export_settings", &self.actions)?;
            self.alone("export-settings -", "export_settings", &self.transforms)?;
        }
        Ok(())
    }

    fn check_lists(&self) -> Result<()> {
        if self.list("metadata_name").len() != self.list("metadata_value").len() {
            return Err(INVALID_PARAMS.into());
        }
        for key in ["clone_objects", "load_filament_ids"] {
            let count = self.numbers(key).len();
            if count > 0 && (count != self.inputs.len() || self.list("load_filaments").is_empty()) {
                return Err(INVALID_PARAMS.into());
            }
        }
        if !(self.text("load_assemble_list").is_empty() || self.inputs.is_empty() && self.transforms.is_empty()) {
            return Err(INVALID_PARAMS.into());
        }
        Ok(())
    }

    /// The numbers of the objects that the user leaves out.
    pub fn left_out(&self) -> BTreeSet<usize> {
        self.numbers("skip_objects").iter().filter_map(|id| usize::try_from(*id).ok()).collect()
    }

    /// Reads the scripts between layers that a file gives.
    fn custom_gcodes(&self) -> Result<Option<orca_model::custom_gcode::Info>> {
        let file = self.text("load_custom_gcodes");
        if file.is_empty() {
            return Ok(None);
        }
        if !Path::new(file).exists() {
            eprintln!("can not find custom_gcode file: {file}");
            return Err(FILE_NOT_FOUND.into());
        }
        let text = std::fs::read(file).unwrap_or_default();
        orca_model::custom_gcode::Info::from_json(&text).map(Some).map_err(|error| {
            eprintln!("Loading custom-gcode file \"{file}\" failed: {error}");
            CONFIG_FILE_ERROR.into()
        })
    }

    /// Places the objects of one plate, or all of them on as many plates as they need.
    fn arrange(
        &self,
        model: &mut Model,
        plates: &mut PartPlateList,
        config: &mut DynamicConfig,
        plate_to_slice: usize,
        repetitions: usize,
        assemble: Vec<orca_plates::AssemblePlate>,
    ) -> Result<usize> {
        let filaments: BTreeSet<i32> = self.numbers("load_filament_ids").iter().copied().filter(|f| *f > 0).collect();
        let wrapping = match config.get("wrapping_exclude_area").map(|o| &o.value) {
            Some(Value::Points(p)) if config.bool("enable_wrapping_detection") == Some(true) => p.clone(),
            _ => vec![],
        };
        let center = match config.get("best_object_pos").map(|o| &o.value) {
            Some(Value::Point(p)) => *p,
            _ => [0.5; 2],
        };
        if assemble.is_empty() {
            // OrcaSlicer.cpp constructs original_model and its wipe tower
            // even without repetitions. The plate JSON exposes the IDs of
            // PrintObjects created later. Assembly lists take another path.
            orca_model::ObjectId::allocate(2);
        }
        let options = ArrangeOptions {
            assemble,
            allow_rotations: self.flag("allow_rotations"),
            allow_multicolor_oneplate: self.flag("allow_multicolor_oneplate"),
            avoid_extrusion_cali_region: self.flag("avoid_extrusion_cali_region"),
            align_to_y_axis: self.typed.contains(&"align_to_y_axis").then(|| self.flag("align_to_y_axis")),
            used_filament_count: filaments.len(),
            skip: self.left_out(),
            smooth_timelapse: is_smooth_timelapse(self, config),
            align_center: center,
            plate_to_slice,
            repetitions,
            wrapping_exclude_area: wrapping,
            ..ArrangeOptions::default()
        };
        arrange_cli(model, plates, config, &options).map_err(|e| Exit { code: e.code, plate: 0, message: e.message })
    }

    /// Returns the number of the sliced plate, 0 for all.
    fn execute(&mut self) -> std::result::Result<i32, Stop> {
        self.check_arguments()?;
        if self.actions.is_empty() && !self.flag("downward_check") {
            return Err(Stop::Quiet(match orca_gui::run(&self.resources, &self.inputs, self.text("datadir")) {
                Ok(()) => SUCCESS,
                Err(error) => {
                    eprintln!("{error}");
                    1
                }
            }));
        }
        self.log_warning(concat!("cli mode, Current OrcaSlicer Version ", env!("CARGO_PKG_VERSION")));
        let start = StageTimer::start();
        self.check_lists()?;
        self.pipe = crate::pipe::Pipe::start(self.text("pipe"));
        self.pipe.progress(1, "Start to load files");
        let (models, mut source) = models::load(self)?;
        // With loose files after it a project counts as one of them.
        source.native &= models.len() == 1;
        let custom = self.custom_gcodes()?;
        let mut files = settings::load_files(self)?;
        settings::load_current(self, &mut files, &mut source)?;
        let mut project = settings::merge(self, files, &source)?;
        self.pipe.progress(2, "Loading files finished");
        let arrange = !source.native;
        if models.len() > 1 {
            // The original makes a new model of the objects, which has neither a title nor attachments.
            source.metadata.clear();
            source.parts.retain(|name, _| !name.starts_with("Auxiliaries/"));
        }
        source.presets.extend(project.process.take());
        let mut models = models::merge(models);
        if let Some((from, to)) = &project.columns {
            for object in models.iter_mut().flat_map(|m| &mut m.objects) {
                let volumes = object.volumes.iter_mut().filter(|v| v.is_model_part() || v.is_modifier());
                let layers = object.layer_config_ranges.configs_mut();
                for config in std::iter::once(&mut object.config).chain(volumes.map(|v| &mut v.config)).chain(layers) {
                    config.exchange_object_columns(from, to, &project.config);
                }
            }
        }
        if let (Some(model), Some(info)) = (&mut models, custom) {
            let plate = if source.native { self.chosen() } else { 0 };
            model.plates_custom_gcodes.clear();
            // Of a plate that does not exist nothing is left.
            if let Ok(plate) = usize::try_from(if plate == 0 { 0 } else { plate - 1 }) {
                model.plates_custom_gcodes.insert(plate, info);
            }
        }
        if self.flag("skip_modified_gcodes") {
            for gcodes in models.iter_mut().flat_map(|m| m.plates_custom_gcodes.values_mut()) {
                gcodes.gcodes.retain(|g| g.kind != orca_model::custom_gcode::Type::Custom);
            }
        }
        let mut beds = project::plates(self, &source, models.as_mut(), &mut project.config)?;
        let count = beds.list.plates.len();
        let models::Placing { mut arrange, mut repetitions, oriented } =
            models::transform(self, &mut models, arrange, count)?;
        let chosen = self.chosen();
        if chosen < 0 || source.native && chosen as usize > count {
            self.log_error(&format!("invalid plate id {chosen}, total {count}"));
            return Err(INVALID_PARAMS.into());
        }
        // Slicing a plate that does not exist does nothing if the plates are not those of a project.
        let plate = if source.native { chosen as usize } else { 0 };
        if let Some(plate) = plate.checked_sub(1).map(|i| &beds.list.plates[i]) {
            let by_object = plate.get_real_print_seq(&project.config).0 == PrintSequence::ByObject;
            if !by_object && project.config.bool("spiral_mode") == Some(true) {
                repetitions = 1;
            }
            arrange |= repetitions > 1 || !beds.resized && by_object && source.clearances_changed(&project.config);
        }
        let mut limits = Limits::default();
        if let Some(model) = models.as_mut().filter(|_| arrange) {
            let mut assembly = Vec::new();
            for (bed, (plan, config)) in beds.list.plates.iter_mut().zip(std::mem::take(&mut source.assembly)) {
                bed.config.apply(&config, false).map_err(|_| crate::report::DATA_FILE_ERROR)?;
                assembly.push(plan);
            }
            self.report.copies =
                self.arrange(model, &mut beds.list, &mut project.config, plate, repetitions, assembly)?;
            limits.arranged_upright = !self.flag("allow_rotations");
        }
        let changes = export_3mf::Changes { plate, oriented, arranged: arrange, recolored: project.recolored };
        let mut plates = beds.list;
        if self.flag("ensure_on_bed") {
            models.iter_mut().flat_map(|m| &mut m.objects).for_each(|o| o.ensure_on_bed(false));
        }
        self.report.prepare_time = start.elapsed();

        let mut sliced = vec![];
        for action in self.actions.clone() {
            match action {
                "help" | "help_fff" | "help_sla" => help(),
                "export_settings" => {
                    let text = project.config.to_json("project_settings", "project", VERSION);
                    let text = text.expect("settings can be written");
                    match self.text(action) {
                        "-" => print!("{text}"),
                        // Upstream does not notice when it cannot write the file.
                        file => _ = std::fs::write(file, text),
                    }
                }
                // These count for the actions that follow.
                "no_check" => limits.no_check = self.flag(action),
                "mtcpp" => limits.triangles = self.given.int(action).unwrap_or(0) as usize,
                "mstpp" => limits.seconds = self.given.int(action).unwrap_or(0),
                "strict" | "uptodate" | "min_save" | "load_defaultfila" | "normative_check" | "pipe" => {}
                "slice" => {
                    self.pipe.progress(3, "Prepare slicing");
                    // What slicing changes is only kept if nothing follows.
                    let last = self.actions.last() == Some(&action);
                    let mut copy = models.as_ref().filter(|_| !last).cloned();
                    if let Some(model) = if last { &mut models } else { &mut copy } {
                        sliced = slice::slice(self, &mut project, model, &mut plates, chosen as usize, limits)?;
                    }
                }
                "info" => models.iter().flat_map(|m| &m.objects).for_each(export::print_info),
                "export_stl" => export::stl(self, &models, None)?,
                "export_stls" => export::stl(self, &models, Some(self.text(action)))?,
                "export_obj" => export::obj(&models, &self.report.directory)?,
                "inspect_mesh" | "inspect_paint" => {
                    if let Some(model) = &mut models {
                        let report = if action == "inspect_mesh" {
                            crate::inspect::mesh(model, &self.inputs)?
                        } else {
                            crate::inspect::paint(model, &self.inputs)
                        };
                        println!("{}", orca_config::nlohmann::to_string_pretty(&report, "  "));
                    }
                    return Ok(chosen);
                }
                // Last, whatever comes after it.
                "export_3mf" => {}
                "load_slicedata" | "export_slicedata" => {
                    let load = action == "load_slicedata";
                    if (load && (limits.export_cache || repetitions > 1)) || (!load && limits.load_cache) {
                        self.log_error(if load && !limits.export_cache {
                            "should not set load_slicedata when set repetitions."
                        } else {
                            "should not set load_slicedata and export_slicedata together."
                        });
                        return Err(INVALID_PARAMS.into());
                    }
                    limits.load_cache = load;
                    limits.export_cache = !load;
                }
                other => {
                    eprintln!("error: option not supported yet: {other}");
                    return Err(UNSUPPORTED_OPERATION.into());
                }
            }
        }
        // OrcaSlicer.cpp resets the timer after the action loop, even
        // when no 3MF was requested.
        let start = StageTimer::start();
        if self.has_action("export_3mf") {
            export_3mf::write(self, source, models, project.config, &plates, sliced, changes)?;
        }
        self.report.export_time = start.elapsed();
        Ok(chosen)
    }
}

/// The original writes its log in text mode, which on Windows also changes the line ends within a message.
fn ended(message: &str) -> String {
    let line = format!("{message}\n");
    if cfg!(windows) { line.replace('\n', "\r\n") } else { line }
}

#[test]
fn desktop_file_url() {
    let file = std::env::temp_dir().join("A #1.3mf");
    let uri = url::Url::from_file_path(&file).unwrap();
    assert_eq!(Path::new(&absolute(uri.as_str())), file);
    assert_eq!(absolute("orcaslicer://open"), "orcaslicer://open");
}

#[test]
fn missing_project_vendors_report_preserved_settings() {
    use orca_presets::Kind;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("missing.log");
    let mut run = setup(&["--debug".into(), "2".into(), "--logfile".into(), log.display().to_string()]).unwrap();
    run.presets = Presets::new(dir.path().into(), dir.path().into());
    let mut project = crate::project::Source::default();
    project.printer.system = "Unlisted printer".into();
    project.filaments.push(crate::project::Named { system: "Unlisted PLA".into(), ..Default::default() });
    assert!(project.current_filament(&mut run, 0).is_none());
    let mut config = Kind::Machine.defaults();
    config.set("printable_height", Value::Float(247.5)).unwrap();
    project.refresh(&mut run, &mut config, Kind::Machine, 2, true).unwrap();
    assert_eq!(config.float("printable_height"), Some(247.5));
    assert_eq!(
        std::fs::read_to_string(log).unwrap_or_default().replace("\r\n", "\n"),
        concat!(
            "find_preset_vendor Could not find vendor for preset Unlisted PLA\n",
            "CLI: system filament preset 'Unlisted PLA' not resolved (No vendor lists the preset); filament 1 keeps its values\n",
            "find_preset_vendor Could not find vendor for preset Unlisted printer\n",
            "CLI: system preset 'Unlisted printer' not resolved (No vendor lists the preset); the project keeps its values\n",
        )
    );
}
