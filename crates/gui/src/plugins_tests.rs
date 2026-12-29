// Expected values from tests/slic3rutils/test_plugin_{install,sort,status,config,json_depth,lifecycle}.cpp.
use super::*;

const FIXTURE: &str = include_str!("../../../oracle/plugins/fixture.py");

fn script(root: &Path, filename: &str, source: &str) -> PathBuf {
    let path = root.join(filename);
    fs::write(&path, source).unwrap();
    path
}

#[test]
fn reference_install_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut plugins = Plugins::default();
    let source = script(root, "nameless.py", "print('no metadata here')\n");
    assert!(install(root, &source, false, &mut plugins).unwrap_err().contains("PEP 723"));
    assert!(!root.join("nameless").exists());
    let source = script(
        root,
        "good.py",
        concat!(
            "# /// script\n# requires-python = \">=3.12\"\n#\n# [tool.orcaslicer.plugin]\n",
            "# name = \"Test Plugin\"\n# type = \"script\"\n# ///\nprint('ok')\n"
        ),
    );
    let installed = install(root, &source, false, &mut plugins).unwrap();
    assert_eq!(inspect(&installed).unwrap()["name"], "Test Plugin");
    assert_eq!(state(&installed).unwrap()["enabled"], false);
    for array in [
        "[\"numpy>=1.20,<2\", 'pillow']\n",
        "[\n#   \"numpy>=1.20,<2\",\n#   \"pillow\",\n# ]\n",
        "[\n#   \"numpy>=1.20,<2\", \"pillow\",\n# ]\n",
        "[\"numpy>=1.20,<2\",\n#   \"pillow\",\n# ]\n",
        "[  # runtime, pinned\n#   \"numpy>=1.20,<2\",  # below 2, for now\n#   'pillow']\n",
    ] {
        let p = script(
            root,
            "deps.py",
            &format!(
                "# /// script\n# dependencies = {array}#\n# [tool.orcaslicer.plugin]\n# name = \"Deps\"\n# ///\nprint('ok')\n"
            ),
        );
        let data = inspect(&p).unwrap();
        assert_eq!(data["dependencies"], json!(["numpy>=1.20,<2", "pillow"]));
        assert_eq!(data["name"], "Deps");
    }
}

