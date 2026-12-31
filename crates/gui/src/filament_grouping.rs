//! FilamentMapDialog, FilamentMapPanel and DragDropPanel.
use super::*;
use crate::look::{self, Look};
use egui::text::LayoutJob;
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

    /// `OnSwitchFilament`: the two nozzles exchange their filaments.
    fn exchange(&mut self, c: &DynamicConfig) {
        for i in self.visible.clone() {
            let head = if self.slots[i] == 1 { 1 } else { 0 };
            self.assign(i, head, nozzle_volume(c, head));
        }
    }

    fn manual(&mut self, ui: &mut Ui, cat: &Language, c: &DynamicConfig, arrows: Option<Image<'_>>) -> bool {
        let look = Look::of(ui);
        let (font, small) = (FontId::proportional(look::TEXT), FontId::proportional(look::TEXT));
        let text = |ui: &Ui, at: Pos2, words: &str, ink: Color32| {
            ui.painter().text(at, Align2::LEFT_CENTER, words, font.clone(), ink);
        };
        let (line, _) = ui.allocate_exact_size(vec2(PANELS, 27.), Sense::hover());
        let words = cat.tr("We will slice according to this grouping method:");
        text(ui, line.left_center() + vec2(10., 0.), words, look.text);
        let colors = c.strings("filament_colour").unwrap_or_default();
        let types = c.strings("filament_type").unwrap_or_default();
        let counts = crate::nozzles::counts(c);
        let (mut next, mut invalid, mut exchange) = (None, None, false);
        let header = look.pick(0xF0F0F0, 0x3B3B3B);
        let body = look.pick(0xF8F8F8, 0x333333);
        ui.add_space(3.);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            for head in 0..2 {
                if head == 1 {
                    let (gap, _) = ui.allocate_exact_size(vec2(32., 113.), Sense::hover());
                    let r = ui.interact(
                        Rect::from_center_size(gap.center() - vec2(0., 11.), Vec2::splat(24.)),
                        ui.id().with("exchange"),
                        Sense::click(),
                    );
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "⇌"));
                    if let Some(arrows) = &arrows {
                        arrows.paint_at(ui, r.rect.shrink(4.));
                    }
                    exchange = r.clicked();
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.;
                    let (top, _) = ui.allocate_exact_size(vec2(269., 27.), Sense::hover());
                    ui.painter().rect_filled(top, 0., header);
                    let name = cat.tr(["Left Nozzle", "Right Nozzle"][head]);
                    let at = top.left_center() + vec2(5., 0.);
                    ui.painter().text(at, Align2::LEFT_CENTER, name, look::bold(ui, look::TEXT), look.text);
                    let kind = nozzle_volume(c, head);
                    let hybrid = kind == Volume::Hybrid;
                    let variants = if hybrid { vec![Volume::Standard, Volume::HighFlow] } else { vec![kind] };
                    for volume in variants {
                        let count = counts
                            .as_ref()
                            .and_then(|v| v.get(head))
                            .map(|stats| stats.get(&volume).copied().unwrap_or(0));
                        let size = vec2(269., if hybrid { 66. } else { 86. });
                        let (area, zone) = ui.allocate_exact_size(size, Sense::hover());
                        let drop = zone.dnd_hover_payload::<usize>().is_some();
                        let edge = if drop { Stroke::new(1., look::TEAL) } else { Stroke::NONE };
                        ui.painter().rect(area, 0., body, edge, StrokeKind::Inside);
                        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
                            if hybrid {
                                let label = cat.tr(get_nozzle_volume_type_string(volume));
                                ui.label(count.map_or_else(|| label.to_owned(), |n| format!("{label} ({n})")));
                            }
                            ui.add_space(10.);
                            ui.horizontal_wrapped(|ui| {
                                ui.add_space(10.);
                                ui.spacing_mut().item_spacing.x = 10.;
                                for &i in &self.visible {
                                    let own = self.slots[i] == head as i32 + 1
                                        && (!hybrid
                                            || (self.volumes[i] == Volume::HighFlow as i32)
                                                == (volume == Volume::HighFlow));
                                    if !own {
                                        continue;
                                    }
                                    if count == Some(0) {
                                        invalid = Some((head, volume));
                                    }
                                    let id = Id::new(("grouping slot", i));
                                    ui.dnd_drag_source(id, i, |ui| {
                                        let (chip, _) = ui.allocate_exact_size(vec2(25., 45.), Sense::hover());
                                        let square = Rect::from_min_size(chip.min, Vec2::splat(25.));
                                        let color = colors.get(i).map_or("#26A69A", String::as_str);
                                        let [r, g, b, _] = orca_config::flush::parse_color4(color);
                                        ui.painter().rect_filled(square, 0., Color32::from_rgb(r, g, b));
                                        let ink = crate::colour::ink([r, g, b]);
                                        let number = (i + 1).to_string();
                                        let at = square.center();
                                        ui.painter().text(at, Align2::CENTER_CENTER, number, small.clone(), ink);
                                        let at = pos2(square.center().x, chip.bottom() - 8.);
                                        let kind = types.get(i).map_or("", String::as_str);
                                        ui.painter().text(at, Align2::CENTER_CENTER, kind, small.clone(), look.text);
                                    });
                                }
                            });
                        });
                        if let Some(i) =
                            zone.dnd_release_payload::<usize>().filter(|i| self.visible.contains(i.as_ref()))
                        {
                            next = Some((*i, head, volume));
                        }
                    }
                });
            }
        });
        if let Some((i, head, volume)) = next {
            self.assign(i, head, volume);
            ui.ctx().request_repaint();
        }
        if exchange {
            self.exchange(c);
        }
        ui.add_space(15.);
        let (line, _) = ui.allocate_exact_size(vec2(PANELS, 27.), Sense::hover());
        let words = cat.tr("Tip: You can drag the filaments to reassign them to different nozzles.");
        text(ui, line.left_center() + vec2(10., 0.), words, look.soft);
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

