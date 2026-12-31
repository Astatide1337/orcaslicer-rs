//! DesignPanel and DesignSketchTool. The scene owns the recipe so project
//! saves, backup and editor history all see the same committed changes.
use super::*;
mod arrow;
mod card;
mod files;
mod offer;
mod op;
mod panel;
mod pick;
mod planes;
mod session;
mod text;
mod tools;
mod view;
use orca_cad::{Body, CadFeatureType as Kind, Document, EntityType, Feature, SketchEntity, SketchShape};
use std::collections::BTreeSet;
pub const RECIPE: &str = "Metadata/orca_cad.bin";

/// What the recipe makes, or why it can not be made.
type Bodies = Result<Vec<Body>, &'static str>;

/// The bodies of a recipe, kept so that they are computed only when it changes.
#[derive(Clone)]
struct Built {
    bodies: Arc<Bodies>,
    /// The same ones where Place on face has moved them, and how it did.
    laid: Arc<Bodies>,
    placed: Vec<Option<glam::DAffine3>>,
}

/// The bodies with the feature of the card in place, and what they were made from.
struct Preview {
    revision: u64,
    edit: Option<usize>,
    feature: Feature,
    built: Built,
}

/// The bodies on show, each with its faces and edges.
type Shapes = std::sync::Arc<Vec<(Body, orca_cad::Topology)>>;

#[derive(Default)]
pub struct Design {
    pub enabled: bool,
    /// The sketch that is open.
    pub draft: Option<Feature>,
    /// Entities of the open sketch that are picked.
    pub selection: Vec<usize>,
    tools: tools::Tools,
    session: session::Session,
    card: Option<card::Card>,
    view: view::State,
    /// The line at the foot of the canvas.
    status: String,
    failed: bool,
    /// The reference planes and the bed, as their rows in the tree have them.
    origin: bool,
    bed_hidden: bool,
    hidden: BTreeSet<usize>,
    row: Option<usize>,
    body_row: Option<usize>,
    /// Sides of the next polygon (0 is the hexagon), and whether it is measured to its flats.
    polygon: (u32, bool),
    /// How each body was moved to lie on a face.
    placed: Vec<Option<glam::DAffine3>>,
    section: Option<files::Cut>,
    /// The field and the text of the expression rows.
    expression: (usize, String),
    /// The feature being renamed and the name so far.
    renaming: Option<(usize, String)>,
    /// The face, edge or corner that is picked on a solid, and the one under the pointer.
    solid: pick::Solid,
    hover: pick::Solid,
    /// The bodies on show with their faces and edges.
    shapes: Option<Shapes>,
    /// The bodies of the project, as of this revision.
    built: Option<(u64, Built)>,
    preview: Option<Preview>,
    #[cfg(test)]
    computed: usize,
    body_visible: Vec<bool>,
    text: Option<text::Text>,
    variable: Option<panel::Variable>,
}

impl Design {
    pub(super) fn reset_body_view(&mut self) {
        self.placed.clear();
        self.built = None;
        self.preview = None;
        self.section = None;
        self.body_visible.clear();
        self.body_row = None;
        self.solid = Default::default();
        self.hover = Default::default();
        self.row = None;
        self.hidden.clear();
        self.card = None;
        self.draft = None;
        self.session = Default::default();
        self.status.clear();
    }
    fn compute(&mut self, d: &Document) -> Built {
        #[cfg(test)]
        {
            self.computed += 1;
        }
        let bodies = Arc::new(d.recompute());
        Built { laid: bodies.clone(), bodies, placed: vec![] }
    }

    /// The bodies of the project, computed again only when the project has changed.
    fn bodies(&mut self, revision: u64, d: &Document) -> Built {
        let kept = self.built.take().filter(|(of, _)| *of == revision);
        let mut built = kept.map_or_else(|| self.compute(d), |(_, built)| built);
        built.lay(&self.placed);
        self.built = Some((revision, built.clone()));
        built
    }

