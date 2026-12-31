//! MixedFilamentDialog.cpp and the project-slot writes in Plater.cpp.
use crate::controls::Tip;
use crate::publish::{choices, ramp, rgb};
use eframe::egui::*;
use orca_config::{DynamicConfig, Value, mixer};
use orca_presets::{PresetBundle, Result};
use std::collections::BTreeMap;

pub const MAX_SLOTS: usize = 32;
const MIN_RATIO: i32 = 10;

pub const SLOT_KEYS: &[&str] = &[
    "filament_colour",
    "filament_colour_type",
    "filament_multi_colour",
    "filament_map",
    "filament_volume_map",
    "filament_nozzle_map",
    "filament_is_mixed",
    "filament_mixed_components",
    "filament_mixed_sublayer_ratios",
    "filament_mixed_gradient",
    "filament_mixed_gradient_range",
    "filament_mixed_gradient_curve",
    "filament_mixed_gradient_per_part",
];

pub fn text<'a>(c: &'a DynamicConfig, key: &str, slot: usize) -> &'a str {
    c.strings(key).and_then(|v| v.get(slot)).map_or("", String::as_str)
}
fn flag(c: &DynamicConfig, key: &str, slot: usize) -> bool {
    c.bools(key).and_then(|v| v.get(slot)).is_some_and(|&v| v != 0)
}
pub fn put_string(config: &mut DynamicConfig, key: &str, slot: usize, value: String) {
    let mut values = config.strings(key).unwrap_or_default().to_vec();
    values.resize_with(values.len().max(slot + 1), String::new);
    values[slot] = value;
    config.insert(key, Value::Strings(values));
}
pub fn put_flag(config: &mut DynamicConfig, key: &str, slot: usize, value: bool) {
    let mut values = config.bools(key).unwrap_or_default().to_vec();
    values.resize(values.len().max(slot + 1), 0);
    values[slot] = u8::from(value);
    config.insert(key, Value::Bools(values));
}

pub struct Material<'a> {
    pub id: u32,
    pub name: &'a str,
    pub color: &'a str,
    pub kind: &'a str,
}
pub fn materials(b: &PresetBundle) -> Vec<Material<'_>> {
    b.filament_names
        .iter()
        .enumerate()
        .filter(|(i, _)| !b.is_mixed_filament(*i))
        .map(|(i, name)| {
            let preset = b.filaments.edited.as_ref().filter(|p| p.name == *name).or_else(|| b.filaments.find(name));
            let kind = preset
                .and_then(|p| p.config.strings("filament_type"))
                .and_then(|v| v.first())
                .filter(|v| !v.is_empty())
                .map_or("PLA", String::as_str);
            Material { id: i as u32 + 1, name, color: choices::color(&b.project_config, i), kind }
        })
        .collect()
}

pub struct Mixed {
    pub slot: Option<usize>,
    pub components: Vec<u32>,
    pub ratios: Vec<i32>,
    gradient: bool,
    reverse: bool,
    per_part: bool,
    curve: Vec<mixer::GradientAnchor>,
}

impl Mixed {
    pub fn new(slot: Option<usize>, b: &PresetBundle) -> Self {
        let c = &b.project_config;
        let ids = materials(b);
        let fallback = || vec![ids.first().map_or(0, |m| m.id), ids.get(1).map_or(0, |m| m.id)];
        let mut draft = Self::from_components(fallback(), vec![50, 50]);
        if let Some(i) = slot {
            draft.slot = slot;
            let components = choices::components(c, i);
            if components.len() >= 2 {
                let mut ratios: Vec<_> = text(c, "filament_mixed_sublayer_ratios", i)
                    .split(',')
                    .filter_map(|v| v.trim().parse::<f32>().ok())
                    .filter(|v| v.is_finite() && (0. ..=1.).contains(v))
                    .map(|v| (v * 100. + 0.5) as i32)
                    .collect();
                let count = components.len();
                if count != ratios.len() {
                    ratios = vec![100 / count as i32; count];
                    ratios[0] += 100 % count as i32;
                }
                draft.ratios = ratios;
                draft.components = components;
            }
            draft.gradient = choices::is_gradient(c, i);
            draft.reverse = mixer::scan_gradient_range(text(c, "filament_mixed_gradient_range", i))
                .is_some_and(|[start, end]| start <= end);
            draft.per_part = draft.gradient && flag(c, "filament_mixed_gradient_per_part", i);
            if draft.gradient {
                draft.curve = mixer::parse_gradient_curve(text(c, "filament_mixed_gradient_curve", i));
            }
        }
        draft
    }

