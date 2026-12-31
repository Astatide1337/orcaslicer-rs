//! `--slice`: checks the plates, slices them and writes a G-code file for each.

use crate::export_3mf;
use crate::report::*;
use crate::run::Run;
use crate::settings::Project;
use orca_config::enums::{ConfigEnum, FilamentMapMode, NozzleVolumeType, PrintSequence};
use orca_config::mixer::{check_mixed_filament_type_consistency, has_any_mixed_filament};
use orca_config::variants::get_extruder_nozzle_stats;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_export::plate::StageTimer;
use orca_export::{check, plate};
use orca_gcode::statistics::statistics_path;
use orca_geometry::BoundingBoxf3;
use orca_model::{Model, ModelObject, ModelVolume, ModelVolumeType, PrintVolumeState};
use orca_plates::{BuildVolume, ObjectState, PartPlate, PartPlateList};
use orca_project::Sliced;
use orca_slicer::print::validate::Kind;
use orca_slicer::print::{Error, Print};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

const UPRIGHT: &str = "No object is fully inside the print volume. Arrange ran without rotations. \
                       If an object only fits the bed when rotated, pass --allow-rotations. \
                       Otherwise the plate is empty or an object is larger than the printable area or height.";

/// Limits and exceptions that actions before `--slice` set.
#[derive(Debug, Default, Clone, Copy)]
pub struct Limits {
    pub no_check: bool,
    pub load_cache: bool,
    pub export_cache: bool,
    pub triangles: usize,
    pub seconds: i32,
    /// Objects were arranged without turning them.
    pub arranged_upright: bool,
}

impl Limits {
    fn cached_seconds(self, skirt_brim: u64, export: u64) -> u64 {
        // Both load_cached_data branches call process without a timing
        // accumulator, including a failed cache read followed by fresh slicing.
        if self.load_cache { export } else { skirt_brim.wrapping_add(export) }
    }
}

#[test]
fn cache_request_excludes_skirt_time_even_on_fallback() {
    let reload = Limits { load_cache: true, ..Limits::default() };
    assert_eq!(Limits::default().cached_seconds(2, 3), 5);
    assert_eq!(reload.cached_seconds(2, 3), 3);
}

/// Only critical warnings about missing layers stop the CLI without --no-check.
enum Level {
    NonCritical,
    EmptyLayers,
    Collision,
}
struct Warning {
    level: Level,
    text: String,
}

fn stop(code: i32, plate: usize) -> Exit {
    Exit { code, plate: plate as i32, message: message(code).into() }
}

fn internal(error: impl std::fmt::Display) -> Exit {
    eprintln!("{error}");
    SLICING_ERROR.into()
}

fn by_object(plate: &PartPlate, config: &DynamicConfig) -> bool {
    plate.get_real_print_seq(config).0 == PrintSequence::ByObject
}

/// Moves prime towers back onto their plates.
fn fit_towers(
    list: &PartPlateList,
    model: &Model,
    config: &mut DynamicConfig,
    wanted: &dyn Fn(usize) -> bool,
) -> Result<()> {
    if config.bool("belt_printer") == Some(true) || config.bool("enable_prime_tower") != Some(true) {
        return Ok(());
    }
    for (index, plate) in list.plates.iter().enumerate().filter(|p| wanted(p.0)) {
        if by_object(plate, config) && plate.printable_instance_size(model) > 1 {
            continue;
        }
        let tower = plate.estimate_wipe_tower_polygon(model, config, 0, false, true).map_err(internal)?;
        if tower.size[0] < orca_geometry::EPSILON || tower.size[1] < orca_geometry::EPSILON {
            continue;
        }
        for (key, at) in ["wipe_tower_x", "wipe_tower_y"].into_iter().zip(tower.position) {
            if let Some(Value::Floats(places)) = config.get_or_create(key).map(|o| &mut o.value) {
                let first = places.first().copied().unwrap_or_default();
                places.resize(places.len().max(index + 1), first);
                places[index] = f64::from(at as f32);
            }
        }
    }
    Ok(())
}

/// `ModelVolume::get_extruders`
fn filaments_of(volume: &ModelVolume, object: &ModelObject) -> Vec<i32> {
    if !matches!(volume.kind, ModelVolumeType::ModelPart | ModelVolumeType::ParameterModifier) {
        return vec![];
    }
    let painted = volume.get_extruders_from_multi_material_painting().into_iter().map(|f| f as i32);
    painted.chain(Some(volume.extruder_id(&object.config)).filter(|f| *f > 0)).collect()
}

/// What is on a plate.
#[derive(Default, Clone)]
pub struct Load {
    triangles: usize,
    pub objects: usize,
    /// The numbers of those that the user leaves out.
    pub left_out: Vec<usize>,
}

