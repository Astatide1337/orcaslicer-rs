//! GLCanvas3D::_picking_pass_imex_ghosts and IMEXFilamentPickerPopover.
use super::*;
use orca_config::{Value, imex};
use orca_geometry::BoundingBoxf3;

pub(super) struct Picker {
    head: i32,
    plate: usize,
    revision: u64,
    pos: Pos2,
}

fn hit(bounds: &[(i32, BoundingBoxf3)], from: Vec3, to: Vec3) -> Option<i32> {
    let delta = to.as_dvec3() - from.as_dvec3();
    if !delta.is_finite() || delta.length_squared() == 0. {
        return None;
    }
    // The original takes the first intersecting volume in drawing order.
    bounds.iter().find_map(|(head, b)| {
        let mut near = 0_f64;
        let mut far = f64::INFINITY;
        for i in 0..3 {
            let o = f64::from(from[i]);
            if delta[i].abs() < 1e-12 {
                if o < b.min[i] || o > b.max[i] {
                    return None;
                }
            } else {
                let a = (b.min[i] - o) / delta[i];
                let z = (b.max[i] - o) / delta[i];
                near = near.max(a.min(z));
                far = far.min(a.max(z));
                if near > far {
                    return None;
                }
            }
        }
        Some(*head)
    })
}

const MAP: &str = "imex_head_filament_map";

fn assign(editor: &mut Editor, head: i32, lanes: &[usize], slot: usize) -> Result<(), String> {
    editor.edit(|s| {
        let c = &mut s.plates.plates[s.current].config;
        let mut overrides = imex::filaments(c.string(MAP).unwrap_or_default());
        if lanes.first() == Some(&slot) {
            overrides.remove(&head);
        } else {
            overrides.insert(head, slot as i32 + 1);
        }
        if overrides.is_empty() {
            c.remove(MAP);
        } else {
            let text = overrides.iter().map(|(h, f)| format!("{h}:{f}")).collect::<Vec<_>>().join(",");
            c.insert(MAP, Value::String(text));
        }
        Ok(())
    })
}

impl App {
    pub(super) fn imex_picker(&mut self, ui: &mut Ui, r: &Response, m: glam::Mat4) -> bool {
        let s = &self.editor.scene;
        let Some(view) = self
            .view
            .as_ref()
            .filter(|v| v.revision == self.editor.revision && v.plate == s.current && !v.ghosts.is_empty())
        else {
            self.prepare.imex_picker = None;
            return false;
        };
        let hover = r.hover_pos().filter(|_| !r.dragged()).and_then(|pos| {
            let p = (pos - r.rect.center()) / r.rect.size();
            let (from, to) = prime_tower::ray(m, V2::new(2. * p.x, -2. * p.y));
            hit(&view.ghosts, from, to).map(|h| (h, pos))
        });
        let picker =
            self.prepare.imex_picker.take().filter(|p| p.plate == s.current && p.revision == self.editor.revision);
        let Some(head) = picker.as_ref().map(|p| p.head).or_else(|| hover.map(|h| h.0)) else { return false };
        let c = &s.config;
        let map = orca_config::variants::effective_physical_extruder_map(
            c.ints("physical_extruder_map"),
            c.floats("nozzle_diameter").map_or(0, |v| v.len() as i32),
        );
        let lanes: Vec<_> = map.iter().enumerate().filter_map(|(i, &h)| (h == head).then_some(i)).collect();
        let own = imex::filaments(s.plates.plates[s.current].config.string(MAP).unwrap_or_default());
        let selected = imex::resolve_filament_for_head(&own, &map, head);
        let swatch = |ui: &mut Ui, slot: usize| {
            if let Some(color) = c.strings("filament_colour").and_then(|colors| colors.get(slot)) {
                let [r, g, b, _] = orca_config::flush::parse_color4(color);
                let (rect, response) = ui.allocate_exact_size(vec2(16., 16.), Sense::click());
                ui.painter().rect_filled(rect, 2., Color32::from_rgb(r, g, b));
                return response.clicked();
            }
            false
        };
        if picker.is_none() && !r.clicked() {
            Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), r.id.with("imex-tip"), r.rect).at_pointer().gap(16.).show(|ui| {
                ui.horizontal(|ui| {
                    let label = if let Some(i) = selected {
                        swatch(ui, i);
                        self.tr("T%1% -> filament %2%").replace("%2%", &(i + 1).to_string())
                    } else {
                        self.tr("T%1% — no filament routed\nAdd an extruder in the Machine tab so this head has a filament slot.")
                    };
                    ui.label(label.replace("%1%", &(head + 1).to_string()));
                });
            });
            return false;
        }
        if lanes.len() < 2 {
            return true;
        }
        let Some(picker) = picker
            .or_else(|| hover.map(|(_, pos)| Picker { head, plate: s.current, revision: self.editor.revision, pos }))
        else {
            return false;
        };
        let mut open = true;
        let mut choice = None;
        let label = |i: usize| self.tr("Filament %d").replace("%d", &(i + 1).to_string());
        Popup::new(r.id.with("imex"), ui.ctx().clone(), picker.pos, ui.layer_id())
            .open_bool(&mut open)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("T{}", head + 1));
                    if let Some(i) = selected {
                        swatch(ui, i);
                    }
                    ComboBox::from_id_salt("head")
                        .width(140.)
                        .selected_text(selected.filter(|i| lanes.contains(i)).map(label).unwrap_or_default())
                        .show_ui(ui, |ui| {
                            for &i in &lanes {
                                ui.horizontal(|ui| {
                                    let color_clicked = swatch(ui, i);
                                    if crate::controls::row(ui, selected == Some(i), label(i)).clicked()
                                        || color_clicked
                                    {
                                        choice = Some(i);
                                    }
                                });
                            }
                        });
                });
            });
        if let Some(slot) = choice {
            if let Err(e) = assign(&mut self.editor, head, &lanes, slot) {
                self.message = e;
            }
            self.view = None;
        } else if open {
            self.prepare.imex_picker = Some(picker);
        }
        true
    }
}

#[test]
fn ghost_hit_respects_parallel_rays_and_first_drawn_volume() {
    let b = BoundingBoxf3::new([0.; 3], [1.; 3]);
    let near = BoundingBoxf3::new([0., 0., 2.], [1., 1., 3.]);
    let volumes = [(2, b), (1, near)];
    let start = Vec3::new(0.5, 0., 5.);
    assert_eq!(hit(&volumes, start, start - Vec3::Z), Some(2));
    assert_eq!(hit(&volumes, start, start + Vec3::Z), None);
    assert_eq!(hit(&volumes, start + Vec3::X, start + Vec3::X - Vec3::Z), None);
    assert_eq!(hit(&volumes, start, start), None);
}

#[test]
fn picking_a_default_preserves_other_head_overrides() {
    let mut app = App::new(Path::new("."));
    let editor = &mut app.editor;
    let read = |e: &Editor| e.scene.plates.plates[0].config.string(MAP).map(String::from);
    assign(editor, 2, &[3, 4], 4).unwrap();
    assign(editor, 1, &[1, 2], 2).unwrap();
    assert_eq!(read(editor).as_deref(), Some("1:3,2:5"));
    assign(editor, 1, &[1, 2], 1).unwrap();
    assert_eq!(read(editor).as_deref(), Some("2:5"));
    editor.command("undo").unwrap();
    assert_eq!(read(editor).as_deref(), Some("1:3,2:5"));
    editor.command("redo").unwrap();
    assign(editor, 2, &[3, 4], 3).unwrap();
    assert_eq!(read(editor), None);
}
