//! Linux desktop file selection. Pass no user text through a shell.
use std::{io::ErrorKind, path::PathBuf, process::Command};

pub fn open() -> Result<Option<PathBuf>, String> {
    pick("*.3mf *.3MF *.stl *.STL *.obj *.OBJ *.gcode *.GCODE")
}
pub fn pick(filter: &str) -> Result<Option<PathBuf>, String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut helpers = ["kdialog", "zenity"];
    if desktop.contains("GNOME") {
        helpers.reverse();
    }
    for helper in helpers {
        let mut cmd = Command::new(helper);

        if helper == "kdialog" {
            cmd.args(["--getopenfilename", ".", filter]);
        } else {
            cmd.args(["--file-selection", "--file-filter", filter]);
        }
        let output = match cmd.output() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
            Ok(output) => output,
        };
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        if !output.status.success() {
            return Err(format!("{helper}: {}", String::from_utf8_lossy(&output.stderr)));
        }
        let mut bytes = output.stdout;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        if bytes.is_empty() {
            return Ok(None);
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            return Ok(Some(std::ffi::OsString::from_vec(bytes).into()));
        }
        #[cfg(not(unix))]
        return String::from_utf8(bytes).map(|s| Some(s.into())).map_err(|e| e.to_string());
    }
    Err("Install KDialog or Zenity to open files, or drop a model on Prepare.".into())
}