/// Looks at what is on a plate.
fn check_objects(
    run: &Run,
    volume: &BuildVolume,
    model: &mut Model,
    project: &Project,
    limits: Limits,
    number: usize,
    unprintable: &mut [BTreeSet<i32>],
) -> Result<Load> {
    let skip = run.left_out();
    let (mut triangles, mut objects) = (0, 0);
    let mut left_out = vec![];
    for object in &mut model.objects {
        for instance in &mut object.instances {
            let id = instance.loaded_id.unwrap_or(0);
            if skip.contains(&id) {
                instance.printable = false;
                left_out.extend((instance.print_volume_state == PrintVolumeState::Inside).then_some(id));
            }
        }
        let object = &*object;
        for instance in object.instances.iter().filter(|i| !skip.contains(&i.loaded_id.unwrap_or(0))) {
            if instance.print_volume_state == PrintVolumeState::PartlyOutside {
                run.log_error(&format!(
                    "plate {number}: Found Object {} partly inside, can not be sliced.",
                    object.name
                ));
                return Err(stop(OBJECTS_PARTLY_INSIDE, number));
            }
            if instance.print_volume_state != PrintVolumeState::Inside {
                continue;
            }
            objects += 1;
            let filaments: BTreeSet<i32> = object.volumes.iter().flat_map(|v| filaments_of(v, object)).collect();
            for part in object.volumes.iter().filter(|v| v.is_model_part()) {
                triangles += part.mesh.indices().len();
                if limits.triangles != 0 && triangles > limits.triangles {
                    let max = limits.triangles;
                    run.log_error(&format!("plate {number}: triangle count {triangles} exceeds the limit:{max}"));
                    return Err(stop(TRIANGLE_COUNT_EXCEEDS_LIMIT, number));
                }
                if project.nozzles > 1 && filaments.len() == 1 {
                    let hull = part.convex_hull().map_err(|_| stop(SLICING_ERROR, number))?;
                    let place = instance.transform.compose(part.transform);
                    let mut bounds = BoundingBoxf3::default();
                    hull.vertices().iter().for_each(|p| bounds.merge(place.transform_point(p.map(f64::from))));
                    let mut inside = vec![];
                    if volume.check_volume_bbox_state_with_extruder_areas(bounds, &mut inside) != ObjectState::Limited {
                        continue;
                    }
                    for (nozzle, _) in inside.iter().enumerate().filter(|i| !i.1) {
                        unprintable[nozzle].extend(filaments_of(part, object));
                    }
                }
            }
        }
    }
    if objects == 0 {
        let skipped = left_out.len();
        run.log_error(&format!("plate {number}: Nothing to be sliced, after skipping {skipped} objects."));
        Err(stop(NO_SUITABLE_OBJECTS_AFTER_SKIP, number))
    } else {
        Ok(Load { triangles, objects, left_out })
    }
}

/// The settings for one plate.
fn plate_config(run: &Run, project: &Project, plate: &PartPlate) -> Result<DynamicConfig> {
    let mut config = project.config.clone();
    config.apply(&plate.config, false).map_err(internal)?;
    config.apply(&run.extra, true).map_err(internal)?;
    let mode = config.enumeration("filament_map_mode").unwrap_or(FilamentMapMode::AutoForFlush);
    if std::env::var_os("ORCA_GUI_PROGRESS").is_none()
        && project.nozzles > 1
        && mode.to_i32() < FilamentMapMode::Manual.to_i32()
    {
        // One slot and one changer with four at every nozzle.
        let changers = vec!["1#0|4#1".to_string(); project.nozzles];
        config.set("extruder_ams_count", Value::Strings(changers)).map_err(internal)?;
    }
    let count = project.filament_count;
    if let Some(Value::Ints(map)) = config.get_or_create("filament_map").map(|o| &mut o.value) {
        map.resize(map.len().max(count), 1);
        if project.nozzles == 1 {
            map[..count].fill(1);
        }
    }
    if !config.has("nozzle_volume_type") {
        let standard = vec![NozzleVolumeType::Standard.to_i32(); project.nozzles];
        config.set("nozzle_volume_type", Value::Enums(standard)).map_err(internal)?;
    }
    Ok(config)
}

/// The model and the settings that the window had on this plate before the last edit. The original compares both
/// when it fills in the values for custom G-code.
fn before(index: usize, model: &Model, now: &DynamicConfig) -> Result<Option<(Model, DynamicConfig)>> {
    #[derive(serde::Deserialize)]
    struct Before {
        empty: bool,
        settings: BTreeMap<String, String>,
    }
    let Some(path) = std::env::var_os("ORCA_GUI_BEFORE") else { return Ok(None) };
    let file = std::fs::File::open(path).map_err(internal)?;
    let mut all: BTreeMap<usize, Before> = serde_json::from_reader(file).map_err(internal)?;
    let Some(before) = all.remove(&index) else { return Ok(None) };
    let mut config = now.clone();
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    for (key, value) in before.settings {
        config.set_deserialize(&key, &value, &mut context).map_err(internal)?;
    }
    let objects = if before.empty { vec![] } else { model.objects.clone() };
    Ok(Some((Model { objects, ..model.clone() }, config)))
}

