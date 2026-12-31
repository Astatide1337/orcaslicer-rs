//! `Plater::priv::replace_with_stl` and `reload_from_disk`: parts take the mesh of a file again.
use crate::{App, dialog, import, questions::Question, scene::Scene};
use orca_model::{Model, ModelVolume, ObjectId, Standing};
use std::path::{Path, PathBuf};

/// The files that are looked for before parts are read again.
#[derive(Default)]
pub struct Reload {
    revision: u64,
    parts: Vec<(ObjectId, ObjectId)>,
    found: Vec<PathBuf>,
    missing: Vec<PathBuf>,
    /// Files with another name that the user wants instead.
    replaced: Vec<(PathBuf, PathBuf)>,
}

fn same_name(a: &Path, b: &Path) -> bool {
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    !name(a).is_empty() && name(a) == name(b)
}

/// The only part of a file, which is all that can replace a part.
pub(crate) fn single(path: &Path) -> Result<ModelVolume, &'static str> {
    let model = import::model(path).map_err(|_| "")?;
    let several = "Unable to replace with more than one volume";
    let [object] = <[_; 1]>::try_from(model.objects).map_err(|o| if o.is_empty() { "" } else { several })?;
    let [part] = <[_; 1]>::try_from(object.volumes).map_err(|_| several)?;
    Ok(part)
}

impl Scene {
    /// Puts the only part of a file in the place of a part.
    pub(crate) fn replace_part(&mut self, i: usize, j: usize, new: ModelVolume, keep_paint: bool) {
        let o = &mut self.model.objects[i];
        let old = o.volumes[j].id;
        o.replace_volume(j, new, Standing::File, keep_paint);
        if self.focus == Some(old) {
            self.focus = Some(o.volumes[j].id);
        }
        o.sort_volumes(true);
        if let [only] = &o.volumes[..] {
            o.name.clone_from(&only.name);
        }
    }
    /// `reloadable_volumes`: the chosen parts that came from a file.
    pub(crate) fn reloadable(&self) -> Vec<(ObjectId, ObjectId)> {
        let from_file = |v: &ModelVolume| !v.source.builtin && Path::new(&v.source.input_file).extension().is_some();
        let volumes = self.chosen_volumes().into_iter().flat_map(|(i, parts)| {
            let o = &self.model.objects[i];
            parts.into_iter().map(|j| &o.volumes[j]).filter(|v| from_file(v)).map(|v| (o.id, v.id)).collect::<Vec<_>>()
        });
        volumes.collect()
    }
    fn place(&self, (object, part): (ObjectId, ObjectId)) -> Option<(usize, usize)> {
        let i = self.model.objects.iter().position(|o| o.id == object)?;
        Some((i, self.model.objects[i].volumes.iter().position(|v| v.id == part)?))
    }
    /// Gives every part that names this file its mesh again. The names of those that are not in it are returned.
    fn reload_parts(
        &mut self,
        parts: &mut [(ObjectId, ObjectId)],
        path: &Path,
        model: &Model,
        keep: [bool; 2],
    ) -> Vec<String> {
        let mut failed = vec![];
        for part in parts {
            let Some((i, j)) = self.place(*part) else { continue };
            let o = &mut self.model.objects[i];
            let old = &o.volumes[j];
            let source = &old.source;
            let has_source = same_name(Path::new(&source.input_file), path);
            if !has_source && !same_name(Path::new(&old.name), path) {
                continue;
            }
            let by_place = || {
                let object = model.objects.get(source.object_idx.unwrap_or(0))?;
                let v = object.volumes.get(source.volume_idx.unwrap_or(0))?;
                same_name(Path::new(&v.source.input_file), Path::new(&source.input_file)).then(|| v.clone())
            };
            let by_name = || {
                model.objects.iter().find_map(|o| {
                    if let Some(v) = o.volumes.iter().find(|v| v.name == old.name) {
                        return Some(v.clone());
                    }
                    // Of a file with several parts, an object can have been added as one part.
                    (o.name == old.name).then(|| {
                        let mut whole = orca_model::ModelObject::default();
                        let v = whole.add_volume(o.raw_mesh(), old.kind);
                        v.name.clone_from(&o.name);
                        v.source.input_file.clone_from(&o.input_file);
                        v.clone()
                    })
                })
            };
            let new = has_source.then(by_place).flatten();
            let new = new.or_else(|| same_name(Path::new(&old.name), path).then(by_name).flatten());
            let Some(new) = new else {
                failed.push(if has_source { source.input_file.clone() } else { old.name.clone() });
                continue;
            };
            let focused = self.focus == Some(old.id);
            o.replace_volume(j, new, Standing::Middle, keep[0]);
            part.1 = o.volumes[j].id;
            if focused {
                self.focus = Some(part.1);
            }
            o.sort_volumes(keep[1]);
        }
        failed
    }
}

