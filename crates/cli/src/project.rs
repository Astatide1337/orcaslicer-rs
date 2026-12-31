//! What a project file says about the printer, process and filaments that it was made with, and its plates.

use crate::presets::Loaded;
use crate::report::{
    DATA_FILE_ERROR, Exit, FILE_VERSION_NOT_SUPPORTED, FILELIST_INVALID_ORDER, INVALID_PARAMS,
    MODIFIED_PARAMS_TO_PRINTER, POSTPROCESS_NOT_SUPPORTED, Result, SLICING_ERROR,
};
use crate::run::Run;
use crate::settings::{invalid, option, per_nozzle};
use orca_config::enums::{NozzleVolumeType, PrintSequence, TimelapseType};
use orca_config::escape::unescape_strings;
use orca_config::variants::{MACHINE, PROCESS};
use orca_config::{DynamicConfig, Value};
use orca_model::Model;
use orca_plates::{PartPlate, PartPlateList, Shapes};
use orca_presets::Kind;
use orca_project::{EmbeddedPreset, FileVersion, LoadStrategy, Plate, Project};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The version of file formats that the original compares with.
const VERSION: [i32; 2] = [2, 5];
/// `bed3d_ax3s_default_tip_radius`: early versions made plates this much larger.
const OLD_MARGIN: f64 = 1.25;

/// A preset that the project uses, and the one of a vendor that it is or builds on.
#[derive(Debug, Default, Clone)]
pub struct Named {
    pub name: String,
    pub system: String,
}

/// The first input file if it is a project, or what is assumed without one.
#[derive(Debug)]
pub struct Source {
    /// A slicer of this family wrote it and no other files follow, so that its places and settings count.
    pub native: bool,
    /// Its places and pictures are those of a version before 1.5.9.
    old: bool,
    pub config: DynamicConfig,
    pub printer: Named,
    pub process: Named,
    pub filaments: Vec<Named>,
    pub volumes: Vec<NozzleVolumeType>,
    pub upward: Vec<String>,
    /// Printers that the process works with.
    pub printers: Vec<String>,
    /// The changed settings of the process, of each filament and of the printer.
    pub different: Vec<String>,
    pub plates: Vec<Plate>,
    pub assembly: Vec<(orca_plates::AssemblePlate, DynamicConfig)>,
    /// Title, author and so on.
    pub metadata: BTreeMap<String, String>,
    pub presets: Vec<EmbeddedPreset>,
    /// The files in the project, for its pictures and attachments.
    pub parts: BTreeMap<String, Vec<u8>>,
    version: FileVersion,
    size: [f64; 3],
    clearances: [Option<f32>; 3],
}
impl Default for Source {
    fn default() -> Self {
        Self {
            native: false,
            old: false,
            config: DynamicConfig::default(),
            printer: Named::default(),
            process: Named::default(),
            filaments: vec![],
            volumes: vec![NozzleVolumeType::Standard],
            upward: vec![],
            printers: vec![],
            different: vec![],
            plates: vec![],
            assembly: vec![],
            metadata: BTreeMap::new(),
            presets: vec![],
            parts: BTreeMap::new(),
            version: FileVersion::default(),
            size: [0.; 3],
            clearances: [None; 3],
        }
    }
}

const CLEARANCES: [&str; 3] =
    ["extruder_clearance_height_to_rod", "extruder_clearance_height_to_lid", "extruder_clearance_radius"];

/// Width and depth of the bed as whole millimetres.
fn bed_size(points: &[[f64; 2]]) -> [f64; 2] {
    [0, 1].map(|axis| {
        let values = || points.iter().map(|p| p[axis]);
        (values().fold(f64::MIN, f64::max) - values().fold(f64::MAX, f64::min)).trunc()
    })
}

fn points(config: &DynamicConfig, key: &str) -> Vec<[f64; 2]> {
    match config.get(key).map(|o| &o.value) {
        Some(Value::Points(p)) => p.clone(),
        _ => vec![],
    }
}