fn is_bambu(config: &DynamicConfig, project: &Project) -> bool {
    let model = config.string("printer_model").unwrap_or_default();
    let name = if model.is_empty() { &project.printer_name } else { model };
    name.starts_with("Bambu Lab")
}

/// Checks the settings against the objects, as the original does right before it slices.
fn validate(run: &Run, print: &Print, limits: Limits, number: usize) -> Result<String> {
    let result = print.validate_with_mixed_temperatures(run.flag("allow_mix_temp"));
    let messages = || result.warnings.iter().map(|w| w.message.as_str()).collect::<Vec<_>>().join("\n");
    let Some(issue) = result.error.as_ref().filter(|i| !i.message.is_empty()) else {
        result.warnings.iter().for_each(|w| run.log_warning(&format!("got warnings: {}", w.message)));
        return Ok(messages());
    };
    if issue.kind == Kind::LayerHeight && limits.no_check {
        run.log_warning(&format!("got warnings: {}", issue.message));
        return Ok(messages());
    }
    run.log_error(&format!("got error when validate: {}", issue.message));
    eprintln!("{}", issue.message);
    let code = match issue.kind {
        Kind::Bed => FILAMENT_NOT_MATCH_BED_TYPE,
        Kind::Temperature => FILAMENTS_DIFFERENT_TEMP,
        Kind::Sequential => OBJECT_COLLISION_IN_SEQ_PRINT,
        Kind::Layered => OBJECT_COLLISION_IN_LAYER_PRINT,
        Kind::Other | Kind::LayerHeight => VALIDATE_ERROR,
    };
    let text = if limits.no_check { issue.message.clone() } else { message(code).into() };
    Err(Exit { code, plate: number as i32, message: text })
}

/// The slicer gives up. Messages about single objects reach the report, others only the terminal.
fn slicing_error(error: Error, number: usize) -> Exit {
    match error {
        Error::Unported(what) => Exit { plate: number as i32, ..unported(what) },
        Error::Objects(text) => {
            eprintln!("{text}");
            Exit { code: SLICING_ERROR, plate: number as i32, message: text }
        }
        error => {
            eprintln!("{error}");
            stop(SLICING_ERROR, number)
        }
    }
}

/// An error while a plate is sliced or exported, which the log names too.
fn failed(run: &Run, error: Error, number: usize) -> Exit {
    let found = format!("found slicing or export error for partplate {number}");
    match &error {
        Error::Unported(_) => {}
        Error::Objects(text) => run.log_error(&format!("{found}: {text}")),
        Error::Logged { line, .. } => {
            run.log_error(line);
            run.log_error(&found);
        }
        _ => run.log_error(&found),
    }
    slicing_error(error, number)
}

/// Puts the warnings so far into the report. Some of them end the program.
fn report_warnings(run: &mut Run, warnings: &mut Vec<Warning>, plate: &mut SlicedPlate, limits: Limits) -> Result<()> {
    for warning in warnings.drain(..) {
        plate.warning.clone_from(&warning.text);
        let (number, text) = (plate.id, &warning.text);
        if matches!(warning.level, Level::NonCritical) {
            run.log_warning(&format!("plate {number}: found NON_CRITICAL slicing warnings: {text}"));
        } else {
            let no_check = u8::from(limits.no_check);
            run.log_warning(&format!("plate {number}: found slicing warnings: {text}, no_check={no_check}"));
        }
        let ends = match warning.level {
            Level::Collision => false,
            Level::EmptyLayers => !limits.no_check,
            Level::NonCritical => {
                let details = json!({"plate_id": plate.id, "text": warning.text});
                run.report.warn("slicing_warning_non_critical", details);
                run.report.strict
            }
        };
        if ends {
            run.report.plates.push(std::mem::take(plate));
            let id = run.report.plates.last().map_or(0, |p| p.id);
            return Err(stop(SLICING_ERROR, id));
        }
    }
    Ok(())
}

/// A G-code file that gets its name only when it is complete. An old file stays until then.
struct NewFile {
    path: String,
    /// Empty once published: the name is then free for others.
    draft: String,
    file: std::fs::File,
}
impl NewFile {
    /// `GCode::do_export` until it writes: a missing folder is made. Unlike there, an old file stays,
    /// so that a failed or cancelled export does not lose it.
    fn open(directory: &str, print: &Print) -> std::result::Result<Self, Error> {
        let mut path = format!("{directory}/plate_{}.gcode", print.settings.plate_index + 1);
        if Path::new(&path).is_dir() {
            path = format!("{path}/{}", orca_export::output_filename(print)?);
        }
        let folder = Path::new(&path).parent().unwrap_or(Path::new(""));
        if !folder.exists() {
            std::fs::create_dir(folder).map_err(|e| {
                let (text, code) = (system_text(&e), e.raw_os_error().unwrap_or_default());
                Error::Slicing(format!("boost::filesystem::create_directory: {text} [system:{code}]: {folder:?}"))
            })?;
        }
        // Whatever already has the usual name, a link included, is not ours: take another one.
        let mut draft = format!("{path}.tmp");
        let mut number = 0;
        let file = loop {
            match std::fs::File::create_new(&draft) {
                Ok(file) => break file,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && number < 100 => {
                    number += 1;
                    draft = format!("{path}.{}.{number}.tmp", std::process::id());
                }
                Err(_) => {
                    return Err(Error::Slicing(format!(
                        "G-code export to {path} failed.\nCannot open the file for writing.\n"
                    )));
                }
            }
        };
        Ok(Self { path, draft, file })
    }

