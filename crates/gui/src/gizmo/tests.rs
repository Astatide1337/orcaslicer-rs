use super::*;
fn cube() -> Editor {
    let mut e = Editor::default();
    e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
    e.scene.selected.insert(0);
    e
}
fn tool(e: &Editor, id: &'static str) -> Gizmo {
    Gizmo::new(id, &e.scene, 0).unwrap()
}
fn top(e: &Editor, p: V2) -> Hit {
    let mut cam = camera::Camera::default();
    cam.view("view_top");
    cam.target = Vec3::from(e.scene.model.objects[0].bounding_box_exact().center().map(|x| x as f32));
    cam.zoom = 10.;
    pick(&e.scene, cam.matrix(V2::splat(400.)), p).unwrap()
}
#[test]
fn cut_and_simplify_are_undoable() {
    for id in ["gizmo_cut", "simplify"] {
        let mut e = cube();
        let before = e.scene.model.objects[0].volumes[0].mesh.indices().len();
        let mut g = tool(&e, id);
        g.by_count = true;
        e.edit(|s| g.apply(s)).unwrap();
        if id == "gizmo_cut" {
            assert_eq!(e.scene.model.objects.len(), 2);
            for o in &e.scene.model.objects {
                assert!((o.bounding_box_exact().size()[2] - 10.).abs() < 0.001)
            }
        } else {
            assert!(e.scene.model.objects[0].volumes[0].mesh.indices().len() < before)
        }
        e.command("undo").unwrap();
        assert_eq!(e.scene.model.objects.len(), 1);
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), before);
    }
}
#[test]
fn surface_picks() {
    let e = cube();
    let mut g = tool(&e, "gizmo_measure");
    g.points = true;
    let a = top(&e, V2::new(-0.2, 0.1));
    let b = top(&e, V2::new(0.2, 0.1));
    for h in [a, b] {
        choose(&mut g, &e.scene, h).unwrap()
    }
    let m = measure::measure(g.picks[0].feature.feature(), g.picks[1].feature.feature(), false).unwrap();
    assert!((m.strict.unwrap().length - 8.).abs() < 0.001);
}
#[test]
fn face_assembly() {
    let mut e = cube();
    let first = top(&e, V2::new(0.1, 0.1));
    let mut g = tool(&e, "gizmo_assembly");
    let mut second = e.scene.model.objects[0].duplicate();
    let inst = &mut second.instances[0];
    let mut offset = inst.transform.offset();
    offset[0] += 50.;
    inst.transform.set_offset(offset);
    let world = inst.transform.compose(second.volumes[0].transform);
    e.scene.model.objects.push(second);
    choose(&mut g, &e.scene, first).unwrap();
    choose(&mut g, &e.scene, Hit { object: 1, world, ..first }).unwrap();
    e.edit(|s| g.apply(s)).unwrap();
    let objects = &e.scene.model.objects;
    assert!((objects[0].bounding_box_exact().max[2] - objects[1].bounding_box_exact().min[2]).abs() < 0.001);
}
#[test]
fn joints_keep_paired_parts() {
    for kind in [None, Some(ConnectorKind::Plug), Some(ConnectorKind::Dowel), Some(ConnectorKind::Snap)] {
        let mut e = cube();
        let mut g = tool(&e, "gizmo_cut");
        match kind {
            Some(kind) => g.joinery.add_pin(kind),
            None => g.joinery.mode = Joint::Groove,
        }
        e.edit(|s| g.apply(s)).unwrap();
        let objects = &e.scene.model.objects;
        assert_eq!(objects.len(), if kind == Some(ConnectorKind::Dowel) { 3 } else { 2 });
        assert!(objects.iter().all(|o| o.cut_id.as_ref().unwrap().id == objects[0].cut_id.as_ref().unwrap().id));
        if kind.is_some() {
            assert!(objects[0].volumes.iter().any(|v| v.kind == orca_model::ModelVolumeType::NegativeVolume));
        }
    }
}
#[test]
fn keyboard_opens_tools_and_pointer_commits_cut() {
    let ctx = Context::default();
    let mut app = App::new(Path::new("."));
    app.editor = cube();
    let frame = |app: &mut App, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400., 900.))),
                events,
                ..Default::default()
            },
            |ctx| app.draw(ctx, None),
        )
    };
    let key = |app: &mut App, key: Key| {
        let events = [true, false]
            .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE })
            .to_vec();
        frame(app, events);
    };
    frame(&mut app, vec![]);
    for (id, _, _, _) in tools().filter(|t| window(t.0)) {
        if !app.enabled(id) {
            continue;
        }
        if let Some((_, _, chord)) = shortcuts().find(|r| r.0 == id) {
            key(&mut app, Key::from_name(chord).unwrap());
        } else {
            app.action(id, &ctx);
            frame(&mut app, vec![]);
        }
        assert_eq!(app.prepare.window().map(|g| g.id), Some(id));
        if id == "gizmo_measure" {
            let Some((_, _, operations::Operation::Window(g))) = &mut app.prepare.operation else { unreachable!() };
            g.points = true;
            for x in [-0.2, 0.2] {
                choose(g, &app.editor.scene, top(&app.editor, V2::new(x, 0.1))).unwrap();
            }
            key(&mut app, Key::Escape);
            assert_eq!(app.prepare.window().unwrap().picks.len(), 1);
            key(&mut app, Key::Delete);
            assert!(app.prepare.window().unwrap().picks.is_empty());
            assert_eq!(app.editor.scene.model.objects.len(), 1);
        }

        key(&mut app, Key::Escape);
        assert!(app.prepare.window().is_none());
    }
    key(&mut app, Key::C);
    frame(&mut app, vec![]);
    let output = frame(&mut app, vec![]);
    let pos = output
        .shapes
        .into_iter()
        .find_map(|s| {
            if let Shape::Text(t) = s.shape
                && t.galley.text() == "Perform cut"
            {
                Some(t.visual_bounding_rect().center())
            } else {
                None
            }
        })
        .expect("visible cut button");
    for pressed in [true, false] {
        frame(
            &mut app,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ],
        );
    }
    assert_eq!(app.editor.scene.model.objects.len(), 2, "{}", app.message);
    assert!(app.prepare.window().is_none());
}
#[test]
fn recut_appends_parts_and_updates_previous_pair() {
    let mut e = cube();
    let mut cut = tool(&e, "gizmo_cut");
    cut.joinery.mode = Joint::Groove;
    e.edit(|s| cut.apply(s)).unwrap();
    let prior = e.scene.model.objects[1].id;
    let checksum = e.scene.model.objects[1].cut_id.as_ref().unwrap().check_sum;
    e.scene.selected = [0].into_iter().collect();
    let next = tool(&e, "gizmo_cut");
    e.edit(|s| next.apply(s)).unwrap();
    assert_eq!(e.scene.model.objects[0].id, prior);
    assert_eq!(e.scene.selected, [1, 2].into_iter().collect());
    assert!(e.scene.model.objects.iter().all(|o| o.cut_id.as_ref().unwrap().check_sum == checksum + 1));
}

