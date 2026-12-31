//! Applying cloud records through the native preset loader.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use orca_config::SubstitutionContext;
use orca_presets::{Kind, PresetBundle};
use serde_json::Value;

use crate::{Profile, Pull};

#[derive(Default, Debug)]
pub struct ApplyReport {
    pub saved: usize,
    pub kept: usize,
    pub removed: usize,
    pub skipped: Vec<String>,
}

type Metadata = BTreeMap<String, String>;

pub(crate) fn metadata(path: &Path) -> io::Result<Metadata> {
    match fs::read_to_string(path.with_extension("info")) {
        Ok(data) => Ok(data
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim().into(), value.trim().into()))
            .collect()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Metadata::new()),
        Err(error) => Err(error),
    }
}

pub(crate) fn field<'a>(metadata: &'a Metadata, field: &str) -> &'a str {
    metadata.get(field).map(String::as_str).unwrap_or_default()
}

pub(crate) fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| io::Error::other("Missing preset destination"))?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|failure| failure.error)?;
    Ok(())
}

pub(crate) fn store_info(path: &Path, info: &Metadata) -> io::Result<()> {
    if info.values().any(|value| value.contains(['\r', '\n', '\0'])) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid preset metadata"));
    }
    let text = info.iter().map(|(k, v)| format!("{k} = {v}\n")).collect::<String>();
    atomic(&path.with_extension("info"), text.as_bytes())
}