/// Only these entries are consumed by export_3mf. In particular, the mesh
/// XML is often larger than the geometry and need not live through slicing.
fn retain_export_parts(project: &mut Project) {
    let pictures: BTreeSet<_> = project
        .plates
        .iter()
        .flat_map(|plate| orca_project::thumbnails::PICTURES.iter().filter_map(|(key, _)| plate.settings.get(*key)))
        .collect();
    project.parts.retain(|name, _| name.starts_with("Auxiliaries/") || pictures.contains(name));
}

#[test]
fn retain_pictures_from_all_plates_and_attachments() {
    let mut p = Project::default();
    p.parts.insert("3D/Objects/part.model".into(), vec![1]);
    p.parts.insert("Auxiliaries/Model Pictures/cover.png".into(), vec![2]);
    for i in 0..2 {
        let mut plate = Plate::default();
        for (key, _) in orca_project::thumbnails::PICTURES {
            let name = format!("custom/{i}/{key}");
            p.parts.insert(name.clone(), vec![i]);
            plate.settings.insert(key.into(), name);
        }
        p.plates.push(plate);
    }
    retain_export_parts(&mut p);
    assert!(!p.parts.contains_key("3D/Objects/part.model"));
    assert_eq!(p.parts.len(), 9);
    assert_eq!(p.parts["Auxiliaries/Model Pictures/cover.png"], [2]);
    assert_eq!(p.parts["custom/1/pick_file"], [1]);
}

/// Reads a `.3mf`. Only the first input file brings its settings and plates with it.
pub fn read(run: &mut Run, file: &str, first: bool) -> Result<(Model, Source)> {
    let unreadable = |reason| {
        eprintln!("{file}: {reason}");
        DATA_FILE_ERROR
    };
    let mut wanted = LoadStrategy::LOAD_MODEL | LoadStrategy::ADD_DEFAULT_INSTANCES;
    if std::env::var_os("ORCA_GUI_PROGRESS").is_some() {
        wanted |= LoadStrategy::EXACT;
    }
    if first {
        if !run.numbers("clone_objects").is_empty() || !run.numbers("load_filament_ids").is_empty() {
            return Err(INVALID_PARAMS.into());
        }
        wanted |= LoadStrategy::LOAD_CONFIG | LoadStrategy::LOAD_AUXILIARY;
    }
    let plate = usize::try_from(run.chosen()).unwrap_or(0);
    let mut project = orca_project::load_plate(Path::new(file), wanted, plate)
        .map_err(|_| unreadable("Loading of a model file failed."))?;
    for face in &project.dropped_paint {
        run.log_warning(&format!("set_triangle_from_string: dropping malformed paint data of triangle {face}"));
    }
    if project.model.objects.is_empty() {
        return Err(unreadable("The supplied file couldn't be read because it's empty.").into());
    }
    for object in &mut project.model.objects {
        object.input_file = file.into();
    }
    retain_export_parts(&mut project);
    let Project { metadata, presets, parts, .. } = project;
    if !project.native {
        let (config, plates) = (project.config, project.plates);
        let source = Source { config, plates, metadata, presets, parts, ..Source::default() };
        run.report.substitutions(file, &project.substitutions.substitutions);
        return Ok((project.model, source));
    }
    if !first {
        return Err(FILELIST_INVALID_ORDER.into());
    }
    let [major, minor, _] = project.version.numbers;
    if !run.flag("allow_newer_file") && [major, minor] > VERSION {
        return Err(FILE_VERSION_NOT_SUPPORTED.into());
    }
    if run.given.bool("normative_check").unwrap_or(true)
        && let Some(scripts) = project.config.strings("post_process").filter(|s| !s.is_empty())
    {
        run.log_error(&format!("normative_check: postprocess not supported, array size {}", scripts.len()));
        return Err(POSTPROCESS_NOT_SUPPORTED.into());
    }
    let source = Source { metadata, presets, parts, ..Source::new(project.config, project.plates, project.version) };
    run.report.substitutions(file, &project.substitutions.substitutions);
    Ok((project.model, source))
}

