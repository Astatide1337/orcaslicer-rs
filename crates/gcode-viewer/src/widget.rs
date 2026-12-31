//! Embeddable egui controls for an eframe host. Pass the returned frame to render::Scene.
use super::*;
use egui::{Align2, Area, Button, Color32, Rect, Ui, Window, vec2};
use std::sync::Arc;
mod legend;
pub use legend::{duration, weight};
mod commands;
mod slider;
pub use commands::Plate;
use slider::Rail;
#[derive(Default)]
pub struct Controls {
    pub settings: Settings,
    pub show_marker: bool,
    pub show_text: bool,
    /// What the commands at the layers depend on.
    pub plate: Plate,
    pub collapsed: bool,
    pub raw_belt: bool,
    lower: bool,
    menu: Option<egui::Pos2>,
    jump: Option<commands::Draft>,
    custom: Option<commands::Draft>,
    pub icons: [Option<egui::Image<'static>>; 5],
    pub one_layer: bool,
    /// Lengths in inches and weights in ounces.
    pub inches: bool,
    /// The names of the presets in a file that was opened on its own.
    pub ids: Option<Vec<(String, String)>>,
    pub lock_icon: Option<egui::Image<'static>>,
    pub tick_icons: [Option<egui::Image<'static>>; 3],
    saved_layer: usize,
    cached: Option<(Settings, Arc<Frame>)>,
    move_ends: Option<([usize; 2], Vec<usize>)>,
}
const ROLE_NAMES: [&str; 20] = [
    "Unknown",
    "Inner wall",
    "Outer wall",
    "Overhang wall",
    "Sparse infill",
    "Internal solid infill",
    "Top surface",
    "Ironing",
    "Bridge",
    "Gap infill",
    "Skirt",
    "Support",
    "Support interface",
    "Prime tower",
    "Custom",
    "Bottom surface",
    "Internal Bridge",
    "Brim",
    "Support transition",
    "Mixed",
];
fn time(t: f32) -> String {
    let s = t as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
// GCodeViewer::update_by_mode and get_view_type_string.
pub const VIEWS_MENU: &[(View, &str)] = &[
    (View::Summary, "Summary"),
    (View::FeatureType, "Line Type"),
    (View::ColorPrint, "Filament"),
    (View::Speed, "Speed"),
    (View::ActualSpeed, "Actual Speed"),
    (View::Acceleration, "Acceleration"),
    (View::Jerk, "Jerk"),
    (View::Height, "Layer Height"),
    (View::Width, "Line Width"),
    (View::VolumetricFlowRate, "Flow"),
    (View::ActualVolumetricFlowRate, "Actual Flow"),
    (View::LayerTimeLinear, "Layer Time"),
    (View::LayerTimeLogarithmic, "Layer Time (log)"),
    (View::FanSpeed, "Fan Speed"),
    (View::Temperature, "Temperature"),
    (View::PressureAdvance, "Pressure Advance"),
];

pub fn usage_table(
    ui: &mut Ui,
    usage: &std::collections::BTreeMap<usize, FilamentUsage>,
    tr: &dyn Fn(&str) -> String,
) -> [f64; 2] {
    let mut grand = [0., 0.];
    egui::Grid::new("Usage").min_col_width(0.).show(ui, |ui| {
        ui.strong(tr("Filament"));
        let show = [0, 1, 2, 3].map(|i| usage.values().any(|row| row.amounts[i][0] != 0.));
        for (title, used) in ["Model", "Support", "Flushed", "Tower"].into_iter().zip(show) {
            if used {
                ui.strong(tr(title));
            }
        }
        ui.strong(tr("Total"));
        ui.end_row();
        for (&tool, row) in usage {
            ui.label((tool + 1).to_string());
            let mut total = [0., 0.];
            for ([m, g], used) in row.amounts.into_iter().zip(show) {
                if used {
                    ui.label(format!("{m:.2} m\n{g:.2} g"));
                }
                total[0] += m;
                total[1] += g;
            }
            grand[0] += total[0];
            grand[1] += total[1];
            ui.label(format!("{:.2} m\n{:.2} g", total[0], total[1]));
            ui.end_row();
        }
    });
    grand
}
impl Controls {
    fn keys_are_free(&self, ctx: &egui::Context) -> bool {
        self.jump.is_none() && self.custom.is_none() && !ctx.wants_keyboard_input()
    }
    fn layer_slider(&mut self, ui: &mut Ui, p: &mut Preview, rect: Rect, tr: &dyn Fn(&str) -> String) {
        let ctx = ui.ctx().clone();
        // The dialogs of the commands keep the keys to themselves, as `BeginPopupModal` does.
        let free = self.keys_are_free(&ctx);
        let s = &mut self.settings;
        let max = p.layers.len() - 1;
        let old = interval(s.layers, 0, max);
        s.layers = old;
        let key = |k| {
            free && ctx.input(|i| {
                i.key_pressed(k) && !i.modifiers.alt && !i.modifiers.command && i.modifiers.shift == (k == Key::G)
            })
        };
        use egui::Key;
        let lock = Rect::from_center_size(rect.right_bottom() - vec2(28., 28.), vec2(36., 36.));
        let lock_button = if let Some(icon) = self.lock_icon.clone() {
            Button::image(icon).frame(false)
        } else {
            Button::new("▤").selected(self.one_layer)
        };
        let toggle =
            ui.put(lock, lock_button).on_hover_text(format!("{} (L)", tr("One layer"))).clicked() || key(Key::L);
        if p.belt_tilt > 0. && key(Key::B) {
            self.raw_belt = !self.raw_belt;
        }
        let toggle = toggle && self.custom.is_none();
        if toggle {
            self.one_layer = !self.one_layer;
        }
        if key(Key::C) {
            self.show_text = !self.show_text;
        }
        if key(Key::G) {
            self.jump.get_or_insert_with(|| commands::Draft::new(String::new()));
        }
        let delta = ui.input(|i| {
            if i.modifiers.alt {
                return 0;
            }
            (i.num_presses(Key::ArrowUp) as isize - i.num_presses(Key::ArrowDown) as isize)
                * if i.modifiers.command || i.modifiers.shift { 5 } else { 1 }
        });
        if free {
            let k = usize::from(!self.lower || self.one_layer);
            s.layers[k] = s.layers[k].saturating_add_signed(delta).min(max);
            s.layers[0] = s.layers[0].min(s.layers[1]);
        }
        if toggle {
            if self.one_layer {
                if self.saved_layer == 0 || self.saved_layer > max {
                    self.saved_layer = max / 2;
                    s.layers[1] = self.saved_layer;
                } else if s.layers[1] == max {
                    s.layers[1] = self.saved_layer;
                }
            } else {
                self.saved_layer = s.layers[1];
                s.layers = [0, max];
            }
        }
        let single = self.one_layer || max == 0;
        let rail = Rail::layers(rect, max, single);
        let ticks: Vec<_> = p.ticks.keys().copied().collect();
        let response = rail.interact(ui, &mut s.layers, &mut self.lower, self.one_layer, &ticks);
        let mouse = ui.input(|i| i.pointer.hover_pos()).filter(|_| response.contains_pointer());
        let active = usize::from(!self.lower || self.one_layer);
        let rail = rail.of(active);
        rail.paint_groove(ui);
        let mut described = None;
        for (&i, tick) in &p.ticks {
            if mouse.is_some_and(|pos| rail.tick_box(i).contains(pos)) {
                let dark = ui.visuals().dark_mode;
                let color = if dark { Color32::from_rgb(65, 65, 71) } else { Color32::from_rgb(219, 253, 231) };
                ui.painter().rect_filled(rail.tick_box(i), 0., color);
                rail.paint_groove(ui);
                described = Some(commands::describe(p, &self.plate, i, tick, tr));
            }
        }
        for (&i, tick) in &p.ticks {
            let icon = match tick.kind {
                Command::PausePrint => self.tick_icons[0].as_ref(),
                Command::Custom | Command::Template => self.tick_icons[1].as_ref(),
                _ => None,
            };
            rail.paint_tick(ui, i, &tr(commands::word(tick.kind)), icon);
        }
        let here = p.ticks.get(&s.layers[active]).cloned();
        if let Some(tick) = &here {
            rail.paint_tick(ui, s.layers[active], &tr(commands::word(tick.kind)), self.tick_icons[2].as_ref());
            let icon = Rect::from_min_size(
                rail.at(s.layers[active]) + vec2(16., -7.) * slider::SCALE,
                vec2(14., 14.) * slider::SCALE,
            );
            if !self.plate.sequential
                && mouse.is_some_and(|pos| icon.contains(pos))
                && ui.input(|i| i.pointer.primary_pressed())
            {
                p.ticks.remove(&s.layers[active]);
            }
        }
        let mut bands = vec![];
        if p.ticks.values().any(|t| t.kind == Command::ToolChange) {
            let filament = |n: u32| {
                let color = self.plate.filaments.get(n.max(1) as usize - 1)?;
                Color32::from_hex(color).ok()
            };
            bands.extend(filament(self.plate.only.unwrap_or(1)).map(|c| (0, c)));
            let changes = p.ticks.iter().filter(|(_, t)| t.kind == Command::ToolChange);
            bands.extend(changes.filter_map(|(&i, t)| Some((i, filament(t.extruder)?))));
        }
        rail.paint_range(ui, s.layers, &bands);
        rail.paint_handles(ui, s.layers, self.lower, self.one_layer);
        for k in 0..2 {
            if k == 0 && single {
                continue;
            }
            let n = s.layers[k];
            let offset = if single {
                0.
            } else if k == 0 {
                19.
            } else {
                -19.
            };
            let rail = rail.of(k);
            let label = rail.label(ui, n, format!("{}\n{:.2}", n + 1, p.layers[n].z), offset);
            if label.is_pointer_button_down_on() {
                self.lower = k == 0;
            }
            rail.drag_label(&label, &mut s.layers[k]);
            if s.layers[0] > s.layers[1] {
                s.layers[1 - k] = s.layers[k];
            }
        }
        if self.one_layer {
            s.layers[0] = s.layers[1];
        }
        if old[1] != s.layers[1] || (delta != 0 && !self.lower && !ctx.wants_keyboard_input()) {
            s.moves = [0, usize::MAX];
        }
        let layer = s.layers[active];
        let busy = self.menu.is_some() || self.jump.is_some() || self.custom.is_some();
        if let Some(pos) = mouse.filter(|_| response.hovered() && !busy && !ui.input(|i| i.pointer.any_down())) {
            match described {
                Some(text) => text.into_iter().for_each(|text| commands::tooltip(ui, rect, text)),
                None => {
                    rail.paint_mark(ui, rail.value(pos));
                    commands::tooltip(ui, rect, commands::done_at(p, rail.value(pos)));
                }
            }
        }
        if response.secondary_clicked()
            && let Some(pos) = mouse.filter(|&pos| rail.on_handle(pos, layer))
        {
            self.menu = Some(pos);
        }
        let insert = |p: &mut Preview, kind, extruder: u32, extra: String| {
            let extruder = if extruder > 0 { extruder } else { self.plate.only.unwrap_or(1) };
            let color = match kind {
                Command::ToolChange => self.plate.filaments.get(extruder as usize - 1).cloned().unwrap_or_default(),
                _ => String::new(),
            };
            p.ticks.insert(layer, Tick { print_z: p.layers[layer].z.into(), kind, extruder, color, extra });
        };
        match commands::menu(ui, &mut self.menu, here.as_ref(), &self.plate, (rect, tr)) {
            Some(commands::Choice::Add(kind, extruder)) => insert(p, kind, extruder, String::new()),
            Some(commands::Choice::Edit) => {
                self.custom = Some(commands::Draft::new(here.map(|t| t.extra).unwrap_or_default()));
            }
            Some(commands::Choice::Delete) => {
                p.ticks.remove(&layer);
            }
            Some(commands::Choice::Jump) => self.jump = Some(commands::Draft::new(String::new())),
            None => {}
        }
        if let Some(mut draft) = self.custom.take() {
            match commands::custom(ui, rect, &mut draft, tr) {
                Some(true) => insert(p, Command::Custom, 0, draft.text),
                Some(false) => {}
                None => self.custom = Some(draft),
            }
        }
        if let Some(mut draft) = self.jump.take() {
            match commands::jump(ui, rect, &mut draft, max + 1, tr) {
                Some(Some(n)) => {
                    s.layers[active] = n - 1;
                    s.layers[1 - active] = if active == 1 { s.layers[0].min(n - 1) } else { s.layers[1].max(n - 1) };
                    s.moves = [0, usize::MAX];
                }
                Some(None) => {}
                None => self.jump = Some(draft),
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui, p: &mut Preview) -> Frame {
        self.show_translated(ui, p, &str::to_owned)
    }
    pub fn show_translated(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Frame {
        self.invalidate();
        let frame = self.show_cached(ui, p, tr);
        self.invalidate();
        Arc::unwrap_or_clone(frame)
    }

    pub fn invalidate(&mut self) {
        self.cached = None;
        self.move_ends = None;
    }

    fn frame(&mut self, p: &Preview) -> Arc<Frame> {
        let s = &self.settings;
        let (key, frame) = self.cached.get_or_insert_with(|| (s.clone(), Arc::new(p.frame(s))));
        if key != s {
            *key = s.clone();
            *frame = Arc::new(p.frame(s));
        }
        Arc::clone(frame)
    }

    /// Reuses the prepared paths until the settings change. Invalidate after replacing the preview or its vertices.
    pub fn show_cached(&mut self, ui: &mut Ui, p: &mut Preview, tr: &dyn Fn(&str) -> String) -> Arc<Frame> {
        if p.layers.is_empty() {
            return Arc::default();
        }
        let rect = ui.max_rect();
        self.layer_slider(ui, p, rect, tr);
        let anchor = rect.right_top() + vec2(-slider::VERTICAL_SLIDER_WINDOW_WIDTH * slider::SCALE, 4.);
        let current = self.frame(p);
        let legend = self.legend(ui, p, rect, anchor, &current.range, tr);
        let mut f = self.frame(p);
        let s = &mut self.settings;
        let mode = s.stealth as usize;
        let [lo, hi] = f.enabled;
        let layers = s.layers;
        let [mut start, mut end] = f.visible;
        // G2/G3 expansion can produce several consecutive vertices for a single source move.
        if self.move_ends.as_ref().is_none_or(|(range, _)| *range != f.enabled) {
            let ends = (lo..=hi).filter(|&i| i == hi || p.vertices[i].gcode_id != p.vertices[i + 1].gcode_id).collect();
            self.move_ends = Some((f.enabled, ends));
        }
        let ends = &self.move_ends.as_ref().unwrap().1;
        let moves = Rail::moves(rect, ends.len() - 1);
        let value = ends.partition_point(|&i| i < end);
        let mut local = [0, value];
        let rail = moves.draw(ui, &mut local);
        let label = moves.label(ui, local[1], local[1].to_string(), 0.);
        moves.drag_label(&label, &mut local[1]);
        if local[1] != value || rail.clicked() || rail.dragged() {
            end = ends[local[1]];
        }
        start = start.min(end);
        use egui::Key;
        if self.jump.is_none() && self.custom.is_none() && !ui.ctx().wants_keyboard_input() {
            ui.input(|i| {
                if i.modifiers.alt {
                    return;
                }
                let step = if i.modifiers.command || i.modifiers.shift { 5 } else { 1 };
                if i.key_pressed(Key::Home) && i.modifiers.is_none() {
                    end = ends[0];
                    start = lo;
                }
                if i.key_pressed(Key::End) && i.modifiers.is_none() {
                    end = hi;
                }
                if i.key_pressed(Key::ArrowLeft) {
                    if end <= ends[0] && s.layers[1] > 0 {
                        s.layers[1] -= 1;
                        s.layers[0] = s.layers[0].min(s.layers[1]);
                        start = 0;
                        end = usize::MAX;
                    } else {
                        let at = ends.partition_point(|&i| i < end);
                        end = ends[at.saturating_sub(step)].max(start);
                    }
                }
                if i.key_pressed(Key::ArrowRight) {
                    if end == hi && s.layers[1] + 1 < p.layers.len() {
                        s.layers[1] += 1;
                        start = 0;
                        end = 0;
                    } else {
                        let at = ends.partition_point(|&i| i < end);
                        end = ends[(at + step).min(ends.len() - 1)];
                    }
                }
                if self.one_layer {
                    s.layers[0] = s.layers[1];
                }
            });
        }
        if [start, end] != f.visible || s.layers != layers {
            self.show_marker |= end != hi;
            s.moves = [start, end];
            f = self.frame(p);
        }
        let end = f.visible[1];
        let v = &p.vertices[end];
        if self.show_marker {
            Window::new(tr("Tool position"))
                .pivot(Align2::CENTER_BOTTOM)
                .fixed_pos(rect.center_bottom() - vec2(0., 55.))
                .title_bar(false)
                .show(ui.ctx(), |ui| {
                    let [x, y, z] = v.position;
                    ui.monospace(format!("X {x:.3}  Y {y:.3}  Z {z:.3} mm"));
                    ui.label(format!("{:.2} mm/s · {}", v.actual_feedrate, time(p.elapsed(end).unwrap()[mode])));
                });
        }
        if self.show_text && v.gcode_id != 0 {
            legend::gcode_window(ui, p, v.gcode_id as usize, legend.right_bottom(), rect);
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_keys() {
        use egui::{Event, Key, Modifiers};
        let file = tempfile::NamedTempFile::new().unwrap();
        let gcode = include_str!("../tests/small.gcode")
            .replace("G1 Z0.2", "; CHANGE_LAYER\nG1 Z0.2")
            .replace(";LAYER_CHANGE", "; CHANGE_LAYER");
        std::fs::write(file.path(), gcode).unwrap();
        let mut preview = Preview::open(file.path(), 1).unwrap();
        let ids: Vec<_> = preview.vertices.iter().map(|v| v.gcode_id).collect();
        let mut controls = Controls::default();
        let ctx = egui::Context::default();
        let mut press = |key, modifiers| {
            let events = [true, false]
                .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                .to_vec();
            let _ = ctx.run(egui::RawInput { events, modifiers, ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    controls.show(ui, &mut preview);
                });
            });
            (controls.settings.layers, preview.frame(&controls.settings))
        };
        let (layers, home) = press(Key::Home, Modifiers::NONE);
        assert!(layers[1] > 0);
        assert_eq!(home.visible[1], home.enabled[0]);
        // The keys step from one line of the file to the next.
        let line = |i: usize| ids[i];
        let mut lines: Vec<_> = (home.enabled[0]..=home.enabled[1]).map(line).collect();
        lines.dedup();
        let (_, next) = press(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(line(next.visible[1]), lines[5.min(lines.len() - 1)]);
        let (_, next) = press(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(line(next.visible[1]), lines[4.min(lines.len() - 2)]);
        let (_, end) = press(Key::End, Modifiers::NONE);
        assert_eq!(end.visible[1], end.enabled[1]);
        let (lower, f) = press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(lower[1] + 1, layers[1]);
        assert_eq!(f.visible[1], f.enabled[1]);
        let (upper, f) = press(Key::ArrowRight, Modifiers::NONE);
        assert_eq!(upper, layers);
        assert_eq!(f.visible[1], f.enabled[0]);
        let (single, _) = press(Key::L, Modifiers::NONE);
        assert_eq!(single[0], single[1]);
    }
    #[test]
    fn the_menu_of_a_layer_adds_edits_and_deletes_commands() {
        use egui::{Event, Key, Modifiers, PointerButton, pos2};
        let mut p = Preview::open(std::path::Path::new("tests/small.gcode"), 1).unwrap();
        let last = p.layers.len() - 1;
        let mut controls = Controls {
            plate: Plate {
                codes: ["M601".into(), String::new()],
                filaments: vec!["#FF0000".into(), "#00FF00".into()],
                only: Some(1),
                can_change: true,
                sequential: false,
            },
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(pos2(0., 0.), vec2(1000., 700.));
        let run = |controls: &mut Controls, p: &mut Preview, events: Vec<Event>| {
            let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    controls.show(ui, p);
                });
            });
        };
        let click = |controls: &mut Controls, p: &mut Preview, at: egui::Pos2| {
            for _ in 0..3 {
                run(controls, p, vec![Event::PointerMoved(at)]);
            }
            for pressed in [true, false] {
                let modifiers = Modifiers::NONE;
                run(
                    controls,
                    p,
                    vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers }],
                );
            }
        };
        // The nth line of a menu that opened here.
        let start = pos2(100., 100.);
        let line = |n: usize| start + vec2(40., 15. + 24. * n as f32);
        let open = |controls: &mut Controls| controls.menu = Some(start);
        controls.settings.layers = [0, last];
        open(&mut controls);
        click(&mut controls, &mut p, line(0));
        assert_eq!(p.ticks[&last].kind, Command::PausePrint);
        assert!(controls.menu.is_none());
        // Now the only line deletes it.
        open(&mut controls);
        click(&mut controls, &mut p, line(0));
        assert!(p.ticks.is_empty());
        open(&mut controls);
        click(&mut controls, &mut p, line(1));
        assert!(controls.custom.is_some());
        // Without the cursor in its field the dialog still keeps the keys.
        let before = (controls.settings.layers, controls.one_layer);
        for key in [Key::ArrowDown, Key::ArrowLeft, Key::L, Key::G] {
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            let modifiers = if key == Key::G { Modifiers::SHIFT } else { Modifiers::NONE };
            run(
                &mut controls,
                &mut p,
                vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }],
            );
        }
        assert_eq!((controls.settings.layers, controls.one_layer), before);
        assert!(controls.jump.is_none() && controls.custom.is_some());
        run(&mut controls, &mut p, vec![Event::Text("M117 hi".into())]);
        let escape = |pressed| Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut controls, &mut p, vec![escape(true)]);
        assert!(controls.custom.is_none() && p.ticks.is_empty());
        // Printed object by object, the menu only jumps.
        controls.plate.sequential = true;
        open(&mut controls);
        click(&mut controls, &mut p, line(0));
        assert!(p.ticks.is_empty());
        open(&mut controls);
        click(&mut controls, &mut p, line(2));
        assert!(controls.jump.is_some());
    }
    #[test]
    fn headless_controls() {
        let mut preview = Preview::open(std::path::Path::new("tests/small.gcode"), 1).unwrap();
        let mut controls = Controls { show_marker: true, show_text: true, ..Default::default() };
        let ctx = egui::Context::default();
        for view in VIEWS {
            controls.settings.view = view;
            let expected = preview.frame(&controls.settings);
            let mut draw = |ui: &mut Ui| {
                let f = controls.show(ui, &mut preview);
                assert_eq!(f.segments, expected.segments);
                assert_eq!(f.colors, expected.colors);
            };
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, &mut draw);
            });
            assert!(!output.shapes.is_empty());
        }
    }
}
