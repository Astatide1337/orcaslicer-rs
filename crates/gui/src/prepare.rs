//! Prepare-only controls and object list.
use super::*;
use crate::fields::Scope;

#[derive(Default)]
pub(super) struct Prepare {
    pub layers: Option<layers::Layers>,
    pub panels: plate_controls::Panels,
    pub imex_picker: Option<imex_picker::Picker>,
    pub parameters: parameters::Parameters,
    pub tree: tree::Tree,
    pub collapsed: bool,
    pub labels: bool,
    pub collisions: bool,
    pub object_focus: bool,
    pub brush: Option<painting::Brush>,

    pub wireframe: bool,
    pub dial: Option<Box<dial::Dial>>,
    pub pending: Option<edit_worker::Pending>,
    pub ear_drag: Option<ears::Drag>,
    pub operation: Option<(usize, u64, operations::Operation)>,
    pub start: Option<Pos2>,
    pub drag: Option<prime_tower::Drag>,
    pub tools: manipulation::tools::Tools,
}

pub(super) fn shortcut(chord: &str) -> Option<Key> {
    Some(match chord {
        "+" => Key::Plus,
        "-" => Key::Minus,
        "LEFT" => Key::ArrowLeft,
        "RIGHT" => Key::ArrowRight,
        "UP" => Key::ArrowUp,
        "DOWN" => Key::ArrowDown,
        "PAGEUP" => Key::PageUp,
        "HOME" => Key::Home,
        "END" => Key::End,
        "?" => Key::Questionmark,
        "PAGEDOWN" => Key::PageDown,
        _ => match chord.rsplit('+').next()? {
            "RETURN" => Key::Enter,
            "DELETE" => Key::Delete,
            "TAB" => Key::Tab,
            "SPACE" => Key::Space,
            k => Key::from_name(k)?,
        },
    })
}

