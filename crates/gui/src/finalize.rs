//! `BackgroundSlicingProcess::finalize_gcode`, `export_gcode` and `prepare_upload`: scripts and plug-ins get the
//! G-code before it leaves the program.
use crate::{App, Language, drives, job, send::SendFile};
use eframe::egui::Context;
use orca_config::DynamicConfig;
use orca_gcode::{GCodeError, post};
use orca_hosts::PostUploadAction;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};
use tempfile::{NamedTempFile, TempDir};

type Plugins<'a> = dyn FnMut(&Path, &str, &DynamicConfig) -> Result<(), String> + 'a;

/// What the last steps of an export need to run beside the window.
pub(crate) struct Finisher {
    config: DynamicConfig,
    cat: Language,
    bambu: bool,
    plate: usize,
    gcode: PathBuf,
    /// Another slice does not delete the files meanwhile.
    _keep: Arc<TempDir>,
}

/// Exports whose scripts still run.
pub(crate) enum Finishing {
    Export(mpsc::Receiver<Result<PathBuf, String>>),
    Send(mpsc::Receiver<Result<(NamedTempFile, SendFile), String>>, PostUploadAction),
}

fn scripts(config: &DynamicConfig) -> bool {
    config.strings("post_process").is_some_and(|v| v.iter().any(|s| !s.trim().is_empty()))
}
fn plugins(config: &DynamicConfig) -> bool {
    config.strings("slicing_pipeline_plugin").is_some_and(|v| v.iter().any(|s| !s.is_empty()))
}
/// The message of the system without the number that Rust adds.
fn reason(e: &std::io::Error) -> String {
    let text = e.to_string();
    text.split(" (os error").next().unwrap_or_default().to_owned()
}

