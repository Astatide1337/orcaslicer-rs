use super::*;
use crate::guide::pages::{card_name, vendor_title};
use serde_json::Value as Json;

fn text(v: &Json) -> String {
    v.as_str().unwrap().to_owned()
}
fn split(v: &Json) -> Vec<String> {
    text(v).split(';').filter(|s| !s.is_empty()).map(String::from).collect()
}
fn guide(profile: &Json, selected: &Json) -> Guide {
    let mut c = Catalogue::default();
    for (m, selected) in profile["model"].as_array().unwrap().iter().zip(selected.as_array().unwrap()) {
        c.models.push(Model {
            vendor: text(&m["vendor"]),
            id: text(&m["model"]),
            name: text(&m["name"]),
            nozzles: split(&m["nozzle_diameter"]),
            materials: split(&m["materials"]),
            cover: PathBuf::new(),
            selected: split(selected),
        });
    }
    for (name, f) in profile["filament"].as_object().unwrap() {
        let f = Filament {
            vendor: text(&f["vendor"]),
            material: text(&f["type"]),
            models: text(&f["models"]),
            selected: f["selected"] == 1,
        };
        c.filaments.insert(name.clone(), f);
    }
    let dir = tempfile::tempdir().unwrap();
    let mut g = Guide::new(Page::Printers, true, dir.path(), dir.path(), &AppConfig::default());
    g.loading = None;
    g.catalogue = c;
    g.open(Page::Printers);
    g
}
fn cards(g: &Guide) -> Json {
    let shown = g.shown();
    let vendor = |group: &[usize]| {
        let models = &g.catalogue.models;
        let vendor = &models[group[0]].vendor;
        let cards: Vec<_> = group
            .iter()
            .map(|i| serde_json::json!([models[*i].id, card_name(vendor, &models[*i].name), g.marked_in(&[*i]) == 1]))
            .collect();
        let count = format!("{} / {}", g.marked_in(group), group.len());
        serde_json::json!([vendor, vendor_title(vendor), count, cards])
    };
    g.groups(&shown).into_iter().map(vendor).collect()
}
fn items(b: &Browser) -> Json {
    let rows: Vec<_> = b.items.iter().map(|i| serde_json::json!([i.name, i.on, b.visible(i)])).collect();
    serde_json::json!([b.count(), rows])
}
/// The same clicks as in the original pages, which `oracle/guide/pages.mjs` runs.
#[test]
fn pages_match_the_reference() {
    let stored = include_str!("../../../../oracle/guide/pages.jsonl");
    let more = std::env::var_os("ORCA_GUIDE_PAGES").map(|path| fs::read_to_string(path).unwrap());
    for (n, line) in more.as_deref().unwrap_or(stored).lines().enumerate() {
        let case: Json = serde_json::from_str(line).unwrap();
        let mut g = guide(&case["profile"], &case["selected"]);
        for step in case["printers"].as_array().unwrap() {
            let (action, shown) = (&step[0], g.shown());
            match action[0].as_str().unwrap() {
                "search" => g.search = text(&action[1]),
                "vendor" => {
                    let groups = g.groups(&shown);
                    let group = groups.iter().find(|i| g.catalogue.models[i[0]].vendor == action[1]).unwrap();
                    g.toggle_vendor(group);
                }
                "model" => {
                    let same = |i: &&usize| g.key(**i) == (text(&action[1]), text(&action[2]));
                    g.toggle(*shown.iter().find(same).unwrap());
                }
                _ => {}
            }
            assert_eq!(cards(&g), step[1], "case {n} {action}");
        }
        let marked: BTreeSet<_> = g.marked.iter().map(|(_, id)| id.as_str()).collect();
        assert_eq!(serde_json::json!(marked), case["models"], "case {n}");
        let any = !marked.is_empty();
        assert_eq!(g.take_printers(), any);

        g.open(Page::Filaments);
        let b = &mut g.browser;
        let columns = [&b.printers, &b.types, &b.vendors].map(|c| c.rows.iter().map(|r| &r.label).collect::<Vec<_>>());
        assert_eq!(serde_json::json!(columns), case["columns"], "case {n}");
        for step in case["filaments"].as_array().unwrap() {
            let action = &step[0];
            let index = |i: usize| action[i].as_u64().unwrap() as usize;
            match action[0].as_str().unwrap() {
                name @ ("toggle" | "column") => {
                    let column = match index(1) {
                        0 => &mut b.printers,
                        1 => &mut b.types,
                        _ => &mut b.vendors,
                    };
                    b.narrowed = true;
                    if name == "toggle" {
                        let row = &mut column.rows[index(2)];
                        row.on = !row.on;
                    } else {
                        let all = !column.all();
                        column.rows.iter_mut().for_each(|r| r.on = all);
                    }
                }
                "text" => {
                    b.filter = text(&action[1]);
                    b.refilter();
                }
                "all" => b.check_visible(action[1] == 1),
                "item" => b.items[index(1)].on ^= true,
                "usual" => b.choose_usual(),
                _ => {}
            }
            assert_eq!(items(b), step[1], "case {n} {action}");
        }
        let chosen = g.take_filaments().then(|| g.browser.chosen());
        assert_eq!(serde_json::json!(chosen), case["chosen"], "case {n}");
    }
}

