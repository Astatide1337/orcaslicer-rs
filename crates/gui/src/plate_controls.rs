//! Plate-specific overrides, arrangement controls and read-only assembly projection.
use super::*;
use orca_config::{DynamicConfig, defs::PRINT_CONFIG};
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
    explode: f32,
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
                self.view = None;
                ui.close();
            }
        });
    }
    pub(super) fn assembly(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        ui.horizontal(|ui| {
            ui.heading(self.tr("Assembly View"));
            if ui
                .add(Slider::new(&mut self.prepare.panels.explode, 0.0..=3.).text(self.cat.tr("Explosion ratio")))
                .changed()
            {
                self.view = None;
            }
            if ui.button(self.tr("Return")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                self.prepare.panels.assembly = false;
                self.view = None;
                self.fit = true;
            }
        });
        if !self.prepare.panels.assembly {
            return;
        }
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let s = &self.editor.scene;
        self.camera.navigate(ui, &r, s, &mut self.fit, &mut self.previous_size, &self.desktop);
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                let mut a = s.clone();
                a.selected.clear();
                a.focus = None;
                for o in &mut a.model.objects {
                    for i in &mut o.instances {
                        if let Some((t, d)) = i.assemble {
                            i.transform = t;
                            i.translate(d.map(|x| x * f64::from(self.prepare.panels.explode)));
                        }
                    }
                    for v in &mut o.volumes {
                        let t = &mut v.transform;
                        t.set_offset(t.offset().map(|x| x * (1. + f64::from(self.prepare.panels.explode))));
                    }
                }
                self.view = Some(Arc::new(render::View::build(rs, &a, self.editor.revision, false, false, None)));
            }
            if let Some(view) = &self.view {
                view.paint(rs, ui.painter(), rect, self.camera.matrix(V2::new(rect.width(), rect.height())), None);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
