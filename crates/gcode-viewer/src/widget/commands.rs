//! The menus and dialogs of `IMSlider`: pauses, custom G-code and filament changes at a layer.
use super::*;
use egui::{
    Color32, FontId, Key, Order, Pos2, Sense, Stroke, StrokeKind, WidgetInfo, WidgetType, containers::menu::SubMenu,
    pos2,
};

const TEXT: f32 = legend::TEXT;
const TEAL: Color32 = Color32::from_rgb(0, 150, 136);
/// Half the space between two items of a menu.
const HALF: f32 = 5. * slider::SCALE;
const PADDING: f32 = 10. * slider::SCALE;
type Translate<'a> = &'a dyn Fn(&str) -> String;

/// What the slicer knows about the plate and the menus need.
#[derive(Default)]
pub struct Plate {
    /// `machine_pause_gcode` and `template_custom_gcode`
    pub codes: [String; 2],
    pub filaments: Vec<String>,
    /// The filament of the whole plate, from 1 up.
    pub only: Option<u32>,
    /// Whether the plate has just one filament, which may be changed at a layer.
    pub can_change: bool,
    /// Prints object by object, which leaves no layer to stop at.
    pub sequential: bool,
}

/// `short_and_splitted_time`
fn short_time(seconds: f32) -> String {
    let s = seconds as u64;
    let [d, h, m, s] = [s / 86400, s / 3600 % 24, s / 60 % 60, s % 60];
    match (d, h, m) {
        (1.., _, _) => format!("{d}d{h}h{m}m"),
        (_, 1.., _) => format!("{h}h{m}m{s}s"),
        (_, _, 1..) => format!("{m}m{s}s"),
        _ => format!("{s}s"),
    }
}
/// The time when a layer is done.
pub(super) fn done_at(p: &Preview, layer: usize) -> String {
    p.layers.get(layer).map_or_else(String::new, |l| short_time(l.start[0] + l.time[0]))
}
pub(super) fn describe(p: &Preview, plate: &Plate, layer: usize, tick: &Tick, tr: Translate<'_>) -> Option<String> {
    // The command comes at the start of its layer.
    let before = layer.checked_sub(1).map(|n| done_at(p, n) + "\n").unwrap_or_default();
    let text = match tick.kind {
        Command::PausePrint => format!("{} \"{}\"", tr("Pause:"), plate.codes[0]),
        Command::ToolChange => tr("Change Filament"),
        Command::Template => format!("{} \"{}\"", tr("Custom Template:"), plate.codes[1]),
        Command::Custom => format!("{} \"{}\"", tr("Custom G-code:"), tick.extra),
        _ => return None,
    };
    Some(before + &text)
}
/// The word beside the slider.
pub(super) fn word(kind: Command) -> &'static str {
    match kind {
        Command::ColorChange | Command::ToolChange => "Color",
        Command::PausePrint => "Pause",
        Command::Template => "Template",
        Command::Custom => "Custom",
        _ => "",
    }
}

/// `show_tooltip`, which `FindBestWindowPosForPopup` puts beside the pointer or below it.
pub(super) fn tooltip(ui: &Ui, canvas: Rect, text: String) {
    let Some(mouse) = ui.input(|i| i.pointer.hover_pos()) else { return };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(Order::Tooltip, ui.id().with("slider tooltip")));
    let galley = painter.layout_no_wrap(text, FontId::proportional(TEXT), Color32::WHITE);
    let padding = vec2(6., 3.) * slider::SCALE;
    let size = galley.size() + padding * 2.;
    let inner = canvas.shrink(3.);
    let x = if mouse.x + 24. + size.x <= inner.right() { mouse.x + 24. } else { mouse.x + 16. };
    let y = if x == mouse.x + 24. { mouse.y + 8. } else { mouse.y + 24. };
    let at = pos2(x.min(inner.right() - size.x), y.min(inner.bottom() - size.y)).max(inner.min);
    let fill = Color32::from_rgba_unmultiplied(26, 26, 26, 204);
    painter.rect_filled(Rect::from_min_size(at, size), 3. * slider::SCALE, fill);
    painter.galley(at + padding, galley, Color32::WHITE);
}

fn ink(dark: bool) -> Color32 {
    if dark { Color32::from_white_alpha(224) } else { Color32::from_rgb(50, 58, 61) }
}
fn sheet(dark: bool) -> Color32 {
    if dark { Color32::from_rgb(45, 45, 49) } else { Color32::WHITE }
}

