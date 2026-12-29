//! Linux system file dialogs. No user input passes through a shell.
use std::{io::ErrorKind, path::PathBuf, process::Command};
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
        let output = match cmd.output() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
            Ok(o) => o,
        };
        if output.status.code() == Some(1) {
            return Ok(vec![]);
        }
        if !output.status.success() {
            return Err(format!("{helper}: {}", String::from_utf8_lossy(&output.stderr)));
        }
        let mut bytes = output.stdout;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        return bytes
            .split(|b| *b == b'\n' && multiple)
            .filter(|s| !s.is_empty())
            .map(|s| {
                #[cfg(unix)]
                {
                    use std::os::unix::ffi::OsStrExt;
                    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(s)))
                }
                #[cfg(not(unix))]
                {
                    std::str::from_utf8(s).map(PathBuf::from).map_err(|e| e.to_string())
                }
            })
            .collect();
    }
    Err("Install KDialog or Zenity to choose a file.".into())
}
