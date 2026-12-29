//! "Migrate Filament Presets": user filaments made against an older release whose system parent has
//! since dropped printers (PresetCollection::legacy_user_filament_presets and PresetBundle).
use super::*;
use std::{
    io::{Read, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

/// Printers that a system filament of an older release listed, by its name then.
pub type LegacyPrinters = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug, PartialEq)]
pub struct LegacyFilament {
    pub preset: String,
    pub parent: String,
    /// The parent's name in the file.
    pub inherits: String,
    /// Printers to add.
    pub printers: Vec<String>,
    pub file: PathBuf,
    pub compatible_printers: Vec<String>,
}
#[derive(Debug, Default)]
pub struct Migration {
    pub backup: PathBuf,
    pub locked: bool,
    pub failed: Vec<String>,
}

/// resources/info/legacy_compatible_printers.json. Empty if the file is missing or malformed.
pub fn legacy_printers(resources: &Path) -> LegacyPrinters {
    #[derive(serde::Deserialize)]
    struct File {
        presets: LegacyPrinters,
    }
    fs::read(resources.join("info/legacy_compatible_printers.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
        .map(|f| f.presets)
        .unwrap_or_default()
}

fn read_file(path: &Path) -> Result<BTreeMap<String, Json>> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn inherits(file: &BTreeMap<String, Json>) -> Result<&str> {
    match file.get("inherits") {
        None => Ok(""),
        Some(v) => v.as_str().ok_or_else(|| "invalid inherits".into()),
    }
}

impl LegacyFilament {
    /// Change only compatible_printers. A file changed since the preset was found is left alone.
    pub fn write(&self) -> Result<()> {
        let mut file = read_file(&self.file)?;
        if file.contains_key("compatible_printers") || inherits(&file)? != self.inherits {
            return Err("the preset file has changed".into());
        }
        file.insert("compatible_printers".into(), self.compatible_printers.clone().into());
        let mut bytes = vec![];
        let format = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        serde::Serialize::serialize(&file, &mut serde_json::Serializer::with_formatter(&mut bytes, format))?;
        bytes.push(b'\n');
        collection::write_atomic(&self.file, &bytes)
    }
}

impl PresetCollection {
    /// `dir` is the filament folder of the user. Files that cannot be read are skipped.
    pub fn legacy_filaments(&self, dir: &Path, old: &LegacyPrinters) -> Vec<LegacyFilament> {
        let mut out = vec![];
        for p in self.presets.values() {
            if p.vendor.is_some() || p.inherits().is_empty() || self.is_embedded(&p.name) || p.name.contains('/') {
                continue;
            }
            let Some(parent) = self.find_parent(p.inherits()).filter(|p| p.vendor.is_some()) else { continue };
            // An empty list already covers every printer.
            let own = p.config.strings("compatible_printers").unwrap_or_default();
            let known = old.contains_key(&parent.name) || parent.renamed_from.iter().any(|n| old.contains_key(n));
            if own.is_empty() || !known {
                continue;
            }
            let path = self.user_folder(dir, &p.name).join(format!("{}.json", p.name));
            let Ok(file) = read_file(&path) else { continue };
            // A file that sets the list, even to an empty one, was given its printers on purpose.
            if file.contains_key("compatible_printers") {
                continue;
            }
            let Ok(name) = inherits(&file) else { continue };
            let printers: Vec<_> =
                old.get(name).into_iter().flatten().filter(|printer| !own.contains(printer)).cloned().collect();
            if !printers.is_empty() {
                out.push(LegacyFilament {
                    preset: p.name.clone(),
                    parent: parent.name.clone(),
                    inherits: name.into(),
                    compatible_printers: own.iter().chain(&printers).cloned().collect(),
                    printers,
                    file: path,
                });
            }
        }
        out
    }
    /// Take over what was written. A list being edited in the settings stays as edited.
    pub fn apply_legacy_filaments(&mut self, dir: &Path, written: &[LegacyFilament]) -> Result<()> {
        const KEY: &str = "compatible_printers";
        for legacy in written {
            let Some(p) = self.presets.get_mut(&legacy.preset) else { continue };
            let saved = p.config.strings(KEY).unwrap_or_default().to_vec();
            let mut printers = saved.clone();
            printers.extend(legacy.printers.iter().filter(|n| !saved.contains(n)).cloned());
            p.config.insert(KEY, Value::Strings(printers.clone()));
            let synced = !p.setting_id.is_empty();
            if let Some(e) = self.edited.as_mut().filter(|e| e.name == legacy.preset)
                && e.config.strings(KEY).unwrap_or_default() == saved
            {
                e.config.insert(KEY, Value::Strings(printers));
            }
            // A synchronization that is already pending keeps its state.
            let info = legacy.file.with_extension("info");
            let idle = fs::read_to_string(info).is_ok_and(|s| {
                s.lines()
                    .any(|l| l.split_once('=').is_some_and(|(k, v)| k.trim() == "sync_info" && v.trim().is_empty()))
            });
            if synced && idle {
                self.mark_sync(dir, &legacy.preset, "update")?;
            }
        }
        Ok(())
    }
}

/// Store the whole user folder in a new archive.
fn back_up(user: &Path, archive: &Path) -> Result<()> {
    fn add(zip: &mut zip::ZipWriter<fs::File>, dir: &Path, name: &str, depth: usize) -> Result<()> {
        // A linked folder may lead back into the user folder.
        if depth > 32 {
            return Err("user folder nested too deeply".into());
        }
        let options = zip::write::SimpleFileOptions::default();
        zip.add_directory(format!("{name}/"), options)?;
        let mut entries = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = format!("{name}/{}", entry.file_name().to_str().ok_or("invalid file name")?);
            let path = entry.path();
            // Follows links; one whose target is missing is skipped.
            let Ok(meta) = fs::metadata(&path) else { continue };
            if meta.is_dir() {
                add(zip, &path, &name, depth + 1)?;
            } else if meta.is_file() {
                let mut bytes = vec![];
                fs::File::open(&path)?.read_to_end(&mut bytes)?;
                zip.start_file(name, options)?;
                zip.write_all(&bytes)?;
            }
        }
        Ok(())
    }
    let result = (|| {
        let mut zip = zip::ZipWriter::new(fs::File::create(archive)?);
        add(&mut zip, user, "user", 0)?;
        zip.finish()?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(archive);
    }
    result
}

/// The lock that every program instance holds while it writes user presets.
fn lock_user_presets(data: &Path) -> Option<fs::File> {
    let file =
        fs::File::options().create(true).truncate(false).read(true).write(true).open(data.join("user.lock")).ok()?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Some(file),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(1) => {
                std::thread::sleep(Duration::from_millis(5))
            }
            Err(_) => return None,
        }
    }
}

