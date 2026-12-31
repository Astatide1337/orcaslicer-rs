//! FilamentMapDialog, FilamentMapPanel and DragDropPanel.
use super::*;
use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, FilamentMapMode as Mode, NozzleVolumeType as Volume},
    variants::get_nozzle_volume_type_string,
};

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Global,
    Plate(usize),
    All,
}

pub(super) struct Grouping {
    pub mode: Mode,
    scope: Scope,
    revision: u64,
    slots: Vec<i32>,
    volumes: Vec<i32>,
    visible: Vec<usize>,
    resume: Option<&'static str>,
    smart: Option<bool>,
}

fn mode(c: &DynamicConfig, fallback: Mode) -> Mode {
    c.enumeration("filament_map_mode").unwrap_or(fallback)
}

fn concrete(value: Volume) -> Volume {
    if value == Volume::Hybrid { Volume::Standard } else { value }
}

fn nozzle_volume(c: &DynamicConfig, head: usize) -> Volume {
    c.enums("nozzle_volume_type").and_then(|v| Volume::from_i32(*v.get(head)?)).unwrap_or(Volume::Standard)
}

impl Grouping {
    fn new(e: &Editor, scope: Scope, resume: Option<&'static str>) -> Self {
        let s = &e.scene;
        let c = &s.config;
        let p = &s.plates.plates[match scope {
            Scope::Plate(i) => i,
            _ => s.current,
        }];
        let global = matches!(scope, Scope::Global);
        let mut selected = if global {
            mode(c, Mode::AutoForFlush)
        } else if resume.is_some() {
            p.get_real_filament_map_mode(c).0
        } else {
            mode(&p.config, Mode::Default)
        };
        if selected == Mode::NozzleManual {
            selected = Mode::Manual;
        }
        let count = c.strings("filament_colour").map_or(0, |v| v.len());
        let maps = |key, plate: &[i32]| if global { c.ints(key).unwrap_or_default().to_vec() } else { plate.to_vec() };
        let mut slots = maps("filament_map", p.get_real_filament_maps(c).0);
        slots.resize(count, 1);
        slots.iter_mut().for_each(|slot| *slot = (*slot).clamp(1, 2));
        let mut volumes = maps("filament_volume_map", p.get_real_filament_volume_maps(c).0);
        volumes.resize(count, Volume::Standard as i32);
        let used = p.get_extruders_under_cli(&s.model, c, true, true).unwrap_or_default();
        let visible: Vec<_> = (0..count)
            .filter(|&i| {
                let mixed = c.bools("filament_is_mixed").and_then(|v| v.get(i)).is_some_and(|v| *v != 0);
                !mixed && (global || matches!(scope, Scope::All) || used.contains(&(i as i32 + 1)))
            })
            .collect();
        for &i in &visible {
            let kind = nozzle_volume(c, slots[i] as usize - 1);
            volumes[i] = if kind == Volume::Hybrid {
                if volumes[i] == Volume::HighFlow as i32 { Volume::HighFlow } else { Volume::Standard }
            } else {
                kind
            } as i32;
        }
        Self { mode: selected, scope, revision: e.revision, slots, volumes, visible, resume, smart: None }
    }

    fn assign(&mut self, slot: usize, head: usize, volume: Volume) {
        self.slots[slot] = head as i32 + 1;
        self.volumes[slot] = concrete(volume) as i32;
    }

