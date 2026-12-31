//! File dialogs of the system. No user input passes through a shell.
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::{io::ErrorKind, process::Command};
pub fn open() -> Result<Vec<PathBuf>, String> {
    choose(
        None,
        "*.3mf *.3MF *.stl *.STL *.oltp *.OLTP *.obj *.OBJ *.step *.STEP *.stp *.STP *.svg *.SVG *.amf *.AMF *.xml *.XML *.gltf *.GLTF *.glb *.GLB *.fbx *.FBX *.drc *.DRC *.zip *.ZIP *.gcode *.GCODE",
        true,
    )
}
pub fn save(name: &str, ext: &str) -> Result<Option<PathBuf>, String> {
    let initial = std::env::current_dir().map_err(|e| e.to_string())?.join(name);
    let Some(mut path) = choose(Some((&initial.to_string_lossy(), ext)), "", false)?.pop() else { return Ok(None) };
    if path.extension().is_none() {
        path.set_extension(ext);
        // The native overwrite confirmation was for the unextended path.
        if path.exists() {
            return Err(format!("{} exists. Select it explicitly to overwrite.", path.display()));
        }
    }
    Ok(Some(path))
}
pub fn pick(filter: &str) -> Result<Option<PathBuf>, String> {
    Ok(choose(None, filter, false)?.pop())
}
pub fn pick_many(filter: &str) -> Result<Vec<PathBuf>, String> {
    choose(None, filter, true)
}
#[cfg(target_os = "linux")]
pub fn folder() -> Result<Option<PathBuf>, String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut helpers: [(&str, &[&str]); 2] =
        [("kdialog", &["--getexistingdirectory", "."]), ("zenity", &["--file-selection", "--directory"])];
    if desktop.contains("GNOME") {
        helpers.reverse();
    }
    for (helper, args) in helpers {
        let mut cmd = Command::new(helper);
        cmd.args(args);
        if let Some(paths) = run(cmd, helper, false)? {
            return Ok(paths.into_iter().next());
        }
    }
    Err(MISSING.into())
}
#[cfg(target_os = "linux")]
const MISSING: &str = "Install KDialog or Zenity to choose a file.";
#[cfg(target_os = "linux")]
/// The chosen paths, or none if this helper is not installed.
fn run(mut cmd: Command, helper: &str, multiple: bool) -> Result<Option<Vec<PathBuf>>, String> {
    let output = match cmd.output() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
        Ok(o) => o,
    };
    if output.status.code() == Some(1) {
        return Ok(Some(vec![]));
    }
    if !output.status.success() {
        return Err(format!("{helper}: {}", String::from_utf8_lossy(&output.stderr)));
    }
    let mut bytes = output.stdout;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    bytes
        .split(|b| *b == b'\n' && multiple)
        .filter(|s| !s.is_empty())
        .map(|s| {
            use std::os::unix::ffi::OsStrExt;
            Ok(PathBuf::from(std::ffi::OsStr::from_bytes(s)))
        })
        .collect::<Result<_, _>>()
        .map(Some)
}
#[cfg(target_os = "linux")]
fn choose(save: Option<(&str, &str)>, filter: &str, multiple: bool) -> Result<Vec<PathBuf>, String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut helpers = ["kdialog", "zenity"];
    if desktop.contains("GNOME") {
        helpers.reverse();
    }
    for helper in helpers {
        let mut cmd = Command::new(helper);

        match (helper, save) {
            ("kdialog", Some((name, ext))) => cmd.args(["--getsavefilename", name, &format!("*.{ext}")]),
            ("kdialog", None) if !multiple => cmd.args(["--getopenfilename", ".", filter]),
            ("kdialog", None) => cmd.args(["--getopenfilename", ".", filter, "--multiple", "--separate-output"]),
            (_, Some((name, ext))) => cmd.args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--filename",
                name,
                "--file-filter",
                &format!("*.{ext}"),
            ]),
            (_, None) if !multiple => cmd.args(["--file-selection", "--file-filter", filter]),
            (_, None) => cmd.args(["--file-selection", "--multiple", "--separator=\n", "--file-filter", filter]),
        };
        if let Some(paths) = run(cmd, helper, multiple)? {
            return Ok(paths);
        }
    }
    Err(MISSING.into())
}

#[cfg(not(target_os = "linux"))]
pub fn folder() -> Result<Option<PathBuf>, String> {
    Ok(rfd::FileDialog::new().pick_folder())
}
/// The extensions of a filter such as `*.3mf *.3MF`, each once.
#[cfg(any(not(target_os = "linux"), test))]
fn extensions(filter: &str) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for ext in filter.split_whitespace().filter_map(|p| p.strip_prefix("*.")).map(str::to_ascii_lowercase) {
        if !all.contains(&ext) {
            all.push(ext)
        }
    }
    all
}
#[cfg(not(target_os = "linux"))]
fn choose(save: Option<(&str, &str)>, filter: &str, multiple: bool) -> Result<Vec<PathBuf>, String> {
    let mut dialog = rfd::FileDialog::new();
    if let Some((path, ext)) = save {
        let path = std::path::Path::new(path);
        dialog = dialog.add_filter(ext, &[ext]);
        if let Some(name) = path.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy())
        }
        return Ok(dialog.save_file().into_iter().collect());
    }
    let extensions = extensions(filter);
    if !extensions.is_empty() {
        let label = extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
        dialog = dialog.add_filter(label, &extensions)
    }
    Ok(if multiple { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() })
}

#[test]
fn filters_name_each_extension_once() {
    assert_eq!(extensions("*.3mf *.3MF *.stl *.STL"), ["3mf", "stl"]);
    assert_eq!(extensions(""), <[String; 0]>::default());
}
