use super::*;
use crate::preset_dialogs::tests::test_app;
use orca_config::Value;

fn form(app: &mut App) -> Form {
    let Some(Dialog::Save(form)) = app.settings.profiles.modal.take() else { panic!("missing save dialog") };
    form
}
#[test]
fn names() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let b = app.settings.bundle.as_mut().unwrap();
    let mut system = b.prints.find("Standard").unwrap().clone();
    system.vendor = Some("V".into());
    system.name = "System @V".into();
    system.alias = "System".into();
    b.prints.presets.insert(system.name.clone(), system.clone());
    system.name = "Other @V".into();
    system.alias = "Other".into();
    system.config.insert("compatible_printers", Value::Strings(vec!["Elsewhere".into()]));
    b.prints.presets.insert(system.name.clone(), system);
    let check = |name: &str| check_name(b, Kind::Process, name, &app.cat);
    let invalid = |s: &str| Status::Invalid(s.into());
    for ok in ["Standard", "New", "v1.2", "COM10", "Console", "Other", "名前"] {
        assert_eq!(check(ok), Status::Valid, "{ok}");
    }
    for c in UNUSABLE.chars() {
        assert_eq!(
            check(&format!("a{c}")),
            Status::Invalid(format!("Name is invalid;\nillegal characters: {UNUSABLE}"))
        );
    }
    assert_eq!(check("a (modified)"), invalid("Name is invalid;\nillegal suffix:\n\t (modified)"));
    assert_eq!(check("Default Printer"), invalid("Name is unavailable."));
    assert_eq!(check("System @V"), invalid("Overwriting a system profile is not allowed."));
    assert_eq!(check("System"), invalid("The name cannot be the same as a preset alias name."));
    assert_eq!(check(""), invalid("The name field is not allowed to be empty."));
    assert_eq!(check("a\tb"), invalid("Name is invalid;\ncontrol characters are not allowed."));
    for name in ["con", "Lpt1 .x.y", "COM0"] {
        assert_eq!(check(name), invalid("The name is a reserved system name."));
    }
    // 150 UTF-16 units and 230 bytes are the limits.
    assert_eq!(check(&"a".repeat(150)), Status::Valid);
    assert_eq!(check(&"😀".repeat(57)), Status::Valid);
    for name in ["a".repeat(151), "😀".repeat(58)] {
        assert_eq!(check(&name), invalid("The name is too long."));
    }
    assert_eq!(check(" a"), invalid("The name is not allowed to start with a space."));
    assert_eq!(check("a "), invalid("The name is not allowed to end with a space."));
    assert!(
        matches!(check("High strength"), Status::Warning(s) if s.starts_with("Preset \"High strength\" already exists.\n"))
    );
    Ok(())
}
#[test]
fn overwrite_project_and_physical_printer() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let folder = app.settings.profiles.user.clone();
    // Another preset of the user's is replaced after the warning.
    app.settings.bundle.as_mut().unwrap().prints.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(7));
    app.request_save(Kind::Process, None)?;
    let mut f = form(&mut app);
    assert_eq!(f.name, "Standard");
    f.name = "High strength".into();
    app.finish_save(f)?;
    let prints = &app.settings.bundle.as_ref().unwrap().prints;
    assert_eq!(prints.selected()?.name, "High strength");
    assert_eq!(prints.selected()?.inherits(), "Standard");
    assert!(folder.join("process/High strength.json").exists());
    assert!(!folder.join("process/base/High strength.json").exists());
    assert!(std::fs::read_to_string(folder.join("process/High strength.info"))?.starts_with("sync_info = update\n"));
    // A project preset goes with the project and leaves no file.
    app.request_save(Kind::Filament, None)?;
    let mut f = form(&mut app);
    f.name = "In project".into();
    f.project = true;
    app.finish_save(f)?;
    let b = app.settings.bundle.as_ref().unwrap();
    assert_eq!(b.filament_names, ["In project"]);
    assert_eq!(b.project_embedded_presets()?.len(), 1);
    assert!(!folder.join("filament/In project.json").exists());
    // The physical printer follows its preset.
    let dir = temp.path().join("physical_printer");
    let mut printer = orca_presets::PhysicalPrinter::default();
    printer.preset_names.insert("Printer".into());
    let b = app.settings.bundle.as_mut().unwrap();
    b.physical_printers.save(&dir, "Desk", printer, None)?;
    b.physical_printers.select("Desk * Printer");
    for (name, physical, names, full) in [
        ("Second", Physical::Add, &["Printer", "Second"][..], "Desk * Second"),
        ("Third", Physical::Change, &["Printer", "Third"], "Desk * Third"),
        ("Fourth", Physical::Switch, &["Printer", "Third"], ""),
    ] {
        app.finish_save(Form { physical, ..Form::named(Kind::Machine, name) })?;
        let printers = &app.settings.bundle.as_ref().unwrap().physical_printers;
        assert!(printers.printers()["Desk"].preset_names.iter().eq(names));
        assert_eq!(printers.selected_full_name(), full);
        assert_eq!(app.settings.bundle.as_ref().unwrap().printers.selected()?.name, name);
    }
    Ok(())
}
#[test]
fn own_preset_saves_directly_and_temperatures_warn() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let set = |app: &mut App, first| {
        let c = &mut app.settings.bundle.as_mut().unwrap().filaments.edited.as_mut().unwrap().config;
        c.insert("nozzle_temperature", Value::Ints(vec![200]));
        c.insert("nozzle_temperature_initial_layer", Value::Ints(vec![first]));
    };
    set(&mut app, 230);
    app.request_save(Kind::Filament, None)?;
    form(&mut app);
    set(&mut app, 231);
    app.request_save(Kind::Filament, None)?;
    let Some(Dialog::Temperatures(mut w)) = app.settings.profiles.modal.take() else { panic!("no warning") };
    assert!(w.text.contains(
        " - Nozzle:\n    • first layer 231 ℃, other layers 200 ℃\n    • max delta 30 ℃, current delta 31 ℃\n"
    ));
    w.silence = true;
    app.answer_temperatures(w, "Cancel")?;
    assert!(app.settings.profiles.modal.is_none());
    // Silenced, and a changed preset of the user's needs no new name.
    let keys = BTreeSet::from(["nozzle_temperature_initial_layer".to_owned()]);
    let switch = crate::profiles::Switch { kind: Kind::Filament, name: "PLA".into(), physical: None, slot: 0 };
    app.request_save(Kind::Filament, Some((AfterChanges::Select(switch), keys)))?;
    assert!(app.settings.profiles.modal.is_none());
    let saved = &app.settings.bundle.as_ref().unwrap().filaments.presets["PLA"].config;
    assert_eq!(saved.ints("nozzle_temperature_initial_layer"), Some(&[231][..]));
    Ok(())
}

