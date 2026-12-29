use super::*;
fn cube() -> Editor {
    let mut e = Editor::default();
    e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
    e.scene.selected.insert(0);
    e
}
fn tool(e: &Editor, id: &'static str) -> Gizmo {
    Gizmo::new(id, e, Path::new(".")).unwrap()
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
        let g = tool(&e, id);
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
fn surface_picks_and_paint_stroke_history() {
    let mut e = cube();
    let mut g = tool(&e, "gizmo_measure");
    g.points = true;
    let a = top(&e, V2::new(-0.2, 0.1));
    let b = top(&e, V2::new(0.2, 0.1));
    for h in [a, b] {
        g.select(&e.scene, h).unwrap()
    }
    let m = measure::measure(g.picks[0].feature.feature(), g.picks[1].feature.feature(), false).unwrap();
    assert!((m.strict.unwrap().length - 8.).abs() < 0.001);
    let mut g = tool(&e, "gizmo_seam");
    for h in [a, b] {
        g.paint(&mut e, h, PaintChannel::Seam, false, true).unwrap()
    }
    assert!(!e.scene.model.objects[0].volumes[0].seam_facets.is_empty());
    e.command("undo").unwrap();
    assert!(e.scene.model.objects[0].volumes[0].seam_facets.is_empty());
}
#[test]
fn svg_volume_and_face_assembly() {
    let mut e = cube();
    let mut g = tool(&e, "gizmo_emboss");
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#,
    )
    .unwrap();
    g.svg = Some(file.path().to_owned());
    e.edit(|s| g.apply(s)).unwrap();
    assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
    e.command("undo").unwrap();
    let first = top(&e, V2::new(0.1, 0.1));
    let mut g = tool(&e, "gizmo_assembly");
    let mut second = e.scene.model.objects[0].duplicate();
    let inst = &mut second.instances[0];
    let mut offset = inst.transform.offset();
    offset[0] += 50.;
    inst.transform.set_offset(offset);
    let world = inst.transform.compose(second.volumes[0].transform);
    e.scene.model.objects.push(second);
    g.select(&e.scene, first).unwrap();
    g.select(&e.scene, Hit { object: 1, world, ..first }).unwrap();
    e.edit(|s| g.apply(s)).unwrap();
    let objects = &e.scene.model.objects;
    assert!((objects[0].bounding_box_exact().max[2] - objects[1].bounding_box_exact().min[2]).abs() < 0.001);
}
#[test]
fn joints_keep_paired_parts() {
    for mode in [
        Joint::Groove,
        Joint::Connector(ConnectorKind::Plug),
        Joint::Connector(ConnectorKind::Dowel),
        Joint::Connector(ConnectorKind::Snap),
    ] {
        let mut e = cube();
        let mut g = tool(&e, "gizmo_cut");
        g.joinery.mode = mode;
        e.edit(|s| g.apply(s)).unwrap();
        let objects = &e.scene.model.objects;
        assert_eq!(objects.len(), if mode == Joint::Connector(ConnectorKind::Dowel) { 3 } else { 2 });
        assert!(objects.iter().all(|o| o.cut_id.as_ref().unwrap().id == objects[0].cut_id.as_ref().unwrap().id));
        if mode != Joint::Groove {
            assert!(objects[0].volumes.iter().any(|v| v.kind == ModelVolumeType::NegativeVolume));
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
    for &(id, _) in TOOLS {
        if let Some((_, _, chord)) = shortcuts().find(|r| r.0 == id) {
            key(&mut app, Key::from_name(chord).unwrap());
        } else {
            app.action(id, &ctx);
            frame(&mut app, vec![]);
        }
        assert_eq!(app.gizmo.as_ref().map(|g| g.id), Some(id));
        if id == "gizmo_seam" {
            key(&mut app, Key::C);
            assert_eq!(app.gizmo.as_ref().unwrap().brush, 1);
        }
        key(&mut app, Key::Escape);
        assert!(app.gizmo.is_none());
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
    assert!(app.gizmo.is_none());
}
#[test]
fn paint_canvas_save_and_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = App::new(temp.path());
    app.settings.profiles.data = Some(temp.path().into());
    app.editor = cube();
    app.camera.view("view_top");
    app.camera.target = Vec3::from(app.editor.scene.model.objects[0].bounding_box_exact().center().map(|x| x as f32));
    app.camera.zoom = 10.;
    app.fit = false;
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
fn text_from_font_creates_engraving() {
    let mut e = cube();
    let mut g = tool(&e, "gizmo_emboss");
    let font = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(font.path(), FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
    g.font = font.path().into();
    g.engrave = true;
    g.text = "A".into();
    let top = e.scene.model.objects[0].raw_mesh_bounding_box().max[2];
    e.edit(|s| g.apply(s)).unwrap();
    let v = &e.scene.model.objects[0].volumes[1];
    assert_eq!(v.kind, ModelVolumeType::NegativeVolume);
    assert!(!v.mesh.indices().is_empty());
    assert!((v.transform.offset()[2] + f64::from(v.mesh.bounds().0[2]) - (top - g.depth)).abs() < 0.0001);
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
