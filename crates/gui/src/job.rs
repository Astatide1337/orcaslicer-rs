//! Plater background processing. Pass a private project snapshot to our own
//! CLI so validation, warnings, preset loading and export use one code path.
use crate::scene::Scene;
use orca_project::{Project, SaveStrategy, store_bbs_3mf};
use std::{
    fs,
    io::Write,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
};
use tempfile::{NamedTempFile, TempDir};

pub fn save_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = NamedTempFile::new_in(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
        .map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.persist_noclobber(path).map_err(|e| e.to_string())?;
    Ok(())
}
impl Scene {
    pub fn project(&self) -> Result<Vec<u8>, String> {
        self.project_bytes(false)
    }
    pub fn project_bytes(&self, pictures: bool) -> Result<Vec<u8>, String> {
        self.project_snapshot(pictures, None)
    }
    /// Plater collects the current project presets when it writes a 3MF.
    /// The input archive only describes the presets at the time it was opened.
    pub fn project_snapshot(
        &self,
        pictures: bool,
        bundle: Option<&orca_presets::PresetBundle>,
    ) -> Result<Vec<u8>, String> {
        let mut p = self.saved(pictures)?;
        if let Some(bundle) = bundle {
            p.presets = bundle.project_embedded_presets().map_err(|e| e.to_string())?;
        }
        store_bbs_3mf(&p, SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH).map_err(|e| e.to_string())
    }
    /// The project as it is written into a file.
    pub fn saved(&self, pictures: bool) -> Result<Project, String> {
        let mut p = Project {
            model: self.model.clone(),
            config: self.config.clone(),
            plates: self.plates.store_to_3mf_structure()?,
            ..Default::default()
        };
        if let Some(source) = &self.original {
            p.metadata.clone_from(&source.metadata);
            p.presets.clone_from(&source.presets);
            p.parts.clone_from(&source.parts);
        }
        if let Some(bytes) = &self.cad {
            p.parts.insert(crate::design::RECIPE.into(), (**bytes).clone());
        }
        self.details.apply(&mut p);
        if pictures {
            for (i, plate) in self.plates.plates.iter().enumerate() {
                let bed = plate.get_build_volume(false);
                p.render_plate(i, [bed.min, bed.max], orca_project::thumbnails::SaveMode::Project, false);
            }
        }
        Ok(p)
    }
}

pub struct Conflict {
    pub plate: usize,
    pub height: f32,
    pub names: [String; 2],
    pub layer: usize,
}

