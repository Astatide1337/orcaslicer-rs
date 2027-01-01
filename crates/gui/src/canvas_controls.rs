//! What lies over the 3D views: the toolbar, the view cube, the round buttons and the icons of the plates.
//! GLCanvas3D::_render_main_toolbar, _render_canvas_toolbar, _render_3d_navigator and PartPlate::render_icons.
use crate::controls::Tip;
use crate::look::{self, Look, TEAL};
use crate::section::Section;
use crate::*;
use glam::Mat4;

/// The settings that `render_icons` looks at for the mark on the button.
const CHANGES: [&str; 5] =
    ["curr_bed_type", "print_sequence", "first_layer_print_sequence", "other_layers_print_sequence", "spiral_mode"];
const NAME: Color32 = Color32::from_rgb(0xF2, 0x75, 0x4E);

/// The section view of the canvas.
#[derive(Default)]
pub struct Menu {
    open: bool,
    ratio: f32,
    last: f32,
    normal: Vec3,
    /// The pointer was on an icon of a plate in the last frame.
    pub over: bool,
    split: Option<(Chosen, [bool; 2])>,
}
/// The revision, the object and the part that the answers about splitting belong to.
type Chosen = (u64, Option<usize>, Option<orca_model::ObjectId>);
/// What a click on the canvas meant.
struct Icon {
    id: &'static str,
    picture: &'static str,
    tip: &'static str,
}
const ICONS: [Icon; 7] = [
    Icon { id: "delete_plate", picture: "plate_close", tip: "Remove current plate (if not last one)" },
    Icon { id: "orient_plate", picture: "plate_orient", tip: "Auto orient objects on current plate" },
    Icon { id: "arrange_plate", picture: "plate_arrange", tip: "Arrange objects on current plate" },
    Icon { id: "lock", picture: "plate_unlocked", tip: "Lock current plate" },
    Icon { id: "settings", picture: "plate_settings", tip: "Customize current plate" },
    Icon { id: "filament_grouping", picture: "plate_set_filament_map", tip: "Filament grouping" },
    Icon { id: "move_plate_front", picture: "plate_move_front", tip: "Move plate to the front" },
];