    pub fn from_components(components: Vec<u32>, ratios: Vec<i32>) -> Self {
        Self { slot: None, components, ratios, gradient: false, reverse: false, per_part: false, curve: Vec::new() }
    }

    fn warning(&self, materials: &[Material<'_>], cat: Option<&orca_i18n::Language>) -> Option<String> {
        let tr = |s: &'static str| cat.map_or(s, |cat| cat.tr(s));
        let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut unselected = false;
        for id in &self.components {
            if let Some(m) = materials.iter().find(|m| m.id == *id) {
                groups.entry(m.kind).or_default().push(id.to_string());
            } else {
                unselected = true;
            }
        }
        if groups.len() > 1 {
            let slots = groups
                .iter()
                .map(|(kind, slots)| tr("Slot %s (%s)").replacen("%s", &slots.join(", "), 1).replacen("%s", kind, 1))
                .collect::<Vec<_>>()
                .join("; ");
            return Some(
                tr("Different filament types cannot be mixed: %s. Please select the same filament type.")
                    .replace("%s", &slots),
            );
        }
        unselected.then(|| tr("Please select a filament for all components").into())
    }

    fn set_ratio(&mut self, i: usize, value: i32) {
        let n = self.ratios.len();
        let value = value.clamp(MIN_RATIO, 100 - (n as i32 - 1) * MIN_RATIO);
        self.ratios[i] = value;
        let remaining = 100 - value;
        let others: Vec<_> = (0..n).filter(|&j| j != i).collect();
        let sum = others.iter().map(|&j| self.ratios[j]).sum::<i32>();
        if sum == 0 {
            let each = remaining / others.len() as i32;
            for &j in &others {
                self.ratios[j] = each;
            }
            self.ratios[*others.last().unwrap()] += remaining - each * others.len() as i32;
        } else {
            for &j in &others {
                self.ratios[j] =
                    ((f64::from(remaining) * f64::from(self.ratios[j]) / f64::from(sum)).round() as i32).max(MIN_RATIO);
            }
            let mut total: i32 = self.ratios.iter().sum();
            while total != 100 {
                let Some(j) = others
                    .iter()
                    .copied()
                    .filter(|&j| total < 100 || self.ratios[j] > MIN_RATIO)
                    .max_by_key(|&j| (self.ratios[j], std::cmp::Reverse(j)))
                else {
                    break;
                };
                let change = (100 - total).signum();
                self.ratios[j] += change;
                total += change;
            }
        }
    }

    fn range(&self) -> [f64; 2] {
        if self.reverse { [0.1, 0.9] } else { [0.9, 0.1] }
    }

    fn linear(&self) -> Vec<mixer::GradientAnchor> {
        let [start, end] = self.range();
        mixer::parse_gradient_curve(&format!("0,{start}|1,{end}"))
    }

    fn curve_text(&self) -> String {
        let default = self.linear();
        if self.components.len() != 2
            || self.curve.is_empty()
            || (self.curve.len() == 2
                && self.curve.iter().zip(default).all(|(a, b)| {
                    (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4 && !a.m_in.is_finite() && !a.m_out.is_finite()
                }))
        {
            String::new()
        } else {
            mixer::serialize_gradient_curve(&self.curve)
        }
    }

    fn write(&self, c: &mut DynamicConfig, slot: usize) {
        let colors: Vec<_> =
            self.components.iter().map(|&id| choices::color(c, id.wrapping_sub(1) as usize).into()).collect();
        let blend = mixer::blend_color_multi(&colors, &self.ratios);
        let [start, end] = self.range();
        let range =
            if self.gradient && self.components.len() == 2 { format!("{start:.4},{end:.4}") } else { String::new() };
        for (key, value) in [
            ("filament_colour", blend.clone()),
            ("filament_multi_colour", blend),
            ("filament_mixed_components", mixer::format_mixed_components(&self.components)),
            ("filament_mixed_sublayer_ratios", mixer::format_mixed_ratios(&self.ratios)),
            ("filament_mixed_gradient_range", range),
            ("filament_mixed_gradient_curve", self.curve_text()),
        ] {
            put_string(c, key, slot, value);
        }
        if self.slot.is_none() {
            put_string(c, "filament_colour_type", slot, "1".into());
        }
        put_flag(c, "filament_is_mixed", slot, true);
        put_flag(c, "filament_mixed_gradient", slot, self.gradient);
        put_flag(c, "filament_mixed_gradient_per_part", slot, self.gradient && self.per_part);
    }

    pub fn save(&self, b: &mut PresetBundle) -> Result<()> {
        let available = materials(b);
        if let Some(warning) = self.warning(&available, None) {
            return Err(warning.into());
        }
        let slot = if let Some(slot) = self.slot {
            if !b.is_mixed_filament(slot) || slot >= b.filament_names.len() {
                return Err("The mixed filament no longer exists".into());
            }
            slot
        } else {
            if available.len() < 2 || b.filament_names.len() >= MAX_SLOTS {
                return Err("There is no available mixed filament slot".into());
            }
            let first = b.filament_names[self.components[0] as usize - 1].clone();
            let slot = b.filament_names.len();
            crate::filaments::resize(b, true)?;
            b.filament_names[slot] = first;
            slot
        };
        self.write(&mut b.project_config, slot);
        Ok(())
    }

    pub(super) fn width(&self) -> f32 {
        if self.gradient && self.components.len() == 2 { 470. } else { 439. }
    }

    pub fn show(&mut self, ui: &mut Ui, b: &PresetBundle, cat: &orca_i18n::Language) -> Option<Action> {
        use crate::look::Look;
        use crate::mixed_sidebar::{Recipe, paint_ramp};
        let width = self.width() - 40.;
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(0., 0.);
        let look = Look::of(ui);
        let available = materials(b);
        let color = |id| available.iter().find(|m| m.id == id).map(|m| rgb(m.color));
        let mut preview = b.project_config.clone();
        let slot = b.filament_names.len();
        self.write(&mut preview, slot);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(129., 0.), Layout::top_down(Align::Center), |ui| {
                let (canvas, _) = ui.allocate_exact_size(Vec2::splat(129.), Sense::hover());
                let rect = Rect::from_center_size(canvas.center(), Vec2::splat(80.));
                if self.gradient && self.components.len() == 2 {
                    let colors = ramp(&preview, slot, 80);
                    paint_ramp(ui.painter(), rect, &colors);
                    ui.painter().rect_stroke(rect.expand(6.), 12., Stroke::new(6., look.panel), StrokeKind::Inside);
                } else {
                    ui.painter().rect_filled(rect, 6., rgb(choices::color(&preview, slot)));
                }
                ui.add_space(4.);
                ui.label(RichText::new(cat.tr("Effect Preview")).size(13.).color(look.soft));
            });
            ui.add_space(20.);
            ui.allocate_ui_with_layout(vec2(width - 149., 0.), Layout::top_down(Align::Min), |ui| {
                let (summary, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
                ui.painter().rect_filled(summary, 0., ui.visuals().faint_bg_color);
                let mut components: Vec<_> = self.components.iter().copied().zip(self.ratios.iter().copied()).collect();
                if self.gradient && self.reverse {
                    components.reverse();
                }
                let recipe = Recipe { components, gradient: self.gradient };
                recipe.paint(ui, summary.shrink2(vec2(9., 0.)), color);
                ui.add_space(6.);
                ui.label(RichText::new(cat.tr("Select Mixed Materials")).size(12.).color(look.soft));
                for i in 0..self.components.len() {
                    ui.add_space(8.);
                    ui.push_id(i, |ui| self.material_row(ui, &available, i, cat));
                }
                ui.add_space(9.);
                let unused = available.iter().find(|m| !self.components.contains(&m.id));
                let can_add = self.components.len() == 2 && unused.is_some();
                ui.horizontal(|ui| {
                    let more = self.components.len() > 2;
                    let full = ui.available_width();
                    let width = if more { (full - 6.) / 2. } else { full - 6. };
                    let tip = if more {
                        cat.tr("Maximum 3 materials for mixing")
                    } else {
                        cat.tr("Maximum number of components reached")
                    };
                    let add = ui
                        .add_enabled_ui(can_add, |ui| {
                            ui.add_sized(vec2(width, 24.), Button::new(cat.tr("+ Add Material")))
                        })
                        .inner;
                    if add.tip_disabled(tip).clicked()
                        && let Some(m) = unused
                    {
                        self.components.push(m.id);
                        self.ratios = vec![33, 33, 34];
                        self.gradient = false;
                        self.per_part = false;
                    }
                    if more {
                        ui.add_space(6.);
                        if ui
                            .add_sized(vec2(width, 24.), Button::new(cat.tr("- Delete Material")))
                            .tip(cat.tr("Remove the third material"))
                            .clicked()
                        {
                            self.components.truncate(2);
                            self.ratios = vec![50, 50];
                        }
                    }
                });
                ui.add_space(7.);
                if self.components.len() == 2 {
                    ui.horizontal(|ui| {
                        if check(ui, &mut self.gradient, cat.tr("Gradient Effect")) && !self.gradient {
                            self.per_part = false;
                        }
                        if self.gradient {
                            ui.add_space(8.);
                            self.direction(ui, color);
                        }
                    });
                    if self.gradient {
                        ui.add_space(6.);
                        let colors = [self.components[0], self.components[1]].map(|id| color(id).unwrap_or(look.soft));
                        self.gradient_editor(ui, colors, cat);
                        ui.add_space(10.);
                        ui.horizontal(|ui| check(ui, &mut self.per_part, cat.tr("Enable per-part gradient effect")));
                    }
                } else if self.components.len() == 3 {
                    ui.add_space(7.);
                    self.triangle_ratio(ui, color, cat);
                }
            });
        });
        ui.add_space(if self.gradient { 23. } else { 29. });
        Frame::new().inner_margin(Margin::symmetric(5, 0)).show(ui, |ui| {
            if !self.gradient && self.components.len() == 2 {
                self.ratio_bar(ui, color, cat);
                ui.add_space(27.);
            }
            self.recommendations(ui, &available, cat);
            if let Some(warning) =
                self.warning(&available, Some(cat)).filter(|_| self.components.iter().all(|&id| color(id).is_some()))
            {
                ui.add_space(12.);
                Frame::new().stroke(Stroke::new(1., ui.visuals().error_fg_color)).inner_margin(8.).show(ui, |ui| {
                    ui.colored_label(ui.visuals().error_fg_color, warning);
                });
            }
        });
        ui.add_space(10.);
        let warning = self.warning(&available, Some(cat));
        let result = crate::release_dialogs::dialog_buttons(
            ui,
            &[(cat.tr("Cancel"), true), (cat.tr("OK"), warning.is_none())],
            1,
        );
        match result {
            Some(0) => Some(Action::Cancel),
            Some(1) => Some(Action::Save),
            _ => None,
        }
    }

