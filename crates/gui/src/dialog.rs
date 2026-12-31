//! File dialogs of the system. No user input passes through a shell.
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::{io::ErrorKind, process::Command};
/// The model files that can be imported.
pub const MODELS: &str = "*.3mf *.3MF *.stl *.STL *.oltp *.OLTP *.stp *.STP *.step *.STEP *.svg *.SVG *.amf *.AMF *.obj *.OBJ *.gltf *.GLTF *.glb *.GLB *.fbx *.FBX *.drc *.DRC";
/// What a file dialog says and where it starts.
#[derive(Default)]
pub struct Chooser {
    title: String,
    start: Option<PathBuf>,
    kind: String,
}
impl Chooser {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), ..Self::default() }
    }
    /// The first of these folders that is there. Otherwise the dialog starts in the folder of the program.
    pub fn at<P: AsRef<Path>>(mut self, folders: impl IntoIterator<Item = P>) -> Self {
        self.start = folders.into_iter().map(|p| p.as_ref().to_owned()).find(|p| p.is_dir());
        self
    }
    /// What the files are, such as "STL files".
    pub fn kind(mut self, name: impl Into<String>) -> Self {
        self.kind = name.into();
        self
    }
    fn start(&self) -> Result<PathBuf, String> {
        self.start.clone().map_or_else(|| std::env::current_dir().map_err(|e| e.to_string()), Ok)
    }
    pub fn pick(self, filter: &str) -> Result<Option<PathBuf>, String> {
        Ok(choose(&self.title, &self.start()?, What::Open((&self.kind, filter), false))?.pop())
    }
    pub fn pick_many(self, filter: &str) -> Result<Vec<PathBuf>, String> {
        choose(&self.title, &self.start()?, What::Open((&self.kind, filter), true))
    }
    pub fn folder(self) -> Result<Option<PathBuf>, String> {
        Ok(choose(&self.title, &self.start()?, What::Folder)?.pop())
    }
    /// Files that are there are only replaced once the user agrees. The dialog asks that itself.
    pub fn save(self, name: &str, ext: &str) -> Result<Option<PathBuf>, String> {
        choose(&self.title, &self.start()?, What::Save(name, (&self.kind, ext))).map(|mut paths| paths.pop())
    }
}
pub fn save(name: &str, ext: &str) -> Result<Option<PathBuf>, String> {
    let Some(path) = Chooser::default().save(name, ext)? else { return Ok(None) };
    let text = "The file %s already exists.\nDo you want to replace it?";
    with_extension(path, ext, ["Confirm Save As", text])
}
/// Adds a missing extension. The dialog did not ask about replacing a file with that name.
pub fn with_extension(path: PathBuf, ext: &str, [title, text]: [&str; 2]) -> Result<Option<PathBuf>, String> {
    let last = ext.rsplit('.').next().unwrap_or(ext);
    if path.extension().is_some() && (last == ext || path.extension().is_some_and(|e| e.eq_ignore_ascii_case(last))) {
        return Ok(Some(path));
    }
    let mut whole = path.into_os_string();
    whole.push(if Path::new(&whole).extension().is_some() { format!(".{last}") } else { format!(".{ext}") });
    let path = PathBuf::from(whole);
    Ok((!path.exists() || confirm(title, &text.replace("%s", &path.to_string_lossy()))?).then_some(path))
}
#[cfg(target_os = "linux")]
fn confirm(title: &str, text: &str) -> Result<bool, String> {
    for (helper, kind) in [("kdialog", ["--warningyesno", text]), ("zenity", ["--question", "--text"])] {
        let mut cmd = Command::new(helper);
        cmd.args(["--title", title]).args(kind);
        if helper == "zenity" {
            cmd.args([text, "--no-markup"]);
        }
        match cmd.status() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            answer => return answer.map(|a| a.success()).map_err(|e| e.to_string()),
        }
    }
    Err(MISSING.into())
}
#[cfg(not(target_os = "linux"))]
fn confirm(title: &str, text: &str) -> Result<bool, String> {
    let dialog = rfd::MessageDialog::new().set_title(title).set_description(text);
    let dialog = dialog.set_level(rfd::MessageLevel::Warning).set_buttons(rfd::MessageButtons::YesNo);
    Ok(dialog.show() == rfd::MessageDialogResult::Yes)
}
pub fn pick(filter: &str) -> Result<Option<PathBuf>, String> {
    Chooser::default().pick(filter)
}
enum What<'a> {
    Save(&'a str, (&'a str, &'a str)),
    /// The filter, and whether several files may be chosen.
    Open((&'a str, &'a str), bool),
    Folder,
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
fn choose(title: &str, start: &Path, what: What<'_>) -> Result<Vec<PathBuf>, String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let mut helpers = ["kdialog", "zenity"];
    if desktop.contains("GNOME") {
        helpers.reverse();
    }
    for helper in helpers {
        let mut cmd = Command::new(helper);
        let kde = helper == "kdialog";
        if !title.is_empty() {
            cmd.args(["--title", title]);
        }
        match what {
            What::Save(name, (kind, ext)) if kde => {
                cmd.arg("--getsavefilename").arg(start.join(name)).arg(shown(kind, &patterns(ext), "", ""));
            }
            What::Open((kind, filter), many) if kde => {
                cmd.arg("--getopenfilename").arg(start).arg(shown(kind, filter, "", ""));
                if many {
                    cmd.args(["--multiple", "--separate-output"]);
                }
            }
            What::Folder if kde => {
                cmd.arg("--getexistingdirectory").arg(start);
            }
            What::Save(name, (kind, ext)) => {
                cmd.args(["--file-selection", "--save", "--confirm-overwrite", "--filename"]).arg(start.join(name));
                let patterns = patterns(ext);
                cmd.args(["--file-filter", &shown(kind, &patterns, " | ", &patterns)]);
            }
            What::Open((kind, filter), many) => {
                // The end of the path tells it to be a folder.
                cmd.args(["--file-selection", "--filename"])
                    .arg(start.join(""))
                    .args(["--file-filter", &shown(kind, filter, " | ", filter)]);
                if many {
                    cmd.args(["--multiple", "--separator=\n"]);
                }
            }
            What::Folder => {
                cmd.args(["--file-selection", "--directory", "--filename"]).arg(start.join(""));
            }
        }
        if let Some(paths) = run(cmd, helper, matches!(what, What::Open(_, true)))? {
            return Ok(paths);
        }
    }
    Err(MISSING.into())
}

/// Small and large letters.
fn patterns(ext: &str) -> String {
    format!("*.{ext} *.{}", ext.to_ascii_uppercase())
}
/// `file_wildcards`: the name of a filter with its extensions, such as `STL files (*.stl)`.
fn shown(kind: &str, filter: &str, gap: &str, rest: &str) -> String {
    if kind.is_empty() {
        return if rest.is_empty() { filter } else { rest }.to_owned();
    }
    // kdialog takes the patterns from the brackets, so that they must be complete there.
    let list = if rest.is_empty() && cfg!(target_os = "linux") {
        filter.to_owned()
    } else {
        extensions(filter).iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(", ")
    };
    format!("{kind} ({list}){gap}{rest}")
}
/// The extensions of a filter such as `*.3mf *.3MF`, each once.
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
fn choose(title: &str, start: &Path, what: What<'_>) -> Result<Vec<PathBuf>, String> {
    let mut dialog = rfd::FileDialog::new().set_directory(start);
    if !title.is_empty() {
        dialog = dialog.set_title(title);
    }
    let (kind, filter, many) = match what {
        What::Save(name, (kind, ext)) => {
            // A native dialog knows the last part of an extension only.
            let last = ext.rsplit('.').next().unwrap_or(ext);
            let dialog = dialog.add_filter(shown(kind, &patterns(ext), "", ""), &[last]).set_file_name(name);
            return Ok(dialog.save_file().into_iter().collect());
        }
        What::Folder => return Ok(dialog.pick_folder().into_iter().collect()),
        What::Open((kind, filter), many) => (kind, filter, many),
    };
    let extensions = extensions(filter);
    if !extensions.is_empty() {
        let label = shown(kind, filter, "", "");
        dialog = dialog.add_filter(label, &extensions)
    }
    Ok(if many { dialog.pick_files().unwrap_or_default() } else { dialog.pick_file().into_iter().collect() })
}

#[test]
fn a_missing_extension_is_added() {
    let words = ["", ""];
    let whole = |name: &str, ext| with_extension(name.into(), ext, words).unwrap().unwrap();
    assert_eq!(whole("/nowhere/a", "gcode"), Path::new("/nowhere/a.gcode"));
    assert_eq!(whole("/nowhere/a.g", "gcode"), Path::new("/nowhere/a.g"));
    assert_eq!(whole("/nowhere/a.gcode", "gcode.3mf"), Path::new("/nowhere/a.gcode.3mf"));
    assert_eq!(whole("/nowhere/a.3mf", "gcode.3mf"), Path::new("/nowhere/a.3mf"));
    assert_eq!(whole("/nowhere/a", "gcode.3mf"), Path::new("/nowhere/a.gcode.3mf"));
}
#[test]
fn filters_name_each_extension_once() {
    assert_eq!(extensions("*.3mf *.3MF *.stl *.STL"), ["3mf", "stl"]);
    assert_eq!(extensions(""), <[String; 0]>::default());
    assert_eq!(shown("STL files", &patterns("stl"), " | ", "*.stl *.STL"), "STL files (*.stl) | *.stl *.STL");
    assert_eq!(shown("", "*.bin", "", ""), "*.bin");
}
