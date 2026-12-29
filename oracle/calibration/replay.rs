use orca_calibration::{Mode::*, Params, Project, prepare};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_slicer::print::Print;
use std::io::Write;

fn setup(input: &str) -> (Project, Vec<u8>) {
    let mut lines = input.lines();
    let mut words = lines.next().unwrap().split_whitespace();
    let mut number = || words.next().unwrap().parse::<f64>().unwrap();
    let mode = match number() as i32 {
        3 => PressureTower,
        6 => Temperature,
        7 => VolumetricSpeed,
        8 => Vfa,
        9 => Retraction,
        10 => Frequency,
        11 => Damping,
        12 => Cornering,
        _ => panic!(),
    };
    let params = Params {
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
    let mut c = DynamicConfig::full_print_config();
    let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
    for line in lines {
        let (k, v) = line.split_once('=').unwrap();
        c.set_deserialize(k, v, &mut context).unwrap();
    }
    let project = prepare(mode, &c, params).unwrap();
    let mut out = Vec::new();
    let p = &project.params;
    let o = &project.model.objects[0];
    for v in [p.start, p.end, p.step, p.vfa_layer_height] {
        out.extend(v.to_le_bytes());
    }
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
            writeln!(out, "{k}={}", config.get(&k).unwrap().serialize().unwrap()).unwrap();
        }
    }
    (project, out)
}

fn slice(project: Project) -> String {
    let mut print = Print::default();
    print.apply(project.model, project.settings).unwrap();
    let plate = orca_export::plate::process(&mut print, 0).unwrap();
    orca_export::run::export_calibrated(&print, &plate, 0, Some((project.mode, &project.params))).unwrap().gcode
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let (project, model) = setup(&std::fs::read_to_string(&args[1]).unwrap());
    std::fs::write(&args[2], model).unwrap();
    std::fs::write(&args[3], slice(project)).unwrap();
}