fn wheel(path: &Path, extra: &[(&str, &str)], link: bool) {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in [
        ("echo.py", "# never imported during installation\n"),
        ("echo-1.dist-info/METADATA", "Name: echo\nVersion: 1\n"),
        ("echo-1.dist-info/WHEEL", "Wheel-Version: 1.0\nTag: py3-none-any\n"),
        ("echo-1.dist-info/RECORD", "echo.py,,\n"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    {
        zip.start_file(name, options).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    if link {
        zip.add_symlink("link", "echo.py", options).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn install_refuses_unsafe_members_without_publishing_the_stage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut plugins = Plugins::default();
    let root = tmp.path();
    let source = root.join("echo-1-py3-none-any.whl");
    for name in ["../outside.py", "/absolute.py", "C:/outside.py", r"folder\entry.py", "folder/./entry.py"] {
        wheel(&source, &[(name, "")], false);
        assert!(install(root, &source, false, &mut plugins).unwrap_err().contains("member path"));
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }
    wheel(&source, &[], true);
    assert!(install(root, &source, false, &mut plugins).unwrap_err().contains("links"));
    wheel(&source, &[], false);
    assert!(install(root, &source, false, &mut plugins).is_ok());
}

#[test]
fn reference_install_state_and_lifecycle() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = script(root, "Test Package.py", FIXTURE);
    let mut plugins = Plugins::default();
    let path = install(root, &source, false, &mut plugins).unwrap();
    plugins.refresh(root).unwrap();
    assert_eq!(plugins.rows[&path].field("version"), "1");
    assert!(!path.with_file_name("loaded").exists());
    plugins.activate(&path, false).unwrap();
    assert!(path.with_file_name("loaded").exists());
    assert_eq!(state(&path).unwrap()["enabled"], true);
    let package = plugins.packages.get_mut(&path).unwrap();
    package.set_capability(&path, "Echo", false).unwrap();
    assert_eq!(state(&path).unwrap()["capabilities"], json!([{"Echo":false}, {"Mark":true}]));
    assert!(package.execute("Echo", json!({})).is_err());
    plugins.activate(&path, true).unwrap();
    let package = plugins.packages.get_mut(&path).unwrap();
    assert!(package.execute("Echo", json!({})).is_err());
    package.set_capability(&path, "Echo", true).unwrap();
    assert!(package.execute("Echo", json!({})).is_ok());

    let invalid = script(root, "Invalid.py", &format!("{FIXTURE}\nraise RuntimeError('import failed')"));
    let invalid = install(root, &invalid, false, &mut plugins).unwrap();
    let err = plugins.activate(&invalid, false).unwrap_err();
    assert!(err.contains("import failed"));
    assert_eq!(state(&invalid).unwrap()["enabled"], false);
    let state_file = state_path(&invalid);
    fs::write(&state_file, "{").unwrap();
    assert!(write_enabled(&invalid, true).is_err());
    assert_eq!(fs::read_to_string(&state_file).unwrap(), "{");
    fs::remove_file(&state_file).unwrap();
    fs::create_dir(&state_file).unwrap();
    assert!(write_enabled(&invalid, true).is_err());
    assert!(state_file.is_dir());

    let replacement = FIXTURE.replace("version = \"1\"", "version = \"1.1.0\"");
    fs::write(&source, replacement).unwrap();
    let path = install(root, &source, true, &mut plugins).unwrap();
    assert!(!plugins.packages.contains_key(&path));
    assert!(!path.with_file_name("loaded").exists());
    assert_eq!(Row::scan(&path).field("version"), "1.1.0");
}

#[cfg(unix)]
#[test]
fn symlinked_sidecar_and_package_are_left_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = script(root, "Test Package.py", FIXTURE);
    let mut plugins = Plugins::default();
    let path = install(root, &source, false, &mut plugins).unwrap();
    let outside = root.join("outside");
    fs::write(&outside, "{").unwrap();
    let state = state_path(&path);
    fs::remove_file(&state).unwrap();
    std::os::unix::fs::symlink(&outside, &state).unwrap();
    assert!(write_enabled(&path, true).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "{");
    assert!(state.is_symlink());
    let fake = root.join("Alias.py");
    std::os::unix::fs::symlink(source, &fake).unwrap();
    assert!(install(root, &fake, false, &mut plugins).is_err());
}

#[test]
fn reference_sort_and_status() {
    use Status::*;
    assert_eq!(Status::resolve(false, true, true), RuntimeError);
    assert_eq!(Status::resolve(false, true, false), Error);
    assert_eq!(Status::resolve(true, true, true), Loading);
    assert_eq!(Status::resolve(false, false, true), Activated);
    assert_eq!(Status::resolve(false, false, false), Inactive);
    for (a, b, order) in [
        ("item2", "item10", Ordering::Less),
        ("item10", "item2", Ordering::Greater),
        ("2", "10", Ordering::Less),
        ("Camera", "camera", Ordering::Equal),
        ("app", "apple", Ordering::Less),
        ("apple", "app", Ordering::Greater),
        ("1", "01", Ordering::Less),
        ("01", "1", Ordering::Greater),
        ("plugin", "plugin", Ordering::Equal),
        ("", "", Ordering::Equal),
        ("", "a", Ordering::Less),
    ] {
        assert_eq!(natural(a, b), order);
    }
    let sorted = |input: &[(&str, &str, Status, &str)], sort: Sort, descending| {
        let mut rows: Vec<_> = input
            .iter()
            .map(|(key, name, status, version)| {
                (
                    Row {
                        name: (*name).into(),
                        key: (*key).into(),
                        info: json!({"version":version,"type":"script"}),
                        error: None,
                        permissions: Value::Null,
                    },
                    *status,
                )
            })
            .collect();
        rows.sort_by(|(a, s), (b, t)| sort.compare((a, *s), (b, *t), descending));
        rows.into_iter().map(|(row, _)| row.key).collect::<Vec<_>>()
    };
    let status = [
        ("local_inactive", "Local Inactive", Inactive, ""),
        ("mine_error", "Mine Error", Error, ""),
        ("mine_activated", "Mine Activated", Activated, ""),
        ("local_activated", "Local Activated", Activated, ""),
        ("subscribed_loading", "Subscribed Loading", Loading, ""),
    ];
    assert_eq!(
        sorted(&status, Sort::Status, false),
        ["local_activated", "mine_activated", "mine_error", "local_inactive", "subscribed_loading"]
    );
    assert_eq!(
        sorted(&status, Sort::Status, true),
        ["subscribed_loading", "local_inactive", "mine_error", "local_activated", "mine_activated"]
    );
    let versions = [
        ("v_1_2_0", "B", Activated, "1.2.0"),
        ("v_1_10_0", "A", Activated, "1.10.0"),
        ("v_0_9_3", "C", Activated, "0.9.3"),
    ];
    assert_eq!(sorted(&versions, Sort::Version, false), ["v_0_9_3", "v_1_2_0", "v_1_10_0"]);
    assert_eq!(sorted(&versions, Sort::Version, true), ["v_1_10_0", "v_1_2_0", "v_0_9_3"]);
    let names = [
        ("rig10", "Rig 10", Activated, ""),
        ("ada_lower", "ada", Activated, ""),
        ("rig2", "Rig 2", Activated, ""),
        ("ada_upper", "Ada", Activated, ""),
    ];
    assert_eq!(sorted(&names, Sort::Name, false), ["ada_lower", "ada_upper", "rig2", "rig10"]);
    assert_eq!(sorted(&names, Sort::Name, true), ["rig10", "rig2", "ada_lower", "ada_upper"]);
    let baseline =
        [("z_mine", "Zebra", Activated, ""), ("a_local", "Apple", Activated, ""), ("m_sub", "Mango", Error, "")];
    assert_eq!(sorted(&baseline, Sort::None, false), ["a_local", "m_sub", "z_mine"]);
    assert_eq!(sorted(&baseline, Sort::None, true), ["a_local", "m_sub", "z_mine"]);
}

fn get(package: &mut Package, name: &str) -> Value {
    package.worker.call(json!({"op":"get_config","name":name})).unwrap()
}

fn save(package: &mut Package, name: &str, config: Value) -> Value {
    package.worker.call(json!({"op":"save_config","name":name,"config":config})).unwrap()
}

#[test]
fn reference_capability_config() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let config = root.join("config.json");
    let mut plugins = Plugins::default();
    let fixture = FIXTURE.replace("'Echo'", "'cap_a'").replace("'Mark'", "'cap_b'");
    let a = script(root, "plugin_a.py", &fixture);
    let b = script(root, "plugin_b.py", &fixture);
    let a = install(root, &a, false, &mut plugins).unwrap();
    let b = install(root, &b, false, &mut plugins).unwrap();
    let mut p = Package::load(&a).unwrap();
    let mut q = Package::load(&b).unwrap();
    assert_eq!(get(&mut p, "cap_a"), json!({}));
    assert!(!config.exists());
    assert_eq!(save(&mut p, "cap_a", json!({"speed":5})), json!({"speed":5}));
    let document: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(
        document,
        json!({"config":[{"plugin_key":"plugin_a","capability":"cap_a","capability_type":"script","cap_config":{"speed":5},"plugin_version":"1"}]})
    );
    assert_eq!(get(&mut Package::load(&a).unwrap(), "cap_a"), json!({"speed":5}));

    save(&mut p, "cap_a", json!({"value":1}));
    save(&mut p, "cap_b", json!({"value":2}));
    save(&mut q, "cap_a", json!({"value":3}));
    save(&mut p, "cap_a", json!({"value":99}));
    assert_eq!(get(&mut p, "cap_a"), json!({"value":99}));
    assert_eq!(get(&mut p, "cap_b"), json!({"value":2}));
    assert_eq!(get(&mut q, "cap_a"), json!({"value":3}));
    let nested = json!({"nested":{"deep":[1,2,3]},"flag":false,"name":"x"});
    save(&mut p, "cap_a", nested.clone());
    assert_eq!(get(&mut p, "cap_a"), nested);

    for malformed in ["this is not json {{{", r#"{"config":{"not":"an array"}}"#] {
        fs::write(&config, malformed).unwrap();
        assert_eq!(get(&mut p, "cap_a"), json!({}));
        assert_eq!(fs::read_to_string(&config).unwrap(), malformed);
    }
    fs::write(&config, r#"{"config":[{"cap_config":{"orphan":true}},{"plugin_key":"plugin_a","capability":"cap_a","capability_type":"script","plugin_version":"1.0.0","cap_config":{"kept":true}}]}"#).unwrap();
    assert_eq!(get(&mut p, "cap_a"), json!({"kept":true}));
    fs::write(&config, r#"{"config":[{"plugin_key":"plugin_a","capability":"cap_a","capability_type":"script","plugin_version":"1.0.0"}]}"#).unwrap();
    assert_eq!(get(&mut p, "cap_a"), json!({}));
    fs::write(&config, r#"{"config":[{"plugin_key":"plugin_a","capability":"cap_a","plugin_version":"1.0.0","cap_config":{"old":true}}]}"#).unwrap();
    assert_eq!(get(&mut p, "cap_a"), json!({"old":true}));
    save(&mut p, "cap_a", json!({"migrated":true}));
    let value: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(value["config"].as_array().unwrap().len(), 1);
    assert_eq!(value["config"][0]["capability_type"], "script");
    assert_eq!(value["config"][0]["cap_config"], json!({"migrated":true}));
    save(&mut p, "cap_a", json!({"token":"keep me"}));
    drop(p);
    fs::remove_dir_all(a.parent().unwrap()).unwrap();
    let a = script(root, "plugin_a.py", &fixture);
    let a = install(root, &a, false, &mut plugins).unwrap();
    assert_eq!(get(&mut Package::load(&a).unwrap(), "cap_a"), json!({"token":"keep me"}));
}

#[test]
fn reference_json_conversion_depth() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let fixture = FIXTURE
        .replace(
            "    def execute(self):",
            concat!(
                "    def get_default_config(self):\n",
                "        import json\n",
                "        return json.dumps(",
                "self.test_value)\n",
                "    def execute(self):",
            ),
        )
        .replace(
            "        self.name = ''",
            concat!(
                "        self.name = ''\n",
                "        self.test_value = 0\n",
                "        for _ in range(300): self.test_value = [self.test_value]",
            ),
        );
    let source = script(root, "Depth.py", &fixture);
    let path = install(root, &source, false, &mut Plugins::default()).unwrap();
    let mut package = Package::load(&path).unwrap();
    assert!(
        package
            .worker
            .call(json!({"op":"restore_config","name":"Echo"}))
            .unwrap_err()
            .contains("maximum nesting depth")
    );
    assert!(!root.join("config.json").exists());
    assert_eq!(save(&mut package, "Echo", json!({"a":1,"b":["x",2]})), json!({"a":1,"b":["x",2]}));
}

#[test]
fn reference_sidecar_permissions_and_recovery() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = script(root, "Test Package.py", FIXTURE);
    let mut plugins = Plugins::default();
    let path = install(root, &source, false, &mut plugins).unwrap();
    fs::remove_file(state_path(&path)).unwrap();
    assert_eq!(state(&path).unwrap(), json!({}));
    write_enabled(&path, false).unwrap();
    assert_eq!(state(&path).unwrap()["plugin_name"], "Test Package");
    assert_eq!(state(&path).unwrap()["installed_version"], "1");
    assert_eq!(state(&path).unwrap()["enabled"], false);
    for (grant, expected) in [
        (json!(true), true),
        (json!(false), false),
        (json!("thread"), true),
        (json!("other"), true),
        (json!(""), false),
        (json!(["thread"]), true),
        (json!(["other"]), true),
        (json!([1]), true),
        (json!([true]), true),
        (json!(["thread", 1]), true),
        (json!([]), false),
        (json!(0), false),
        (json!(1), false),
        (json!({"thread":true}), false),
        (Value::Null, false),
    ] {
        let before = json!({"permissions":{"threading":grant,"fs_read":["/kept/read"]}}).to_string();
        fs::write(state_path(&path), &before).unwrap();
        let permissions = &state(&path).unwrap()["permissions"];
        assert_eq!(legacy_threading(&permissions["threading"]), expected);
        assert!(!full_access(&permissions["full_access"]));
        assert_eq!(fs::read_to_string(state_path(&path)).unwrap(), before);
        write_enabled(&path, false).unwrap();
        assert_eq!(
            state(&path).unwrap()["permissions"],
            json!({"threading":expected,"full_access":false,"fs_read":["/kept/read"]})
        );
    }
    for (grant, expected) in [
        (json!(true), true),
        (json!(false), false),
        (json!("true"), false),
        (json!(1), false),
        (json!(["yes"]), false),
        (Value::Null, false),
    ] {
        let before = json!({"permissions":{"full_access":grant,"threading":true}});
        fs::write(state_path(&path), before.to_string()).unwrap();
        assert_eq!(full_access(&state(&path).unwrap()["permissions"]["full_access"]), expected);
        write_enabled(&path, false).unwrap();
        assert_eq!(state(&path).unwrap()["permissions"], json!({"full_access":expected,"threading":true}));
    }
    let source = script(root, "Invalid.py", &format!("{FIXTURE}\nraise RuntimeError('registration failed')"));
    let failed = install(root, &source, false, &mut plugins).unwrap();
    let saved = json!({"enabled":true,"permissions":{"fs_read":["/kept/read"]},"capabilities":[{"Echo":false}]});
    fs::write(state_path(&failed), saved.to_string()).unwrap();
    assert!(plugins.activate(&failed, false).is_err());
    let data = state(&failed).unwrap();
    assert_eq!(data["enabled"], false);
    assert_eq!(data["permissions"]["fs_read"], json!(["/kept/read"]));
    assert_eq!(data["capabilities"], json!([{"Echo":false}]));
    let malformed = "{ \"permissions\": { \"fs_read\": [\"/granted\"";
    fs::write(state_path(&failed), malformed).unwrap();
    assert!(plugins.activate(&failed, false).is_err());
    assert_eq!(fs::read_to_string(state_path(&failed).with_extension("json.corrupt")).unwrap(), malformed);
    assert_eq!(state(&failed).unwrap()["enabled"], false);
    assert!(state(&failed).unwrap()["permissions"]["fs_read"].is_null());
}

#[test]
fn catalog_reports_duplicate_keys_and_local_reference_states() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = script(root, "Test Package.py", FIXTURE);
    let mut plugins = Plugins::default();
    let path = install(root, &source, false, &mut plugins).unwrap();
    plugins.refresh(root).unwrap();
    assert_eq!(plugins.local_reference("missing", "Echo"), LocalReference::Missing);
    assert_eq!(plugins.local_reference("Test_Package", "Echo"), LocalReference::Inactive);
    fs::create_dir(root.join("Alias")).unwrap();
    let alias = script(&root.join("Alias"), "Test Package.py", FIXTURE);
    plugins.refresh(root).unwrap();
    assert!(plugins.rows[&path].error.as_deref().unwrap().contains("Duplicate plug-in key"));
    assert!(plugins.activate(&path, false).is_err());
    fs::remove_file(alias).unwrap();
    plugins.refresh(root).unwrap();
    plugins.activate(&path, false).unwrap();
    assert_eq!(plugins.local_reference("Test_Package", "Unknown"), LocalReference::Broken);
    assert_eq!(plugins.local_reference("Test_Package", "Echo"), LocalReference::Active);
    plugins.packages.get_mut(&path).unwrap().set_capability(&path, "Echo", false).unwrap();
    assert_eq!(plugins.local_reference("Test_Package", "Echo"), LocalReference::Inactive);
}