    fn finish(mut self, gcode: &[u8]) -> std::result::Result<String, Error> {
        self.file
            .write_all(gcode)
            .map_err(|_| Error::Slicing(format!("G-code export to {} failed.\nIs the disk full?\n", self.path)))?;
        let (draft, path) = (&self.draft, &self.path);
        std::fs::rename(draft, path).map_err(|e| {
            let text = system_text(&e);
            Error::Slicing(format!(
                "Failed to rename the output G-code file from {draft} to {path}.\nError: {text}\nIs {draft} locked?\n"
            ))
        })?;
        self.draft.clear();
        Ok(std::mem::take(&mut self.path))
    }
}
impl Drop for NewFile {
    fn drop(&mut self) {
        if !self.draft.is_empty() {
            let _ = std::fs::remove_file(&self.draft);
        }
    }
}

/// What the system calls an error, without the number that Rust adds.
fn system_text(error: &std::io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error").next().unwrap_or_default().into()
}

/// Slices a plate that passed all checks and writes its file. Returns what a project needs to know about it.
fn slice_plate(
    run: &mut Run,
    project: &Project,
    print: &mut Print,
    warnings: &mut Vec<Warning>,
    limits: Limits,
    (load, start): (Load, StageTimer),
    part: &mut PartPlate,
) -> Result<Option<Sliced>> {
    let number = print.settings.plate_index + 1;
    let interactive = std::env::var_os("ORCA_GUI_PROGRESS").is_some();
    let progress = |percent: u32, step: &str| {
        run.pipe.progress(percent, step);
        if interactive {
            eprintln!("ORCA_PROGRESS {number} {percent} {step}");
        }
    };
    if interactive {
        eprintln!("ORCA_LIFECYCLE SliceStarted");
    }
    let cache = limits
        .load_cache
        .then(|| crate::cache::load(print, &Path::new(run.text("load_slicedata")).join(number.to_string())))
        .flatten();
    if limits.load_cache && cache.is_none() {
        run.log_warning(&format!("plate {number}: switch normal slicing"));
    }
    let plate = if let Some(loaded) = cache {
        progress(69, "Cache data loaded");
        plate::process_with_cache(print, None, progress, &loaded)
    } else {
        plate::process_valid_with_progress(print, None, progress)
    }
    .map_err(|e| failed(run, e, number))?;
    if interactive {
        eprintln!("ORCA_LIFECYCLE SliceGeometryFinished");
        // The window shows the finished tower in place of its estimate.
        if let Some(shape) = plate.tower.as_ref().map(|t| &t.data.shape).filter(|s| !s.is_empty()) {
            eprintln!("ORCA_TOWER {number} {}", serde_json::json!(shape));
        }
    }
    if project.nozzles > 1 {
        let c = &print.settings.config;
        let mode = c.filament_map_mode.to_i32();
        let mut keep = |key, map: Vec<i32>| part.config.set(key, Value::Ints(map)).map_err(internal);
        if mode < FilamentMapMode::Manual.to_i32() {
            keep("filament_map", c.filament_map.clone())?;
            keep("filament_volume_map", c.filament_volume_map.clone())?;
        }
        if mode != FilamentMapMode::NozzleManual.to_i32() {
            keep("filament_nozzle_map", c.filament_nozzle_map.clone())?;
        }
    }
    let mut sliced = SlicedPlate { id: number, ..SlicedPlate::default() };
    if !limits.no_check
        && let Some((height, [first, second])) = check::conflict(print, &plate)
    {
        run.log_error(&format!("gcode path conflicts found between {first} and {second}"));
        // GLCanvas3D shows the conflict on the generated preview. The standalone
        // CLI and ordinary progress subscribers still reject the plate.
        if interactive && std::env::var_os("ORCA_GUI_CONFLICTS").as_deref() == Some(std::ffi::OsStr::new("1")) {
            eprintln!("ORCA_CONFLICT {}", json!([number, height, [first, second]]));
        } else {
            run.log_error(&format!("plate {number}: found slicing result conflict!"));
            return Err(stop(GCODE_PATH_CONFLICTS, number));
        }
    }
    // The original only logs warnings without a type of their own: those of the objects and `Export::notices`.
    let gentle = |text: &String| Warning { level: Level::NonCritical, text: text.clone() };
    warnings.extend(plate.needs_support.iter().map(gentle));
    let empty = |text: &String| Warning { level: Level::EmptyLayers, text: text.clone() };
    warnings.extend(plate.empty_layers.iter().map(empty));
    report_warnings(run, warnings, &mut sliced, limits)?;
    sliced.triangles = load.triangles;

    let exporting = StageTimer::start();
    let file = match run.report.directory.as_str() {
        "" => None,
        directory => Some(NewFile::open(directory, print).map_err(|e| failed(run, e, number))?),
    };
    if interactive {
        eprintln!("ORCA_LIFECYCLE GCodeExportStarted");
    }
    run.pipe.progress(80, "Generating G-code");
    if interactive {
        eprintln!("ORCA_PROGRESS {number} 80 Generating G-code");
    }
    let seed = orca_export::run::template_seed();
    let export = if std::env::var_os("ORCA_GUI_THUMBNAILS").is_some() {
        orca_export::run::export_with_thumbnails(print, &plate, seed, &|layer| {
            if interactive {
                eprintln!("ORCA_PROGRESS {number} 80 Generating G-code: layer {layer}");
            }
        })
    } else {
        orca_export::export(print, &plate, seed)
    };
    let export = export.map_err(|e| failed(run, e, number))?;
    if interactive && let Ok(base) = std::env::var("ORCA_GUI_FILENAME_BASE") {
        // Resolve time, tool and material placeholders while the finished print
        // is available. The GUI keeps this suggestion separate from the spool path.
        let name = orca_export::finished_output_filename(print, &export, &base).map_err(|e| e.to_string());
        eprintln!("ORCA_FILENAME {}", serde_json::to_string(&(number, name)).unwrap());
        eprintln!("ORCA_SEAMS {}", json!([number, export.result.seam_gap + export.result.seam_scarf]));
    }
    for warning in export.notices.iter().chain(export.precise_seam_warning.iter()) {
        run.pipe.warning(warning);
    }
    let mut sent = BTreeSet::new();
    for warning in &export.result.postprocess_warnings {
        run.log_error(warning);
        if sent.insert(warning) {
            run.pipe.warning(warning);
            if interactive {
                eprintln!("ORCA_POSTPROCESS {}", json!(warning));
            }
        }
    }
    // The original shows these with the next plate.
    warnings.extend(export.precise_seam_warning.iter().map(gentle));
    warnings.extend(export.warnings.iter().map(empty));
    if let Some(hit) = &export.result.exclusion_hit {
        let mut text = format!(
            "A G-code move intersects a collision volume for extruder {}. This may cause a printer collision.",
            hit.extruder + 1
        );
        if hit.unknown_z {
            text.push_str(&format!("\nThe intersecting move is at G-code line {}. Its Z position is unknown after homing, so Orca checked it against every height.",hit.gcode_id));
        }
        warnings.push(Warning { level: Level::Collision, text });
    }
    let file = file.map(|f| f.finish(export.gcode.as_bytes())).transpose().map_err(|e| failed(run, e, number))?;
    sliced.time_with_cache = limits.cached_seconds(plate.skirt_brim_seconds, exporting.elapsed());
    if interactive {
        eprintln!("ORCA_LIFECYCLE GCodeExportFinished");
    }
    let bed = check::bed(print, &export);
    if interactive && std::env::var_os("ORCA_GUI_CHECKS").as_deref() == Some(std::ffi::OsStr::new("1")) {
        eprintln!("ORCA_SLICE_CHECK {}", json!([number, check::preview(print, &export, &bed)]));
    } else if bed.error_code != 0 {
        let code = bed.error_code;
        let of = if code & 0b11100 > 0 { "the" } else { "multi extruder" };
        run.log_error(&format!(
            "plate {number}: found gcode in unprintable area of {of} printers! gcode_result->gcode_check_result.error_code = {code}"
        ));
        return Err(stop(GCODE_PATH_IN_UNPRINTABLE_AREA, number));
    }
    if let Some(file) = file.filter(|_| run.flag("export_statistics")) {
        std::fs::write(statistics_path(Path::new(&file)), export.result.statistics_json())
            .map_err(|_| stop(EXPORT_STATISTICS_ERROR, number))?;
    }
    run.pipe.progress(100, "Slicing finished");
    if limits.export_cache {
        let directory = Path::new(run.text("export_slicedata")).join(number.to_string());
        crate::cache::export(print, &directory, run.given.int("debug").unwrap_or_default() >= 4).map_err(|code| {
            run.log_error(&format!("plate {number}: export Slicing data error, ret={code}"));
            stop(code, number)
        })?;
    }
    sliced.time = start.elapsed();
    let too_slow = limits.seconds != 0 && sliced.time as i64 > i64::from(limits.seconds);
    if too_slow {
        sliced.warning =
            format!("plate {number}'s slice time {} exceeds the limit {}, return error.", sliced.time, limits.seconds);
    }
    if too_slow {
        run.log_error(&sliced.warning);
    }
    run.report.plates.push(sliced);
    if too_slow {
        return Err(stop(SLICING_TIME_EXCEEDS_LIMIT, number));
    }
    let limits = bed.limit_filament_maps;
    let describe = || export_3mf::describe(run, &project.config, print, &plate, part, export, limits, load);
    Ok(run.has_action("export_3mf").then(describe))
}