#[test]
fn perspective_picks_visible_face() {
    let e = cube();
    let bounds = e.scene.model.objects[0].bounding_box_exact();
    let camera = camera::Camera { target: Vec3::from(bounds.center().map(|x| x as f32)), ..Default::default() };
    let h = pick(&e.scene, camera.matrix(V2::splat(600.)), V2::ZERO).unwrap();
    let point = h.world.transform_point(h.local);
    assert!((point[2] - bounds.max[2]).abs() < 0.001);
}
/// Live equivalence check. Needs the built Rust CLI and release resources.
/// Run with the same fixed wall clock for both child processes.
#[test]
#[ignore = "requires ORCA_GIZMO_CLI and the release preset bundle"]
fn saved_edit_matches_cli() {
    use std::{fs, process::Command};
    let exe = PathBuf::from(std::env::var_os("ORCA_GIZMO_CLI").unwrap());
    let root = exe.parent().unwrap().parent().unwrap().join("resources");
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(&root);
    assert!(app.desktop.start(dir.path(), &[]).unwrap());
    app.start_profiles().unwrap();
    app.install_printer("BBL", "Bambu Lab A1", "0.4").unwrap();
    app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
    app.editor.scene.selected = [0].into();
    let mut cut = tool(&app.editor, "gizmo_cut");
    cut.cut.upper.keep = false;
    app.editor.edit(|s| cut.apply(s)).unwrap();
    assert!((app.editor.scene.model.bounding_box_exact().size()[2] - 10.).abs() < 0.001);
    let file = dir.path().join("cut.3mf");
    app.write_file("save_project_as", &file).unwrap();
    let job = job::Job::start(app.editor.scene.clone(), app.editor.revision, exe.clone(), false);
    let mut cli = Command::new(exe)
        .current_dir(dir.path())
        .args(["--slice", "1", "--outputdir"])
        .arg(dir.path())
        .arg(file)
        .spawn()
        .unwrap();
    let result = loop {
        if let job::Event::Done(out) = job.events.recv().unwrap() {
            break *out;
        }
    };
    assert!(cli.wait().unwrap().success());
    let output = result.unwrap();
    let a = fs::read(output.path(0)).unwrap();
    let b = fs::read(dir.path().join("plate_1.gcode")).unwrap();
    assert!(!a.is_empty());
    assert!(
        a == b,
        "{} vs {} bytes, first difference at {:?}",
        a.len(),
        b.len(),
        a.iter().zip(&b).position(|(x, y)| x != y)
    );
    println!("{} identical G-code bytes", a.len());
}