    /// The bodies with the feature of the card, computed again only when one of them has changed.
    fn card_bodies(&mut self, d: &Document) -> Option<Built> {
        let Some(card) = &self.card else {
            self.preview = None;
            return None;
        };
        // `d` is the project as it was when its bodies were made, which a key may have changed since.
        let revision = self.built.as_ref()?.0;
        let same = |p: &Preview| p.revision == revision && p.edit == card.edit && p.feature == card.feature;
        let mut preview = match self.preview.take().filter(same) {
            Some(kept) => kept,
            None => {
                let (edit, feature, next) = (card.edit, card.feature.clone(), card::candidate(d, card));
                Preview { revision, edit, feature, built: self.compute(&next) }
            }
        };
        preview.built.lay(&self.placed);
        let built = preview.built.clone();
        self.preview = Some(preview);
        Some(built)
    }

    /// A point of the sketch is held by the pointer.
    #[cfg(unix)]
    pub fn dragging(&self) -> bool {
        self.session.grabbed.is_some()
    }
    fn say(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.failed = false;
    }
    fn fail(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.failed = true;
    }
    /// `DesignPanel::menu_can_undo_redo`
    fn can_step(&self, editor: &Editor, redo: bool) -> bool {
        match &self.draft {
            Some(_) => self.can_step_sketch(redo),
            None => self.card.is_none() && !self.session.choosing && editor.recipes.steps(redo) > 0,
        }
    }
    /// `DesignPanel::do_undo_redo`: a step of the open sketch or else of the recipe. Returns what there is to say.
    fn history(&mut self, editor: &mut Editor, redo: bool, cat: &Language) -> Option<String> {
        let nothing = if redo { "Nothing to redo" } else { "Nothing to undo" };
        if self.draft.is_some() {
            return (!self.step_sketch(redo)).then(|| cat.tr(nothing).to_owned());
        }
        if self.card.is_some() || self.session.choosing {
            return Some(cat.tr("Finish or cancel the current tool first (Esc)").to_owned());
        }
        if !editor.step_design(redo) {
            return Some(cat.tr(nothing).to_owned());
        }
        self.tools.selection.clear();
        self.selection.clear();
        self.solid = Default::default();
        self.hover = Default::default();
        self.row = None;
        self.view.stamp += 1;
        let steps = editor.recipes.steps(redo);
        let [one, many] = if redo {
            ["Redo  (%zu more step)", "Redo  (%zu more steps)"]
        } else {
            ["Undo  (%zu more step)", "Undo  (%zu more steps)"]
        };
        Some(cat.plural(one, many, steps as u32).replace("%zu", &steps.to_string()))
    }
}
/// The undo steps of the recipe, like those of `CadDocument`.
#[derive(Default)]
pub struct Recipes {
    past: Vec<Option<Arc<Vec<u8>>>>,
    future: Vec<Option<Arc<Vec<u8>>>>,
    /// Goes up with each change of the recipe, also with a step back.
    pub revision: u64,
}
impl Recipes {
    /// Another project was opened.
    pub fn forget(&mut self) {
        self.past.clear();
        self.future.clear();
        self.revision += 1;
    }
    fn steps(&self, redo: bool) -> usize {
        if redo { self.future.len() } else { self.past.len() }
    }
}
impl Editor {
    /// Takes one step of the recipe back, or does it again. False if there is none.
    fn step_design(&mut self, redo: bool) -> bool {
        let Recipes { past, future, revision } = &mut self.recipes;
        let (from, to) = if redo { (future, past) } else { (past, future) };
        let Some(next) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.scene.cad, next));
        *revision += 1;
        true
    }
    pub fn design_doc(&self) -> Result<Document, String> {
        self.scene.cad.as_ref().map_or_else(|| Ok(Document::default()), |v| Document::decode(v).map_err(String::from))
    }
    pub fn commit_design(&mut self, d: &Document) -> Result<(), String> {
        d.recompute()?;
        self.keep_design(d)
    }
    /// Stores the recipe as it is, also when a step of it can not be built.
    fn keep_design(&mut self, d: &Document) -> Result<(), String> {
        let mut evaluated = d.clone();
        evaluated.recipe.features = d.recipe.evaluated()?;
        let before = self.scene.cad.replace(Arc::new(evaluated.encode()));
        let Recipes { past, future, revision } = &mut self.recipes;
        past.push(before);
        // `CadDocument::k_undo_cap`
        if past.len() > 200 {
            past.remove(0);
        }
        future.clear();
        *revision += 1;
        Ok(())
    }
    fn send_bodies(&mut self, bodies: &[(&Body, String)], assembly: Option<String>) -> Result<(), String> {
        self.edit(|s| {
            if s.calibration.is_some() {
                return Err("Start a new project before importing into a calibration print".into());
            }
            let first = s.model.objects.len();
            for (i, (body, label)) in bodies.iter().enumerate() {
                let mesh = orca_mesh::IndexedTriangleSet::new(
                    body.vertices.iter().map(|v| v.map(|x| x as f32)).collect(),
                    body.triangles.iter().map(|t| t.map(|i| i as usize)).collect(),
                )
                .map_err(|_| "Invalid CAD mesh")?;
                if i == 0 || assembly.is_none() {
                    let obj = s.model.add_object();
                    obj.name = assembly.as_ref().unwrap_or(label).clone();
                    obj.add_instance(Default::default());
                    obj.config.insert("extruder", orca_config::Value::Int(1));
                }
                let obj = s.model.objects.last_mut().unwrap();
                obj.add_volume(mesh, orca_model::ModelVolumeType::ModelPart).name = label.clone();
                if assembly.is_some() && i + 1 < bodies.len() {
                    continue;
                }
                // ObjectList::load_mesh_object centers the assembly once,
                // after each volume has retained its own placement.
                obj.sort_volumes(true);
                obj.translate(obj.bounding_box_exact().center().map(|x| -x));
                let [x, y] = s.design_cell()?;
                let obj = s.model.objects.last_mut().unwrap();
                obj.translate_instances([x.into(), y.into(), 0.]);
                obj.ensure_on_bed(false);
                let inst = &mut obj.instances[0];
                inst.assemble = Some((inst.transform, [0.; 3]));
            }
            s.selected = (first..s.model.objects.len()).collect();
            Ok(())
        })
    }
}
impl App {
    fn set_commit_mode(&mut self, separate: bool) {
        self.desktop.config.settings["app"]["design_commit_mode"] = if separate { "bodies" } else { "assembly" }.into();
        self.desktop.dirty = true;
    }
    fn commit_bodies(&mut self, bodies: &[Body]) -> Result<(), String> {
        if bodies.is_empty() {
            return Err(self.tr("Nothing to commit — add a feature first"));
        }
        // DesignPanel::on_commit uses the pick mesh for one body and
        // filters the per-body meshes only for multi-body documents.
        self.design.body_visible.resize(bodies.len(), true);
        let parts: Vec<_> = bodies
            .iter()
            .enumerate()
            .filter(|(i, _)| bodies.len() == 1 || self.design.body_visible[*i])
            .map(|(i, body)| {
                let name = if bodies.len() == 1 {
                    self.tr("Design Body")
                } else {
                    self.tr("Design Body %d").replace("%d", &(i + 1).to_string())
                };
                (body, name)
            })
            .collect();
        if parts.is_empty() {
            return Err(self.tr("All bodies hidden — show one before committing"));
        }
        let assembly = (parts.len() > 1 && self.desktop.text("design_commit_mode") != "bodies")
            .then(|| self.tr("Design Assembly"));
        self.editor.send_bodies(&parts, assembly)
    }

