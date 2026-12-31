//! The mixed filament section of the Prepare sidebar (Plater.cpp).
use crate::controls::Tip;
use crate::look::{self, Look};
use crate::mixed_dialog::{MAX_SLOTS, Mixed, materials, text};
use crate::publish::{choices, ramp, rgb};
use crate::{App, chooser};
use eframe::egui::*;
use orca_config::{DynamicConfig, mixer};
use orca_presets::PresetBundle;

#[derive(Debug, PartialEq)]
enum Section {
    Hidden,
    Add,
    List { can_add: bool },
}

fn section(physical: usize, mixed: usize) -> Section {
    let can_add = physical + mixed < MAX_SLOTS;
    match (physical >= 2, mixed != 0, can_add) {
        (true, true, _) => Section::List { can_add },
        (true, false, true) => Section::Add,
        _ => Section::Hidden,
    }
}

pub(super) struct Recipe {
    pub components: Vec<(u32, i32)>,
    pub gradient: bool,
}

impl Recipe {
    pub(super) fn read(c: &DynamicConfig, slot: usize) -> Self {
        let [components, ratios] =
            ["filament_mixed_components", "filament_mixed_sublayer_ratios"].map(|key| text(c, key, slot));
        let ids = mixer::parse_mixed_components(components);
        let mut ratios: Vec<_> =
            ratios.split(',').filter_map(|v| v.trim().parse::<f32>().ok()).map(|v| (v * 100. + 0.5) as i32).collect();
        if !ids.is_empty() && ids.len() != ratios.len() {
            let n = ids.len() as i32;
            ratios = vec![100 / n; n as usize];
            ratios[0] += 100 % n;
        }
        let gradient = choices::is_gradient(c, slot);
        let reverse =
            mixer::scan_gradient_range(text(c, "filament_mixed_gradient_range", slot)).is_some_and(|[a, b]| a <= b);
        let mut components: Vec<_> = ids.into_iter().zip(ratios).collect();
        if gradient && reverse && components.len() == 2 {
            components.reverse();
        }
        Self { components, gradient }
    }

    fn separator(&self) -> &str {
        if self.gradient { "→" } else { "+" }
    }

    fn tooltip(&self) -> String {
        self.components
            .iter()
            .map(|(id, ratio)| format!("{id} ({ratio}%)"))
            .collect::<Vec<_>>()
            .join(&format!(" {} ", self.separator()))
    }
}

fn ink(color: Color32) -> Color32 {
    let linear = Rgba::from(color);
    if 0.2126 * linear.r() + 0.7152 * linear.g() + 0.0722 * linear.b() > 0.5 {
        Color32::from_rgb(50, 58, 61)
    } else {
        Color32::WHITE
    }
}

pub(super) fn number_chip(ui: &Ui, rect: Rect, color: Option<Color32>, id: u32) {
    let look = Look::of(ui);
    let (fill, stroke, label, ink) = if let Some(color) = color {
        let [r, g, b, _] = color.to_array();
        let stroke = if ui.visuals().dark_mode && r.max(g).max(b) < 45 {
            Stroke::new(1., Color32::from_gray(207))
        } else if !ui.visuals().dark_mode && r.min(g).min(b) > 224 {
            Stroke::new(1., Color32::from_rgb(130, 130, 128))
        } else {
            Stroke::NONE
        };
        (color, stroke, id.to_string(), ink(color))
    } else {
        (look.panel, Stroke::new(1., look.home_disabled()), "—".into(), look.home_disabled())
    };
    ui.painter().rect(rect, 0., fill, stroke, StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(14.), ink);
}

pub(super) fn paint_ramp(painter: &Painter, rect: Rect, colors: &[Color32]) {
    let step = rect.height() / colors.len() as f32;
    for (i, &color) in colors.iter().enumerate() {
        let bottom = rect.bottom() - i as f32 * step;
        let band = Rect::from_min_max(pos2(rect.left(), bottom - step), pos2(rect.right(), bottom));
        painter.rect_filled(band, 0., color);
    }
}