#[test]
fn multipart_boolean_and_assembly_undo() {
    for id in ["gizmo_mesh_boolean", "gizmo_assembly"] {
        let mut e = cube();
        let first = top(&e, V2::new(0.1, 0.1));
        let o = &mut e.scene.model.objects[0];
        let mut second = o.duplicate().volumes.remove(0);
        second.transform.set_offset([50., 0., 0.]);
        let world = o.instances[0].transform.compose(second.transform);
        o.volumes.push(second);
        let mut g = tool(&e, id);
        if id == "gizmo_assembly" {
            choose(&mut g, &e.scene, first).unwrap();
            choose(&mut g, &e.scene, Hit { volume: 1, world, ..first }).unwrap();
        } else {
            g.boolean.pick(0);
            g.boolean.pick(1);
        }
        e.edit(|s| g.apply(s)).unwrap();
        let o = &e.scene.model.objects[0];
        if id == "gizmo_assembly" {
            assert!((o.bounding_box_exact().size()[2] - 40.).abs() < 0.001);
        } else {
            assert_eq!(o.volumes.len(), 1);
            assert_eq!(o.volumes[0].mesh.indices().len(), 24);
        }
        e.command("undo").unwrap();
        let parts = &e.scene.model.objects[0].volumes;
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[1].transform.offset(), [50., 0., 0.]);
    }
}

#[test]
fn crossing_mesh_boolean_undo() {
    // Original its_volume after ModelVolume centering. TriangleMesh::volume
    // caches the pre-centering sum, which differs by one ulp for intersection.
    for (operation, volume) in [14713.346_f32, 6713.3457, 1286.6549].into_iter().enumerate() {
        let mut e = cube();
        let o = &mut e.scene.model.objects[0];
        let mut second = o.duplicate().volumes.remove(0);
        let offset = second.transform.offset();
        let moved = [offset[0] + 7., offset[1] + 9., offset[2] + 11.];
        second.transform.set_offset(moved);
        o.volumes.push(second);
        let mut g = tool(&e, "gizmo_mesh_boolean");
        g.boolean.operation = operation;
        g.boolean.delete[operation] = true;
        g.boolean.pick(0);
        g.boolean.pick(1);
        e.edit(|s| g.apply(s)).unwrap();
        let parts = &e.scene.model.objects[0].volumes;
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].mesh.volume(), volume);
        e.command("undo").unwrap();
        let parts = &e.scene.model.objects[0].volumes;
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].mesh.indices().len(), 12);
        assert_eq!(parts[1].transform.offset(), moved);
    }
}

