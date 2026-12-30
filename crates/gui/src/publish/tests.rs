use super::*;
use orca_config::{SubstitutionContext, SubstitutionRule, Value};
use orca_presets::Kind;
use std::collections::BTreeSet;

/// Two filaments and a mix of them, which the cube prints with.
fn app(temp: &Path, walls: &str) -> orca_presets::Result<App> {
    let mut app = App::new(temp);
    assert!(app.desktop.start(temp, &[])?);
    app.start_profiles()?;
    let b = app.settings.bundle.as_mut().unwrap();
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    for (kind, key, name) in [
        (Kind::Machine, "printer_settings_id", "Local"),
        (Kind::Filament, "filament_settings_id", "Red PLA @Local"),
        (Kind::Process, "print_settings_id", "Standard"),
    ] {
        let mut data = serde_json::json!({"version": "2.5.5", "name": name});
        data[key] = name.into();
        if kind == Kind::Process {
            data["wall_loops"] = walls.into();
        }
        let preset = b.collection_mut(kind).parse_user(kind, &serde_json::to_vec(&data)?, &mut ctx)?;
        b.collection_mut(kind).presets.insert(name.into(), preset);
        b.collection_mut(kind).select(name, true)?;
    }
    b.filament_names = vec!["Red PLA @Local".into(); 3];
    let text = |values: [&str; 3]| Value::Strings(values.map(String::from).to_vec());
    for (key, value) in [
        ("filament_colour", text(["#FF0000", "#0000FF", "#800080"])),
        ("filament_is_mixed", Value::Bools(vec![0, 0, 1])),
        ("filament_mixed_components", text(["", "", "1,2"])),
        ("filament_mixed_sublayer_ratios", text(["", "", "0.6,0.4"])),
        ("filament_mixed_gradient", Value::Bools(vec![0; 3])),
    ] {
        b.project_config.insert(key, value);
    }
    b.resize_flush(1, None);
    app.editor.scene.config = b.full_config_secure()?;
    app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
    app.editor.scene.model.objects[0].config.insert("extruder", Value::Int(3));
    Ok(app)
}
fn find(choices: &mut Choices, area: Area, slot: usize) -> &mut choices::Page {
    choices.pages.iter_mut().find(|p| p.area == area && p.slot == slot).unwrap()
}

#[test]
fn mixed_filament_needs_its_components() -> orca_presets::Result<()> {
    let temp = tempfile::tempdir()?;
    let app = app(temp.path(), "3")?;
    let mut dialog = Dialog::new(&app);
    let c = &mut dialog.choices;
    let titles: Vec<_> = c.pages.iter().filter(|p| p.area == Area::Filament).map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Red PLA", "Red PLA", "1 (60%) + 2 (40%)"]);
    assert!(c.selection(&dialog.config, None).materials.is_empty());

    let mix = c.pages.iter().position(|p| p.mixed).unwrap();
    c.pages[mix].enabled = true;
    c.enabled(mix);
    assert!(c.missing().is_empty());
    let selection = c.selection(&dialog.config, app.settings.bundle.as_ref());
    let full: Vec<_> = selection.materials.iter().map(|m| (m.slot, m.full, m.is_mixed())).collect();
    assert_eq!(full, [(Some(0), true, false), (Some(1), true, false), (Some(2), false, true)]);
    assert_eq!(selection.materials[0].preset_name, "Red PLA @Local");
    assert!(!selection.materials[0].full_keys.iter().any(|k| k == "inherits"));

    let blue = find(c, Area::Filament, 1);
    blue.full = false;
    assert_eq!(c.missing(), [Missing { mix: 2, component: 1, enabled: true }]);
    find(c, Area::Filament, 1).rows.iter_mut().find(|r| r.need == Need::Type).unwrap().checked = true;
    assert!(c.missing().is_empty());
    find(c, Area::Filament, 0).enabled = false;
    assert_eq!(c.missing(), [Missing { mix: 2, component: 0, enabled: false }]);
    Ok(())
}

#[test]
fn filter_and_restored_selection() -> orca_presets::Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = app(temp.path(), "3")?;
    let old = app.editor.scene.config.clone();
    app.editor.scene.config.set("wall_loops", Value::Int(7))?;
    app.settings.sync_edits(&old, &app.editor.scene.config, Kind::Process)?;
    assert_eq!(publish::dirty_keys(app.settings.bundle.as_ref().unwrap()), BTreeSet::from(["wall_loops".into()]));

    let mut dialog = Dialog::new(&app);
    let selection = dialog.choices.selection(&dialog.config, None);
    assert_eq!(selection.keys, ["wall_loops"]);
    dialog.text = "WALL LOOPS".into();
    dialog.refresh(&app.cat);
    assert_eq!(dialog.area, Area::Process);
    let shown: Vec<_> = dialog.choices.pages[dialog.page()].rows.iter().filter(|r| r.shown).collect();
    assert!(shown.iter().any(|r| r.key == "wall_loops" && r.dirty && r.value == "7"));
    assert!(shown.iter().all(|r| r.label.to_lowercase().contains("wall loops")));

    // A restored selection replaces the changed settings.
    let last = Selection { keys: vec!["layer_height".into(), "retraction_length#0".into()], ..Default::default() };
    app.publish.last = Some(last.clone());
    assert_eq!(Dialog::new(&app).choices.selection(&dialog.config, None).keys, ["retraction_length#0", "layer_height"]);
    let old = Selection { keys: vec!["outer_wall_speed#5".into()], legacy: true, ..last };
    dialog.choices.restore(&old);
    assert_eq!(dialog.choices.selection(&dialog.config, None).keys, ["outer_wall_speed#0"]);

    dialog.choices.set_all(true);
    let all = dialog.choices.selection(&dialog.config, None);
    let rows = dialog.choices.pages.iter().filter(|p| p.area != Area::Filament).map(|p| p.rows.len()).sum::<usize>();
    assert!(all.keys.len() == rows && all.materials.len() == 3);
    dialog.choices.set_all(false);
    assert!(dialog.choices.pages.iter().all(|p| !p.selected()));
    Ok(())
}

