//! GUI_App.cpp, GUI_Utils.cpp WindowMetrics and InstanceCheck.cpp.
//! A per-data-directory mailbox keeps local filenames off the network.
use super::*;
use orca_config::escape::{escape_strings, unescape_strings};
use orca_presets::AppConfig;
use serde_json::json;
use std::{
    fs::{self, File},
    io::{self, Write},
    time::{Duration, Instant},
};

pub fn directory(data: &str) -> Option<PathBuf> {
    if !data.is_empty() {
        return Some(data.into());
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(folder) = exe.ancestors().nth(if cfg!(target_os = "macos") { 4 } else { 1 })
    {
        let portable = folder.join("data_dir");
        if portable.is_dir() {
            return Some(portable);
        }
    }
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").filter(|p| p.is_absolute()).or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(base.join("OrcaSlicer"))
}

struct EditorLock(File);

impl Drop for EditorLock {
    fn drop(&mut self) {
        // On Unix a forked child may still hold a duplicate until exec.
        // Release the lock when the editor stops owning recovery and IPC.
        let _ = self.0.unlock();
    }
}

#[derive(Default)]
pub struct Desktop {
    pub config: AppConfig,
    pub(crate) baseline: serde_json::Value,
    pending_recent: Vec<String>,
    pub path: Option<PathBuf>,
    pub preferences: bool,
    pub about: bool,
    #[cfg(target_os = "linux")]
    pub integration: bool,
    pub licence: bool,
    pub tab: usize,
    pub dirty: bool,
    owner: Option<EditorLock>,
    last_poll: Option<Instant>,
    /// Keeps the thread alive that wakes the window for later starts of the program.
    watch: Option<Arc<()>>,
    changed: Option<Instant>,
    reslice: Option<Instant>,
    log: Option<crate::logging::Log>,
    pub system: String,
    pub fps: f32,
    pub frames: u32,
    pub frame_start: Option<Instant>,
    revision: u64,
    backup: Option<PathBuf>,
    recovery: Option<PathBuf>,
    startup_files: Vec<String>,
}
/// `wxStandardPaths::Dir_Downloads`.
fn user_downloads() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let listed = fs::read_to_string(config.join("user-dirs.dirs")).ok().and_then(|text| downloads_line(&text, &home));
    Some(listed.unwrap_or_else(|| home.join("Downloads")))
}
/// The `XDG_DOWNLOAD_DIR` line of `user-dirs.dirs`.
fn downloads_line(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?.trim_matches('"');
    Some(match value.strip_prefix("$HOME/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(value),
    })
}
impl Desktop {
    /// Like `flag`, for what is on unless the user switched it off.
    pub fn shown(&self, key: &str) -> bool {
        self.config.settings["app"][key].is_null() || self.flag(key)
    }
    pub fn flag(&self, key: &str) -> bool {
        let value = &self.config.settings["app"][key];
        value == true || value == "1" || value == "true"
    }
    pub fn text(&self, key: &str) -> &str {
        self.config.settings["app"][key].as_str().unwrap_or_default()
    }
    pub fn number(&self, key: &str, default: u64) -> u64 {
        self.text(key).parse().unwrap_or(default)
    }
    pub fn start(&mut self, dir: &Path, inputs: &[String]) -> orca_presets::Result<bool> {
        let path = dir.join("OrcaSlicer.conf");
        self.config = crate::migrate::load(&path)?;
        self.baseline = self.config.settings.clone();
        if self.config.settings["app"]["enable_speed_dial"].is_null() {
            self.config.settings["app"]["enable_speed_dial"] = json!(true);
            self.dirty = true;
        }
        let cache = dir.join("cache");
        fs::create_dir_all(&cache)?;
        let lock =
            File::options().read(true).write(true).create(true).truncate(false).open(cache.join("editor.lock"))?;
        match lock.try_lock() {
            Ok(()) => {
                self.owner = Some(EditorLock(lock));
                let backup = cache.join("unsaved.3mf");
                if backup.is_file() {
                    self.recovery = Some(backup.clone())
                }
                self.backup = Some(backup);
            }
            Err(fs::TryLockError::WouldBlock) if self.flag("single_instance") => {
                let mut args = vec![std::env::current_exe()?.to_string_lossy().into_owned()];
                args.extend_from_slice(inputs);
                let mut tmp = tempfile::NamedTempFile::new_in(&cache)?;
                tmp.write_all(escape_strings(&args).as_bytes())?;
                let dest = tmp.path().with_extension("message");
                tmp.persist_noclobber(dest)?;
                return Ok(false);
            }
            Err(fs::TryLockError::WouldBlock) => (),
            Err(e) => return Err(e.into()),
        }
        self.path = Some(path);
        self.init_download_path(user_downloads());
        if self.text("version") != env!("CARGO_PKG_VERSION") {
            self.config.settings["app"]["version"] = json!(env!("CARGO_PKG_VERSION"));
            self.dirty = true;
        }
        self.log = Some(crate::logging::Log::new(&dir.join("log"))?);
        self.log("OrcaSlicer started");
        Ok(true)
    }
    /// `GUI_App::init_download_path`: a folder that isn't there gives way to the user's own.
    fn init_download_path(&mut self, own: Option<PathBuf>) {
        let now = self.text("download_path");
        if let Some(own) = own.filter(|_| now.is_empty() || !Path::new(now).exists()) {
            self.config.settings["app"]["download_path"] = json!(own.to_string_lossy());
            self.dirty = true;
        }
    }
    pub fn session_logs(&self) -> Vec<PathBuf> {
        self.log.as_ref().map_or_else(Vec::new, crate::logging::Log::paths)
    }
    pub fn log(&mut self, event: &str) {
        self.record("info", event)
    }
    pub fn record(&mut self, severity: &str, event: &str) {
        let threshold = self.config.settings["app"]["log_severity_level"].as_str().unwrap_or("info");
        if let Some(file) = self.log.as_mut() {
            let _ = file.record(threshold, severity, event);
        }
    }
    pub fn saved(&mut self) {
        self.clear_backup();
        self.log("Project saved");
    }
    pub fn finish_close(&mut self) {
        self.clear_backup();
        // The final frame may still run the periodic backup timer.
        self.backup = None;
    }
    pub fn clear_backup(&mut self) {
        self.changed = None;
        if self.recovery.is_none()
            && let Some(path) = &self.backup
            && path.is_file()
            && let Err(e) = fs::remove_file(path)
        {
            eprintln!("{e}")
        }
    }
    pub fn viewport(&self) -> ViewportBuilder {
        let view = ViewportBuilder::default().with_inner_size([1200., 800.]).with_decorations(!crate::frame::OWN_FRAME);
        let fields =
            self.text("window_mainframe").split(';').map(|v| v.trim().parse::<i32>()).collect::<Result<Vec<_>, _>>();
        if let Ok(v) = fields
            && let [x, y, w, h, m] = v[..]
            && w > 0
            && h > 0
        {
            return view
                .with_position([x as f32, y as f32])
                .with_inner_size([w as f32, h as f32])
                .with_maximized(m != 0);
        }
        view
    }
    /// `get_last_dir`: the folder of the files that were opened last.
    pub fn last_folder(&self) -> &str {
        let recent = &self.config.settings["recent"];
        let mut folders = ["last_opened_folder", "settings_folder"].into_iter().filter_map(|key| recent[key].as_str());
        folders.find(|folder| !folder.is_empty()).unwrap_or_default()
    }
    /// `update_skein_dir`
    pub fn opened_from(&mut self, file: &Path) {
        let folder = file.parent().filter(|p| !p.as_os_str().is_empty() && !self.is_backup(file));
        if let Some(folder) = folder {
            self.config.settings["recent"]["last_opened_folder"] = folder.to_string_lossy().into();
            self.dirty = true;
        }
    }
    pub fn recent(&self) -> Vec<String> {
        Self::recent_files(&self.config)
    }
    fn recent_files(config: &AppConfig) -> Vec<String> {
        config.settings["recent_projects"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    }
    pub fn is_backup(&self, path: &Path) -> bool {
        self.backup.as_deref() == Some(path)
    }
    pub fn remember(&mut self, path: &Path) {
        if self.path.is_none()
            || !(path.extension().is_some_and(|v| v.eq_ignore_ascii_case("3mf")) || self.flag("recent_models"))
            || self.is_backup(path)
        {
            return;
        }
        let name = path.to_string_lossy().into_owned();
        self.pending_recent.push(name.clone());
        self.dirty = true;
        Self::prepend(&mut self.config, name);
    }
    pub fn limit_history(&mut self) {
        Self::trim_history(&mut self.config);
    }
    fn trim_history(config: &mut AppConfig) {
        let limit =
            config.settings["app"]["max_recent_count"].as_str().and_then(|v| v.parse::<usize>().ok()).unwrap_or(18);
        if let Some(files) = config.settings["recent_projects"].as_object_mut() {
            let mut remaining = limit;
            files.retain(|_, _| {
                let keep = remaining > 0;
                remaining = remaining.saturating_sub(1);
                keep
            });
        }
    }
    fn prepend(config: &mut AppConfig, name: String) {
        let mut files = Self::recent_files(config);
        files.retain(|v| *v != name);
        files.insert(0, name);
        Self::set_recent(config, files);
    }
    pub fn forget(&mut self, path: Option<&Path>) -> orca_presets::Result<()> {
        self.save_with(|app| {
            let mut files = Self::recent_files(app);
            files.retain(|name| path.is_some_and(|p| p != Path::new(name)));
            Self::set_recent(app, files);
            Ok(())
        })
    }
    fn set_recent(config: &mut AppConfig, files: Vec<String>) {
        config.settings["recent_projects"] = serde_json::Value::Object(
            files
                .into_iter()
                .take(config.settings["app"]["max_recent_count"].as_str().and_then(|v| v.parse().ok()).unwrap_or(18))
                .enumerate()
                .map(|(i, v)| (format!("{:03}", i + 1), json!(v)))
                .collect(),
        );
    }
    /// Drawing the window just to look for a message would keep an idle program busy.
    fn watch_launches(&mut self, ctx: &Context) {
        if self.owner.is_none() || self.watch.is_some() {
            return;
        }
        let Some(dir) = self.path.as_deref().and_then(Path::parent).map(|dir| dir.join("cache")) else { return };
        let alive = Arc::new(());
        let (program, ctx) = (Arc::downgrade(&alive), ctx.clone());
        self.watch = Some(alive);
        std::thread::spawn(move || {
            while program.strong_count() > 0 {
                if launches(&dir).is_ok_and(|messages| !messages.is_empty()) {
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    }
    fn next_launch(&mut self) -> io::Result<Option<Vec<String>>> {
        if self.owner.is_none() || self.last_poll.is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            return Ok(None);
        }
        self.last_poll = Some(Instant::now());
        let Some(dir) = self.path.as_deref().and_then(Path::parent) else { return Ok(None) };
        let mut messages = launches(&dir.join("cache"))?;
        // One invocation is one selection. Leave later launches on disk until
        // any save or multi-file dialog from this one has been answered.
        messages.sort_unstable();
        for (_, path) in messages {
            let mut args = vec![];
            if unescape_strings(&fs::read_to_string(&path)?, &mut args) {
                fs::remove_file(path)?;
                return Ok(Some(args.into_iter().skip(1).collect()));
            }
        }
        Ok(None)
    }
    pub fn save(&mut self) -> orca_presets::Result<()> {
        if self.dirty {
            self.save_with(|_| Ok(()))?;
        }
        Ok(())
    }
    pub fn save_with(
        &mut self,
        edit: impl FnOnce(&mut AppConfig) -> orca_presets::Result<()>,
    ) -> orca_presets::Result<()> {
        if let Some(path) = &self.path {
            self.config = AppConfig::update(path, &self.baseline, |current| {
                for (key, value) in self.config.settings["app"].as_object().unwrap() {
                    if self.baseline["app"][key] != *value {
                        current.settings["app"][key] = value.clone();
                    }
                }
                // The Speed Dial, the camera and what was chosen last have sections of their own.
                for section in [dial::SECTION, device::CAMERA, "recent"] {
                    for (key, value) in self.config.settings[section].as_object().into_iter().flatten() {
                        if self.baseline[section][key] != *value {
                            current.settings[section][key] = value.clone();
                        }
                    }
                }
                for key in self.baseline["app"].as_object().unwrap().keys() {
                    if self.config.settings["app"].get(key).is_none() {
                        current.settings["app"].as_object_mut().unwrap().remove(key);
                    }
                }
                if self.baseline["app"]["max_recent_count"] != self.config.settings["app"]["max_recent_count"] {
                    Self::trim_history(current);
                }
                for name in &self.pending_recent {
                    Self::prepend(current, name.clone());
                }
                edit(current)
            })?;
            self.pending_recent.clear();
            self.baseline = self.config.settings.clone();
            self.dirty = false;
        }
        Ok(())
    }
}

impl App {
    pub(super) fn open_startup_files(&mut self, inputs: &[String], ctx: &Context) {
        if self.desktop.recovery.is_some() {
            self.desktop.startup_files = inputs.to_vec();
        } else {
            self.open_inputs(inputs, ctx);
        }
    }

    // Plater asks about the previous session in a modal dialog. Until it is
    // resolved, edits could neither be backed up nor safely replaced by Restore.
    pub(super) fn restore_backup(&mut self) {
        if let Some(path) = self.desktop.recovery.clone()
            && self.load_3mf(&path, false)
        {
            self.desktop.recovery = None;
        }
    }

    pub(super) fn recovery_pending(&mut self, ctx: &Context) -> bool {
        if let Some(path) = self.desktop.recovery.clone() {
            CentralPanel::default().show(ctx, |_| {});
            Modal::new(Id::new("recover project")).fixed().show(ctx, |ui| {
                crate::controls::title(ui, format!("Orca Slicer - {}", self.tr("Restore")));
                if !self.message.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.message);
                }
                ui.label(self.tr("Previously unsaved items have been detected. Do you want to restore them?"));
                let answer =
                    crate::release_dialogs::dialog_buttons(ui, &[(&self.tr("Yes"), true), (&self.tr("No"), true)], 0);
                if answer == Some(0) {
                    self.restore_backup();
                }
                if answer == Some(1) {
                    match fs::remove_file(&path) {
                        Ok(()) => self.desktop.recovery = None,
                        Err(e) => self.message = e.to_string(),
                    }
                }
            });
            if self.desktop.recovery.is_none() {
                let inputs = std::mem::take(&mut self.desktop.startup_files);
                let warning = std::mem::take(&mut self.message);
                self.open_inputs(&inputs, ctx);
                if !warning.is_empty() {
                    self.message =
                        if self.message.is_empty() { warning } else { format!("{warning}\n{}", self.message) };
                }
                ctx.request_repaint();
            }
            return true;
        }
        false
    }

    pub fn desktop_frame(&mut self, ctx: &Context) {
        if self.desktop.path.is_none() {
            return;
        }
        self.desktop.watch_launches(ctx);
        if self.calibration.is_none() && !self.files.modal() && self.desktop.recovery.is_none() {
            match self.desktop.next_launch() {
                Ok(Some(args)) => {
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    let mut files = vec![];
                    for arg in args {
                        let path = Path::new(&arg);
                        if is_link(&arg) {
                            self.load(path);
                        } else if files::accepted_path(path) && path.is_file() {
                            files.push(PathBuf::from(arg));
                        }
                    }
                    self.import_paths(files, ctx);
                }
                Ok(None) => (),
                Err(e) => self.message = e.to_string(),
            }
        }
        let d = &mut self.desktop;
        let revision = self.editor.revision + self.editor.recipes.revision;
        if d.revision != revision {
            d.revision = revision;
            d.changed = Some(Instant::now());
            d.reslice = d.flag("auto_slice_after_change").then(Instant::now);
        }
        if let Some(t) = d.changed
            && d.flag("backup_switch")
            && d.recovery.is_none()
            && let Some(path) = &d.backup
            && t.elapsed().as_secs() >= d.number("backup_interval", 10).max(1)
            && !self.editor.scene.model.objects.is_empty()
        {
            let result = self.editor.scene.project_snapshot(false, self.settings.bundle.as_ref()).and_then(|bytes| {
                let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
                tmp.write_all(&bytes).map_err(|e| e.to_string())?;
                tmp.persist(path).map_err(|e| e.to_string())?;
                Ok(())
            });
            match result {
                Ok(()) => d.changed = None,
                Err(e) => {
                    self.message = e;
                    d.changed = Some(Instant::now())
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested())
            && let Some((pos, size, max)) = ctx.input(|i| {
                let v = i.viewport();
                Some((v.outer_rect?.min, v.inner_rect?.size(), v.maximized.unwrap_or(false)))
            })
        {
            d.config.settings["app"]["window_mainframe"] = json!(format!(
                "{}; {}; {}; {}; {}",
                pos.x as i32,
                pos.y as i32,
                size.x as i32,
                size.y as i32,
                i32::from(max)
            ));
            d.dirty = true;
            d.log("Window closed");
        }
        if d.reslice.is_some_and(|t| t.elapsed().as_secs() >= d.number("auto_slice_change_delay_seconds", 1))
            && self.job.is_none()
        {
            d.reslice = None;
            if !self.editor.scene.model.objects.is_empty() && !self.preview.external() {
                self.action("slice_plate", ctx);
            }
        }
        // Wake up in time for the next backup or slice.
        let d = &self.desktop;
        let backup = d.changed.filter(|_| {
            d.flag("backup_switch")
                && d.recovery.is_none()
                && d.backup.is_some()
                && !self.editor.scene.model.objects.is_empty()
        });
        let reslice = d.reslice.filter(|_| self.job.is_none());
        for (since, seconds) in [
            (backup, d.number("backup_interval", 10).max(1)),
            (reslice, d.number("auto_slice_change_delay_seconds", 1)),
        ] {
            if let Some(since) = since {
                ctx.request_repaint_after(Duration::from_secs(seconds).saturating_sub(since.elapsed()));
            }
        }
        if let Err(e) = self.desktop.save() {
            self.message = e.to_string()
        }
    }
}

/// Messages of later starts of the program, waiting in the cache folder.
fn launches(cache: &Path) -> io::Result<Vec<(std::time::SystemTime, PathBuf)>> {
    let mut messages = vec![];
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with(".tmp")
            && path.extension().is_some_and(|v| v == "message")
            && entry.file_type()?.is_file()
            && entry.metadata()?.len() <= 1024 * 1024
        {
            messages.push((entry.metadata()?.modified()?, path));
        }
    }
    Ok(messages)
}

#[test]
fn preferences_preserve_independent_selections() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut d = Desktop::default();
    assert!(d.start(dir.path(), &[])?);
    d.save()?;
    let path = dir.path().join("OrcaSlicer.conf");
    let mut other = AppConfig::load(&path)?;
    other.settings["presets"]["machine"] = json!("test");
    other.save(&path)?;
    d.config.settings["app"]["language"] = json!("de_DE");
    d.dirty = true;
    d.save()?;
    let loaded = AppConfig::load(&path)?;
    assert_eq!(loaded.settings["presets"]["machine"], other.settings["presets"]["machine"]);
    assert_eq!(loaded.settings["app"]["language"], d.config.settings["app"]["language"]);
    Ok(())
}

#[test]
fn two_editors_keep_selections_preferences_and_recent_files() -> orca_presets::Result<()> {
    const CHILD_DIR: &str = "ORCA_TEST_SECOND_EDITOR_DIR";
    let mut desktop = Desktop::default();
    if let Some(dir) = std::env::var_os(CHILD_DIR) {
        assert!(desktop.start(Path::new(&dir), &[])?);
        desktop.remember(Path::new("second.3mf"));
        desktop.save_with(|app| {
            let lock = File::options().read(true).write(true).open(Path::new(&dir).join("OrcaSlicer.conf.lock"))?;
            assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
            app.settings["presets"]["machine"] = json!("Second printer");
            app.settings["models"] = json!([{"vendor":"BBL","model":"A1","nozzle_diameter":"0.4"}]);
            app.settings["app"]["backup_interval"] = json!("37");
            Ok(())
        })?;
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    assert!(desktop.start(dir.path(), &[])?);
    desktop.save()?;
    desktop.remember(Path::new("first.3mf"));
    desktop.config.settings["app"]["language"] = json!("de_DE");
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "desktop::two_editors_keep_selections_preferences_and_recent_files"])
        .env(CHILD_DIR, dir.path())
        .status()?;
    assert!(status.success());
    desktop.save()?;
    drop(desktop);
    let mut restarted = Desktop::default();
    assert!(restarted.start(dir.path(), &[])?);
    assert_eq!(restarted.text("language"), "de_DE");
    assert_eq!(restarted.text("backup_interval"), "37");
    assert_eq!(restarted.recent(), ["first.3mf", "second.3mf"]);
    assert_eq!(restarted.config.settings["models"][0]["model"], "A1");
    assert_eq!(restarted.config.settings["presets"]["machine"], "Second printer");
    Ok(())
}

#[test]
fn home_forgets_recent_paths_after_pending_additions() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut desktop = Desktop::default();
    assert!(desktop.start(dir.path(), &[])?);
    desktop.remember(Path::new("a.3mf"));
    desktop.remember(Path::new("b.3mf"));
    desktop.forget(Some(Path::new("a.3mf")))?;
    drop(desktop);
    let mut reopened = Desktop::default();
    assert!(reopened.start(dir.path(), &[])?);
    assert_eq!(reopened.recent(), ["b.3mf"]);
    reopened.remember(Path::new("c.3mf"));
    reopened.forget(None)?;
    assert!(Desktop::recent_files(&AppConfig::load(&dir.path().join("OrcaSlicer.conf"))?).is_empty());
    Ok(())
}