#[test]
fn reference_controls_and_selection_rules() {
    let mut app = App::new(Path::new("."));
    app.home = false;
    app.editor = cube();
    let g = tool(&app.editor, "gizmo_cut");
    let j = g.joinery;
    let defaults: std::collections::BTreeMap<_, _> =
        include_str!("defaults.tsv").lines().map(|r| r.split_once('\t').unwrap()).collect();
    for (key, value) in [
        ("keep_upper", g.cut.upper.keep),
        ("keep_lower", g.cut.lower.keep),
        ("keep_as_parts", g.cut.as_parts),
        ("rotate_upper", g.cut.upper.flip),
        ("rotate_lower", g.cut.lower.flip),
        ("place_on_cut_upper", g.cut.upper.place),
        ("place_on_cut_lower", g.cut.lower.place),
        ("use_count", g.by_count),
        ("diff_delete_input", g.boolean.delete[1]),
        ("inter_delete_input", g.boolean.delete[2]),
    ] {
        assert_eq!(defaults[key], value.to_string());
    }
    for (key, value) in [
        ("groove_count", j.groove.count as f32),
        ("groove_gap", j.groove.gap),
        ("connector_size", 2. * j.radius),
        ("connector_depth_ratio", j.height),
        ("connector_depth_ratio_tolerance", j.tolerance),
        ("connector_size_tolerance", j.radial),
        ("decimate_ratio", g.ratio),
        ("max_error", g.max_error),
        ("reduction", g.detail as f32),
    ] {
        assert_eq!(defaults[key].parse::<f32>().unwrap(), value);
    }
    for (i, value) in ERRORS.iter().enumerate() {
        assert_eq!(defaults[format!("detail{i}").as_str()].parse::<f32>().unwrap(), *value);
    }
    assert_eq!(defaults["Count"], format!("{}..{}", COUNT.start(), COUNT.end()));
    for (label, range) in [("Flap Angle", FLAP), ("Groove Angle", ANGLE)] {
        assert_eq!(defaults[label], format!("{}..{}", range.start(), range.end()));
    }
    for id in ["gizmo_move", "gizmo_rotate", "gizmo_scale", "gizmo_flatten", "gizmo_measure", "simplify"] {
        assert!(app.gizmo_enabled(id), "{id}");
    }
    // Simple mode hides the icon only; `GLGizmoCut3D::on_is_activable` lets the key open it.
    app.settings.mode = orca_config::defs::Mode::Simple;
    assert!(app.gizmo_enabled("gizmo_cut"));
    app.settings.mode = orca_config::defs::Mode::Advanced;
    assert!(app.gizmo_enabled("gizmo_cut"));
    assert!(!app.gizmo_enabled("gizmo_mesh_boolean"));
    assert!(!app.gizmo_enabled("gizmo_assembly"));
    let o = &mut app.editor.scene.model.objects[0];
    let second = o.duplicate().volumes.remove(0);
    o.volumes.push(second);
    assert!(app.gizmo_enabled("gizmo_mesh_boolean"));
    assert!(app.gizmo_enabled("gizmo_assembly"));
    // One chosen part is not a whole object.
    app.editor.scene.focus = Some(app.editor.scene.model.objects[0].volumes[0].id);
    let whole = ["gizmo_flatten", "gizmo_mesh_boolean", "gizmo_cut", "gizmo_seam", "gizmo_brim_ears", "gizmo_assembly"];
    assert!(whole.iter().all(|id| !app.gizmo_enabled(id)));
    assert!(["gizmo_move", "gizmo_emboss", "gizmo_measure"].iter().all(|id| app.gizmo_enabled(id)));
    app.editor.scene.focus = None;
    app.editor.scene.selected.clear();
    // The text tool needs no selection.
    assert!(tools().all(|t| app.gizmo_enabled(t.0) == (t.0 == "gizmo_emboss")));
}

#[test]
fn paint_canvas_save_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = App::new(temp.path());
    assert!(app.desktop.start(temp.path(), &[]).unwrap());
    app.settings.profiles.data = Some(temp.path().into());
    app.editor = cube();
    app.camera.view("view_top");
    app.camera.target = Vec3::from(app.editor.scene.model.objects[0].bounding_box_exact().center().map(|x| x as f32));
    app.camera.zoom = 10.;
    app.fit = None;
    app.action("gizmo_seam", &ctx);
    let frame = |app: &mut App, events| {
        let _ = ctx.run(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100., 720.))),
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| app.canvas(ui, None));
            },
        );
    };
    let pos = pos2(570., 395.);
    frame(&mut app, vec![]);
    frame(&mut app, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            &mut app,
            vec![Event::PointerButton { pos, pressed, button: PointerButton::Primary, modifiers: Modifiers::NONE }],
        );
    }
    let strings = |e: &Editor| {
        let v = &e.scene.model.objects[0].volumes[0];
        (0..v.mesh.indices().len()).map(|i| v.seam_facets.get_triangle_as_string(i)).collect::<Vec<_>>()
    };
    let expected = strings(&app.editor);
    assert!(expected.iter().any(|s| !s.is_empty()), "{}", app.message);
    let path = temp.path().join("paint.3mf");
    app.write_file("save_project_as", &path).unwrap();
    let mut reopened = Editor::default();
    reopened.load(&path).unwrap();
    assert_eq!(strings(&reopened), expected);
}

#[test]
fn direct_triangle_count_survives_render() {
    let mut e = cube();
    let mut g = tool(&e, "simplify");
    g.by_count = true;
    g.target = 8;
    let _ = Context::default().run(Default::default(), |ctx| {
        let mut app = App::new(std::path::Path::new(""));
        app.editor.scene = e.scene.clone();
        crate::panel::im::show(ctx, "simplify", Pos2::ZERO, ctx.content_rect(), |im| {
            g.simplify_panel(im, &mut app);
        });
    });
    assert_eq!(g.target, 8);
    e.edit(|s| g.apply(s)).unwrap();
    assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), 8);
    e.command("undo").unwrap();
    assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), 12);
    g.ratio = 25.;
    g.count_by_ratio(14);
    assert_eq!(g.target, 11);
}