impl App {
    /// The sidebar in its first width and shown.
    pub fn reset_window_layout(&mut self, ctx: &Context) {
        ctx.data_mut(|d| d.remove::<containers::panel::PanelState>(Id::new("sidebar")));
        self.prepare.collapsed = false;
    }
    pub(super) fn objects(&mut self, ui: &mut Ui) {
        let mut command = None;
        let reload = self.editor.enabled("reload_from_disk");
        let fillable = self.editor.enabled("fill_copies");
        let mut choices = tree::Choices::new(self);
        let scene = &mut self.editor.scene;
        let side = scene.primitive_side();
        let mut rows = vec![Vec::new(); scene.plates.plates.len() + 1];
        for (i, o) in scene.model.objects.iter().enumerate() {
            let mut plates = std::collections::BTreeSet::new();
            for j in 0..o.instances.len() {
                plates.insert(scene.plates.find_instance((i, j)).unwrap_or(scene.plates.plates.len()));
            }
            for plate in plates {
                rows[plate].push(i);
            }
        }
        ScrollArea::vertical().max_height(200.).id_salt("objects").show(ui, |ui| {
            for (plate, items) in rows.iter().enumerate() {
                let valid = plate < scene.plates.plates.len();
                if !valid && items.is_empty() {
                    continue;
                }
                ui.push_id(plate, |ui| {
                    if valid {
                        let response = ui.selectable_label(plate == scene.current, {
                            let p = &scene.plates.plates[plate];
                            format!(
                                "{} {} {} {}",
                                self.cat.tr("Plate"),
                                plate + 1,
                                p.name,
                                if p.locked { "🔒" } else { "" }
                            )
                        });
                        if response.clicked() || response.secondary_clicked() {
                            scene.current = plate;
                            scene.focus = None;
                            scene.selected.clear();
                            self.fit = true;
                            self.view = None;
                        }
                        response.context_menu(|ui| {
                            if ui.button(self.cat.tr("Plate Settings")).clicked() {
                                self.prepare.panels.request = Some(plate);
                                ui.close();
                            }
                            ui.menu_button(self.cat.tr("Add Primitive"), |ui| {
                                choices.shapes(ui, &self.cat, side, None)
                            });
                            for (id, label) in [
                                ("select_all", "Select all objects"),
                                ("arrange_plate", "Arrange"),
                                ("orient_plate", "Auto orient"),
                                ("move_plate_front", "Move plate to the front"),
                                ("delete_plate", "Delete plate"),
                            ] {
                                let enabled = if id == "move_plate_front" {
                                    plate > 0 && scene.calibration.is_none()
                                } else if id == "delete_plate" {
                                    scene.plates.plates.len() > 1 && scene.calibration.is_none()
                                } else {
                                    !items.is_empty()
                                };
                                if ui.add_enabled(enabled, Button::new(self.cat.tr(label))).clicked() {
                                    command = Some(id);
                                    ui.close();
                                }
                            }
                        });
                    } else {
                        ui.strong(self.cat.tr("Outside"));
                    }

                    for &i in items {
                        ui.indent(i, |ui| {
                            let o = &scene.model.objects[i];
                            let label = if o.instances.len() > 1 {
                                format!("{} (×{})", o.name, o.instances.len())
                            } else {
                                o.name.clone()
                            };
                            let filament = o.config.int("extruder").unwrap_or(1).max(1);
                            let printable = tree::rows::printed(o);
                            let id = o.id;
                            let response = ui
                                .horizontal(|ui| {
                                    let color = scene
                                        .config
                                        .strings("filament_colour")
                                        .and_then(|v| v.get(filament as usize - 1))
                                        .map_or("#26A69A", String::as_str);
                                    let [r, g, b, _] = orca_config::flush::parse_color4(color);
                                    let fg = if 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) > 128000 {
                                        Color32::BLACK
                                    } else {
                                        Color32::WHITE
                                    };
                                    ui.menu_button(
                                        RichText::new(filament.to_string())
                                            .background_color(Color32::from_rgb(r, g, b))
                                            .color(fg),
                                        |ui| {
                                            if !scene.selected.contains(&i) {
                                                scene.selected = [i].into();
                                            }
                                            scene.focus = None;
                                            choices.filament(ui, &self.cat, scene);
                                        },
                                    );
                                    let r = ui.selectable_label(
                                        scene.selected.contains(&i) && scene.focus().is_none(),
                                        label,
                                    );
                                    choices.printable(ui, &self.cat, i, None, printable);
                                    r
                                })
                                .inner
                                .interact(Sense::drag());
                            choices.drag_row(ui, &response, tree::rows::Row::Object(id), scene);
                            if response.clicked() || response.secondary_clicked() {
                                scene.focus = None;
                                self.prepare.object_focus = true;
                                if valid && scene.current != plate {
                                    scene.current = plate;
                                    self.fit = true;
                                }
                                if !(ui.input(|i| i.modifiers.command)
                                    || response.secondary_clicked() && scene.selected.contains(&i))
                                {
                                    scene.focus = None;
                                    scene.selected.clear();
                                }
                                if !scene.selected.insert(i) && response.clicked() {
                                    scene.selected.remove(&i);
                                }
                                self.settings.scope = Scope::Object(id);
                                self.view = None;
                            }
                            response.context_menu(|ui| {
                                choices.object(ui, &self.cat, &scene.model.objects[i], scene, side);
                                choices.filament(ui, &self.cat, scene);
                                for (id, name, key) in shortcuts().filter(|(id, _, _)| {
                                    matches!(
                                        *id,
                                        "copy"
                                            | "reload_from_disk"
                                            | "cut"
                                            | "clone_selected"
                                            | "add_instance"
                                            | "remove_instance"
                                            | "toggle_auto_drop"
                                            | "toggle_printable"
                                            | "delete_selected"
                                    )
                                }) {
                                    let single = matches!(id, "add_instance" | "remove_instance");
                                    if ui
                                        .add_enabled(
                                            (!single || scene.selected.len() == 1)
                                                && (id != "reload_from_disk" || reload),
                                            Button::new(self.cat.tr(name)).shortcut_text(key),
                                        )
                                        .clicked()
                                    {
                                        command = Some(id);
                                        ui.close();
                                    }
                                }
                                for (id, name, about) in [
                                    (
                                        "fill_copies",
                                        "Fill bed with copies",
                                        "Fill the remaining area of bed with copies of the selected object",
                                    ),
                                    (
                                        "fill_instances",
                                        "Fill bed with instances",
                                        "Fill the remaining area of bed with instances of the selected object",
                                    ),
                                ] {
                                    let button = ui.add_enabled(fillable, Button::new(self.cat.tr(name)));
                                    if button.on_hover_text(self.cat.tr(about)).clicked() {
                                        command = Some(id);
                                        ui.close();
                                    }
                                }
                                let fit = Button::new(self.cat.tr("Scale to build volume"));
                                if ui
                                    .add_enabled(scene.can_fit(), fit)
                                    .on_hover_text(self.cat.tr("Scale an object to fit the build volume"))
                                    .clicked()
                                {
                                    command = Some("fit_print_volume");
                                    ui.close();
                                }
                            });
                            if let Some(focus) = ui
                                .indent("children", |ui| {
                                    choices.children(ui, &self.cat, plate, i, scene, &mut self.settings.scope)
                                })
                                .inner
                            {
                                match focus {
                                    Some(id) => scene.choose(i, id, ui.input(|i| i.modifiers.command)),
                                    None => (scene.selected, scene.focus) = ([i].into(), None),
                                }
                                self.view = None;
                                self.prepare.object_focus = true;
                            }
                        });
                    }
                });
            }
        });
        self.tree_dialog(ui.ctx(), choices);
        if let Some(id) = command {
            self.action(id, ui.ctx());
        }
    }
}