impl Finisher {
    pub fn new(out: &job::Output, scene: &crate::scene::Scene, bambu: bool, cat: &Language) -> Self {
        let plate = scene.current;
        let mut config = scene.config.clone();
        let _ = config.apply(&scene.plates.plates[plate].config, false);
        if bambu {
            // The scripts ran when the plate was sliced.
            let _ = config.set("post_process", orca_config::Value::Strings(vec![]));
        }
        Self { config, cat: cat.clone(), bambu, plate, gcode: out.path(plate), _keep: out.hold(plate) }
    }
    /// Whether anything changes the G-code.
    pub fn needed(&self) -> bool {
        scripts(&self.config) || plugins(&self.config)
    }
    fn tr(&self, text: &str) -> String {
        self.cat.tr(text).to_owned()
    }
    /// Lets scripts and plug-ins change `file`. A script may give it another name.
    pub fn run(&self, file: &Path, host: &str, name: &mut String, plugins: &mut Plugins<'_>) -> Result<(), String> {
        let tr = |text: &str| self.tr(text);
        let run = |_: &[String], file: &Path, _: &str, name: &str, config: &DynamicConfig| {
            plugins(file, name, config).map_err(GCodeError)
        };
        post::run_post_process_scripts(&mut file.to_owned(), false, host, name, &self.config, &tr, run)
            .map(|_| ())
            .map_err(|e| e.0)
    }
    /// Copies the G-code of a plate to where the user wants it, or to where a script puts it.
    fn gcode(&self, target: &Path, plugins: &mut Plugins<'_>) -> Result<PathBuf, String> {
        // Preview keeps reading the file, so the scripts get a copy.
        let temp = tempfile::Builder::new().suffix(".gcode.pp").tempfile().map_err(|e| e.to_string())?;
        let temp = temp.into_temp_path();
        fs::copy(&self.gcode, &temp).map_err(|e| {
            let text = "Failed making a temporary copy of G-code file %1% before running a post-processing script: %2%";
            self.tr(text).replace("%1%", &self.gcode.display().to_string()).replace("%2%", &reason(&e))
        })?;
        let mut name = target.to_string_lossy().into_owned();
        self.run(&temp, "File", &mut name, plugins)?;
        let target = PathBuf::from(name);
        let folder = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let removable = drives::holding(folder, &drives::mounted()).is_some();
        self.copy(&temp, &target, removable)?;
        if self.bambu && self.config.bool("gcode_add_line_number") == Some(true) {
            post::add_line_numbers(&target, true).map_err(|e| e.to_string())?;
        }
        Ok(target)
    }
    /// `copy_file`: the file only gets its name when it is complete.
    fn copy(&self, from: &Path, to: &Path, check: bool) -> Result<(), String> {
        let mut part = to.as_os_str().to_owned();
        part.push(".tmp");
        let part = PathBuf::from(part);
        let bambu = |error: String| {
            let text = self.tr("Failed to save G-code file.\nError message: %1%.\nSource file %2%.");
            text.replace("%1%", &error).replace("%2%", &from.display().to_string())
        };
        let target = to.display().to_string();
        if let Err(e) = fs::copy(from, &part) {
            let text = if self.bambu {
                return Err(bambu(reason(&e)));
            } else if check {
                "Copying of the temporary G-code to the output G-code failed. Maybe the SD card is write locked?\nError message: %1%"
            } else {
                "Copying of the temporary G-code to the output G-code failed.\nError message: %1%"
            };
            return Err(self.tr(text).replace("%1%", &reason(&e)));
        }
        if check && !same(from, &part) {
            let text = "Copying of the temporary G-code to the output G-code failed. There might be problem with target device, please try exporting again or using different device. The corrupted output G-code is at %1%.tmp.";
            return Err(if self.bambu { bambu(String::new()) } else { self.tr(text).replace("%1%", &target) });
        }
        fs::rename(&part, to).map_err(|_| {
            let text = "Renaming of the G-code after copying to the selected destination folder has failed. Current path is %1%.tmp. Please try exporting again.";
            if self.bambu { bambu(String::new()) } else { self.tr(text).replace("%1%", &target) }
        })
    }
    fn export(&self, id: &str, target: &Path, plugins: &mut Plugins<'_>) -> Result<PathBuf, String> {
        if !matches!(id, "export_sliced_file" | "export_all_archive") {
            return self.gcode(target, plugins);
        }
        // An archive keeps its name whatever a script says.
        let mut process = |file: &Path| self.run(file, "File", &mut target.to_string_lossy().into_owned(), plugins);
        job::export_archive(&self.gcode, target, self.plate, id == "export_all_archive", &mut process)?;
        Ok(target.to_owned())
    }
    /// The file for a printer. The queue owns this copy.
    pub fn upload(
        &self,
        mut send: SendFile,
        host: &str,
        plugins: &mut Plugins<'_>,
    ) -> Result<(NamedTempFile, SendFile), String> {
        let mut file = NamedTempFile::new().map_err(|e| e.to_string())?;
        if send.bundle {
            // `Plater::send_gcode` packs the changed G-code. The host gets the finished archive as it is.
            let mut process = |file: &Path| self.run(file, "File", &mut send.name.clone(), plugins);
            job::printer_archive(&self.gcode, file.as_file_mut(), self.plate, Some(&mut process))?;
        } else {
            fs::copy(&self.gcode, file.path())
                .map_err(|_| self.tr("Copying of the temporary G-code to the output G-code failed."))?;
            // On Windows a script cannot write to a file that is open here.
            let path = file.into_temp_path();
            self.run(&path, host, &mut send.name, plugins)?;
            let opened = fs::OpenOptions::new().read(true).write(true).open(&path).map_err(|e| e.to_string())?;
            file = NamedTempFile::from_parts(opened, path);
        }
        Ok((file, send))
    }
}
fn same(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| p.metadata().map(|m| m.len()).ok();
    let read = |p: &Path| fs::File::open(p).map(std::io::BufReader::new);
    let (Ok(a_file), Ok(b_file)) = (read(a), read(b)) else { return false };
    use std::io::Read;
    size(a) == size(b) && a_file.bytes().zip(b_file.bytes()).all(|(a, b)| matches!((a, b), (Ok(a), Ok(b)) if a == b))
}

/// Runs `work` beside the window. Only plug-ins, which live in the window, have to be waited for.
fn start<T: Send + 'static>(
    finisher: Finisher,
    plugins: &mut Plugins<'_>,
    work: impl FnOnce(&Finisher, &mut Plugins<'_>) -> Result<T, String> + Send + 'static,
) -> mpsc::Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    if self::plugins(&finisher.config) {
        let _ = tx.send(work(&finisher, plugins));
    } else {
        std::thread::spawn(move || tx.send(work(&finisher, &mut |_, _, _| Ok(()))));
    }
    rx
}

const LOST: &str = "Unknown error occurred during exporting G-code.";

