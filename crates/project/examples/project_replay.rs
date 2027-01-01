use orca_geometry::Transformation;
use orca_project::*;
use std::{fmt::Write, io::BufRead, path::Path};
fn matrix(s: &mut String, t: Transformation) {
    for x in t.matrix.into_iter().flatten() {
        write!(s, " {:016x}", x.to_bits()).unwrap()
    }
    s.push('\n')
}
fn config(s: &mut String, c: &orca_config::DynamicConfig) {
    for (key, value) in c.iter() {
        write!(s, "@c {key} ").unwrap();
        for b in value.serialize().unwrap().bytes() {
            write!(s, "{b:02x}").unwrap()
        }
        s.push('\n')
    }
}
fn dump(p: &Project) -> String {
    let mut s = format!("@model {}\n", p.model.objects.len());
    config(&mut s, &p.config);
    for plate in &p.plates {
        let field = |k| plate.settings.get(k).map_or("", String::as_str);
        writeln!(
            s,
            "@plate {} {} {}",
            field("plater_id").parse::<i32>().unwrap_or_default() - 1,
            u8::from(field("locked") == "true"),
            field("plater_name")
        )
        .unwrap();
    }
    for (id, c) in &p.model.plates_custom_gcodes {
        writeln!(s, "@codes {id} {}", c.mode as u8).unwrap();
        for g in &c.gcodes {
            write!(s, "@code {:016x} {} {} {} ", g.print_z.to_bits(), g.kind as u8, g.extruder as i32, g.color)
                .unwrap();
            for b in g.extra.bytes() {
                write!(s, "{b:02x}").unwrap()
            }
            s.push('\n');
        }
    }
    for o in &p.model.objects {
        writeln!(s, "@object {} {} {}", o.instances.len(), o.volumes.len(), o.name).unwrap();
        config(&mut s, &o.config);
        writeln!(s, "@drop {}", o.auto_drop as u8).unwrap();
        for x in o.layer_height_profile.get() {
            writeln!(s, "@h {:016x}", x.to_bits()).unwrap()
        }
        for ([a, b], c) in o.layer_config_ranges.iter() {
            writeln!(s, "@range {:016x} {:016x}", a.to_bits(), b.to_bits()).unwrap();
            config(&mut s, c)
        }
        for p in &o.brim_points {
            let [x, y, z] = p.pos.map(f32::to_bits);
            writeln!(s, "@brim {x:08x} {y:08x} {z:08x} {:08x}", p.head_front_radius.to_bits()).unwrap()
        }
        if let Some(id) = &o.cut_id
            && id.id != 0
        {
            writeln!(s, "@cut {} {} {}", id.id, id.check_sum, id.connectors_cnt).unwrap()
        }
        for i in &o.instances {
            write!(s, "@i {}", i.printable as u8).unwrap();
            matrix(&mut s, i.transform);
            if let Some((t, d)) = i.assemble {
                let [x, y, z] = d.map(f64::to_bits);
                write!(s, "@assembly {x:016x} {y:016x} {z:016x}").unwrap();
                matrix(&mut s, t)
            }
        }
        for v in &o.volumes {
            write!(s, "@volume {} {}\n@t", v.kind as i32, v.name).unwrap();
            matrix(&mut s, v.transform);
            config(&mut s, &v.config);
            let src = &v.source;
            let [x, y, z] = src.mesh_offset.map(f64::to_bits);
            writeln!(
                s,
                "@src {} {} {x:016x} {y:016x} {z:016x} {} {} {}",
                src.object_idx.map_or(-1, |x| x as i64),
                src.volume_idx.map_or(-1, |x| x as i64),
                src.from_inches as u8,
                src.from_meters as u8,
                src.input_file
            )
            .unwrap();
            s.push_str("@matrix");
            matrix(&mut s, src.transform);
            if let Some(c) = &v.cut_info {
                writeln!(
                    s,
                    "@connector {} {:08x} {:08x}",
                    c.connector_type,
                    c.radius_tolerance.to_bits(),
                    c.height_tolerance.to_bits()
                )
                .unwrap()
            }
            for j in 0..v.mesh.indices().len() {
                let prop = v.mesh.properties()[j];
                if prop.kind != orca_mesh::FaceType::Normal {
                    writeln!(s, "@property {j} {} {:016x}", prop.kind as u8, prop.area.to_bits()).unwrap()
                }
                for (k, a) in [&v.supported_facets, &v.seam_facets, &v.mmu_segmentation_facets, &v.fuzzy_skin_facets]
                    .into_iter()
                    .chain(&v.texture_displacement_facets)
                    .enumerate()
                {
                    let x = a.get_triangle_as_string(j);
                    if !x.is_empty() {
                        writeln!(s, "@paint {j} {k} {x}").unwrap()
                    }
                }
            }
            for &[x, y, z] in v.mesh.vertices() {
                writeln!(s, "@v {:08x} {:08x} {:08x}", x.to_bits(), y.to_bits(), z.to_bits()).unwrap()
            }
            for &[a, b, c] in v.mesh.indices() {
                writeln!(s, "@f {a} {b} {c}").unwrap()
            }
        }
    }
    s
}
fn load(mode: &str, path: &Path) -> std::io::Result<Project> {
    match mode {
        "obj" | "stl" | "paint" | "texture" => {
            let mut p = Project::default();
            if mode != "stl" {
                let info = load_obj(&mut p.model, path, None)?;
                if mode == "texture" {
                    for [r, g, b] in obj_texture_colors(
                        &info,
                        path.parent().unwrap_or(Path::new(".")),
                        p.model.objects[0].volumes[0].mesh.indices().len(),
                    )? {
                        println!("@sample {r} {g} {b}");
                    }
                }
                if mode == "paint" {
                    let mut palette = ObjPalette::default();
                    palette.paint(&mut p.model.objects[0], &info)?;
                    for [r, g, b] in palette.colors {
                        println!("@colour {r:02X}{g:02X}{b:02X}");
                    }
                }
            } else {
                load_stl(&mut p.model, path, None, 80)?;
            }
            Ok(p)
        }
        "step-split" | "step-coarse" | "step-native" => {
            let mut opts = StepOptions { split_compound: mode == "step-split", ..StepOptions::default() };
            if mode == "step-coarse" {
                opts.deflection = orca_occt::Deflection { chord: 0.05, angle: 0.3 };
            }
            load_step_exact(path, opts).map(|model| Project { model, ..Default::default() })
        }
        "step" => load_step(path).map(|model| Project { model, ..Default::default() }),
        "scene-paint" => {
            let mut palette = ObjPalette::default();
            // paint.hpp emits the clustered palette before applying face IDs,
            // even if the mesh later rejects those assignments.
            let result = paint_scene(path, &mut palette);
            for [r, g, b] in palette.colors {
                println!("@colour {r:02X}{g:02X}{b:02X}");
            }
            Ok(Project { model: result?, ..Default::default() })
        }
        "scene" => {
            let (model, samples) = load_scene_samples(path)?;
            for [r, g, b] in samples {
                println!("@sample {r} {g} {b}");
            }
            Ok(Project { model, ..Default::default() })
        }
        "assimp" => {
            let load =
                if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("fbx")) { load_fbx } else { load_gltf };
            load(path).map(|model| Project { model, ..Default::default() })
        }
        "svg" => load_svg(path).map(|model| Project { model, ..Default::default() }),
        "zipper" => {
            let a = read_zipper_archive(path, &[".ini", ".png"], &["preview"])?;
            let (config, _) = extract_profile(&a, &mut Default::default())?;
            for (key, data) in a.entries {
                print!("@entry {key} ");
                for b in data {
                    print!("{b:02x}");
                }
                println!();
            }
            Ok(Project { config, ..Default::default() })
        }
        "drc" => {
            let mut p = Project::default();
            load_drc(&mut p.model, path)?;
            Ok(p)
        }
        "amf" => load_amf(path).map(|v| v.0),
        "prusa" => load_3mf(path, true),
        _ => load_bbs_3mf(
            path,
            LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG | LoadStrategy::CHECK_VERSION | LoadStrategy::SILENCE,
        ),
    }
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match load(&args[1], Path::new(&line)) {
            Ok(p) => {
                print!("{}", dump(&p));
                if let Some(path) = args.get(2) {
                    if args.get(3).is_some_and(|a| a == "prusa") {
                        let mut model = p.model;
                        for o in &mut model.objects {
                            if o.instances.is_empty() {
                                o.add_instance(Transformation::default());
                            }
                        }
                        std::fs::write(path, store_3mf(&model, Path::new(path), false).unwrap()).unwrap();
                        continue;
                    }
                    if args.get(3).is_some_and(|a| a == "drc") {
                        let mesh = &p.model.objects[0].volumes[0].mesh;
                        std::fs::write(
                            path,
                            store_drc(mesh, args[4].parse().unwrap(), args[5].parse().unwrap()).unwrap(),
                        )
                        .unwrap();
                        continue;
                    }
                    if matches!(args[1].as_str(), "obj" | "stl") {
                        let mesh = &p.model.objects[0].volumes[0].mesh;
                        store_obj(mesh, std::fs::File::create(format!("{path}.obj")).unwrap()).unwrap();
                        let mesh = orca_mesh::TriangleMesh::new(mesh.as_ref().clone());
                        for (ext, binary) in [("ascii.stl", false), ("stl", true)] {
                            store_stl(&mesh, std::fs::File::create(format!("{path}.{ext}")).unwrap(), binary).unwrap()
                        }
                        continue;
                    }
                    let mut path = std::path::PathBuf::from(path);
                    if path.is_dir() {
                        path.push(Path::new(&line).file_name().unwrap())
                    }
                    std::fs::write(
                        path,
                        store_bbs_3mf(
                            &p,
                            SaveStrategy::from_bits_retain(args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2)),
                        )
                        .unwrap(),
                    )
                    .unwrap()
                }
            }
            Err(e) => {
                eprintln!("{line} {e}");
                println!("@error")
            }
        }
    }
}