impl Recipe {
    pub(super) fn paint(&self, ui: &Ui, rect: Rect, mut color: impl FnMut(u32) -> Option<Color32>) {
        let p = ui.painter().with_clip_rect(rect);
        let font = FontId::proportional(13.);
        let ink = Look::of(ui).text;
        let mut left = rect.left() + 4.;
        let face = |label: &str| p.layout_no_wrap(label.into(), font.clone(), ink);
        let ellipsis = face("...");
        let right = rect.right() - 4. - ellipsis.size().x;
        let chip_size = 20.;
        for (i, &(id, ratio)) in self.components.iter().enumerate() {
            if i != 0 {
                let separator = face(self.separator());
                if left + separator.size().x + 6. + chip_size > right {
                    break;
                }
                let h = separator.size().y / 2.;
                let w = separator.size().x;
                p.galley(pos2(left + 3., rect.center().y - h), separator, ink);
                left += w + 6.;
            }
            if left + chip_size > right {
                break;
            }
            let chip = Rect::from_min_size(pos2(left, rect.center().y - chip_size / 2.), Vec2::splat(chip_size));
            number_chip(ui, chip, color(id), id);
            left += chip_size + 2.;
            if !self.gradient {
                let text = face(&format!("{ratio}%"));
                if left + text.size().x > right {
                    break;
                }
                let h = text.size().y / 2.;
                let w = text.size().x;
                p.galley(pos2(left + 2., rect.center().y - h), text, ink);
                left += w + 4.;
            }
            if i + 1 == self.components.len() {
                return;
            }
        }
        if !self.components.is_empty() {
            let h = ellipsis.size().y / 2.;
            p.galley(pos2(left, rect.center().y - h), ellipsis, ink);
        }
    }
}

enum Action {
    Add,
    Edit(usize),
    Delete(usize, Option<usize>),
    RemoveAll,
}

fn slots(b: &PresetBundle) -> Vec<usize> {
    (0..b.filament_names.len()).filter(|&slot| b.is_mixed_filament(slot)).collect()
}