/// `--slice N` for the plate `chosen`, or for all if it is 0. Returns what a project needs to know about each plate.
pub fn slice(
    run: &mut Run,
    project: &mut Project,
    model: &mut Model,
    list: &mut PartPlateList,
    chosen: usize,
    limits: Limits,
) -> Result<Vec<Option<Sliced>>> {
    let wanted = |index: usize| chosen == 0 || chosen == index + 1;
    // The window has placed its towers already, and a second pass would move them by a hair.
    if std::env::var_os("ORCA_GUI_TOWER_POSITIONS").is_none() {
        fit_towers(list, model, &mut project.config, &wanted)?;
    }
    let mut loads = vec![Load::default(); list.plates.len()];
    let mut done: Vec<_> = list.plates.iter().map(|_| None).collect();
    let mut warnings: Vec<Warning> = vec![];
    let count = if chosen == 0 { list.plates.len() } else { 1 };
    // Several plates are all checked before the first one is sliced.
    let passes: &[bool] = if chosen == 0 && list.plates.len() > 1 { &[true, false] } else { &[false] };
    for &only_check in passes {
        for (index, plate) in list.plates.iter_mut().enumerate().filter(|p| wanted(p.0)) {
            let start = StageTimer::start();
            let number = index + 1;
            let mut volume = std::borrow::Cow::Borrowed(&plate.volume);
            let config = &project.config;
            if config.bool("belt_printer") == Some(true) && config.bool("belt_printer_infinite_y") != Some(false) {
                use orca_config::enums::BeltRotationAxis::{X, Y};
                use orca_plates::BedOpenEdge::*;
                let axis = config.enumeration("belt_slice_rotation").unwrap_or(X);
                let angle = config.float("belt_slice_rotation_angle").unwrap_or(45.);
                let edge = match axis {
                    Y if angle > orca_geometry::EPSILON => MinX,
                    Y => MaxX,
                    X if angle < -orca_geometry::EPSILON => MinY,
                    _ => MaxY,
                };
                volume.to_mut().set_open_edge(Some(edge));
            }
            if volume.update_print_volume_state(model).map_err(internal)? == 0 {
                run.log_error(&format!(
                    "plate {number}: Nothing to be sliced, Either the print is empty or no object is fully inside the print volume before apply."
                ));
                if limits.arranged_upright {
                    eprintln!("plate {number}: {UPRIGHT}");
                    return Err(Exit { message: UPRIGHT.into(), ..stop(NO_SUITABLE_OBJECTS, number) });
                }
                return Err(stop(NO_SUITABLE_OBJECTS, number));
            }
            if chosen != 0 || only_check || passes.len() == 1 {
                let mut unprintable = vec![BTreeSet::new(); project.nozzles];
                loads[index] = check_objects(run, &volume, model, project, limits, number, &mut unprintable)?;
                check_filaments(run, project, plate, model, (number, chosen), &unprintable)?;
            }
            let c = &project.config;
            run.report.layer_height = c.float("layer_height").unwrap_or_default() as f32;
            run.report.wall_loops = c.int("wall_loops").unwrap_or_default();
            run.report.sparse_infill_density = c
                .get("sparse_infill_density")
                .map_or(0., |o| if let Value::Percent(p) = o.value { p as f32 } else { 0. });
            model.custom_gcode = model.plates_custom_gcodes.get(&index).cloned().unwrap_or_default();
            let config = plate_config(run, project, plate)?;
            let bambu = is_bambu(&config, project);
            let mut print = Print::default();
            print.settings.plate_index = index;
            print.settings.plate_name.clone_from(&plate.name);
            print.settings.origin = plate.origin;
            if let Some((objects, older)) = before(index, model, &config)? {
                print.apply(objects, older).map_err(|e| slicing_error(e, number))?;
            }
            print.apply(model.clone(), config).map_err(|e| slicing_error(e, number))?;
            print.settings.is_bbl_printer = bambu;
            if let Some(path) = std::env::var_os("ORCA_GUI_AMS_SLOTS") {
                let file = std::fs::File::open(path).map_err(internal)?;
                print.settings.ams_slots = Some(serde_json::from_reader(file).map_err(internal)?);
            }
            print.settings.no_check = limits.no_check;
            let validation = validate(run, &print, limits, number)?;
            if print.objects.is_empty() {
                run.log_error(&format!(
                    "plate {number}: Nothing to be sliced, Either the print is empty or no object is fully inside the print volume after apply."
                ));
                return Err(stop(NO_SUITABLE_OBJECTS, number));
            }
            if !only_check {
                run.pipe.plate(number, count);
                if validation.is_empty() {
                    run.pipe.progress(4, "Slicing begins");
                } else {
                    run.pipe.warning(&validation);
                }
                done[index] =
                    slice_plate(run, project, &mut print, &mut warnings, limits, (loads[index].clone(), start), plate)?;
            }
        }
    }
    run.pipe.plate(0, count);
    Ok(done)
}

