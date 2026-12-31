//! Preset pushes and persistent delete markers from GUI_App.cpp and CloudDeleteQueue.cpp.
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use orca_presets::{Kind, PresetBundle, Result};
use serde_json::Value;

use crate::{
    Cloud, CloudError, Profile, Pull, Push, profile_id,
    profiles::{atomic, field, metadata, present_path, store_info, valid_name},
};

#[derive(Clone)]
pub struct Draft {
    pub name: String,
    path: PathBuf,
    saved: Vec<u8>,
    info: BTreeMap<String, String>,
    kind: Kind,
}

#[derive(Clone)]
pub struct Conflict {
    pub draft: Draft,
    pub code: i64,
    pub remote: Option<Profile>,
}

#[derive(Default)]
pub struct DeleteQueue {
    retry: BTreeMap<PathBuf, (u32, Instant)>,
    /// Refused uploads: `sync_info = hold` of the original, which is never written to disk.
    held: BTreeMap<PathBuf, Draft>,
}

pub struct Pass {
    pub pull: Pull,
    pub complete: bool,
    pub pushed: bool,
    pub conflicts: Vec<Conflict>,
    /// Presets over the size limit of the server.
    pub too_large: Vec<String>,
}

impl Pass {
    pub fn apply(
        &self,
        bundle: &mut PresetBundle,
        root: &Path,
        account: &str,
        ctx: &mut orca_config::SubstitutionContext,
    ) -> Result<crate::ApplyReport> {
        crate::profiles::apply_profiles_impl(bundle, root, account, &self.pull, self.complete, ctx, true)
    }
}

impl Draft {
    fn current(&self) -> io::Result<bool> {
        Ok(fs::read(&self.path).is_ok_and(|data| data == self.saved) && metadata(&self.path)? == self.info)
    }

    fn push(&self, cloud: &Cloud, token: &str, account: &str, force: Option<&str>) -> Result<Option<Conflict>> {
        if !self.current()? {
            return Ok(None);
        }
        let mut content: Value = serde_json::from_slice(&self.saved)?;
        let object = content.as_object_mut().ok_or("Invalid cloud preset")?;
        let kind = match self.kind {
            Kind::Machine => "printer",
            Kind::Filament => "filament",
            Kind::Process => "print",
        };
        for (key, value) in
            [("type", kind), ("name", &self.name), ("user_id", account), ("base_id", field(&self.info, "base_id"))]
        {
            object.insert(key.into(), value.into());
        }
        let stored_id = field(&self.info, "setting_id");
        let new = stored_id.is_empty() || field(&self.info, "user_id").is_empty();
        let id = match force {
            Some(id) if !id.is_empty() => id.into(),
            _ if new || force.is_some() => {
                profile_id(&self.name, account).ok_or(CloudError::InvalidResponse)?.to_string()
            }
            _ => stored_id.into(),
        };
        let cursor = if new { "" } else { field(&self.info, "updated_time") };
        let (id, time) = match cloud.push(token, &id, &self.name, &content, cursor, force.is_some())? {
            Push::Updated(time) => (id, time),
            Push::Conflict { code: -2, server: Some(profile), .. } if new && force.is_none() && profile.id == id => {
                (profile.id, profile.updated_time)
            }
            Push::Conflict { code, server, .. } => {
                return Ok(Some(Conflict { draft: self.clone(), code, remote: server }));
            }
        };
        if self.current()? {
            let mut info = self.info.clone();
            info.extend([
                ("setting_id".into(), id),
                ("user_id".into(), account.into()),
                ("updated_time".into(), time.to_string()),
                ("sync_info".into(), String::new()),
            ]);
            store_info(&self.path, &info)?;
        }
        Ok(None)
    }
}

impl Conflict {
    pub fn force(&self, cloud: &Cloud, token: &str, account: &str) -> Result<Option<Self>> {
        let id = self.remote.as_ref().map(|profile| profile.id.as_str()).unwrap_or_default();
        self.draft.push(cloud, token, account, Some(id))
    }

    pub fn fetch_remote(&mut self, cloud: &Cloud, token: &str) -> Result<()> {
        if self.code != -3 && self.remote.as_ref().is_none_or(|profile| !profile.content.is_object()) {
            self.remote = cloud
                .pull(token, 0)?
                .upserts
                .into_iter()
                .find(|profile| profile.name == self.draft.name || profile.content["name"] == self.draft.name);
            if self.remote.is_none() {
                return Err("Conflicting cloud preset is missing".into());
            }
        }
        Ok(())
    }

    pub fn accept_remote(&self, bundle: &mut PresetBundle, root: &Path, account: &str) -> Result<()> {
        if !self.draft.current()? {
            return Ok(());
        }
        if self.code == -3 {
            fs::remove_file(&self.draft.path)?;
            fs::remove_file(self.draft.path.with_extension("info"))?;
            return Ok(());
        }
        if let Some(profile) = &self.remote {
            // Explicit Pull uses the server version even if its time equals the local cursor.
            let mut info = self.draft.info.clone();
            info.insert("updated_time".into(), "-1".into());
            info.insert("user_id".into(), account.into());
            info.insert("sync_info".into(), String::new());
            let mut ctx = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
            store_info(&self.draft.path, &info)?;
            let result = crate::apply_profiles(
                bundle,
                root,
                account,
                &Pull { upserts: vec![profile.clone()], ..Default::default() },
                false,
                &mut ctx,
            );
            if result.as_ref().is_err() || result.as_ref().is_ok_and(|report| report.saved == 0) {
                store_info(&self.draft.path, &self.draft.info)?;
            }
            result?;
        }
        Ok(())
    }
}

