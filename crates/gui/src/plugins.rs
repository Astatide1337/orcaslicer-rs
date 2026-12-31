//! Local packages run only after per-session consent. Python is not sandboxed.
use super::*;
use orca_config::DynamicConfig;
use serde_json::{Value, json};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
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
    key: String,
}

fn state_path(path: &Path) -> PathBuf {
    path.with_file_name(".install_state.json")
}
fn read_state_bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 4 * 1024 * 1024 => {
            fs::read(path).map(Some).map_err(|e| e.to_string())
        }
        Ok(_) => Err("Invalid plugin install state file".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn parse_state(bytes: &[u8]) -> Result<Value> {
    let data: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !data.is_object() {
        return Err("Invalid plugin install state".into());
    }
    Ok(data)
}

fn state(path: &Path) -> Result<Value> {
    read_state_bytes(&state_path(path))?.map_or_else(|| Ok(json!({})), |data| parse_state(&data))
}

fn protect_malformed_state(path: &Path) -> Result<()> {
    let sidecar = state_path(path);
    let Some(bytes) = read_state_bytes(&sidecar)? else { return Ok(()) };
    if parse_state(&bytes).is_ok() {
        return Ok(());
    }
    let backup = sidecar.with_extension("json.corrupt");
    // Preserve a previous backup and leave the current bytes where the user
    // can recover them if a new backup cannot be written.
    let mut copy = fs::File::create_new(&backup).map_err(|e| e.to_string())?;
    if let Err(e) = copy.write_all(&bytes).and_then(|()| copy.sync_all()) {
        drop(copy);
        let _ = fs::remove_file(backup);
        return Err(e.to_string());
    }
    fs::remove_file(sidecar).map_err(|e| e.to_string())
}

fn legacy_threading(grant: &Value) -> bool {
    match grant {
        Value::Bool(value) => *value,
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        _ => false,
    }
}

fn full_access(grant: &Value) -> bool {
    grant.as_bool().unwrap_or(false)
}

fn persist_state(path: &Path, mut data: Value) -> Result<()> {
    if let Some(permissions) = data.get_mut("permissions").and_then(Value::as_object_mut) {
        let threading = permissions.get("threading").is_some_and(legacy_threading);
        let full = permissions.get("full_access").is_some_and(full_access);
        permissions.insert("threading".into(), json!(threading));
        permissions.insert("full_access".into(), json!(full));
    }
    files::replace(&state_path(path), data.to_string().as_bytes())
}

impl Package {
    fn load(path: &Path) -> Result<Self> {
        let state = state(path)?;
        let key = plugin_key(path)?;
        let disabled: Vec<String> = state["capabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .flatten()
            .filter(|(_, v)| v.as_bool() == Some(false))
            .map(|(k, _)| k.clone())
            .collect();
        let mut worker = Worker::start()?;
        let caps = serde_json::from_value(worker.call(json!({"op":"load","path":path,"key":key,"disabled":disabled}))?)
            .map_err(|e| e.to_string())?;
        Ok(Self { worker, caps, disabled, export_only: Default::default(), key })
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

fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("py") || ext.eq_ignore_ascii_case("whl"))
}

fn check_directory(path: &Path) -> Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) {
        Ok(())
    } else {
        Err(format!("Invalid plug-in directory: {}", path.display()))
    }
}

fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    check_directory(root)?;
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
            if file.file_type().map_err(|e| e.to_string())?.is_file() && is_package(&file.path()) {
                files.push(file.path());
            }
        }
        paths.push(if files.len() == 1 { files.remove(0) } else { entry.path() });
    }
    paths.sort();
    Ok(paths)
}