#[test]
fn forwarded_project_waits_for_the_unsaved_work_decision() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut app = App::new(dir.path());
    assert!(app.desktop.start(dir.path(), &[])?);
    app.desktop.config.settings["app"]["single_instance"] = json!("1");
    app.desktop.dirty = true;
    app.desktop.save()?;
    let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj").canonicalize()?;
    app.load(&cube);
    let project = dir.path().join("incoming.3mf");
    app.write_file("save_project_as", &project)?;
    app.editor.command("add_instance")?;
    let send = |args: &[String]| Desktop::default().start(dir.path(), args);
    assert!(!send(&[project.display().to_string()])?);
    let ctx = Context::default();
    let _ = ctx.run(Default::default(), |ctx| app.desktop_frame(ctx));
    assert!(app.files.modal(), "the incoming project must not replace unsaved work");
    assert_eq!(app.editor.scene.model.objects[0].instances.len(), 2);
    assert!(!send(&[cube.display().to_string()])?);
    app.desktop.last_poll = None;
    let _ = ctx.run(Default::default(), |ctx| app.desktop_frame(ctx));
    assert_eq!(app.editor.scene.model.objects.len(), 1);
    assert!(
        fs::read_dir(dir.path().join("cache"))?.flatten().any(|e| e.path().extension().is_some_and(|s| s == "message"))
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn editor_lock_ends_with_owner_even_if_descriptor_was_duplicated() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Desktop::default();
    assert!(first.start(dir.path(), &[]).unwrap());
    let duplicate = first.owner.as_ref().unwrap().0.try_clone().unwrap();
    let mut second = Desktop::default();
    assert!(second.start(dir.path(), &[]).unwrap());
    assert!(second.owner.is_none());
    drop(first);
    let mut restarted = Desktop::default();
    assert!(restarted.start(dir.path(), &[]).unwrap());
    assert!(restarted.owner.is_some());
    drop(duplicate);
}

