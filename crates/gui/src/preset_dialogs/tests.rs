use super::*;
use crate::profiles::Dialog;
pub(crate) fn test_app(dir: &std::path::Path) -> Result<App> {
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
    app.settings.bundle.as_mut().unwrap().filaments.presets.get_mut("PLA").unwrap().filament_id = "P0000001".into();
    let mut f = filament::Filament { custom: true, copy: true, ..Default::default() };
    (f.custom_vendor, f.material, f.serial) = ("Acme".into(), "PLA".into(), "Silk".into());
    f.rows = filament::Shown::new(app.settings.bundle.as_ref().unwrap(), &app.desktop).rows(true, "PLA", "");
    assert_eq!(f.rows.iter().map(|r| (&*r.printer, r.presets.len())).collect::<Vec<_>>(), [("Printer", 1)]);
    assert!(f.save(&mut app).unwrap_err().to_string().starts_with("You have not selected a printer"));
    f.rows[0].on = true;
    f.save(&mut app)?;
    let name = "Acme PLA Silk @Printer".to_owned();
    let b = app.settings.bundle.as_ref().unwrap();
    let made = b.filaments.find(&name).ok_or("missing filament")?;
    assert!(made.inherits().is_empty());
    assert_eq!(made.filament_id.len(), 8);
    assert_eq!(made.config.strings("compatible_printers").unwrap(), ["Printer"]);
    assert_eq!(made.config.strings("filament_vendor").unwrap(), ["Acme"]);
    // The original leaves the selection alone, and asks before it uses a name again.
    assert_eq!(b.filaments.selected()?.name, "PLA");
    assert!(f.save(&mut app).unwrap_err().to_string().starts_with("The Filament name Acme PLA Silk"));
    assert!(f.save(&mut app).unwrap_err().to_string().contains("rewrite"));
    f.save(&mut app)?;
    let mut m = Create::new(app.settings.bundle.as_ref().unwrap())?;
    m.nozzle = 0.6;
    let printer = m.name()?;
    m.save(&mut app)?;
    let b = app.settings.bundle.as_ref().unwrap();
    assert_eq!(b.printers.selected()?.name, printer);
    let exports = orca_presets::Exports::new(b, |_| true);
    let user = app.settings.profiles.user.clone();
    let filament = exports.filaments.iter().find(|(_, presets)| presets.iter().any(|(_, p)| *p == name));
    let filament = filament.ok_or("missing filament")?.0.clone();
    if let Some(exe) = std::env::var_os("ORCA_PRESETS_ORACLE") {
        for (k, n, chosen, key) in [
            (Kind::Machine, &printer, &printer, "nozzle_diameter"),
            // The new printer brought its own variant of the filament, which the original reads last.
            (Kind::Filament, &exports.filaments[&filament].last().unwrap().1, &filament, "filament_vendor"),
        ] {
            let folder = temp.path().join("cpp").join(k.name());
            std::fs::create_dir_all(&folder)?;
            let file = folder.join("dialogs.zip");
            let out = folder.join("results");
            exports.zip(b, &user, k, &[chosen.clone()].into(), &file).map_err(|e| e.text())?;
            let status = std::process::Command::new(&exe)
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
            let expected = option_text(&b.collection(k).find(n).unwrap().config, key);
            assert_eq!(values[k.name()], serde_json::json!([n, expected]));
            let data = std::fs::read(folder.join(format!("{}.json", k.name())))?;
            let imported = b.collection(k).parse_user(k, &data, &mut context)?;
            assert_eq!(option_text(&imported.config, key), expected);
        }
    }
    // A bundle does not touch the presets of the user; a plain archive asks before it replaces one.
    let out = temp.path().join("out");
    exports.printer_bundles(b, &user, &[printer.clone()].into(), &out, true, "1").map_err(|e| e.text())?;
    app.import_presets(vec![out.join(format!("{printer}.orca_printer"))], vec![]);
    assert!(matches!(app.settings.profiles.tools.share, Some(share::Share::Notice(..))));
    let b = app.settings.bundle.as_ref().unwrap();
    let variant = &exports.printers[&printer].filaments[0];
    assert!(b.filaments.ordered().any(|p| p.name.ends_with(&format!("/{variant}"))));
    assert_eq!(b.bundles(&user).len(), 1);
    let zip = out.join("Filament presets.zip");
    exports.zip(b, &user, Kind::Filament, &[filament].into(), &zip).map_err(|e| e.text())?;
    app.import_presets(vec![zip.clone()], vec![]);
    assert!(matches!(&app.settings.profiles.tools.share, Some(share::Share::Import(_, _, asked)) if *asked == name));
    let filaments = &mut app.settings.bundle.as_mut().unwrap().filaments;
    filaments.select(&name, true)?;
    filaments.edited.as_mut().unwrap().config.set("filament_vendor", Value::Strings(vec!["Unsaved".into()]))?;
    app.import_presets(vec![zip], vec![orca_presets::Overwrite::YesToAll]);
    assert!(matches!(app.settings.profiles.tools.share, Some(share::Share::Notice(..))));
    let filaments = &app.settings.bundle.as_ref().unwrap().filaments;
    assert_eq!(filaments.selected()?.config.strings("filament_vendor").unwrap(), ["Unsaved"]);
    assert_eq!(filaments.find(&name).unwrap().config.strings("filament_vendor").unwrap(), ["Acme"]);
    app.open_bundles();
    assert!(matches!(app.settings.profiles.tools.share, Some(share::Share::Bundles(_))));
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
    let b = app.settings.bundle.as_ref().unwrap();
    let compare = crate::compare::Compare::ticked(b, kind, "High strength", key);
    app.copy_presets(&compare)?;
    assert_eq!(app.editor.scene.config.int(key), Some(9));
    app.choose(Switch { kind, name: "Standard".into(), physical: None, slot: 0 }, false)?;
    let Some(Dialog::Unsaved(s, k, table)) = app.settings.profiles.modal.take() else {
        panic!("missing unsaved changes")
    };
    assert_eq!(table.keys(true), BTreeSet::from([key.into()]));
    app.answer_profile(Dialog::Unsaved(s, k, table), "Transfer")?;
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
    let Dialog::Unsaved(_, _, table) = &mut dialog else { panic!("missing unsaved changes") };
    assert!(table.untick("top_shell_layers"));
    app.answer_profile(dialog, "Save")?;
    // The user's own preset takes the changes without asking for a name.
    assert!(app.settings.profiles.modal.is_none());
    let collection = &app.settings.bundle.as_ref().unwrap().prints;
    assert_eq!(collection.selected()?.name, "High strength");
    let saved = &collection.find("Standard").unwrap().config;
    assert_eq!(saved.int("wall_loops"), Some(7));
    assert_eq!(saved.int("top_shell_layers"), Some(old));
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
    app.install_printer("BBL", "Bambu Lab A1", "0.4")?;
    let mut form = Create::new(app.settings.bundle.as_ref().unwrap())?;
    form.existing = false;
    form.vendor = "Local".into();
    form.model = "Test".into();
    form.bed = Some([205., 210., 215.]);
    let name = form.name()?;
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

#[test]
fn ams_sync_resolves_unsaved_filament_before_mapping() -> Result<()> {
    for answer in ["Cancel", "Discard", "Save"] {
        let temp = tempfile::tempdir()?;
        let mut app = test_app(temp.path())?;
        let mut status = orca_device::MachineStatus::default();
        status.apply(r#"{"print":{"command":"push_status","ams":{"ams":[{"id":"0","tray":[{"id":"0","tray_type":"PLA","tray_color":"FE1122FF"}]}]}}}"#)?;
        let key = "filament_flow_ratio";
        let b = app.settings.bundle.as_mut().unwrap();
        let old = b.filaments.selected()?.config.floats(key).unwrap()[0];
        let new = old + 0.01;
        b.filaments.edited.as_mut().unwrap().config.set(key, Value::Floats(vec![new]))?;
        app.refresh_profiles()?;
        app.open_ams_sync(crate::device::report_trays(&status));
        let dialog = app.settings.profiles.modal.take().expect("expected unsaved filament choice");
        assert!(!app.settings.profiles.tools.active());
        app.answer_profile(dialog, answer)?;
        let b = app.settings.bundle.as_ref().unwrap();
        assert_eq!(
            b.filaments.find("PLA").unwrap().config.floats(key).unwrap()[0],
            if answer == "Save" { new } else { old }
        );
        assert_eq!(b.filaments.selected()?.config.floats(key).unwrap()[0], if answer == "Discard" { old } else { new });
        if answer == "Cancel" {
            assert!(!app.settings.profiles.tools.active());
        } else {
            let page = app.settings.profiles.tools.page.take().unwrap();
            assert!(matches!(page, Page::Sync { .. }));
            page.apply(&mut app)?;
            assert_eq!(app.editor.scene.config.strings("filament_colour").unwrap(), ["#FE1122"]);
        }
    }
    Ok(())
}

#[test]
fn ams_sync_skips_only_preset_identity_differences() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let mut status = orca_device::MachineStatus::default();
    status.apply(r#"{"print":{"command":"push_status","ams":{"ams":[{"id":"0","tray":[{"id":"0","tray_type":"PLA","tray_color":"FE1122FF"}]}]}}}"#)?;
    let b = app.settings.bundle.as_mut().unwrap();
    let key = "filament_settings_id";
    b.filaments.edited.as_mut().unwrap().config.set(key, Value::Strings(vec!["Imported PLA".into()]))?;
    assert_eq!(b.filaments.dirty_options(), [key]);
    app.open_ams_sync(crate::device::report_trays(&status));
    assert!(app.settings.profiles.modal.is_none(), "preset identity alone prompted");
    let page = app.settings.profiles.tools.page.take().unwrap();
    page.apply(&mut app)?;
    assert_eq!(app.editor.scene.config.strings("filament_colour").unwrap(), ["#FE1122"]);
    Ok(())
}

#[test]
fn create_a_printer_from_the_templates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut app = test_app(temp.path())?;
    let resources = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources");
    let mut form = Create::new(app.settings.bundle.as_ref().unwrap())?;
    (form.existing, form.from_template) = (false, true);
    (form.vendor, form.model, form.nozzle) = ("Local".into(), "Cube".into(), 0.2);
    form.templates = Some(Box::new(template::Templates::load(&resources)?));
    let error = form.save(&mut app).unwrap_err().to_string();
    assert_eq!(error, "You need to select at least one filament preset.");
    let templates = form.templates.as_mut().unwrap();
    templates.filaments.insert("Generic PLA template".into());
    templates.processes.insert("process template".into());
    form.save(&mut app)?;

    let b = app.settings.bundle.as_ref().unwrap();
    let printer = "Local Cube 0.2 nozzle";
    assert_eq!(b.printers.selected()?.name, printer);
    let filament = b.filaments.find(&format!("Generic PLA template @{printer}")).unwrap();
    assert_eq!(filament.config.strings("compatible_printers"), Some(&[printer.to_string()][..]));
    assert!(filament.inherits().is_empty() && filament.filament_id.starts_with('P'));
    // The values of `generate_process_presets_data` for a 0.2 mm nozzle.
    let process = &b.prints.find(&format!("process template @{printer}")).unwrap().config;
    assert_eq!(process.float("layer_height"), Some(0.1));
    assert_eq!(process.float("initial_layer_print_height"), Some(0.1));
    for key in ["wall_loops", "top_shell_layers", "bottom_shell_layers"] {
        let expected = match key {
            "wall_loops" => 4,
            "top_shell_layers" => 10,
            _ => 6,
        };
        assert_eq!(process.int(key), Some(expected), "{key}");
    }
    let user = &app.settings.profiles.user;
    assert!(user.join(format!("process/base/process template @{printer}.json")).is_file());
    Ok(())
}