#[test]
fn connector_conflict_replay() {
    let e = cube();
    let o = &e.scene.model.objects[0];
    let mut g = tool(&e, "gizmo_cut");
    let plane = g.cut_plane();
    let j = &mut g.joinery;
    j.xy = [-4., 0.];
    j.add_pin(ConnectorKind::Plug);
    let path =
        std::env::var_os("ORCA_PLACEMENT_CASES").unwrap_or_else(|| "../../oracle/edit/placement_expected.txt".into());
    let cases = std::fs::read_to_string(path).unwrap();
    assert!(!cases.is_empty());
    for row in cases.lines() {
        let mut fields = row.split_whitespace();
        j.shape = Some(fields.next().unwrap().parse().unwrap());
        j.xy = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        j.radius = fields.next().unwrap().parse().unwrap();
        j.height = fields.next().unwrap().parse().unwrap();
        let expected: u8 = fields.next().unwrap().parse().unwrap();
        assert!(fields.next().is_none());
        j.placed.truncate(1);
        j.add_pin(ConnectorKind::Plug);
        let actual = j.prepare(o, plane);
        assert_eq!(u8::from(actual.is_err()), expected, "{row} {actual:?}");
    }
}

#[test]
fn mixed_connectors_and_holes() {
    let mut e = cube();
    let mut g = tool(&e, "gizmo_cut");
    g.joinery.xy = [-4., 0.];
    g.joinery.add_pin(ConnectorKind::Plug);
    g.joinery.xy = [4., 0.];
    g.joinery.add_pin(ConnectorKind::Dowel);
    e.edit(|s| g.apply(s)).unwrap();
    assert_eq!(e.scene.model.objects.len(), 3);
    assert_eq!(e.scene.model.objects[0].cut_id.as_ref().unwrap().connectors_cnt, 2);
    e.command("undo").unwrap();
    assert_eq!(e.scene.model.objects.len(), 1);
    let o = &mut e.scene.model.objects[0];
    let mut hole = o.volumes[0].clone();
    hole.kind = orca_model::ModelVolumeType::NegativeVolume;
    hole.transform.set_scaling_factor([0.2, 0.2, 1.]);
    o.volumes.push(hole);
    g.joinery.placed.truncate(1);
    g.joinery.xy = [0., 0.];
    g.joinery.add_pin(ConnectorKind::Dowel);
    assert!(e.edit(|s| g.apply(s)).unwrap_err().contains("outside the cut contour"));
    assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
    g.joinery.placed.truncate(1);
    g.joinery.xy = [3., 0.];
    g.joinery.add_pin(ConnectorKind::Dowel);
    assert!(e.edit(|s| g.apply(s)).unwrap_err().contains("outside the cut contour"));
    g.angles[0] = 30.;
    g.joinery.placed.truncate(1);
    g.joinery.xy = [4., 0.];
    g.joinery.add_pin(ConnectorKind::Dowel);
    e.edit(|s| g.apply(s)).unwrap();
}

#[test]
fn connector_pointer_on_tilted_plane() {
    let e = cube();
    let mut g = tool(&e, "gizmo_cut");
    g.angles = [30., 12., 0.];
    let o = &e.scene.model.objects[0];
    let offset = DVec3::from(o.instances[0].transform.offset());
    let mut cam = camera::Camera::default();
    cam.view("view_top");
    cam.target = Vec3::from_array(o.bounding_box_exact().center().map(|x| x as f32));
    cam.zoom = 10.;
    let m = cam.matrix(V2::splat(400.));
    let q = offset + DVec3::from(g.cut_plane().transform_point([4., -2., 0.]));
    let p = m.project_point3(q.as_vec3()).truncate();
    let [x, y] = connectors::plane_hit(m, p, offset, g.cut_plane()).unwrap();
    assert!((x - 4.).abs() < 0.001 && (y + 2.).abs() < 0.001, "{x} {y}");
}
#[test]
fn contour_switches_only_clicked_part() -> Result<(), String> {
    let mut e = cube();
    let o = &mut e.scene.model.objects[0];
    let mut second = o.volumes[0].clone();
    let mut offset = second.transform.offset();
    offset[0] += 30.;
    second.transform.set_offset(offset);
    o.volumes.push(second);
    let mut cam = camera::Camera::default();
    cam.view("view_top");
    cam.target = Vec3::from_array(o.bounding_box_exact().center().map(|x| x as f32));
    cam.zoom = 5.;
    let m = cam.matrix(V2::splat(500.));
    let mut g = tool(&e, "gizmo_cut");
    assert!(!g.contour_pick(&e.scene, m, V2::splat(0.97))?);
    assert!(g.preview().is_none());
    let p = V2::new(-0.3, 0.04);
    assert!(g.contour_pick(&e.scene, m, p)?);
    let preview = g.preview().unwrap();
    assert_eq!(preview.model.objects.len(), 4);
    assert_eq!(preview.selected.len(), 1);
    let selected = preview.selected.clone();
    g.flip_plane();
    assert_eq!(g.preview().unwrap().selected.len(), 3);
    assert!(g.preview().unwrap().selected.is_disjoint(&selected));
    g.flip_plane();
    assert_eq!(g.preview().unwrap().selected, selected);
    assert_eq!(e.scene.model.objects.len(), 1);
    g.cut.upper.place = false;
    e.edit(|s| g.apply(s))?;
    let parts = &e.scene.model.objects;
    assert_eq!(parts.len(), 2);
    assert!((parts[0].bounding_box_exact().size()[0] - 20.).abs() < 0.001);
    assert!((parts[1].bounding_box_exact().size()[0] - 50.).abs() < 0.001);
    e.command("undo")?;
    assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
    Ok(())
}

