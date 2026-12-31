//! Replays what the original page did: `oracle/gui/dial.mjs`.
use super::*;

fn text(v: &Json) -> String {
    v.as_str().unwrap_or_default().into()
}
fn mode(name: &Json) -> Mode {
    match name.as_str().unwrap() {
        "advanced" => Mode::Advanced,
        "expert" => Mode::Expert,
        "develop" => Mode::Develop,
        _ => Mode::Simple,
    }
}
fn action(v: &Json) -> Action {
    let english = ["title_en", "group_en", "source_en", "full_label_en"].map(|k| text(&v[k]));
    Action {
        id: text(&v["id"]),
        title: text(&v["title"]),
        group: text(&v["group"]),
        source: text(&v["source"]),
        full_label: text(&v["full_label"]),
        plugin: v["kind"] == "plugin",
        mode: mode(&v["mode"]),
        english,
        ..Action::default()
    }
}
fn replay(case: &Json) {
    let actions: Vec<_> = case["actions"].as_array().unwrap().iter().map(action).collect();
    let find = |id: &Json| actions.iter().position(|a| a.id == *id);
    let recent: Vec<_> = case["recent"].as_array().unwrap().iter().filter_map(find).collect();
    let names = Names { plugins: "Plugins", other: "Other" };
    let index = Index::new(&actions, names.plugins);
    let user = mode(&case["user"]);
    for run in case["runs"].as_array().unwrap() {
        let query = run["query"].as_str().unwrap();
        let empty = query.trim().is_empty();
        let rows = if empty { search::grouped(&actions, &recent, &names) } else { index.search(&actions, query) };
        let shown: Vec<_> = rows
            .iter()
            .map(|row| {
                let a = &actions[row.action];
                let (eyebrow, field) = search::eyebrow(a, row, names.plugins);
                let at = |f| row.matched.as_ref().and_then(|m| m.get(&f));
                let visible = at(Field::Title).is_some() || at(field).is_some();
                let hints = row.matched.as_ref().map_or([None, None], |m| search::english_hints(a, m, visible));
                let [crumb, name] = hints.map(|h| {
                    // Nothing to mark is null there.
                    h.map(|(text, ranges)| json!({"text": text, "ranges": Some(ranges).filter(|r| !r.is_empty())}))
                });
                let badge = if a.mode > user { mode_label(a.mode) } else { "" };
                json!([a.id, at(Field::Title), eyebrow, at(field), crumb, name, badge])
            })
            .collect();
        for (shown, expected) in shown.iter().zip(run["rows"].as_array().unwrap()) {
            assert_eq!(shown, expected, "{query:?}");
        }
        assert_eq!(shown.len(), run["rows"].as_array().unwrap().len(), "{query:?} in {}", case["actions"]);
        if empty {
            let headings = (0..rows.len())
                .filter_map(|i| Some((i.to_string(), search::heading(&actions, &rows, i, &names, "Recent")?.into())));
            let headings = Json::Object(headings.collect());
            assert_eq!(if rows.is_empty() { Json::Null } else { headings }, run["sections"]);
        }
        let completion = search::completion(&actions, &rows, query).filter(|_| !empty);
        assert_eq!(json!(completion), run["completion"]["suffix"], "{query:?}");
    }
    let tabs = case["tabs"].as_array().unwrap().iter().filter_map(|t| {
        let [id, title, english] = ["id", "title", "title_en"].map(|k| text(&t[k]));
        let hint = search::tab(&id, &title, &english, case["tab"].as_str().unwrap())?;
        Some(json!([search::tab_title(&id, &title), hint.map(|ranges| json!({"text": english, "ranges": ranges}))]))
    });
    assert_eq!(json!(tabs.collect::<Vec<_>>()), case["matched"]);
    let mut at = (Zone::List, 0);
    for step in case["steps"].as_array().unwrap() {
        let key = match step[0].as_str().unwrap() {
            "ArrowUp" => Step::Up,
            "ArrowDown" => Step::Down,
            "ArrowLeft" => Step::Left,
            _ => Step::Right,
        };
        let count = |k: &str| case[k].as_u64().unwrap() as usize;
        at = search::step(at, key, count("rows"), count("favs"));
        let zone = if at.0 == Zone::List { "list" } else { "fav" };
        assert_eq!(json!([step[0], zone, at.1]), *step);
    }
}
#[test]
fn page_agrees() {
    // ORCA_DIAL_CASES names a larger set made with other seeds.
    let more = std::env::var("ORCA_DIAL_CASES").map(|path| std::fs::read_to_string(path).unwrap());
    let cases = more.unwrap_or_else(|_| include_str!("cases.jsonl").into());
    for case in cases.lines() {
        replay(&serde_json::from_str(case).unwrap());
    }
}
#[test]
fn favourites_are_kept() {
    let mut d = desktop::Desktop::default();
    for i in 0..FAVOURITES {
        assert!(d.set_favourite(&i.to_string(), true));
    }
    assert!(!d.set_favourite("more", true));
    d.swap_favourites("0", "9");
    assert!(d.set_favourite("1", false));
    assert_eq!(d.favourites(), ["9", "2", "3", "4", "5", "6", "7", "8", "0"]);
    d.count_action("9", 5);
    d.count_action("9", 7);
    let dial = Dial::new(vec![Action { id: "9".into(), ..Action::default() }], &mut d, "Plugins");
    assert_eq!((dial.actions[0].count, dial.actions[0].last), (2, 7));
    // Actions that no longer exist leave the favourites.
    assert_eq!(d.favourites(), ["9"]);
}
/// The history is in a section of its own, and must reach the file.
#[test]
fn history_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = desktop::Desktop::default();
    d.start(dir.path(), &[]).unwrap();
    d.set_favourite("a", true);
    d.save().unwrap();
    let mut other = desktop::Desktop::default();
    other.start(dir.path(), &[]).unwrap();
    assert_eq!(other.favourites(), ["a"]);
}
#[test]
fn actions_name_known_things() {
    let commands: Vec<_> = commands::catalogue().collect();
    assert_eq!(commands.len(), 101);
    for line in include_str!("settings.tsv").lines() {
        let key = line.split('\t').nth(1).unwrap();
        assert!(PRINT_CONFIG.get(key).is_some(), "{key}");
    }
}
/// Bundled models join the open project, also the two that are project files.
#[test]
fn bundled_projects_are_added_as_models() {
    // Two small stand-ins: the repository does not hold the original's models.
    let folder = tempfile::tempdir().unwrap();
    let mut source = App::new(folder.path());
    let cube = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s3913_29/20mm_cube.obj");
    source.editor.load(&cube).unwrap();
    let models = folder.path().join("handy_models");
    std::fs::create_dir(&models).unwrap();
    for name in ["OrcaBadge.3mf", "OrcaSliced.3mf"] {
        std::fs::write(models.join(name), source.editor.scene.project_bytes(true).unwrap()).unwrap();
    }
    for name in ["OrcaCube_v2.drc", "OrcaPlug_v2.drc"] {
        mesh_export::write_one(&source.editor.scene.model, &models.join(name), 0).unwrap();
    }
    let mut app = App::new(folder.path());
    let ctx = Context::default();
    app.command("add_handy_orca_badge", "", &ctx);
    let badge = app.editor.scene.model.objects.len();
    assert!(badge > 0 && app.files.project.is_none(), "{}", app.message);
    app.command("add_handy_orcasliced_combo", "", &ctx);
    assert!(app.editor.scene.model.objects.len() >= badge + 3, "{}", app.message);
    // One instance stays, and plates can be added from the preview.
    app.editor.scene.selected = [0].into();
    app.command("obj_instances_down", "", &ctx);
    assert_eq!(app.editor.scene.model.objects[0].instances.len(), 1);
    app.preview.active = true;
    assert_eq!(app.command("plate_add", "", &ctx), None);
    assert_eq!(app.editor.scene.plates.plates.len(), 2);
}