impl App {
    fn can_split(&mut self, objects: bool) -> bool {
        let s = &self.editor.scene;
        let key = (self.editor.revision, s.selected.first().copied().filter(|_| s.selected.len() == 1), s.focus());
        let menu = &mut self.prepare.menu;
        if menu.split.as_ref().is_none_or(|c| c.0 != key) {
            menu.split = Some((key, [true, false].map(|objects| tree::Tree::can_split(s, objects))));
        }
        menu.split.as_ref().is_some_and(|c| c.1[usize::from(!objects)])
    }
    /// The section that hides what is nearer than its plane.
    pub fn view_section(&self) -> Option<Section> {
        let menu = &self.prepare.menu;
        if menu.ratio == 0. {
            return None;
        }
        let bounds = self.editor.scene.model.bounding_box_exact();
        let size = bounds.size();
        let radius = 0.5 * size.iter().map(|v| v * v).sum::<f64>().sqrt();
        let center = Vec3::from_array(bounds.center().map(|v| v as f32));
        let distance = menu.normal.dot(center) + radius as f32 * (1. - 2. * menu.ratio);
        Some(Section { normal: menu.normal, distance, ratio: menu.ratio })
    }
    fn align_section(&mut self) {
        self.prepare.menu.normal = self.camera.rotation().transpose().transform_vector3(Vec3::Z);
    }
    fn set_section(&mut self, ratio: f32) {
        let menu = &mut self.prepare.menu;
        let ratio = ratio.clamp(0., 1.);
        if ratio == 0. {
            menu.last = menu.ratio;
        }
        menu.ratio = ratio;
        if menu.normal == Vec3::ZERO {
            self.align_section();
        }
    }
    /// The toolbar in the middle of the upper edge. It is above what the canvas draws.
    pub fn toolbar(&mut self, ui: &mut Ui, rect: Rect) {
        self.placement_dialogs(ui.ctx());
        let look = Look::of(ui);
        let mode = self.settings.mode;
        let many = self.settings.bundle.as_ref().is_some_and(|b| b.filament_names.len() > 1);
        let tools: Vec<_> = gizmo::tools()
            .filter(|t| !matches!(t.0, "svg" | "simplify"))
            .filter(|t| t.0 != "gizmo_cut" || mode != orca_config::defs::Mode::Simple)
            .filter(|t| t.0 != "gizmo_mmu_segmentation" || many)
            .collect();
        let scale = toolbar_scale(self.toolbar_scale(), rect.width(), tools.len());
        if scale != self.toolbar_scale() {
            self.desktop.config.settings["app"]["toolkit_size"] = scale.to_string().into();
        }
        let size = icon_size(scale);
        let width = bar_width(size, tools.len());
        // `GLCanvas3D::get_main_toolbar_offset`
        let corner = 2. * (8. + size / 2.);
        let left = rect.left() + corner + ((rect.width() - width - corner) / 2.).max(0.);
        let bar = Rect::from_min_size(pos2(left.floor(), rect.top()), vec2(width, size + 8.)).intersect(rect);
        ui.painter().rect_filled(bar, CornerRadius { sw: 3, se: 3, ..Default::default() }, look.toolbar());
        // A press on the bar isn't one on the canvas.
        ui.interact(bar, Id::new("toolbar"), Sense::click_and_drag());
        let mut inner = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        let ui = &mut inner;
        ui.set_clip_rect(bar.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(2.);
        for (id, icon, tip) in [
            ("import_model", "toolbar_open", "Add"),
            ("add_plate", "toolbar_add_plate", "Add plate"),
            ("orient", "toolbar_orient", "Auto orient all/selected objects"),
            ("arrange", "toolbar_arrange", "Arrange all objects"),
            ("space", "", ""),
            ("add_instance", "instance_add", "Add instance"),
            ("remove_instance", "instance_remove", "Remove instance"),
            ("split_objects", "split_objects", "Split to objects"),
            ("split_parts", "split_parts", "Split to parts"),
            ("layers", "toolbar_variable_layer_height", "Variable layer height"),
            ("", "", ""),
        ] {
            if icon.is_empty() {
                if id.is_empty() {
                    gap(ui, size);
                } else {
                    ui.add_space(8.);
                }
                continue;
            }
            let on = match id {
                "layers" => self.editor.scene.selected.len() == 1,
                "split_objects" | "split_parts" => self.can_split(id == "split_objects"),
                _ => self.enabled(id),
            };
            let active = id == "layers" && self.prepare.layers.is_some();
            let r = self.tool_button(ui, icon, tip, on, active);
            if r.clicked() {
                match id {
                    "layers" if active => self.prepare.layers = None,
                    "layers" => self.start_layers(),
                    "split_objects" | "split_parts" => {
                        self.prepare.tree.split(id == "split_objects", self.editor.revision)
                    }
                    _ => self.action(id, ui.ctx()),
                }
            }
            let list = |r: &Response| Popup::context_menu(r).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
            if id == "arrange" {
                list(&r).show(|ui| self.arrange_menu(ui));
            } else if id == "orient" {
                list(&r).show(|ui| self.orient_menu(ui));
            }
        }
        self.prepare.anchor = None;
        for (id, name, icon, key) in tools {
            let active = self.prepare.window().is_some_and(|g| g.id == id)
                || self.tool.is_some_and(|t| t.id() == id)
                || self.prepare.brush.as_ref().is_some_and(|b| b.tool() == id)
                || self.prepare.operation.as_ref().is_some_and(|o| o.2.tool() == Some(id));
            let tip = if key.is_empty() { self.tr(name) } else { format!("{} [{key}]", self.tr(name)) };
            let r = self.tool_button(ui, icon, &tip, self.enabled(id), active);
            if active {
                self.prepare.anchor = Some(r.rect.left_bottom());
            }
            if r.clicked() {
                self.action(id, ui.ctx());
            }
        }
        gap(ui, size);
        if self.tool_button(ui, "toolbar_assemble", "Assembly View", self.can_assemble(), false).clicked() {
            self.open_assembly();
        }
    }
    /// Where the panel of a tool starts: under its icon.
    pub(crate) fn tool_anchor(&self, canvas: Rect) -> Pos2 {
        // A tool without an icon is at the right end, where the canvas keeps it.
        let high = self.previous_size.map_or(canvas.height(), |size| size.y);
        self.prepare.anchor.unwrap_or_else(|| canvas.right_bottom() - vec2(0., high - 30.))
    }
    /// Sizes the brush with Ctrl and the wheel, and moves the section of the object with Alt and the wheel.
    pub(crate) fn brush_wheel(&mut self, ui: &Ui) {
        let (turn, keys) = ui.input(|i| {
            let turn: f32 = i
                .events
                .iter()
                .filter_map(|e| match e {
                    Event::MouseWheel { delta, .. } => Some(delta.x + delta.y),
                    _ => None,
                })
                .sum();
            (turn, i.modifiers)
        });
        let Some(brush) = self.prepare.brush.as_mut().filter(|_| turn != 0.) else { return };
        if keys.command {
            brush.wheel(turn > 0.);
        } else if let Some(o) = self.editor.scene.selected.first().map(|&i| &self.editor.scene.model.objects[i]) {
            let now = brush.section.map_or(0., |s| s.ratio);
            let eye = self.camera.rotation().transpose().transform_vector3(Vec3::Z);
            let normal = brush.section.map_or(eye, |s| s.normal);
            brush.section = Section::new(o, normal, (now + 0.01 * turn.signum()).clamp(0., 1.));
            self.view = None;
        }
        ui.ctx().request_repaint();
    }
    /// How large the icons of the toolbar are, in percent.
    fn toolbar_scale(&self) -> i32 {
        self.desktop.text("toolkit_size").parse().map_or(100, |v: i32| v.clamp(1, 100))
    }
    fn tool_button(&mut self, ui: &mut Ui, icon: &str, tip: &str, on: bool, active: bool) -> Response {
        let sense = if on { Sense::click() } else { Sense::hover() };
        let size = icon_size(self.toolbar_scale());
        // The gap to the next icon belongs to both of them.
        let (rect, r) = ui.allocate_exact_size(vec2(size + 4., size + 8.), sense);
        // The icon of the open tool and of the one under the pointer keep the colours of the file.
        let look = Look::of(ui);
        let coloured = on && (active || r.hovered());
        let (white, tint) = if coloured { (false, Color32::WHITE) } else { (true, look.toolbar_icon(on)) };
        let kind = if white { ":white" } else { "" };
        let dark = if self.dark { self.icon(&format!("{icon}_dark{kind}")) } else { None };
        if let Some(image) = dark.or_else(|| self.icon(&format!("{icon}{kind}"))) {
            image.tint(tint).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(size * 10. / 11.)));
        }
        let tip = self.tr(tip);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &tip));
        canvas_tip(&r, &tip);
        r
    }
    /// The button that hides the sidebar, at the corner of the canvas.
    pub fn collapse_button(&mut self, ui: &mut Ui, rect: Rect) {
        let size = 8. + icon_size(self.toolbar_scale()) / 2.;
        let place = Rect::from_min_size(rect.min, Vec2::splat(size));
        let r = ui.interact(place, Id::new("collapse"), Sense::click());
        let look = Look::of(ui);
        ui.painter().rect_filled(place, 0., if r.hovered() { look.hover } else { look.toolbar() });
        let (name, tint) =
            if r.hovered() { ("collapse", Color32::WHITE) } else { ("collapse:white", look.toolbar_icon(true)) };
        if let Some(image) = self.icon(name) {
            image.tint(tint).paint_at(ui, place.shrink(4.));
        }
        let tip = self.tr(if self.prepare.collapsed { "Expand sidebar" } else { "Collapse sidebar" });
        if r.tip(tip).clicked() {
            self.prepare.collapsed = !self.prepare.collapsed;
        }
    }
    fn shown(&self, key: &str) -> bool {
        self.desktop.shown(key)
    }
    /// What the canvas menu has switched on.
    pub fn shown_parts(&self) -> render::Shown {
        let c = &self.editor.scene.config;
        // Support painting highlights the faces that overhang more than its slider says.
        let painted = self.prepare.brush.as_ref().and_then(|b| b.overhang).filter(|&a| a > 0.);
        let painted = painted.map(|a| -a.min(89.).to_radians().cos());
        render::Shown {
            grid: self.shown("show_plate_gridlines"),
            axes: self.shown("show_axes"),
            overhangs: painted.or_else(|| self.desktop.flag("show_overhang").then(|| overhang_normal(c))),
        }
    }
    fn toggle(&mut self, key: &str) {
        self.desktop.config.settings["app"][key] = (!self.shown(key)).into();
        self.desktop.dirty = true;
    }
    /// The cube and the round buttons at the lower left. True if the pointer is on them.
    pub fn corner(&mut self, ui: &mut Ui, rect: Rect) {
        let cube = self.shown("show_3d_navigator");
        if cube {
            self.navigator(ui, Rect::from_min_size(rect.left_bottom() - vec2(0., 128.), Vec2::splat(128.)));
        }
        let left = rect.left() + if cube { 130. } else { 12. };
        let mut bottom = rect.bottom() - 12.;
        let zoom = self.shown("show_canvas_zoom_button");
        for id in ["canvas_zoom", "canvas_menu", "canvas_section"] {
            if id == "canvas_zoom" && !zoom || id == "canvas_section" && self.preview.external() {
                continue;
            }
            let place = Rect::from_min_size(pos2(left, bottom - 36.), Vec2::splat(36.));
            bottom -= 42.;
            let r = ui.interact(place, Id::new(id), Sense::click());
            let active = id == "canvas_section" && self.prepare.menu.ratio > 0.;
            let mut name =
                format!("{id}{}{}", if active { "_active" } else { "" }, if self.dark { "_dark" } else { "" });
            if r.hovered() {
                name += "_hover";
            }
            if let Some(image) = self.icon(&name) {
                image.paint_at(ui, place);
            }
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, id));
            match id {
                "canvas_zoom" => {
                    if r.tip(self.tr("Fit camera to scene or selected object.")).clicked() {
                        self.zoom_button(V2::new(rect.width(), rect.height()));
                    }
                }
                "canvas_menu" => {
                    Popup::menu(&r)
                        .align(RectAlign::TOP_START)
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| self.canvas_menu(ui));
                }
                _ => self.section_button(ui, &r),
            }
        }
    }
    fn zoom_button(&mut self, size: V2) {
        self.camera.select_view("view_plate", &mut self.desktop);
        let around = self.editor.scene.frame(manipulation::Space::World);
        if let Some(around) = around.filter(|_| !self.preview.active) {
            self.camera.show_box(around.center.as_vec3(), (around.half * 2.).as_vec3(), size);
        } else {
            self.fit = Some(camera::Fit::Bed);
            self.preview.fit = true;
        }
    }
    fn section_button(&mut self, ui: &mut Ui, r: &Response) {
        if r.clicked() {
            self.prepare.menu.open = !self.prepare.menu.open;
        }
        let ratio = self.prepare.menu.ratio;
        if r.hovered() {
            let wheel = ui.input(|i| i.raw_scroll_delta.y);
            if wheel != 0. {
                self.set_section(ratio + 0.01 * wheel.signum());
            }
        }
        if r.secondary_clicked() {
            let last = if self.prepare.menu.last > 0. { self.prepare.menu.last } else { 0.5 };
            self.set_section(if ratio > 0. { 0. } else { last });
        }
        if r.middle_clicked() {
            self.align_section();
        }
        r.clone().tip(self.tr("Section view"));
        if !self.prepare.menu.open {
            return;
        }
        let area = Area::new(Id::new("section view")).order(Order::Foreground).pivot(Align2::LEFT_BOTTOM);
        area.fixed_pos(r.rect.left_top() - vec2(0., 6.)).show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).corner_radius(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(self.tr("Section view"));
                    let mut ratio = self.prepare.menu.ratio;
                    let slider = ui.add(Slider::new(&mut ratio, 0.0..=1.).show_value(false));
                    let number = ui.add(DragValue::new(&mut ratio).speed(0.05).range(0.0..=1.).fixed_decimals(2));
                    if slider.changed() || number.changed() {
                        self.set_section(ratio);
                    }
                    if ui.button(self.tr("Set viewing angle")).clicked() {
                        self.align_section();
                    }
                    if ui.add_enabled(ratio > 0., Button::new("⟲")).tip(self.tr("Reset")).clicked() {
                        self.set_section(0.);
                    }
                });
            });
        });
    }
    fn canvas_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(170.);
        let preview = self.preview.active;
        for (key, label, on) in [
            ("show_3d_navigator", "3D Navigator", true),
            ("show_canvas_zoom_button", "Zoom button", true),
            ("", "", true),
            ("show_overhang", "Overhangs", !preview),
            ("show_outline", "Outline", !preview),
            ("wireframe", "Wireframe", !preview),
            ("show_xray", "X-Ray", !preview),
            ("opengl_realistic_mode", "Realistic View", true),
            ("", "", true),
            ("perspective", "Perspective", true),
            ("", "", true),
            ("show_axes", "Axes", true),
            ("show_plate_gridlines", "Gridlines", true),
            ("focus_mode", "Focus mode", !preview),
            ("", "", true),
            ("show_labels", "Labels", !preview),
            ("show_center_of_mass", "Center of mass", true),
            ("", "", preview && self.preview.belt()),
            ("raw_belt", "Show raw G-code (belt only)", preview && self.preview.belt()),
        ] {
            if key == "raw_belt" && !on {
                continue;
            }
            if key.is_empty() {
                if on {
                    ui.separator();
                }
                continue;
            }
            let shown = match key {
                "wireframe" => self.prepare.wireframe,
                "perspective" => self.camera.perspective,
                "show_labels" => self.prepare.labels,
                "raw_belt" => self.preview.controls.raw_belt,
                "show_overhang"
                | "show_outline"
                | "show_xray"
                | "opengl_realistic_mode"
                | "focus_mode"
                | "show_center_of_mass" => self.desktop.flag(key),
                _ => self.shown(key),
            };
            let look = Look::of(ui);
            ui.add_enabled_ui(on, |ui| {
                let (rect, r) = ui.allocate_exact_size(vec2(170., 24.), Sense::click());
                let colour = if !on {
                    look.soft
                } else if r.hovered() {
                    TEAL
                } else {
                    look.text
                };
                let eye = self.icon(if shown { "im_visible" } else { "im_hidden" });
                if let Some(eye) = eye {
                    eye.paint_at(ui, Rect::from_center_size(rect.left_center() + vec2(16., 0.), Vec2::splat(16.)));
                }
                let at = rect.left_center() + vec2(34., 0.);
                ui.painter().text(at, Align2::LEFT_CENTER, self.tr(label), FontId::proportional(14.), colour);
                r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, on, shown, label));
                if !r.clicked() {
                    return;
                }
                match key {
                    "wireframe" => {
                        self.prepare.wireframe = !self.prepare.wireframe;
                        self.view = None;
                    }
                    "perspective" => self.camera.set_type(!self.camera.perspective, &mut self.desktop),
                    "raw_belt" => self.preview.controls.raw_belt = !shown,
                    "show_labels" => self.action("show_labels", ui.ctx()),
                    "show_overhang"
                    | "show_outline"
                    | "show_xray"
                    | "opengl_realistic_mode"
                    | "focus_mode"
                    | "show_center_of_mass" => {
                        self.desktop.config.settings["app"][key] = (!shown).into();
                        self.desktop.dirty = true;
                        self.view = None;
                        if key == "focus_mode" && !shown {
                            self.fit = Some(camera::Fit::Bed);
                        }
                    }
                    "show_axes" | "show_plate_gridlines" => {
                        self.toggle(key);
                        self.view = None;
                    }
                    _ => {
                        self.toggle(key);
                        ui.close();
                    }
                }
            });
        }
    }
    /// The icons, the name and the number beside each plate. Returns whether the pointer is on an icon.
    pub fn plate_icons(&mut self, ui: &mut Ui, r: &Response, m: Mat4) -> bool {
        let rect = r.rect;
        let project = |x: f64, y: f64| {
            let q = m.project_point3(Vec3::new(x as f32, y as f32, 0.));
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        let pointer = r.hover_pos();
        let mut chosen = None;
        let mut tip = None;
        let plates = &self.editor.scene.plates.plates;
        let count = plates.len();
        let data: Vec<_> = plates
            .iter()
            .map(|p| {
                let b = p.get_build_volume(false);
                (b.min, b.max, p.name.clone(), p.locked, CHANGES.iter().any(|k| p.config.get(k).is_some()))
            })
            .collect();
        let groups = self.groups_filaments();
        let bold = look::bold(ui, 40.);
        for (index, (low, high, name, locked, changed)) in data.into_iter().enumerate() {
            if self.desktop.flag("focus_mode") && index != self.editor.scene.current {
                continue;
            }
            let (wide, deep) = (high[0] - low[0], high[1] - low[1]);
            let factor = icon_factor(wide, deep);
            let size = 16. * factor;
            let icons = ICONS.iter().filter(|icon| groups || icon.id != "filament_grouping");
            for (i, icon) in icons.enumerate() {
                let left = high[0] + 3. * factor;
                let top = high[1] - (i as f64 * 21. + 3.) * factor;
                let corners = [(left, top), (left + size, top), (left + size, top - size), (left, top - size)]
                    .map(|p| project(p.0, p.1));
                let over = pointer.is_some_and(|p| inside(&corners, p));
                let picture = match icon.id {
                    "lock" if locked => "plate_locked",
                    "settings" if changed => "plate_settings_changed",
                    _ => icon.picture,
                };
                let hover = if over { "_hover" } else { "" };
                let dark = if self.dark { "_dark" } else { "" };
                if let Some(image) = self.icon(&format!("{picture}{hover}{dark}")) {
                    plane_image(ui, &image, corners);
                }
                if over {
                    chosen = Some((index, icon.id));
                    tip = Some(if icon.id == "lock" && locked { "Unlock current plate" } else { icon.tip });
                }
            }
            plate_number(ui, index, low[1], high[0], factor, &project);
            let name = if name.is_empty() { self.tr("Untitled") } else { name };
            let text = ui.painter().layout_no_wrap(name, bold.clone(), NAME);
            let tall = 9. * factor;
            let scale = 0.53 * tall / f64::from(text.size().y);
            let base = high[1] + factor;
            let rise = tall * 0.735;
            let long = f64::from(text.size().x) * scale;
            plane_text(ui, &text, |v| project(low[0] + f64::from(v.x) * scale, base + rise - f64::from(v.y) * scale));
            let left = low[0] + long + 1.5 * factor;
            let corners = [(left, base + tall), (left + tall, base + tall), (left + tall, base), (left, base)]
                .map(|p| project(p.0, p.1));
            let over = pointer.is_some_and(|p| inside(&corners, p));
            let hover = if over { "_hover" } else { "" };
            if let Some(image) = self.icon(&format!("plate_name_edit{hover}{}", if self.dark { "_dark" } else { "" })) {
                plane_image(ui, &image, corners);
            }
            if over {
                chosen = Some((index, "name"));
                tip = Some("Edit current plate name");
            }
        }
        let Some((index, id)) = chosen else { return false };
        if let Some(tip) = tip.filter(|_| !r.dragged()) {
            r.clone().on_hover_text_at_pointer(self.tr(tip));
        }
        if r.clicked() {
            self.editor.scene.current = index;
            match id {
                "delete_plate" if count == 1 => {}
                "settings" => self.prepare.panels.request = Some(index),
                "name" => self.open_rename(index),
                "filament_grouping" => self.open_plate_grouping(),
                "lock" => {
                    let result = self.editor.edit(|s| {
                        let plate = &mut s.plates.plates[index];
                        plate.locked = !plate.locked;
                        Ok(())
                    });
                    if let Err(e) = result {
                        self.message = e;
                    }
                }
                _ => self.action(id, ui.ctx()),
            }
            self.view = None;
        }
        true
    }
}

