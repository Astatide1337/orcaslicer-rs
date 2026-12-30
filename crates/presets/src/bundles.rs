//! The bundles of presets in the folder of a user (PresetBundleDialog.cpp).
use super::*;
use std::path::PathBuf;

/// A folder of presets that came in one file or from the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub id: String,
    pub name: String,
    pub version: String,
    pub subscribed: bool,
    pub folder: PathBuf,
    /// The kind and the plain name of each preset, in the order of the window.
    pub presets: Vec<(Kind, String)>,
}

impl PresetBundle {
    /// The bundles of a user by name.
    pub fn bundles(&self, user: &Path) -> Vec<Bundle> {
        let mut bundles = vec![];
        for source in ["_local", "_subscribed"] {
            for entry in fs::read_dir(user.join(source)).into_iter().flatten().flatten() {
                let folder = entry.path();
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let Ok(m) = read(&folder.join("bundle_metadata.json")) else { continue };
                let id = field(&m, "id").to_owned();
                let prefix = format!("{source}/{id}/");
                let presets = [Kind::Machine, Kind::Filament, Kind::Process].into_iter().flat_map(|kind| {
                    let names = self.collection(kind).presets.keys().filter_map(|name| name.strip_prefix(&prefix));
                    names.map(move |name| (kind, name.to_owned())).collect::<Vec<_>>()
                });
                bundles.push(Bundle {
                    presets: presets.collect(),
                    name: m["name"].as_str().unwrap_or_else(|| field(&m, "bundle_id")).into(),
                    version: field(&m, "version").into(),
                    subscribed: source == "_subscribed",
                    folder,
                    id,
                });
            }
        }
        bundles.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        bundles
    }

    /// Deletes a bundle and its presets. Another preset takes the place of one that was selected.
    pub fn delete_bundle(&mut self, bundle: &Bundle) -> Result<()> {
        if bundle.folder.is_dir() {
            fs::remove_dir_all(&bundle.folder)?;
        }
        let source = if bundle.subscribed { "_subscribed" } else { "_local" };
        let prefix = format!("{source}/{}/", bundle.id);
        let mut machine = None;
        for kind in Kind::ALL {
            let coll = self.collection_mut(kind);
            coll.presets.retain(|name, _| !name.starts_with(&prefix));
            if let Some(p) = coll.edited.take_if(|p| p.name.starts_with(&prefix))
                && kind == Kind::Machine
            {
                machine = Some(p);
            }
        }
        if let Some(gone) = machine {
            let printers = &self.printers;
            let next = printers.find(gone.inherits()).or_else(|| printers.ordered().next());
            let next = next.ok_or("no printer is left")?.name.clone();
            // This also replaces a process and a filament that are gone.
            return self.select_printer(&next);
        }
        let Some(printer) = self.printers.edited.clone() else { return Ok(()) };
        if self.prints.edited.is_none() {
            let preferred = printer.config.string("default_print_profile").unwrap_or_default();
            let next = self.prints.replacement(&printer, None, preferred).ok_or("no compatible process")?.name.clone();
            self.prints.select(&next, true)?;
        }
        let gone = |name: &String| name.starts_with(&prefix);
        if self.filaments.edited.is_none() || self.filament_names.iter().any(gone) {
            let preferred = printer.config.strings("default_filament_profile").and_then(|v| v.first());
            let preferred = preferred.map_or("", String::as_str);
            let next = self.filaments.replacement(&printer, self.prints.edited.as_ref(), preferred);
            let next = next.ok_or("no compatible filament")?.name.clone();
            if self.filaments.edited.is_none() {
                self.filaments.select(&next, true)?;
            }
            for name in self.filament_names.iter_mut().filter(|name| gone(name)) {
                name.clone_from(&next);
            }
        }
        Ok(())
    }
}