impl Source {
    fn new(mut config: DynamicConfig, plates: Vec<Plate>, version: FileVersion) -> Self {
        // Asking for these creates them.
        let created = [
            "printer_model",
            MACHINE.variant,
            PROCESS.variant,
            "upward_compatible_machine",
            "print_compatible_printers",
            "different_settings_to_system",
            "printable_area",
        ];
        created.iter().for_each(|key| _ = option(&mut config, key));
        let names = config.strings("filament_settings_id").unwrap_or_default().to_vec();
        let nozzles = config.floats("nozzle_diameter").map_or(1, <[f64]>::len);
        let keys = ["nozzle_volume_type", "default_nozzle_volume_type"];
        let volumes = per_nozzle(&config, &keys, nozzles, NozzleVolumeType::Standard);

        let mut parents = config.strings("inherits_group").unwrap_or_default();
        if config.has("inherits_group") && parents.len() != names.len() + 2 {
            let (has, count) = (parents.len(), names.len());
            eprintln!("Warning: inherits_group has {has} entries, expected {} for {count} filaments", count + 2);
            if has < 2 {
                parents = &[];
            }
        }
        let named = |name: &str, parent: Option<&String>| Named {
            name: name.into(),
            system: parent.filter(|p| !p.is_empty()).map_or(name, String::as_str).into(),
        };
        let own = |key| config.string(key).unwrap_or_default();
        let printer = named(own("printer_settings_id"), parents.last());
        let process = named(own("print_settings_id"), parents.first());
        let of_filaments = parents.get(1..parents.len().max(2) - 1).unwrap_or_default();
        let filaments = names.iter().enumerate().map(|(i, name)| named(name, of_filaments.get(i))).collect();

        let list = |key| config.strings(key).unwrap_or_default().to_vec();
        let (upward, printers) = (list("upward_compatible_machine"), list("print_compatible_printers"));
        let different = list("different_settings_to_system");
        let area = points(&config, "printable_area");
        let [width, depth] = if area.len() >= 4 { bed_size(&area) } else { [0.; 2] };
        let height = config.float("printable_height").unwrap_or_default().trunc();
        let clearances = CLEARANCES.map(|key| config.float(key).map(|v| v as f32).filter(|v| *v != 0.));
        Self {
            native: true,
            old: version.is_before([1, 5, 9]) && !config.is_empty(),
            printer,
            process,
            filaments,
            volumes,
            upward,
            printers,
            different,
            plates,
            version,
            size: [width, depth, height],
            clearances,
            config,
            ..Self::default()
        }
    }

    /// Settings that a file of this version cannot have meant.
    pub fn has_unknown_wrapping_detection(&self) -> bool {
        self.native && self.version.is_before([2, 2, 0])
    }

    /// Whether the pictures come from a version that made other ones.
    pub fn has_old_pictures(&self) -> bool {
        self.old
    }

    /// Whether the printer needs other distances between objects printed one after another than it did.
    pub fn clearances_changed(&self, config: &DynamicConfig) -> bool {
        let new = CLEARANCES.map(|key| config.float(key).unwrap_or_default());
        self.clearances.iter().zip(new).any(|(old, new)| old.is_some_and(|old| f64::from(old) != new))
    }
}

/// `PresetBundle::convert_filament_preset_name`: these filaments were split up by nozzle later.
fn current_filament_name<'a>(printer: &str, name: &'a str) -> &'a str {
    match (printer, name) {
        ("Bambu Lab H2D 0.6 nozzle", "Bambu PLA Basic @BBL H2D") => "Bambu PLA Basic @BBL H2D 0.6 nozzle",
        ("Bambu Lab H2D 0.6 nozzle", "Bambu PLA Matte @BBL H2D") => "Bambu PLA Matte @BBL H2D 0.6 nozzle",
        ("Bambu Lab H2D 0.6 nozzle", "Bambu ABS @BBL H2D") => "Bambu ABS @BBL H2D 0.6 nozzle",
        ("Bambu Lab H2D 0.8 nozzle", "Bambu PETG HF @BBL H2D 0.6 nozzle") => "Bambu PETG HF @BBL H2D 0.8 nozzle",
        ("Bambu Lab H2D 0.8 nozzle", "Bambu ASA @BBL H2D 0.6 nozzle") => "Bambu ASA @BBL H2D 0.8 nozzle",
        _ => name,
    }
}

