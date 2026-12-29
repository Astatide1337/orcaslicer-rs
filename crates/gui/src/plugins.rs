//! Local packages run only after per-session consent. Python is not sandboxed.
use super::*;
use orca_config::DynamicConfig;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
type Reply = mpsc::Receiver<Result<Value>>;

struct Worker {
    child: Child,
    requests: mpsc::Sender<(Value, mpsc::Sender<Result<Value>>)>,
}
impl Worker {
    fn start() -> Result<Self> {
        let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
            .args(["-I", "-X", "utf8", "-B", "-u", "-c", include_str!("plugin_worker.py")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (requests, receiver) = mpsc::channel::<(Value, mpsc::Sender<Result<Value>>)>();
        std::thread::spawn(move || {
            for (request, reply) in receiver {
                let mut line = String::new();
                let response = writeln!(input, "{request}")
                    .and_then(|_| output.by_ref().take(4 * 1024 * 1024).read_line(&mut line))
                    .map_err(|e| e.to_string())
                    .and_then(|_| serde_json::from_str::<Value>(&line).map_err(|e| e.to_string()));
                if reply.send(response).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, requests })
    }
    fn send(&self, req: Value) -> Result<Reply> {
        let (tx, rx) = mpsc::channel();
        self.requests.send((req, tx)).map_err(|_| "Python worker stopped")?;
        Ok(rx)
    }
    fn call(&mut self, req: Value) -> Result<Value> {
        let Ok(response) = self.send(req)?.recv_timeout(Duration::from_secs(10)) else {
            let _ = self.child.kill();
            return Err("Python worker did not respond".into());
        };
        let mut response = response?;
        if let Some(error) = response["error"].as_str() {
            return Err(error.to_owned());
        }
        if response.get("result").is_none() {
            return Err("Invalid plugin response".into());
        }
        Ok(response["result"].take())
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(rx) = self.send(json!({"op":"unload"})) {
            let _ = rx.recv_timeout(Duration::from_secs(1));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Package {
    worker: Worker,
    caps: BTreeMap<String, String>,
    disabled: Vec<String>,
    export_only: std::collections::BTreeSet<String>,
    name: String,
    key: String,
}

fn state_path(path: &Path) -> PathBuf {
    path.with_file_name(".install_state.json")
}
fn state(path: &Path) -> Result<Value> {
    let path = state_path(path);
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(json!({}));
    }
    let data: Value = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if !data.is_object()
        || data.get("capabilities").is_some_and(|a| {
            a.as_array().is_none_or(|rows| {
                rows.iter()
                    .any(|row| row.as_object().is_none_or(|r| r.len() != 1 || !r.values().all(Value::is_boolean)))
            })
        })
    {
        return Err("Invalid plugin install state".into());
    }
    Ok(data)
}
impl Package {
    fn load(path: &Path) -> Result<Self> {
        let state = state(path)?;
        let key = plugin_key(path)?;
        let disabled: Vec<String> = state["capabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|row| row.as_object().unwrap())
            .filter(|(_, v)| v.as_bool() == Some(false))
            .map(|(k, _)| k.clone())
            .collect();
        let mut worker = Worker::start()?;
        let info = worker.call(json!({"op":"inspect","path":path}))?;
        let caps = serde_json::from_value(worker.call(json!({"op":"load","path":path,"key":key,"disabled":disabled}))?)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            worker,
            caps,
            disabled,
            export_only: Default::default(),
            key,
            name: info["name"].as_str().unwrap_or_default().to_owned(),
        })
    }
    fn execute(&mut self, name: &str, mut req: Value) -> Result<String> {
        req["op"] = json!("execute");
        req["name"] = json!(name);
        req["version"] = json!(env!("CARGO_PKG_VERSION"));
        let result = self.worker.call(req)?;
        let message = result["message"].as_str().unwrap_or_default();
        match result["status"].as_str() {
            Some("Success" | "Skipped") => Ok(format!("{name}: {} {message}", result["status"].as_str().unwrap())),
            _ => Err(format!("{name}: {message}")),
        }
    }
}

fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.')
            || name.starts_with("__")
            || matches!(name.as_ref(), "_subscribed" | "plugin_data")
            || !entry.file_type().map_err(|e| e.to_string())?.is_dir()
        {
            continue;
        }
        let mut files = Vec::new();
        for file in fs::read_dir(entry.path()).map_err(|e| e.to_string())? {
            let file = file.map_err(|e| e.to_string())?;
            if file.file_type().map_err(|e| e.to_string())?.is_file()
                && matches!(file.path().extension().and_then(|s| s.to_str()), Some("py" | "whl"))
            {
                files.push(file.path());
            }
        }
        if files.len() == 1 {
            paths.push(files.remove(0))
        }
    }
    paths.sort();
    Ok(paths)
}

fn install(root: &Path, path: &Path) -> Result<PathBuf> {
    if !matches!(path.extension().and_then(|s| s.to_str()), Some("py" | "whl")) {
        return Err("Expected a Python script or wheel".into());
    }
    let key = plugin_key(path)?;
    let dir = root.join(key);
    let stage = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let entry = stage.path().join(path.file_name().unwrap());
    job::save_new(&entry, &fs::read(path).map_err(|e| e.to_string())?)?;
    let info = Worker::start()?.call(json!({"op":"inspect","path":entry}))?;
    let data = json!({"plugin_name":info["name"],"installed_version":info["version"],"installed_from":"local","enabled":false,"capabilities":[]});
    job::save_new(&state_path(&entry), data.to_string().as_bytes())?;
    if dir.try_exists().map_err(|e| e.to_string())? {
        return Err("Plugin already installed".into());
    }
    fs::rename(stage.path(), &dir).map_err(|e| e.to_string())?;
    Ok(dir.join(path.file_name().unwrap()))
}

#[derive(Default)]
pub struct Plugins {
    packages: BTreeMap<PathBuf, Package>,
    paths: Vec<PathBuf>,
    pub open: bool,
    source: String,
    message: String,
}

impl Plugins {
    pub fn event(&mut self, event: &str, name: &str) {
        for package in self.packages.values_mut() {
            if let Err(e) = package.worker.call(json!({"op":"event","event":event,"name":name})) {
                self.message = e;
                self.open = true;
            }
        }
    }
    fn resolve(&mut self, config: &DynamicConfig, name: &str) -> Result<&mut Package> {
        let refs: Vec<_> = config
            .strings("plugins")
            .unwrap_or_default()
            .iter()
            .filter_map(|r| {
                let (key, rest) = r.split_once(';')?;
                let (uuid, cap) = rest.split_once(';')?;
                (cap == name).then_some((key, uuid))
            })
            .collect();
        let mut selected = self
            .packages
            .values_mut()
            .filter(|p| refs.is_empty() || refs.iter().any(|(key, uuid)| uuid.is_empty() && p.key == *key))
            .filter(|p| {
                p.caps.get(name).is_some_and(|v| v == "SlicingPipeline") && !p.disabled.iter().any(|s| s == name)
            });
        let p = selected.next().ok_or_else(|| format!("Plugin not loaded: {name}"))?;
        if selected.next().is_some() {
            return Err(format!("Ambiguous plugin: {name}"));
        }
        if !p.export_only.contains(name) {
            return Err(format!(
                "Select G-code post-processing in Plugins for {name}. Geometry hooks are unsupported."
            ));
        }
        Ok(p)
    }
    // The GUI owns the export hook. Keep it on the document for saving and
    // export, but send only geometry work to the private CLI subprocess.
    pub fn prepare_slice(&mut self, snapshot: &mut DynamicConfig) -> Result<()> {
        let names = snapshot.strings("slicing_pipeline_plugin").unwrap_or_default();
        if !names.is_empty() {
            for name in names.iter().filter(|s| !s.is_empty()) {
                self.resolve(snapshot, name)?;
            }
            snapshot
                .set("slicing_pipeline_plugin", orca_config::Value::Strings(Vec::new()))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn process(&mut self, path: &Path, output: &Path, config: &DynamicConfig) -> Result<()> {
        let names = config.strings("slicing_pipeline_plugin").unwrap_or_default();
        if names.is_empty() {
            return Ok(());
        }
        let mut values = json!({});
        for (k, v) in config.iter() {
            if !k.starts_with("printhost_")
                && !k.starts_with("print_host")
                && !k.contains("password")
                && !k.contains("token")
            {
                values[k] = json!(v.serialize().map_err(|e| e.to_string())?);
            }
        }
        for name in names.iter().filter(|s| !s.is_empty()) {
            let p = self.resolve(config, name)?;
            p.execute(name, json!({"path":path,"output_name":output,"config":values}))?;
            if !path.is_file() {
                return Err(format!("{name} deleted the G-code file"));
            }
        }
        Ok(())
    }
}

impl App {
    pub fn open_plugins(&mut self) {
        self.plugins.open = true;
        if let Some(root) = self.desktop.path.as_deref().and_then(Path::parent).map(|dir| dir.join("orca_plugins")) {
            match fs::create_dir_all(&root).map_err(|e| e.to_string()).and_then(|()| discover(&root)) {
                Ok(paths) => self.plugins.paths = paths,
                Err(err) => self.plugins.message = err,
            }
        }
    }

    pub fn plugin_dialog(&mut self, ctx: &Context) {
        if !self.plugins.open {
            return;
        }
        let Some(root) = self.desktop.path.as_deref().and_then(Path::parent).map(|dir| dir.join("orca_plugins")) else {
            return;
        };
        let mut open = true;
        let mut pipeline = self.editor.scene.config.strings("slicing_pipeline_plugin").unwrap_or_default().to_vec();
        let mut manifest = self.editor.scene.config.strings("plugins").unwrap_or_default().to_vec();
        let mut changed = false;
        let plugins = &mut self.plugins;
        let tr = |s| self.cat.tr(s).to_string();
        Window::new(tr("Plugins")).open(&mut open).default_width(540.).vscroll(true).show(ctx, |ui| {
            ui.label(root.display().to_string());
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut plugins.source).hint_text(tr("Python script or wheel path")));
                if ui.button(tr("Install")).clicked() {
                    match install(&root, Path::new(plugins.source.trim())) {
                        Ok(path) => {
                            plugins.paths.push(path);
                            plugins.source.clear();
                            plugins.message.clear();
                        }
                        Err(e) => plugins.message = e,
                    }
                }
            });
            ui.label(tr(
                "Load only trusted scripts. They run with full access to your account until unloaded or you exit.",
            ));
            for path in &plugins.paths {
                ui.separator();
                ui.label(path.strip_prefix(&root).unwrap_or(path).display().to_string());
                if !plugins.packages.contains_key(path) {
                    if ui.button(tr("Trust and load")).clicked() {
                        match Package::load(path) {
                            Ok(p) => {
                                plugins.packages.insert(path.clone(), p);
                                plugins.message.clear();
                            }
                            Err(e) => plugins.message = e,
                        }
                    }
                    continue;
                }
                if ui.button(tr("Unload")).clicked() {
                    plugins.packages.remove(path);
                    continue;
                }
                let p = plugins.packages.get_mut(path).unwrap();
                ui.strong(&p.name);
                let mut reload = false;
                for (name, kind) in p.caps.clone() {
                    ui.horizontal(|ui| {
                        let mut enabled = !p.disabled.contains(&name);
                        if ui.checkbox(&mut enabled, &name).changed() {
                            let result = state(path).and_then(|mut data| {
                                data["capabilities"] = Value::Array(
                                    p.caps
                                        .keys()
                                        .map(|key| json!({(key):if key==&name{enabled}else{!p.disabled.contains(key)}}))
                                        .collect(),
                                );
                                files::replace(&state_path(path), data.to_string().as_bytes())
                            });
                            match result {
                                Ok(()) => reload = true,
                                Err(e) => plugins.message = e,
                            }
                        }
                        if kind == "Script" && ui.add_enabled(enabled, Button::new(tr("Run"))).clicked() {
                            plugins.message = p.execute(&name, json!({})).unwrap_or_else(|e| e);
                        } else if kind == "SlicingPipeline" {
                            let mut active = pipeline.contains(&name) && p.export_only.contains(&name);
                            if ui
                                .add_enabled(
                                    enabled || active,
                                    Checkbox::new(&mut active, tr("G-code post-processing only")),
                                )
                                .changed()
                            {
                                p.export_only.remove(&name);
                                pipeline.retain(|s| s != &name);
                                manifest.retain(|r| r.rsplit_once(';').is_none_or(|(_, cap)| cap != name));
                                if active {
                                    p.export_only.insert(name.clone());
                                    manifest.push(format!("{};;{name}", p.key));
                                    pipeline.push(name.clone());
                                }
                                changed = true;
                            }
                        }
                    });
                }
                if reload {
                    plugins.packages.remove(path);
                    plugins.message = tr("Load again to apply changes");
                }
            }
            ui.label(&plugins.message);
        });
        plugins.open = open;
        if changed
            && let Err(e) = self.editor.edit(|s| {
                s.config.set("plugins", orca_config::Value::Strings(manifest)).map_err(|e| e.to_string())?;
                s.config
                    .set("slicing_pipeline_plugin", orca_config::Value::Strings(pipeline))
                    .map_err(|e| e.to_string())
            })
        {
            plugins.message = e;
        }
    }
}