#[test]
fn worker_simplify_commits_once_on_ui_thread() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let mut app = App::new(temp.path());
    let ctx = Context::default();
    app.editor = cube();
    let mut g = tool(&app.editor, "simplify");
    g.by_count = true;
    g.target = 8;
    let owner = std::thread::current().id();
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_edit(&ctx, move |s| {
        assert_ne!(owner, std::thread::current().id());
        let result = g.apply(s);
        tx.send(()).unwrap();
        result
    });
    rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
    assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), 12);
    let start = std::time::Instant::now();
    while app.prepare.pending.is_some() {
        let _ = ctx.run(Default::default(), |ctx| app.poll_edit(ctx));
        assert!(start.elapsed().as_secs() < 10);
    }
    assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), 8);
    app.editor.command("undo")?;
    assert_eq!(app.editor.scene.model.objects[0].volumes[0].mesh.indices().len(), 12);
    Ok(())
}

#[test]
fn open_plane_cannot_enter_assembly() {
    let mut e = cube();
    let mut g = tool(&e, "gizmo_assembly");
    let mut h = top(&e, V2::new(0.1, 0.2));
    let v = &mut e.scene.model.objects[0].volumes[0];
    let vertices = v.mesh.indices()[h.face].map(|idx| v.mesh.vertices()[idx]);
    v.mesh = Arc::new(orca_mesh::IndexedTriangleSet::new(vertices.to_vec(), vec![[0, 1, 2]]).unwrap());
    h.face = 0;
    assert!(choose(&mut g, &e.scene, h).unwrap_err().contains("open boundary"));
    assert!(g.picks.is_empty());
}

#[test]
fn cut_plane_pointer_and_reset() -> Result<(), String> {
    let mut editor = cube();
    let mut g = tool(&editor, "gizmo_cut");
    g.angles = [45., 0., 0.];
    let origin = g.center;
    let mut cam = camera::Camera::default();
    cam.view("view_top");
    cam.target = Vec3::from(editor.scene.model.objects[0].bounding_box_exact().center().map(|x| x as f32));
    cam.zoom = 10.;
    let ctx = Context::default();
    let frame = |g: &mut Gizmo, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 500.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let (_, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                    g.plane_input(&editor.scene, &cam, &r);
                });
            },
        );
    };
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let p = pos2(250., 250.);
    let end = p + vec2(0., 40.);
    frame(&mut g, vec![]);
    frame(&mut g, vec![Event::PointerMoved(p), press(p, true)]);
    frame(&mut g, vec![Event::PointerMoved(end)]);
    frame(&mut g, vec![press(end, false)]);
    let delta = DVec3::from(g.center) - DVec3::from(origin);
    assert!((delta - DVec3::new(0., -2., 2.)).length() < 0.001, "{delta:?}");
    // `m_was_contour_selected`: a click turns the plane over only beside the object.
    for (click, angle) in [(p, 45.), (p + vec2(150., 0.), 225.)] {
        frame(&mut g, vec![Event::PointerMoved(click), press(click, true)]);
        frame(&mut g, vec![press(click, false)]);
        assert_eq!(g.angles, [angle, 0., 0.]);
    }
    g.reset_plane(origin);
    assert_eq!(g.angles, [0.; 3]);
    assert_eq!(g.center, origin);
    editor.edit(|s| g.apply(s))?;
    assert_eq!(editor.scene.model.objects.len(), 2);
    editor.command("undo")?;
    assert_eq!(editor.scene.model.objects.len(), 1);
    Ok(())
}