    fn apply(self, e: &mut Editor) -> Result<(), String> {
        if self.revision != e.revision {
            return Err("Project changed while editing settings".into());
        }
        let global = matches!(self.scope, Scope::Global);
        let apply = |s: &mut crate::scene::Scene| {
            if let Some(enabled) = self.smart {
                s.config.insert("has_filament_switcher", Value::Bool(true));
                s.config.insert("enable_filament_dynamic_map", Value::Bool(enabled));
            }
            let global = mode(&s.config, Mode::AutoForFlush);
            let apply = |c: &mut DynamicConfig| -> Result<(), String> {
                if self.mode == Mode::Default {
                    c.remove("filament_map_mode");
                    c.remove("filament_map");
                    c.remove("filament_volume_map");
                    return Ok(());
                }
                if !matches!(self.scope, Scope::Global) && mode(c, global) != self.mode {
                    c.remove("filament_map");
                }
                c.set("filament_map_mode", Value::Enum(self.mode as i32)).map_err(|e| e.to_string())?;
                if self.mode == Mode::Manual {
                    c.insert("filament_map", Value::Ints(self.slots.clone()));
                    c.insert("filament_volume_map", Value::Ints(self.volumes.clone()));
                }
                Ok(())
            };
            match self.scope {
                Scope::Global => apply(&mut s.config),
                Scope::Plate(i) => apply(&mut s.plates.plates[i].config),
                Scope::All => s.plates.plates.iter_mut().try_for_each(|p| apply(&mut p.config)),
            }
        };
        if global { e.configure_fields(apply) } else { e.edit(apply) }
    }

    fn manual(&mut self, ui: &mut Ui, cat: &Language, c: &DynamicConfig) -> bool {
        ui.label(cat.tr("We will slice according to this grouping method:"));
        let colors = c.strings("filament_colour").unwrap_or_default();
        let types = c.strings("filament_type").unwrap_or_default();
        let counts = crate::nozzles::counts(c);
        let mut next = None;
        let mut invalid = None;
        ScrollArea::vertical().max_height(340.).show(ui, |ui| {
            ui.columns(2, |columns| {
                for (head, panel) in columns.iter_mut().enumerate() {
                    panel.heading(cat.tr(["Left Nozzle", "Right Nozzle"][head]));
                    let kind = nozzle_volume(c, head);
                    let variants =
                        if kind == Volume::Hybrid { vec![Volume::Standard, Volume::HighFlow] } else { vec![kind] };
                    for volume in variants {
                        let count = counts
                            .as_ref()
                            .and_then(|v| v.get(head))
                            .map(|stats| stats.get(&volume).copied().unwrap_or(0));
                        let (_, dropped) = panel.dnd_drop_zone::<usize, _>(Frame::group(panel.style()), |ui| {
                            ui.set_min_size(vec2(220., 48.));
                            let label = cat.tr(get_nozzle_volume_type_string(volume));
                            ui.label(count.map_or_else(|| label.to_owned(), |n| format!("{label} ({n})")));
                            for &i in &self.visible {
                                let own = self.slots[i] == head as i32 + 1
                                    && (kind != Volume::Hybrid
                                        || (self.volumes[i] == Volume::HighFlow as i32)
                                            == (volume == Volume::HighFlow));
                                if !own {
                                    continue;
                                }
                                if count == Some(0) {
                                    invalid = Some((head, volume));
                                }
                                let text = format!("{} · {}", i + 1, types.get(i).map_or("", String::as_str));
                                ui.horizontal(|ui| {
                                    ui.dnd_drag_source(Id::new(("grouping slot", i)), i, |ui| {
                                        let color = Color32::from_hex(&colors[i]).unwrap_or(Color32::GRAY);
                                        ui.label(RichText::new("■").color(color));
                                        ui.label(text);
                                    });
                                    ui.menu_button("⋯", |ui| {
                                        for (target, label) in ["Left Nozzle", "Right Nozzle"].into_iter().enumerate() {
                                            let kind = nozzle_volume(c, target);
                                            let kinds: &[Volume] = if kind == Volume::Hybrid {
                                                &[Volume::Standard, Volume::HighFlow]
                                            } else {
                                                std::slice::from_ref(&kind)
                                            };
                                            for &kind in kinds {
                                                if ui
                                                    .button(format!(
                                                        "{} · {}",
                                                        cat.tr(label),
                                                        cat.tr(get_nozzle_volume_type_string(kind))
                                                    ))
                                                    .clicked()
                                                {
                                                    next = Some((i, target, kind));
                                                    ui.close();
                                                }
                                            }
                                        }
                                    });
                                });
                            }
                        });
                        if let Some(i) = dropped.filter(|i| self.visible.contains(i.as_ref())) {
                            next = Some((*i, head, volume));
                        }
                    }
                }
            });
        });
        if let Some((i, head, volume)) = next {
            self.assign(i, head, volume);
            ui.ctx().request_repaint();
        }
        ui.label(cat.tr("Tip: You can drag the filaments to reassign them to different nozzles."));
        if let Some((head, volume)) = invalid {
            let descriptions = [
                [
                    "Error: Left extruder has no available Standard nozzle, current group result is invalid.",
                    "Error: Left extruder has no available High Flow nozzle, current group result is invalid.",
                ],
                [
                    "Error: Right extruder has no available Standard nozzle, current group result is invalid.",
                    "Error: Right extruder has no available High Flow nozzle, current group result is invalid.",
                ],
            ];
            ui.colored_label(
                ui.visuals().error_fg_color,
                cat.tr(descriptions[head][usize::from(volume != Volume::Standard)]),
            );
        }
        invalid.is_none()
    }
}

