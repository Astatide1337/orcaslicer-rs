//! Plate-specific overrides, arrangement controls and read-only assembly projection.
use super::*;
use orca_config::{DynamicConfig, Value, defs::PRINT_CONFIG, imex};
/// A row of a dialog: the words at the left, the control at the right.
pub(super) fn line<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) {
    let size = vec2(ui.available_width(), 27.);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().interact_size.y = 27.;
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

#[derive(Default)]
pub(super) struct Panels {
    pub request: Option<usize>,
    draft: Option<Plate>,
    /// The plate whose name is edited, the name, and whether the field has yet to take the cursor.
    pub rename: Option<(usize, String, bool)>,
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
    config: DynamicConfig,
    orders: filament_order::Orders,
}
impl Plate {
    fn apply(self, e: &mut Editor) -> Result<(), String> {
        if self.revision != e.revision {
            return Err("Project changed while editing settings".into());
        }
        e.edit(|s| {
            let p = &mut s.plates.plates[self.index];
            p.name = self.name;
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
                config: p.config.clone(),
                orders: filament_order::Orders::new(
                    &p.config,
                    self.editor.scene.config.strings("filament_colour").map_or(1, <[String]>::len),
                ),
            });
        }
        let Some(mut p) = panels.draft.take() else { return };
        let config = &self.editor.scene.config;
        // The printers that have one kind of plate only keep the choice off.
        let beds = self.printer_kind(config).0 || config.bool("support_multi_bed_types") == Some(true);
        let model = config.string("printer_model").unwrap_or_default();
        let refused = self
            .settings
            .bundle
            .as_ref()
            .and_then(|b| b.vendors.values().find_map(|v| v.models.values().find(|m| m.name == model)));
        let refused = refused.map(|m| m.unsupported_beds.clone()).unwrap_or_default();
        let mut save = false;
        let cat = &self.cat;
        let r = Modal::new(Id::new("plate-settings")).margin(30).show(ctx, |ui| {
            crate::controls::title(ui, cat.tr("Plate Settings"));
            crate::controls::keep_margin(ui);
            ui.set_width(596.);
            ui.spacing_mut().item_spacing.y = 15.;
            ui.add_space(5.);
            line(ui, cat.tr("Plate name"), |ui| crate::controls::field(ui, &mut p.name, 240.));
            for (key, label, inherit) in [
                ("curr_bed_type", "Bed type", "Same as Global Plate Type"),
                ("print_sequence", "Print sequence", "Same as Global Print Sequence"),
                ("spiral_mode", "Spiral vase", "Same as Global"),
            ] {
                let Some(def) = PRINT_CONFIG.get(key) else { continue };
                let Some(base) = self.editor.scene.config.get(key) else { continue };
                let options: Vec<_> = match key {
                    "spiral_mode" => vec![("1", "Enable"), ("0", "Disable")],
                    // `to_print_sequence_name`
                    "print_sequence" => def.enum_values.iter().copied().zip(["By Layer", "By Object"]).collect(),
                    _ => def
                        .enum_values
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| !v.is_empty() && !refused.iter().any(|r| r == **v))
                        .map(|(i, &v)| (v, def.enum_labels.get(i).copied().unwrap_or(v)))
                        .collect(),
                };
                let value = p.config.get(key).and_then(|v| fields::text(v, 0));
                let current =
                    options.iter().find(|(v, _)| Some(*v) == value.as_deref()).map_or(inherit, |(_, label)| *label);
                line(ui, cat.tr(label), |ui| {
                    ui.add_enabled_ui(key != "curr_bed_type" || beds, |ui| {
                        ComboBox::from_id_salt(key).width(240.).selected_text(cat.tr(current)).show_ui(ui, |ui| {
                            if crate::controls::row(ui, current == inherit, cat.tr(inherit)).clicked() {
                                p.config.remove(key);
                            }
                            for (v, name) in options {
                                if crate::controls::row(ui, Some(v) == value.as_deref(), cat.tr(name)).clicked() {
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
                });
            }
            // PLATE_IMEX_MODE_ID: machines with several carriages print each plate in a mode.
            if self.editor.scene.config.bool("is_imex") == Some(true) {
                let label = |mode: &str| if mode == imex::PRIMARY { cat.tr("Primary") } else { mode }.to_owned();
                let current = p.config.string("imex_parallel_mode").filter(|m| !m.is_empty());
                let current = current.unwrap_or(imex::PRIMARY).to_owned();
                line(ui, cat.tr("IDEX/IQEX mode"), |ui| {
                    ComboBox::from_id_salt("imex").width(240.).selected_text(label(&current)).show_ui(ui, |ui| {
                        for mode in imex::choices(&self.editor.scene.config) {
                            if crate::controls::row(ui, mode == current, label(&mode)).clicked() {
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
            let height = ui.ctx().content_rect().height() * 0.4;
            ScrollArea::vertical().max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                let c = &self.editor.scene.config;
                let colors = c.strings("filament_colour").unwrap_or_default();
                let mixed = c.bools("filament_is_mixed").is_some_and(orca_config::mixer::has_any_mixed_filament);
                p.orders.draw(ui, cat, colors, mixed);
            });
            ui.add_space(4.);
            crate::controls::answers(ui, |ui| {
                save = crate::controls::main(ui, true, cat.tr("OK")).clicked();
                if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
        if save && let Err(e) = p.orders.store(&mut p.config) {
            self.message = cat.tr(e).to_owned();
            self.prepare.panels.draft = Some(p);
        } else if save {
            let sequence = p.config.enumeration("print_sequence");
            match p.apply(&mut self.editor) {
                Ok(()) => self.notices.print_sequence(sequence, &self.cat),
                Err(e) => self.message = e,
            }
        } else if !r.should_close() {
            self.prepare.panels.draft = Some(p)
        } else if p.revision == self.editor.revision {
            // `Plater::open_platesettings_dialog` renames the plate however the dialog ends.
            self.rename_plate(p.index, p.name);
        }
    }
    fn rename_plate(&mut self, index: usize, name: String) {
        if self.editor.scene.plates.plates.get(index).is_none_or(|p| p.name == name) {
            return;
        }
        let renamed = self.editor.edit(|s| {
            s.plates.plates[index].name = name;
            Ok(())
        });
        if let Err(e) = renamed {
            self.message = e;
        }
    }
    pub(super) fn open_rename(&mut self, index: usize) {
        let name = self.editor.scene.plates.plates.get(index).map(|p| p.name.clone());
        self.prepare.panels.rename = name.map(|name| (index, name, true));
    }
    /// `PlateNameEditDialog`
    fn name_dialog(&mut self, ctx: &Context) {
        let Some((index, mut name, fresh)) = self.prepare.panels.rename.take() else { return };
        let cat = &self.cat;
        let mut save = false;
        let r = Modal::new(Id::new("plate-name")).margin(30).show(ctx, |ui| {
            crate::controls::title(ui, cat.tr("Edit Plate Name"));
            crate::controls::keep_margin(ui);
            ui.set_width(346.);
            ui.add_space(10.);
            line(ui, cat.tr("Plate name"), |ui| {
                let r = crate::controls::field(ui, &mut name, 240.);
                // Once the click that opened the dialog is over.
                if fresh && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                    r.request_focus();
                }
                save |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                name = name.chars().take(250).collect();
            });
            ui.add_space(30.);
            crate::controls::answers(ui, |ui| {
                save |= crate::controls::main(ui, true, cat.tr("OK")).clicked();
                if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
        if save {
            self.rename_plate(index, name);
        } else if !r.should_close() {
            let waiting = fresh && ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
            self.prepare.panels.rename = Some((index, name, waiting));
        }
    }
    pub(super) fn placement_dialogs(&mut self, ctx: &Context) {
        self.plate_dialog(ctx);
        self.name_dialog(ctx);
        self.layer_panel(ctx);
    }
    pub(super) fn orient_menu(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
        let options = &mut self.editor.placement.orient;
        ui.add(Slider::new(&mut options.overhang_angle, 0.0..=90.).text(cat.tr("Overhang angle")).suffix("°"));
        crate::controls::tick(ui, &mut options.min_volume, cat.tr("Minimize support volume"));
        crate::controls::tick(ui, &mut options.use_low_angle_face, cat.tr("Consider low angle faces"));
    }
    pub(super) fn start_layers(&mut self) {
        match layers::Layers::start(&self.editor.scene) {
            Ok(l) => self.prepare.layers = Some(l),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn can_assemble(&self) -> bool {
        self.editor.scene.model.objects.iter().any(|o| {
            o.instances.iter().any(|i| i.assemble.is_some())
                || o.volumes.iter().filter(|v| v.is_model_part()).count() > 1
        })
    }
    pub(super) fn open_assembly(&mut self) {
        self.prepare.panels.assembly = true;
        self.prepare.panels.projection = Assembly { ratio: 1., ..Default::default() };
        self.view = None;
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
            if ui.add(Slider::new(&mut a.ratio, 1.0..=3.).text(self.cat.tr("Explosion Ratio"))).changed() {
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
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            leave = a.measure.is_none();
            if !a.measure.as_mut().is_some_and(|tool| tool.escape_measure()) {
                a.measure = None;
            }
        }
        if leave {
            *a = Assembly::default();
            self.prepare.panels.assembly = false;
            self.view = None;
            self.fit = Some(camera::Fit::Bed);
            return;
        }
        let s = a.scene.as_mut().unwrap();
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let mut reset = self.fit.take().is_some();
        let grabbed = a.measure.as_mut().map(|tool| tool.measure_pointer(s, &self.camera, &r));
        let grabbed = grabbed.transpose().unwrap_or_else(|e| {
            self.message = e;
            None
        });
        if grabbed != Some(true) {
            self.camera.navigate(ui, &r, s, &mut reset, &mut self.previous_size, &mut self.desktop);
        }
        let m = self.camera.matrix(V2::new(rect.width(), rect.height()));
        if r.clicked()
            && a.measure.is_none()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            let hit = gizmo::pick(s, m, V2::new(2. * p.x, -2. * p.y));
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
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                self.view = Some(Arc::new(render::View::build(rs, s, self.editor.revision, false, false, None, false)));
            }
            let faces = a.measure.as_ref().map(|tool| tool.measure_faces(s, &self.camera)).unwrap_or_default();
            let extra = render::Extra { faces: &faces, ..Default::default() };
            self.view.as_ref().unwrap().paint(rs, ui.painter(), rect, m, extra);
        }
        if let Some(mut tool) = a.measure.take() {
            let anchor = self.tool_anchor(rect);
            tool.measure_units(self.desktop.flag("use_inches"));
            let unit = self.tr(if self.desktop.flag("use_inches") { "in" } else { "mm" });
            tool.draw_dimensions(ui, m, self.camera.zoom, (rect, &unit));
            let done = crate::panel::im::show(ui.ctx(), "assembly_view_measure", anchor, rect, |im| {
                self.measure_panel(im, &mut tool)
            });
            if !done {
                self.prepare.panels.projection.measure = Some(tool);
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
        let orders = filament_order::Orders::new(&config, 1);
        e.edit(|s| {
            s.plates.plates[0].locked = true;
            Ok(())
        })?;
        Plate { index: 0, revision: e.revision, name: "Upper".to_owned(), config, orders }.apply(&mut e)?;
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
        assert_eq!(e.scene.plates.plates[0].name, "");
        Ok(())
    }
    #[test]
    fn renaming_a_plate_is_one_undo_step() -> Result<(), String> {
        let mut app = App::new(Path::new("../.."));
        app.open_rename(0);
        assert_eq!(app.prepare.panels.rename, Some((0, String::new(), true)));
        app.rename_plate(0, "Upper".to_owned());
        app.rename_plate(0, "Upper".to_owned());
        assert_eq!(app.editor.scene.plates.plates[0].name, "Upper");
        app.editor.command("undo")?;
        assert_eq!(app.editor.scene.plates.plates[0].name, "");
        Ok(())
    }
}