impl PresetBundle {
    /// `data` is the data folder and `dir` the filament folder of the user in it. `time` names the backup.
    pub fn migrate_filaments(
        &mut self,
        data: &Path,
        dir: &Path,
        time: &str,
        found: &[LegacyFilament],
    ) -> Result<Migration> {
        let backup = data.join(format!("filament_preset_migration_{time}_backup.zip"));
        back_up(&data.join("user"), &backup)?;
        let mut result = Migration { backup, ..Migration::default() };
        let mut written = vec![];
        {
            let Some(_lock) = lock_user_presets(data) else { return Ok(result) };
            result.locked = true;
            for legacy in found {
                match legacy.write() {
                    Ok(()) => written.push(legacy.clone()),
                    Err(_) => result.failed.push(legacy.preset.clone()),
                }
            }
        }
        self.filaments.apply_legacy_filaments(dir, &written)?;
        Ok(result)
    }
}

/// The cases of test_preset_bundle_loading.cpp.
#[cfg(test)]
mod tests {
    use super::*;
    const PARENT: &str = "Generic PETG @Creality K1-all";
    const OLD: &str = "Creality Generic PETG @K1-all";
    const P4: &str = "Creality K1C 0.4 nozzle";
    const P6: &str = "Creality K1C 0.6 nozzle";
    const P8: &str = "Creality K1C 0.8 nozzle";

