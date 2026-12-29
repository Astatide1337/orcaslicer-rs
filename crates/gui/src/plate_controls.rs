//! Plate-specific overrides, arrangement controls and read-only assembly projection.
use super::*;
use orca_config::{DynamicConfig, Value, defs::PRINT_CONFIG, imex};
use widgets::{Edit, Field};
#[derive(Clone)]
pub(super) struct Placement {
    pub rotations: bool,
    pub multi: bool,
    pub avoid: bool,
    pub align: Option<bool>,
    pub angle: f64,
    pub min_volume: bool,
    pub low_angle: bool,
}
impl Default for Placement {
    fn default() -> Self {
        let p = orca_arrange::OrientParams::default();
        Self {
            rotations: false,
            multi: true,
            avoid: false,
            align: None,
            angle: 60.,
            min_volume: p.min_volume,
            low_angle: p.use_low_angle_face,
        }
    }
}
#[derive(Default)]
pub(super) struct Panels {
    pub request: Option<usize>,
    draft: Option<Plate>,
    pub assembly: bool,
    projection: Assembly,
}
fn assembly_scene(source: &scene::Scene, ratio: f32) -> scene::Scene {
    let mut out = source.clone();
    out.focus = None;
    out.selected.clear();
    out.model.objects.clear();
    for object in &source.model.objects {
        for instance in &object.instances {
            let mut o = object.clone();
            o.instances = vec![instance.clone()];
            let (pose, offset) = instance.assemble.unwrap_or((instance.transform, [0.; 3]));
            o.instances[0].transform = pose;
            for v in &mut o.volumes {
                let t = v.transform;
                let d = std::array::from_fn(|i| (offset[i] + t.offset()[i]) * f64::from(ratio - 1.));
                v.transform.set_offset(t.transform_point(d));
            }
            out.model.objects.push(o);
        }
    }
    out
}
#[derive(Default)]
struct Assembly {
    ratio: f32,
    revision: u64,
    scene: Option<scene::Scene>,
    measure: Option<Box<gizmo::Gizmo>>,
}
impl Assembly {
    fn can_measure(&self) -> bool {
        (self.ratio - 1.).abs() < 1e-2 && self.scene.as_ref().is_some_and(|s| !s.selected.is_empty())
    }
}