impl Source {
    /// The filament in `slot` (from 0 up) as its vendor sells it now.
    pub fn current_filament(&self, run: &mut Run, slot: usize) -> Option<Loaded> {
        let system = self.filaments[slot].system.as_str();
        if system.is_empty() {
            return None;
        }
        let name = current_filament_name(&self.printer.name, system);
        let config = run.project_preset(Kind::Filament, name, Some(slot + 1))?.clone();
        let ids = self.config.strings("filament_ids").unwrap_or_default();
        Some(Loaded {
            config,
            kind: Kind::Filament,
            name: name.into(),
            filament_id: ids.get(slot).cloned().unwrap_or_default(),
            is_system: false,
        })
    }

    /// A project must not claim a larger printer than its preset.
    pub fn check_size(&self, preset: &DynamicConfig) -> Result<()> {
        let area = match preset.get("printable_area").map(|o| &o.value) {
            Some(Value::Points(area)) if area.len() >= 4 => area.as_slice(),
            _ => return Ok(()),
        };
        let side = |i: usize| {
            let (low, high) = area.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p[i]), h.max(p[i])));
            (high - low).trunc()
        };
        let sizes = [side(0), side(1), preset.float("printable_height").unwrap_or_default().trunc()];
        if sizes.iter().all(|s| *s > 0.) && self.size.iter().zip(sizes).any(|(own, preset)| *own > preset) {
            let [x, y, z] = self.size;
            let message = format!("Printer Settings: the printable size {{{x}, {y}, {z}}} exceeds the default size.");
            return Err(Exit { message, ..MODIFIED_PARAMS_TO_PRINTER.into() });
        }
        Ok(())
    }

    /// `load_project_preset`: settings that the project has not changed follow the vendor's preset, and those that it
    /// does not know get a value. `column` is where the project lists what it changed. With `only_new` it keeps all that it has.
    pub fn refresh(
        &self,
        run: &mut Run,
        config: &mut DynamicConfig,
        kind: Kind,
        column: usize,
        only_new: bool,
    ) -> Result<()> {
        const PRIVATE: &[&str] = &[
            "print_host",
            "print_host_webui",
            "printhost_apikey",
            "printhost_cafile",
            "printhost_user",
            "printhost_password",
            "printhost_port",
        ];
        const UNCOMPARED: &[&str] = &["inherits", "print_settings_id", "filament_settings_id", "printer_settings_id"];
        const NOT_TAKEN: &[&str] = &[
            "inherits",
            "compatible_printers",
            "compatible_prints",
            "compatible_printers_condition",
            "compatible_prints_condition",
            "print_settings_id",
            "printer_settings_id",
        ];
        let (system, columns) = match kind {
            Kind::Machine => (&self.printer.system, MACHINE),
            _ => (&self.process.system, PROCESS),
        };
        if system.is_empty() {
            return Ok(());
        }
        let mut whole = kind.defaults();
        let keys: Vec<&str> = kind.keys().filter(|k| !PRIVATE.contains(k)).collect();
        whole.apply_only(config, keys.iter().copied(), true).map_err(invalid)?;
        if let Some(now) = run.project_preset(kind, system, None) {
            let mut different = vec![];
            unescape_strings(self.different.get(column).map_or("", String::as_str), &mut different);
            let different: Vec<&str> = different.iter().map(String::as_str).chain(UNCOMPARED.iter().copied()).collect();
            whole.update_non_diff_values_to_base_config(now, &keys, &different, columns).map_err(invalid)?;
        }
        for key in keys.into_iter().filter(|k| !NOT_TAKEN.contains(k)) {
            let Some(new) = whole.get(key) else { continue };
            let known = match config.get(key) {
                Some(old) => only_new || old.equals(new).map_err(invalid)?,
                None => false,
            };
            if !known {
                config.insert(key, new.clone());
            }
        }
        Ok(())
    }
}

fn failed(error: impl std::fmt::Display) -> i32 {
    eprintln!("{error}");
    SLICING_ERROR
}

fn counter_clockwise(mut bed: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let next = |i: usize| (i + 1) % bed.len();
    let area: f64 = (0..bed.len()).map(|i| bed[i][0] * bed[next(i)][1] - bed[i][1] * bed[next(i)][0]).sum();
    if area < 0. {
        bed.reverse();
    }
    bed
}

