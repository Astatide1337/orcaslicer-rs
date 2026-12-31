//! Slices a model with the settings of a G-code file and compares the result with that file.
//!
//! `plate_replay <official.gcode> <model.obj[;more.obj]> <out.gcode> [paths.txt]`
//!
//! `cases` holds results of the program for profiles and settings that corpus.py picked at random.
//!
//! The model stays where its file puts it, which the program does with `--arrange 0`.
use orca_config::keys::EXTRUDER_RETRACT_KEYS;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_geometry::Transformation;
use orca_model::{Model, ModelVolumeType};
use orca_slicer::print::Print;
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath};
use rayon::prelude::*;
use std::fmt::Write;
use std::path::Path;

/// The path names one file for each object, separated by semicolons.
fn read_model(paths: &str) -> Model {
    let mut model = Model::default();
    for path in paths.split(';').map(Path::new) {
        let (mesh, _) = orca_mesh::obj::load_obj(path).unwrap();
        let object = model.add_object();
        object.name = path.file_name().unwrap().to_string_lossy().into();
        object.input_file = path.to_string_lossy().into();
        object.add_volume(mesh.its().clone(), ModelVolumeType::ModelPart);
        object.add_instance(Transformation::default());
        object.ensure_on_bed(false);
    }
    model
}

/// The settings in the file at `path`, and those that `hidden` beside it has because the program leaves them out.
fn settings(path: &Path, official: &str) -> DynamicConfig {
    let mut config = DynamicConfig::full_print_config();
    // The file leaves out what is not set.
    config.null_nullables().unwrap();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    config.load_gcode(official.as_bytes(), &mut context).unwrap();
    let hidden = std::fs::read_to_string(path.with_file_name("hidden")).unwrap_or_default();
    for (key, value) in hidden.lines().filter_map(|l| l.split_once(" = ")) {
        config.set_deserialize(key, value, &mut context).unwrap();
    }
    // Nor does it show a setting of the printer that no filament replaces. The program has a nil for it then.
    let count = config.floats("filament_diameter").map_or(1, <[f64]>::len);
    for key in EXTRUDER_RETRACT_KEYS.iter().map(|k| format!("filament_{k}")) {
        if config.get(&key).is_none() {
            config.set_deserialize(&key, &vec!["nil"; count].join(","), &mut context).unwrap();
        }
    }
    // The program keeps the blanks around a text from a profile.
    for (key, text) in official.lines().filter_map(|l| l.strip_prefix("; ")?.split_once(" = ")) {
        if let Some(Value::String(old)) = config.get(key).map(|o| &o.value)
            && text.trim_ascii() != text
        {
            let blanks = text.split_at(text.len() - text.trim_ascii_start().len()).0;
            let new = format!("{blanks}{old}{}", &text[text.trim_ascii_end().len()..]);
            config.set(key, Value::String(new)).unwrap();
        }
    }
    // Loading a file tidies this text, which the program does not do with a profile.
    if let Some(thumbnails) = official.lines().find_map(|l| l.strip_prefix("; thumbnails = ")) {
        config.set("thumbnails", Value::String(thumbnails.into())).unwrap();
    }
    // The file shows the purge volumes with their factor. A factor of 1 or more leaves no doubt what they were.
    let numbers = |key: &str| match config.get(key).map(|o| &o.value) {
        Some(Value::Floats(v)) => v.clone(),
        _ => vec![],
    };
    let (mut volumes, factors) = (numbers("flush_volumes_matrix"), numbers("flush_multiplier"));
    let count = volumes.len().div_ceil(factors.len().max(1)).max(1);
    volumes.iter_mut().enumerate().for_each(|(i, v)| *v = (*v / factors[i / count]).round());
    if volumes.len() > 1 {
        config.set("flush_volumes_matrix", Value::Floats(volumes)).unwrap();
    }
    config
}

/// Random numbers in the scripts of a printer start from the clock, so a file with them is compared with the
/// results of all seeds that this many tries reach.
const SEEDS: u32 = 400;

/// Writes one line for each path, as main.cpp does.
fn show(out: &mut String, at: &str, e: &ExtrusionEntity) {
    let mut path = |kind: &str, p: &ExtrusionPath| {
        let sizes = (p.width.to_bits(), p.height.to_bits(), p.mm3_per_mm.to_bits());
        write!(out, "{at}{kind} {} {:08x} {:08x} {:016x}", p.role as u8, sizes.0, sizes.1, sizes.2).unwrap();
        p.polyline.points.iter().for_each(|q| write!(out, " {},{},{}", q.x, q.y, q.z).unwrap());
        out.push('\n');
    };
    match e {
        ExtrusionEntity::Path(p) => path("", p),
        ExtrusionEntity::MultiPath { paths, .. } => paths.iter().for_each(|p| path(" multi", p)),
        ExtrusionEntity::Loop(l) => l.paths.iter().for_each(|p| path(" loop", p)),
        ExtrusionEntity::Collection(c) => show_all(out, at, c),
    }
}
fn show_all(out: &mut String, at: &str, c: &ExtrusionEntityCollection) {
    writeln!(out, "{at} collection {}", u8::from(c.no_sort)).unwrap();
    c.entities.iter().for_each(|e| show(out, &format!("{at} ."), e));
}
fn paths(print: &Print, plate: &orca_export::plate::Plate) -> String {
    let mut out = String::new();
    for (o, object) in print.objects.iter().enumerate() {
        for (l, (r, region)) in object.layers.iter().flat_map(|l| l.regions.iter().enumerate().map(move |r| (l, r))) {
            show_all(&mut out, &format!("{o} layer {:.6} region {r} walls", l.print_z), &region.perimeters);
            show_all(&mut out, &format!("{o} layer {:.6} region {r} fills", l.print_z), &region.fills);
        }
        for l in &object.support_layers {
            show_all(&mut out, &format!("{o} support {:.6}", l.print_z), &l.fills);
        }
    }
    for group in &plate.skirts {
        out.push_str("skirt collection 0\n");
        group.skirt.iter().for_each(|l| show(&mut out, "skirt .", &ExtrusionEntity::Loop(l.clone())));
        for brim in &group.brims {
            out.push_str("brim collection 0\n");
            brim.paths.iter().for_each(|e| show(&mut out, "brim .", e));
        }
    }
    out
}