pub struct Output {
    pub conflicts: Vec<Conflict>,
    pub pattern: Option<orca_model::custom_gcode::Info>,
    pub warnings: String,
    dir: TempDir,
    plates: Vec<usize>,
    /// The finished prime towers by plate number, as triangles.
    pub towers: Vec<(usize, Vec<[[f32; 3]; 3]>)>,
    /// The whole project was sliced, not one plate.
    pub all: bool,
}
impl Output {
    pub fn path(&self, current: usize) -> std::path::PathBuf {
        self.dir.path().join(format!("plate_{}.gcode", current + 1))
    }
    pub fn contains(&self, current: usize) -> bool {
        self.plates.contains(&(current + 1))
    }
    pub fn export(
        &self,
        path: &Path,
        archive: bool,
        current: usize,
        process: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let input = if archive { self.dir.path().join("sliced.gcode.3mf") } else { self.path(current) };
        let mut file =
            NamedTempFile::new_in(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
                .map_err(|e| e.to_string())?;
        std::io::copy(&mut fs::File::open(input).map_err(|e| e.to_string())?, &mut file).map_err(|e| e.to_string())?;
        if !archive {
            process(file.path())?;
        }
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
pub enum Event {
    Issue(String, crate::notifications::Jump, bool),
    Lifecycle(String),
    Slicing,
    Progress(usize, u32, String),
    Done(Result<Output, String>),
}
pub struct Job {
    pub revision: (u64, usize),
    pub events: mpsc::Receiver<Event>,
    pub progress: Option<(usize, u32, String)>,
    control: Arc<Mutex<Control>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
struct Control {
    cancelled: bool,
    child: Option<Child>,
}

fn progress(line: &str) -> Option<Event> {
    let mut fields = line.strip_prefix("ORCA_PROGRESS ")?.splitn(3, ' ');
    Some(Event::Progress(fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.to_owned()))
}

fn slice(
    scene: Scene,
    exe: &Path,
    tx: &mpsc::Sender<Event>,
    all: bool,
    inventory: Option<orca_slicer::print::grouping::AmsSlots>,
    control: &Mutex<Control>,
) -> Result<Output, String> {
    let dir = tempfile::Builder::new().prefix("orca-gui-").tempdir().map_err(|e| e.to_string())?;
    if scene.calibration.is_some() {
        tx.send(Event::Slicing).map_err(|e| e.to_string())?;
        let check = || {
            if control.lock().unwrap().cancelled { Err("Slicing cancelled".to_owned()) } else { Ok(()) }
        };
        check()?;
        let crate::calibration::Slice { gcode, warnings, pattern, postprocess } =
            crate::calibration::slice(scene, |p, text| {
                check()?;
                tx.send(Event::Progress(1, p, text.into())).map_err(|e| e.to_string())
            })?;
        check()?;
        for warning in postprocess {
            let _ = tx.send(Event::Issue(warning, Default::default(), true));
        }
        save_new(&dir.path().join("plate_1.gcode"), gcode.as_bytes())?;
        return Ok(Output { conflicts: vec![], pattern, dir, plates: vec![1], warnings, towers: vec![], all: false });
    }
    let path = dir.path().join("project.3mf");
    save_new(&path, &scene.project()?)?;
    let plate = scene.current + 1;
    let stdout = dir.path().join("stdout");
    let mut command = Command::new(exe);
    command.env_remove("ORCA_GUI_AMS_SLOTS");
    if let Some(inventory) = inventory {
        let path = dir.path().join("ams-slots.json");
        save_new(&path, &serde_json::to_vec(&inventory).map_err(|e| e.to_string())?)?;
        command.env("ORCA_GUI_AMS_SLOTS", path);
    }
    let stderr = {
        let mut state = control.lock().unwrap();
        if state.cancelled {
            return Err("Slicing cancelled".into());
        }
        let mut child = command
            .env("ORCA_GUI_PROGRESS", "1")
            .env("ORCA_GUI_CONFLICTS", "1")
            .env("ORCA_GUI_THUMBNAILS", "1")
            .stdout(fs::File::create(&stdout).map_err(|e| e.to_string())?)
            .stderr(Stdio::piped())
            .current_dir(dir.path())
            .arg("--slice")
            .arg(if all { 0 } else { plate }.to_string())
            .args(["--export-3mf", "sliced.gcode.3mf"])
            .arg("--outputdir")
            .arg(dir.path())
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        let stderr = child.stderr.take().unwrap();
        state.child = Some(child);
        stderr
    };
    let mut warnings = String::new();
    let mut towers = vec![];
    let mut conflicts = vec![];
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if let Some(event @ ("SliceStarted" | "SliceGeometryFinished" | "GCodeExportStarted" | "GCodeExportFinished")) =
            line.strip_prefix("ORCA_LIFECYCLE ")
        {
            let _ = tx.send(Event::Lifecycle(event.into()));
        } else if let Some((plate, shape)) = line.strip_prefix("ORCA_TOWER ").and_then(|v| v.split_once(' ')) {
            towers.extend(plate.parse().ok().zip(serde_json::from_str(shape).ok()));
        } else if let Some(warning) = line.strip_prefix("ORCA_POSTPROCESS ").and_then(|s| serde_json::from_str(s).ok())
        {
            let _ = tx.send(Event::Issue(warning, Default::default(), true));
        } else if let Some(details) = line.strip_prefix("ORCA_CONFLICT ") {
            conflicts.push(serde_json::from_str::<(usize, f32, [String; 2])>(details));
        } else if let Some(event) = progress(&line) {
            let _ = tx.send(event);
        } else {
            warnings.push_str(&line);
            warnings.push('\n');
        }
    }
    let mut child = control.lock().unwrap().child.take().unwrap();
    let status = child.wait().map_err(|e| e.to_string())?;
    if control.lock().unwrap().cancelled {
        return Err("Slicing cancelled".into());
    }

    let report = fs::read(dir.path().join("result.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .unwrap_or_default();
    if !status.success() {
        return Err(format!(
            "{}\n{}\n{}",
            report["error_string"].as_str().unwrap_or("Slice failed"),
            warnings,
            fs::read_to_string(stdout).unwrap_or_default()
        ));
    }

    if let Some(items) = report["warnings"].as_array() {
        for item in items {
            warnings.push_str(item["text"].as_str().or_else(|| item.as_str()).unwrap_or(&item.to_string()));
            warnings.push('\n');
        }
    }
    if let Some(items) = report["sliced_plates"].as_array() {
        for item in items {
            warnings.push_str(item["warning_message"].as_str().unwrap_or_default());
        }
    }
    let plates: Vec<_> =
        (1..=scene.plates.plates.len()).filter(|n| dir.path().join(format!("plate_{n}.gcode")).is_file()).collect();
    if plates.is_empty() {
        return Err("Slice produced no G-code".into());
    }
    let mut output = Output { conflicts: vec![], pattern: None, dir, plates, warnings, towers, all };
    for details in conflicts {
        let (plate, height, names) = details.map_err(|e| e.to_string())?;
        if !output.plates.contains(&plate) {
            return Err("Missing preview for conflicting paths".into());
        }
        // GCodeViewer::load uses the layers actually written, including Z offsets.
        let preview = orca_gcode_viewer::Preview::open(&output.path(plate - 1), plate).map_err(|e| e.to_string())?;
        let layer = preview.layers.partition_point(|l| l.z <= height);
        output.conflicts.push(Conflict { plate, height, names, layer });
    }
    Ok(output)
}
impl Job {
    pub fn cancelled(&self) -> bool {
        self.control.lock().unwrap().cancelled
    }

    pub fn cancel(&self) {
        let mut state = self.control.lock().unwrap();
        state.cancelled = true;
        if let Some(child) = &mut state.child {
            let _ = child.kill();
        }
    }
    #[cfg(test)]
    pub fn start(scene: Scene, revision: u64, exe: PathBuf, all: bool) -> Self {
        Self::with_inventory(scene, revision, exe, all, None)
    }

    pub fn with_inventory(
        scene: Scene,
        revision: u64,
        exe: PathBuf,
        all: bool,
        inventory: Option<orca_slicer::print::grouping::AmsSlots>,
    ) -> Self {
        let (tx, events) = mpsc::channel();
        let revision = (revision, scene.current);
        let control = Arc::new(Mutex::new(Control::default()));
        let handle = control.clone();
        let worker = std::thread::spawn(move || {
            if scene.calibration.is_none() {
                match crate::notifications::validate(&scene) {
                    Ok(warnings) => {
                        for (text, jump) in warnings {
                            let _ = tx.send(Event::Issue(text, jump, true));
                        }
                    }
                    Err((text, jump)) => {
                        let _ = tx.send(Event::Issue(text, jump, false));
                        return;
                    }
                }
            }
            let result = slice(scene, &exe, &tx, all, inventory, &handle);
            let _ = tx.send(Event::Done(result));
        });
        Self { revision, events, progress: None, control, worker: Some(worker) }
    }
}

// Finish an in-flight export before dropping its private directory on exit.
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_switch_uses_finished_toolpaths() {
        use eframe::egui;
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor.command("add_plate").unwrap();
        app.editor.command("add_plate").unwrap();
        let out = Output {
            conflicts: vec![],
            pattern: None,
            warnings: String::new(),
            dir: tempfile::tempdir().unwrap(),
            plates: vec![1, 2],
            towers: vec![],
            all: true,
        };
        for (i, name) in ["small", "offset"].iter().enumerate() {
            std::fs::copy(format!("../gcode-viewer/tests/{name}.gcode"), out.path(i)).unwrap();
        }
        app.home = false;
        app.editor.scene.current = 0;
        app.preview.sliced(&out, &app.editor).unwrap();
        app.output = Some(((app.editor.revision, 0), out));
        let path = root.path().join("toolpaths.obj");
        app.write_file("export_toolpaths", &path).unwrap();
        let first = std::fs::read(&path).unwrap();
        let ctx = egui::Context::default();
        let draw = |app: &mut crate::App| {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.show_preview(ui, None));
            });
        };
        app.editor.scene.current = 1;
        draw(&mut app);
        assert!(app.enabled("export_toolpaths"));
        app.write_file("export_toolpaths", &path).unwrap();
        let second = std::fs::read(&path).unwrap();
        assert!(first != second, "export still shows plate one");
        app.preview.sliced(&app.output.as_ref().unwrap().1, &app.editor).unwrap();
        app.write_file("export_toolpaths", &path).unwrap();
        assert!(second == std::fs::read(&path).unwrap());
        app.editor.scene.current = 2;
        draw(&mut app);
        assert!(!app.enabled("export_toolpaths"));
        assert!(app.write_file("export_toolpaths", &path).is_err());
        app.editor.scene.current = 0;
        draw(&mut app);
        app.write_file("export_toolpaths", &path).unwrap();
        assert!(first == std::fs::read(&path).unwrap());
        assert!(app.job.is_none());
        app.editor.revision += 1;
        draw(&mut app);
        assert!(!app.enabled("export_toolpaths"));
        assert!(app.write_file("export_toolpaths", &path).is_err());
    }

    #[test]
    fn milestones_and_non_progress_diagnostics() {
        assert!(matches!(progress("ORCA_PROGRESS 2 70 Generating skirt & brim"),
          Some(Event::Progress(2,70,text)) if text=="Generating skirt & brim"));
        assert!(progress("Generating skirt & brim").is_none());
        assert!(progress("ORCA_PROGRESS 2 invalid").is_none());
    }

    #[test]
    fn progress_never_rewinds_within_a_plate() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        let (tx, events) = mpsc::channel();
        app.job = Some(Job {
            revision: (app.editor.revision, 0),
            events,
            progress: None,
            control: Default::default(),
            worker: None,
        });
        for (plate, p, text, shown) in [
            (1, 71, "Detect overhangs for auto-lift", "Detect overhangs for auto-lift"),
            (1, 70, "Generating skirt & brim", "Detect overhangs for auto-lift"),
            (1, 75, "Optimizing toolpath", "Optimizing toolpath"),
            (2, 5, "Slicing mesh", "Slicing mesh"),
        ] {
            tx.send(Event::Progress(plate, p, text.into())).unwrap();
            app.poll_job();
            let progress = app.job.as_ref().unwrap().progress.as_ref().unwrap();
            assert_eq!(progress.2, shown);
            assert_eq!(progress.1, if p == 70 { 71 } else { p });
        }
    }