    fn material_row(&mut self, ui: &mut Ui, available: &[Material<'_>], i: usize, cat: &orca_i18n::Language) {
        use crate::look::{self, Look};
        use crate::mixed_sidebar::number_chip;
        use crate::publish::rgb;
        ui.horizontal(|ui| {
            let title = cat.tr("Filament %d").replace("%d", &(i + 1).to_string());
            ui.add_sized(vec2(67., 27.), Label::new(RichText::new(title).size(12.)).halign(Align::Min));
            let id = self.components[i];
            let current = available.iter().find(|m| m.id == id);
            let name = current.map_or(cat.tr("-- Select --"), |m| m.name);
            let width = ui.available_width();
            let r = look::choice(ui, vec2(width, 27.), 0, "", None);
            let mut origin = r.rect.left() + 33.;
            if let Some(m) = current {
                let rect = Rect::from_min_size(pos2(origin, r.rect.center().y - 10.), Vec2::splat(20.));
                number_chip(ui, rect, Some(rgb(m.color)), m.id);
                origin += 26.;
            }
            let mut job = eframe::egui::text::LayoutJob::simple_singleline(
                name.into(),
                FontId::proportional(14.),
                Look::of(ui).text,
            );
            job.wrap.max_width = (r.rect.right() - origin - 5.).max(1.);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let text = ui.painter().layout_job(job);
            ui.painter().galley(pos2(origin, r.rect.center().y - text.size().y / 2.), text, Look::of(ui).text);
            crate::controls::list(&r.tip(name), |ui| {
                for m in available
                    .iter()
                    .filter(|m| !self.components.iter().enumerate().any(|(j, id)| j != i && *id == m.id))
                    .collect::<Vec<_>>()
                {
                    let mismatch = available
                        .iter()
                        .any(|other| other.id != id && self.components.contains(&other.id) && m.kind != other.kind);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
                        number_chip(ui, rect, Some(rgb(m.color)), m.id);
                        let label = RichText::new(m.name);
                        let label = if mismatch { label.color(Look::of(ui).home_disabled()) } else { label };
                        if crate::controls::row(ui, id == m.id, label).clicked() {
                            self.components[i] = m.id;
                            ui.close();
                        }
                    });
                }
            });
        });
    }

    fn direction(&mut self, ui: &mut Ui, color: impl Fn(u32) -> Option<Color32> + Copy) {
        use crate::look;
        use crate::mixed_sidebar::Recipe;
        let paint = |ui: &Ui, rect: Rect, reverse: bool| {
            let mut components = vec![(self.components[0], 0), (self.components[1], 0)];
            if reverse {
                components.reverse();
            }
            Recipe { components, gradient: true }.paint(ui, rect, color);
        };
        let r = look::choice(ui, vec2(ui.available_width().min(152.), 27.), 0, "", None);
        let summary = Rect::from_min_max(r.rect.min + vec2(34., 0.), r.rect.max);
        paint(ui, summary, self.reverse);
        let mut next = self.reverse;
        crate::controls::list(&r, |ui| {
            for reverse in [false, true] {
                let (rect, r) = ui.allocate_exact_size(vec2(134., 24.), Sense::click());
                paint(ui, rect, reverse);
                if r.clicked() {
                    next = reverse;
                    ui.close();
                }
            }
        });
        if next != self.reverse {
            self.reverse = next;
            for point in &mut self.curve {
                point.y = 1. - point.y;
                point.m_in = -point.m_in;
                point.m_out = -point.m_out;
            }
        }
    }

    fn ratio_bar(&mut self, ui: &mut Ui, color: impl Fn(u32) -> Option<Color32>, cat: &orca_i18n::Language) {
        let look = crate::look::Look::of(ui);
        ui.label(RichText::new(cat.tr("Ratio")).size(12.).color(look.soft));
        ui.add_space(3.);
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::click_and_drag());
        let colors = [self.components[0], self.components[1]].map(|id| color(id).unwrap_or(look.soft));
        let [a, b] = colors.map(|c| [c.r(), c.g(), c.b()]);
        for i in 0..=100 {
            let t = i as f32 / 101.;
            let x = r.left() + t * r.width();
            let strip = Rect::from_min_size(pos2(x, r.top()), vec2(r.width() / 101., r.height()));
            let [r, g, b] = mixer::filament_mixer_lerp(a, b, i as f32 / 100.);
            ui.painter().rect_filled(strip, 0., Color32::from_rgb(r, g, b));
        }
        for f in [0.1, 0.9] {
            let x = r.left() + f * r.width();
            for y in (0..27).step_by(2) {
                ui.painter().vline(
                    x,
                    r.top() + y as f32..=r.top() + y as f32 + 1.,
                    Stroke::new(1., Color32::from_white_alpha(160)),
                );
            }
        }
        let split = r.left() + self.ratios[0] as f32 / 100. * r.width();
        ui.painter().vline(split, r.y_range(), Stroke::new(2., Color32::WHITE));
        let response = response.on_hover_cursor(CursorIcon::ResizeHorizontal);
        if let Some(pos) = response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged()) {
            self.set_ratio(0, (100. * (pos.x - r.left()) / r.width()).round() as i32);
        }
        ui.horizontal(|ui| {
            self.ratio_value(ui, 0, cat);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.ratio_value(ui, 1, cat));
        });
    }

    fn ratio_value(&mut self, ui: &mut Ui, i: usize, cat: &orca_i18n::Language) {
        let mut ratio = self.ratios[i];
        let response = ui
            .scope(|ui| {
                let style = ui.style_mut();
                style.spacing.interact_size = vec2(0., 19.);
                style.text_styles.insert(TextStyle::Button, FontId::proportional(10.));
                style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
                ui.add(DragValue::new(&mut ratio).suffix("%").range(10..=90).speed(0.2))
            })
            .inner;
        if response.tip(cat.tr("Click to edit ratio")).changed() {
            self.set_ratio(i, ratio);
        }
    }

    fn triangle_ratio(&mut self, ui: &mut Ui, color: impl Fn(u32) -> Option<Color32>, cat: &orca_i18n::Language) {
        use eframe::egui::epaint::{Mesh, Vertex, WHITE_UV};
        let look = crate::look::Look::of(ui);
        ui.label(RichText::new(cat.tr("Ratio")).size(12.).color(look.soft));
        let (r, response) = ui.allocate_exact_size(vec2(160., 135.), Sense::click_and_drag());
        let top = r.center_top() + vec2(0., 5.);
        let left = r.left_bottom() + vec2(10., -5.);
        let right = r.right_bottom() + vec2(-10., -5.);
        let vertices = [top, left, right];
        let colors = std::array::from_fn::<_, 3, _>(|i| color(self.components[i]).unwrap_or(look.soft));
        ui.painter().add(Shape::mesh(Mesh {
            indices: vec![0, 1, 2],
            vertices: vertices
                .into_iter()
                .zip(colors)
                .map(|(pos, color)| Vertex { pos, uv: WHITE_UV, color })
                .collect(),
            ..Default::default()
        }));
        if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked() || response.dragged()) {
            self.ratios = shares(vertices, at).to_vec();
        }
        let pos = vertices.iter().zip(&self.ratios).fold(Vec2::ZERO, |p, (v, &r)| p + v.to_vec2() * (r as f32 / 100.));
        ui.painter().circle_stroke(pos.to_pos2(), 5., Stroke::new(2., Color32::WHITE));
        ui.horizontal(|ui| {
            for i in 0..3 {
                self.ratio_value(ui, i, cat);
            }
        });
    }

    fn recommendations(&mut self, ui: &mut Ui, available: &[Material<'_>], cat: &orca_i18n::Language) {
        let look = crate::look::Look::of(ui);
        let mut groups: BTreeMap<&str, Vec<&Material<'_>>> = BTreeMap::new();
        for m in available.iter().filter(|m| !m.kind.ends_with("-S")) {
            groups.entry(m.kind).or_default().push(m);
        }
        let mut recommendations = Vec::new();
        let triple = self.components.len() == 3;
        'groups: for group in groups.values() {
            for (i, &a) in group.iter().enumerate() {
                for (j, &b) in group.iter().enumerate().skip(i + 1) {
                    if triple {
                        for &c in &group[j + 1..] {
                            for items in [[b, c, a], [c, a, b], [a, b, c]] {
                                recommendations.push(Vec::from(items));
                                if recommendations.len() == 100 {
                                    break 'groups;
                                }
                            }
                        }
                    } else {
                        recommendations.push(vec![a, b]);
                        if recommendations.len() == 100 {
                            break 'groups;
                        }
                    }
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(cat.tr("Mixing Recommendations")).size(10.).color(look.home_disabled()));
            ui.add_space(5.);
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
            ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1., look.line));
        });
        ui.add_space(8.);
        let max_height = if self.gradient {
            149.
        } else if triple {
            188.
        } else {
            156.
        };
        Frame::new().fill(ui.visuals().faint_bg_color).inner_margin(8.).show(ui, |ui| {
            ScrollArea::vertical().max_height(max_height - 16.).show(ui, |ui| {
                ui.set_min_size(vec2(ui.available_width(), max_height - 16.));
                ui.spacing_mut().item_spacing = Vec2::splat(6.);
                ui.horizontal_wrapped(|ui| {
                    for items in recommendations {
                        let ratios = if triple { vec![25, 25, 50] } else { vec![50, 50] };
                        let colors = items.iter().map(|m| m.color.into()).collect::<Vec<_>>();
                        let result = mixer::blend_color_multi(&colors, &ratios);
                        let tip = items.iter().map(|m| m.name).collect::<Vec<_>>().join(" + ");
                        let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.), Sense::click());
                        ui.painter().rect_filled(rect, 0., rgb(&result));
                        if r.on_hover_cursor(CursorIcon::PointingHand).tip(tip).clicked() {
                            self.components = items.iter().map(|m| m.id).collect();
                            self.ratios = ratios;
                        }
                    }
                });
            });
        });
    }

    fn gradient_editor(&mut self, ui: &mut Ui, colors: [Color32; 2], cat: &orca_i18n::Language) {
        if self.curve.is_empty() {
            self.curve = self.linear();
        }
        let look = crate::look::Look::of(ui);
        let (canvas, response) = ui.allocate_exact_size(vec2(ui.available_width(), 199.), Sense::click_and_drag());
        let rect = Rect::from_min_size(canvas.min + vec2(9., 35.), Vec2::splat(138.));
        let p = ui.painter();
        for i in 0..=10 {
            let f = i as f32 / 10.;
            p.vline(rect.left() + f * rect.width(), rect.y_range(), Stroke::new(1., look.line));
            p.hline(rect.x_range(), rect.top() + f * rect.height(), Stroke::new(1., look.line));
        }
        let origin = rect.left_bottom();
        let top = origin + vec2(0., -169.);
        let right = origin + vec2(159., 0.);
        let axis = Stroke::new(1.5, look.soft);
        p.line_segment([origin, top + vec2(0., 10.)], axis);
        p.line_segment([origin, right - vec2(10., 0.)], axis);
        p.add(Shape::convex_polygon(vec![top, top + vec2(6., 11.), top + vec2(-6., 11.)], look.soft, Stroke::NONE));
        p.add(Shape::convex_polygon(
            vec![right, right + vec2(-11., 6.), right + vec2(-11., -6.)],
            look.soft,
            Stroke::NONE,
        ));
        let font = FontId::proportional(13.);
        p.text(
            rect.left_top() + vec2(9., -21.),
            Align2::LEFT_CENTER,
            cat.tr("Material Ratio"),
            font.clone(),
            look.soft,
        );
        p.text(
            rect.right_bottom() + vec2(23., 0.),
            Align2::LEFT_CENTER,
            cat.tr("Model Height"),
            font.clone(),
            look.soft,
        );
        p.text(rect.left_top() + vec2(9., -5.), Align2::LEFT_CENTER, "100%", crate::look::bold(ui, 13.), look.text);
        p.text(rect.right_bottom() + vec2(0., 9.), Align2::RIGHT_CENTER, "100%", crate::look::bold(ui, 13.), look.text);
        let flip = |index: usize, y| if index == 0 { y } else { 1. - y };
        let to_screen =
            |x: f64, y: f64| pos2(rect.left() + rect.width() * x as f32, rect.bottom() - rect.height() * y as f32);
        let selected_key = response.id.with("curve");
        let drag_key = response.id.with("anchor");
        let mut selected = response.ctx.data_mut(|d| d.get_temp::<usize>(selected_key)).unwrap_or(0);
        let mut active = response.ctx.data_mut(|d| d.get_temp::<usize>(drag_key));
        if let Some(pos) = response.interact_pointer_pos() {
            let x = f64::from((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
            let y = f64::from((rect.bottom() - pos.y) / rect.height());
            let curve_y = mixer::sample_gradient_curve(&self.curve, x);
            let hit = self.curve.iter().position(|p| to_screen(p.x, flip(selected, p.y)).distance(pos) <= 6.);
            let curve_hit = (0..2)
                .filter(|&i| (to_screen(x, flip(i, curve_y)).y - pos.y).abs() <= 5.)
                .min_by_key(|&i| i != selected);
            if response.secondary_clicked() {
                if let Some(i) = hit.filter(|&i| i > 0 && i + 1 < self.curve.len()) {
                    self.curve.remove(i);
                } else if let Some(i) = curve_hit {
                    selected = i;
                }
            }
            if response.clicked() || response.drag_started_by(PointerButton::Primary) {
                let start = pos - response.drag_delta();
                let at = f64::from((start.x - rect.left()) / rect.width()).clamp(0., 1.);
                let y_start = mixer::sample_gradient_curve(&self.curve, at);
                let start_hit =
                    self.curve.iter().position(|p| to_screen(p.x, flip(selected, p.y)).distance(start) <= 6.);
                if let Some(i) = start_hit {
                    self.curve[i].m_in = f64::NAN;
                    self.curve[i].m_out = f64::NAN;
                    active = Some(i);
                } else if (to_screen(at, flip(selected, y_start)).y - start.y).abs() <= 5. {
                    let i = self.curve.partition_point(|p| p.x < at);
                    if i > 0 && i < self.curve.len() && at - self.curve[i - 1].x > 1e-4 && self.curve[i].x - at > 1e-4 {
                        self.curve
                            .insert(i, mixer::GradientAnchor { x: at, y: y_start, m_in: f64::NAN, m_out: f64::NAN });
                        active = Some(i);
                    }
                } else if (to_screen(at, flip(1 - selected, y_start)).y - start.y).abs() <= 5. {
                    selected = 1 - selected;
                }
            }
            if response.dragged_by(PointerButton::Primary)
                && let Some(i) = active.filter(|&i| i < self.curve.len())
            {
                if i > 0 && i + 1 < self.curve.len() {
                    let lo = self.curve[i - 1].x + 1e-4;
                    let hi = self.curve[i + 1].x - 1e-4;
                    if lo <= hi {
                        self.curve[i].x = x.clamp(lo, hi);
                    }
                }
                self.curve[i].y = flip(selected, y).clamp(0.1, 0.9);
            }
        }
        response.ctx.data_mut(|d| {
            d.insert_temp(selected_key, selected);
            d.remove::<usize>(drag_key);
            if let Some(i) = active.filter(|_| response.dragged_by(PointerButton::Primary)) {
                d.insert_temp(drag_key, i);
            }
        });
        for i in [1 - selected, selected] {
            let samples = (0..=138).map(|step| {
                let x = f64::from(step) / 138.;
                to_screen(x, flip(i, mixer::sample_gradient_curve(&self.curve, x)))
            });
            p.add(Shape::line(samples.collect(), Stroke::new(if i == selected { 4. } else { 2. }, colors[i])));
        }
        for point in &self.curve {
            let pos = to_screen(point.x, flip(selected, point.y));
            p.circle(pos, 4., look.panel, Stroke::new(1., look.soft));
        }
    }
}

fn check(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let toggle = crate::look::check(ui, on);
    ui.add_space(8.);
    if ui.add(Label::new(RichText::new(label).size(13.)).sense(Sense::click())).clicked() {
        *on = !*on;
        true
    } else {
        toggle.changed()
    }
}

/// The percentages at a point of the triangle, with at least a tenth of each material.
fn shares([top, left, right]: [Pos2; 3], at: Pos2) -> [i32; 3] {
    let a = ((left.y - at.y) / (left.y - top.y)).clamp(0.1, 0.8);
    // With the largest `a` the rest is a tenth less a rounding error.
    let c = ((at.x - left.x - a * (top.x - left.x)) / (right.x - left.x)).clamp(0.1, (0.9 - a).max(0.1));
    let [a, c] = [a, c].map(|share| (share * 100.).round() as i32);
    [a, 100 - a - c, c]
}

pub enum Action {
    Save,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_gradient_with_reference_defaults_and_custom_points() {
        let mut c = DynamicConfig::default();
        c.insert("filament_colour", Value::Strings(vec!["#FF0000".into(), "#0000FF".into()]));
        let mut mix = Mixed::from_components(vec![1, 2], vec![50, 50]);
        mix.gradient = true;
        mix.per_part = true;
        mix.curve = mix.linear();
        mix.write(&mut c, 2);
        assert_eq!(text(&c, "filament_mixed_components", 2), "1,2");
        assert_eq!(text(&c, "filament_mixed_sublayer_ratios", 2), "0.5000,0.5000");
        assert_eq!(text(&c, "filament_mixed_gradient_range", 2), "0.9000,0.1000");
        assert_eq!(text(&c, "filament_mixed_gradient_curve", 2), "");
        assert!(flag(&c, "filament_mixed_gradient_per_part", 2));
        mix.curve[0].y = 0.7;
        mix.write(&mut c, 2);
        assert_eq!(text(&c, "filament_mixed_gradient_curve", 2), "0.0000,0.7000|1.0000,0.1000");
    }

    #[test]
    fn every_point_of_the_triangle_has_shares() {
        let corners = [pos2(80., 5.), pos2(10., 130.), pos2(150., 130.)];
        assert_eq!(corners.map(|at| shares(corners, at)), [[80, 10, 10], [10, 80, 10], [10, 10, 80]]);
        for i in 0..80 {
            for j in 0..68 {
                let [a, b, c] = shares(corners, pos2(i as f32 * 2., j as f32 * 2.));
                assert!(a >= 10 && b >= 10 && c >= 10 && a + b + c == 100, "{i} {j}: {a} {b} {c}");
            }
        }
    }

    #[test]
    fn ratios_rebalance_with_minimum_and_reference_tie_order() {
        let mut mix = Mixed::from_components(vec![1, 2, 3], vec![33, 33, 34]);
        mix.set_ratio(2, 25);
        assert_eq!(mix.ratios, [37, 38, 25]);
        mix.set_ratio(0, 100);
        assert_eq!(mix.ratios, [80, 10, 10]);
    }
}