/// Only evaluate mesh intersections when the drag completes.
pub(super) fn select_rect(scene: &mut scene::Scene, m: glam::Mat4, min: V2, max: V2) {
    for (i, obj) in scene.model.objects.iter().enumerate() {
        let mesh = obj.mesh();
        if mesh.indices().iter().any(|face| {
            let p = face.map(|v| m.project_point3(Vec3::from(mesh.vertices()[v])).truncate());
            if p.iter().any(|v| v.cmpge(min).all() && v.cmple(max).all()) {
                return true;
            }
            let mut lo = p[0];
            let mut hi = p[0];
            for &v in &p[1..] {
                lo = lo.min(v);
                hi = hi.max(v);
            }
            if lo.cmpgt(max).any() || hi.cmplt(min).any() {
                return false;
            }
            let center = (min + max) * 0.5;
            let half = (max - min) * 0.5;
            (0..3).all(|j| {
                let n = (p[(j + 1) % 3] - p[j]).perp();
                let d = n.dot(p[j] - center);
                let other = n.dot(p[(j + 2) % 3] - center);
                let extent = half.dot(n.abs());
                d.min(other) <= extent && d.max(other) >= -extent
            })
        }) {
            scene.selected.insert(i);
        }
    }
}

impl App {
    pub(super) fn side(&mut self, ctx: &Context) {
        SidePanel::left("sidebar").default_width(345.).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for i in 0..self.editor.scene.plates.plates.len() {
                    if ui
                        .selectable_label(self.editor.scene.current == i, format!("{} {}", self.tr("Plate"), i + 1))
                        .clicked()
                    {
                        self.editor.scene.current = i;
                        self.editor.scene.focus = None;
                        self.editor.scene.selected.clear();
                        self.view = None;
                        self.fit = true;
                    }
                }
                if ui
                    .add_enabled(self.enabled("add_plate"), Button::new("+"))
                    .on_hover_text(self.tr("Add plate"))
                    .clicked()
                {
                    self.action("add_plate", ctx);
                }
                if self.enabled("move_plate_front") {
                    let image = self.icon(if self.dark { "plate_move_front_dark" } else { "plate_move_front" });
                    let button = image.map_or_else(
                        || Button::new("⇤"),
                        |image| Button::image(image.fit_to_exact_size(Vec2::splat(16.))),
                    );
                    if ui.add(button).on_hover_text(self.tr("Move plate to the front")).clicked() {
                        self.action("move_plate_front", ctx);
                    }
                }
                for (id, label) in
                    [("arrange_plate", "Arrange"), ("orient_plate", "Auto orient"), ("delete_plate", "Delete plate")]
                {
                    if ui.add_enabled(self.enabled(id), Button::new(self.tr(label))).clicked() {
                        self.action(id, ctx);
                    }
                }
            });
            ui.separator();
            ui.strong(self.tr("Objects"));
            self.objects(ui);
            ui.separator();
            self.settings_panel(ui);
        });
    }
}

/// Full-height PartPlate exclusion prisms, including the per-extruder groups
/// selected by DynamicConfig. PrintConfig uses 1e-6 mm coordinate units.
pub(super) fn collision_edges(scene: &scene::Scene) -> Vec<[Vec3; 2]> {
    let mut edges = Vec::new();
    for r in scene.config.get_bed_excluded_regions().iter().filter(|r| r.collision) {
        let bottom = if r.has_z_range { r.z_min } else { 0. };
        for plate in &scene.plates.plates {
            let [x, y, _] = plate.origin;
            let point = |i: usize, z: f64| {
                let [a, b] = r.polygon[i % r.polygon.len()];
                Vec3::new((x + a as f64 * 1e-6) as f32, (y + b as f64 * 1e-6) as f32, z as f32)
            };
            for i in 0..r.polygon.len() {
                edges.push([point(i, bottom), point(i + 1, bottom)]);
                edges.push([point(i, r.z_max), point(i + 1, r.z_max)]);
                edges.push([point(i, bottom), point(i, r.z_max)]);
            }
        }
    }
    edges
}