pub(crate) fn present_path(root: &Path, kind: Kind, name: &str) -> io::Result<Option<PathBuf>> {
    let kind = root.join(kind.name());
    for parent in [kind.clone(), kind.join("base")] {
        let path = parent.join(format!("{name}.json"));
        match fs::symlink_metadata(&path) {
            Ok(info) if info.is_file() => return Ok(Some(path)),
            Ok(_) => return Err(io::Error::other("Preset path is not a regular file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

fn profile_name(profile: &Profile) -> &str {
    profile.content["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| (!profile.name.is_empty()).then_some(profile.name.as_str()))
        .unwrap_or(&profile.id)
}

/// The account folder and loaded printer, filament and process profiles.
pub struct ProfileFolder<'a> {
    pub root: &'a Path,
    pub account: &'a str,
    pub bundle: &'a mut PresetBundle,
}

impl crate::Cloud {
    /// Pull profiles and apply them through the preset loader. The caller
    /// stores the returned cursor only after the complete operation succeeds.
    pub fn sync_profiles(
        &self,
        token: &str,
        cursor: i64,
        folder: ProfileFolder<'_>,
        ctx: &mut SubstitutionContext,
    ) -> orca_presets::Result<(i64, ApplyReport)> {
        let (response, complete) = self.pull_snapshot(token, cursor)?;
        let next_cursor = if response.next_cursor == 0 { cursor } else { response.next_cursor };
        let report = apply_profiles(folder.bundle, folder.root, folder.account, &response, complete, ctx)?;
        Ok((next_cursor, report))
    }
}

/// Apply an incremental pull or a complete snapshot to one account's user
/// folder. The caller commits the returned pull cursor after this succeeds.
pub fn apply_profiles(
    bundle: &mut PresetBundle,
    root: &Path,
    account: &str,
    pull: &Pull,
    complete: bool,
    ctx: &mut SubstitutionContext,
) -> orca_presets::Result<ApplyReport> {
    apply_profiles_impl(bundle, root, account, pull, complete, ctx, false)
}

pub(crate) fn apply_profiles_impl(
    bundle: &mut PresetBundle,
    root: &Path,
    account: &str,
    pull: &Pull,
    complete: bool,
    ctx: &mut SubstitutionContext,
    protect_pending: bool,
) -> orca_presets::Result<ApplyReport> {
    fs::create_dir_all(root)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".orca-profile-sync.lock"))?;
    lock.lock()?;
    let mut report = ApplyReport::default();
    let by_name: BTreeMap<_, _> = pull.upserts.iter().map(|profile| (profile_name(profile), profile)).collect();
    let deleted: BTreeSet<_> = pull.deletes.iter().map(String::as_str).collect();
    for kind in Kind::ALL {
        let collection = bundle.collection_mut(kind);
        let remove = collection
            .presets
            .iter()
            .filter(|(_, preset)| preset.vendor.is_none() && !preset.setting_id.is_empty())
            .filter(|(name, preset)| {
                deleted.contains(preset.setting_id.as_str()) || complete && !by_name.contains_key(name.as_str())
            })
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        for name in remove {
            let Some(path) = present_path(root, kind, &name)? else { continue };
            let mut info = metadata(&path)?;
            if field(&info, "user_id") != account || !field(&info, "sync_info").is_empty() {
                continue;
            }
            let preset = &collection.presets[&name];
            let dirty = collection
                .edited
                .as_ref()
                .filter(|edited| edited.name == name)
                .is_some_and(|edited| !edited.config.diff(&preset.config).is_empty());
            if dirty {
                info.insert("setting_id".into(), String::new());
                store_info(&path, &info)?;
                collection.presets.get_mut(&name).expect("known preset").setting_id.clear();
                if let Some(edited) = &mut collection.edited {
                    edited.setting_id.clear();
                }
            } else {
                fs::remove_file(&path)?;
                match fs::remove_file(path.with_extension("info")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                collection.presets.remove(&name);
                if collection.edited.as_ref().is_some_and(|edited| edited.name == name) {
                    collection.edited = None;
                }
                report.removed += 1;
            }
        }
    }
    for inherited in [false, true] {
        for (&name, profile) in &by_name {
            let Some(content) = profile.content.as_object() else { continue };
            let Some(kind) = (match profile.content["type"].as_str() {
                Some("printer") => Some(Kind::Machine),
                Some("filament") => Some(Kind::Filament),
                Some("print") => Some(Kind::Process),
                _ => None,
            }) else {
                if !inherited {
                    report.skipped.push(name.into());
                }
                continue;
            };
            let parent = profile.content["inherits"].as_str().unwrap_or_default();
            if parent.is_empty() == inherited {
                continue;
            }
            let version = profile.content["version"].as_str().unwrap_or_default();
            let collection = bundle.collection_mut(kind);
            if !valid_name(name)
                || orca_presets::profile_version(version).is_none()
                || collection.find(name).is_some_and(|preset| preset.vendor.is_some())
            {
                report.skipped.push(name.into());
                continue;
            }
            let previous_path = present_path(root, kind, name)?;
            let base = root.join(kind.name());
            let destination = if parent.is_empty() { base.join("base") } else { base }.join(format!("{name}.json"));
            let path = previous_path.as_deref().unwrap_or(&destination);
            let mut info = metadata(path)?;
            if protect_pending
                && previous_path.is_some()
                && (field(&info, "user_id") != account || matches!(field(&info, "sync_info"), "create" | "update"))
            {
                report.skipped.push(name.into());
                continue;
            }
            let local_timestamp = field(&info, "updated_time").parse::<i64>().unwrap_or_default();
            let timestamp = profile.content["updated_time"]
                .as_str()
                .and_then(|value| value.parse::<i64>().ok())
                .or_else(|| profile.content["updated_time"].as_i64())
                .unwrap_or(profile.updated_time);
            let id = profile.content["setting_id"].as_str().unwrap_or(&profile.id);
            let user_id = profile.content["user_id"].as_str().unwrap_or(account);
            if user_id != account || id.is_empty() || id.contains(['\n', '\r', '\0']) {
                report.skipped.push(name.into());
                continue;
            }
            info.insert("setting_id".into(), id.into());
            if let Some(preset) = collection.presets.get_mut(name)
                && (timestamp == 0 || timestamp <= local_timestamp)
            {
                info.insert("sync_info".into(), if timestamp < local_timestamp { "update" } else { "" }.into());
                store_info(path, &info)?;
                preset.setting_id = id.into();
                report.kept += 1;
                continue;
            }
            let mut payload = content.clone();
            payload.insert("name".into(), Value::String(name.into()));
            let Ok(mut preset) = collection.parse_user(kind, &serde_json::to_vec(&payload)?, ctx) else {
                report.skipped.push(name.into());
                continue;
            };
            preset.setting_id = id.into();
            if let Some((edited, old)) =
                collection.edited.as_ref().filter(|edited| edited.name == name).zip(collection.presets.get(name))
            {
                for field in edited.config.diff(&old.config) {
                    if let Some(value) = edited.config.get(&field) {
                        preset.config.insert(&field, value.clone());
                    }
                }
            }
            let base_id = profile.content["base_id"]
                .as_str()
                .filter(|value| !value.is_empty())
                .or_else(|| collection.find(parent).map(|p| p.setting_id.as_str()))
                .unwrap_or_default();
            info.extend([
                ("base_id".into(), base_id.into()),
                ("user_id".into(), account.into()),
                ("updated_time".into(), timestamp.to_string()),
                ("sync_info".into(), String::new()),
            ]);
            let data = collection.user_json(&preset, version)?;
            atomic(&destination, data.as_bytes())?;
            store_info(&destination, &info)?;
            if let Some(old_path) = previous_path.filter(|previous| previous != &destination) {
                fs::remove_file(&old_path)?;
                match fs::remove_file(old_path.with_extension("info")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if collection.edited.as_ref().is_some_and(|edited| edited.name == name) {
                collection.edited = Some(preset.clone());
            }
            collection.presets.insert(name.into(), preset);
            report.saved += 1;
        }
    }
    bundle.normalize_compatible_presets();
    Ok(report)
}
