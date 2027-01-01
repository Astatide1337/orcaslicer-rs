//! Questions of `Plater.cpp` that a change of the model waits for.
use crate::{App, Language, import::Large, release_dialogs::message_box, reload::Reload};
use eframe::egui::Context;
use orca_edit::BooleanFailure;
use orca_model::ModelObject;
use std::path::PathBuf;

pub(crate) enum Question {
    /// A cut left open edges in the pieces. Holds the revision of the cut.
    OpenCut(u64),
    /// The object to delete is a piece of a cut. The command that deletes it.
    DeleteCut(&'static str),
    /// Pieces of an object that was split float. The object, the revision it is from and the pieces.
    Floating(usize, u64, Vec<ModelObject>),
    TooLarge(Large),
    /// The file wanted, and the one with another name that was chosen.
    Replace(Reload, PathBuf, PathBuf),
}

/// Why `join_parts` kept the positive parts only.
fn failure_text(failure: &BooleanFailure, cat: &Language) -> String {
    let text = cat.tr("Unable to perform boolean operation on model meshes. Only positive parts will be kept. You may fix the meshes and try again.");
    let (reason, name) = match failure {
        BooleanFailure::Empty(name) => ("Reason: part \"%1%\" is empty.", name),
        BooleanFailure::NotBoundAVolume(name) => ("Reason: part \"%1%\" does not bound a volume.", name),
        BooleanFailure::SelfIntersect(name) => ("Reason: part \"%1%\" has self intersection.", name),
        BooleanFailure::Unknown => return text.to_owned(),
    };
    format!("{text} {}", cat.tr(reason).replace("%1%", name))
}

impl App {
    pub(crate) fn question_dialog(&mut self, ctx: &Context) {
        if !self.settings.errors.is_empty() {
            return;
        }
        let Some(question) = self.questions.last() else { return };
        let (title, text, logo, buttons): (_, _, _, &[&str]) = match question {
            Question::DeleteCut(_) => (
                "Delete object which is a part of cut object",
                "You are trying to delete an object which is a part of a cut object.\nThis action will break a cut correspondence.\nAfter that, model consistency can't be guaranteed.",
                "exclamation",
                &["Delete", "Cancel"],
            ),
            Question::OpenCut(_) => (
                "Message",
                "Non-manifold edges be caused by cut tool: do you want to fix now?",
                "OrcaSlicer",
                &["Yes", "Cancel"],
            ),
            Question::Floating(..) => (
                "Object with floating parts was detected",
                "Disable Auto-Drop to preserve Z positioning?\n",
                "question",
                &["Yes", "No"],
            ),
            Question::TooLarge(large) => (
                "Object too large",
                "Your object appears to be too large, do you want to scale it down to fit the print bed automatically?",
                "question",
                if large.must_shrink() { &["Yes"] } else { &["Yes", "No"] },
            ),
            Question::Replace(..) => ("Message", "Do you want to replace it?", "question", &["Yes", "No"]),
        };
        let buttons: Vec<_> = buttons.iter().map(|b| self.tr(b)).collect();
        let buttons: Vec<_> = buttons.iter().map(String::as_str).collect();
        let logo = self.icon(logo);
        let words = (self.tr(title), self.tr(text));
        let Some(answer) = message_box(ctx, "plater question", (&words.0, &words.1), logo, &buttons) else { return };
        let Some(question) = self.questions.pop() else { return };
        self.answer(ctx, question, answer == 0);
    }
    /// `GLGizmoCut3D::perform_cut` and `check_objects_after_cut`, once the pieces are there.
    pub(crate) fn check_cut(&mut self) {
        if !std::mem::take(&mut self.prepare.cutting) {
            return;
        }
        let s = &self.editor.scene;
        let pieces = || s.selected.iter().filter_map(|&i| s.model.objects.get(i));
        let twice = |o: &&ModelObject| {
            let mut names = std::collections::HashSet::new();
            o.volumes.iter().filter(|v| v.cut_info.is_some()).any(|v| !names.insert(&v.name))
        };
        let names: Vec<_> = pieces().filter(twice).map(|o| o.name.as_str()).collect();
        if !names.is_empty() {
            let text = self.cat.plural(
                "Object (%1%) has duplicated connectors. Some connectors may be missing in slicing result.\nPlease report to the OrcaSlicer team in which scenario this issue happened.\nThank you.",
                "Objects (%1%) have duplicated connectors. Some connectors may be missing in slicing result.\nPlease report to the OrcaSlicer team in which scenario this issue happened.\nThank you.",
                names.len() as u32,
            );
            let text = text.replace("%1%", &names.join(", "));
            self.warning("Warning", text);
        }
        let open = |v: &orca_model::ModelVolume| v.mesh.face_neighbors().iter().flatten().any(|n| n.is_none());
        if self.editor.scene.selected.iter().any(|&i| self.editor.scene.model.objects[i].volumes.iter().any(open)) {
            self.questions.push(Question::OpenCut(self.editor.revision));
        }
    }
    fn answer(&mut self, ctx: &Context, question: Question, yes: bool) {
        match question {
            Question::OpenCut(revision) => {
                if yes && revision == self.editor.revision && self.prepare.pending.is_none() {
                    match crate::edit_worker::Pending::repair(&self.editor, ctx, self.desktop.flag("keep_painting")) {
                        Ok(mut task) => {
                            task.amends = true;
                            self.prepare.pending = Some(task);
                        }
                        Err(e) => self.message = e,
                    }
                }
            }
            Question::DeleteCut(id) => {
                if yes {
                    self.edit_command(id);
                }
            }
            Question::Floating(i, revision, mut parts) => {
                if revision == self.editor.revision {
                    parts.iter_mut().for_each(|o| o.auto_drop = !yes);
                    self.place_split(i, parts);
                }
            }
            Question::TooLarge(large) => {
                if let Err(e) = self.shrink_import(large, Some(yes)) {
                    self.message = e;
                }
            }
            Question::Replace(task, wanted, chosen) => self.use_instead(task, wanted, chosen, yes),
        }
    }
    /// Whether a piece of a cut is about to be deleted, which is asked first.
    pub(crate) fn before_delete(&mut self, id: &'static str) -> bool {
        let s = &self.editor.scene;
        let cut = |i: &usize| s.model.objects.get(*i).is_some_and(|o| o.cut_id.is_some());
        let ask = matches!(id, "delete_selected" | "cut") && s.focus().is_none() && s.selected.iter().any(cut);
        if ask {
            self.questions.push(Question::DeleteCut(id));
        }
        ask
    }
    /// "To objects"
    pub(crate) fn split_to_objects(&mut self) {
        /// `SINKING_MIN_Z_THRESHOLD`
        const FLOATING: f64 = 0.05;
        let s = &self.editor.scene;
        let Some(&i) = s.selected.first() else { return };
        let keep_paint = self.desktop.flag("keep_painting");
        let split =
            orca_edit::edit_object(&s.model, i, orca_edit::ObjectEdit::SplitObjects { keep_paint }, |_, _| true);
        let mut parts = match split {
            Ok(parts) => parts,
            Err(e) => return self.message = e,
        };
        if parts.len() < 2 {
            let text = self.tr("The selected object couldn't be split.");
            return self.warning("Warning", text);
        }
        let auto_drop = s.model.objects[i].auto_drop;
        let floats = |o: &ModelObject| {
            o.instances.first().is_some_and(|inst| o.instance_bounding_box(inst, false).min[2] >= FLOATING)
        };
        if auto_drop && parts.iter().any(floats) {
            self.questions.push(Question::Floating(i, self.editor.revision, parts));
            return;
        }
        parts.iter_mut().for_each(|o| o.auto_drop = auto_drop);
        self.place_split(i, parts);
    }
    /// `ObjectList::boolean`: a new object with all parts in one takes the place of the chosen one.
    pub(crate) fn join_parts(&mut self) {
        let s = &self.editor.scene;
        let Some(&i) = s.selected.first() else { return };
        let old = &s.model.objects[i];
        let (parts, failure) = orca_edit::combine_mesh(old);
        let mut whole = orca_mesh::IndexedTriangleSet::default();
        for instance in &old.instances {
            let mut mesh = parts.clone();
            mesh.transform(instance.matrix(false), true);
            whole.merge(&mesh);
        }
        let mut new = ModelObject { name: old.name.clone(), config: old.config.clone(), ..Default::default() };
        new.add_instance(Default::default());
        let part = new.add_volume(whole, orca_model::ModelVolumeType::ModelPart);
        if self.desktop.flag("keep_painting") {
            for v in old.volumes.iter().filter(|v| v.is_model_part()) {
                for instance in &old.instances {
                    part.add_painting(v, instance.matrix(false).compose(v.transform));
                }
            }
        }
        new.ensure_on_bed(false);
        new.center_around_origin(true);
        new.translate_instances(new.origin_translation.map(|v| -v));
        new.origin_translation = Default::default();
        let done = self.editor.edit(|s| {
            s.model.objects.remove(i);
            s.model.objects.push(new);
            s.selected = [s.model.objects.len() - 1].into();
            s.focus = None;
            Ok(())
        });
        self.message = done.err().unwrap_or_default();
        self.view = None;
        if let Some(failure) = failure {
            let text = failure_text(&failure, &self.cat);
            self.notices.error(text);
        }
    }
    fn place_split(&mut self, i: usize, mut parts: Vec<ModelObject>) {
        parts.iter_mut().for_each(|o| o.ensure_on_bed(false));
        let done = self.editor.edit(|s| {
            s.selected = (i..i + parts.len()).collect();
            s.model.objects.splice(i..=i, parts);
            s.focus = None;
            Ok(())
        });
        self.message = done.err().unwrap_or_default();
        self.view = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Key, Modifiers, RawInput};
    use orca_mesh::{IndexedTriangleSet, its_make_cube};
    use orca_model::ModelVolumeType::{ModelPart, NegativeVolume};
    use std::path::Path;

