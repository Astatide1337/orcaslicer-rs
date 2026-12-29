use super::*;
use crate::profiles::Dialog;
fn test_app(dir: &std::path::Path) -> Result<App> {
    let mut app = App::new(dir);
    assert!(app.desktop.start(dir, &[])?);
    app.start_profiles()?;
    let b = app.settings.bundle.as_mut().unwrap();
    for (kind, name) in [
        (Kind::Machine, "Printer"),
        (Kind::Filament, "PLA"),
        (Kind::Process, "Standard"),
        (Kind::Process, "High strength"),
    ] {
        let mut json = serde_json::json!({"name":name,"version":"2.5.5"});
        if kind == Kind::Machine {
            json["printer_model"] = "Test printer".into();
        }
        if kind == Kind::Filament {
            json["filament_type"] = serde_json::json!(["PLA"]);
        }
        if name == "High strength" {
            json["wall_loops"] = "9".into();
        }
        let c = b.collection_mut(kind);
        let p =
            c.parse_user(kind, &serde_json::to_vec(&json)?, &mut SubstitutionContext::new(SubstitutionRule::Enable))?;
        c.presets.insert(name.into(), p);
        c.select(name, true)?;
        c.save_current_preset(&app.settings.profiles.user.join(kind.name()), name, "2.5.5", false)?;
    }
    b.prints.select("Standard", true)?;
    b.filament_names.push("PLA".into());
    b.resize_flush(1, None);
    app.refresh_profiles()?;
    Ok(app)
}
#[test]
fn create_and_reload() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let mut f = Create::new(app.settings.bundle.as_ref().unwrap(), Kind::Filament)?;
    f.vendor = "Acme".into();
    f.serial = "Silk".into();
    f.save(&mut app)?;
    let b = app.settings.bundle.as_ref().unwrap();
    let name = f.name(b)?;
    assert_eq!(b.filaments.selected()?.name, name);
    assert!(b.filaments.selected()?.inherits().is_empty());
    assert_eq!(b.filaments.selected()?.filament_id.len(), 8);
    assert_eq!(b.filament_names, std::slice::from_ref(&name));
    let mut m = Create::new(b, Kind::Machine)?;
    m.nozzle = 0.6;
    let printer = m.name(b)?;
    m.save(&mut app)?;
    let b = app.settings.bundle.as_ref().unwrap();
    assert_eq!(b.printers.selected()?.name, printer);
    if let Some(exe) = std::env::var_os("ORCA_PRESETS_ORACLE") {
        let folder = temp.path().join("cpp");
        std::fs::create_dir(&folder)?;
        let file = folder.join("dialogs.zip");
        let out = folder.join("results");
        b.export_presets(
            &file,
            &[(Kind::Machine, &printer), (Kind::Filament, &name), (Kind::Process, "High strength")],
            "2.5.5",
        )?;
        let status = std::process::Command::new(exe)
            .arg(&folder)
            .arg(&out)
            .arg(&file)
            .env("HOME", &folder)
            .env("XDG_CONFIG_HOME", &folder)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .status()?;
        assert!(status.success());
        let values: serde_json::Value = serde_json::from_slice(&std::fs::read(out)?)?;
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        for (k, n, key) in [
            (Kind::Machine, &*printer, "nozzle_diameter"),
            (Kind::Filament, &*name, "filament_vendor"),
            (Kind::Process, "High strength", "wall_loops"),
        ] {
            let expected = option_text(&b.collection(k).find(n).unwrap().config, key);
            assert_eq!(values[k.name()], serde_json::json!([n, expected]));
            let data = std::fs::read(folder.join(format!("{}.json", k.name())))?;
            let imported = b.collection(k).parse_user(k, &data, &mut context)?;
            assert_eq!(option_text(&imported.config, key), expected);
        }
    }
    let path = temp.path().join("filament.orca_filament");
    b.export_presets(&path, &[(Kind::Filament, &name)], "2.5.5")?;
    Page::Import(path).apply(&mut app)?;
    assert!(app.settings.bundle.as_ref().unwrap().filaments.ordered().any(|p| p.name.ends_with(&format!("/{name}"))));
    drop(app);
    let mut other = App::new(temp.path());
    assert!(other.desktop.start(temp.path(), &[])?);
    other.start_profiles()?;
    let b = other.settings.bundle.as_ref().unwrap();
    assert_eq!(b.printers.find(&printer).unwrap().config.floats("nozzle_diameter").unwrap(), [0.6]);
    assert_eq!(b.filaments.find(&name).unwrap().config.strings("filament_vendor").unwrap(), ["Acme"]);
    Ok(())
}
#[test]
fn compare_transfer_and_discard() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let kind = Kind::Process;
    let key = "wall_loops";
    let orig = app.editor.scene.config.int(key);
    assert_ne!(orig, Some(9));
    Page::Compare { kind, left: "High strength".into(), right: "Standard".into(), keys: BTreeSet::from([key.into()]) }
        .apply(&mut app)?;
    assert_eq!(app.editor.scene.config.int(key), Some(9));
    app.choose(Switch { kind, name: "Standard".into(), physical: None, slot: 0 }, false)?;
    let Some(Dialog::Unsaved(s, k, keys)) = app.settings.profiles.modal.take() else {
        panic!("missing unsaved changes")
    };
    assert_eq!(keys, BTreeSet::from([key.into()]));
    app.answer_profile(Dialog::Unsaved(s, k, keys), "Transfer")?;
    assert_eq!(app.editor.scene.config.int(key), Some(9));
    app.choose(Switch { kind, name: "Standard".into(), physical: None, slot: 0 }, false)?;
    let dialog = app.settings.profiles.modal.take().unwrap();
    app.answer_profile(dialog, "Discard")?;
    assert_eq!(app.editor.scene.config.int(key), orig);
    Ok(())
}
#[test]
fn selected_changes_only_are_saved() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let c = &mut app.settings.bundle.as_mut().unwrap().prints.edited.as_mut().unwrap().config;
    let old = c.int("top_shell_layers").unwrap();
    c.set("wall_loops", Value::Int(7))?;
    c.set("top_shell_layers", Value::Int(old + 1))?;
    app.choose(Switch { kind: Kind::Process, name: "High strength".into(), physical: None, slot: 0 }, false)?;
    let mut dialog = app.settings.profiles.modal.take().unwrap();
    let Dialog::Unsaved(_, _, keys) = &mut dialog else { panic!("missing unsaved changes") };
    assert!(keys.remove("top_shell_layers"));
    app.answer_profile(dialog, "Save")?;
    let mut save = app.settings.profiles.modal.take().unwrap();
    let Dialog::Save(_, name, _) = &mut save else { panic!("missing save dialog") };
    *name = "Seven".into();
    app.answer_profile(save, "Save")?;
    let collection = &app.settings.bundle.as_ref().unwrap().prints;
    assert_eq!(collection.selected()?.name, "High strength");
    let saved = &collection.find("Seven").unwrap().config;
    assert_eq!(saved.int("wall_loops"), Some(7));
    assert_eq!(saved.int("top_shell_layers"), Some(old));
    Ok(())
}
#[test]
fn printer_exports_exclude_host_settings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let b = app.settings.bundle.as_mut().unwrap();
    let c = &mut b.printers.presets.get_mut("Printer").unwrap().config;
    for key in [
        "print_host",
        "print_host_webui",
        "printhost_apikey",
        "printhost_cafile",
        "printhost_user",
        "printhost_password",
        "printhost_port",
    ] {
        c.insert(key, Value::String("private-marker".into()));
    }
    let path = temp.path().join("printer.json");
    b.export_presets(&path, &[(Kind::Machine, "Printer")], "2.5.5")?;
    let contents = std::fs::read_to_string(&path)?;
    assert!(!contents.contains("private-marker"));
    assert_eq!(b.printers.find("Printer").unwrap().config.string("printhost_password"), Some("private-marker"));
    Ok(())
}
#[test]
fn offline_sync() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let mut status = orca_device::MachineStatus::default();
    status.apply(r#"{"print":{"command":"push_status","ams":{"ams":[{"id":"0","tray":[{"id":"0","tray_type":"PLA","tray_color":"FE1122FF"},{"id":"1"},{"id":"2","tray_type":"PLA","tray_color":"010203FF"}]}]}}}"#)?;
    let slots = sync_slots(app.settings.bundle.as_ref().unwrap(), crate::device::report_trays(&status));
    assert_eq!(slots.len(), 2);
    Page::Sync { slots, mapping: false }.apply(&mut app)?;
    let b = app.settings.bundle.as_ref().unwrap();
    assert_eq!(b.filament_names, ["PLA", "PLA"]);
    assert_eq!(b.project_config.strings("filament_colour").unwrap(), ["#FE1122", "#010203"]);
    assert_eq!(b.project_config.floats("flush_volumes_matrix").unwrap().len(), 4);
    let mut slots = sync_slots(b, crate::device::report_trays(&status));
    slots[0].target = 1;
    slots[1].target = 1;
    assert!(apply_slots(app.settings.bundle.as_mut().unwrap(), &slots, true).is_err());
    slots[1].target = 0;
    Page::Sync { slots, mapping: true }.apply(&mut app)?;
    assert_eq!(app.editor.scene.config.strings("filament_colour").unwrap(), ["#010203", "#FE1122"]);
    Page::Pick { slot: 1, query: String::new(), selected: "PLA".into(), color: [1, 2, 3] }.apply(&mut app)?;
    assert_eq!(app.editor.scene.config.strings("filament_colour").unwrap(), ["#010203", "#010203"]);
    Ok(())
}

