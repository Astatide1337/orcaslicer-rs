//! SVG inspection and STL export through the command-line program.
#[test]
fn failed_stl_open() {
    for level in ["1", "0"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        std::fs::write(path.join("shape.svg"), include_bytes!("../../project/examples/fixtures/rect.svg")).unwrap();
        let log = path.join(format!("debug-{level}.log"));
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
            .current_dir(path)
            .args(["--arrange", "0", "--export-stl", "--debug", level, "--logfile"])
            .arg(&log)
            .arg("--outputdir")
            .arg(path)
            .arg("shape.svg")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path.join("result.json")).unwrap()).unwrap();
        assert_eq!(report["return_code"], 0);
        if level == "1" {
            let target = path.join("stl").join(format!("obj_1_{}.stl", path.join("shape.svg").display()));
            let message = std::fs::read_to_string(log).unwrap();
            assert_eq!(message, format!("its_write_stl_binary: Couldn't open {} for writing\n", target.display()));
        } else {
            assert!(!log.exists());
        }
    }
}

#[test]
fn svg_info_keeps_volume_before_centering() {
    let dir = tempfile::tempdir().unwrap();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="200mm" viewBox="0 0 200 200"><path d="M0 0h97v43H0Z M4 6v31h89v-31Z"/></svg>"#;
    std::fs::write(dir.path().join("compound.svg"), svg).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
        .current_dir(dir.path())
        .args(["--arrange", "0", "--info", "compound.svg"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let output = String::from_utf8(result.stdout).unwrap();
    assert_eq!(output.lines().last(), Some("volume = 14119.964844"));
}