impl App {
    /// `None` without G-code of the selected plate.
    fn finisher(&self) -> Option<Finisher> {
        let scene = &self.editor.scene;
        Some(Finisher::new(&self.output.as_ref()?.1, scene, self.printer_kind(&scene.config).0, &self.cat))
    }
    /// The language for the messages of scripts that run while slicing.
    pub(crate) fn slice_scripts(&self) -> Option<Language> {
        let config = &self.editor.scene.config;
        (scripts(config) && self.printer_kind(config).0).then(|| self.cat.clone())
    }
    pub(crate) fn export_sliced(&mut self, id: &str, path: &Path) -> Result<PathBuf, String> {
        let finisher = self.exporter(id)?;
        let Self { plugins, cat, .. } = self;
        finisher.export(id, path, &mut |file, name, config| plugins.process(file, name, config, cat))
    }
    fn exporter(&self, id: &str) -> Result<Finisher, String> {
        let kind = match id {
            "export_all_archive" => job::Export::All,
            "export_sliced_file" => job::Export::Plate,
            _ => job::Export::Gcode,
        };
        let ready = self.output.as_ref().is_some_and(|(_, out)| out.exportable(&kind, self.editor.scene.current));
        self.finisher().filter(|_| ready && self.enabled(id)).ok_or_else(|| "Slice again before export".into())
    }
    /// Exports beside the window and tells about it when it is done.
    pub(crate) fn begin_export(&mut self, id: &str, path: &Path) -> Result<(), String> {
        let finisher = self.exporter(id)?;
        let (id, path) = (id.to_owned(), path.to_owned());
        self.announce(&finisher);
        if !matches!(&*id, "export_all_archive" | "export_sliced_file") {
            self.warn_of_slice();
        }
        let Self { plugins, cat, .. } = self;
        let mut run = |file: &Path, name: &str, config: &DynamicConfig| plugins.process(file, name, config, cat);
        let work = move |f: &Finisher, plugins: &mut Plugins<'_>| f.export(&id, &path, plugins);
        self.finishing = Some(Finishing::Export(start(finisher, &mut run, work)));
        Ok(())
    }
    pub(crate) fn begin_send(&mut self, send: SendFile, host: &'static str, action: PostUploadAction) {
        let Some(finisher) = self.finisher() else { return };
        self.announce(&finisher);
        self.warn_of_slice();
        let Self { plugins, cat, .. } = self;
        let mut run = |file: &Path, name: &str, config: &DynamicConfig| plugins.process(file, name, config, cat);
        let work = move |f: &Finisher, plugins: &mut Plugins<'_>| f.upload(send, host, plugins);
        self.finishing = Some(Finishing::Send(start(finisher, &mut run, work), action));
    }
    /// Repeats what slicing warned about while the file is written.
    fn warn_of_slice(&mut self) {
        let Some((_, output)) = &self.output else { return };
        let lines = output.warned();
        if lines.is_empty() {
            return;
        }
        let text = format!("{}\n\n{}", self.tr("There are warnings after slicing models:"), lines.join("\n"));
        let title = self.tr("warnings");
        self.settings.errors.push_back(crate::typed::Message { title, text, logo: "OrcaSlicer" });
    }
    fn announce(&mut self, finisher: &Finisher) {
        if scripts(&finisher.config) {
            self.notices.regular("Running post-processing scripts".into());
        }
    }
    pub(crate) fn follow_finishing(&mut self, ctx: &Context) {
        use mpsc::TryRecvError::Empty;
        match self.finishing.take() {
            None => {}
            Some(Finishing::Export(rx)) => match rx.try_recv() {
                Err(Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    self.finishing = Some(Finishing::Export(rx));
                }
                result => {
                    self.export_done(result.ok());
                }
            },
            Some(Finishing::Send(rx, action)) => match rx.try_recv() {
                Err(Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(50));
                    self.finishing = Some(Finishing::Send(rx, action));
                }
                result => {
                    let done = result.unwrap_or_else(|_| Err(LOST.into()));
                    let done = done.and_then(|(file, send)| self.enqueue_send(file, &send, action));
                    self.finished(done);
                }
            },
        }
    }
    /// Waits for the file that is being written before the program closes. `false` when that failed.
    pub(crate) fn finish_export(&mut self) -> bool {
        let Some(Finishing::Export(rx)) = &self.finishing else { return true };
        let result = rx.recv().ok();
        self.finishing = None;
        self.export_done(result)
    }
    fn export_done(&mut self, result: Option<Result<PathBuf, String>>) -> bool {
        let done = result.unwrap_or_else(|| Err(LOST.into())).map(|path| self.exported(&path));
        self.finished(done)
    }
    fn finished(&mut self, done: Result<(), String>) -> bool {
        if let Err(e) = &done {
            self.desktop.record("error", e);
            self.connection_error(self.tr(e));
        }
        done.is_ok()
    }
    pub(crate) fn exported(&mut self, path: &Path) {
        if let Some(folder) = path.parent() {
            self.desktop.config.settings["app"]["last_export_path"] = folder.to_string_lossy().into();
        }
        self.notices.exported(path);
    }
}