#[cfg(test)]
#[test]
fn confirmed_close_retires_only_the_current_backup() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cache/unsaved.3mf");
    let ctx = Context::default();
    let mut app = App::new(dir.path());
    assert!(app.desktop.start(dir.path(), &[]).unwrap());
    app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
    assert!(app.dirty());
    app.desktop.config.settings["app"]["backup_switch"] = json!(true);
    app.desktop.config.settings["app"]["backup_interval"] = json!("1");
    let frame = |app: &mut App| {
        let _ = ctx.run(Default::default(), |ctx| app.desktop_frame(ctx));
    };
    frame(&mut app);
    app.desktop.changed = Some(Instant::now() - Duration::from_secs(2));
    frame(&mut app);
    let original = fs::read(&path).unwrap();
    assert!(original.starts_with(b"PK"));
    app.request(files::Next::Close, &ctx);
    assert!(app.files.modal());
    assert_eq!(fs::read(&path).unwrap(), original);
    drop(app);

    // A previous crash backup still awaiting a restore decision is not ours to discard.
    let mut app = App::new(dir.path());
    assert!(app.desktop.start(dir.path(), &[]).unwrap());
    assert_eq!(app.desktop.recovery.as_ref(), Some(&path));
    let launch = ["../../oracle/export/cases/s3913_29/20mm_cube.obj".to_owned()];
    app.open_startup_files(&launch, &ctx);
    assert_eq!(app.desktop.startup_files, launch);
    let mut raw = RawInput::default();
    raw.dropped_files.push(DroppedFile {
        path: Some("../../oracle/export/cases/s3913_29/20mm_cube.obj".into()),
        ..Default::default()
    });
    let _ = ctx.run(raw, |ctx| app.draw(ctx, None));
    assert!(app.editor.scene.model.objects.is_empty(), "drop bypassed the recovery decision");
    assert!(!app.files.modal());
    app.request(files::Next::Close, &ctx);
    assert_eq!(fs::read(&path).unwrap(), original);
    drop(app);

    let mut app = App::new(dir.path());
    assert!(app.desktop.start(dir.path(), &[]).unwrap());
    app.load(&path);
    assert!(app.message.is_empty(), "{}", app.message);
    app.desktop.recovery = None;
    assert!(app.dirty());
    app.desktop.config.settings["app"]["save_project_choise"] = json!("no");
    app.request(files::Next::Close, &ctx);
    assert!(!path.exists(), "discarded project was offered for recovery");
    app.desktop.changed = Some(Instant::now() - Duration::from_secs(20));
    frame(&mut app);
    assert!(!path.exists());
    Ok(())
}

#[test]
fn downloads_folder_falls_back_to_the_users_own() {
    let dir = tempfile::tempdir().unwrap();
    let home = Path::new("/home/a");
    let text = "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Telech\"\n";
    assert_eq!(downloads_line(text, home), Some(home.join("Telech")));
    assert_eq!(downloads_line("", home), None);
    let mut d = Desktop::default();
    d.init_download_path(Some("/own".into()));
    assert_eq!(d.text("download_path"), "/own");
    d.config.settings["app"]["download_path"] = json!(dir.path().to_string_lossy());
    d.init_download_path(Some("/own".into()));
    assert_eq!(d.text("download_path"), dir.path().to_string_lossy());
    d.config.settings["app"]["download_path"] = json!("/not/there");
    d.init_download_path(Some("/own".into()));
    assert_eq!(d.text("download_path"), "/own");
}