impl App {
    pub(super) fn mixed_section(&mut self, ui: &mut Ui) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let mixed = slots(b);
        let mut action = None;
        match section(b.filament_names.len() - mixed.len(), mixed.len()) {
            Section::Hidden => return,
            Section::Add => {
                ui.add_space(6.);
                let title = self.cat.tr("Add Mixed Filament").to_owned();
                let width = ui.available_width() - 16.;
                let image = self.icon("add_filament");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.;
                    ui.add_space(8.);
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 23.), Sense::click());
                    let p = ui.painter();
                    let ink = Look::of(ui).pick(0x2E3436, 0xC1C1CC);
                    let text = p.layout_no_wrap(title.clone(), FontId::proportional(13.), ink);
                    let start = rect.center().x - (text.size().x + 20.) / 2.;
                    p.rect_filled(rect, 0., ui.visuals().faint_bg_color);
                    if let Some(image) = image {
                        image.paint_at(ui, Rect::from_min_size(pos2(start, rect.center().y - 8.), Vec2::splat(16.)));
                    }
                    let y = rect.center().y - text.size().y / 2.;
                    p.galley(pos2(start + 20., y), text, ink);
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &title));
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        action = Some(Action::Add);
                    }
                });
                ui.add_space(10.);
            }
            Section::List { can_add } => {
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    ui.add_space(8.);
                    let title = self.cat.tr("Mixed Filament");
                    ui.label(RichText::new(title).font(look::bold(ui, 14.)).color(Look::of(ui).home_label()));
                    let (line, _) =
                        ui.allocate_exact_size(vec2((ui.available_width() - 81.).max(1.), 1.), Sense::hover());
                    ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1., Look::of(ui).line));
                    if self.picture(ui, "delete_filament", 16., "Remove last mixed filament").clicked() {
                        action = mixed.last().map(|&slot| Action::Delete(slot, None));
                    }
                    if self.picture(ui, "delete_all_filaments", 16., "Remove all mixed filaments").clicked() {
                        action = Some(Action::RemoveAll);
                    }
                    if ui
                        .add_enabled_ui(can_add, |ui| self.picture(ui, "add_filament", 16., "Add mixed filament"))
                        .inner
                        .clicked()
                    {
                        action = Some(Action::Add);
                    }
                });
                ui.add_space(3.);
                let preferred = self.desktop.number("filaments_area_preferred_count", 10).clamp(1, MAX_SLOTS as u64);
                let mut warning = false;
                ScrollArea::vertical().id_salt("mixed filaments").max_height(40. * preferred.div_ceil(2) as f32).show(
                    ui,
                    |ui| {
                        let width = ui.available_width() / mixed.len().min(2) as f32;
                        for row in mixed.chunks(2) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.;
                                for (column, &slot) in row.iter().enumerate() {
                                    ui.push_id(("mixed", slot), |ui| {
                                        warning |= self.mixed_row(ui, slot, width, column == 0, &mut action);
                                    });
                                }
                            });
                        }
                        ui.add_space(8.);
                    },
                );
                if warning {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        self.cat.tr(
                            "Mixed filament has invalid or mismatched components. Please re-edit affected entries.",
                        ),
                    );
                }
            }
        }
        match action {
            Some(Action::Add) => self.open_mix(None),
            Some(Action::Edit(slot)) => self.open_mix(Some(slot)),
            Some(Action::Delete(slot, None)) => self.delete_filament(slot, None),
            Some(Action::Delete(slot, Some(target))) => self.merge_filament(slot, target),
            Some(Action::RemoveAll) => self.settings.profiles.question = Some(crate::filaments::Question::AllMixes),
            None => {}
        }
    }

    /// The other filaments with their names.
    pub(super) fn merge_targets(&self, slot: usize) -> Vec<(usize, String)> {
        let Some(b) = self.settings.bundle.as_ref() else { return vec![] };
        let label = |(i, name): (usize, &String)| {
            let label = if b.is_mixed_filament(i) {
                self.cat.tr("Filament %d").replace("%d", &(i + 1).to_string())
            } else {
                b.filaments.find(name).map_or(name.as_str(), chooser::label).to_owned()
            };
            (i, label)
        };
        b.filament_names.iter().enumerate().filter(|&(i, _)| i != slot).map(label).collect()
    }
    pub(super) fn merge_menu(&self, ui: &mut Ui, targets: &[(usize, String)]) -> Option<usize> {
        if targets.is_empty() {
            return None;
        }
        let mut chosen = None;
        crate::frame::submenu(ui, self.cat.tr("Merge with"), true, |ui| {
            for (i, name) in targets {
                if crate::frame::menu_label(ui, name, "", true).1.clicked() {
                    chosen = Some(*i);
                    ui.close();
                }
            }
        });
        chosen
    }

    fn open_mix(&mut self, slot: Option<usize>) {
        if let Some(b) = self.settings.bundle.as_ref() {
            self.settings.profiles.mix = Some(Mixed::new(slot, b));
        }
    }

    fn mixed_row(
        &mut self,
        ui: &mut Ui,
        slot: usize,
        width: f32,
        left_column: bool,
        action: &mut Option<Action>,
    ) -> bool {
        let b = self.settings.bundle.as_ref().unwrap();
        let c = &b.project_config;
        let recipe = Recipe::read(c, slot);
        let materials = materials(b);
        let material = |id| materials.iter().find(|m| m.id == id);
        let color = |id| material(id).map(|m| rgb(m.color));
        let mut kinds = recipe.components.iter().filter_map(|&(id, _)| material(id).map(|m| m.kind));
        let first = kinds.next();
        let broken = recipe.components.len() < 2
            || recipe.components.iter().any(|&(id, _)| material(id).is_none())
            || kinds.any(|kind| Some(kind) != first);
        let (row, _) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
        let chip = Rect::from_center_size(
            pos2(row.left() + if left_column { 23. } else { 10. }, row.center().y),
            Vec2::splat(20.),
        );
        let target = ui.interact(chip, ui.id().with("swatch"), Sense::click());
        let ramp = if recipe.gradient { ramp(c, slot, 20) } else { vec![] };
        if let Some(&middle) = ramp.get(ramp.len() / 2) {
            paint_ramp(ui.painter(), chip, &ramp);
            ui.painter().text(chip.center(), Align2::CENTER_CENTER, slot + 1, FontId::proportional(14.), ink(middle));
        } else {
            let blend = if broken {
                choices::color(c, slot).to_owned()
            } else {
                let (colors, ratios): (Vec<_>, Vec<_>) = recipe
                    .components
                    .iter()
                    .filter_map(|&(id, ratio)| material(id).map(|m| (m.color.to_owned(), ratio)))
                    .unzip();
                mixer::blend_color_multi(&colors, &ratios)
            };
            number_chip(ui, chip, Some(rgb(&blend)), slot as u32 + 1);
        }
        let content =
            Rect::from_min_max(pos2(chip.right() + 5., row.top() + 2.), pos2(row.right() - 33., row.bottom() - 2.));
        let recipe_target = ui.interact(content, ui.id().with("recipe"), Sense::click());
        let look = Look::of(ui);
        ui.painter().rect(content, 0., look.panel, Stroke::new(1., look.line), StrokeKind::Inside);
        recipe.paint(ui, content, color);
        if target.on_hover_cursor(CursorIcon::PointingHand).clicked()
            || recipe_target.on_hover_cursor(CursorIcon::PointingHand).tip(recipe.tooltip()).clicked()
        {
            *action = Some(Action::Edit(slot));
        }
        let names = self.merge_targets(slot);
        let menu = Rect::from_center_size(pos2(row.right() - 20., row.center().y), Vec2::splat(24.));
        let mut button = ui.new_child(UiBuilder::new().id_salt("menu").max_rect(menu));
        let (icon, tip) = if broken {
            ("error", "Mixed filament has broken component references")
        } else {
            ("menu_filament", "Edit / Delete / Merge")
        };
        let button = self.picture(&mut button, icon, 16., tip);
        let frame = crate::menus::menu_frame(ui);
        Popup::menu(&button).frame(frame).show(|ui| {
            crate::frame::menu_style(ui, 188.);
            if crate::frame::menu_label(ui, self.cat.tr("Edit"), "", true).1.clicked() {
                *action = Some(Action::Edit(slot));
                ui.close();
            }
            if let Some(target) = self.merge_menu(ui, &names) {
                *action = Some(Action::Delete(slot, Some(target)));
            }
            crate::frame::menu_separator(ui);
            if crate::frame::menu_label(ui, self.cat.tr("Delete"), "", true).1.clicked() {
                *action = Some(Action::Delete(slot, None));
                ui.close();
            }
        });
        broken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    #[test]
    fn mixed_section_visibility_and_capacity() {
        assert_eq!(section(1, 0), Section::Hidden);
        assert_eq!(section(1, 1), Section::Hidden);
        assert_eq!(section(2, 0), Section::Add);
        assert_eq!(section(2, 1), Section::List { can_add: true });
        assert_eq!(section(MAX_SLOTS - 1, 0), Section::Add);
        assert_eq!(section(MAX_SLOTS, 0), Section::Hidden);
        assert_eq!(section(2, MAX_SLOTS - 2), Section::List { can_add: false });
    }

    #[test]
    fn recipe_uses_reference_text_rounding_and_gradient_order() {
        let mut c = DynamicConfig::default();
        c.insert("filament_mixed_components", Value::Strings(vec!["2,1".into()]));
        c.insert("filament_mixed_sublayer_ratios", Value::Strings(vec!["0.667,0.333".into()]));
        assert_eq!(Recipe::read(&c, 0).tooltip(), "2 (67%) + 1 (33%)");
        c.insert("filament_mixed_gradient", Value::Bools(vec![1]));
        c.insert("filament_mixed_gradient_range", Value::Strings(vec!["0.9,0.1".into()]));
        assert_eq!(Recipe::read(&c, 0).tooltip(), "2 (67%) → 1 (33%)");
        c.insert("filament_mixed_gradient_range", Value::Strings(vec!["0.1,0.9".into()]));
        assert_eq!(Recipe::read(&c, 0).tooltip(), "1 (33%) → 2 (67%)");
        c.insert("filament_mixed_gradient", Value::Bools(vec![0]));
        c.insert("filament_mixed_components", Value::Strings(vec!["3,1,2".into()]));
        assert_eq!(Recipe::read(&c, 0).tooltip(), "3 (34%) + 1 (33%) + 2 (33%)");
    }
}
