//! SVG inspection and STL export through the command-line program.

/// The original writes `result.json` on Linux only.
fn check_code(dir: &std::path::Path, status: std::process::ExitStatus, code: i32) {
    assert_eq!(status.code(), Some(if cfg!(windows) { code } else { code & 255 }));
    let report = std::fs::read(dir.join("result.json"));
    if cfg!(target_os = "linux") {
        let report: serde_json::Value = serde_json::from_slice(&report.unwrap()).unwrap();
        assert_eq!(report["return_code"], code);
    } else {
        assert!(report.is_err());
    }
}

/// The log files of Windows have its line ends.
fn read_log(path: &std::path::Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    if cfg!(windows) { text.replace("\r\n", "\n") } else { text }
}

#[test]
fn failed_stl_open() {
    for level in ["1", "0"] {
        let dir = tempfile::tempdir().unwrap();
        // The temporary folder of macOS is behind a link.
        let real = dir.path().canonicalize().unwrap();
        let path = if cfg!(windows) { dir.path() } else { &real };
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
        check_code(path, result.status, 0);
        if level == "1" {
            let target = path.join("stl").join(format!("obj_1_{}.stl", path.join("shape.svg").display()));
            let message = read_log(&log);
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

/// An object beside the bed stays in the project but is not sliced.
#[test]
fn slicing_a_project_skips_objects_beside_the_bed() {
    let dir = tempfile::tempdir().unwrap();
    for (name, left) in [("on.obj", 50), ("off.obj", 300)] {
        write_box(dir.path(), name, left);
    }
    let run = |args: &[&str]| {
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
            .current_dir(dir.path())
            .args(["--arrange", "0"])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    };
    run(&["--export-3mf", "both.3mf", "on.obj", "off.obj"]);
    run(&["--layer-change-gcode", "G92 E0", "--slice", "0", "--outputdir", ".", "both.3mf"]);
    let gcode = std::fs::read_to_string(dir.path().join("plate_1.gcode")).unwrap();
    assert!(gcode.contains("; printing object on.obj"));
    assert!(!gcode.contains("; printing object off.obj"));
}

fn write_box(dir: &std::path::Path, name: &str, left: i32) {
    let mut mesh = String::new();
    for (x, y, z) in [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0), (0, 0, 1), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
        mesh += &format!("v {} {} {}\n", left + x * 10, 50 + y * 10, z * 2);
    }
    for face in
        ["1 3 4", "1 4 2", "5 6 8", "5 8 7", "1 2 6", "1 6 5", "2 4 8", "2 8 6", "4 3 7", "4 7 8", "3 1 5", "3 5 7"]
    {
        mesh += &format!("f {face}\n");
    }
    std::fs::write(dir.join(name), mesh).unwrap();
}

#[test]
fn conflict_log_names_both_objects_and_respects_debug_level() {
    for level in ["1", "0"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        write_box(path, "a.obj", 50);
        write_box(path, "b.obj", 55);
        let result = std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
            .current_dir(path)
            .args([
                "--arrange",
                "0",
                "--layer-change-gcode",
                "G92 E0",
                "--slice",
                "0",
                "--outputdir",
                ".",
                "--logfile",
                "reason.log",
                "--debug",
                level,
                "a.obj",
                "b.obj",
            ])
            .output()
            .unwrap();
        assert!(!result.status.success());
        check_code(path, result.status, -101);
        assert!(!path.join("plate_1.gcode").exists());
        assert!(!path.join("00000.log").exists());
        let log = path.join("reason.log");
        if level == "1" {
            assert_eq!(
                read_log(&log),
                "gcode path conflicts found between b.obj and a.obj\nplate 1: found slicing result conflict!\n"
            );
        } else {
            assert!(!log.exists());
        }
    }
}

#[test]
fn desktop_worker_returns_the_conflict_for_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    write_box(path, "a.obj", 50);
    write_box(path, "b.obj", 55);
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
        .current_dir(path)
        .env("ORCA_GUI_PROGRESS", "1")
        .env("ORCA_GUI_CONFLICTS", "1")
        .args([
            "--arrange",
            "0",
            "--layer-change-gcode",
            "G92 E0",
            "--slice",
            "0",
            "--outputdir",
            ".",
            "a.obj",
            "b.obj",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(path.join("plate_1.gcode").is_file());
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.lines().any(|line| line == r#"ORCA_CONFLICT [1,0.0,["b.obj","a.obj"]]"#), "{stderr}");
}

#[test]
fn rejected_project_reports_post_process_count() {
    let dir = tempfile::tempdir().unwrap();
    write_box(dir.path(), "a.obj", 50);
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_orca-slicer"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&["--post-process", "unusedA;unusedB", "--export-3mf", "test.3mf", "a.obj"]).status.success());
    let result = run(&["--slice", "0", "--outputdir", ".", "test.3mf"]);
    assert!(!result.status.success());
    check_code(dir.path(), result.status, -19);
    assert_eq!(read_log(&dir.path().join("00000.log")), "normative_check: postprocess not supported, array size 2\n");
}