#[test]
fn save_project_includes_current_embedded_presets() -> Result<()> {
    use orca_project::{LoadStrategy, read_archive};
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    app.load(std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
    let file = temp.path().join("saved.3mf");
    app.write_file("save_project_as", &file)?;
    app.settings.bundle.as_mut().unwrap().prints.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(7));
    let mut save = Form::named(Kind::Process, "Project walls");
    save.project = true;
    app.finish_save(save)?;
    assert!(app.dirty());
    assert!(app.save_file("save_project")?);
    let export = temp.path().join("copy.3mf");
    app.write_file("export_project", &export)?;
    for path in [&file, &export] {
        let p = read_archive(path, LoadStrategy::LOAD_CONFIG | LoadStrategy::LOAD_MODEL)?;
        assert_eq!(p.presets.len(), 1);
        assert_eq!(p.presets[0].name, "Project walls");
        assert_eq!(p.presets[0].config.int("wall_loops"), Some(7));
    }
    let local = app.settings.profiles.user.join("process/Project walls.json");
    assert!(!local.exists());
    app.load(&file);
    assert!(app.message.is_empty(), "{}", app.message);
    assert!(app.settings.bundle.as_ref().unwrap().prints.is_embedded("Project walls"));
    app.settings.bundle.as_mut().unwrap().prints.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(9));
    let mut overwrite = Form::named(Kind::Process, "Project walls");
    overwrite.project = true;
    app.finish_save(overwrite)?;
    // Add/Remove printers or filaments rebuilds the installed preset bundle.
    app.settings.restore(temp.path(), &app.desktop.config, &mut app.editor.scene)?;
    assert!(app.settings.bundle.as_ref().unwrap().prints.is_embedded("Project walls"));
    let backup = app.editor.scene.project_snapshot(false, app.settings.bundle.as_ref())?;
    let recovery = temp.path().join("recovery.3mf");
    std::fs::write(&recovery, backup)?;
    assert!(app.save_file("save_project")?);
    for path in [&recovery, &file] {
        let p = read_archive(path, LoadStrategy::LOAD_CONFIG | LoadStrategy::LOAD_MODEL)?;
        assert_eq!(p.presets.len(), 1);
        assert_eq!(p.presets[0].config.int("wall_loops"), Some(9));
    }
    std::fs::create_dir_all(local.parent().unwrap())?;
    std::fs::write(&local, "independent local file")?;
    app.answer_profile(Dialog::Delete(Kind::Process, "Project walls".into()), "Delete")?;
    assert!(app.dirty());
    assert!(app.save_file("save_project")?);
    assert!(read_archive(&file, LoadStrategy::LOAD_CONFIG | LoadStrategy::LOAD_MODEL)?.presets.is_empty());
    assert_eq!(std::fs::read_to_string(local)?, "independent local file");
    Ok(())
}

#[test]
fn wizard_keeps_resolved_project_presets_without_installed_parent() -> Result<()> {
    for detach in [true, false] {
        let temp = tempfile::tempdir()?;
        let mut app = test_app(temp.path())?;
        let mut save = Form::named(Kind::Process, "Project only");
        save.project = true;
        save.detach = detach;
        app.finish_save(save)?;
        let before = app.settings.bundle.as_ref().unwrap().project_embedded_presets()?;
        let resolved = app.settings.bundle.as_ref().unwrap().prints.selected()?.config.clone();
        std::fs::remove_file(app.settings.profiles.user.join("process/base/Standard.json"))?;
        app.settings.restore(temp.path(), &app.desktop.config, &mut app.editor.scene)?;
        let b = app.settings.bundle.as_ref().unwrap();
        assert_eq!(b.prints.selected()?.name, "Project only");
        let after = b.project_embedded_presets()?;
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].version, before[0].version);
        assert_eq!(after[0].config.string("inherits"), before[0].config.string("inherits"));
        assert_eq!(b.prints.selected()?.config.iter().count(), resolved.iter().count());
        assert!(b.prints.selected()?.config.diff(&resolved).is_empty());
    }
    Ok(())
}