    /// DesignPanel::on_commit: the bodies go to the plate and the Prepare page shows.
    fn send_to_plate(&mut self, bodies: &[Body]) -> Result<(), String> {
        self.commit_bodies(bodies)?;
        self.pages.selected = None;
        self.home = false;
        self.preview.leave_file();
        self.message.clear();
        Ok(())
    }

    pub fn design_shown(&self) -> bool {
        self.home && self.pages.selected == Some("Design")
    }
    pub fn can_step_design(&self, redo: bool) -> bool {
        self.design.can_step(&self.editor, redo)
    }
    pub fn step_design(&mut self, redo: bool) {
        if let Some(text) = self.design.history(&mut self.editor, redo, &self.cat) {
            self.design.say(text);
        }
    }

    pub fn design_page(&mut self, ui: &mut Ui, rs: Option<&eframe::egui_wgpu::RenderState>) {
        if let Err(e) = self.design_ui(ui, rs) {
            let text = self.tr(&e);
            self.design.fail(text);
        }
    }

    fn design_ui(&mut self, ui: &mut Ui, rs: Option<&eframe::egui_wgpu::RenderState>) -> Result<(), String> {
        let d = match self.editor.design_doc() {
            Ok(d) => d,
            Err(error) => {
                ui.colored_label(Color32::RED, self.tr(&error));
                return Ok(());
            }
        };
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let bodies = self.design.bodies(self.editor.recipes.revision, &d).laid;
        self.design_keys(ui.ctx(), &d, &bodies)?;
        self.design_bar(ui, &d, &bodies)?;
        self.design_panel(ui, &d, &bodies)?;
        self.design_canvas(ui, rs, &d, &bodies)?;
        self.variable_dialog(ui.ctx(), &d)?;
        self.rename_dialog(ui.ctx(), &d)?;
        self.text_dialog(ui.ctx(), &d)
    }
}

