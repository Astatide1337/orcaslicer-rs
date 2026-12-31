//! FilamentMapDialog, FilamentMapPanel and DragDropPanel.
use super::*;
use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, FilamentMapMode as Mode, NozzleVolumeType as Volume},
    variants::get_nozzle_volume_type_string,
};

#[derive(Clone, Copy)]
pub(super) enum Scope {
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

fn mode_of(project: &DynamicConfig) -> Mode {
    mode(project, Mode::AutoForFlush)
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
        let mut selected =
            if resume.is_some() { p.get_real_filament_map_mode(c).0 } else { mode(&p.config, Mode::Default) };
        if selected == Mode::NozzleManual {
            selected = Mode::Manual;
        }
        let count = c.strings("filament_colour").map_or(0, |v| v.len());
        let mut slots = p.get_real_filament_maps(c).0.to_vec();
        slots.resize(count, 1);
        slots.iter_mut().for_each(|slot| *slot = (*slot).clamp(1, 2));
        let mut volumes = p.get_real_filament_volume_maps(c).0.to_vec();
        volumes.resize(count, Volume::Standard as i32);
        let used = p.get_extruders_under_cli(&s.model, c, true, true).unwrap_or_default();
        let visible: Vec<_> = (0..count)
            .filter(|&i| {
                let mixed = c.bools("filament_is_mixed").and_then(|v| v.get(i)).is_some_and(|v| *v != 0);
                !mixed && (matches!(scope, Scope::All) || used.contains(&(i as i32 + 1)))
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
        let apply = |s: &mut crate::scene::Scene| {
            if let Some(enabled) = self.smart {
                s.config.insert("has_filament_switcher", Value::Bool(true));
                s.config.insert("enable_filament_dynamic_map", Value::Bool(enabled));
            }
            let global = mode_of(&s.config);
            let apply = |c: &mut DynamicConfig| -> Result<(), String> {
                if self.mode == Mode::Default {
                    c.remove("filament_map_mode");
                    c.remove("filament_map");
                    c.remove("filament_volume_map");
                    return Ok(());
                }
                if mode(c, global) != self.mode {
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
                Scope::Plate(i) => apply(&mut s.plates.plates[i].config),
                Scope::All => s.plates.plates.iter_mut().try_for_each(|p| apply(&mut p.config)),
            }
        };
        e.edit(apply)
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

/// The three choices of `FilamentGroupPopup`.
const CHOICES: [(Mode, &str, &str); 3] = [
    (
        Mode::AutoForFlush,
        "Filament-Saving Mode",
        "Generates filament grouping for the left and right nozzles based on the most filament-saving principles to minimize waste.",
    ),
    (
        Mode::AutoForMatch,
        "Convenience Mode",
        "Generates filament grouping for the left and right nozzles based on the printer's actual filament status, reducing the need for manual filament adjustment.",
    ),
    (Mode::Manual, "Custom Mode", "Manually assign filament to the left or right nozzle"),
];

impl App {
    /// `FilamentGroupPopup`: below the slice button while the pointer is on one of the two. Linux asks before slicing
    /// instead, because the popup would take the clicks on the button there.
    pub(super) fn grouping_popup(&mut self, ctx: &Context, button: &Response) {
        let id = Id::new("filament group popup");
        let now = ctx.input(|i| i.time);
        // When the pointer was last on one of them, and where the popup was.
        let shown: Option<(f64, Rect)> = ctx.data(|d| d.get_temp(id));
        let on = |rect: Rect| ctx.pointer_hover_pos().is_some_and(|at| rect.contains(at));
        let over = on(button.rect) || shown.is_some_and(|s| on(s.1));
        if !(over || shown.is_some_and(|s| now - s.0 < 0.3)) || !self.groups_filaments() || self.grouping.is_some() {
            ctx.data_mut(|d| d.remove::<(f64, Rect)>(id));
            return;
        }
        let (synced, switch) = self.grouping_printer();
        let all = self.buttons.slice_all;
        let scene = &self.editor.scene;
        let mode = scene.plates.plates[scene.current].get_real_filament_map_mode(&scene.config).0;
        // The printer that told its filaments is gone.
        let mut chosen = (shown.is_none() && mode == Mode::AutoForMatch && !synced).then_some(Mode::AutoForFlush);
        let mut smart = scene.config.bool("enable_filament_dynamic_map").unwrap_or(false);
        let before = smart;
        let look = look::Look::new(self.dark);
        let at = pos2(button.rect.left() - 24. - 228., button.rect.top() + button.rect.height() * 1.25);
        let frame = Frame::new().fill(look.panel).stroke(Stroke::new(1., look.line)).corner_radius(8);
        let area = Area::new(id).order(Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            frame.inner_margin(Margin::symmetric(16, 15)).show(ui, |ui| {
                ui.set_width(344.);
                ui.spacing_mut().item_spacing = vec2(4., 0.);
                for (choice, name, detail) in CHOICES {
                    let on = choice != Mode::AutoForMatch || synced;
                    let checked = choice == mode || choice == Mode::Manual && mode == Mode::NozzleManual;
                    let r = ui.add_enabled_ui(on, |ui| {
                        let ink = if on { look.text } else { look.pick(0xACACAC, 0x65656A) };
                        let mut name = self.tr(name);
                        if !on {
                            name += &self.tr("(Sync with printer)");
                        }
                        let text = RichText::new(name).size(look::TEXT).color(ink);
                        let r = crate::controls::radio(ui, checked, if checked { text.strong() } else { text });
                        ui.horizontal(|ui| {
                            ui.add_space(20.);
                            let grey = if on { look.pick(0x6B6B6B, 0x818183) } else { ink };
                            let text = RichText::new(self.tr(detail)).size(look::TEXT * 12. / 14.).color(grey);
                            ui.add(Label::new(text).wrap());
                        });
                        r
                    });
                    if r.inner.clicked() && !checked {
                        chosen = Some(choice);
                    }
                    ui.add_space(12.);
                }
                if switch {
                    let text =
                        "Enable smart filament assign: Assign one filament to multiple nozzles to maximize savings";
                    crate::controls::tick(ui, &mut smart, self.tr(text));
                    ui.add_space(12.);
                }
                ui.horizontal(|ui| {
                    ui.add_space(19.);
                    ui.spacing_mut().item_spacing.x = 10.;
                    for (icon, tip, url) in [
                        ("toolbar_wiki", "Wiki Guide", "https://e.bambulab.com/t?c=mOkvsXkJ9pldGYp9"),
                        ("toolbar_video_guide", "Video Guide", "https://e.bambulab.com/t?c=HDB24RlwSmt77YFH"),
                    ] {
                        if self.picture(ui, icon, 15., tip).clicked() {
                            ctx.open_url(OpenUrl::new_tab(url));
                        }
                    }
                });
            });
        });
        let last = shown.filter(|_| !over).map_or(now, |s| s.0);
        ctx.data_mut(|d| d.insert_temp(id, (last, area.response.rect)));
        ctx.request_repaint_after_secs(0.1);
        if chosen.is_none() && smart == before {
            return;
        }
        let done = self.editor.edit(|s| {
            if smart != before {
                s.config.insert("has_filament_switcher", Value::Bool(true));
                s.config.insert("enable_filament_dynamic_map", Value::Bool(smart));
            }
            let Some(choice) = chosen else { return Ok(()) };
            let global = mode_of(&s.config);
            let current = s.current;
            for (_, plate) in s.plates.plates.iter_mut().enumerate().filter(|(i, _)| all || *i == current) {
                if plate.config.enumeration("filament_map_mode").unwrap_or(global) != choice {
                    plate.config.remove("filament_map");
                }
                plate.config.set("filament_map_mode", Value::Enum(choice as i32)).map_err(|e| e.to_string())?;
            }
            Ok(())
        });
        if let Err(e) = done {
            self.message = e;
        }
    }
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
            crate::controls::title(ui, cat.tr("Filament grouping"));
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
                    crate::controls::radio_value(ui, &mut g.mode, Mode::AutoForFlush, cat.tr("Filament-Saving Mode"));
                    ui.label(cat.tr("Generates filament grouping for the left and right nozzles based on the most filament-saving principles to minimize waste."));
                    if !switch {
                        if ui.add_enabled(synced, RadioButton::new(g.mode == Mode::AutoForMatch, cat.tr("Convenience Mode")))
                            .tip_disabled(cat.tr("(Sync with printer)")).clicked() {
                            g.mode = Mode::AutoForMatch;
                        }
                        ui.label(cat.tr("Generates filament grouping for the left and right nozzles based on the printer's actual filament status, reducing the need for manual filament adjustment."));
                    }
                    true
                }
            };
            if switch && g.mode == Mode::AutoForFlush {
                let default = c.bool("enable_filament_dynamic_map").unwrap_or(false);
                crate::controls::tick(ui, g.smart.get_or_insert(default), cat.tr("Enable smart filament assign: Assign one filament to multiple nozzles to maximize savings"));
            }
            crate::controls::answers(ui, |ui| {
                save = crate::controls::main(ui, valid, cat.tr("OK")).clicked();
                if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() { ui.close(); }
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
    e.scene.config.set("filament_map_mode", Value::Enum(Mode::Manual as i32)).map_err(|e| e.to_string())?;
    e.scene.config.insert("filament_map", Value::Ints(vec![2, 1]));
    e.scene.config.insert("filament_volume_map", Value::Ints(vec![Volume::HighFlow as i32, 0]));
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

#[test]
fn the_popup_of_the_slice_button_groups_the_plate() {
    let mut app = App::new(std::path::Path::new("../.."));
    app.editor.scene.config.insert("nozzle_diameter", Value::Floats(vec![0.4; 2]));
    app.editor.scene.config.insert("printer_model", Value::String("Bambu Lab H2D".into()));
    let mut bundle = orca_presets::PresetBundle::default();
    let mut vendor = orca_presets::VendorProfile::default();
    vendor.models.insert("Bambu Lab H2D".into(), Default::default());
    bundle.vendors.insert("BBL".into(), vendor);
    app.settings.bundle = Some(bundle);
    let ctx = Context::default();
    let place = Rect::from_min_size(pos2(600., 10.), vec2(100., 24.));
    let frame = |app: &mut App, time: f64, at: Pos2, press: bool| {
        let mut events = vec![Event::PointerMoved(at)];
        for pressed in [true, false].into_iter().filter(|_| press) {
            let modifiers = Modifiers::NONE;
            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers });
        }
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.)));
        let input = RawInput { time: Some(time), events, screen_rect, ..Default::default() };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let button = ui.interact(place, Id::new("slice"), Sense::click());
                app.grouping_popup(ctx, &button);
            });
        });
        let texts = output.shapes.iter().filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
            _ => None,
        });
        texts.collect::<Vec<_>>()
    };
    assert!(frame(&mut app, 0., pos2(100., 500.), false).is_empty());
    for i in 1..4 {
        frame(&mut app, i as f64 / 20., place.center(), false);
    }
    let texts = frame(&mut app, 0.2, place.center(), false);
    let custom = texts.iter().find(|t| t.0 == "Custom Mode").expect("the popup").1 + vec2(10., 8.);
    frame(&mut app, 0.3, custom, false);
    assert!(!frame(&mut app, 2., custom, true).is_empty(), "it stays under the pointer");
    let mode = |app: &App| app.editor.scene.plates.plates[0].get_real_filament_map_mode(&app.editor.scene.config).0;
    assert_eq!(mode(&app), Mode::Manual);
    frame(&mut app, 2.1, pos2(100., 500.), false);
    assert!(frame(&mut app, 2.5, pos2(100., 500.), false).is_empty(), "it closes after a moment");
}