// Local package staging and install-state operations from PluginLoader.cpp
// and PluginFsUtils.cpp. A stage stays private until inspection succeeds.
fn install(root: &Path, path: &Path, overwrite: bool, plugins: &mut Plugins) -> Result<PathBuf> {
    const MAX_PACKAGE: u64 = 64 * 1024 * 1024;
    if !is_package(path) {
        return Err("Select a .py or .whl plugin package.".into());
    }
    check_directory(root)?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_PACKAGE {
        return Err("Expected a regular plug-in package of at most 64 MiB".into());
    }
    let dir = root.join(plugin_key(path)?);
    let existing = match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() && overwrite => true,
        Ok(_) => return Err("Plugin already installed".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.to_string()),
    };
    let stage = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let filename = path.file_name().ok_or("Missing package filename")?;
    let entry = stage.path().join(filename);
    let mut source = fs::File::open(path).map_err(|e| e.to_string())?.take(MAX_PACKAGE + 1);
    let mut dest = fs::File::create_new(&entry).map_err(|e| e.to_string())?;
    if io::copy(&mut source, &mut dest).map_err(|e| e.to_string())? > MAX_PACKAGE {
        return Err("Plug-in package exceeds 64 MiB".into());
    }
    dest.sync_all().map_err(|e| e.to_string())?;
    drop(dest);
    let info = inspect(&entry)?;
    let data = json!({"plugin_name":info["name"],"installed_version":info["version"],"installed_from":"local","enabled":false,"capabilities":[]});
    job::save_new(&state_path(&entry), data.to_string().as_bytes())?;
    if existing {
        let backup = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
        let saved = backup.path().join("package");
        plugins.packages.retain(|path, _| path.parent() != Some(dir.as_path()));
        fs::rename(&dir, &saved).map_err(|e| e.to_string())?;
        if let Err(e) = fs::rename(stage.path(), &dir) {
            if let Err(restore) = fs::rename(&saved, &dir) {
                let backup_path = backup.keep();
                return Err(format!(
                    "{e}. Could not restore the original package ({restore}). Backup: {}",
                    backup_path.display()
                ));
            }
            return Err(e.to_string());
        }
    } else {
        fs::rename(stage.path(), &dir).map_err(|e| e.to_string())?;
    }
    Ok(dir.join(filename))
}

fn inspect(path: &Path) -> Result<Value> {
    if !is_package(path) {
        return Err("Expected exactly one Python script or wheel in the plug-in folder".into());
    }
    Worker::start()?.call(json!({"op":"inspect","path":path}))
}

fn stored_permissions(ui: &mut Ui, permissions: &Value) {
    let Some(grants) = permissions.as_object() else { return };
    ui.collapsing("Stored permissions", |ui| {
        ui.label("These grants are for the original OrcaSlicer runtime.");
        for (name, values) in grants {
            ui.label(name);
            if name == "threading" {
                ui.label(legacy_threading(values).to_string());
                continue;
            }
            if name == "full_access" {
                ui.label(full_access(values).to_string());
                continue;
            }
            for value in values.as_array().into_iter().flatten().filter_map(Value::as_str) {
                let normalized = match name.as_str() {
                    "fs_read" | "fs_readwrite" => {
                        plugin_permissions::filesystem(value, cfg!(windows)).map(str::to_owned)
                    }
                    "network_http" => plugin_permissions::network(value),
                    "network_socket" => plugin_permissions::socket(value),
                    _ => Ok(value.to_owned()),
                };
                match normalized {
                    Ok(display) => {
                        ui.label(display);
                    }
                    Err(error) => {
                        ui.colored_label(ui.visuals().error_fg_color, format!("{value} ({error})"));
                    }
                }
            }
            if let Some(value) = values.as_bool() {
                ui.label(value.to_string());
            }
        }
    });
}

fn write_enabled(path: &Path, enabled: bool) -> Result<()> {
    let mut data = state(path)?;
    if data.get("plugin_name").is_none() {
        let info = inspect(path)?;
        data["plugin_name"] = info["name"].clone();
        data["installed_version"] = info["version"].clone();
        data["installed_from"] = json!("local");
    }
    data["enabled"] = json!(enabled);
    persist_state(path, data)
}

impl Package {
    fn set_capability(&mut self, path: &Path, name: &str, enabled: bool) -> Result<()> {
        let mut data = state(path)?;
        let previous = data.clone();
        data["capabilities"] = Value::Array(
            self.caps
                .keys()
                .map(|cap| json!({(cap): if cap == name { enabled } else { !self.disabled.contains(cap) }}))
                .collect(),
        );
        persist_state(path, data)?;
        if let Err(e) = self.worker.call(json!({"op":"toggle","name":name,"enabled":enabled})) {
            files::replace(&state_path(path), previous.to_string().as_bytes())?;
            return Err(e);
        }
        self.disabled.retain(|cap| cap != name);
        if !enabled {
            self.disabled.push(name.into());
        }
        Ok(())
    }
}