#[test]
fn the_right_button_removes_the_connector_under_it() {
    let e = cube();
    let mut g = tool(&e, "gizmo_cut");
    g.joinery.xy = [-4., 0.];
    g.joinery.add_pin(ConnectorKind::Plug);
    g.joinery.xy = [30., 0.];
    g.joinery.add_pin(ConnectorKind::Plug);
    let invalid = g.joinery.invalid(&e.scene.model.objects[0], g.cut_plane());
    assert_eq!(invalid.outside_contour, [1]);
    g.joinery.remove_at([-10., 0.]);
    assert_eq!(g.joinery.placed.len(), 2);
    g.joinery.remove_at([30.5, 0.]);
    assert_eq!(g.joinery.placed.len(), 1);
}

#[test]
fn placed_connectors_are_selected_moved_changed_and_deleted() {
    let e = cube();
    let mut g = tool(&e, "gizmo_cut");
    let j = &mut g.joinery;
    j.click([-4., 0.], false, false);
    j.click([4., 0.], false, false);
    assert_eq!(j.selected, [false, true]);
    j.click([-4., 0.], true, false);
    assert_eq!(j.selected, [true, true]);
    j.click([4., 0.], false, true);
    assert_eq!(j.selected, [true, false]);
    j.apply(|c| c.height = 5.);
    assert_eq!([j.placed[0].height, j.placed[1].height], [5., 3.]);
    // What differs among the selected ones is left open, and a new one starts from the first value again.
    j.select_all();
    assert!(j.height < 0. && j.kind == Some(ConnectorKind::Plug) && j.radius == 1.25);
    j.known();
    assert_eq!(j.height, 3.);
    j.hold([4., 0.]);
    j.selected = vec![true, false];
    j.drag_held([2., 1.]);
    assert_eq!(j.placed[1].position, [2., 1., 0.]);
    assert!(!g.connector_key("delete_selected"));
    g.joinery.editing = true;
    assert!(g.connector_key("delete_selected"));
    assert_eq!(g.joinery.placed.len(), 1);
    assert!(g.connector_key("select_all"));
    assert_eq!(g.joinery.selected, [true]);
}

#[test]
fn a_groove_outside_the_object_and_a_drawn_cut_line() {
    let e = cube();
    let mut g = tool(&e, "gizmo_cut");
    let o = &e.scene.model.objects[0];
    g.joinery.groove.depth = 2.;
    g.joinery.groove.width = 4.;
    assert!(connectors::groove_fits(o, g.cut_plane(), g.joinery.groove));
    g.joinery.groove.gap = 100.;
    g.joinery.groove.count = 3;
    assert!(!connectors::groove_fits(o, g.cut_plane(), g.joinery.groove));
    // Looking down, a line along Y through the middle of the object cuts across X.
    let middle = DVec3::from(o.instances[0].transform.offset()) + DVec3::from(g.center);
    let m = Mat4::orthographic_rh(-100., 100., -100., 100., -500., 500.) * Mat4::from_translation(-middle.as_vec3());
    g.cut_by_line(o, m, V2::new(0., -0.5), V2::new(0., 0.5));
    let [x, _, z] = g.cut_plane().without_offset().transform_point([0., 0., 1.]);
    assert!((x.abs() - 1.).abs() < 1e-6 && z.abs() < 1e-6, "{x} {z}");
}