/// `GLVolumeCollection::get_selection_support_normal_z`: how far down faces that need support look.
fn overhang_normal(c: &orca_config::DynamicConfig) -> f32 {
    let threshold = c.int("support_threshold_angle").unwrap_or(0);
    let angle = if threshold > 0 {
        f64::from((threshold + 1).min(89)).to_radians()
    } else if c.get("support_type").is_some_and(|v| v.serialize().is_ok_and(|v| v.starts_with("tree"))) {
        30_f64.to_radians()
    } else {
        let nozzles = c.floats("nozzle_diameter").unwrap_or_default();
        let wall = c.int("outer_wall_filament_id").unwrap_or(0) as usize;
        let nozzle = nozzles.get(wall.wrapping_sub(1)).or(nozzles.first()).copied().unwrap_or(0.4);
        let of = |key, base| match c.get(key).map(|o| &o.value) {
            Some(orca_config::Value::FloatOrPercent(v)) => v.abs_value(base),
            _ => 0.,
        };
        let width = [of("outer_wall_line_width", nozzle), of("line_width", nozzle), nozzle];
        let width = width.into_iter().find(|w| *w > 0.).unwrap_or(nozzle);
        let offset = (width - of("support_threshold_overlap", width)).max(0.);
        if offset <= 1e-4 { 89_f64.to_radians() } else { (c.float("layer_height").unwrap_or(0.2) / offset).atan() }
    };
    -angle.clamp(0., 89_f64.to_radians()).cos() as f32
}

