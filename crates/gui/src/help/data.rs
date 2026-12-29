//! Local diagnostics and export formats from TroubleshootDialog.cpp.
use super::*;
use orca_config::Value;
use orca_presets::{Kind, Preset, PresetBundle};
use serde_json::{Map, Value as Json, json};
use std::{collections::BTreeSet, fs::File};
use zip::{ZipWriter, write::SimpleFileOptions};

pub fn os_name() -> &'static str {
    match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        name => name,
    }
}

pub struct System {
    pub details: [String; 6],
}

impl System {
    pub fn collect(system: &str, ctx: &Context) -> Self {
        let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
        let distro = os.lines().find_map(|line| line.strip_prefix("PRETTY_NAME=")).map(|s| s.trim_matches('"'));
        let display = if std::env::var_os("WAYLAND_DISPLAY").is_some_and(|s| !s.is_empty()) {
            "Wayland"
        } else if std::env::var_os("DISPLAY").is_some() {
            "X11"
        } else {
            ""
        };
        let package = if std::env::var_os("APPIMAGE").is_some() {
            "AppImage"
        } else if Path::new("/.flatpak-info").exists() {
            "Flatpak"
        } else {
            "Native Package"
        };
        let backend = if display.is_empty() { package.to_owned() } else { format!("{package} ({display})") };
        let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let cpu = cpuinfo.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "model name").then(|| value.trim())
        });
        let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let gib = meminfo
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))
            .and_then(|value| value.split_whitespace().next()?.parse::<f64>().ok())
            .map_or_else(|| "Unknown".to_owned(), |kib| format!("{:.1} GB RAM", kib / 1048576.));
        let renderer = system.lines().find_map(|line| line.strip_prefix("GPU: ")).unwrap_or_default();
        let scale = ctx.pixels_per_point();
        let monitor = ctx.input(|input| input.viewport().monitor_size).map_or_else(
            || "Unknown".to_owned(),
            |size| format!("{:.0}x{:.0}-{:.0}%", size.x * scale, size.y * scale, scale * 100.),
        );
        Self {
            details: [
                format!("{} {display}", distro.unwrap_or(os_name())).trim_end().into(),
                backend,
                cpu.unwrap_or(std::env::consts::ARCH).into(),
                gib,
                renderer.into(),
                monitor,
            ],
        }
    }

    pub fn clipboard(&self) -> String {
        let [platform, package, cpu, ram, gpu, monitors] = &self.details;
        let build = option_env!("ORCA_BUILD_COMMIT").unwrap_or("Unknown");
        let memory = ram.replace(" RAM", "RAM");
        format!(
            "Version   :  {}\nBuild     :  {build}\nPackage   :  {package}\nPlatform  :  {platform}\nProcessor :  {cpu}\nMemory    :  {memory}\nRenderer  :  {gpu}\nMonitors  :  {monitors}",
            env!("CARGO_PKG_VERSION")
        )
    }

    pub fn issue(&self) -> url::Url {
        let mut url = url::Url::parse("https://github.com/OrcaSlicer/OrcaSlicer/issues/new?template=bug_report.yml")
            .expect("constant issue URL");
        url.query_pairs_mut()
            .append_pair("os_type", &format!("\"{}\"", os_name()))
            .append_pair("version", env!("CARGO_PKG_VERSION"))
            .append_pair("os_version", &self.details[0]);
        url
    }
}

fn strings<'a>(preset: &'a Preset, key: &str) -> &'a [String] {
    match preset.config.get(key).map(|item| &item.value) {
        Some(Value::Strings(values)) => values,
        _ => &[],
    }
}