/// The middle of what all nozzles reach, in whole millimetres. 0 if there is nothing to tell.
fn shared_center(shapes: &Shapes, size: [f64; 3]) -> [f64; 2] {
    if shapes.areas.is_empty() || shapes.areas.len() != shapes.heights.len() {
        return [0.; 2];
    }
    [0, 1].map(|axis| {
        // The corners become whole numbers, as in a box of `Point`s.
        let (mut min, mut max) = (0., size[axis]);
        for area in &shapes.areas {
            let values = || area.iter().map(|p| p[axis].round());
            min = f64::max(min, values().fold(f64::MAX, f64::min));
            max = f64::min(max, values().fold(f64::MIN, f64::max));
        }
        ((min + max) / 2.).trunc()
    })
}

/// The plates and whether the bed has another size than that of the project.
pub struct Beds {
    pub list: PartPlateList,
    pub resized: bool,
}

/// How a new bed takes the objects of a project.
#[derive(Clone, Copy, PartialEq)]
enum Move {
    No,
    /// They keep their distance from the middle.
    Grown,
    /// All of them together go to the middle.
    Shrunk,
}

/// The plates of the project with the objects on them.
///
/// Without a project nothing is on them yet: the original only looks which plate an object is on when it arranges or
/// reads a project, so without either no prime tower is moved to a better place.
pub fn plates(run: &Run, source: &Source, model: Option<&mut Model>, config: &mut DynamicConfig) -> Result<Beds> {
    let shapes = Shapes::read(config);
    let [width, depth] = bed_size(&shapes.bed);
    let size = [width, depth, config.float("printable_height").unwrap_or_default().trunc()];
    let excluded = |config| points(config, "bed_exclude_area");
    let mut old = source.size;
    for (old, new) in old.iter_mut().zip(size).filter(|v| *v.0 == 0.) {
        *old = new;
    }
    let change = if !source.native || old.iter().any(|v| *v <= 0.) {
        Move::No
    } else if old.iter().zip(size).any(|(old, new)| *old > new) {
        Move::Shrunk
    } else if old[..2] != size[..2] {
        Move::Grown
    } else if !shapes.excluded.is_empty() && shapes.excluded != excluded(&source.config) {
        Move::Shrunk
    } else {
        Move::No
    };
    let resized = change != Move::No;
    let translate = source.old;
    let first = if translate { [(old[0] + OLD_MARGIN).trunc(), (old[1] + OLD_MARGIN).trunc(), old[2]] } else { old };
    // The reference allocates IDs for the plate list, unprintable plate,
    // first plate and Print (including its Model and wipe tower). Later
    // transformations such as --assemble expose the next ID in G-code.
    orca_model::ObjectId::allocate(3 + 3);
    let mut list = PartPlateList::new(first, shapes.clone());
    let Some(model) = model.filter(|_| !source.plates.is_empty()) else { return Ok(Beds { list, resized }) };

    let area = points(&source.config, "printable_area");
    let retarget = (translate || resized) && area.len() >= 4;
    if retarget {
        let bed = counter_clockwise(area);
        list.set_shapes(Shapes { bed, excluded: excluded(&source.config), ..Shapes::default() });
    }
    list.load_project_plates(model, &source.plates).map_err(failed)?;
    // Loading replaces even the initial plate. Each create_plate(false)
    // constructs a PartPlate and a Print with its model and wipe tower.
    orca_model::ObjectId::allocate(4 * source.plates.len());
    let smooth = is_smooth_timelapse(run, config);
    let occupied: Vec<_> = list.plates.iter().map(|p| occupied(p, model, config, smooth)).collect::<Result<_>>()?;
    if translate {
        for index in 1..list.plates.len() {
            let to = list.compute_origin_using_new_size(index, old[0] as i32, old[1] as i32);
            let delta = minus(to, list.plates[index].origin);
            list.plates[index].translate_all_instance(model, delta);
        }
        list.reset_size(model, old, true).map_err(failed)?;
    }
    if resized {
        move_to_new_bed(&mut list, model, config, change, old, size, &shapes, &occupied);
        list.reset_size(model, size, true).map_err(failed)?;
    }
    if retarget {
        list.set_shapes(shapes);
        list.reload_all_objects(model).map_err(failed)?;
    }
    Ok(Beds { list, resized })
}