    #[test]
    fn cancel_before_publish_discards_a_finished_slice() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(root.path());
        let (tx, events) = mpsc::channel();
        let output = Output {
            conflicts: vec![],
            pattern: None,
            dir: tempfile::tempdir().unwrap(),
            plates: vec![1],
            warnings: String::new(),
            towers: vec![],
            all: false,
        };
        let dir = output.dir.path().to_owned();
        tx.send(Event::Done(Ok(output))).unwrap();
        let job = Job {
            revision: (app.editor.revision, 0),
            events,
            progress: None,
            control: Default::default(),
            worker: None,
        };
        job.cancel();
        app.job = Some(job);
        app.poll_job();
        assert!(app.job.is_none());
        assert!(app.output.is_none());
        assert!(!dir.exists());
        assert!(!app.preview.active);
    }

    #[test]
    fn cancel_before_calibration() {
        let (tx, _rx) = mpsc::channel();
        let control = Mutex::new(Control { cancelled: true, child: None });
        let scene = Scene {
            calibration: Some((orca_calibration::Mode::PressureTower, Default::default())),
            ..Default::default()
        };
        assert_eq!(
            slice(scene, Path::new("unused"), &tx, false, None, &control).err().as_deref(),
            Some("Slicing cancelled")
        );
    }

    #[test]
    fn cancel_before_spawn() {
        let (tx, _) = mpsc::channel();
        let control = Mutex::new(Control { cancelled: true, child: None });
        assert_eq!(
            slice(Scene::default(), Path::new("unused"), &tx, false, None, &control).err().as_deref(),
            Some("Slicing cancelled")
        );
    }
}

#[test]
fn export_failure_keeps_previous_file_and_preview() {
    let output = Output {
        conflicts: vec![],
        pattern: None,
        warnings: String::new(),
        dir: tempfile::tempdir().unwrap(),
        plates: vec![1],
        towers: vec![],
        all: false,
    };
    let path = output.dir.path().join("export.gcode");
    fs::write(&path, "previous").unwrap();
    fs::write(output.path(0), "preview").unwrap();
    let result = output.export(&path, false, 0, |tmp| {
        fs::write(tmp, "partial").unwrap();
        Err("failed".into())
    });
    assert!(result.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "previous");
    assert_eq!(fs::read_to_string(output.path(0)).unwrap(), "preview");
}