#[cfg(test)]
fn sketch(mode: usize, a: [f64; 2], b: [f64; 2]) -> Option<Feature> {
    use session::Mode::*;
    let tool = [Rect, Circle, Line, Arc, Ellipse, Polygon, Slot][mode];
    session::fixture(tool, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_cad::ExtrudeEnd;
    #[test]
    fn a_renamed_feature_keeps_its_name_and_a_boolean_uses_up_its_tool() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let pad = Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 5., ..Default::default() };
        let mut d = Document::default();
        d.recipe.features = vec![sketch(0, [-10., -10.], [10., 10.]).unwrap(), pad.clone(), pad];
        app.editor.commit_design(&d)?;
        app.design.row = Some(1);
        app.start_rename(&d);
        assert!(app.design.renaming.is_some());
        app.rename(&d, 1, "Base")?;
        assert_eq!(app.editor.design_doc()?.recipe.features[1].name, "Base");
        d.recipe.features.push(Feature {
            kind: Kind::Boolean,
            target_body: 0,
            bool_tool_body: 1,
            mode: orca_cad::BooleanMode::Add,
            ..Default::default()
        });
        assert_eq!(d.body_features(), [1]);
        assert_eq!(d.recompute()?.len(), 1);
        Ok(())
    }

    #[test]
    fn copied_and_replaced_bodies_recompute() -> Result<(), String> {
        let mut d = Document::default();
        let pad = Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 5., ..Default::default() };
        d.recipe.features = vec![
            sketch(0, [-10., -10.], [10., 10.]).unwrap(),
            pad.clone(),
            Feature { kind: Kind::Transform, xf_copy: true, xf_translate: [30., 0., 0.], ..Default::default() },
            Feature { kind: Kind::Mirror, mirror_keep_original: true, ..Default::default() },
            Feature { kind: Kind::Transform, xf_copy: true, enabled: false, ..Default::default() },
            Feature { distance: 7., ..pad },
        ];
        assert_eq!(d.recompute()?.iter().map(|b| b.volume).collect::<Vec<_>>(), [2000., 2000., 2000., 2800.]);
        Ok(())
    }

    #[test]
    fn viewing_an_extrusion_keeps_signed_and_expression_depths() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let ctx = Context::default();
        let mut d = Document::default();
        d.recipe.features.push(sketch(0, [-10., -10.], [10., 10.]).unwrap());
        let mut op = Feature {
            kind: Kind::Extrude,
            sketch_ref: 0,
            distance: -5.,
            extrude_end: ExtrudeEnd::TwoSided,
            ..Default::default()
        };
        op.expr.insert("distance2".into(), "2+1".into());
        d.recipe.features.push(op);
        app.editor.commit_design(&d)?;
        let original = app.editor.design_doc()?;
        assert_eq!(original.recipe.features[1].distance2, 3.);
        let revision = app.editor.revision;
        let _ = ctx.run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| app.design_ui(ui, None).unwrap());
        });
        assert_eq!(app.editor.design_doc()?.recipe.features[1].distance, -5.);
        assert_eq!(app.editor.design_doc()?.encode(), original.encode());
        assert_eq!(app.editor.revision, revision);
        Ok(())
    }
    #[test]
    fn sketch_through_prepare_and_project_archive() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut e = Editor::default();
        let mut d = Document::default();
        d.recipe.features.push(sketch(0, [-10., -10.], [10., 10.]).unwrap());
        e.commit_design(&d)?;
        d.recipe.features.push(Feature {
            kind: Kind::Extrude,
            name: "Extrude".into(),
            sketch_ref: 0,
            distance: 5.,
            ..Default::default()
        });
        e.commit_design(&d)?;
        assert!(e.step_design(false));
        assert_eq!(e.design_doc()?.recipe.features.len(), 1);
        assert!(e.step_design(true) && !e.step_design(true));
        e.send_bodies(&[(&d.recompute()?[0], "Design Body".into())], None)?;
        let path = temp.path().join("design.3mf");
        std::fs::write(&path, e.scene.project()?).unwrap();
        let mut fresh = Editor::default();
        fresh.load(&path)?;
        assert_eq!(fresh.scene.model.objects.len(), 1);
        assert_eq!(fresh.design_doc()?.encode(), d.encode());
        assert_eq!(fresh.design_doc()?.recompute()?[0].volume, 2000.);
        Ok(())
    }
    #[test]
    fn the_steps_of_the_design_tab_are_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        app.design.enabled = true;
        (app.home, app.pages.selected) = (true, Some("Design"));
        app.editor.send_bodies(&[(&two_boxes().recompute().unwrap()[0], "Box".into())], None).unwrap();
        app.editor.scene.selected = [0].into();
        app.editor.recipes.forget();
        app.mark_saved();
        let revision = app.editor.revision;
        let mut d = Document::default();
        d.recipe.features.push(sketch(0, [-10., -10.], [10., 10.]).unwrap());
        app.editor.commit_design(&d).unwrap();
        assert!(app.dirty());
        let ctx = Context::default();
        let key = |app: &mut App, key, modifiers| {
            let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
            let input = RawInput { events: vec![event], modifiers, ..Default::default() };
            let _ = ctx.run(input, |ctx| app.draw(ctx, None));
        };
        let steps = |app: &App| app.editor.design_doc().unwrap().recipe.features.len();
        let both = Modifiers::COMMAND | Modifiers::SHIFT;
        for (chord, left) in [
            ((Key::Z, Modifiers::COMMAND), 0),
            ((Key::Y, Modifiers::COMMAND), 1),
            ((Key::Z, Modifiers::COMMAND), 0),
            ((Key::Z, both), 1),
        ] {
            key(&mut app, chord.0, chord.1);
            assert_eq!((steps(&app), app.tab()), (left, "Design"), "{chord:?} {}", app.design.status);
        }
        // The keys of the plate leave it alone from here, and the sliced plate stays good.
        for (press, modifiers) in
            [(Key::Delete, Modifiers::NONE), (Key::D, Modifiers::COMMAND), (Key::K, Modifiers::COMMAND)]
        {
            key(&mut app, press, modifiers);
        }
        assert_eq!((app.editor.scene.model.objects.len(), app.editor.revision), (1, revision));
        // A step of the plate keeps the design.
        app.editor.command("delete_selected").unwrap();
        app.editor.command("undo").unwrap();
        assert_eq!((app.editor.scene.model.objects.len(), steps(&app)), (1, 1));
        // In a sketch the shape drawn last goes, with what was done to it since.
        let f = d.recipe.features[0].clone();
        app.design.open_sketch(f.clone(), Some(0));
        let mut two = f.clone();
        two.entities.push(SketchEntity { kind: EntityType::Circle, radius: 3., ..Default::default() });
        app.design.draft = Some(two);
        let last = f.entities.len();
        app.design.draft.as_mut().unwrap().entities[last].radius = 4.;
        for (redo, count) in [(false, last), (true, last + 1)] {
            app.step_design(redo);
            assert_eq!(app.design.draft.as_ref().unwrap().entities.len(), count);
        }
        assert_eq!(app.design.draft.as_ref().unwrap().entities[last].radius, 4.);
        assert!(!app.can_step_design(true));
        // The tabs are walked in their order.
        app.design.draft = None;
        key(&mut app, Key::Tab, Modifiers::COMMAND);
        assert_eq!(app.tab(), "Prepare");
        key(&mut app, Key::Tab, both);
        assert_eq!(app.tab(), "Design");
        // A printer without an address has no page: its tab is passed, and nothing is asked.
        let tabs = app.tabs().len() - 1;
        for _ in 0..tabs {
            key(&mut app, Key::Tab, Modifiers::COMMAND);
            assert!(app.tab() != "Device" && app.connection.is_none());
        }
        assert_eq!(app.tab(), "Design");
    }
    #[test]
    fn commit_to_plate_preserves_all_design_bodies() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut doc = Document::default();
        for x in [0., 35.] {
            let mut base = Feature::default();
            base.plane.origin = [x, 0., 0.];
            let sketch_ref = doc.recipe.features.len() as i32;
            doc.recipe.features.push(base);
            doc.recipe.features.push(Feature { kind: Kind::Extrude, sketch_ref, distance: 5., ..Default::default() });
        }
        app.editor.commit_design(&doc)?;
        let bodies = doc.recompute()?;
        app.commit_bodies(&bodies)?;
        let objects = &app.editor.scene.model.objects;
        assert_eq!(objects.len(), 1);
        let assembly = &objects[0];
        assert_eq!(assembly.volumes.len(), 2);
        assert_eq!(assembly.name, "Design Assembly");
        assert_eq!(assembly.volumes[0].name, "Design Body 1");
        assert_eq!(assembly.volumes[1].name, "Design Body 2");
        let bounds = assembly.bounding_box_exact();
        assert_eq!(bounds.max[0] - bounds.min[0], 55.);
        assert_eq!(bounds.min[2], 0.);
        assert!(assembly.instances[0].assemble.is_some());
        let path = temp.path().join("assembly.3mf");
        std::fs::write(&path, app.editor.scene.project()?).unwrap();
        let mut reopened = Editor::default();
        reopened.load(&path)?;
        let saved = &reopened.scene.model.objects[0];
        assert_eq!(saved.volumes.len(), 2);
        assert_eq!(saved.volumes[1].name, "Design Body 2");
        assert_eq!(saved.bounding_box_exact().size()[0], 55.);
        assert_eq!(reopened.design_doc()?.encode(), doc.encode());
        app.editor.command("undo")?;
        assert!(app.editor.scene.model.objects.is_empty());
        app.desktop.dirty = false;
        app.set_commit_mode(true);
        assert!(app.desktop.dirty);
        assert_eq!(app.desktop.text("design_commit_mode"), "bodies");
        app.commit_bodies(&bodies)?;
        let objects = &app.editor.scene.model.objects;
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[1].name, "Design Body 2");
        assert!(objects.iter().all(|o| o.volumes.len() == 1));
        Ok(())
    }

    #[test]
    fn commit_filters_hidden_bodies_without_renumbering() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut d = Document::default();
        d.recipe.features.push(Feature::default());
        for distance in [3., 4., 5.] {
            d.recipe.features.push(Feature { kind: Kind::Extrude, sketch_ref: 0, distance, ..Default::default() });
        }
        app.editor.commit_design(&d)?;
        let bodies = d.recompute()?;
        app.design.body_visible = vec![false, true];
        app.commit_bodies(&bodies)?;
        let assembly = &app.editor.scene.model.objects[0];
        assert_eq!(assembly.volumes.len(), 2);
        assert_eq!(assembly.volumes[0].name, "Design Body 2");
        assert_eq!(assembly.volumes[1].name, "Design Body 3");
        app.design.body_visible = vec![false, true, false];
        app.commit_bodies(&bodies)?;
        assert_eq!(app.editor.scene.model.objects[1].name, "Design Body 2");
        app.design.body_visible.fill(false);
        let revision = app.editor.revision;
        assert_eq!(app.commit_bodies(&bodies).unwrap_err(), "All bodies hidden — show one before committing");
        assert_eq!(revision, app.editor.revision);
        assert_eq!(app.editor.design_doc()?.encode(), d.encode());
        Ok(())
    }

    fn frame(app: &mut App) {
        let _ = Context::default().run(Default::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| app.design_ui(ui, None).unwrap());
        });
    }

    /// A box of 20 by 10 by 5, and one of 10 by 10 by 10 that it overlaps.
    fn two_boxes() -> Document {
        let mut d = Document::default();
        let mut other = Feature { width: 10., height: 10., ..Default::default() };
        other.plane.origin = [10., 0., 2.];
        let pad = |sketch_ref, distance| Feature { kind: Kind::Extrude, sketch_ref, distance, ..Default::default() };
        d.recipe.features =
            vec![Feature { width: 20., height: 10., ..Default::default() }, pad(0, 5.), other, pad(2, 10.)];
        d
    }

    #[test]
    fn a_frame_without_changes_computes_no_body() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let d = two_boxes();
        app.editor.commit_design(&d)?;
        let frames = |app: &mut App, more: usize, what: &str| {
            let before = app.design.computed;
            frame(app);
            assert_eq!(app.design.computed - before, more, "{what}");
            let shapes = app.design.shapes.clone().unwrap();
            frame(app);
            assert_eq!(app.design.computed - before, more, "{what}, once more");
            assert!(Arc::ptr_eq(&shapes, app.design.shapes.as_ref().unwrap()), "{what}: faces read again");
            shapes.len()
        };
        assert_eq!(frames(&mut app, 1, "the first frame"), 2);
        let cut =
            Feature { kind: Kind::Cut, target_body: 0, cut_offset: 2., cut_keep_lower: true, ..Default::default() };
        app.design.card = Some(card::Card { feature: cut, edit: None });
        assert_eq!(frames(&mut app, 1, "a card opens"), 3);
        app.design.card.as_mut().unwrap().feature.cut_offset = 3.;
        assert_eq!(frames(&mut app, 1, "its number changes"), 3);
        app.design.placed = vec![Some(glam::DAffine3::from_rotation_x(1.))];
        assert_eq!(frames(&mut app, 0, "a body is placed"), 3);
        // One that can not be built is not tried again either.
        app.design.card.as_mut().unwrap().feature.target_body = 7;
        assert_eq!(frames(&mut app, 1, "a step that fails"), 2);
        app.design.card = None;
        assert_eq!(frames(&mut app, 0, "the card closes"), 2);
        app.step_design(false);
        assert_eq!(frames(&mut app, 1, "undo"), 0);
        Ok(())
    }

    #[test]
    fn another_project_shows_its_own_bodies() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut one = two_boxes();
        one.recipe.features.truncate(2);
        for (d, count) in [(two_boxes(), 2), (one, 1)] {
            assert!(app.reset_project());
            app.editor.commit_design(&d)?;
            frame(&mut app);
            assert_eq!(app.design.shapes.as_ref().unwrap().len(), count);
        }
        Ok(())
    }

    #[test]
    fn a_key_that_changes_the_project_shows_in_the_next_frame() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        app.editor.commit_design(&two_boxes())?;
        frame(&mut app);
        app.design.row = Some(3);
        let key = Event::Key {
            key: Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let input = RawInput { events: vec![key], ..Default::default() };
        let _ = Context::default().run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| app.design_ui(ui, None).unwrap());
        });
        assert_eq!(app.editor.design_doc()?.recipe.features.len(), 3);
        frame(&mut app);
        assert_eq!(app.design.shapes.as_ref().unwrap().len(), 1);
        Ok(())
    }

    #[test]
    fn a_picked_face_or_edge_of_a_placed_body_is_the_one_that_changes() -> Result<(), String> {
        use glam::DVec3 as W;
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        let mut d = two_boxes();
        d.recipe.features.truncate(2);
        app.editor.commit_design(&d)?;
        frame(&mut app);
        // On its end at x = 10, so that the 20 stand up.
        let faces = |app: &App| app.design.shapes.as_ref().unwrap()[0].1.faces.clone();
        let end = faces(&app).iter().position(|f| f.normal.is_some_and(|n| n[0] > 0.9)).unwrap();
        app.design.solid = pick::Solid::Face(0, end);
        app.place_on_face();
        frame(&mut app);
        let (body, topology) = app.design.shapes.as_ref().unwrap()[0].clone();
        let [low, high] = body.bounds();
        assert!(low[2].abs() < 1e-9 && (high[2] - 20.).abs() < 1e-9, "{low:?} {high:?}");
        // The numbers belong to the faces that are seen: each lies in the plane it tells of.
        for (n, face) in topology.faces.iter().enumerate() {
            let (at, normal) = (W::from(face.centroid), W::from(face.normal.unwrap()));
            for &t in &face.triangles {
                assert_eq!(topology.face_of[t], n);
                assert!(
                    body.triangles[t]
                        .iter()
                        .all(|&i| (W::from(body.vertices[i as usize]) - at).dot(normal).abs() < 1e-9)
                );
            }
        }
        for edge in &topology.edges {
            assert!(edge.points.iter().all(|&p| body.vertices.iter().any(|&v| W::from(v).distance(p.into()) < 1e-9)));
        }
        // The face that was on top is a side now. Pushing it by 2 mm makes that way 2 mm longer.
        let old_top = topology.faces.iter().position(|f| {
            (W::from(f.normal.unwrap()).x.abs() - 1.).abs() < 1e-9 && {
                let raw = &app.design.built.as_ref().unwrap().1.bodies;
                raw.as_ref().as_ref().unwrap()[0].topology().faces[topology.face_of[f.triangles[0]]].normal.unwrap()[2]
                    > 0.9
            }
        });
        let face = old_top.unwrap();
        app.design.solid = pick::Solid::Face(0, face);
        let d = app.editor.design_doc()?;
        let built = app.design.bodies(app.editor.recipes.revision, &d);
        app.open_card(&d, &built.laid, Kind::Extrude);
        app.design.card.as_mut().unwrap().feature.distance = 2.;
        app.confirm_card(&d)?;
        frame(&mut app);
        let grown = app.design.shapes.as_ref().unwrap()[0].0.clone();
        assert!((grown.volume - 1400.).abs() < 1e-6, "{}", grown.volume);
        let size = |b: &Body| W::from(b.bounds()[1]) - W::from(b.bounds()[0]);
        assert!((size(&grown) - size(&body)).distance(W::X * 2.) < 1e-9, "{} {}", size(&body), size(&grown));
        // An edge that ran up through the 5 mm is rounded where it was picked.
        let edge = 4;
        let picked = app.design.shapes.as_ref().unwrap()[0].1.edges[edge].points.clone();
        app.design.solid = pick::Solid::Edge(0, vec![edge]);
        let d = app.editor.design_doc()?;
        let built = app.design.bodies(app.editor.recipes.revision, &d);
        app.open_card(&d, &built.laid, Kind::Fillet);
        app.confirm_card(&d)?;
        frame(&mut app);
        let round = app.design.shapes.as_ref().unwrap()[0].0.clone();
        let far = |p: [f64; 3]| round.vertices.iter().map(|&v| W::from(v).distance(p.into())).fold(f64::MAX, f64::min);
        for &p in &grown.vertices {
            let on = picked.iter().any(|&q| W::from(p).distance(q.into()) < 1e-6);
            assert_eq!(far(p) > 0.5, on, "{p:?}");
        }
        Ok(())
    }
}