impl App {
    pub(super) fn open_grouping(&mut self, scope: Scope) {
        self.grouping = Some(Grouping::new(&self.editor, scope, None));
    }

    pub(super) fn open_plate_grouping(&mut self) {
        self.open_grouping(Scope::Plate(self.editor.scene.current));
    }
    pub(super) fn regroup_sliced_plate(&mut self) {
        let resume = self.preview.active.then_some("slice_plate");
        self.grouping = Some(Grouping::new(&self.editor, Scope::Plate(self.editor.scene.current), resume));
    }

    pub(super) fn before_grouped_slice(&mut self, action: &'static str) -> bool {
        let s = &self.editor.scene;
        let c = &s.config;
        let dual = c.floats("nozzle_diameter").is_some_and(|v| v.len() == 2);
        let bambu = c.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab"));
        let manual =
            matches!(s.plates.plates[s.current].get_real_filament_map_mode(c).0, Mode::Manual | Mode::NozzleManual);
        if !(dual && bambu && (cfg!(target_os = "linux") || manual)) {
            return false;
        }
        let scope = if action == "slice_all" { Scope::All } else { Scope::Plate(s.current) };
        self.grouping = Some(Grouping::new(&self.editor, scope, Some(action)));
        true
    }

    pub(super) fn filament_grouping_dialog(&mut self, ctx: &Context) {
        let Some(mut g) = self.grouping.take() else { return };
        let (synced, switch) = self.grouping_printer();
        let cat = &self.cat;
        let c = &self.editor.scene.config;
        if switch && g.mode == Mode::AutoForMatch {
            g.mode = Mode::AutoForFlush;
        }
        let mut save = false;
        let response = Modal::new(Id::new("filament-map")).show(ctx, |ui| {
            ui.set_width(530.);
            ui.heading(cat.tr("Filament grouping"));
            ui.horizontal(|ui| {
                let auto = matches!(g.mode, Mode::AutoForFlush | Mode::AutoForMatch);
                if ui.selectable_label(auto, cat.tr(if switch { "File Saving" } else { "Auto" })).clicked() && !auto {
                    g.mode = Mode::AutoForFlush;
                }
                ui.selectable_value(&mut g.mode, Mode::Manual, cat.tr("Custom"));
                if matches!(g.scope, Scope::Plate(_)) && g.resume.is_none() {
                    ui.selectable_value(&mut g.mode, Mode::Default, cat.tr("Same as Global"));
                }
            });
            let valid = match g.mode {
                Mode::Manual => g.manual(ui, cat, c),
                Mode::Default => {
                    ui.label(cat.tr("The filament grouping method for current plate is determined by the dropdown option at the slicing plate button."));
                    true
                }
                _ => {
                    ui.radio_value(&mut g.mode, Mode::AutoForFlush, cat.tr("Filament-Saving Mode"));
                    ui.label(cat.tr("Generates filament grouping for the left and right nozzles based on the most filament-saving principles to minimize waste."));
                    if !switch {
                        if ui.add_enabled(synced, RadioButton::new(g.mode == Mode::AutoForMatch, cat.tr("Convenience Mode")))
                            .on_disabled_hover_text(cat.tr("(Sync with printer)")).clicked() {
                            g.mode = Mode::AutoForMatch;
                        }
                        ui.label(cat.tr("Generates filament grouping for the left and right nozzles based on the printer's actual filament status, reducing the need for manual filament adjustment."));
                    }
                    true
                }
            };
            if switch && g.mode == Mode::AutoForFlush {
                let default = c.bool("enable_filament_dynamic_map").unwrap_or(false);
                ui.checkbox(g.smart.get_or_insert(default), cat.tr("Enable smart filament assign: Assign one filament to multiple nozzles to maximize savings"));
            }
            ui.horizontal(|ui| {
                save = ui.add_enabled(valid, Button::new(cat.tr("OK"))).clicked();
                if ui.button(cat.tr("Cancel")).clicked() { ui.close(); }
            });
        });
        if save {
            let resume = g.resume;
            match g.apply(&mut self.editor) {
                Err(e) => self.message = e,
                Ok(()) => {
                    if let Some(action) = resume
                        && !self.question_modes(action)
                    {
                        self.start_slicing(action);
                    }
                }
            }
        } else if !response.should_close() {
            self.grouping = Some(g);
        }
    }
}