#[test]
fn script_and_pipeline_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = root.join("Test Package.py");
    fs::write(&source, include_str!("../../../oracle/plugins/fixture.py")).unwrap();
    let path = install(root, &source).unwrap();
    assert_eq!(discover(root).unwrap(), std::slice::from_ref(&path));
    assert!(!path.with_file_name("loaded").exists());
    assert!(install(root, &source).is_err());
    let mut plugins = Plugins::default();
    let mut config = DynamicConfig::full_print_config();
    config.set("slicing_pipeline_plugin", orca_config::Value::Strings(vec!["Mark".into()])).unwrap();
    let file = root.join("slice.gcode");
    fs::write(&file, "G1 X1\n").unwrap();
    assert!(plugins.process(&file, &file, &config).is_err());
    plugins.packages.insert(path.clone(), Package::load(&path).unwrap());
    let mut snapshot = config.clone();
    assert!(plugins.prepare_slice(&mut snapshot).is_err());
    plugins.packages.get_mut(&path).unwrap().export_only.insert("Mark".into());
    plugins.prepare_slice(&mut snapshot).unwrap();
    assert!(snapshot.strings("slicing_pipeline_plugin").unwrap().is_empty());
    assert_eq!(config.strings("slicing_pipeline_plugin").unwrap(), ["Mark"]);
    plugins.event("ProjectOpened", "cube.3mf");
    let echo = plugins.packages.get_mut(&path).unwrap().execute("Echo", json!({})).unwrap();
    assert!(echo.contains("cube.3mf"));
    config.set("plugins", orca_config::Value::Strings(vec!["Other;;Mark".into()])).unwrap();
    assert!(plugins.process(&file, &file, &config).is_err());
    config.set("plugins", orca_config::Value::Strings(vec!["Test_Package;;Mark".into()])).unwrap();
    plugins.process(&file, &file, &config).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "G1 X1\n; processed");
    drop(plugins);
    assert!(path.with_file_name("unloaded").is_file());
    fs::write(state_path(&path), r#"{"capabilities":[{"Echo":false}]}"#).unwrap();
    assert!(Package::load(&path).unwrap().execute("Echo", json!({})).is_err());
    fs::write(state_path(&path), "{").unwrap();
    assert!(Package::load(&path).is_err());
}

fn plugin_key(path: &Path) -> Result<String> {
    let mut key = String::new();
    for c in path.file_stem().ok_or("Missing file name")?.to_string_lossy().chars() {
        if c.is_ascii_alphanumeric() || "._-".contains(c) {
            key.push(c)
        } else if !key.ends_with('_') {
            key.push('_')
        }
    }
    if key.is_empty()
        || key.starts_with('.')
        || key.starts_with("__")
        || matches!(key.as_str(), "plugin_data" | "_subscribed")
    {
        return Err("Invalid package name".into());
    }
    Ok(key)
}