/// The guide for printers alone does not show the stealth page, and must not change the choice.
#[test]
fn stealth_choice_is_kept() {
    let mut app = AppConfig::default();
    assert!(!stealth(&app));
    for (value, on) in [("true".into(), true), (true.into(), true), ("1".into(), true), ("false".into(), false)] {
        app.settings["app"]["stealth_mode"] = value;
        assert_eq!(stealth(&app), on);
    }
}

#[test]
fn installed_profiles_preserve_saved_state_for_inactive_filament() -> Result<()> {
    let Some(resources) = std::env::var_os("ORCA_PRESET_RESOURCES").map(PathBuf::from) else { return Ok(()) };
    let temp = tempfile::tempdir()?;
    let mut app = App::new(&resources);
    assert!(app.desktop.start(temp.path(), &[])?);
    app.start_profiles()?;
    app.install_printer("BBL", "Bambu Lab A1", "0.4")?;
    app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
    app.editor.scene.config.set("wipe_tower_x", orca_config::Value::Floats(vec![71.25]))?;
    app.editor.scene.config.set("wipe_tower_y", orca_config::Value::Floats(vec![38.5]))?;
    let tower = app.editor.scene.tower_place(0);
    let nozzle = app.editor.scene.config.ints("filament_nozzle_map").unwrap().to_vec();
    app.write_file("save_project_as", &temp.path().join("saved.3mf"))?;
    assert!(!app.dirty());
    let models = installed(&app.desktop.config);
    let original = filaments(&app.desktop.config);
    let mut more = original.clone();
    let b = app.settings.bundle.as_ref().unwrap();
    let extra = b
        .filaments
        .presets
        .values()
        .find(|f| !more.contains(&f.name) && f.compatible_with(b.printers.selected().unwrap()))
        .unwrap();
    more.insert(extra.name.clone());
    let revision = app.editor.revision;
    app.install_choice(&models, &more, false)?;
    assert!(app.editor.revision > revision);
    assert_eq!(app.editor.scene.tower_place(0), tower);
    assert_eq!(app.editor.scene.config.ints("filament_nozzle_map").unwrap(), nozzle);
    assert!(!app.dirty(), "adding an unused filament must leave the saved project clean");
    app.editor.command("add_instance")?;
    app.install_choice(&models, &original, false)?;
    assert!(app.dirty(), "keep model edits when removing an unused filament");
    Ok(())
}

/// A data folder without `system` or from an older release still gets the presets it names.
#[test]
fn vendors_in_use_are_renewed_at_start() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let (source, shipped) = (temp.path().join("source"), temp.path().join("profiles"));
    fs::create_dir_all(source.join("Demo"))?;
    fs::create_dir_all(&shipped)?;
    fs::write(source.join("Demo/process.json"), r#"{"name":"Test","instantiation":"true","wall_loops":"3"}"#)?;
    let index = |version: &str| {
        let list = serde_json::json!([{"name": "Test", "sub_path": "process.json"}]);
        serde_json::json!({"name": "Demo", "version": version, "process_list": list}).to_string()
    };
    fs::write(source.join("Demo.json"), index("2.5.5.1"))?;
    PresetBundle::generate_vendor_cache(&source, "Demo", &shipped)?;
    let mut settings = App::new(temp.path()).settings;
    settings.profiles.data = Some(temp.path().into());
    let mut app = AppConfig::default();
    settings.renew_vendors(temp.path(), &app)?;
    let system = temp.path().join("system");
    assert!(!system.join("Demo.opc").exists(), "no printer of the vendor is chosen");
    app.settings["models"] = serde_json::json!([{"vendor": "Demo", "model": "One", "nozzle_diameter": "0.4"}]);
    settings.renew_vendors(temp.path(), &app)?;
    let current = fs::read(shipped.join("Demo.opc"))?;
    let installed = || fs::read(system.join("Demo.opc")).ok();
    assert_eq!(installed().as_ref(), Some(&current));
    // An older profile would otherwise be read in place of the new one.
    for (version, renewed) in [("2.5.5.0", true), ("2.5.5.2", false)] {
        fs::remove_file(system.join("Demo.opc")).ok();
        fs::create_dir_all(system.join("Demo"))?;
        fs::write(system.join("Demo.json"), index(version))?;
        settings.renew_vendors(temp.path(), &app)?;
        assert_eq!(installed().is_some(), renewed, "{version}");
        assert_eq!(system.join("Demo.json").exists() || system.join("Demo").exists(), !renewed, "{version}");
    }
    fs::remove_file(system.join("Demo.json"))?;
    fs::write(system.join("Demo.opc"), &current[..100])?;
    settings.renew_vendors(temp.path(), &app)?;
    assert_eq!(installed().as_ref(), Some(&current), "a damaged cache is replaced");
    app.settings["models"] = serde_json::json!([]);
    fs::write(system.join("Mine.json"), index("1.0.0.0"))?;
    settings.renew_vendors(temp.path(), &app)?;
    assert_eq!((installed(), system.join("Mine.json").exists()), (None, true), "only vendors of the program go");
    // A vendor that cannot be renewed does not hold up the ones after it.
    fs::write(shipped.join("Broken.json"), "{")?;
    app.settings["models"] = serde_json::json!([
        {"vendor": "Broken", "model": "One", "nozzle_diameter": "0.4"},
        {"vendor": "Demo", "model": "One", "nozzle_diameter": "0.4"},
    ]);
    assert!(settings.renew_vendors(temp.path(), &app).is_err());
    assert_eq!(installed().as_ref(), Some(&current));
    Ok(())
}
