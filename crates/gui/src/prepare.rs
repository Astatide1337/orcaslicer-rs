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
    /// The sidebar shows the objects and their settings.
    pub object_settings: bool,
    pub menu: canvas_controls::Menu,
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
        "ESC" => Key::Escape,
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
    /// The field above the list. It offers the plates, objects and parts whose name has the text in it.
    fn search_objects(&mut self, ui: &mut Ui) {
        let look = look::Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.), Sense::hover());
        ui.painter().rect(rect, 0., look.panel, Stroke::new(1., look.line), StrokeKind::Inside);
        if let Some(icon) = self.icon("search") {
            icon.paint_at(ui, Rect::from_center_size(rect.left_center() + vec2(17., 0.), Vec2::splat(16.)));
        }
        let id = Id::new("search objects");
        let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
        let entry = Rect::from_min_max(rect.min + vec2(26., 0.), rect.max - vec2(4., 0.));
        let hint = RichText::new(self.tr("Search plate, object and part.")).color(look.soft);
        let font = FontId::proportional(40. / 3.);
        let field = TextEdit::singleline(&mut text).id(id.with("field")).frame(false).font(font).hint_text(hint);
        let r = ui.put(entry, field.vertical_align(Align::Center).margin(Margin::ZERO));
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
        }
        let query = text.trim().to_lowercase();
        if query.is_empty() {
            return;
        }
        let scene = &self.editor.scene;
        let mut found = vec![];
        for (n, p) in scene.plates.plates.iter().enumerate() {
            let name = format!("{} {} {}", self.cat.tr("Plate"), n + 1, p.name);
            found.push((name, None, Some(n)));
        }
        for (i, o) in scene.model.objects.iter().enumerate() {
            found.push((o.name.clone(), Some((i, None)), None));
            if o.volumes.len() > 1 {
                found.extend(o.volumes.iter().map(|v| (v.name.clone(), Some((i, Some(v.id))), None)));
            }
        }
        found.retain(|f| f.0.to_lowercase().contains(&query));
        let mut chosen = None;
        let area = Area::new(id.with("list")).order(Order::Foreground).fixed_pos(rect.left_bottom());
        area.show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(rect.width() - 14.);
                ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                    for (name, object, plate) in &found {
                        if ui.selectable_label(false, name).clicked() {
                            chosen = Some((*object, *plate));
                        }
                    }
                });
            });
        });
        let Some((object, plate)) = chosen else { return };
        ui.data_mut(|d| d.remove::<String>(id));
        let scene = &mut self.editor.scene;
        scene.focus = None;
        scene.selected.clear();
        if let Some((i, part)) = object {
            let o = &scene.model.objects[i];
            let id = o.id;
            let home = scene.plates.find_instance((i, 0)).unwrap_or(scene.current);
            match part {
                Some(part) => scene.choose(i, part, false),
                None => scene.selected = [i].into(),
            }
            scene.current = home.min(scene.plates.plates.len() - 1);
            self.settings.scope = part.map_or(Scope::Object(id), |v| Scope::Part(id, v));
            self.prepare.object_focus = true;
        }
        if let Some(n) = plate {
            scene.current = n;
            self.fit = true;
        }
        self.view = None;
    }
    pub(super) fn objects(&mut self, ui: &mut Ui) {
        let mut command = None;
        let reload = self.editor.enabled("reload_from_disk");
        let fillable = self.editor.enabled("fill_copies");
        let mut choices = tree::Choices::new(self);
        let lock = self.icon("lock_closed");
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
        self.search_objects(ui);
        let scene = &mut self.editor.scene;
        // The lower part of the sidebar keeps at least the room of a few settings.
        let tall = (ui.available_height() * 0.341).max(3. * tree::ROW);
        let list = ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).id_salt("objects");
        list.auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for (plate, items) in rows.iter().enumerate() {
                let valid = plate < scene.plates.plates.len();
                ui.push_id(plate, |ui| {
                    let mut open = true;
                    if valid {
                        let p = &scene.plates.plates[plate];
                        let mut text = format!("{} {}", self.cat.tr("Plate"), plate + 1);
                        if !p.name.is_empty() {
                            text += &format!(" ({})", p.name);
                        }
                        let chosen = plate == scene.current && scene.selected.is_empty();
                        let response = tree::line(ui, 21., &text, chosen);
                        if p.locked
                            && let Some(lock) = &lock
                        {
                            let place = response.rect.right_center() - vec2(tree::PRINT, 0.);
                            lock.clone().paint_at(ui, Rect::from_center_size(place, Vec2::splat(16.)));
                        }
                        if !items.is_empty() {
                            open = tree::fold(ui, response.rect, 11., Id::new(("fold plate", plate)));
                        }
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
                        let r = tree::line(ui, 21., self.cat.tr("Outside"), false);
                        if !items.is_empty() {
                            open = tree::fold(ui, r.rect, 11., Id::new(("fold plate", plate)));
                        }
                    }

                    for &i in items.iter().filter(|_| open) {
                        ui.push_id(i, |ui| {
                            let o = &scene.model.objects[i];
                            let label = if o.instances.len() > 1 {
                                format!("{} (×{})", o.name, o.instances.len())
                            } else {
                                o.name.clone()
                            };
                            let filament = o.config.int("extruder").unwrap_or(1).max(1);
                            let more =
                                o.instances.len() > 1 || o.volumes.len() > 1 || !o.layer_config_ranges.is_empty();
                            let printable = tree::rows::printed(o);
                            let id = o.id;
                            let chosen = scene.selected.contains(&i) && scene.focus().is_none();
                            let response = tree::line(ui, 39., &label, chosen);
                            let mut below = true;
                            if more {
                                below = tree::fold(ui, response.rect, 29., Id::new(("fold object", id)));
                            }
                            choices.printable(
                                &mut tree::cell(ui, response.rect, tree::PRINT),
                                &self.cat,
                                i,
                                None,
                                printable,
                            );
                            if scene.config.strings("filament_colour").is_some_and(|v| v.len() > 1) {
                                let mut pressed = false;
                                let place = &mut tree::cell(ui, response.rect, tree::FILAMENT);
                                choices.slot(place, &self.cat, scene, filament, |_| pressed = true);
                                if pressed {
                                    if !scene.selected.contains(&i) {
                                        scene.selected = [i].into();
                                    }
                                    scene.focus = None;
                                }
                            }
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
                            let scope = &mut self.settings.scope;
                            if below && let Some(focus) = choices.children(ui, &self.cat, plate, i, scene, scope) {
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
        self.prepare.tree.choice = choices;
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