impl Prepare {
    pub(super) fn window(&self) -> Option<&gizmo::Gizmo> {
        match &self.operation {
            Some((_, _, operations::Operation::Window(g))) => Some(g),
            _ => None,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collision_prism_and_shortcut_keys() {
        let mut scene = scene::Scene::default();
        scene.config.append_bed_exclude_volumes("2..9;0x0,5x0,5x8,0x8");
        let edges = collision_edges(&scene);
        assert_eq!(edges.len(), 12);
        assert!(edges.contains(&[Vec3::new(5., 8., 2.), Vec3::new(5., 8., 9.)]));
        for (id, _, chord) in shortcuts().filter(|r| !r.2.is_empty()) {
            assert!(shortcut(chord).is_some(), "{id} {chord}");
        }
    }
    #[test]
    fn moving_to_front_preserves_commands_and_history() -> Result<(), String> {
        use orca_model::custom_gcode::{Info, Item, Type};
        let mut e = Editor::default();
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(cube)?;
        e.scene.plates.plates[0].name = "Base".into();
        e.command("add_plate")?;
        e.load(cube)?;
        e.scene.plates.plates[1].name = "Cap".into();
        let instructions = Info {
            gcodes: vec![Item {
                print_z: 2.,
                kind: Type::Custom,
                extruder: 1,
                color: String::new(),
                extra: "M117 Cap".into(),
            }],
            ..Default::default()
        };
        e.scene.model.plates_custom_gcodes.insert(1, instructions.clone());
        e.scene.config.set("wipe_tower_x", orca_config::Value::Floats(vec![50., 75.])).unwrap();
        e.command("move_plate_front")?;
        assert_eq!(e.scene.current, 0);
        assert!(!e.enabled("move_plate_front"));
        assert_eq!(e.scene.plates.plates[0].name, "Cap");
        assert_eq!(e.scene.plates.find_instance((1, 0)), Some(0));
        assert_eq!(e.scene.config.floats("wipe_tower_x"), Some([75., 50.].as_slice()));
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plates.3mf");
        std::fs::write(&path, e.scene.project()?).unwrap();
        let mut reopened = Editor::default();
        reopened.load(&path)?;
        assert_eq!(reopened.scene.plates.plates[0].name, "Cap");
        assert_eq!(reopened.scene.plates.plates[1].name, "Base");
        assert_eq!(reopened.scene.model.plates_custom_gcodes[&0].gcodes, instructions.gcodes);
        e.command("undo")?;
        assert_eq!(e.scene.current, 1);
        assert_eq!(e.scene.plates.find_instance((1, 0)), Some(1));
        assert_eq!(e.scene.config.floats("wipe_tower_x"), Some([50., 75.].as_slice()));
        assert_eq!(e.scene.model.plates_custom_gcodes[&1], instructions);
        e.command("redo")?;
        assert_eq!(e.scene.current, 0);
        assert_eq!(e.scene.plates.find_instance((1, 0)), Some(0));
        Ok(())
    }
    #[test]
    fn plate_selection_instances_and_history() -> Result<(), String> {
        let mut e = Editor::default();
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(cube)?;
        e.command("add_plate")?;
        e.load(cube)?;
        e.command("select_all")?;
        assert_eq!(e.scene.selected, [1].into());
        let first = e.scene.model.objects[0].bounding_box_exact();
        e.command("add_instance")?;
        let o = &e.scene.model.objects[1];
        assert_eq!(o.instances.len(), 2);
        assert_ne!(o.instances[0].id, o.instances[1].id);
        assert!(e.enabled("remove_instance"));
        e.command("remove_instance")?;
        assert!(!e.enabled("remove_instance"));
        e.command("toggle_printable")?;
        assert!(!e.scene.model.objects[1].instances[0].printable);
        e.command("undo")?;
        assert!(e.scene.model.objects[1].instances[0].printable);
        e.command("arrange_plate")?;
        assert_eq!(e.scene.model.objects[0].bounding_box_exact(), first);
        e.command("select_all_plates")?;
        assert_eq!(e.scene.selected.len(), 2);
        e.scene.focus = None;
        e.scene.selected.clear();
        let center = V2::from_array([first.center()[0] as f32, first.center()[1] as f32]);
        select_rect(&mut e.scene, glam::Mat4::IDENTITY, center - V2::ONE, center + V2::ONE);
        assert_eq!(e.scene.selected, [0].into());
        e.command("delete_plate")?;
        assert_eq!(e.scene.plates.plates.len(), 1);
        e.command("undo")?;
        assert_eq!(e.scene.plates.plates.len(), 2);
        Ok(())
    }
}