    fn cube(side: f64, at: [f32; 3]) -> IndexedTriangleSet {
        let mut mesh = its_make_cube(side, side, side);
        mesh.translate(at);
        mesh
    }
    /// One object with these parts in the middle of the bed.
    fn app(parts: &[(IndexedTriangleSet, orca_model::ModelVolumeType)]) -> App {
        let mut app = App::new(Path::new("."));
        let mut o = ModelObject { name: "Body".into(), ..Default::default() };
        parts.iter().for_each(|(mesh, kind)| {
            o.add_volume(mesh.clone(), *kind).name = "lid".into();
        });
        let [x, y, _] = app.editor.scene.center();
        o.add_instance(Default::default()).transform.set_offset([x, y, 0.]);
        app.editor
            .edit(|s| {
                s.model.objects.push(o);
                s.selected = [0].into();
                Ok(())
            })
            .unwrap();
        app
    }

    #[test]
    fn a_piece_of_a_cut_is_deleted_after_a_question() {
        let mut app = app(&[(cube(10., [0.; 3]), ModelPart)]);
        assert!(!app.before_delete("delete_selected"), "nothing to ask");
        app.editor.scene.model.objects[0].cut_id = Some(orca_model::CutId { id: 1, check_sum: 2, connectors_cnt: 0 });
        for (yes, left) in [(false, 1), (true, 0)] {
            assert!(app.before_delete("delete_selected"));
            let question = app.questions.pop().unwrap();
            app.answer(&Context::default(), question, yes);
            assert_eq!(app.editor.scene.model.objects.len(), left);
        }
    }
    #[test]
    fn floating_pieces_keep_their_height_when_asked_to() {
        for yes in [true, false] {
            let mut both = cube(10., [0.; 3]);
            both.merge(&cube(10., [30., 0., 20.]));
            let mut app = app(&[(both, ModelPart)]);
            app.split_to_objects();
            assert_eq!(app.editor.scene.model.objects.len(), 1, "waits for the answer");
            let question = app.questions.pop().expect("a question");
            app.answer(&Context::default(), question, yes);
            let objects = &app.editor.scene.model.objects;
            assert_eq!(objects.len(), 2);
            assert!(objects.iter().all(|o| o.auto_drop != yes));
            let low = objects.iter().filter_map(|o| o.min_max_z()).map(|z| z[0]).fold(0., f64::max);
            assert!((low - if yes { 20. } else { 0. }).abs() < 1e-6, "{low}");
        }
    }
    #[test]
    fn a_whole_object_cannot_be_split() {
        let mut app = app(&[(cube(10., [0.; 3]), ModelPart)]);
        app.split_to_objects();
        assert_eq!(app.settings.errors[0].text, "The selected object couldn't be split.");
    }
    #[test]
    fn parts_join_to_one_and_an_open_one_is_named() {
        let mut app = app(&[(cube(10., [0.; 3]), ModelPart), (cube(4., [8., 3., 3.]), NegativeVolume)]);
        let part = &mut app.editor.scene.model.objects[0].volumes[0];
        part.supported_facets.set_triangle_from_string(0, "4");
        app.desktop.config.settings["app"]["keep_painting"] = "true".into();
        let before = app.editor.scene.model.objects[0].bounding_box_exact();
        app.join_parts();
        let [o] = &app.editor.scene.model.objects[..] else { panic!("expected one object") };
        assert_eq!((o.name.as_str(), o.volumes.len()), ("Body", 1));
        assert!((o.volumes[0].mesh.volume() - 968.).abs() < 1e-3);
        let after = o.bounding_box_exact();
        assert!((0..3).all(|k| (after.min[k] - before.min[k]).abs() < 1e-4), "{after:?} {before:?}");
        assert!(!o.volumes[0].supported_facets.is_empty());
        assert!(app.message.is_empty());

        let whole = cube(4., [3.; 3]);
        let open = IndexedTriangleSet::new(whole.vertices().to_vec(), whole.indices()[1..].to_vec()).unwrap();
        let text = failure_text(
            &orca_edit::combine_mesh(&{
                let mut o = ModelObject::default();
                o.add_volume(cube(10., [0.; 3]), ModelPart);
                o.add_volume(open, NegativeVolume).name = "lid".into();
                o
            })
            .1
            .unwrap(),
            &app.cat,
        );
        assert!(text.ends_with("try again. Reason: part \"lid\" does not bound a volume."), "{text}");
    }
    #[test]
    fn an_oversized_model_is_scaled_down_when_asked_to() {
        for (yes, side) in [(true, false), (false, true)] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = App::new(dir.path());
            let path = dir.path().join("big.stl");
            let mut bytes = vec![];
            orca_project::store_stl(&orca_mesh::TriangleMesh::new(cube(6000., [0.; 3])), &mut bytes, true).unwrap();
            std::fs::write(&path, bytes).unwrap();
            app.begin_import(vec![path], false, false);
            for _ in 0..200 {
                app.import_dialog(&Context::default(), None);
                if !app.questions.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(app.editor.scene.model.objects.is_empty());
            // The question is on every page, also on the first one.
            app.home = true;
            let ctx = Context::default();
            for key in [None, Some(if yes { Key::Enter } else { Key::Escape })] {
                let event = |pressed| {
                    let modifiers = Modifiers::NONE;
                    key.map(|key| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                };
                let events = [true, false].into_iter().filter_map(event).collect();
                let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.draw(ctx, None));
            }
            let b = app.editor.scene.model.objects[0].bounding_box_exact();
            assert_eq!(b.max[0] - b.min[0] > 5999., side, "{}", app.message);
        }
    }
}
