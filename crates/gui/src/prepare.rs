//! Prepare-only controls and object list.
use super::*;
use crate::fields::Scope;

#[derive(Default)]
pub(super) struct Prepare {
    pub zoom_to_mouse: bool,
    pub collapsed: bool,
    pub labels: bool,
    pub brush: Option<painting::Brush>,
    pub measure: Option<Vec<Vec3>>,
    pub wireframe: bool,
    pub preferences: bool,
    pub search: Option<String>,
    pub operation: Option<(usize, u64, operations::Operation)>,
    #[cfg(test)]
    pub x_field: Option<Id>,
    pub start: Option<Pos2>,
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
    pub(super) fn objects(&mut self, ui: &mut Ui) {
        let mut command = None;
        let scene = &mut self.editor.scene;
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
                        let response = ui.selectable_label(
                            plate == scene.current,
                            format!("{} {}", self.cat.tr("Plate"), plate + 1),
                        );
                        if response.clicked() || response.secondary_clicked() {
                            scene.current = plate;
                            scene.selected.clear();
                            self.fit = true;
                            self.view = None;
                        }
                        response.context_menu(|ui| {
                            for (id, label) in [
                                ("select_all", "Select all objects"),
                                ("arrange_plate", "Arrange"),
                                ("orient_plate", "Auto orient"),
                                ("delete_plate", "Delete plate"),
                            ] {
                                let enabled = if id == "delete_plate" {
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
                        let o = &scene.model.objects[i];
                        ui.indent(i, |ui| {
                            let label = if o.instances.len() > 1 {
                                format!("{} (×{})", o.name, o.instances.len())
                            } else {
                                o.name.clone()
                            };
                            let response = ui.selectable_label(
                                scene.selected.contains(&i),
                                if o.printable { label } else { format!("⊘ {label}") },
                            );
                            if response.clicked() || response.secondary_clicked() {
                                if valid && scene.current != plate {
                                    scene.current = plate;
                                    self.fit = true;
                                }
                                if !(ui.input(|i| i.modifiers.command)
                                    || response.secondary_clicked() && scene.selected.contains(&i))
                                {
                                    scene.selected.clear();
                                }
                                if !scene.selected.insert(i) && response.clicked() {
                                    scene.selected.remove(&i);
                                }
                                self.settings.scope = Scope::Object(o.id);
                                self.view = None;
                            }
                            response.context_menu(|ui| {
                                for (id, name, key) in shortcuts().filter(|(id, _, _)| {
                                    matches!(
                                        *id,
                                        "copy"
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
                                            !single || scene.selected.len() == 1,
                                            Button::new(self.cat.tr(name)).shortcut_text(key),
                                        )
                                        .clicked()
                                    {
                                        command = Some(id);
                                        ui.close();
                                    }
                                }
                            });
                            if o.volumes.len() > 1 {
                                ui.indent("parts", |ui| {
                                    for part in &o.volumes {
                                        let scope = Scope::Part(o.id, part.id);
                                        if ui.selectable_label(scope == self.settings.scope, &part.name).clicked() {
                                            self.settings.scope = scope;
                                            scene.selected = [i].into();
                                            self.view = None;
                                        }
                                    }
                                });
                            }
                        });
                    }
                });
            }
        });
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

#[cfg(test)]
mod tests {
    use super::*;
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
        e.command("remove_instance")?;
        e.command("toggle_printable")?;
        assert!(!e.scene.model.objects[1].instances[0].printable);
        e.command("undo")?;
        assert!(e.scene.model.objects[1].instances[0].printable);
        e.command("arrange_plate")?;
        assert_eq!(e.scene.model.objects[0].bounding_box_exact(), first);
        e.command("select_all_plates")?;
        assert_eq!(e.scene.selected.len(), 2);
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