/// One line of a menu. `mark` is drawn at its end.
fn item(
    ui: &mut Ui,
    enabled: bool,
    open: bool,
    text: &str,
    mark: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), sense);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    // The items touch each other: half of the space between them belongs to each.
    let whole = rect.expand(HALF);
    let over = ui.rect_contains_pointer(whole);
    let dark = ui.visuals().dark_mode;
    let color = if !enabled {
        Color32::from_gray(128)
    } else if over || open {
        Color32::WHITE
    } else {
        ink(dark)
    };
    if enabled && (over || open) {
        ui.painter().rect_filled(whole, 0., TEAL);
    }
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, FontId::proportional(TEXT), color);
    mark(ui.painter(), rect, color);
    r
}
fn width(ui: &Ui, texts: &[String]) -> f32 {
    let font = FontId::proportional(TEXT);
    let one = |t: &String| ui.painter().layout_no_wrap(t.clone(), font.clone(), INK).size().x;
    // The column of the marks is always there.
    texts.iter().map(one).fold(0., f32::max) + 21. + PADDING
}
const INK: Color32 = Color32::WHITE;

/// What was chosen in a menu.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Choice {
    Add(Command, u32),
    Edit,
    Delete,
    Jump,
}

/// The menu of the layer where the slider is.
pub(super) fn menu(
    ui: &Ui,
    at: &mut Option<Pos2>,
    tick: Option<&Tick>,
    plate: &Plate,
    view: (Rect, Translate<'_>),
) -> Option<Choice> {
    let (canvas, tr) = view;
    let mouse = (*at)?;
    let several = plate.filaments.len() > 1;
    let mut lines: Vec<(&str, &str, Choice)> = vec![];
    match tick.map(|t| t.kind) {
        None => {
            let pause = "Insert a pause command at the beginning of this layer.";
            lines.push(("Add Pause", pause, Choice::Add(Command::PausePrint, 0)));
            lines.push(("Add Custom G-code", "Insert custom G-code at the beginning of this layer.", Choice::Edit));
            if !plate.codes[1].is_empty() {
                let text = "Insert template custom G-code at the beginning of this layer.";
                lines.push(("Add Custom Template", text, Choice::Add(Command::Template, 0)));
            }
            lines.push(("Jump to layer", "", Choice::Jump));
        }
        Some(Command::PausePrint) => lines.push(("Delete Pause", "", Choice::Delete)),
        Some(Command::Template) if !plate.codes[1].is_empty() => {
            lines.push(("Delete Custom Template", "", Choice::Delete));
        }
        Some(Command::Custom) => {
            lines.extend([("Edit Custom G-code", "", Choice::Edit), ("Delete Custom G-code", "", Choice::Delete)]);
        }
        Some(Command::ToolChange) if several => lines.push(("Delete Filament Change", "", Choice::Delete)),
        _ => {}
    }
    let filaments = several && matches!(tick.map(|t| t.kind), None | Some(Command::ToolChange));
    if lines.is_empty() {
        *at = None;
        return None;
    }
    let change = tr("Change Filament");
    let mut texts: Vec<_> = lines.iter().map(|l| tr(l.0)).collect();
    texts.extend(filaments.then(|| change.clone()));
    let size = vec2(width(ui, &texts), texts.len() as f32 * 24. - 6.) + egui::Vec2::splat(2. * PADDING);
    let inner = canvas.shrink(3.);
    let right = mouse.x + 1. + size.x <= inner.right();
    let place = if right { mouse + vec2(1., 0.) } else { pos2(inner.right() - size.x, mouse.y + 1.) };
    let place = pos2(place.x, place.y.min(inner.bottom() - size.y)).max(inner.min);
    let dark = ui.visuals().dark_mode;
    let mut chosen = None;
    let mut hint = "";
    let mut open = true;
    let frame = egui::Frame::NONE.fill(sheet(dark)).inner_margin(PADDING).corner_radius(4. * slider::SCALE);
    let layer = egui::LayerId::new(Order::Foreground, ui.id().with("slider menu"));
    let list = |ui: &mut Ui, w: f32| {
        ui.set_width(w);
        ui.spacing_mut().item_spacing = vec2(0., 2. * HALF);
        ui.spacing_mut().interact_size.y = 0.;
    };
    egui::Popup::new(layer.id, ui.ctx().clone(), place, layer)
        .kind(egui::PopupKind::Menu)
        .open_bool(&mut open)
        .frame(frame)
        .show(|ui| {
            list(ui, size.x - 2. * PADDING);
            // An open part of the menu looks like the menu.
            let visuals = ui.visuals_mut();
            (visuals.window_fill, visuals.window_stroke, visuals.popup_shadow) =
                (sheet(dark), Stroke::NONE, Default::default());
            visuals.menu_corner_radius = (4. * slider::SCALE).into();
            ui.spacing_mut().menu_margin = egui::Margin::same(PADDING as i8);
            let change_filament = |ui: &mut Ui, chosen: &mut Option<Choice>, hint: &mut &str| {
                let id = ui.next_auto_id();
                let shown = ui.data(|d| d.get_temp(id).unwrap_or(false));
                let r = item(ui, plate.can_change && !plate.sequential, shown, &change, |p, rect, _| {
                    let c = pos2(rect.right() - 9., rect.center().y);
                    p.add(egui::Shape::convex_polygon(
                        vec![c + vec2(-4.1, -6.3), c + vec2(5.4, 0.), c + vec2(-4.1, 6.3)],
                        ink(dark),
                        Stroke::NONE,
                    ));
                });
                if !plate.can_change || plate.sequential {
                    return;
                }
                // ImGui leaves less room between a menu and the one it opens.
                let mut beside = r.clone();
                beside.interact_rect = r.interact_rect.shrink2(vec2(4., 0.));
                let filaments = |ui: &mut Ui| {
                    let name = tr("Filament %d");
                    let names: Vec<_> =
                        (1..=plate.filaments.len()).map(|i| name.replace("%d", &i.to_string())).collect();
                    list(ui, width(ui, &names));
                    for ((text, color), i) in names.iter().zip(&plate.filaments).zip(1..) {
                        let r = item(ui, true, false, text, |p, rect, _| {
                            let square =
                                Rect::from_center_size(rect.right_center() - vec2(9.6, 0.), egui::Vec2::splat(8.4));
                            p.rect_filled(square, 0., Color32::from_hex(color).unwrap_or_default());
                        });
                        if r.hovered() && tick.is_none() {
                            *hint = "Change filament at the beginning of this layer.";
                        }
                        if r.clicked() {
                            *chosen = Some(Choice::Add(Command::ToolChange, i));
                        }
                    }
                };
                let open = SubMenu::new().show(ui, &beside, filaments).is_some();
                ui.data_mut(|d| d.insert_temp(id, open));
            };
            if filaments && tick.is_some() {
                change_filament(ui, &mut chosen, &mut hint);
            }
            for ((_, text, choice), label) in lines.iter().zip(&texts) {
                let r = item(ui, !plate.sequential || *choice == Choice::Jump, false, label, |_, _, _| {});
                if r.hovered() {
                    hint = text;
                }
                if r.clicked() {
                    chosen = Some(choice.clone());
                }
            }
            if filaments && tick.is_none() {
                change_filament(ui, &mut chosen, &mut hint);
            }
        });
    if !hint.is_empty() {
        tooltip(ui, canvas, tr(hint));
    }
    if !open || chosen.is_some() {
        *at = None;
    }
    chosen
}

/// A dialog of ImGui in the middle of the canvas. `content` answers whether it is done.
fn dialog<R>(
    ui: &Ui,
    canvas: Rect,
    title: &str,
    size: egui::Vec2,
    content: impl FnOnce(&mut Ui) -> Option<R>,
) -> Option<R> {
    let area = egui::Area::new(ui.id().with(title)).order(Order::Foreground).fixed_pos(canvas.min);
    let shown = area.show(ui.ctx(), |ui| {
        ui.allocate_rect(canvas, Sense::click_and_drag());
        let dark = ui.visuals().dark_mode;
        ui.painter().rect_filled(canvas, 0., Color32::from_rgba_unmultiplied(204, 204, 204, 89));
        let window = Rect::from_center_size(canvas.center(), size + vec2(24., 21.6 + 12.));
        let (line, bar) = if dark { (76, Color32::from_rgb(54, 54, 60)) } else { (206, Color32::from_gray(245)) };
        let p = ui.painter();
        p.rect_filled(window, 0., sheet(dark));
        let head = Rect::from_min_size(window.min, vec2(window.width(), 21.6));
        p.rect_filled(head, 0., bar);
        p.hline(head.x_range(), head.bottom(), Stroke::new(1., Color32::from_gray(line)));
        p.text(head.left_center() + vec2(6., 0.), Align2::LEFT_CENTER, title, FontId::proportional(TEXT), ink(dark));
        let inner = Rect::from_min_size(window.min + vec2(12., 21.6 + 6.), size);
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = vec2(6., 4.2);
            ui.visuals_mut().override_text_color = Some(ink(dark));
            ui.style_mut().override_font_id = Some(FontId::proportional(TEXT));
            content(ui)
        })
        .inner
    });
    shown.inner
}
fn label(ui: &mut Ui, text: &str) {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(TEXT),
        ink(ui.visuals().dark_mode),
    );
}
fn field(ui: &mut Ui, text: &mut String, rows: Option<usize>, fresh: bool) {
    let height = rows.map_or(21.6, |n| n as f32 * 18.);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect_stroke(rect, 7.2, Stroke::new(1., Color32::from_gray(172)), StrokeKind::Inside);
    let edit = if rows.is_some() { egui::TextEdit::multiline(text) } else { egui::TextEdit::singleline(text) };
    let edit =
        edit.frame(false).margin(vec2(6., 1.8)).desired_width(rect.width() - 12.).font(FontId::proportional(TEXT));
    let show = |ui: &mut Ui| ui.add_sized(rect.size(), edit.clip_text(true));
    let r = ui
        .scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            egui::ScrollArea::vertical().max_height(rect.height()).show(ui, show).inner
        })
        .inner;
    if fresh {
        r.request_focus();
    }
}
/// "OK" and "Cancel", `left` points from the edge of the dialog.
fn answers(ui: &mut Ui, left: f32, ready: bool, tr: Translate<'_>) -> Option<bool> {
    let dark = ui.visuals().dark_mode;
    let mut answer = None;
    ui.horizontal(|ui| {
        ui.add_space(left - 12.);
        let grey = if dark { Color32::from_rgb(54, 54, 60) } else { Color32::from_gray(206) };
        let black = Color32::from_rgb(38, 46, 48);
        let ok = if ready {
            [TEAL, Color32::from_rgb(38, 166, 154), TEAL, Color32::WHITE]
        } else {
            [grey, grey, grey, Color32::WHITE]
        };
        let other = if dark {
            let line = Color32::from_white_alpha(163);
            [Color32::TRANSPARENT, Color32::from_rgb(73, 73, 78), line, line]
        } else {
            [Color32::WHITE, Color32::from_gray(238), black, black]
        };
        for (yes, enabled, text, [fill, over, line, ink]) in
            [(true, ready, tr("OK"), ok), (false, true, tr("Cancel"), other)]
        {
            let galley = ui.painter().layout_no_wrap(text.clone(), FontId::proportional(TEXT), ink);
            let sense = if enabled { Sense::click() } else { Sense::hover() };
            let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 12., 21.6), sense);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &text));
            let fill = if r.hovered() { over } else { fill };
            ui.painter().rect(rect, 7.2, fill, Stroke::new(1., line), StrokeKind::Inside);
            ui.painter().galley(rect.center() - galley.size() / 2., galley, ink);
            if r.clicked() {
                answer = Some(yes);
            }
        }
    });
    // The program has shortcuts with the same keys.
    let pressed = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    answer.or_else(|| pressed(ui, Key::Escape).then_some(false))
}
/// A text that is edited in a dialog, and whether the dialog just opened.
pub(super) struct Draft {
    pub text: String,
    fresh: bool,
}
impl Draft {
    pub fn new(text: String) -> Self {
        Self { text, fresh: true }
    }
}
/// `render_input_custom_gcode`
pub(super) fn custom(ui: &Ui, canvas: Rect, draft: &mut Draft, tr: Translate<'_>) -> Option<bool> {
    let head = tr("Enter Custom G-code used on current layer:");
    let wide = width(ui, std::slice::from_ref(&head)) - 21. - PADDING;
    let fresh = std::mem::take(&mut draft.fresh);
    dialog(ui, canvas, &tr("Custom G-code"), vec2(wide.max(260.), 18. + 108. + 21.6 + 8.4), |ui| {
        label(ui, &head);
        field(ui, &mut draft.text, Some(6), fresh);
        answers(ui, 168., !draft.text.is_empty(), tr)
    })
}
/// `render_go_to_layer_dialog`. Layers count from 1 to `max`.
pub(super) fn jump(ui: &Ui, canvas: Rect, draft: &mut Draft, max: usize, tr: Translate<'_>) -> Option<Option<usize>> {
    let head = format!("{} (1 - {max}):", tr("Please enter the layer number."));
    let wide = width(ui, std::slice::from_ref(&head)) - 21. - PADDING;
    let fresh = std::mem::take(&mut draft.fresh);
    dialog(ui, canvas, &tr("Jump to layer"), vec2(wide.max(288.), 18. + 21.6 * 2. + 8.4), |ui| {
        // Enter also leaves the field, so it is looked at first.
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        label(ui, &head);
        field(ui, &mut draft.text, None, fresh);
        let digits = !draft.text.is_empty() && draft.text.bytes().all(|b| b.is_ascii_digit());
        let layer = draft.text.parse().ok().filter(|n| digits && (1..=max).contains(n));
        let answer = answers(ui, 96., layer.is_some(), tr).or_else(|| (enter && layer.is_some()).then_some(true));
        answer.map(|yes| layer.filter(|_| yes))
    })
}