/// `GLToolbar::Default_Icons_Size` of 40 at the size of the interface, where `em_unit` is 11, in percent and as an
/// even number.
fn icon_size(percent: i32) -> f32 {
    (percent * 44 / 100 / 2 * 2) as f32
}
/// The nine buttons with their gaps, the separators and the button of the assembly view beside the tools.
fn bar_width(size: f32, tools: usize) -> f32 {
    68. + 11. * size + tools as f32 * (size + 4.)
}
/// `GLCanvas3D::_check_and_update_toolbar_icon_scale`: the percentage that fits the canvas. It only changes by more than
/// five.
fn toolbar_scale(mut percent: i32, canvas: f32, tools: usize) -> i32 {
    let count = (12 + tools) as f32;
    for _ in 0..4 {
        let size = icon_size(percent);
        let rest = bar_width(size, tools) + 2. * (8. + size / 2.) - size * count;
        let fit = (canvas - rest) / (count * 40.);
        let fit = if fit > 0. { fit } else { 1. };
        if (fit - percent as f32 * 0.011).abs() <= 0.05 {
            break;
        }
        percent = ((fit / 0.011).round() as i32).clamp(1, 100);
    }
    percent
}
#[test]
fn toolbar_grows_with_the_canvas() {
    // The K1C in a window of 1200 px, with and without the sidebar.
    assert_eq!((toolbar_scale(100, 725., 13), icon_size(54), bar_width(22., 13)), (54, 22., 648.));
    assert_eq!((toolbar_scale(54, 1200., 13), icon_size(97)), (97, 42.));
    // Small changes leave the icons as they are.
    assert_eq!(toolbar_scale(54, 760., 13), 54);
}

