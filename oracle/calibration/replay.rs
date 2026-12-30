use orca_calibration::{Mode::*, Params, Project, prepare};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_slicer::print::Print;
use std::io::Write;

// Same option bit dump as presets_replay.
fn exact(opt: &orca_config::ConfigOption) -> String {
    use orca_config::Value::*;
    use std::fmt::Write;
    let mut s = opt.serialize().unwrap();
    let mut add = |x: &f64| write!(s, "#{:016x}", x.to_bits()).unwrap();
    match &opt.value {
        Float(d) | Percent(d) => add(d),
        FloatOrPercent(d) => add(&d.value),
        Floats(ds) | Percents(ds) => ds.iter().for_each(add),
        FloatsOrPercents(ds) => ds.iter().for_each(|d| add(&d.value)),
        Point(p) => p.iter().for_each(add),
        Point3(p) => p.iter().for_each(add),
        Points(ps) => ps.iter().flatten().for_each(add),
        PointsGroups(gs) => gs.iter().flatten().flatten().for_each(add),
        _ => {}
    }
    s
}

fn setup(input: &str, resources: &std::path::Path) -> (Project, Vec<u8>) {
    let mut lines = input.lines();
    let mut words = lines.next().unwrap().split_whitespace();
    let mut number = || words.next().unwrap().parse::<f64>().unwrap();
    let id = number() as i32;
    let mode = match id {
        5 => None,
        1 => Some(PressureLine),
        2 => Some(PressurePattern),
        3 => Some(PressureTower),
        6 => Some(Temperature),
        7 => Some(VolumetricSpeed),
        8 => Some(Vfa),
        9 => Some(Retraction),
        10 => Some(Frequency),
        11 => Some(Damping),
        12 => Some(Cornering),
        _ => panic!(),
    };
    let mut params = Params {
        start: number(),
        end: number(),
        step: number(),
        test_model: number() as usize,
        nozzle_based_resize: number() != 0.,
        frequency_x: [number(), number()],
        frequency_y: [number(), number()],
        shaper_type: words.next().unwrap().into(),
        ..Default::default()
    };
    params.extruder = words.next().map_or(0, |i| i.parse().unwrap());
    params.print_numbers = mode == Some(PressureLine) && params.test_model == 1;
    if mode == Some(PressurePattern) && params.test_model != 0 {
        params.speeds = vec![80., 100.];
        params.accelerations = vec![500., 1000.];
    }
    let mut c = DynamicConfig::full_print_config();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for line in lines {
        let (k, v) = line.split_once('=').unwrap();
        c.set_deserialize(k, v, &mut context).unwrap();
    }
    let project = if let Some(mode) = mode {
        prepare(mode, &c, params).unwrap()
    } else {
        use orca_calibration::flow::{Pass::*, Pattern::*, flowrate};
        flowrate(
            resources,
            &c,
            [Coarse, Fine, Yolo, Perfectionist][params.test_model],
            if params.nozzle_based_resize { ArchimedeanChords } else { Monotonic },
        )
        .unwrap()
    };
    let mut out = Vec::new();
    let p = &project.params;

    for v in [p.start, p.end, p.step, p.vfa_layer_height] {
        out.extend(v.to_le_bytes());
    }
    for o in &project.model.objects {
        for t in [o.instances[0].transform, o.volumes[0].transform] {
            for v in t.matrix.into_iter().flatten() {
                out.extend(v.to_le_bytes());
            }
        }
        let m = &o.volumes[0].mesh;
        out.extend((m.vertices().len() as u32).to_le_bytes());
        for x in m.vertices().iter().flatten() {
            out.extend(x.to_le_bytes());
        }
        out.extend((m.indices().len() as u32).to_le_bytes());
        for &x in m.indices().iter().flatten() {
            out.extend((x as u32).to_le_bytes());
        }
        writeln!(out, "{}", o.name).unwrap();
        for (config, mut keys) in
            [(&project.settings, project.settings.diff(&c)), (&o.config, o.config.keys().map(String::from).collect())]
        {
            keys.sort();
            for k in keys {
                writeln!(out, "{k}={}", exact(config.get(&k).unwrap())).unwrap();
            }
        }
    }
    for item in &project.model.custom_gcode.gcodes {
        out.extend(item.print_z.to_le_bytes());
        out.extend(item.extra.as_bytes());
    }
    (project, out)
}

fn slice(project: Project) -> Result<String, String> {
    let mut print = Print::default();
    print.settings.is_bbl_printer =
        project.settings.string("printer_model").is_some_and(|name| name.starts_with("Bambu Lab"));
    print.apply(project.model, project.settings).unwrap();
    if let Some(issue) = print.validate().error {
        return Err(issue.message);
    }
    let plate = orca_export::plate::process_valid(&mut print, 0).unwrap();
    Ok(orca_export::run::export_calibrated(&print, &plate, 0, project.mode.map(|mode| (mode, &project.params)))
        .unwrap()
        .gcode)
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let (project, model) = setup(&std::fs::read_to_string(&args[1]).unwrap(), std::path::Path::new(&args[4]));
    std::fs::write(&args[2], model).unwrap();
    match slice(project) {
        Ok(gcode) => std::fs::write(&args[3], gcode).unwrap(),
        Err(message) => {
            std::fs::write(format!("{}.validation", args[3]), message).unwrap();
            std::process::exit(2)
        }
    }
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn original_calibration_files() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/calibration/cases");
    for name in ["tower", "line", "retraction", "pattern", "belt", "dual-line", "dual-tower"] {
        let case = dir.join(name);
        let (project, model) = setup(&std::fs::read_to_string(case.join("input")).unwrap(), &dir);
        assert_eq!(model, std::fs::read(case.join("cpp")).unwrap(), "{name} setup");
        let without_stamp = |mut text: String| {
            let prefix = "; generated by OrcaSlicer 2.5.5 on ";
            let start = text.find(prefix).unwrap() + prefix.len();
            let end = start + "YYYY-MM-DD at HH:MM:SS".len();
            assert_eq!(text.as_bytes()[end], b'\n');
            text.replace_range(start..end, "");
            text
        };
        use std::io::Read;
        let compressed = std::fs::File::open(case.join("cpp.gcode.gz")).unwrap();
        let mut original = String::new();
        flate2::read::GzDecoder::new(compressed).read_to_string(&mut original).unwrap();
        assert_eq!(without_stamp(slice(project).unwrap()), without_stamp(original), "{name} G-code");
    }
}