#[test]
fn published_project_keeps_the_readers_presets() -> orca_presets::Result<()> {
    let author = tempfile::tempdir()?;
    let reader = tempfile::tempdir()?;
    let mut from = app(author.path(), "5")?;
    let old = from.editor.scene.config.clone();
    from.editor.scene.config.set("layer_height", Value::Float(0.12))?;
    from.settings.sync_edits(&old, &from.editor.scene.config, Kind::Process)?;
    let revision = from.editor.revision;
    let selection = Dialog::new(&from).choices.selection(&from.editor.scene.config, None);
    let file = author.path().join("cube.published.3mf");
    from.write_published(&file, &selection)?;
    assert!(from.editor.revision == revision && from.files.project.is_none());

    // The model can load successfully before preset application reports a
    // problem. Restore must let the user see and save it without discarding.
    let recovery = tempfile::tempdir()?;
    let cache = recovery.path().join("cache");
    std::fs::create_dir_all(&cache)?;
    let backup = cache.join("unsaved.3mf");
    std::fs::copy(&file, &backup)?;
    let mut restored = App::new(recovery.path());
    assert!(restored.desktop.start(recovery.path(), &[])?);
    restored.restore_backup();
    assert_eq!(restored.editor.scene.model.objects.len(), 1);
    assert!(restored.message.contains("No preset selected"), "{}", restored.message);
    let _ = Context::default().run(Default::default(), |ctx| assert!(!restored.recovery_pending(ctx)));
    assert!(restored.files.project.is_none() && backup.is_file());

    let mut to = app(reader.path(), "2")?;
    to.load(&file);
    assert!(to.message.is_empty(), "{}", to.message);
    let c = &to.editor.scene.config;
    assert_eq!((c.float("layer_height"), c.int("wall_loops")), (Some(0.12), Some(2)));
    assert_eq!(to.editor.scene.model.objects.len(), 1);
    // It is a new project, so saving asks for a name and forgets the author's selection.
    assert!(to.files.project.is_none() && to.desktop.recent()[0].ends_with("cube.published.3mf"));
    assert_eq!(to.publish.last.as_ref().unwrap().keys, ["layer_height"]);
    let copy = to.editor.scene.saved(false)?;
    assert!(!copy.metadata.keys().any(|k| k.starts_with("orca_published")));

    // Nothing that the author did not select may leave with the file.
    let hidden = orca_project::EmbeddedPreset {
        name: "Secret".into(),
        kind: orca_project::PresetKind::Process,
        version: "2.5.5".into(),
        config: from.editor.scene.config.clone(),
    };
    from.editor.scene.original =
        Some(std::sync::Arc::new(orca_project::Project { presets: vec![hidden], ..Default::default() }));
    let mut selection = selection;
    selection.materials = vec![publish::Material {
        slot: Some(0),
        preset_name: "Author's PLA".into(),
        filament_type: "PLA".into(),
        full: true,
        ..Default::default()
    }];
    from.write_published(&file, &selection)?;
    let sent = orca_project::load_bbs_3mf(
        &file,
        orca_project::LoadStrategy::LOAD_CONFIG | orca_project::LoadStrategy::LOAD_MODEL,
    )?;
    assert!(sent.presets.is_empty() && !sent.model.objects.is_empty());

    // A complete filament of the author is part of the project that the reader saves.
    let mut whole = app(reader.path(), "2")?;
    whole.load(&file);
    let name = whole.settings.bundle.as_ref().unwrap().filament_names[0].clone();
    assert!(name != "Red PLA @Local", "{name}");
    let saved = reader.path().join("mine.3mf");
    std::fs::write(&saved, whole.editor.scene.project_bytes(false)?)?;
    let mut again = app(reader.path(), "2")?;
    again.load(&saved);
    assert!(again.message.is_empty(), "{}", again.message);
    let bundle = again.settings.bundle.as_ref().unwrap();
    assert!(bundle.filaments.is_embedded(&name) && bundle.filament_names[0] == name);

    // Geometry alone leaves every setting.
    let mut plain = app(reader.path(), "2")?;
    assert!(plain.editor.load_project(&file, true)?.is_none());
    assert_eq!(plain.editor.scene.model.objects.len(), 2);
    assert_ne!(plain.editor.scene.config.float("layer_height"), Some(0.12));
    Ok(())
}