#[cfg(test)]
pub(crate) fn testing(gcode: &Path, config: DynamicConfig) -> Finisher {
    let cat = Language::load(Path::new("."), "en").unwrap();
    let keep = Arc::new(tempfile::tempdir().unwrap());
    Finisher { config, cat, bambu: false, plate: 0, gcode: gcode.to_owned(), _keep: keep }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    /// Sets a script of the user's shell, or a batch file.
    fn script(config: &mut DynamicConfig, dir: &Path, unix: &str, windows: &str) {
        let command = if cfg!(windows) {
            let file = dir.join("script.bat");
            fs::write(&file, windows).unwrap();
            format!("\"{}\"", file.display())
        } else {
            let file = dir.join("script.sh");
            fs::write(&file, unix).unwrap();
            format!("sh '{}'", file.display())
        };
        config.set("post_process", Value::Strings(vec![command])).unwrap();
    }
    fn none(_: &Path, _: &str, _: &DynamicConfig) -> Result<(), String> {
        panic!("no plug-in is set")
    }

    #[test]
    fn a_script_changes_and_renames_the_exported_copy() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("plate_1.gcode");
        fs::write(&source, "G28\n").unwrap();
        let mut config = DynamicConfig::full_print_config();
        script(
            &mut config,
            dir.path(),
            "echo \"; $SLIC3R_PP_HOST $SLIC3R_LAYER_HEIGHT\" >> \"$1\"\necho new.gcode > \"$1.output_name\"\n",
            "@echo ; %SLIC3R_PP_HOST% %SLIC3R_LAYER_HEIGHT%>>%1\r\n@echo new.gcode>\"%~1.output_name\"\r\n",
        );
        let finisher = testing(&source, config);
        let target = finisher.gcode(&dir.path().join("old.gcode"), &mut none).unwrap();
        assert_eq!(target, dir.path().join("new.gcode"));
        assert_eq!(fs::read_to_string(&target).unwrap().trim_end(), "G28\n; File 0.2");
        assert_eq!(fs::read_to_string(&source).unwrap(), "G28\n");
        assert!(!dir.path().join("old.gcode").exists());
        // A printer gets the new name too, and the name of its host is known to the script.
        let send = SendFile { name: "old.gcode".into(), ..Default::default() };
        let (file, send) = finisher.upload(send, "OctoPrint", &mut none).unwrap();
        assert_eq!(send.name, "new.gcode");
        assert_eq!(fs::read_to_string(file.path()).unwrap().trim_end(), "G28\n; OctoPrint 0.2");
    }
    #[test]
    fn a_failed_script_keeps_the_older_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("plate_1.gcode");
        fs::write(&source, "G28\n").unwrap();
        let target = dir.path().join("old.gcode");
        fs::write(&target, "previous").unwrap();
        let mut config = DynamicConfig::full_print_config();
        script(&mut config, dir.path(), "echo broken >&2\nexit 3\n", "@echo broken>&2\r\n@exit /b 3\r\n");
        let error = testing(&source, config).gcode(&target, &mut none).unwrap_err();
        assert!(error.starts_with("Post-processing script ") && error.contains("Error code: 3\nOutput:\nbroken"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "previous");
        assert_eq!(fs::read_to_string(&source).unwrap(), "G28\n");
    }
    #[test]
    fn a_warning_is_repeated_once_when_exporting() {
        let mut output = job::Output::new(tempfile::tempdir().unwrap(), vec![1], true);
        assert!(output.warned().is_empty());
        output.warnings = "Serious warning: Empty layers\nFloating parts\n\nFloating parts\n".into();
        assert_eq!(output.warned(), ["Empty layers", "Floating parts"]);
    }
    #[test]
    fn closing_waits_for_the_export() {
        let dir = tempfile::tempdir().unwrap();
        for fails in [false, true] {
            let mut app = crate::App::new(dir.path());
            let (tx, rx) = mpsc::channel();
            app.finishing = Some(Finishing::Export(rx));
            let path = dir.path().join("a.gcode");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                let done = fs::write(&path, "G28\n").map(|_| path).map_err(|e| e.to_string());
                tx.send(if fails { Err("The disk is full".into()) } else { done })
            });
            app.request(crate::files::Next::Close, &Context::default());
            assert!(dir.path().join("a.gcode").exists());
            // A failed export is told about first.
            assert_eq!((app.files.closing, app.settings.errors.len()), (!fails, usize::from(fails)));
            app.request(crate::files::Next::Close, &Context::default());
            assert!(app.files.closing);
        }
    }
    #[test]
    fn a_folder_that_is_gone_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("plate_1.gcode");
        fs::write(&source, "G28\n").unwrap();
        let finisher = testing(&source, DynamicConfig::full_print_config());
        let error = finisher.gcode(&dir.path().join("gone/a.gcode"), &mut none).unwrap_err();
        assert!(error.starts_with("Copying of the temporary G-code to the output G-code failed.\nError message: "));
        assert!(!error.contains("os error"), "{error}");
    }
}
