//! Plater background processing. Pass a private project snapshot to our own
//! CLI so validation, warnings, preset loading and export use one code path.
use crate::scene::Scene;
use orca_project::{Project, SaveStrategy, store_bbs_3mf};
use std::{fs, io::Write, path::Path, process::Command, sync::mpsc};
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
        store_bbs_3mf(&p, SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH).map_err(|e| e.to_string())
    }
}

pub struct Output {
    pub warnings: String,
    dir: TempDir,
    plate: usize,
    pub all: bool,
}
impl Output {
    pub fn path(&self) -> std::path::PathBuf {
        self.plate_path(self.plate)
    }
    pub fn plate_path(&self, id: usize) -> std::path::PathBuf {
        self.dir.path().join(format!("plate_{id}.gcode"))
    }
    pub fn export(&self, path: &Path, archive: bool) -> Result<(), String> {
        let input = if archive { self.dir.path().join("sliced.gcode.3mf") } else { self.path() };
        let mut file =
            NamedTempFile::new_in(path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))
                .map_err(|e| e.to_string())?;
        std::io::copy(&mut fs::File::open(input).map_err(|e| e.to_string())?, &mut file).map_err(|e| e.to_string())?;
        file.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}
pub enum Event {
    Slicing,
    Done(Result<Output, String>),
}
pub struct Job {
    pub revision: (u64, usize),
    pub events: mpsc::Receiver<Event>,
    pub slicing: bool,
    worker: Option<std::thread::JoinHandle<()>>,
}

fn slice(all: bool, scene: Scene, exe: &Path, tx: &mpsc::Sender<Event>) -> Result<Output, String> {
    let dir = tempfile::Builder::new().prefix("orca-gui-").tempdir().map_err(|e| e.to_string())?;
    if scene.calibration.is_some() {
        tx.send(Event::Slicing).map_err(|e| e.to_string())?;
        let (gcode, warnings) = crate::calibration::slice(scene)?;
        save_new(&dir.path().join("plate_1.gcode"), gcode.as_bytes())?;
        return Ok(Output { dir, plate: 1, warnings, all: false });
    }
    let path = dir.path().join("project.3mf");
    save_new(&path, &scene.project()?)?;
    let plate = scene.current + 1;
    tx.send(Event::Slicing).map_err(|e| e.to_string())?;
    let result = Command::new(exe)
        .current_dir(dir.path())
        .arg("--slice")
        .arg(if all { "0".into() } else { plate.to_string() })
        .args(["--export-3mf", "sliced.gcode.3mf"])
        .arg("--outputdir")
        .arg(dir.path())
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    let report = fs::read(dir.path().join("result.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .unwrap_or_default();
    let log = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() {
        return Err(format!(
            "{}\n{}\n{}",
            report["error_string"].as_str().unwrap_or("Slice failed"),
            log,
            String::from_utf8_lossy(&result.stdout)
        ));
    }
    let mut warnings = log.into_owned();
    if let Some(items) = report["warnings"].as_array() {
        for item in items {
            warnings.push('\n');
            if let Some(text) = item.as_str() { warnings.push_str(text) } else { warnings.push_str(&item.to_string()) }
        }
    }
    if let Some(items) = report["sliced_plates"].as_array() {
        for item in items {
            warnings.push('\n');
            warnings.push_str(item["warning_message"].as_str().unwrap_or_default());
        }
    }
    if !dir.path().join(format!("plate_{plate}.gcode")).is_file() {
        return Err("Slice produced no G-code".into());
    }
    Ok(Output { dir, plate, warnings, all })
}
impl Job {
    pub fn start(scene: Scene, revision: u64, exe: std::path::PathBuf) -> Self {
        Self::launch(scene, revision, exe, false)
    }
    pub fn launch(scene: Scene, revision: u64, exe: std::path::PathBuf, all: bool) -> Self {
        let (tx, events) = mpsc::channel();
        let revision = (revision, scene.current);
        let worker = std::thread::spawn(move || {
            let result = slice(all, scene, &exe, &tx);
            let _ = tx.send(Event::Done(result));
        });
        Self { revision, events, slicing: false, worker: Some(worker) }
    }
}

// Finish an in-flight export before dropping its private directory on exit.
impl Drop for Job {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