    struct Case {
        data: PathBuf,
        dir: PathBuf,
        b: PresetBundle,
    }
    impl Drop for Case {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.data);
        }
    }
    impl Case {
        fn new() -> Result<Self> {
            let data = std::env::temp_dir().join(format!("orca-legacy-{}", Uuid::new_v4()));
            let dir = data.join("user/default/filament");
            fs::create_dir_all(&dir)?;
            Ok(Self { data, dir, b: PresetBundle::default() })
        }
        fn file(&self, name: &str, inherits: &str, extra: &str) -> Result<PathBuf> {
            let path = self.dir.join(format!("{name}.json"));
            fs::write(
                &path,
                format!(
                    r#"{{"type":"filament","name":"{name}","from":"User","version":"1.0.0","inherits":"{inherits}"{extra}}}"#
                ),
            )?;
            Ok(path)
        }
        fn load(&mut self) -> Result<()> {
            let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::EnableSilent);
            self.b = PresetBundle::default();
            let json = format!(r#"{{"name":"{PARENT}","version":"1.0.0","compatible_printers":["{P6}"]}}"#);
            let mut p = self.b.filaments.parse_user(Kind::Filament, json.as_bytes(), &mut ctx)?;
            p.vendor = Some("Creality".into());
            p.renamed_from = vec![OLD.into()];
            self.b.filaments.presets.insert(PARENT.into(), p);
            self.b.filaments.renamed.insert(OLD.into(), PARENT.into());
            assert!(self.b.load_user_folder(&self.data.join("user/default"), &mut ctx)?.is_empty());
            Ok(())
        }
        fn found(&self, parent: &str, printers: &[&str]) -> Vec<LegacyFilament> {
            let old = [(parent.to_owned(), printers.iter().map(|s| s.to_string()).collect())].into();
            self.b.filaments.legacy_filaments(&self.dir, &old)
        }
        fn printers(&self) -> &[String] {
            self.b.filaments.presets["My PETG"].config.strings("compatible_printers").unwrap()
        }
    }

    #[test]
    fn lost_printers_are_found() -> Result<()> {
        let mut c = Case::new()?;
        c.file("Old PETG", OLD, "")?;
        c.file("New PETG", PARENT, "")?;
        c.file("Own list PETG", OLD, &format!(r#","compatible_printers":["{P6}"]"#))?;
        c.file("Narrowed PETG", OLD, &format!(r#","compatible_printers":["{P8}"]"#))?;
        c.file("Empty list PETG", OLD, r#","compatible_printers":[]"#)?;
        c.load()?;
        let expected = LegacyFilament {
            preset: "Old PETG".into(),
            parent: PARENT.into(),
            inherits: OLD.into(),
            printers: vec![P4.into()],
            file: c.dir.join("Old PETG.json"),
            compatible_printers: vec![P6.into(), P4.into()],
        };
        assert_eq!(c.found(OLD, &[P4, P6]), [expected]);
        Ok(())
    }
    #[test]
    fn migration_backs_up_and_writes_the_list() -> Result<()> {
        let mut c = Case::new()?;
        let file = c.file("My PETG", OLD, "")?;
        let original = fs::read_to_string(&file)?;
        c.load()?;
        let found = c.found(OLD, &[P4]);
        let m = c.b.migrate_filaments(&c.data, &c.dir, "20260102T030405Z", &found)?;
        assert!(m.locked && m.failed.is_empty());
        assert!(m.backup.ends_with("filament_preset_migration_20260102T030405Z_backup.zip"));
        let mut zip = zip::ZipArchive::new(fs::File::open(&m.backup)?)?;
        let mut text = String::new();
        zip.by_name("user/default/filament/My PETG.json")?.read_to_string(&mut text)?;
        assert_eq!(text, original);
        assert!(zip.by_name("user/default/filament/")?.is_dir());
        assert_eq!(c.printers(), [P6, P4]);
        // An older release knows the parent only by its old name.
        let saved = fs::read_to_string(&file)?;
        assert_eq!(
            saved,
            format!(
                "{{\n\t\"compatible_printers\": [\n\t\t\"{P6}\",\n\t\t\"{P4}\"\n\t],\n\t\"from\": \"User\",\n\t\"inherits\": \"{OLD}\",\n\t\"name\": \"My PETG\",\n\t\"type\": \"filament\",\n\t\"version\": \"1.0.0\"\n}}\n"
            )
        );
        c.load()?;
        assert_eq!(c.printers(), [P6, P4]);
        assert!(c.found(OLD, &[P4]).is_empty());
        let again = c.b.migrate_filaments(&c.data, &c.dir, "20260102T030406Z", &found)?;
        assert_eq!(again.failed, ["My PETG"]);
        Ok(())
    }
    #[test]
    fn changed_files_and_a_held_lock_are_respected() -> Result<()> {
        let mut c = Case::new()?;
        let file = c.file("My PETG", PARENT, "")?;
        c.load()?;
        let found = c.found(PARENT, &[P4]);
        assert_eq!(found.len(), 1);
        // The backup is made, but nothing is written while another instance holds the lock.
        let lock = lock_user_presets(&c.data).unwrap();
        let before = fs::read(&file)?;
        let m = c.b.migrate_filaments(&c.data, &c.dir, "1", &found)?;
        assert!(m.backup.exists() && !m.locked && m.failed.is_empty());
        assert_eq!(fs::read(&file)?, before);
        drop(lock);
        for (parent, extra) in
            [(PARENT, format!(r#","compatible_printers":["{P8}"]"#)), ("Generic PETG @System", String::new())]
        {
            c.file("My PETG", parent, &extra)?;
            let before = fs::read(&file)?;
            assert!(found[0].write().is_err());
            assert_eq!(fs::read(&file)?, before);
        }
        Ok(())
    }
    #[test]
    fn newer_lists_edits_and_pending_syncs_stay() -> Result<()> {
        let mut c = Case::new()?;
        c.file("My PETG", PARENT, "")?;
        let info = c.dir.join("My PETG.info");
        for (sync, after) in [("save", "save"), ("", "update")] {
            fs::write(
                &info,
                collection::local_info("GFSA01", "").replace("sync_info = ", &format!("sync_info = {sync}")),
            )?;
            c.load()?;
            let found = c.found(PARENT, &[P4]);
            let p = c.b.filaments.presets.get_mut("My PETG").unwrap();
            p.config.insert("compatible_printers", Value::Strings(vec![P8.into()]));
            c.b.filaments.apply_legacy_filaments(&c.dir, &found)?;
            assert_eq!(c.printers(), [P8, P4]);
            assert!(fs::read_to_string(&info)?.starts_with(&format!("sync_info = {after}\n")));
        }
        for edited in [false, true] {
            c.load()?;
            c.b.filaments.select("My PETG", true)?;
            let found = c.found(PARENT, &[P4]);
            if edited {
                let e = c.b.filaments.edited.as_mut().unwrap();
                e.config.insert("compatible_printers", Value::Strings(vec![P8.into()]));
            }
            c.b.filaments.apply_legacy_filaments(&c.dir, &found)?;
            assert_eq!(c.printers(), [P6, P4]);
            let now = c.b.filaments.selected()?.config.strings("compatible_printers").unwrap();
            assert_eq!(now, if edited { vec![P8] } else { vec![P6, P4] });
            assert_eq!(!c.b.filaments.dirty_options().is_empty(), edited);
        }
        Ok(())
    }
}