pub fn is_smooth_timelapse(run: &Run, config: &DynamicConfig) -> bool {
    run.flag("enable_timelapse") && config.enumeration("timelapse_type") == Some(TimelapseType::Smooth)
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `check_plate_wipe_tower`: the smallest and largest corner of what is on a plate together with its prime tower.
fn occupied(plate: &PartPlate, model: &Model, config: &DynamicConfig, smooth: bool) -> Result<[[f64; 3]; 2]> {
    let mut bounds = plate.get_objects_bounding_box(model);
    let count = plate.printable_instance_size(model);
    let by_object = plate.get_real_print_seq(config).0 == PrintSequence::ByObject;
    let towers = ["wipe_tower_x", "wipe_tower_y"].map(|key| config.floats(key).filter(|v| !v.is_empty()));
    if let [Some(x), Some(y)] = towers
        && config.bool("belt_printer") != Some(true)
        && count > 0
        && !(by_object && count > 1)
    {
        let filaments = plate.get_extruders_under_cli(model, config, true, true).map_err(failed)?.len();
        if filaments > 1 || smooth {
            let tower = plate.estimate_wipe_tower_footprint(model, config, filaments, false).map_err(failed)?;
            let at = |list: &[f64]| f64::from(list.get(plate.index).copied().unwrap_or(list[0]) as f32);
            let (x, y, brim) = (at(x), at(y), f64::from(tower.brim_width as f32));
            let [width, depth] = [tower.width, tower.depth].map(|v| f64::from(v as f32));
            bounds.merge([plate.origin[0] + x - brim, plate.origin[1] + y, 0.]);
            bounds.merge([plate.origin[0] + x + width + brim, plate.origin[1] + y + depth, 0.]);
        }
    }
    Ok([bounds.min, bounds.max])
}

#[allow(clippy::too_many_arguments)]
fn move_to_new_bed(
    list: &mut PartPlateList,
    model: &mut Model,
    config: &mut DynamicConfig,
    change: Move,
    old: [f64; 3],
    size: [f64; 3],
    shapes: &Shapes,
    occupied: &[[[f64; 3]; 2]],
) {
    let gap = match shapes.excluded.as_slice() {
        [first, _, third, _, ..] => [third[0] - first[0], third[1] - first[1]],
        _ => [0.; 2],
    };
    let shared = shared_center(shapes, size);
    let mut tower = [0.; 2];
    for (index, [min, max]) in occupied.iter().enumerate() {
        let from = list.plates[index].origin;
        let to = list.compute_origin_using_new_size(index, size[0] as i32, size[1] as i32);
        let delta = [0, 1].map(|axis| {
            if change == Move::Grown {
                let delta = (to[axis] + size[axis] / 2.) - (from[axis] + old[axis] / 2.);
                if index == 0 {
                    tower[axis] = delta;
                }
                return delta;
            }
            let center = if shared[axis] != 0. {
                shared[axis]
            } else if gap[axis] > 0. && max[axis] - min[axis] > size[axis] - gap[axis] {
                size[axis] / 2.
            } else {
                (size[axis] + gap[axis]) / 2.
            };
            let delta = (to[axis] + center) - (min[axis] + max[axis]) / 2.;
            tower[axis] = delta + from[axis] - to[axis];
            delta
        });
        list.plates[index].translate_all_instance(model, [delta[0], delta[1], 0.]);
        if !config.has("wipe_tower_x") {
            continue;
        }
        for (key, shift) in ["wipe_tower_x", "wipe_tower_y"].into_iter().zip(tower) {
            if let Some(Value::Floats(places)) = config.get_mut(key).map(|o| &mut o.value) {
                let first = places.first().copied().unwrap_or_default();
                places.resize(places.len().max(index + 1), first);
                places[index] += shift;
            }
        }
    }
}

/// The keys of the project that its filaments must not change.
pub fn kept_keys(config: &DynamicConfig) -> BTreeSet<String> {
    config.keys().filter(|k| *k != "filament_extruder_variant").map(String::from).collect()
}