#[test]
fn string_hell_suggestion_depends_on_top_walls_and_threshold() {
    use orca_config::{Value, option::FloatOrPercent};
    let root = tempfile::tempdir().unwrap();
    let models = root.path().join("handy_models");
    std::fs::create_dir(&models).unwrap();
    let mut source = App::new(root.path());
    source
        .editor
        .load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/export/cases/s3913_29/20mm_cube.obj"))
        .unwrap();
    for name in ["Orca_stringhell.drc", "3DBenchy.drc"] {
        mesh_export::write_one(&source.editor.scene.model, &models.join(name), 0).unwrap();
    }
    for (one, width, percent, expected) in
        [(true, 200., true, true), (true, 1., false, true), (true, 0., true, false), (false, 200., true, false)]
    {
        let mut app = App::new(root.path());
        let c = &mut app.editor.scene.config;
        c.set("only_one_wall_top", Value::Bool(one)).unwrap();
        c.set("min_width_top_surface", Value::FloatOrPercent(FloatOrPercent::new(width, percent))).unwrap();
        let ctx = Context::default();
        app.command("add_handy_3dbenchy", "", &ctx);
        assert!(app.settings.string_hell.is_none());
        app.command("add_handy_orca_string_hell", "", &ctx);
        assert_eq!(app.editor.scene.model.objects.len(), 2, "{}", app.message);
        assert_eq!(app.settings.string_hell.is_some(), expected);
        let revision = app.editor.revision;
        app.answer_string_hell(false);
        assert_eq!(app.editor.revision, revision);
        assert_eq!(
            app.editor.scene.config.get("min_width_top_surface").unwrap().serialize().unwrap(),
            if percent { format!("{width}%") } else { width.to_string() }
        );
        app.command("add_handy_orca_string_hell", "", &ctx);
        app.answer_string_hell(true);
        if expected {
            assert_eq!(app.editor.scene.config.get("min_width_top_surface").unwrap().serialize().unwrap(), "0");
        }
    }
}