#[test]
fn installed_templates() -> Result<()> {
    let Some(resources) = std::env::var_os("ORCA_PRESET_RESOURCES").map(PathBuf::from) else { return Ok(()) };
    let temp = tempfile::tempdir()?;
    let mut app = App::new(&resources);
    assert!(app.desktop.start(temp.path(), &[])?);
    app.start_profiles()?;
    app.settings.install(&mut app.desktop, &resources, "BBL", "Bambu Lab A1 0.4 nozzle", &mut app.editor.scene)?;
    let mut form = Create::new(app.settings.bundle.as_ref().unwrap(), Kind::Machine)?;
    form.existing = false;
    form.vendor = "Local".into();
    form.model = "Test".into();
    form.bed = Some([205., 210., 215.]);
    let name = form.name(app.settings.bundle.as_ref().unwrap())?;
    form.save(&mut app)?;
    drop(app);
    let mut app = App::new(&resources);
    assert!(app.desktop.start(temp.path(), &[])?);
    app.start_profiles()?;
    let b = app.settings.bundle.as_ref().unwrap();
    let m = b.printers.selected()?;
    assert_eq!(m.name, name);
    assert_eq!(m.config.points("printable_area")[2], [205., 210.]);
    assert!(b.prints.selected()?.compatible_with(m));
    assert!(b.filaments.selected()?.compatible_with(m));
    Ok(())
}
