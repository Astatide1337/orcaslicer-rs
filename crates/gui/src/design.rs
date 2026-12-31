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
    body_visible: Vec<bool>,
    text: Option<text::Text>,
    variable: Option<panel::Variable>,
}

impl Design {
    pub(super) fn reset_body_view(&mut self) {
        self.placed.clear();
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
    fn history(&mut self, editor: &mut Editor, id: &str) -> Result<(), String> {
        editor.command(id)?;
        self.tools.selection.clear();
        self.selection.clear();
        self.row = None;
        Ok(())
    }
}
impl Editor {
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
        self.edit(|s| {
            s.cad = Some(Arc::new(evaluated.encode()));
            Ok(())
        })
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
        let mut bodies = d.recompute();
        if let Ok(bodies) = &mut bodies {
            self.design.lay_bodies(bodies);
        }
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
        e.command("undo")?;
        assert_eq!(e.design_doc()?.recipe.features.len(), 1);
        e.command("redo")?;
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
}