pub struct ProfileOverview {
    pub counts: [[usize; 3]; 3],
    fields: Vec<(&'static str, Json)>,
}

impl ProfileOverview {
    pub fn new(bundle: Option<&PresetBundle>, config: &Json) -> Self {
        let models: BTreeSet<_> = config["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| Some((row["vendor"].as_str()?, row["model"].as_str()?)))
            .collect();
        let filaments: BTreeSet<_> =
            config["filaments"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        let mut processes = Map::new();
        let mut counts = [[models.len(), 0, 0], [filaments.len(), 0, 0], [0, 0, 0]];
        let mut fields = vec![("printers_enabled", json!(models.iter().map(|(_, model)| model).collect::<Vec<_>>()))];
        for (index, kind, key) in [
            (0, Kind::Machine, "printers_user"),
            (1, Kind::Filament, "filaments_user"),
            (2, Kind::Process, "processes_user"),
        ] {
            if index == 1 && !filaments.is_empty() {
                fields.push(("filaments_enabled", json!(filaments)));
            }
            if index == 2 {
                if let Some(bundle) = bundle {
                    for printer in bundle.printers.presets.values().filter(|p| {
                        let model = p.config.string("printer_model").unwrap_or_default();
                        models.iter().any(|(_, enabled)| *enabled == model)
                            || bundle.printers.edited.as_ref().is_some_and(|active| active.name == p.name)
                    }) {
                        let compatible: Vec<_> = bundle
                            .collection(Kind::Process)
                            .presets
                            .values()
                            .filter(|p| p.vendor.is_some() && strings(p, "compatible_printers").contains(&printer.name))
                            .map(|p| &p.name)
                            .collect();
                        counts[2][0] += compatible.len();
                        if !compatible.is_empty() {
                            processes.insert(printer.name.clone(), json!(compatible));
                        }
                    }
                }
                fields.push(("processes_enabled", Json::Object(std::mem::take(&mut processes))));
            }
            let mut user = Vec::new();
            for preset in bundle.into_iter().flat_map(|b| b.collection(kind).presets.values()) {
                if preset.vendor.is_some() {
                    counts[index][1] += 1;
                    continue;
                }
                let mut row = json!({"name": preset.name, "inherits": preset.inherits()});
                if index != 0 && !strings(preset, "compatible_printers").is_empty() {
                    row["compatible_printers"] = json!(strings(preset, "compatible_printers"));
                }
                if index == 1 && !strings(preset, "compatible_prints").is_empty() {
                    row["compatible_processes"] = json!(strings(preset, "compatible_prints"));
                }
                user.push(row);
            }
            counts[index][2] = user.len();
            fields.push((key, json!(user)));
        }
        let [[printers_act, _, printers_usr], [filaments_act, _, filaments_usr], [processes_act, _, processes_usr]] =
            counts;
        fields.insert(
            0,
            (
                "Overview",
                json!({
                    "printers__act": printers_act, "printers__usr": printers_usr,
                    "filaments_act": filaments_act, "filaments_usr": filaments_usr,
                    "processes_act": processes_act, "processes_usr": processes_usr,
                }),
            ),
        );
        Self { counts, fields }
    }

    pub fn bytes(&self) -> serde_json::Result<Vec<u8>> {
        let mut entries = Vec::new();
        for (key, value) in &self.fields {
            let text = serde_json::to_string_pretty(value)?;
            let text = text
                .lines()
                .enumerate()
                .map(|(index, line)| {
                    if index == 0 {
                        format!("    \"{key}\": {line}")
                    } else {
                        let spaces = line.len() - line.trim_start().len();
                        format!("{}{line}", " ".repeat(4 + spaces))
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            entries.push(text);
        }
        Ok(format!("{{\n{}\n}}", entries.join(",\n")).into_bytes())
    }
}

pub fn log_sources(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in dir.read_dir()? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_file() {
            paths.push(entry.path());
        } else if ty.is_dir() {
            paths.extend(log_sources(&entry.path())?);
        }
    }
    paths.sort();
    Ok(paths)
}

pub fn log_storage(dir: &Path) -> (usize, u64) {
    let paths = log_sources(dir).unwrap_or_default();
    (paths.len(), paths.iter().filter_map(|path| fs::metadata(path).ok()).map(|m| m.len()).sum())
}

pub fn storage_label((count, bytes): (usize, u64)) -> String {
    if bytes == 0 {
        return String::new();
    }
    let (div, unit) = if bytes >= 1048576 { (1048576., "MB") } else { (1024., "KB") };
    let kind = if count == 1 { "log" } else { "logs" };
    format!("{count} {kind} ({:.2} {unit})", bytes as f64 / div)
}

pub fn clear_logs(dir: &Path, active: &[PathBuf]) -> io::Result<()> {
    let mut files = Vec::new();
    for entry in dir.read_dir()? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    files.sort();
    for (_, path) in files.iter().rev().skip(1) {
        if !active.contains(path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub fn write_zip(output: &Path, root: Option<&Path>, sources: &[PathBuf]) -> io::Result<()> {
    let dir = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    let mut archive = ZipWriter::new(temp.as_file_mut());
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut names = BTreeSet::new();
    for source in sources {
        let relative = if let Some(root) = root {
            source.strip_prefix(root).map_err(|_| io::ErrorKind::InvalidInput)?
        } else {
            Path::new(source.file_name().ok_or(io::ErrorKind::InvalidInput)?)
        };
        let name = relative
            .components()
            .map(|part| match part {
                std::path::Component::Normal(name) => name.to_str().filter(|s| !s.contains('\\')),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(io::ErrorKind::InvalidInput)?
            .join("/");
        if !names.insert(name.clone()) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        if !fs::symlink_metadata(source)?.file_type().is_file() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        archive.start_file(name, options)?;
        io::copy(&mut File::open(source)?, &mut archive)?;
    }
    archive.finish()?.sync_all()?;
    temp.persist(output)?;
    Ok(())
}

pub fn rebuild_cache(dir: &Path, resources: &Path, config: &Json) -> io::Result<()> {
    let current = dir.join("system");
    if !current.is_dir() || !fs::symlink_metadata(&current)?.file_type().is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    let stage = tempfile::tempdir_in(dir)?;
    let next = stage.path().join("next");
    let old = stage.path().join("old");
    fs::create_dir(&next)?;
    let mut vendors: BTreeSet<_> =
        config["models"].as_array().into_iter().flatten().filter_map(|row| row["vendor"].as_str()).collect();
    if vendors.is_empty() {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    vendors.insert("OrcaFilamentLibrary");
    for vendor in vendors {
        if Path::new(vendor).file_name() != Some(vendor.as_ref()) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let filename = format!("{vendor}.opc");
        fs::copy(resources.join("profiles").join(&filename), next.join(filename))?;
    }
    fs::rename(&current, &old)?;
    if let Err(error) = fs::rename(&next, &current) {
        if fs::rename(&old, &current).is_err() {
            let _ = stage.keep();
        }
        return Err(error);
    }
    Ok(())
}

#[test]
fn troubleshoot_exports_reference_fields_and_bytes() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("debug_test.log.0");
    let project = dir.path().join("model.3mf");
    let zip = dir.path().join("OrcaSlicer_PackedDebugInfo.zip");
    fs::write(&log, b"[info]\tOrcaSlicer started\n")?;
    fs::write(&project, b"test project")?;
    write_zip(&zip, None, &[log, project])?;
    let mut zip = zip::ZipArchive::new(File::open(zip)?)?;
    assert_eq!(zip.file_names().collect::<zip::result::ZipResult<Vec<_>>>()?, ["debug_test.log.0", "model.3mf"]);
    for (name, expected) in [("debug_test.log.0", "[info]\tOrcaSlicer started\n"), ("model.3mf", "test project")] {
        let mut body = String::new();
        zip.by_name(name)?.read_to_string(&mut body)?;
        assert_eq!(body, expected);
    }
    let overview = ProfileOverview::new(None, &json!({"models": [{"vendor":"Test","model":"A"}], "filaments":["PLA"]}));
    let bytes = overview.bytes()?;
    let expected = json!({
        "Overview": {"printers__act":1,"printers__usr":0,"filaments_act":1,"filaments_usr":0,"processes_act":0,"processes_usr":0},
        "printers_enabled":["A"],"printers_user":[],"filaments_enabled":["PLA"],"filaments_user":[],
        "processes_enabled":{},"processes_user":[]
    });
    assert_eq!(serde_json::from_slice::<Json>(&bytes)?, expected);
    assert!(String::from_utf8(bytes)?.contains("\n    \"Overview\""));
    assert_eq!(storage_label((1, 1024)), "1 log (1.00 KB)");
    assert_eq!(storage_label((2, 1048576)), "2 logs (1.00 MB)");
    let system = System { details: ["Test OS", "Package", "CPU", "1.0 GB RAM", "GPU", "Display"].map(str::to_owned) };
    assert!(system.clipboard().ends_with("Package   :  Package\nPlatform  :  Test OS\nProcessor :  CPU\nMemory    :  1.0 GBRAM\nRenderer  :  GPU\nMonitors  :  Display"));
    Ok(())
}

#[test]
fn troubleshoot_cache_keeps_installed_profiles_if_bundled_copy_fails() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("data");
    let resources = dir.path().join("resources");
    fs::create_dir_all(data.join("system"))?;
    fs::create_dir_all(resources.join("profiles"))?;
    let installed = data.join("system/Test.opc");
    fs::write(&installed, b"installed")?;
    fs::write(resources.join("profiles/Test.opc"), b"bundled")?;
    let config = json!({"models":[{"vendor":"Test","model":"A"}]});
    assert!(rebuild_cache(&data, &resources, &config).is_err());
    assert_eq!(fs::read(&installed)?, b"installed");
    fs::write(resources.join("profiles/OrcaFilamentLibrary.opc"), b"library")?;
    rebuild_cache(&data, &resources, &config)?;
    assert_eq!(fs::read(installed)?, b"bundled");
    assert_eq!(fs::read(data.join("system/OrcaFilamentLibrary.opc"))?, b"library");
    Ok(())
}