/// A line between two groups: `seperator.svg`, of which the next group covers half.
fn gap(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8. + size / 2., size + 8.), Sense::hover());
    let line = Stroke::new(1., Look::of(ui).track);
    let (x, y) = (rect.left() + 6. + size * 0.2375, rect.top() + 4.);
    ui.painter().vline(x, y + size * 0.1..=y + size * 0.875, line);
}
pub(crate) fn inside(quad: &[Pos2; 4], p: Pos2) -> bool {
    let sides = (0..4).map(|i| {
        let (a, b) = (quad[i], quad[(i + 1) % 4]);
        (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
    });
    let (mut plus, mut minus) = (false, false);
    for s in sides {
        plus |= s > 0.;
        minus |= s < 0.;
    }
    plus != minus
}
/// A picture on a plane in the scene. The corners start at its upper left.
fn plane_image(ui: &Ui, image: &Image<'_>, corners: [Pos2; 4]) {
    let side = corners[0].distance(corners[1]).max(corners[1].distance(corners[2])).clamp(8., 256.);
    // Few sizes, as each is a texture of its own
    let side = (side / 16.).ceil() * 16.;
    let image = image.clone().fit_to_exact_size(Vec2::splat(side));
    let Ok(load::TexturePoll::Ready { texture }) = image.load_for_size(ui.ctx(), Vec2::splat(side)) else { return };
    let mut mesh = Mesh::with_texture(texture.id);
    for (pos, uv) in corners.into_iter().zip([pos2(0., 0.), pos2(1., 0.), pos2(1., 1.), pos2(0., 1.)]) {
        mesh.vertices.push(epaint::Vertex { pos, uv, color: Color32::WHITE });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}
/// Text on a plane in the scene: its glyphs moved by a function.
pub(crate) fn plane_text(ui: &Ui, text: &Galley, place: impl Fn(Vec2) -> Pos2) {
    let [w, h] = ui.fonts(|f| f.font_image_size());
    for row in &text.rows {
        let mut mesh = row.visuals.mesh.clone();
        for v in &mut mesh.vertices {
            v.pos = place(v.pos.to_vec2() + row.pos.to_vec2());
            v.uv = pos2(v.uv.x / w as f32, v.uv.y / h as f32);
        }
        ui.painter().add(mesh);
    }
}

/// `icon_scale_factor`: LOGICAL_PART_PLATE_GAP is a fifth.
fn icon_factor(wide: f64, deep: f64) -> f64 {
    (deep / 200.).min(wide * 0.2 / 22.)
}
/// The number of a plate stands at its lower right corner.
fn plate_number(ui: &Ui, index: usize, low: f64, right: f64, factor: f64, project: &dyn Fn(f64, f64) -> Pos2) {
    let text = ui.painter().layout_no_wrap(format!("{:02}", index + 1), look::bold(ui, 40.), NAME);
    let ink = text.mesh_bounds;
    let tall = 14. * factor;
    let scale = 0.8 * tall / f64::from(ink.width());
    let left = right + 4. * factor;
    let base = low + factor + (tall - f64::from(ink.height()) * scale) / 2.;
    plane_text(ui, &text, |v| {
        project(left + f64::from(v.x - ink.left()) * scale, base + f64::from(ink.bottom() - v.y) * scale)
    });
}
/// `PartPlate::render_only_numbers` for the plate of the preview.
pub(crate) fn preview_number(ui: &Ui, scene: &scene::Scene, m: Mat4, rect: Rect) {
    let b = scene.plates.plates[scene.current].get_build_volume(false);
    let project = |x: f64, y: f64| {
        let q = m.project_point3(Vec3::new(x as f32, y as f32, 0.));
        rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
    };
    let factor = icon_factor(b.max[0] - b.min[0], b.max[1] - b.min[1]);
    plate_number(ui, scene.current, b.min[1], b.max[0], factor, &project);
}

/// `GLCanvas3D::Tooltip`: below the pointer once it has rested for half a second.
pub(crate) fn canvas_tip(r: &Response, text: &str) {
    let over = r.contains_pointer() || r.dragged();
    let at = r.ctx.pointer_hover_pos().filter(|_| over);
    let id = Id::new("canvas tip");
    let now = r.ctx.input(|i| i.time);
    let Some(at) = at else {
        // The next tool under the pointer starts to wait again only after a gap.
        return;
    };
    let frame = r.ctx.cumulative_pass_nr();
    let (since, last): (f64, u64) = r.ctx.data(|d| d.get_temp(id)).unwrap_or((now, frame));
    let since = if last + 1 < frame { now } else { since };
    r.ctx.data_mut(|d| d.insert_temp(id, (since, frame)));
    if now - since < 0.5 {
        r.ctx.request_repaint_after_secs((0.5 - (now - since)) as f32);
        return;
    }
    let painter = r.ctx.layer_painter(LayerId::new(Order::Tooltip, id));
    let galley = painter.layout_no_wrap(text.into(), FontId::proportional(crate::panel::TEXT), Color32::WHITE);
    let size = galley.size() + vec2(16., 16.);
    let most = r.ctx.content_rect().max - size;
    let rect = Rect::from_min_size((at + vec2(0., 16.)).min(most), size);
    let line = Stroke::new(1., Color32::from_rgba_unmultiplied(110, 110, 128, 128));
    painter.rect(rect, 0., Color32::from_rgba_unmultiplied(26, 26, 26, 204), line, StrokeKind::Inside);
    painter.galley(rect.min + vec2(8., 8.), galley, Color32::WHITE);
}