/// The width of the two nozzle panels and the button between them.
const PANELS: f32 = 570.;

/// `CapsuleButton`
fn capsule(ui: &mut Ui, rect: Rect, on: bool, text: &str, tag: Option<Image<'_>>) -> bool {
    let look = Look::of(ui);
    let r = ui.interact(rect, ui.id().with(text), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, text));
    let fill = if on { look.pick(0xE5F0EE, 0x3D4E4A) } else { look.panel };
    let edge = if on || r.hovered() { look::TEAL } else { look.line };
    ui.painter().rect(rect, 5., fill, Stroke::new(1., edge), StrokeKind::Inside);
    if let Some(tag) = tag {
        tag.paint_at(ui, Rect::from_center_size(rect.left_center() + vec2(16., 0.), Vec2::splat(16.)));
    }
    let at = rect.left_center() + vec2(33., 0.);
    ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(look::TEXT), look.text);
    r.clicked()
}

/// `FilamentMapBtnPanel`: the icon, the name and the explanation of an automatic mode.
fn card(
    ui: &mut Ui,
    rect: Rect,
    (on, enabled): (bool, bool),
    (name, sync, detail): (&str, &str, &str),
    icon: Option<Image<'_>>,
) -> Response {
    let look = Look::of(ui);
    let r = ui.interact(rect, ui.id().with(name), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, on, name));
    let fill = if on { look.pick(0xE5F0EE, 0x3D4E4A) } else { look.panel };
    let edge = if on || enabled && r.hovered() { look::TEAL } else { look.line };
    ui.painter().rect(rect, 6., fill, Stroke::new(1., edge), StrokeKind::Inside);
    if let Some(icon) = icon {
        icon.paint_at(ui, Rect::from_min_size(rect.min + vec2(12., 16.), Vec2::splat(20.)));
    }
    let off = look.pick(0xCECECE, 0x65656A);
    let (ink, grey) = if enabled { (look.text, look.pick(0x6B6B6B, 0x818183)) } else { (off, off) };
    let paint = ui.painter();
    let at = rect.min + vec2(11., 59.);
    paint.text(at, Align2::LEFT_CENTER, name, look::bold(ui, look::TEXT), ink);
    let small = FontId::proportional(look::TEXT * 12. / 14.);
    if !enabled {
        paint.text(rect.min + vec2(11., 77.), Align2::LEFT_CENTER, sync, small.clone(), grey);
    }
    let mut words = LayoutJob::simple(detail.to_owned(), small, grey, rect.width() - 20.);
    words.sections[0].format.line_height = Some(15.);
    let words = paint.layout_job(words);
    paint.galley(rect.min + vec2(11., 90.), words, grey);
    r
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
        let tags = ["capsule_tag_off", "capsule_tag_on"].map(|name| self.icon(name));
        let match_icon = if synced { "match_mode_panel_icon" } else { "match_mode_panel_icon_disabled" };
        let icons = ["flush_mode_panel_icon", match_icon].map(|name| self.icon(name));
        let arrows = self.icon("switch_filament_maps");
        let cat = &self.cat;
        let c = &self.editor.scene.config;
        // The dialog of the original has no choice for "as the slice button says": it shows what that comes to.
        if g.mode == Mode::Default {
            let scene = &self.editor.scene;
            let plate = match g.scope {
                Scope::Plate(i) => i,
                Scope::All => scene.current,
            };
            g.mode = scene.plates.plates[plate].get_real_filament_map_mode(c).0;
        }
        if switch && g.mode == Mode::AutoForMatch {
            g.mode = Mode::AutoForFlush;
        }
        let mut save = false;
        let response = Modal::new(Id::new("filament-map")).margin(0).show(ctx, |ui| {
            ui.set_width(PANELS);
            ui.spacing_mut().item_spacing.y = 0.;
            crate::controls::title(ui, cat.tr("Filament grouping"));
            ui.add_space(23.);
            let (row, _) = ui.allocate_exact_size(vec2(PANELS, 37.), Sense::hover());
            let auto = g.mode != Mode::Manual;
            let left = Rect::from_min_size(pos2(row.center().x - 140., row.top()), vec2(137., 37.));
            let right = left.translate(vec2(142., 0.));
            let auto_name = cat.tr(if switch { "File Saving" } else { "Auto" });
            if capsule(ui, left, auto, auto_name, tags[usize::from(auto)].clone()) && !auto {
                g.mode = Mode::AutoForFlush;
            }
            if capsule(ui, right, !auto, cat.tr("Custom"), tags[usize::from(!auto)].clone()) {
                g.mode = Mode::Manual;
            }
            ui.add_space(25.);
            let valid = if g.mode == Mode::Manual {
                g.manual(ui, cat, c, arrows)
            } else {
                let (row, _) = ui.allocate_exact_size(vec2(PANELS, 176.), Sense::hover());
                let size = vec2(198., 176.);
                // With a filament switcher there is one automatic mode.
                let x = if switch { row.center().x - 99. } else { row.center().x - 204. };
                let first = Rect::from_min_size(pos2(x, row.top()), size);
                let words = (
                    cat.tr("Filament-Saving Mode"),
                    "",
                    cat.tr("Generates filament grouping for the left and right nozzles based on the most filament-saving principles to minimize waste."),
                );
                if card(ui, first, (g.mode == Mode::AutoForFlush, true), words, icons[0].clone()).clicked() {
                    g.mode = Mode::AutoForFlush;
                }
                if !switch {
                    let second = first.translate(vec2(211., 0.));
                    let words = (
                        cat.tr("Convenience Mode"),
                        cat.tr("(Sync with printer)"),
                        cat.tr("Generates filament grouping for the left and right nozzles based on the printer's actual filament status, reducing the need for manual filament adjustment."),
                    );
                    if card(ui, second, (g.mode == Mode::AutoForMatch, synced), words, icons[1].clone()).clicked() {
                        g.mode = Mode::AutoForMatch;
                    }
                }
                true
            };
            if switch && g.mode == Mode::AutoForFlush {
                let default = c.bool("enable_filament_dynamic_map").unwrap_or(false);
                ui.add_space(15.);
                ui.horizontal(|ui| {
                    ui.add_space(15.);
                    crate::controls::tick(ui, g.smart.get_or_insert(default), cat.tr("Enable smart filament assign: Assign one filament to multiple nozzles to maximize savings"));
                });
            }
            ui.add_space(15.);
            Frame::new().inner_margin(Margin { left: 10, right: 10, top: 0, bottom: 10 }).show(ui, |ui| {
                ui.set_width(PANELS - 20.);
                crate::controls::keep_margin(ui);
                crate::controls::answers(ui, |ui| {
                    save = crate::controls::main(ui, valid, cat.tr("OK")).clicked();
                    if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                        ui.close();
                    }
                });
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

#[cfg(test)]
#[test]
fn exchanging_swaps_the_nozzles() {
    let mut e = Editor::default();
    e.scene.config.insert("filament_colour", Value::Strings(vec!["#000000".into(), "#ffffff".into()]));
    let mut g = Grouping::new(&e, Scope::All, None);
    g.assign(1, 1, Volume::Standard);
    g.exchange(&e.scene.config);
    assert_eq!(g.slots, [2, 1]);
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