impl App {
    /// "Replace 3D file"
    pub(crate) fn replace_part(&mut self) {
        let chosen = self.editor.scene.chosen_volumes();
        let [(i, parts)] = &chosen[..] else { return };
        let (i, &[j]) = (*i, &parts[..]) else { return };
        let source = PathBuf::from(&self.editor.scene.model.objects[i].volumes[j].source.input_file);
        let chooser = dialog::Chooser::new(format!("{}:", self.tr("Select a new file")));
        let path = match chooser.at(source.parent()).kind(self.tr("Supported files")).pick(dialog::MODELS) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(e) => return self.message = e,
        };
        self.replace_with(i, j, &path);
    }
    fn replace_with(&mut self, i: usize, j: usize, path: &Path) {
        let keep = self.desktop.flag("keep_painting");
        match single(path) {
            Ok(new) => {
                let done = self.editor.edit(|s| {
                    s.replace_part(i, j, new, keep);
                    Ok(())
                });
                self.message = done.err().unwrap_or_default();
                self.view = None;
            }
            // The original says nothing about a file that it cannot read.
            Err("") => {}
            Err(e) => self.warning("Error during replacement", self.tr(e)),
        }
    }
    pub(crate) fn warning(&mut self, title: &str, text: String) {
        self.settings.errors.push_back(crate::typed::Message { title: self.tr(title), text, logo: "exclamation" });
    }

    pub(crate) fn reload_from_disk(&mut self) {
        let scene = &self.editor.scene;
        let mut task = Reload { revision: self.editor.revision, parts: scene.reloadable(), ..Default::default() };
        for &part in &task.parts {
            let Some((i, j)) = scene.place(part) else { continue };
            let o = &scene.model.objects[i];
            let source = PathBuf::from(&o.volumes[j].source.input_file);
            // A project that was moved together with its files finds them beside it.
            let beside = Path::new(&o.input_file).parent().filter(|p| !p.as_os_str().is_empty());
            let beside = beside.zip(source.file_name()).map(|(folder, name)| folder.join(name));
            match beside {
                _ if source.exists() => task.found.push(source),
                Some(path) if path.exists() => task.found.push(path),
                _ => task.missing.push(source),
            }
        }
        for list in [&mut task.found, &mut task.missing] {
            list.sort();
            list.dedup();
        }
        self.find_files(task);
    }
    /// Asks for the files that are gone, one after the other, and then reads all of them.
    pub(crate) fn find_files(&mut self, mut task: Reload) {
        if task.revision != self.editor.revision {
            return;
        }
        while let Some(wanted) = task.missing.pop() {
            let name = wanted.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let title = format!("{}:", self.tr("Please select a file"));
            // The system's dialog does not show the name that is looked for.
            let chosen = match dialog::Chooser::new(format!("{title} {name}"))
                .kind(self.tr("Supported files"))
                .pick(dialog::MODELS)
            {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(e) => return self.message = e,
            };
            if !same_name(&wanted, &chosen) {
                self.questions.push(Question::Replace(task, wanted, chosen));
                return;
            }
            let folder = chosen.parent().map(Path::to_owned).unwrap_or_default();
            task.found.push(chosen);
            let beside = |p: &PathBuf| Some(folder.join(p.file_name()?)).filter(|p| p.exists());
            let (found, missing) = task.missing.iter().cloned().partition::<Vec<_>, _>(|p| beside(p).is_some());
            task.found.extend(found.iter().filter_map(beside));
            task.missing = missing;
        }
        self.reload_files(task);
    }
    pub(crate) fn use_instead(&mut self, mut task: Reload, wanted: PathBuf, chosen: PathBuf, yes: bool) {
        if yes {
            task.replaced.push((wanted, chosen));
        }
        self.find_files(task);
    }
    fn reload_files(&mut self, mut task: Reload) {
        task.found.sort();
        task.found.dedup();
        let mut models = vec![];
        for path in task.found {
            match import::model(&path) {
                Ok(model) => models.push((path, model)),
                Err(_) => return,
            }
        }
        let keep = [self.desktop.flag("keep_painting"), self.desktop.text("order_volumes") == "1"];
        let mut failed = vec![];
        let mut refused = false;
        let done = self.editor.edit(|s| {
            for (path, model) in &models {
                failed.extend(s.reload_parts(&mut task.parts, path, model, keep));
            }
            for (wanted, chosen) in &task.replaced {
                for part in &mut task.parts {
                    let Some((i, j)) = s.place(*part) else { continue };
                    if Path::new(&s.model.objects[i].volumes[j].source.input_file) != wanted {
                        continue;
                    }
                    match single(chosen) {
                        Ok(new) => s.replace_part(i, j, new, keep[0]),
                        Err(e) => {
                            refused |= !e.is_empty();
                            break;
                        }
                    }
                }
            }
            Ok(())
        });
        self.message = done.err().unwrap_or_default();
        self.view = None;
        if refused {
            let text = self.tr("Unable to replace with more than one volume");
            self.warning("Error during replacement", text);
        }
        if !failed.is_empty() {
            let text = format!("{}\n{}", self.tr("Unable to reload:"), failed.join("\n"));
            self.warning("Error during reload", text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_model::ModelVolumeType;

    fn stl(path: &Path, side: f64) {
        let mut mesh = orca_mesh::its_make_cube(side, side, side);
        mesh.translate([7., 0., 0.]);
        let mut bytes = vec![];
        orca_project::store_stl(&orca_mesh::TriangleMesh::new(mesh), &mut bytes, true).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    fn app(dir: &Path) -> App {
        let mut app = App::new(dir);
        stl(&dir.join("a.stl"), 10.);
        app.editor.load(&dir.join("a.stl")).unwrap();
        app.editor.scene.selected = [0].into();
        app
    }
    fn size(app: &App, part: usize) -> f64 {
        let v = &app.editor.scene.model.objects[0].volumes[part];
        let (lo, hi) = v.mesh.bounds();
        f64::from(hi[0] - lo[0])
    }

    #[test]
    fn a_reloaded_part_keeps_its_place_and_the_other_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let object = &mut app.editor.scene.model.objects[0];
        object.add_volume(orca_mesh::its_make_cube(2., 2., 2.), ModelVolumeType::NegativeVolume);
        let part = &mut object.volumes[0];
        part.translate([3., 0., 0.]);
        let (place, id) = (part.transform.offset(), part.id);
        stl(&dir.path().join("a.stl"), 16.);
        app.reload_from_disk();
        assert_eq!(app.message, "");
        assert_eq!((size(&app, 0), size(&app, 1)), (16., 2.));
        let part = &app.editor.scene.model.objects[0].volumes[0];
        assert_eq!(part.transform.offset(), place, "the middle stays where it was");
        assert_ne!(part.id, id);
        app.editor.command("undo").unwrap();
        assert_eq!(size(&app, 0), 10.);
    }
    #[test]
    fn files_beside_a_moved_project_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let moved = dir.path().join("moved");
        std::fs::create_dir(&moved).unwrap();
        std::fs::remove_file(dir.path().join("a.stl")).unwrap();
        stl(&moved.join("a.stl"), 12.);
        app.editor.scene.model.objects[0].input_file = moved.join("project.3mf").to_string_lossy().into_owned();
        app.reload_from_disk();
        assert_eq!(size(&app, 0), 12.);
    }
    #[test]
    fn a_part_that_is_gone_from_its_file_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.editor.scene.model.objects[0].volumes[0].source.object_idx = Some(4);
        app.editor.scene.model.objects[0].volumes[0].name = "handle".into();
        app.reload_from_disk();
        let error = app.settings.errors.pop_front().expect("a message");
        assert_eq!(error.title, "Error during reload");
        assert!(error.text.starts_with("Unable to reload:\n") && error.text.ends_with("a.stl"), "{}", error.text);
        assert_eq!(size(&app, 0), 10.);
    }
    #[test]
    fn a_replaced_part_stands_where_its_file_puts_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let before = app.editor.scene.model.objects[0].volumes[0].transform.offset();
        let part = &mut app.editor.scene.model.objects[0].volumes[0];
        part.supported_facets.set_triangle_from_string(0, "4");
        stl(&dir.path().join("b.stl"), 20.);
        app.replace_with(0, 0, &dir.path().join("b.stl"));
        let object = &app.editor.scene.model.objects[0];
        assert_eq!((size(&app, 0), object.name.as_str()), (20., "b.stl"));
        // Both files begin at the same corner, so the middle moves by half the difference.
        assert_eq!(object.volumes[0].transform.offset().map(|x| x.round()), before.map(|x| (x + 5.).round()));
        assert!(!object.volumes[0].supported_facets.is_empty(), "the painting moves to the new surface");
        // A project with two objects cannot replace one part.
        app.editor.load(&dir.path().join("a.stl")).unwrap();
        let two = dir.path().join("two.3mf");
        app.write_file("save_project_as", &two).unwrap();
        app.replace_with(0, 0, &two);
        let error = app.settings.errors.pop_front().expect("a message");
        assert_eq!(error.text, "Unable to replace with more than one volume");
        assert_eq!(size(&app, 0), 20.);
    }
}