#[test]
fn standalone_emboss_commands_open_without_a_selection() {
    let root = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = App::new(root.path());
    assert_eq!(app.command("add_primitive_text", "", &ctx), None);
    assert!(app.prepare.operation.is_some());
    assert!(app.editor.scene.model.objects.is_empty());

    // The original asks for the drawing first, and makes nothing when the question is given up.
    let mut app = App::new(root.path());
    app.emboss_fonts.chosen_drawing = Some(|| None);
    assert_eq!(app.command("add_primitive_svg", "", &ctx), None);
    assert!(app.prepare.operation.is_none());
    assert!(app.editor.scene.model.objects.is_empty());
    app.emboss_fonts.chosen_drawing = Some(|| Some("../../oracle/gui/square.svg".into()));
    assert_eq!(app.command("add_primitive_svg", "", &ctx), None);
    assert!(app.prepare.operation.is_some());
    assert_eq!(app.editor.scene.model.objects.len(), 1);
}

#[test]
fn install_plugin_opens_hub_without_selecting_a_local_package() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let actions = app.dial_actions();
    assert!(actions.iter().any(|a| a.id == "orca_command:install_local_plugin:orca"));
    let action = actions
        .iter()
        .find(|a| a.id == "orca_command:install_plugin:orca")
        .expect("Install Plugin missing from Speed Dial");
    let ctx = Context::default();
    let output = ctx.run(Default::default(), |ctx| app.run_action(action, "", ctx));
    let urls = output
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            OutputCommand::OpenUrl(url) => Some(url.url.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(urls, ["https://cloud.orcaslicer.com/app/plugins/plugin-hub"]);
}
