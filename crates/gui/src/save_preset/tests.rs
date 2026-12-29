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
    let switch = Switch { kind: Kind::Filament, name: "PLA".into(), physical: None, slot: 0 };
    app.request_save(Kind::Filament, Some((switch, keys)))?;
    assert!(app.settings.profiles.modal.is_none());
    let saved = &app.settings.bundle.as_ref().unwrap().filaments.presets["PLA"].config;
    assert_eq!(saved.ints("nozzle_temperature_initial_layer"), Some(&[231][..]));
    Ok(())
}