/// Whether the plate can print with its filaments at all.
fn check_filaments(
    run: &mut Run,
    project: &Project,
    plate: &mut PartPlate,
    model: &Model,
    (number, chosen): (usize, usize),
    unprintable: &[BTreeSet<i32>],
) -> Result<()> {
    let config = &project.config;
    let used = plate.get_extruders_under_cli(model, config, true, true).map_err(internal)?;
    let is_tpu =
        |id: &&i32| **id <= project.filament_count as i32 && config.get_filament_type(**id as usize - 1).1 == "TPU";
    let tpu: Vec<i32> = used.iter().filter(is_tpu).copied().collect();
    if !plate.check_tpu_printable_status(config, &tpu) {
        run.log_error(&format!("plate {number} : Found 2 or more tpu filaments on plate "));
        return Err(stop(ONLY_ONE_TPU_SUPPORTED, number));
    }
    if let (Some(mixed), Some(components)) =
        (config.bools("filament_is_mixed"), config.strings("filament_mixed_components"))
        && has_any_mixed_filament(mixed)
    {
        let virtual_ones = mixed.iter().filter(|m| **m != 0).count();
        let physical = project.filament_count.saturating_sub(virtual_ones);
        let kind = |f| Some(config.get_filament_type(f).0).filter(|t| !t.is_empty()).unwrap_or("PLA").to_string();
        let types: Vec<String> = (0..physical).map(kind).collect();
        let wrong = check_mixed_filament_type_consistency(mixed, components, &types);
        let slots = plate.get_extruders_under_cli(model, config, true, false).map_err(internal)?;
        if let Some(slot) = wrong.iter().map(|slot| *slot as i32 + 1).find(|slot| slots.contains(slot)) {
            run.log_error(&format!(
                "plate {number}: mixed filament {slot} mixes components of different filament types"
            ));
            return Err(stop(MIXED_FILAMENT_INVALID, number));
        }
    }
    if project.nozzles < 2 {
        return Ok(());
    }
    let typed = run.extra.enumeration::<FilamentMapMode>("filament_map_mode");
    let mode = typed.unwrap_or_else(|| plate.get_real_filament_map_mode(config).0);
    if mode.to_i32() >= FilamentMapMode::Manual.to_i32() {
        return check_chosen_nozzles(run, project, plate, (number, chosen), unprintable, &used, mode);
    }
    let common = unprintable.iter().cloned().reduce(|a, b| &a & &b).unwrap_or_default();
    if common.is_empty() {
        return Ok(());
    }
    run.log_error(&format!(
        "plate {number} : some filaments can not be mapped under auto mode for multi extruder printer "
    ));
    Err(stop(FILAMENT_CAN_NOT_MAP, number))
}

