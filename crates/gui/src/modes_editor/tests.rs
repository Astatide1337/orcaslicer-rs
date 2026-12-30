use super::*;

fn config(columns: i32, gantries: i32, names: &[&str], tools: &[&str]) -> DynamicConfig {
    let mut c = DynamicConfig::default();
    let list = |v: &[&str]| Value::Strings(v.iter().map(|s| (*s).into()).collect());
    c.insert("imex_tools_per_gantry", Value::Int(columns));
    c.insert("imex_gantry_count", Value::Int(gantries));
    c.insert("imex_mode_names", list(names));
    c.insert("imex_mode_active_tools", list(tools));
    c.insert("imex_mode_gcodes", list(&["", "MODE 1"]));
    c
}
#[test]
fn primary_leads_and_missing_parts_are_filled() {
    let c = config(2, 1, &["copy", "primary", "", ""], &["0:P, 1:C", "1"]);
    let rows = rows(&c);
    assert_eq!(rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["primary", "copy", "Mode 2", "Mode 3"]);
    // A number alone means the primary head.
    assert_eq!(imex::format(&rows[0].roles), "1:P");
    assert_eq!((rows[0].gcode.as_str(), rows[1].gcode.as_str()), ("MODE 1", ""));
    assert_eq!(imex::format(&rows[1].roles), "0:P,1:C");
    assert_eq!(imex::format(&rows[2].roles), "0:P");
}
#[test]
fn heads_follow_the_corner_of_the_first_tool() {
    let heads = |layout| Grid { columns: 2, rows: 2, layout }.heads().collect::<Vec<_>>();
    assert_eq!(heads(0), [[2, 3], [0, 1]]);
    assert_eq!(heads(1), [[3, 2], [1, 0]]);
    assert_eq!(heads(2), [[0, 1], [2, 3]]);
    assert_eq!(heads(3), [[1, 0], [3, 2]]);
}
#[test]
fn a_head_steps_through_the_roles_it_may_have() {
    let grid = Grid { columns: 2, rows: 2, layout: 0 };
    let cycle = |head| {
        let mut roles = BTreeMap::from([(0, Role::Primary)]);
        let mut seen = String::new();
        while let Some(role) = grid.next(&roles, head) {
            seen.push(role.letter());
            roles.insert(head, role);
        }
        seen
    };
    assert_eq!(cycle(1), "CMS"); // on the primary's gantry
    assert_eq!(cycle(2), "CM");
    let single = Grid { columns: 2, rows: 1, layout: 0 };
    assert_eq!(single.next(&BTreeMap::from([(0, Role::Primary), (1, Role::Mirror)]), 1), None);
}
#[test]
fn names_stay_unique() {
    let c = config(2, 1, &["primary", "copy", "copy 2"], &["0:P", "0:P,1:C", "0:P,1:M"]);
    let grid = Grid::new(&c);
    let mut rows = rows(&c);
    assert_eq!(suggestions(&rows, 2, grid), ["mirror"]);
    assert_eq!(suggestions(&rows, 1, grid), ["copy", "mirror"]);
    change(&mut rows, &c, grid, Action::Name(1, "copy 2".into()));
    assert_eq!(rows[1].name, "copy 3");
    change(&mut rows, &c, grid, Action::Name(1, "PRIMARY".into()));
    assert_eq!(rows[1].name, "Mode 2");
    change(&mut rows, &c, grid, Action::Add);
    assert_eq!(rows[3].name, "Mode 3");
    assert_eq!(differs(&rows, &c, 1), Some(true));
    assert_eq!(differs(&rows, &c, 3), None);
    change(&mut rows, &c, grid, Action::Reset(1));
    assert_eq!(differs(&rows, &c, 1), Some(false));
    assert_eq!(change(&mut rows, &c, grid, Action::Remove(2)), ["copy 2"]);
}
#[test]
fn removing_a_renamed_mode_returns_its_plates_to_primary() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = App::new(temp.path());
    app.editor.scene.config = config(2, 1, &["primary", "copy"], &["0:P", "0:P,1:C"]);
    app.editor.scene.plates.plates[0].config.insert("imex_parallel_mode", Value::String("copy".into()));
    app.change_modes(Action::Name(1, "both".into()));
    assert_eq!(imex::choices(&app.editor.scene.config), ["primary", "both"]);
    assert_eq!(app.editor.scene.plates.plates[0].config.string("imex_parallel_mode"), Some("copy"));
    app.change_modes(Action::Remove(1));
    assert_eq!(app.editor.scene.plates.plates[0].config.string("imex_parallel_mode"), None);
    assert_eq!(app.message, "");
}

#[test]
fn opening_the_browser_does_not_rewrite_a_legacy_mode_table() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = App::new(temp.path());
    app.editor.scene.config = config(2, 1, &["copy", "mirror"], &["0:P,1:C", "0:P,1:M"]);
    let before = app.editor.scene.config.clone();
    let revision = app.editor.revision;
    app.change_modes(Action::Code(2));
    let (change, editor) = app.settings.code.take().unwrap();
    assert_eq!(editor.text, "MODE 1");
    assert!(app.editor.scene.config.diff(&before).is_empty(), "opening must not change the table");
    assert_eq!(app.editor.revision, revision);
    app.apply_field(change, crate::widgets::Edit::Text("M605 S3\n; mirror".into()));
    assert_eq!(app.editor.scene.config.strings("imex_mode_names").unwrap(), ["primary", "copy", "mirror"]);
    assert_eq!(app.editor.scene.config.strings("imex_mode_gcodes").unwrap(), ["", "", "M605 S3\n; mirror"]);
}

#[test]
fn accepting_unchanged_mode_code_keeps_the_slice_revision() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = App::new(temp.path());
    app.editor.scene.config = config(2, 1, &["primary", "copy"], &["0:P", "0:P,1:C"]);
    let revision = app.editor.revision;
    app.change_modes(Action::Code(1));
    let (change, editor) = app.settings.code.take().unwrap();
    app.apply_field(change, crate::widgets::Edit::Text(editor.text));
    assert_eq!(app.editor.revision, revision);
}