#[cfg(test)]
fn entries(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            (f.name().unwrap().into_owned(), b)
        })
        .collect()
}
#[test]
fn reference_split_project() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/split.3mf");
    let p = load("bbs", &path).unwrap();
    assert_eq!(dump(&p), include_str!("fixtures/split.txt"));
    let bytes = store_bbs_3mf(&p, SaveStrategy::ZIP64).unwrap();
    assert_eq!(entries(&bytes), entries(include_bytes!("fixtures/saved.3mf")));
}

/// The texts are what the original program reads.
#[test]
fn files_of_other_programs() {
    let read = |mode, name| {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
        dump(&load(mode, &folder.join(name)).unwrap()).replace(folder.to_str().unwrap(), "")
    };
    assert_eq!(read("bbs", "foreign.3mf"), include_str!("fixtures/foreign.txt"));
    assert_eq!(read("prusa", "prusa.3mf"), include_str!("fixtures/prusa.txt"));
    assert_eq!(read("bbs", "prusa.3mf"), include_str!("fixtures/prusa_as_others.txt"));
}

#[test]
fn refuses_unsafe_package_paths() {
    for path in ["../outside", "Metadata/../../x", "/abs", "C:/root", "..\\bad"] {
        let mut p = Project::default();
        p.parts.insert(path.into(), vec![]);
        assert!(store_bbs_3mf(&p, SaveStrategy::default()).is_err());
    }
}