pub fn pending_drafts(bundle: &PresetBundle, root: &Path, account: &str) -> Result<Vec<Draft>> {
    let mut drafts = Vec::new();
    for kind in [Kind::Process, Kind::Filament, Kind::Machine] {
        let collection = bundle.collection(kind);
        for preset in collection.presets.values() {
            if preset.vendor.is_some() || collection.is_embedded(&preset.name) || !valid_name(&preset.name) {
                continue;
            }
            let Some(path) = present_path(root, kind, &preset.name)? else { continue };
            let info = metadata(&path)?;
            let owner = field(&info, "user_id");
            if (owner.is_empty() || owner == account)
                && match field(&info, "sync_info") {
                    "create" | "update" => true,
                    "" => field(&info, "setting_id").is_empty(),
                    _ => false, // `will_not_sync` lasts until the preset is saved again.
                }
            {
                drafts.push(Draft { name: preset.name.clone(), saved: fs::read(&path)?, path, info, kind });
            }
        }
    }
    Ok(drafts)
}

pub fn sync_cursor(root: &Path) -> i64 {
    fs::read_to_string(root.join("sync_state")).ok().and_then(|value| value.trim().parse().ok()).unwrap_or_default()
}

pub fn save_sync_cursor(root: &Path, cursor: i64) -> io::Result<()> {
    atomic(&root.join("sync_state"), cursor.to_string().as_bytes())
}

impl DeleteQueue {
    pub fn run(&mut self, cloud: &Cloud, token: &str, account: &str, root: &Path) -> Result<()> {
        let now = Instant::now();
        for kind in [Kind::Process, Kind::Filament, Kind::Machine] {
            let kind = root.join(kind.name());
            for directory in [kind.clone(), kind.join("base")] {
                let files = match fs::read_dir(directory) {
                    Ok(files) => files,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                    Err(err) => return Err(err.into()),
                };
                for entry in files {
                    let entry = entry?;
                    let info = entry.path();
                    let profile = info.with_extension("json");
                    if info.extension().is_none_or(|ext| ext != "info")
                        || !entry.file_type()?.is_file()
                        || profile.try_exists()?
                        || self.retry.get(&info).is_some_and(|(_, deadline)| *deadline > now)
                    {
                        continue;
                    }
                    let before = metadata(&profile)?;
                    let id = field(&before, "setting_id");
                    let owner = field(&before, "user_id");
                    if id.is_empty() || !(owner.is_empty() || owner == account) {
                        continue;
                    }
                    match cloud.delete(token, id) {
                        Ok(()) => {
                            if !profile.try_exists()? && metadata(&profile)? == before {
                                fs::remove_file(&info)?;
                            }
                            self.retry.remove(&info);
                        }
                        Err(error) => {
                            let entry = self.retry.entry(info).or_insert((0, now));
                            entry.0 = (entry.0 + 1).min(7);
                            entry.1 = now + Duration::from_secs(60 * (1 << (entry.0 - 1)).min(60));
                            if matches!(error, CloudError::Http(401 | 403)) {
                                return Err(error.into());
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Cloud {
    pub fn sync_pass(
        &self,
        token: &str,
        account: &str,
        root: &Path,
        drafts: Vec<Draft>,
        deletes: &mut DeleteQueue,
        initial: bool,
    ) -> Result<Pass> {
        let cursor = sync_cursor(root);
        let mut conflicts = Vec::new();
        let mut too_large = Vec::new();
        let mut pushed = false;
        if !initial {
            for draft in drafts {
                if deletes
                    .held
                    .get(&draft.path)
                    .is_some_and(|held| held.saved == draft.saved && held.info == draft.info)
                {
                    continue;
                }
                let error = match draft.push(self, token, account, None) {
                    Ok(None) => {
                        pushed = true;
                        continue;
                    }
                    Ok(Some(conflict)) => {
                        conflicts.push(conflict);
                        continue;
                    }
                    Err(error) => error,
                };
                // One refused preset must not keep the others from syncing.
                match error.downcast_ref::<CloudError>() {
                    Some(CloudError::Http(401) | CloudError::Transport) => return Err(error),
                    Some(CloudError::InvalidResponse) => {}
                    Some(CloudError::Http(413)) => {
                        let mut info = draft.info.clone();
                        info.insert("sync_info".into(), "will_not_sync".into());
                        store_info(&draft.path, &info)?;
                        too_large.push(draft.name);
                        pushed = true;
                    }
                    _ => {
                        deletes.held.insert(draft.path.clone(), draft);
                    }
                }
            }
            deletes.run(self, token, account, root)?;
        }
        let (mut pull, complete) = self.pull_snapshot(token, cursor)?;
        // Keep each conflicted preset pending until the user chooses a copy.
        pull.upserts.retain(|profile| {
            let name = profile.content["name"].as_str().unwrap_or(&profile.name);
            !conflicts.iter().any(|conflict| conflict.draft.name == name)
        });
        pull.deletes.retain(|id| !conflicts.iter().any(|c| field(&c.draft.info, "setting_id") == id));
        if pull.next_cursor == 0 {
            pull.next_cursor = cursor;
        }
        for conflict in &conflicts {
            deletes.held.insert(conflict.draft.path.clone(), conflict.draft.clone());
        }
        Ok(Pass { pull, complete: complete && conflicts.is_empty(), pushed, conflicts, too_large })
    }
}