#[test]
fn the_cut_plane_is_under_the_pointer_in_perspective() {
    let camera = crate::camera::Camera::default();
    let m = camera.matrix(V2::new(800., 600.));
    let plane = assemble_transform(camera.target.as_dvec3().to_array(), [0.; 3], [1.; 3], [1.; 3]);
    let [x, y] = connectors::plane_hit(m, V2::ZERO, DVec3::ZERO, plane).unwrap();
    assert!(x.abs() < 1e-3 && y.abs() < 1e-3, "{x} {y}");
}
/// Presses where a place was hit, seen from above.
fn choose(g: &mut Gizmo, scene: &Scene, h: Hit) -> Result<(), String> {
    let at = DVec3::from(h.world.transform_point(h.local));
    g.over(scene, Some(h), [at + DVec3::Z, DVec3::NEG_Z], 10.)?;
    g.press();
    Ok(())
}
/// Pointing at the middle of a picked circle switches to its center, and its rim switches back.
#[test]
fn circle_and_its_center() {
    let mut e = cube();
    e.scene.model.objects[0].volumes[0].mesh =
        Arc::new(orca_mesh::its_make_cylinder(10., 5., std::f64::consts::TAU / 64.));
    let o = &e.scene.model.objects[0];
    let world = o.instances[0].transform.compose(o.volumes[0].transform);
    let mesh = &o.volumes[0].mesh;
    let top = (0..mesh.indices().len()).find(|&f| mesh.face_normal(f)[2] > 0.9).unwrap();
    let hit = |x| Hit { object: 0, instance: 0, volume: 0, face: top, local: [x, 0., 5.], world };
    let mut g = tool(&e, "gizmo_measure");
    choose(&mut g, &e.scene, hit(9.9)).unwrap();
    assert!(matches!(g.picks[0].feature, Picked::Circle { .. }), "{:?}", g.picks[0].feature);
    choose(&mut g, &e.scene, hit(0.1)).unwrap();
    assert_eq!(g.picks.len(), 1);
    assert!(g.picks[0].center && matches!(g.picks[0].feature, Picked::Point(_)));
    choose(&mut g, &e.scene, hit(9.9)).unwrap();
    assert!(g.picks.len() == 1 && !g.picks[0].center);
    // The same again lets it go.
    choose(&mut g, &e.scene, hit(9.9)).unwrap();
    assert!(g.picks.is_empty());
}
/// The pencil beside a distance asks for a new one, and the part grows to it.
#[test]
fn a_distance_can_be_typed() {
    let ctx = Context::default();
    let mut app = App::new(Path::new("."));
    app.editor = cube();
    let mut time = 0.;
    let mut frame =
        |app: &mut App, events| {
            time += 0.1;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1400., 900.)));
            drop(ctx.run(RawInput { screen_rect, events, time: Some(time), ..Default::default() }, |ctx| {
                app.draw(ctx, None)
            }));
        };
    frame(&mut app, vec![]);
    app.action("gizmo_measure", &ctx);
    frame(&mut app, vec![]);
    let h = top(&app.editor, V2::new(0., 0.));
    let size = app.editor.scene.model.objects[0].bounding_box_exact().size();
    let Some((_, _, operations::Operation::Window(g))) = &mut app.prepare.operation else { unreachable!() };
    for x in [0., 10.] {
        let feature = Picked::Point([x, 0., 20.]);
        g.picks.push(Selection { hit: h, feature, source: None, center: false });
    }
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    let pos = ctx.memory(|m| m.area_rect("distance")).unwrap().center();
    frame(&mut app, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        frame(&mut app, vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
    }
    assert!(app.prepare.window().unwrap().scaling.is_some());
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    frame(&mut app, vec![Event::Text("20".into())]);
    let (key, modifiers) = (Key::Enter, Modifiers::NONE);
    frame(&mut app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
    let now = app.editor.scene.model.objects[0].bounding_box_exact().size();
    assert!((now[0] - 2. * size[0]).abs() < 1e-3, "{size:?} {now:?}");
    let g = app.prepare.window().unwrap();
    assert!(g.scaling.is_none() && g.picks.len() == 2);
}

#[test]
fn a_tool_outlives_its_object() {
    for (id, key) in [("gizmo_cut", Key::C), ("gizmo_measure", Key::U)] {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        app.editor = cube();
        let press = |key, modifiers: Modifiers| {
            [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
        };
        let frame = |app: &mut App, events: Vec<Event>, modifiers| {
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1400., 900.)));
            let _ =
                ctx.run(RawInput { screen_rect, events, modifiers, ..Default::default() }, |ctx| app.draw(ctx, None));
        };
        let second = app.editor.scene.model.objects[0].clone();
        app.editor
            .edit(|s| {
                s.model.objects.push(second);
                s.selected = [1].into();
                Ok(())
            })
            .unwrap();
        frame(&mut app, vec![], Modifiers::NONE);
        frame(&mut app, press(key, Modifiers::NONE).into(), Modifiers::NONE);
        frame(&mut app, vec![], Modifiers::NONE);
        assert_eq!(app.prepare.window().map(|g| g.id), Some(id));
        if id == "gizmo_measure" {
            let hit = top(&app.editor, V2::ZERO);
            let Some((_, _, operations::Operation::Window(g))) = &mut app.prepare.operation else { unreachable!() };
            choose(g, &app.editor.scene, hit).unwrap();
            g.picks[0].hit.object = 1;
        }
        app.editor.command("undo").unwrap();
        for _ in 0..3 {
            frame(&mut app, vec![], Modifiers::NONE);
        }
        assert_eq!(app.editor.scene.model.objects.len(), 1);
    }
}