struct Plate {
    index: usize,
    revision: u64,
    name: String,
    locked: bool,
    config: DynamicConfig,
    input: Option<(Id, String)>,
}
impl Plate {
    fn apply(self, e: &mut Editor) -> Result<(), String> {
        if self.revision != e.revision {
            return Err("Project changed while editing settings".into());
        }
        e.edit(|s| {
            let p = &mut s.plates.plates[self.index];
            p.name = self.name;
            p.locked = self.locked;
            p.config = self.config;
            Ok(())
        })
    }
}
impl App {
    fn plate_dialog(&mut self, ctx: &Context) {
        let panels = &mut self.prepare.panels;
        if let Some(index) = panels.request.take() {
            let Some(p) = self.editor.scene.plates.plates.get(index) else { return };
            panels.draft = Some(Plate {
                index,
                revision: self.editor.revision,
                name: p.name.clone(),
                locked: p.locked,
                config: p.config.clone(),
                input: None,
            });
        }
        let Some(mut p) = panels.draft.take() else { return };
        let mut save = false;
        let cat = &self.cat;
        let r = Modal::new(Id::new("plate-settings")).show(ctx, |ui| {
            ui.heading(cat.tr("Plate Settings"));
            ui.horizontal(|ui| {
                ui.label(cat.tr("Plate name"));
                ui.text_edit_singleline(&mut p.name);
            });
            ui.checkbox(&mut p.locked, cat.tr("Lock"));
            for (key, label, inherit) in [
                ("curr_bed_type", "Bed type", "Same as Global Plate Type"),
                ("print_sequence", "Print sequence", "Same as Global Print Sequence"),
                ("spiral_mode", "Spiral vase", "Same as Global"),
            ] {
                let Some(def) = PRINT_CONFIG.get(key) else { continue };
                let Some(base) = self.editor.scene.config.get(key) else { continue };
                let options: Vec<_> = if key == "spiral_mode" {
                    vec![("1", "Enable"), ("0", "Disable")]
                } else {
                    def.enum_values
                        .iter()
                        .enumerate()
                        .filter(|(i, v)| !v.is_empty() && (key != "print_sequence" || *i < 2))
                        .map(|(i, &v)| (v, def.enum_labels.get(i).copied().unwrap_or(v)))
                        .collect()
                };
                let value = p.config.get(key).and_then(|v| fields::text(v, 0));
                let current =
                    options.iter().find(|(v, _)| Some(*v) == value.as_deref()).map_or(inherit, |(_, label)| *label);
                ui.horizontal(|ui| {
                    ui.add_sized([130., 20.], Label::new(cat.tr(label)));
                    ComboBox::from_id_salt(key).width(240.).selected_text(cat.tr(current)).show_ui(ui, |ui| {
                        if ui.selectable_label(current == inherit, cat.tr(inherit)).clicked() {
                            p.config.remove(key);
                        }
                        for (v, name) in options {
                            if ui.selectable_label(Some(v) == value.as_deref(), cat.tr(name)).clicked() {
                                match fields::parse(base, 0, v) {
                                    Ok(option) => {
                                        p.config.insert(key, option);
                                    }
                                    Err(e) => self.message = e,
                                }
                            }
                        }
                    });
                });
            }
            // PLATE_IMEX_MODE_ID: machines with several carriages print each plate in a mode.
            if self.editor.scene.config.bool("is_imex") == Some(true) {
                let label = |mode: &str| if mode == imex::PRIMARY { cat.tr("Primary") } else { mode }.to_owned();
                let current = p.config.string("imex_parallel_mode").filter(|m| !m.is_empty());
                let current = current.unwrap_or(imex::PRIMARY).to_owned();
                ui.horizontal(|ui| {
                    ui.add_sized([130., 20.], Label::new(cat.tr("IDEX/IQEX mode")));
                    ComboBox::from_id_salt("imex").width(240.).selected_text(label(&current)).show_ui(ui, |ui| {
                        for mode in imex::choices(&self.editor.scene.config) {
                            if ui.selectable_label(mode == current, label(&mode)).clicked() {
                                if mode == imex::PRIMARY {
                                    p.config.remove("imex_parallel_mode");
                                } else {
                                    p.config.insert("imex_parallel_mode", Value::String(mode));
                                }
                            }
                        }
                    });
                });
            }
            for key in ["skirt_start_angle", "filament_map_mode"] {
                let Some(def) = PRINT_CONFIG.get(key) else { continue };
                let Some(base) = self.editor.scene.config.get(key) else { continue };
                let option = p.config.get(key).unwrap_or(base);
                let field = Field {
                    labels: crate::mode::Labels::new(&self.desktop, self.dark),
                    system: None,
                    cat,
                    def,
                    base,
                    option,
                    slot: 0,
                    enabled: true,
                    single_gantry: false,
                };
                if let Some(edit) = ui.push_id(key, |ui| field.draw(ui, &mut p.input)).inner {
                    match edit {
                        Edit::Bed => {}
                        Edit::Reset(_) => {
                            p.config.remove(key);
                        }
                        Edit::Text(text) => match fields::parse(option, 0, &text) {
                            Ok(v) => {
                                p.config.insert(key, v);
                            }
                            Err(e) => self.message = e,
                        },
                        Edit::Code(_) => {}
                    }
                }
            }
            ui.horizontal(|ui| {
                save = ui.button(cat.tr("OK")).clicked();
                if ui.button(cat.tr("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
        if save {
            if let Err(e) = p.apply(&mut self.editor) {
                self.message = e;
            }
        } else if !r.should_close() {
            panels.draft = Some(p)
        }
    }
    pub(super) fn placement_controls(&mut self, ui: &mut Ui) {
        self.plate_dialog(ui.ctx());
        self.layer_panel(ui.ctx());
        let s = &mut self.editor.scene;
        let cat = &self.cat;
        ui.menu_button("⋯", |ui| {
            if ui.button(cat.tr("Plate Settings")).clicked() {
                self.prepare.panels.request = Some(s.current);
                ui.close();
            }
            ui.menu_button(cat.tr("Arrange"), |ui| {
                let options = &mut s.placement;
                ui.checkbox(&mut options.rotations, cat.tr("Enable rotation"));
                ui.checkbox(&mut options.multi, cat.tr("Allow multiple materials on same plate"));
                ui.checkbox(&mut options.avoid, cat.tr("Avoid extrusion calibration region"));
                ui.horizontal(|ui| {
                    ui.label(cat.tr("Align to Y axis"));
                    for (name, v) in [("Default", None), ("Yes", Some(true)), ("No", Some(false))] {
                        ui.selectable_value(&mut options.align, v, cat.tr(name));
                    }
                });
            });
            ui.menu_button(cat.tr("Auto orientation"), |ui| {
                let options = &mut s.placement;
                ui.add(Slider::new(&mut options.angle, 0.0..=90.).text(cat.tr("Overhang angle")).suffix("°"));
                ui.checkbox(&mut options.min_volume, cat.tr("Minimize support volume"));
                ui.checkbox(&mut options.low_angle, cat.tr("Consider low angle faces"));
            });
            if ui.add_enabled(s.selected.len() == 1, Button::new(cat.tr("Variable layer height"))).clicked() {
                match layers::Layers::start(s) {
                    Ok(l) => self.prepare.layers = Some(l),
                    Err(e) => self.message = e,
                }
                ui.close();
            }
            let available = s.model.objects.iter().any(|o| {
                o.instances.iter().any(|i| i.assemble.is_some())
                    || o.volumes.iter().filter(|v| v.is_model_part()).count() > 1
            });
            if ui.add_enabled(available, Button::new(cat.tr("Assembly View"))).clicked() {
                self.prepare.panels.assembly = true;
                self.prepare.panels.projection = Assembly { ratio: 1., ..Default::default() };
                self.view = None;
                ui.close();
            }
        });
    }
    pub(super) fn assembly(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        let a = &mut self.prepare.panels.projection;
        if a.revision != self.editor.revision || a.scene.is_none() {
            a.revision = self.editor.revision;
            a.measure = None;
            a.scene = Some(assembly_scene(&self.editor.scene, a.ratio));
            self.view = None;
        }
        let mut leave = false;
        ui.horizontal(|ui| {
            ui.heading(self.cat.tr("Assembly View"));
            if ui.add(Slider::new(&mut a.ratio, 1.0..=3.).text(self.cat.tr("Explosion ratio"))).changed() {
                a.scene = Some(assembly_scene(&self.editor.scene, a.ratio));
                a.measure = None;
                self.view = None;
            }
            if ui
                .add_enabled(a.can_measure(), Button::new(self.cat.tr("Measure")).selected(a.measure.is_some()))
                .clicked()
            {
                let s = a.scene.as_ref().unwrap();
                a.measure = if a.measure.is_some() {
                    None
                } else {
                    gizmo::Gizmo::new("gizmo_measure", s, *s.selected.first().unwrap()).map(Box::new)
                };
            }
            leave = ui.button(self.cat.tr("Return")).clicked();
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) && a.measure.take().is_none() {
            leave = true;
        }
        if leave {
            *a = Assembly::default();
            self.prepare.panels.assembly = false;
            self.view = None;
            self.fit = true;
            return;
        }
        let s = a.scene.as_mut().unwrap();
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        self.camera.navigate(ui, &r, s, &mut self.fit, &mut self.previous_size, &self.desktop);
        let m = self.camera.matrix(V2::new(rect.width(), rect.height()));
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            let hit = gizmo::pick(s, m, V2::new(2. * p.x, -2. * p.y));
            if let Some(tool) = &mut a.measure {
                if let Some(h) = hit
                    && s.selected.contains(&h.object)
                    && let Err(e) = tool.select(s, h)
                {
                    self.message = e;
                }
            } else {
                if !ui.input(|i| i.modifiers.command) {
                    s.selected.clear();
                }
                if let Some(h) = hit
                    && !s.selected.insert(h.object)
                {
                    s.selected.remove(&h.object);
                }
                self.view = None;
            }
        }
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                self.view = Some(Arc::new(render::View::build(rs, s, self.editor.revision, false, false, None)));
            }
            self.view.as_ref().unwrap().paint(rs, ui.painter(), rect, m, None);
        }
        if let Some(tool) = &mut a.measure {
            tool.draw_picks(&ui.painter_at(rect), |p| {
                let v = m.project_point3(glam::DVec3::from(p).as_vec3());
                rect.center() + vec2(v.x, -v.y) * rect.size() * 0.5
            });
            let mut open = true;
            Window::new(self.cat.tr("Measure")).open(&mut open).show(ui.ctx(), |ui| {
                if let Err(e) = tool.controls(ui, s) {
                    self.message = e;
                }
            });
            if !open {
                a.measure = None;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projected_selection_is_independent() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let obj = &mut e.scene.model.objects[0];
        let original = obj.instances[0].transform;
        let mut pose = original;
        pose.set_offset([10., 20., 30.]);
        obj.instances[0].assemble = Some((pose, [1., 2., 3.]));
        obj.volumes[0].transform =
            orca_geometry::assemble_transform([2., 0., 0.], [0., 0., std::f64::consts::FRAC_PI_2], [1.; 3], [1.; 3]);
        let mut a = Assembly { ratio: 1., scene: Some(assembly_scene(&e.scene, 1.)), ..Default::default() };
        assert!(!a.can_measure());
        a.scene.as_mut().unwrap().selected.insert(0);
        assert!(a.can_measure());
        a.ratio = 1.1;
        assert!(!a.can_measure());
        let s = assembly_scene(&e.scene, 2.);
        let o = &s.model.objects[0];
        let origin = o.instances[0].transform.compose(o.volumes[0].transform).offset();
        for (x, y) in origin.into_iter().zip([10., 23., 33.]) {
            assert!((x - y).abs() < 1e-9, "{origin:?}");
        }
        assert_eq!(e.scene.model.objects[0].instances[0].transform, original);
        Ok(())
    }
    #[test]
    fn plate_round_trip() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let mut config = DynamicConfig::default();
        config.insert("spiral_mode", orca_config::Value::Bool(true));
        Plate { index: 0, revision: e.revision, name: "Upper".to_owned(), locked: true, config, input: None }
            .apply(&mut e)?;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("plates.3mf");
        job::save_new(&f, &e.scene.project()?)?;
        let mut r = Editor::default();
        r.load(&f)?;
        let p = &r.scene.plates.plates[0];
        assert_eq!(p.name, "Upper");
        assert!(p.locked);
        assert_eq!(p.config.bool("spiral_mode"), Some(true));
        e.command("undo")?;
        assert!(!e.scene.plates.plates[0].locked);
        Ok(())
    }
}