fn slice(config: DynamicConfig, model: Model, official: &str, dump: Option<&String>) -> orca_export::Export {
    let mut print = Print::default();
    let mut model = model;
    // Files for Bambu Lab printers name the objects by numbers that only count up.
    let ids = official.lines().find_map(|l| l.strip_prefix("; model label id: ")).unwrap_or_default();
    let instances = model.objects.iter_mut().flat_map(|o| &mut o.instances);
    instances.zip(ids.split(',')).for_each(|(i, id)| i.loaded_id = id.parse().ok());
    let bambu = config.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab"));
    print.apply(model, config).unwrap();
    print.settings.is_bbl_printer = bambu;
    let plate = orca_export::plate::process(&mut print, 0).unwrap();
    if let Some(file) = dump {
        std::fs::write(file, paths(&print, &plate)).unwrap();
    }
    let first = orca_export::export(&print, &plate, 0).unwrap();
    if !official.contains("random(") {
        return first;
    }
    let other = |seed| Some(orca_export::export(&print, &plate, seed).unwrap()).filter(|e| same(&e.gcode, official));
    (0..SEEDS).into_par_iter().find_map_any(other).unwrap_or(first)
}

fn same(ours: &str, theirs: &str) -> bool {
    lines(ours) == lines(theirs)
}

/// Without the time of the export.
fn lines(gcode: &str) -> Vec<&str> {
    gcode.lines().filter(|l| !l.starts_with("; generated by ")).collect()
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let official = std::fs::read_to_string(&args[0]).unwrap();
    let config = settings(Path::new(&args[0]), &official);
    let model = read_model(&args[1]);
    let start = std::time::Instant::now();
    let export = slice(config, model, &official, args.get(3));
    eprintln!("sliced in {:?}", start.elapsed());
    std::fs::write(&args[2], &export.gcode).unwrap();
    export.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
    let (ours, theirs) = (lines(&export.gcode), lines(&official));
    let same = ours.iter().zip(&theirs).take_while(|(a, b)| a == b).count();
    if same == ours.len() && same == theirs.len() {
        println!("identical: {same} lines");
    } else {
        println!("line {same} differs: {:?} instead of {:?}", ours.get(same), theirs.get(same));
        std::process::exit(1);
    }
}

#[cfg(test)]
fn models(dir: &Path) -> String {
    let files = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
    let files = files.filter(|f| f.extension().is_some_and(|e| e == "obj"));
    let mut files: Vec<_> = files.map(|f| f.to_str().unwrap().to_string()).collect();
    files.sort();
    files.join(";")
}

#[test]
fn stored_cases_are_identical() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases");
    let cases: Vec<_> = std::fs::read_dir(cases).unwrap().map(|d| d.unwrap().path()).collect();
    assert!(!cases.is_empty());
    // Its supports on a tilted bed depend on the last digit of a sine, which other math libraries round differently.
    let glibc = cfg!(all(target_os = "linux", target_env = "gnu"));
    cases.par_iter().filter(|dir| glibc || !dir.ends_with("s72641_10")).for_each(|dir| {
        let file = dir.join("plate_1.gcode");
        let official = std::fs::read_to_string(&file).unwrap();
        let export = slice(settings(&file, &official), read_model(&models(dir)), &official, None);
        assert!(same(&export.gcode, &official), "{} differs", dir.display());
    });
}

#[test]
fn first_tool_change_only_sees_complete_start_lines() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s30_0");
    let file = dir.join("plate_1.gcode");
    let official = std::fs::read_to_string(&file).unwrap();
    for (start, expected) in [("T1", "; previous -1"), ("T1\n", "; previous 1")] {
        let mut config = settings(&file, &official);
        config.set("machine_start_gcode", Value::String(start.into())).unwrap();
        config.set("change_filament_gcode", Value::String("; previous {previous_extruder}".into())).unwrap();
        let export = slice(config, read_model(&models(&dir)), &official, None);
        assert_eq!(export.gcode.lines().find(|l| l.starts_with("; previous ")), Some(expected));
    }
}

/// Whatever the official program does with these settings, none of it may come out silently different.
#[test]
fn unported_plates_are_refused() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s11_15");
    let file = dir.join("plate_1.gcode");
    let config = settings(&file, &std::fs::read_to_string(&file).unwrap());
    let refusal = |changes: &[(&str, &str)], change: &dyn Fn(&mut Model)| {
        let mut config = config.clone();
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        for (key, value) in changes {
            config.set_deserialize(key, value, &mut context).unwrap();
        }
        let mut model = read_model(&models(&dir));
        change(&mut model);
        let mut print = Print::default();
        print.apply(model, config).unwrap();
        orca_export::plate::process(&mut print, 0).err().map(|e| e.to_string()).unwrap_or_default()
    };
    let by_object = [("print_sequence", "by object")];
    let copy = |m: &mut Model| {
        m.objects[0].add_instance(Transformation::default());
    };
    assert!(refusal(&by_object, &copy).contains("too close to others"));
    let hide = |m: &mut Model| m.objects[0].instances[0].printable = false;
    assert!(refusal(&by_object, &hide).contains("No object can be printed"));
    assert!(refusal(&[], &hide).contains("No object can be printed"));
}
