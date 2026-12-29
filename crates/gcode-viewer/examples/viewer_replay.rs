//! Same field order as oracle/gcode_viewer/main.cpp. No float formatting.
use orca_gcode_viewer::*;
use std::{
    io::{Read, Write},
    path::Path,
};
fn replay(path: &Path, commands: &str, objs: bool, mut out: impl Write) -> std::io::Result<()> {
    let mut p = Preview::open(path, 1).unwrap();
    p.tools = vec![filament("#16395980"), filament("#FFA520")];
    p.colors = p.tools.clone();
    macro_rules! word {
        ($v:expr) => {
            out.write_all(&($v as u32).to_le_bytes())?
        };
    }
    macro_rules! floats {
        ($v:expr) => {
            for x in $v {
                out.write_all(&x.to_le_bytes())?;
            }
        };
    }
    for (time, prepare) in p.estimated.into_iter().zip(p.prepare) {
        floats!([time]);
        floats!([prepare]);
    }
    word!(p.usage.len());
    for (id, row) in &p.usage {
        word!(*id);
        for pair in row.amounts {
            floats!(pair);
        }
        floats!([row.cost]);
    }
    word!(p.vertices.len());
    for v in &p.vertices {
        floats!(v.position);
        floats!([v.height, v.width, v.feedrate, v.actual_feedrate, v.mm3_per_mm, v.fan_speed, v.temperature]);
        out.write_all(&[role_id(v.role) as u8, v.kind as u8])?;
        word!(v.gcode_id);
        word!(v.layer_id);
        out.write_all(&[v.tool, v.color])?;
        floats!(v.time);
        floats!([v.layer_duration, v.pressure_advance, v.acceleration, v.jerk]);
    }
    floats!(p.total);
    floats!(p.travel);
    for t in p.roles {
        floats!(t);
    }
    let n = p.layers.len();
    word!(n);
    for l in &p.layers {
        floats!([l.z]);
        floats!(l.time);
        word!(l.unknown_colors);
    }
    if n == 0 {
        return Ok(());
    }
    for line in commands.lines() {
        let [view, roles, options, lo, hi, a, b]: [usize; 7] =
            line.split_whitespace().map(|x| x.parse().unwrap()).collect::<Vec<_>>().try_into().unwrap();
        let s = Settings {
            view: VIEWS[view],
            roles: std::array::from_fn(|i| roles >> i & 1 != 0),
            options: std::array::from_fn(|i| options >> i & 1 != 0),
            layers: [lo % n, hi % n],
            top_layer_only: options & 512 != 0,
            moves: [a, b],
            ..Default::default()
        };
        let f = p.frame(&s);
        for x in f.full.into_iter().chain(f.enabled).chain(f.visible) {
            word!(x);
        }
        if (3..=15).contains(&view) {
            floats!(f.range.bounds);
            let legend = f.range.legend();
            word!(legend.len());
            for (v, _) in legend {
                floats!([v]);
            }
        }
        for c in f.colors {
            out.write_all(&c)?;
        }
        for ids in [f.segments, f.markers] {
            word!(ids.len());
            for x in ids {
                word!(x);
            }
        }
        // Large plates would only repeat the same cases many million times.
        if objs && p.vertices.len() < 20_000 {
            let mut obj = vec![];
            let mtl = p.write_obj(&s, "toolpaths.mtl", &mut obj)?;
            for text in [&obj[..], mtl.as_bytes()] {
                word!(text.len());
                out.write_all(text)?;
            }
        }
    }
    Ok(())
}
fn main() {
    let mut commands = String::new();
    std::io::stdin().read_to_string(&mut commands).unwrap();
    replay(
        Path::new(&std::env::args_os().nth(1).unwrap()),
        &commands,
        std::env::args_os().nth(2).is_some(),
        std::io::BufWriter::new(std::io::stdout().lock()),
    )
    .unwrap();
}
#[test]
fn reference() {
    let mut actual = vec![];
    replay(Path::new("tests/small.gcode"), include_str!("../tests/settings.txt"), false, &mut actual).unwrap();
    let expected = include_bytes!("../tests/small.bin");
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.iter().zip(expected).position(|(a, b)| a != b), None);
}

/// Heater commands before their tool, a manual tool change on two heads, and the toolpaths as OBJ.
#[test]
fn tools_and_obj() {
    let mut actual = vec![];
    let settings: String = include_str!("../tests/settings.txt").split_inclusive('\n').take(4).collect();
    replay(Path::new("tests/tools.gcode"), &settings, true, &mut actual).unwrap();
    let expected = include_bytes!("../tests/tools.bin");
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.iter().zip(expected).position(|(a, b)| a != b), None);
}

#[test]
fn archived_plate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.gcode.3mf");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    archive.start_file("Metadata/plate_1.gcode", zip::write::SimpleFileOptions::default()).unwrap();
    archive.write_all(include_bytes!("../tests/small.gcode")).unwrap();
    archive.finish().unwrap();
    let mut actual = vec![];
    replay(&path, include_str!("../tests/settings.txt"), false, &mut actual).unwrap();
    assert_eq!(actual.as_slice(), include_bytes!("../tests/small.bin"));
    assert!(Preview::open(&path, 2).is_err());
}

#[test]
fn plate_commands_round_trip() {
    let mut p = Preview::open(Path::new("tests/small.gcode"), 1).unwrap();
    let z = f64::from(p.layers[0].z);
    for kind in [Command::Template, Command::Custom, Command::PausePrint, Command::ColorChange] {
        let mut commands = Commands::default();
        commands.gcodes.push(Tick {
            kind,
            print_z: z,
            extruder: 1,
            color: "#ffaa00".into(),
            extra: "M117 test".into(),
        });
        p.set_commands(&commands);
        let mut result = Commands::default();
        p.write_commands(&mut result);
        assert_eq!(result, commands);
    }
}

#[test]
fn missing_filament_offset() {
    let mut actual = vec![];
    replay(Path::new("tests/offset.gcode"), include_str!("../tests/settings.txt"), false, &mut actual).unwrap();
    let expected = include_bytes!("../tests/offset.bin");
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.iter().zip(expected).position(|(a, b)| a != b), None);
}