#[test]
fn backup_and_archive_filters() {
    let p = load("bbs", &Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/split.3mf")).unwrap();
    let dir = std::env::temp_dir().join(format!("project-replay-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("backup.3mf");
    std::fs::write(&path, store_bbs_3mf(&p, SaveStrategy::BACKUP).unwrap()).unwrap();
    let (name, bytes) = save_object_mesh(&p.model.objects[0], 1).unwrap();
    let mesh = dir.join("backup").join(name);
    std::fs::create_dir_all(mesh.parent().unwrap()).unwrap();
    std::fs::write(&mesh, bytes).unwrap();
    let restored = load_bbs_3mf(&path, LoadStrategy::RESTORE).unwrap();
    assert_eq!(dump(&restored), dump(&p));
    let z = read_zipper_archive(&path, &["metadata/"], &["config"]).unwrap();
    assert!(z.entries.contains_key("metadata/brim_ear_points.txt"));
    assert!(z.entries.keys().all(|k| !k.contains("config")));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn gcode_checksum() {
    let mut p = Project::default();
    p.parts.insert("Metadata/plate_1.gcode".into(), b"abc".to_vec());
    let data = store_bbs_3mf(&p, SaveStrategy::WITH_GCODE).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let mut file = z.by_name("Metadata/plate_1.gcode.md5").unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut file, &mut s).unwrap();
    assert_eq!(s, "900150983CD24FB0D6963F7D28E17F72");
}

#[test]
fn malicious_member_and_cyclic_components() {
    use std::io::{Cursor, Write};
    let dir = std::env::temp_dir().join(format!("project-invalid-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("bad.3mf");
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    package.start_file("../outside", options).unwrap();
    package.write_all(b"forbidden").unwrap();
    std::fs::write(&path, package.finish().unwrap().into_inner()).unwrap();
    assert!(read_zipper_archive(&path, &[""], &[]).is_err());
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    package.start_file("_rels/.rels", options).unwrap();
    package
        .write_all(br#"<Relationships><Relationship Type="/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#)
        .unwrap();
    package.start_file("3D/3dmodel.model", options).unwrap();
    package.write_all(br#"<model><resources><object id="1"><components><component objectid="1"/></components></object></resources><build><item objectid="1"/></build></model>"#).unwrap();
    std::fs::write(&path, package.finish().unwrap().into_inner()).unwrap();
    assert!(load("bbs", &path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hostile_and_unusual_packages() {
    use std::io::{Cursor, Write};
    let dir = std::env::temp_dir().join(format!("project-hostile-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("x.3mf");
    let read = |mode: &str, files: &[(&str, String)]| {
        let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            package.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            package.write_all(text.as_bytes()).unwrap();
        }
        std::fs::write(&path, package.finish().unwrap().into_inner()).unwrap();
        load(mode, &path)
    };
    let link = |target: &str| {
        let kind = "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel";
        format!(r#"<Relationship Type="{kind}" Target="{target}"/>"#)
    };
    let list = |links: String| format!("<Relationships>{links}</Relationships>");
    let model = |more: usize, build: String| {
        let points = r#"<vertex x="0" y="0" z="0"/><vertex x="9" y="0" z="0"/><vertex x="0" y="9" z="0"/>"#;
        let points = points.to_string() + &r#"<vertex x="0" y="0" z="9"/>"#.repeat(more);
        let faces = [[0, 2, 1], [0, 1, 2 + more], [1, 2, 2 + more], [0, 2 + more, 2]]
            .map(|[a, b, c]| format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"/>"#))
            .concat();
        format!(
            r#"<model><resources><object id="1"><mesh><vertices>{points}</vertices><triangles>{faces}</triangles></mesh></object></resources><build>{build}</build></model>"#
        )
    };
    let item = r#"<item objectid="1"/>"#;
    // The original does not mind how the letters of file names are written.
    let main = |text| [("_RELS/.rels", list(link("/3D/3dmodel.model"))), ("3D/3DModel.MODEL", text)];
    // Copies must not hold on to the instances of all others.
    for mode in ["bbs", "prusa"] {
        let p = read(mode, &main(model(1, item.repeat(20_000)))).unwrap();
        assert_eq!(p.model.objects.len(), 20_000);
        assert!(p.model.objects[1..].iter().all(|o| o.instances.len() == 1 && o.instances.capacity() < 8));
    }
    let volume = r#"<volume firstid="0" lastid="3"/>"#.repeat(10_000);
    let [a, b] = main(model(50_000, item.into()));
    let config = format!(r#"<config><object id="1">{volume}</object></config>"#);
    assert!(read("prusa", &[a, b, ("Metadata/Slic3r_PE_model.config", config)]).is_err());
    let [a, b] = main(model(1, item.into()));
    let sub = format!("<model>{}</model>", "<x/>".repeat(100_000));
    let many = list(link("/3D/sub.model").repeat(2_000));
    let p = read("bbs", &[a, b, ("3D/_rels/3dmodel.model.rels", many), ("3D/Sub.model", sub)]).unwrap();
    assert_eq!(p.model.objects.len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn assembly_paint_matches_reference() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    for (name, expected) in [
        ("vertices.obj", include_str!("fixtures/vertices.txt")),
        ("material.obj", include_str!("fixtures/material.txt")),
    ] {
        let mut p = Project::default();
        let info = load_obj(&mut p.model, &folder.join(name), None).unwrap();
        let mut palette = ObjPalette::default();
        assert!(palette.paint(&mut p.model.objects[0], &info).unwrap());
        let mut actual = String::new();
        for [r, g, b] in palette.colors {
            writeln!(actual, "@colour {r:02X}{g:02X}{b:02X}").unwrap();
        }
        actual.push_str(&dump(&p).replace(folder.to_str().unwrap(), ""));
        assert_eq!(actual, expected);
    }
}

#[test]
fn reference_draco() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let p = load("drc", &folder.join("vertices.drc")).unwrap();
    assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), include_str!("fixtures/draco.txt"));
    let obj = load("obj", &folder.join("vertices.obj")).unwrap();
    assert_eq!(
        store_drc(&obj.model.objects[0].volumes[0].mesh, 12, 0).unwrap(),
        include_bytes!("fixtures/vertices.drc")
    );
}

#[test]
fn reference_prusa_mesh_export() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let mut model = load("obj", &folder.join("vertices.obj")).unwrap().model;
    model.objects[0].add_instance(Transformation::default());
    let bytes = store_3mf(&model, Path::new("vertices.3mf"), false).unwrap();
    assert_eq!(entries(&bytes), entries(include_bytes!("fixtures/vertices.3mf")));
}

#[test]
fn zipper_layer_height_requires_existing_settings() {
    let archive = ZipperArchive { config: "layerHeight=0.1\n".into(), ..Default::default() };
    assert!(extract_profile(&archive, &mut Default::default()).is_err());
}

#[test]
fn embedded_scene_geometry() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    for (file, expected) in
        [("test.fbx", include_str!("fixtures/fbx.txt")), ("test.gltf", include_str!("fixtures/gltf.txt"))]
    {
        let p = load("assimp", &folder.join(file)).unwrap();
        assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), expected);
    }
}

#[test]
fn rectangular_step_trims() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let p = load("step", &folder.join("plane.step")).unwrap();
    assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), include_str!("fixtures/plane.txt"));
}

/// A part that the port of the original's mesher doesn't cover yet
#[test]
fn a_tube_opens_with_its_volume() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/tube.step");
    assert!(load_step_exact(&file, StepOptions::default()).is_err());
    let model = load_step_with_options(&file, StepOptions::default()).unwrap();
    let mesh = orca_mesh::TriangleMesh::new((*model.objects[0].volumes[0].mesh).clone());
    let stats = mesh.stats();
    assert_eq!(stats.open_edges, 0);
    let volume = std::f64::consts::PI * (64. - 36.) * 20.;
    assert!((stats.volume as f64 / volume - 1.).abs() < 1e-3, "{}", stats.volume);
}

/// Recorded with oracle/formats/svg_outlines.py
#[test]
fn reference_svg_outlines() {
    let path = std::env::temp_dir().join(format!("orca-outlines-{}.svg", std::process::id()));
    for line in include_str!("fixtures/svg_outlines.txt").lines() {
        let (hash, d) = line.split_once(' ').unwrap();
        let text = format!(r#"<svg width="100mm" height="100mm" viewBox="0 0 100 100"><path d="{d}"/></svg>"#);
        std::fs::write(&path, text).unwrap();
        let text = dump(&load("svg", &path).unwrap());
        let lines = text.lines().filter(|l| ["@o", "@v", "@f"].iter().any(|k| l.starts_with(k)));
        let fnv = |h: u64, c: u8| (h ^ c as u64).wrapping_mul(0x100000001b3);
        let mesh = lines.flat_map(|l| l.trim_end().bytes().chain([b'\n'])).fold(0xcbf29ce484222325, fnv);
        assert_eq!(format!("{mesh:016x}"), hash, "{d}");
    }
    std::fs::remove_file(path).unwrap();
}
#[test]
fn reference_svg_prism() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let p = load("svg", &folder.join("rect.svg")).unwrap();
    assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), include_str!("fixtures/rect.txt"));
    let model = load_svg(&folder.join("compound.svg")).unwrap();
    assert_eq!(
        dump(&Project { model, ..Default::default() }).replace(folder.to_str().unwrap(), ""),
        include_str!("fixtures/compound.txt")
    );
    let model = load_svg(&folder.join("polyline.svg")).unwrap();
    assert_eq!(
        dump(&Project { model, ..Default::default() }).replace(folder.to_str().unwrap(), ""),
        include_str!("fixtures/polyline.txt")
    );
    // Seed 50111, case 105. Closing the projected wire changes the cap diagonal.
    let model = load_svg(&folder.join("circle.svg")).unwrap();
    assert_eq!(
        dump(&Project { model, ..Default::default() }).replace(folder.to_str().unwrap(), ""),
        include_str!("fixtures/circle.txt")
    );
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_step_cylinder() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let model = load_step_exact(&folder.join("cylinder.step"), StepOptions::default()).unwrap();
    let p = Project { model, ..Default::default() };
    assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), include_str!("fixtures/cylinder.txt"));
}

#[test]
fn assimp_scene_paint() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    for (name, expected) in [
        ("hierarchy.fbx", include_str!("fixtures/hierarchy.txt")),
        ("external.gltf", include_str!("fixtures/external.txt")),
    ] {
        let mut palette = ObjPalette::default();
        let model = paint_scene(&folder.join(name), &mut palette).unwrap();
        let mut text = String::new();
        for [r, g, b] in palette.colors {
            writeln!(text, "@colour {r:02X}{g:02X}{b:02X}").unwrap();
        }
        text.push_str(&dump(&Project { model, ..Default::default() }));
        assert_eq!(text.replace(folder.to_str().unwrap(), ""), expected);
    }
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_step_sphere() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples").join("fixtures").join("");
    let p = load("step-coarse", &folder.join("sphere.step")).unwrap();
    assert_eq!(dump(&p).replace(folder.to_str().unwrap(), ""), include_str!("fixtures/sphere.txt"));
}