/// Completes the nozzles that the user chose for the filaments and checks that these can print there.
fn check_chosen_nozzles(
    run: &mut Run,
    project: &Project,
    plate: &mut PartPlate,
    (number, chosen): (usize, usize),
    unprintable: &[BTreeSet<i32>],
    used: &[i32],
    mode: FilamentMapMode,
) -> Result<()> {
    let config = &project.config;
    let nozzles = project.nozzles as i32;
    let set = |config: &mut DynamicConfig, key, v: &[i32]| config.set(key, Value::Ints(v.to_vec())).map_err(internal);
    let mut map = if let Some(map) = run.extra.ints("filament_map") {
        let first = map.iter().copied().find(|n| *n != -1).unwrap_or(1);
        let map: Vec<i32> = map.iter().map(|n| if *n == -1 { first } else { *n }).collect();
        set(&mut run.extra, "filament_map", &map)?;
        set(&mut plate.config, "filament_map", &map)?;
        map
    } else {
        plate.get_real_filament_maps(config).0.to_vec()
    };
    map.iter_mut().filter(|n| !(1..=nozzles).contains(*n)).for_each(|n| *n = 1);

    // Such a printer has several nozzles for one extruder.
    let changes_nozzles =
        config.ints("extruder_max_nozzle_count").is_some_and(|v| v.iter().any(|n| *n > 1 && *n != i32::MAX));
    let by_nozzle = mode == FilamentMapMode::NozzleManual;
    if !changes_nozzles && by_nozzle {
        let printer = &project.printer_name;
        run.log_error(&format!("6939, Nozzle Manual mode not supported for {printer}"));
        return Err(stop(INVALID_PARAMS, number));
    }
    if changes_nozzles && chosen != 0 {
        let keys = ["filament_volume_map", "filament_nozzle_map", "filament_map"];
        if by_nozzle && !keys.iter().all(|k| run.extra.has(k)) {
            run.log_error(
                "6897, can not find filament_volume_map/filament_nozzle_map/filament_map under Nozzle Manual mode",
            );
            return Err(stop(INVALID_PARAMS, number));
        }
        if !by_nozzle {
            let stats = get_extruder_nozzle_stats(config.strings("extruder_nozzle_stats").unwrap_or_default());
            let types = config.enums("nozzle_volume_type").unwrap_or_default();
            let volume = |extruder: usize| {
                let several = stats.get(extruder).is_some_and(|s| s.len() > 1);
                let volume = types.get(extruder).copied().unwrap_or(NozzleVolumeType::Standard.to_i32());
                (!several && volume != NozzleVolumeType::Hybrid.to_i32()).then_some(volume)
            };
            let mut volumes = run.extra.ints("filament_volume_map").unwrap_or_default().to_vec();
            volumes.resize(project.filament_count, NozzleVolumeType::Standard.to_i32());
            for (own, nozzle) in volumes.iter_mut().zip(&map) {
                *own = volume(*nozzle as usize - 1).unwrap_or(*own);
            }
            set(&mut run.extra, "filament_volume_map", &volumes)?;
        }
        for key in &keys[..2] {
            if let Some(map) = run.extra.ints(key) {
                set(&mut plate.config, key, map)?;
            }
        }
    }
    let banned = |(i, nozzle): (usize, &i32)| unprintable[*nozzle as usize - 1].contains(&(i as i32 + 1));
    if let Some(filament) = map.iter().enumerate().position(banned) {
        let number = filament + 1;
        run.log_error(&format!(
            "plate {number} : some filaments can not be mapped under manual mode for multi extruder printer "
        ));
        // The original reports the number of the filament here instead of the plate.
        return Err(stop(FILAMENT_CAN_NOT_MAP, filament + 1));
    }
    let printable = config.ints("filament_printable").unwrap_or_default();
    let refused = |id: &&i32| {
        let i = **id as usize - 1;
        let nozzle = map.get(i).copied().unwrap_or(1);
        i < project.filament_count && printable.get(i).is_some_and(|status| status >> (nozzle - 1) & 1 == 0)
    };
    match used.iter().find(refused) {
        Some(&id) => {
            let filament = id as usize - 1;
            let kind = config.get_filament_type(filament).1;
            let extruder = map.get(filament).copied().unwrap_or(1);
            run.log_error(&format!(
                "plate {number} : filament {kind} can not be printed on extruder {extruder}, under manual mode for multi extruder printer"
            ));
            Err(stop(FILAMENTS_NOT_SUPPORTED_BY_EXTRUDER, number))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod new_file_tests {
    use super::*;

    /// A folder with an earlier export and a file that only looks like a draft.
    fn earlier() -> (tempfile::TempDir, String) {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("plate_1.gcode"), "old").unwrap();
        std::fs::write(folder.path().join("plate_1.gcode.tmp"), "unrelated").unwrap();
        let directory = folder.path().to_str().unwrap().to_string();
        (folder, directory)
    }

    fn contents(directory: &str) -> Vec<(String, String)> {
        let mut all: Vec<_> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap())
            .map(|e| (e.file_name().into_string().unwrap(), std::fs::read_to_string(e.path()).unwrap()))
            .collect();
        all.sort();
        all
    }

    fn files(gcode: &str) -> Vec<(String, String)> {
        vec![("plate_1.gcode".into(), gcode.into()), ("plate_1.gcode.tmp".into(), "unrelated".into())]
    }

    #[test]
    fn success_replaces_the_old_file_and_leaves_other_drafts() {
        let (_folder, directory) = earlier();
        let file = NewFile::open(&directory, &Print::default()).unwrap();
        assert_eq!(std::fs::read_to_string(&file.path).unwrap(), "old");
        let path = file.finish(b"new").unwrap();
        assert_eq!(path, format!("{directory}/plate_1.gcode"));
        assert_eq!(contents(&directory), files("new"));
    }

    #[test]
    fn a_cancelled_export_keeps_the_old_file() {
        let (_folder, directory) = earlier();
        drop(NewFile::open(&directory, &Print::default()).unwrap());
        assert_eq!(contents(&directory), files("old"));
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let (_folder, directory) = earlier();
        let mut file = NewFile::open(&directory, &Print::default()).unwrap();
        // A handle that cannot write fails on every system.
        file.file = std::fs::File::open(&file.draft).unwrap();
        let path = file.path.clone();
        let Err(Error::Slicing(text)) = file.finish(b"new") else { panic!("the write succeeded") };
        assert_eq!(text, format!("G-code export to {path} failed.\nIs the disk full?\n"));
        assert_eq!(contents(&directory), files("old"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_with_the_draft_name_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().to_str().unwrap();
        let (other, link) = (folder.path().join("other"), folder.path().join("plate_1.gcode.tmp"));
        std::fs::write(&other, "unrelated").unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        NewFile::open(directory, &Print::default()).unwrap().finish(b"new").unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "unrelated");
        assert_eq!(std::fs::read_link(&link).unwrap(), other);
        assert_eq!(std::fs::read_to_string(folder.path().join("plate_1.gcode")).unwrap(), "new");
    }
}