#[cfg(test)]
#[test]
fn map_scopes_and_undo() -> Result<(), String> {
    let mut e = Editor::default();
    e.scene.config.insert("filament_colour", Value::Strings(vec!["#000000".into(), "#ffffff".into()]));
    let mut g = Grouping::new(&e, Scope::Global, None);
    g.mode = Mode::Manual;
    g.assign(0, 1, Volume::HighFlow);
    g.apply(&mut e)?;
    assert_eq!(e.scene.config.ints("filament_map"), Some(&[2, 1][..]));
    assert_eq!(e.scene.config.ints("filament_volume_map"), Some(&[Volume::HighFlow as i32, 0][..]));
    let mut g = Grouping::new(&e, Scope::Plate(0), None);
    assert_eq!(g.mode, Mode::AutoForFlush);
    g.mode = Mode::Manual;
    g.assign(1, 1, Volume::Standard);
    g.apply(&mut e)?;
    let plate = &e.scene.plates.plates[0];
    assert_eq!(plate.get_real_filament_maps(&e.scene.config), (&[2, 2][..], false));
    assert_eq!(plate.get_real_filament_map_mode(&e.scene.config), (Mode::Manual, false));
    e.command("undo")?;
    assert!(e.scene.plates.plates[0].config.ints("filament_map").is_none());

    let mut g = Grouping::new(&e, Scope::Plate(0), None);
    g.mode = Mode::Default;
    g.apply(&mut e)?;
    let saved = e.scene.plates.store_to_3mf_structure()?;
    e.scene.plates.load_from_3mf_structure(&e.scene.model, &saved)?;
    let mut g = Grouping::new(&e, Scope::Plate(0), None);
    assert_eq!(g.mode, Mode::Default);
    assert_eq!(g.slots, [2, 1]);
    g.mode = Mode::AutoForMatch;
    g.apply(&mut e)?;
    assert_eq!(e.scene.plates.plates[0].get_real_filament_map_mode(&e.scene.config), (Mode::AutoForMatch, false));
    e.command("undo")?;
    assert_eq!(e.scene.plates.plates[0].get_real_filament_map_mode(&e.scene.config), (Mode::Manual, true));
    Ok(())
}