// PluginStatus.hpp and PluginSort.hpp. A descending sort reverses the
// selected column, with ties resolved in ascending catalog order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Status {
    Activated,
    Error,
    RuntimeError,
    Inactive,
    Loading,
}
impl Status {
    fn resolve(loading: bool, error: bool, loaded: bool) -> Self {
        match (loading, error, loaded) {
            (true, _, _) => Self::Loading,
            (_, true, true) => Self::RuntimeError,
            (_, true, false) => Self::Error,
            (_, _, true) => Self::Activated,
            _ => Self::Inactive,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Activated => "Activated",
            Self::Error => "Error",
            Self::RuntimeError => "Runtime error",
            Self::Inactive => "Inactive",
            Self::Loading => "Loading",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Sort {
    #[default]
    None,
    Status,
    Name,
    Source,
    Version,
}

impl Sort {
    fn compare(self, (l, a): (&Row, Status), (r, b): (&Row, Status), descending: bool) -> Ordering {
        let name = || natural(&l.name, &r.name);
        let order = match self {
            Self::None | Self::Source => Ordering::Equal,
            Self::Name => name(),
            Self::Status => a.cmp(&b),
            Self::Version => version_order(l.field("version"), r.field("version")),
        };
        let order = if descending { order.reverse() } else { order };
        order
            .then_with(name)
            .then_with(|| a.cmp(&b))
            .then_with(|| l.field("type").cmp(r.field("type")))
            .then_with(|| l.key.cmp(&r.key))
    }
}

fn natural(lhs: &str, rhs: &str) -> Ordering {
    let (mut lhs, mut rhs) = (lhs.as_bytes(), rhs.as_bytes());
    while let (Some(a), Some(b)) = (lhs.first(), rhs.first()) {
        let order = if a.is_ascii_digit() && b.is_ascii_digit() {
            let (a, left) = lhs.split_at(lhs.iter().take_while(|b| b.is_ascii_digit()).count());
            let (b, right) = rhs.split_at(rhs.iter().take_while(|b| b.is_ascii_digit()).count());
            (lhs, rhs) = (left, right);
            let x = &a[a.iter().take_while(|&&v| v == b'0').count()..];
            let y = &b[b.iter().take_while(|&&v| v == b'0').count()..];
            x.len().cmp(&y.len()).then_with(|| x.cmp(y)).then_with(|| a.len().cmp(&b.len()))
        } else {
            let order = a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase());
            (lhs, rhs) = (&lhs[1..], &rhs[1..]);
            order
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    lhs.len().cmp(&rhs.len())
}

fn version_order(lhs: &str, rhs: &str) -> Ordering {
    match (semver::Version::parse(lhs), semver::Version::parse(rhs)) {
        (Ok(a), Ok(b)) => a.cmp_precedence(&b),
        _ => natural(lhs, rhs),
    }
}

struct Row {
    info: Value,
    name: String,
    key: String,
    error: Option<String>,
    permissions: Value,
}

impl Row {
    fn scan(path: &Path) -> Self {
        let (info, mut error) = match inspect(path) {
            Ok(data) => (data, None),
            Err(error) => (Value::Null, Some(error)),
        };
        let permissions = if is_package(path) {
            match state(path) {
                Ok(mut data) => data["permissions"].take(),
                Err(e) => {
                    error.get_or_insert(e);
                    Value::Null
                }
            }
        } else {
            Value::Null
        };
        let key = plugin_key(path).unwrap_or_default();
        let name = info["name"].as_str().unwrap_or(&key).to_owned();
        Self { info, name, key, error, permissions }
    }

    fn field(&self, key: &str) -> &str {
        self.info[key].as_str().unwrap_or_default()
    }
}

enum Confirmation {
    Enable(PathBuf),
    Reload(PathBuf),
    Delete(PathBuf),
    Overwrite(PathBuf),
}

struct Settings {
    path: PathBuf,
    capability: String,
    input: String,
}

// PluginResolver.cpp distinguishes an absent installation from a disabled
// package/capability, and from a loaded package that lacks the requested cap.
#[derive(Debug, PartialEq)]
enum LocalReference {
    Missing,
    Inactive,
    Broken,
    Active,
}

fn manifest_refs(config: &DynamicConfig) -> impl Iterator<Item = (&str, &str, &str)> {
    config.strings("plugins").unwrap_or_default().iter().filter_map(|entry| {
        let (key, rest) = entry.split_once(';')?;
        let (uuid, capability) = rest.split_once(';')?;
        (!capability.is_empty() && !capability.contains(';')).then_some((key, uuid, capability))
    })
}

#[derive(Default)]
pub struct Plugins {
    packages: BTreeMap<PathBuf, Package>,
    rows: BTreeMap<PathBuf, Row>,
    errors: BTreeMap<PathBuf, String>,
    pub open: bool,
    search: String,
    sort: Sort,
    descending: bool,
    expanded: BTreeSet<PathBuf>,
    confirm: Option<Confirmation>,
    settings: Option<Settings>,
    message: String,
    /// Name of the package installed last.
    installed: Option<String>,
}

/// A capability that a setting may name.
pub struct Capability {
    pub name: String,
    /// The key of its package and the name shown for it.
    pub key: String,
    pub package: String,
}

impl Plugins {
    /// The enabled slicing pipeline capabilities of the loaded packages, by name.
    pub fn pipeline_capabilities(&self) -> Vec<Capability> {
        let mut found: Vec<_> = self
            .packages
            .iter()
            .flat_map(|(path, p)| {
                let package = self.rows.get(path).map_or_else(|| p.key.clone(), |r| r.name.clone());
                p.caps.iter().filter(|(name, kind)| *kind == "SlicingPipeline" && !p.disabled.contains(*name)).map(
                    move |(name, _)| Capability { name: name.clone(), key: p.key.clone(), package: package.clone() },
                )
            })
            .collect();
        found.sort_by(|a, b| (&a.name, &a.key).cmp(&(&b.name, &b.key)));
        found
    }
    pub fn event(&mut self, event: &str, name: &str) {
        for (path, package) in &mut self.packages {
            if let Err(e) = package.worker.call(json!({"op":"event","event":event,"name":name})) {
                self.errors.insert(path.clone(), e.clone());
                self.message = e;
                self.open = true;
            }
        }
    }
    fn local_reference(&self, key: &str, name: &str) -> LocalReference {
        if let Some(package) = self.packages.values().find(|p| p.key == key) {
            if !package.caps.contains_key(name) {
                LocalReference::Broken
            } else if package.disabled.iter().any(|cap| cap == name) {
                LocalReference::Inactive
            } else {
                LocalReference::Active
            }
        } else if self.rows.iter().any(|(path, row)| row.key == key && is_package(path)) {
            LocalReference::Inactive
        } else {
            LocalReference::Missing
        }
    }

    fn resolve(&mut self, config: &DynamicConfig, name: &str) -> Result<&mut Package> {
        let refs: Vec<_> =
            manifest_refs(config).filter_map(|(key, uuid, cap)| (cap == name).then_some((key, uuid))).collect();
        let unavailable = refs.iter().find_map(|(key, uuid)| {
            if !uuid.is_empty() {
                return Some(format!("Cloud plug-in unavailable: {uuid} ({name})"));
            }
            let reason = match self.local_reference(key, name) {
                LocalReference::Missing => "Plugin not installed",
                LocalReference::Inactive => "Plugin or capability is inactive",
                LocalReference::Broken => "Plugin does not provide the capability",
                LocalReference::Active => return None,
            };
            Some(format!("{reason}: {key} ({name})"))
        });
        let mut selected = self
            .packages
            .values_mut()
            .filter(|p| refs.is_empty() || refs.iter().any(|(key, uuid)| uuid.is_empty() && p.key == *key))
            .filter(|p| {
                p.caps.get(name).is_some_and(|v| v == "SlicingPipeline") && !p.disabled.iter().any(|s| s == name)
            });
        let p = selected.next().ok_or_else(|| unavailable.unwrap_or_else(|| format!("Plugin not loaded: {name}")))?;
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
    /// The step `psGCodePostProcess` of the slicing-pipeline plug-ins.
    pub fn process(&mut self, path: &Path, output: &str, config: &DynamicConfig, cat: &Language) -> Result<()> {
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
            p.execute(name, json!({"path":path,"output_name":output,"config":values})).map_err(|e| {
                let e = e.strip_prefix(&format!("{name}: ")).unwrap_or(&e).to_owned();
                cat.tr("Post-processing plugin %1% failed.\nError: %2%").replace("%1%", name).replace("%2%", &e)
            })?;
            if !path.is_file() {
                let text = "Post-processing plugin %1% failed.\n\nThe post-processing plugin is expected to modify the G-code file %2% in place, but the G-code file was deleted.\nPlease check the plugin implementation.\n";
                return Err(cat.tr(text).replace("%1%", name).replace("%2%", &path.display().to_string()));
            }
        }
        Ok(())
    }
}

impl Plugins {
    fn refresh(&mut self, root: &Path) -> Result<()> {
        fs::create_dir_all(root).map_err(|e| e.to_string())?;
        self.rows = discover(root)?
            .into_iter()
            .map(|path| {
                let row = Row::scan(&path);
                (path, row)
            })
            .collect();
        let mut duplicates = BTreeMap::new();
        for row in self.rows.values() {
            *duplicates.entry(row.key.clone()).or_insert(0) += 1;
        }
        for row in self.rows.values_mut().filter(|r| duplicates[&r.key] > 1) {
            row.error = Some(format!("Duplicate plug-in key: {}", row.key));
        }
        self.packages.retain(|path, _| self.rows.get(path).is_some_and(|r| r.error.is_none()));
        self.errors.retain(|path, _| self.rows.contains_key(path));
        Ok(())
    }

    fn activate(&mut self, path: &Path, reload: bool) -> Result<()> {
        let old = self.packages.remove(path);
        let stay_active = !reload || old.is_some();
        let export_only = old.map(|p| p.export_only.clone()).unwrap_or_default();
        let outcome = (|| {
            let folder = path.parent().ok_or("Missing package folder")?;
            check_directory(folder)?;
            check_directory(folder.parent().ok_or("Missing plug-in directory")?)?;
            let key = plugin_key(path)?;
            if self.rows.values().filter(|row| row.key == key).count() > 1 {
                return Err(format!("Duplicate plug-in key: {key}"));
            }
            protect_malformed_state(path)?;
            let mut package = Package::load(path)?;
            if stay_active {
                write_enabled(path, true)?;
                package.export_only = export_only;
                self.packages.insert(path.to_owned(), package);
            }
            Ok(())
        })();
        if outcome.is_err() {
            // Keep any readable grants when registration fails.
            let _ = write_enabled(path, false);
        }
        outcome
    }

    fn confirm_action(&mut self, ctx: &Context, root: &Path) -> Result<()> {
        let Some(action) = self.confirm.take() else { return Ok(()) };
        let (question, button) = match &action {
            Confirmation::Enable(_) => (
                "This plug-in will run with full access to your account. Only continue if you trust it.",
                "Trust and load",
            ),
            Confirmation::Reload(_) => {
                ("Reloading runs the code currently on disk. Only continue if you trust it.", "Reload")
            }
            Confirmation::Delete(_) => ("This permanently removes the plug-in folder.", "Delete"),
            Confirmation::Overwrite(_) => {
                ("The package is already installed. Overwrite the existing plug-in?", "Overwrite")
            }
        };
        let mut accepted = false;
        let modal = Modal::new(Id::new("plugin confirmation")).show(ctx, |ui| {
            crate::controls::title(ui, button);
            ui.label(question);
            crate::controls::answers(ui, |ui| {
                accepted = crate::controls::main(ui, true, button).clicked();
                if crate::controls::other(ui, true, "Cancel").clicked() {
                    ui.close();
                }
            });
        });
        if !accepted {
            if !modal.should_close() {
                self.confirm = Some(action);
            }
            return Ok(());
        }
        match action {
            Confirmation::Enable(path) | Confirmation::Reload(path) => {
                let reload = button == "Reload";
                let result = self.activate(&path, reload);
                match &result {
                    Ok(()) => {
                        self.errors.remove(&path);
                        if reload {
                            self.rows.insert(path.clone(), Row::scan(&path));
                        }
                        self.expanded.insert(path);
                        self.message = if reload { "Reloaded" } else { "Activated" }.into();
                    }
                    Err(e) => {
                        self.errors.insert(path, e.clone());
                    }
                }
                result
            }
            Confirmation::Delete(path) => {
                let folder = if is_package(&path) { path.parent().ok_or("Missing package folder")? } else { &path };
                check_directory(root)?;
                if folder.parent() != Some(root) || !self.rows.contains_key(&path) {
                    return Err("Refusing to delete outside the local plug-in directory".into());
                }
                check_directory(folder)?;
                if self.packages.contains_key(&path) {
                    write_enabled(&path, false)?;
                    self.packages.remove(&path);
                }
                fs::remove_dir_all(folder).map_err(|e| e.to_string())?;
                self.expanded.remove(&path);
                self.message = "Deleted plug-in".into();
                self.refresh(root)
            }
            Confirmation::Overwrite(source) => self.install_file(root, &source, true),
        }
    }

    fn install_file(&mut self, root: &Path, source: &Path, overwrite: bool) -> Result<()> {
        let path = install(root, source, overwrite, self)?;
        self.refresh(root)?;
        self.installed = Some(self.rows.get(&path).map(|r| r.name.clone()).unwrap_or_default());
        self.expanded.insert(path);
        self.message = "Installed plug-in".into();
        Ok(())
    }

    fn edit_settings(&mut self, ctx: &Context) {
        let Some(mut settings) = self.settings.take() else { return };
        let mut close = false;
        let modal = Modal::new(Id::new("capability settings")).show(ctx, |ui| {
            crate::controls::title(ui, format!("{} settings", settings.capability));
            ui.add(TextEdit::multiline(&mut settings.input).desired_width(420.).code_editor());
            crate::controls::answers(ui, |ui| {
                let save = crate::controls::main(ui, true, "Save").clicked();
                let restore = crate::controls::other(ui, true, "Restore defaults").clicked();
                if save || restore {
                    let result = (|| {
                        let package = self.packages.get_mut(&settings.path).ok_or("Plug-in is inactive")?;
                        let req = if restore {
                            json!({"op":"restore_config","name":settings.capability})
                        } else {
                            let input: Value = serde_json::from_str(&settings.input).map_err(|e| e.to_string())?;
                            json!({"op":"save_config","name":settings.capability,"config":input})
                        };
                        package.worker.call(req)
                    })();
                    match result {
                        Ok(_) => {
                            self.message = "Settings saved".into();
                            close = true;
                        }
                        Err(e) => self.message = e,
                    }
                }
                if crate::controls::other(ui, true, "Cancel").clicked() {
                    close = true;
                }
            });
            ui.label(&self.message);
        });
        if !close && !modal.should_close() {
            self.settings = Some(settings);
        }
    }
}

/// PluginsDialog.cpp uses this base when no OrcaCloud agent overrides it.
pub(super) fn open_plugin_hub(ctx: &Context) {
    ctx.open_url(OpenUrl::new_tab("https://cloud.orcaslicer.com/app/plugins/plugin-hub"));
}

impl App {
    /// GUI_App::refresh_plugins, for the packages on this computer.
    pub fn refresh_plugins(&mut self) {
        let Some(root) = self.plugin_folder() else { return };
        match self.plugins.refresh(&root) {
            Ok(()) => self.notices.regular(self.cat.tr("Plugins refreshed.").into()),
            Err(e) => self.notices.error(self.cat.tr("Failed to refresh plugins: %s").replace("%s", &e)),
        }
    }
    /// GUI_App::install_local_plugin: no plug-in window, the outcome is a notification.
    pub fn install_local_plugin(&mut self) {
        let Some(root) = self.plugin_folder() else { return };
        let result = dialog::Chooser::new(self.cat.tr("Select plugin package"))
            .kind("Plugin files")
            .pick("*.py *.whl *.PY *.WHL")
            .and_then(|source| {
                let Some(source) = source else { return Ok(None) };
                if fs::symlink_metadata(root.join(plugin_key(&source)?)).is_ok_and(|m| m.is_dir()) {
                    self.plugins.confirm = Some(Confirmation::Overwrite(source));
                    return Ok(None);
                }
                self.plugins.install_file(&root, &source, false)?;
                Ok(Some(()))
            });
        self.report_install(result);
    }
    fn report_install(&mut self, result: Result<Option<()>>) {
        match result {
            Ok(None) => {}
            Ok(Some(())) => {
                let name = self.plugins.installed.take().unwrap_or_default();
                self.notices.regular(self.cat.tr("Installed \"%s\".").replace("%s", &name));
            }
            Err(e) => {
                self.desktop.record("error", &format!("Plugin package installation failed: {e}"));
                let text = "Failed to install plugin package. See the log for details.";
                self.notices.error(self.cat.tr(text).into());
            }
        }
    }
    fn plugin_folder(&self) -> Option<PathBuf> {
        self.desktop.path.as_deref().and_then(Path::parent).map(|dir| dir.join("orca_plugins"))
    }
    pub fn open_plugins(&mut self) {
        self.plugins.open = true;
        if let Some(root) = self.desktop.path.as_deref().and_then(Path::parent).map(|dir| dir.join("orca_plugins"))
            && let Err(e) = self.plugins.refresh(&root)
        {
            self.plugins.message = e;
        }
    }

    pub fn plugin_dialog(&mut self, ctx: &Context) {
        if !self.plugins.open {
            if self.plugins.confirm.is_some()
                && let Some(root) = self.plugin_folder()
            {
                self.plugins.installed = None;
                let result = self.plugins.confirm_action(ctx, &root);
                let done = self.plugins.installed.is_some();
                self.report_install(result.map(|()| done.then_some(())));
            }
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
        Window::new(tr("Plugins")).open(&mut open).default_pos([32., 88.]).default_width(640.).vscroll(true).show(
            ctx,
            |ui| {
                ui.horizontal(|ui| {
                    if ui.button(tr("Install plugin")).clicked() {
                        open_plugin_hub(ctx);
                    }
                    if ui.button(tr("Install local plugin")).clicked() {
                        let result = (|| {
                            let Some(source) = dialog::Chooser::new(self.cat.tr("Select plugin package"))
                                .kind("Plugin files")
                                .pick("*.py *.whl *.PY *.WHL")?
                            else {
                                return Ok(());
                            };
                            if fs::symlink_metadata(root.join(plugin_key(&source)?)).is_ok_and(|m| m.is_dir()) {
                                plugins.confirm = Some(Confirmation::Overwrite(source));
                                Ok(())
                            } else {
                                plugins.install_file(&root, &source, false)
                            }
                        })();
                        if let Err(e) = result {
                            plugins.message = e;
                        }
                    }
                    if ui.button(tr("Refresh")).clicked()
                        && let Err(e) = plugins.refresh(&root)
                    {
                        plugins.message = e;
                    }
                    ui.add(TextEdit::singleline(&mut plugins.search).hint_text(tr("Search plugins")));
                });
                ui.horizontal(|ui| {
                    for (sort, label) in [
                        (Sort::Name, "Name"),
                        (Sort::Source, "Source"),
                        (Sort::Status, "Status"),
                        (Sort::Version, "Version"),
                    ] {
                        let selected = plugins.sort == sort;
                        let label = if selected {
                            format!("{} {}", tr(label), if plugins.descending { "↓" } else { "↑" })
                        } else {
                            tr(label)
                        };
                        if ui.selectable_label(selected, label).clicked() {
                            if !selected {
                                plugins.sort = sort;
                                plugins.descending = false;
                            } else if plugins.descending {
                                plugins.sort = Sort::None;
                            } else {
                                plugins.descending = true;
                            }
                        }
                    }
                });
                let query = plugins.search.trim().to_lowercase();
                let mut rows = plugins
                    .rows
                    .iter()
                    .filter_map(|(path, row)| {
                        let package = plugins.packages.get(path);
                        let found = query.is_empty()
                            || [&row.name, row.field("description"), row.field("author"), row.field("type")]
                                .iter()
                                .any(|text| text.to_lowercase().contains(&query))
                            || package.is_some_and(|p| p.caps.keys().any(|cap| cap.to_lowercase().contains(&query)));
                        found.then_some((
                            path.clone(),
                            Status::resolve(
                                false,
                                row.error.is_some() || plugins.errors.contains_key(path),
                                package.is_some(),
                            ),
                        ))
                    })
                    .collect::<Vec<_>>();
                rows.sort_by(|(left, a), (right, b)| {
                    let (l, r) = (&plugins.rows[left], &plugins.rows[right]);
                    plugins.sort.compare((l, *a), (r, *b), plugins.descending)
                });
                if rows.is_empty() {
                    ui.label(tr("No plugins found"));
                }
                for (path, status) in rows {
                    let row = &plugins.rows[&path];
                    ui.separator();
                    let mut showing = plugins.expanded.contains(&path);
                    let mut active = plugins.packages.contains_key(&path);
                    ui.push_id(&path, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(showing, format!("{} {}", if showing { "-" } else { "+" }, row.name))
                                .clicked()
                            {
                                showing = !showing;
                                if showing {
                                    plugins.expanded.insert(path.clone());
                                } else {
                                    plugins.expanded.remove(&path);
                                }
                            }
                            ui.label(tr("Local"));
                            ui.label(tr(status.label()));
                            ui.label(row.field("version"));
                            if ui
                                .add_enabled(row.error.is_none() || active, Checkbox::new(&mut active, tr("Enabled")))
                                .changed()
                            {
                                if active {
                                    plugins.confirm = Some(Confirmation::Enable(path.clone()));
                                } else {
                                    match write_enabled(&path, false) {
                                        Ok(()) => {
                                            plugins.packages.remove(&path);
                                            plugins.errors.remove(&path);
                                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                                            plugins.message = tr("Deactivated \"%s\".").replace("%s", &name);
                                        }
                                        Err(e) => plugins.message = e,
                                    }
                                }
                            }
                        });
                        if let Some(error) = row.error.as_ref().or_else(|| plugins.errors.get(&path)) {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        if !showing {
                            return;
                        }
                        if !row.field("description").is_empty() {
                            ui.label(row.field("description"));
                        }
                        if !row.field("author").is_empty() {
                            ui.label(format!("{} {}", tr("Author"), row.field("author")));
                        }
                        ui.horizontal(|ui| {
                            if ui.add_enabled(is_package(&path), Button::new(tr("Reload"))).clicked() {
                                plugins.confirm = Some(Confirmation::Reload(path.clone()));
                            }
                            if ui.button(tr("Delete Plugin")).clicked() {
                                plugins.confirm = Some(Confirmation::Delete(path.clone()));
                            }
                        });
                        stored_permissions(ui, &row.permissions);
                        let Some(p) = plugins.packages.get_mut(&path) else { return };
                        for (name, kind) in p.caps.clone() {
                            ui.push_id(&name, |ui| {
                                ui.horizontal(|ui| {
                                    let mut enabled = !p.disabled.contains(&name);
                                    if crate::controls::tick(ui, &mut enabled, &name).changed()
                                        && let Err(e) = p.set_capability(&path, &name, enabled)
                                    {
                                        plugins.message = e;
                                    }
                                    if ui.button(tr("Settings")).clicked() {
                                        match p.worker.call(json!({"op":"get_config","name":name})) {
                                            Ok(value) => {
                                                plugins.message.clear();
                                                plugins.settings = Some(Settings {
                                                    path: path.clone(),
                                                    capability: name.clone(),
                                                    input: serde_json::to_string_pretty(&value).unwrap_or_default(),
                                                });
                                            }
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
                                })
                            });
                        }
                    });
                }
                ui.label(&plugins.message);
            },
        );
        plugins.open = open;
        if let Err(e) = plugins.confirm_action(ctx, &root) {
            plugins.message = e;
        }
        plugins.edit_settings(ctx);
        if changed
            && let Err(e) = self.editor.configure_fields(|s| {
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
    let cat = Language::load(Path::new("."), "en").unwrap();
    let mut plugins = Plugins::default();
    let path = install(root, &source, false, &mut plugins).unwrap();
    assert_eq!(discover(root).unwrap(), std::slice::from_ref(&path));
    assert!(!path.with_file_name("loaded").exists());
    assert!(install(root, &source, false, &mut plugins).is_err());
    let mut config = DynamicConfig::full_print_config();
    config.set("slicing_pipeline_plugin", orca_config::Value::Strings(vec!["Mark".into()])).unwrap();
    let file = root.join("slice.gcode");
    fs::write(&file, "G1 X1\n").unwrap();
    assert!(plugins.process(&file, "slice.gcode", &config, &cat).is_err());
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
    assert!(plugins.process(&file, "slice.gcode", &config, &cat).is_err());
    config.set("plugins", orca_config::Value::Strings(vec!["Test_Package;;Mark".into()])).unwrap();
    plugins.process(&file, "slice.gcode", &config, &cat).unwrap();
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

#[cfg(test)]
#[path = "plugins_tests.rs"]
mod tests;
