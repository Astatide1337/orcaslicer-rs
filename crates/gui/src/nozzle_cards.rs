//! The cards of the nozzles below the printer: Plater.cpp `ExtruderGroup`, `HoverLabel`, `AMSCountPopupWindow` and
//! Widgets/MultiNozzleSync.cpp `ManualNozzleCountDialog`.
use crate::controls::{Modal, Tip};
use crate::{
    App,
    look::{self, Look},
    nozzles,
    profiles::Switch,
};
use eframe::egui::*;
use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, NozzleVolumeType as Volume},
    variants::{
        get_extruder_ams_count, get_nozzle_volume_type_string, save_extruder_ams_count_to_string,
        save_extruder_nozzle_stats_to_string,
    },
};
use orca_presets::Kind;
use std::collections::BTreeMap;

/// The size of a font of so many points of the original: `Label::Body_14` is `look::TEXT`.
fn body(points: f32) -> FontId {
    FontId::proportional(look::TEXT * points / 14.)
}
fn ink(look: Look) -> Color32 {
    look.pick(0x363636, 0xB2B3B5)
}

/// `ManualNozzleCountDialog`
pub struct CountDialog {
    extruder: usize,
    max: i32,
    /// Whether this extruder needs a nozzle: the other one has none, or the flow is hybrid.
    needed: bool,
    counts: Vec<(Volume, i32)>,
}
impl CountDialog {
    /// `manuallySetNozzleCount`
    fn new(c: &DynamicConfig, extruder: usize) -> Option<Self> {
        let counts = nozzles::counts(c)?;
        let max = *c.ints("extruder_max_nozzle_count")?.get(extruder)?;
        let volume = Volume::from_i32(*c.enums("nozzle_volume_type")?.get(extruder)?)?;
        let supported = c.get_extruder_supported_nozzle_volume_types(extruder);
        let hybrid = volume == Volume::Hybrid;
        let shown = |v: &Volume| *v == volume || hybrid && (supported.is_empty() || supported.contains(v));
        let count = |v| counts.get(extruder).and_then(|row| row.get(&v)).copied().unwrap_or(0);
        let other =
            counts.len() > 1 && counts.get(1 - extruder.min(1)).is_none_or(|row| row.values().sum::<i32>() == 0);
        Some(Self {
            extruder,
            max: if max == i32::MAX { 1 } else { max.max(1) },
            needed: hybrid || other,
            counts: [Volume::Standard, Volume::HighFlow, Volume::E3DHighFlow]
                .into_iter()
                .filter(shown)
                .map(|v| (v, count(v)))
                .collect(),
        })
    }
    fn total(&self) -> i32 {
        self.counts.iter().map(|c| c.1).sum()
    }
    /// What keeps the counts from being taken.
    fn error(&self) -> Option<&'static str> {
        match self.total() {
            0 if self.needed => Some("Error: Can not set both nozzle count to zero."),
            n if n > self.max => Some("Error: Nozzle count can not exceed %d."),
            _ => None,
        }
    }
}

/// `update_extruder_variant`: the flows that a nozzle can have, in the order of the setting.
fn flows(c: &DynamicConfig, extruder: usize) -> Vec<Volume> {
    let variant = c.string("printer_variant").unwrap_or_default();
    let mut volumes = c.get_extruder_supported_nozzle_volume_types(extruder);
    let sub = c.ints("extruder_max_nozzle_count").and_then(|v| v.get(extruder).or(v.first()));
    if sub.is_some_and(|n| (2..i32::MAX).contains(n)) {
        volumes.insert(Volume::Hybrid);
    }
    let fits = |v: &Volume| match v {
        Volume::E3DHighFlow => ["0.4", "0.6"].contains(&variant),
        Volume::HighFlow => variant != "0.2" && c.string("printer_model") != Some("Bambu Lab X1E"),
        _ => true,
    };
    let place = |v: &Volume| Volume::MAP.entries.iter().position(|e| e.1 == *v as i32);
    let mut volumes: Vec<_> = volumes.into_iter().filter(fits).collect();
    volumes.sort_by_key(place);
    volumes
}

/// `update_extruder_diameter`: the choices, and which is selected.
fn diameters(diameter: f64, variant: &str, others: &[(String, String)]) -> (Vec<String>, String) {
    let physical = diameter.to_string();
    let mut all: Vec<String> = others.iter().map(|o| o.0.clone()).collect();
    let end = variant.find(|ch: char| !ch.is_ascii_digit() && ch != '.').unwrap_or(variant.len());
    let named = variant[..end] == physical && all.iter().any(|v| v == variant);
    if !all.contains(&physical) {
        all.push(physical.clone());
    }
    (all, if named { variant.into() } else { physical })
}

/// `ExtruderGroup::update_ams`: which units are on a page, with four slots or with one. A page has room for four units
/// of one slot, or half as many of four.
fn page(fours: i32, ones: i32, page: i32) -> Vec<bool> {
    let first = (page * 2).min(fours);
    let after = if page * 2 > fours { (page * 2 - fours) * 2 } else { 0 };
    let mut left = 4;
    let mut units = vec![];
    for _ in first..fours {
        if left > 0 {
            units.push(true);
            left -= 2;
        }
    }
    for _ in after..ones {
        if left > 0 {
            units.push(false);
            left -= 1;
        }
    }
    units
}

#[derive(Clone, Copy)]
enum Action {
    Flow(usize, Volume),
    Ams(usize, [i32; 2]),
    Count(usize),
}

impl App {
    /// The cards between the left and right edges of those of the printer. A changed diameter selects another printer.
    pub(crate) fn nozzle_cards(&mut self, ui: &mut Ui, edges: Rangef, others: &[(String, String)]) -> Option<Switch> {
        let c = &self.editor.scene.config;
        let diameters = c.floats("nozzle_diameter").unwrap_or_default().to_vec();
        let (flow, count) = c.support_different_extruders();
        let heads = self.tool_heads(c);
        let bambu = heads.is_some();
        let dual = bambu && count == 2;
        let mixed = !bambu && count > 1 && diameters.iter().any(|d| *d != diameters[0]);
        if diameters.is_empty() || !(dual || flow || mixed) {
            return None;
        }
        let mut action = None;
        let mut picked = None;
        if dual {
            let half = (edges.span() - 5.) / 2.;
            let top = ui.cursor().top() + 2.;
            for (i, name) in heads.unwrap_or_default().into_iter().enumerate() {
                let left = edges.min + (half + 5.) * i as f32;
                let card = Rect::from_min_size(pos2(left, top + 7.), vec2(half, 71.));
                self.nozzle_title(ui, card, i, &name, true, &mut action);
                self.changers(ui, card, i, &mut action);
                let half = (half - 15.) / 2.;
                let place = Rect::from_min_size(pos2(left + 5., top + 50.), vec2(half, 23.));
                let choices = self::diameters(*diameters.get(i)?, self.variant(), others);
                let r = look::small_choice(ui, place, Id::new(("nozzle", i)), &choices.1);
                let r = r.tip(self.tr("Diameter"));
                crate::controls::list(&r, |ui| {
                    for name in &choices.0 {
                        if crate::controls::row(ui, *name == choices.1, name).clicked() {
                            picked = Some((i, name.clone()));
                        }
                    }
                });
                self.flow_choice(ui, place.translate(vec2(half + 5., 0.)), i, &mut action);
            }
            ui.advance_cursor_after_rect(Rect::from_x_y_ranges(edges, top..=top + 78.));
        } else {
            let rows = if bambu { 1 } else { count.max(1) };
            let lines = rows.div_ceil(2) as f32;
            let top = ui.cursor().top() + 2.;
            let card = Rect::from_x_y_ranges(edges, top + 7.0..=top + 16. + 28. * lines);
            self.nozzle_title(ui, card, 0, "Nozzle", false, &mut action);
            let colour = ink(Look::of(ui));
            let texts = |ui: &Ui, i: usize| {
                let bold = look::bold(ui, body(12.).size);
                let prefix = (rows > 1).then(|| ui.painter().layout_no_wrap(format!("T{}", i + 1), bold, colour));
                let text = diameters.get(i).map(|d| d.to_string()).unwrap_or_default();
                (prefix, ui.painter().layout_no_wrap(text, body(12.), colour))
            };
            let all: Vec<_> = (0..rows).map(|i| texts(ui, i)).collect();
            let room = |text: &Galley, gap: f32| text.size().x.ceil() + gap;
            let prefix = all.iter().filter_map(|t| Some(room(t.0.as_ref()?, 3.))).fold(0., f32::max);
            let diameter = all.iter().map(|t| room(&t.1, 5.)).fold(0., f32::max);
            let columns = rows.min(2);
            let wide = if rows > 1 { (edges.span() - 5.) / 2. } else { edges.span() - 5. } - 5.;
            for (i, (number, text)) in all.into_iter().enumerate() {
                let x = edges.min + 5. + (wide + 5.) * (i % columns) as f32;
                let y = top + 16. + 28. * (i / columns) as f32;
                let at = |x, height: f32| pos2(x, y + (23. - height) / 2.);
                if let Some(number) = number {
                    ui.painter().galley(at(x, number.size().y), number, colour);
                }
                let tip = format!("{} mm", text.text());
                ui.painter().galley(at(x + prefix, text.size().y), text, colour);
                let label = Rect::from_min_size(pos2(x + prefix, y), vec2(diameter, 23.));
                ui.interact(label, Id::new(("diameter", i)), Sense::hover()).tip(tip);
                let place = Rect::from_min_max(pos2(x + prefix + diameter, y), pos2(x + wide, y + 23.));
                if flow {
                    self.flow_choice(ui, place, i, &mut action);
                }
            }
            ui.advance_cursor_after_rect(Rect::from_x_y_ranges(edges, top..=card.bottom()));
        }
        let done = match action {
            Some(Action::Flow(i, volume)) => self.set_flow(i, volume),
            Some(Action::Ams(i, counts)) => self.set_changers(i, counts),
            Some(Action::Count(i)) => {
                self.settings.nozzle_count = CountDialog::new(&self.editor.scene.config, i);
                Ok(())
            }
            None => Ok(()),
        };
        if let Err(e) = done {
            self.message = e.to_string();
        }
        let (i, name) = picked?;
        self.switch_diameter(i, &name, others)
    }
    fn variant(&self) -> &str {
        self.editor.scene.config.string("printer_variant").unwrap_or_default()
    }
    /// `Sidebar::priv::switch_diameter`: two different nozzles stay with the preset of the printer.
    fn switch_diameter(&mut self, i: usize, name: &str, others: &[(String, String)]) -> Option<Switch> {
        let old = self.editor.scene.config.clone();
        let mut own = old.floats("nozzle_diameter")?.to_vec();
        let shown = |d: f64| diameters(d, old.string("printer_variant").unwrap_or_default(), others).1;
        if shown(*own.get(1 - i)?) == name {
            if shown(own[i]) == name {
                return None;
            }
            let preset = others.iter().find(|o| o.0 == name);
            if preset.is_none() {
                self.message = self.tr("Configuration incompatible");
            }
            return Some(Switch { kind: Kind::Machine, name: preset?.1.clone(), physical: None, slot: 0 });
        }
        own[i] = name.parse().ok()?;
        self.editor.scene.config.insert("nozzle_diameter", Value::Floats(own));
        let done = self.sync_edits(&old, Kind::Machine).and_then(|()| self.refresh_profiles());
        if let Err(e) = done {
            self.message = e.to_string();
        }
        None
    }
    /// The border and the title, which interrupts it, with the number of nozzles where there can be several.
    fn nozzle_title(
        &mut self,
        ui: &mut Ui,
        card: Rect,
        i: usize,
        title: &str,
        edit: bool,
        action: &mut Option<Action>,
    ) {
        let look = Look::of(ui);
        let c = &self.editor.scene.config;
        let volume = c.enums("nozzle_volume_type").and_then(|v| v.get(i)).and_then(|v| Volume::from_i32(*v));
        // `updateNozzleCountDisplay`
        let count = nozzles::counts(c).and_then(|counts| {
            let row = counts.get(i)?;
            Some(match volume {
                Some(Volume::Hybrid) => row.values().sum(),
                volume => volume.and_then(|v| row.get(&v)).copied().unwrap_or(0),
            })
        });
        let colour = ink(look);
        let title = ui.painter().layout_no_wrap(self.tr(title), body(12.), colour);
        let count = count.map(|n| {
            let brace = |text: &str| ui.painter().layout_no_wrap(text.into(), body(12.), colour);
            let number = ui.painter().layout_no_wrap(n.to_string(), look::bold(ui, body(12.).size), colour);
            [brace("("), number, brace(")")]
        });
        let extra = count.as_ref().map_or(0., |c| c.iter().map(|g| g.size().x).sum::<f32>() + 16.);
        ui.painter().rect_stroke(card, 5., Stroke::new(1., look.pick(0xEEEEEE, 0x4C4C55)), StrokeKind::Inside);
        let gap = Rect::from_min_size(card.min + vec2(5., -7.), vec2(title.size().x + 8. + extra, 16.));
        ui.painter().rect_filled(gap, 0., look.panel);
        let mut x = gap.left() + 4.;
        let after = x + title.size().x + 4.;
        ui.painter().galley(pos2(x, gap.center().y - title.size().y / 2.), title, colour);
        if let Some(count) = count {
            x = after;
            for text in count {
                let size = text.size();
                ui.painter().galley(pos2(x, gap.center().y - size.y / 2.), text, colour);
                x += size.x;
            }
            let place = Rect::from_center_size(pos2(x + 10., gap.center().y), Vec2::splat(12.));
            if let Some(icon) = self.icon("edit_12px") {
                icon.paint_at(ui, place);
            }
            let r = ui.interact(place, Id::new(("nozzle count", i)), Sense::click());
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Set nozzle count"));
            if edit && r.clicked() {
                *action = Some(Action::Count(i));
            }
        }
    }
    fn flow_choice(&self, ui: &mut Ui, place: Rect, i: usize, action: &mut Option<Action>) {
        let c = &self.editor.scene.config;
        let volumes = flows(c, i);
        let now = c.enums("nozzle_volume_type").and_then(|v| v.get(i)).and_then(|v| Volume::from_i32(*v));
        let Some(shown) = now.filter(|v| volumes.contains(v)).or(volumes.last().copied()) else { return };
        let text = |v| self.tr(get_nozzle_volume_type_string(v));
        let r = look::small_choice(ui, place, Id::new(("flow", i)), &text(shown));
        let r = r.tip(self.cat.context("Nozzle Flow", "Flow"));
        crate::controls::list(&r, |ui| {
            for &volume in &volumes {
                if crate::controls::row(ui, volume == shown, text(volume)).clicked() {
                    *action = Some(Action::Flow(i, volume));
                }
            }
        });
    }
    /// How many units with four slots and with one slot feed each of the two nozzles.
    fn ams_counts(&self) -> [[i32; 2]; 2] {
        let counts = self.settings.bundle.as_ref().map(|b| get_extruder_ams_count(&b.extruder_ams_count));
        let counts = counts.and_then(Result::ok).unwrap_or_default();
        [0, 1].map(|i| [4, 1].map(|slots| counts.get(i).and_then(|c| c.get(&slots)).copied().unwrap_or(0)))
    }
    /// The units of a nozzle, and the button that changes how many there are.
    fn changers(&mut self, ui: &mut Ui, card: Rect, i: usize, action: &mut Option<Action>) {
        let look = Look::of(ui);
        let all = self.ams_counts();
        let [fours, ones] = all[i];
        let row = Rect::from_min_size(card.min + vec2(5., 9.), vec2(card.width() - 10., 32.));
        let label = ui.painter().layout_no_wrap(self.tr("AMS"), body(13.), ink(look));
        let place = Rect::from_min_size(pos2(row.left(), row.center().y - label.size().y / 2.), label.size());
        let button = ui.interact(place, Id::new(("changers", i)), Sense::click());
        button.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, self.tr("AMS")));
        if ui.rect_contains_pointer(card) || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&button)) {
            if let Some(icon) = self.icon("edit") {
                icon.paint_at(ui, Rect::from_center_size(place.center(), Vec2::splat(16.)));
            }
        } else {
            ui.painter().galley(place.min, label, ink(look));
        }
        let mut x = place.right() + 5.;
        if fours + ones == 0 {
            let grey = look.pick(0x6B6B6B, 0x818183);
            let text = ui.painter().layout_no_wrap(self.tr("Not installed"), body(13.), grey);
            ui.painter().galley(pos2(x + 3., row.center().y - text.size().y / 2.), text, grey);
        } else {
            let id = Id::new(("changer page", i));
            let pages = (fours * 2 + ones + 3) / 4;
            let now = ui.data(|d| d.get_temp(id)).unwrap_or(0).min(pages - 1);
            for four in page(fours, ones, now) {
                let (name, wide) = if four { ("four_slot_ams_item", 52.) } else { ("single_slot_ams_item", 28.) };
                let name = if self.dark { format!("{name}_dark") } else { name.into() };
                x += 1.;
                let place = Rect::from_min_size(pos2(x, row.top()), vec2(wide, 32.));
                if let Some(icon) = self.icon(&name) {
                    icon.fit_to_exact_size(place.size()).paint_at(ui, place);
                }
                x += wide;
            }
            let arrows: Vec<_> = [(now > 0, "page_up", -1), (now + 1 < pages, "page_down", 1)]
                .into_iter()
                .filter(|arrow| arrow.0)
                .collect();
            for (n, (_, name, step)) in arrows.iter().enumerate() {
                let y = row.center().y + 14. * (n as f32 - (arrows.len() - 1) as f32 / 2.);
                let place = Rect::from_center_size(pos2(row.right() - 7., y), Vec2::splat(14.));
                if let Some(icon) = self.icon(name) {
                    icon.paint_at(ui, place);
                }
                if ui.interact(place, id.with(name), Sense::click()).clicked() {
                    ui.data_mut(|d| d.insert_temp(id, now + step));
                }
            }
        }
        // `AMSCountPopupWindow`
        let limits = [4 - all[1 - i][0], 8 - all[1 - i][1]];
        let below = pos2(card.left(), card.bottom() - 31.);
        let frame = Frame::new().fill(look.panel).stroke(Stroke::new(1., look::TEAL));
        Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .at_position(below)
            .layout(Layout::top_down(Align::Min))
            .frame(frame)
            .show(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.set_width((card.width() + 10.).max(300.));
                Frame::new().inner_margin(Margin { left: 10, right: 10, top: 10, bottom: 0 }).show(ui, |ui| {
                    let text = self.tr("Set the number of AMS installed on the nozzle.");
                    ui.set_max_width(280.);
                    ui.label(RichText::new(text).size(look::TEXT).color(look.text));
                });
                Frame::new().inner_margin(14).show(ui, |ui| {
                    Frame::new().fill(look.header).inner_margin(14).show(ui, |ui| {
                        let mut counts = all[i];
                        let units = [("ams_4_tray", "AMS(4 slots)"), ("ams_1_tray", "AMS(1 slot)")];
                        for (n, (icon, text)) in units.into_iter().enumerate() {
                            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::hover());
                            if let Some(icon) = self.icon(icon) {
                                icon.paint_at(ui, Rect::from_min_size(row.min, Vec2::splat(44.)));
                            }
                            let at = row.left_center() + vec2(54., 0.);
                            ui.painter().text(at, Align2::LEFT_CENTER, self.tr(text), body(14.), look.text);
                            let field = Rect::from_center_size(row.right_center() - vec2(35., 0.), vec2(70., 30.));
                            ui.painter().rect(field, 0., look.panel, Stroke::new(1., look.line), StrokeKind::Inside);
                            let step = look::arrows(ui, field, Id::new(("changers", i, n)));
                            let at = field.center() + vec2(12., 0.);
                            ui.painter().text(at, Align2::CENTER_CENTER, counts[n], body(14.), look.text);
                            let next = counts[n] + step;
                            if step != 0 && (0..=limits[n]).contains(&next) {
                                counts[n] = next;
                                *action = Some(Action::Ams(i, counts));
                            }
                            ui.add_space(if n == 0 { 6. } else { 0. });
                        }
                    });
                });
            });
    }
    /// `AMSCountPopupWindow::SetAMSCount`
    fn set_changers(&mut self, i: usize, counts: [i32; 2]) -> orca_presets::Result<()> {
        let mut all = self.ams_counts();
        all[i] = counts;
        let all = all.map(|[fours, ones]| BTreeMap::from([(4, fours), (1, ones)]));
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        b.extruder_ams_count = save_extruder_ams_count_to_string(&all);
        self.refresh_profiles()?;
        self.settings.persist(&mut self.desktop)
    }
    /// `TabPrinter::set_extruder_volume_type`, `Plater::update_filament_volume_map`
    fn set_flow(&mut self, i: usize, volume: Volume) -> orca_presets::Result<()> {
        let c = &self.editor.scene.config;
        let mut volumes = c.enums("nozzle_volume_type").unwrap_or_default().to_vec();
        volumes.resize(volumes.len().max(i + 1), Volume::Standard as i32);
        volumes[i] = volume as i32;
        let mut stats = nozzles::seeded(c);
        // Hybrid is a mix, which the counts already describe.
        if volume != Volume::Hybrid
            && let Some(row) = stats.get_mut(i)
        {
            *row = BTreeMap::from([(volume, row.values().sum())]);
        }
        let one = if volume == Volume::Hybrid { Volume::Standard } else { volume };
        self.editor.configure_fields(|s| {
            s.config.insert("extruder_nozzle_stats", Value::Strings(save_extruder_nozzle_stats_to_string(&stats)));
            for plate in &mut s.plates.plates {
                let maps = plate.config.ints("filament_map").unwrap_or_default().to_vec();
                let flows = plate.config.ints("filament_volume_map").unwrap_or_default().to_vec();
                if maps.is_empty() || flows.is_empty() {
                    continue;
                }
                let mut flows = flows;
                flows.resize(flows.len().max(maps.len()), Volume::Standard as i32);
                for (flow, _) in flows.iter_mut().zip(maps).filter(|(_, map)| *map == i as i32 + 1) {
                    *flow = one as i32;
                }
                plate.config.insert("filament_volume_map", Value::Ints(flows));
            }
            Ok(())
        })?;
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        // What a mix is made of depends on the nozzles of today.
        let lasting = volumes.iter().map(|v| if *v == Volume::Hybrid as i32 { Volume::Standard as i32 } else { *v });
        let mut option = b.project_config.get("nozzle_volume_type").cloned().ok_or("Missing nozzle volumes")?;
        option.value = Value::Enums(lasting.collect());
        let text = option.serialize()?;
        option.value = Value::Enums(volumes);
        b.project_config.insert("nozzle_volume_type", option);
        let printer = b.printers.selected()?;
        let base = b.printers.base_of(printer).unwrap_or(printer).name.clone();
        self.desktop.config.settings["nozzle_volume_types"][base] = text.into();
        self.desktop.dirty = true;
        self.refresh_profiles()?;
        self.auto_flush(&["all"], None, Some(i))
    }
    pub(crate) fn nozzle_count_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.settings.nozzle_count.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("nozzle count")).show(ctx, |ui| {
            let look = Look::of(ui);
            crate::controls::title(ui, self.tr("Set nozzle count"));
            ui.horizontal(|ui| {
                ui.add_space(15.);
                if let Some(icon) = self.icon("hotend_thumbnail") {
                    ui.add(icon.fit_to_exact_size(Vec2::splat(60.)));
                }
                ui.add_space(15.);
                ui.vertical(|ui| {
                    ui.add_space(15.);
                    ui.label(RichText::new(self.tr("Please set nozzle count")).size(look::TEXT).color(look.text));
                    for (volume, count) in &mut dialog.counts {
                        ui.add_space(9.);
                        ui.horizontal(|ui| {
                            let text = self.tr(get_nozzle_volume_type_string(*volume));
                            ui.add_sized(
                                [100., 30.],
                                Label::new(RichText::new(text).size(look::TEXT)).halign(Align::Min),
                            );
                            let r = look::choice(ui, vec2(80., 30.), 0, &count.to_string(), None);
                            crate::controls::list(&r, |ui| {
                                for n in 0..=dialog.max {
                                    crate::controls::row_value(ui, count, n, n.to_string());
                                }
                            });
                        });
                    }
                });
                ui.add_space(15.);
            });
            let error = dialog.error();
            if let Some(error) = error {
                let text = self.tr(error).replacen("%d", &dialog.max.to_string(), 1);
                ui.colored_label(Color32::from_rgb(0xE1, 0x47, 0x47), text);
            }
            ui.add_space(15.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if look::pill(ui, &self.tr("Confirm"), 100., error.is_none(), [true, true]).clicked() {
                    answer = Some(true);
                }
            });
        });
        if modal.should_close() {
            answer = Some(false);
        }
        match answer {
            None => self.settings.nozzle_count = Some(dialog),
            Some(false) => {}
            Some(true) => {
                let mut stats = nozzles::seeded(&self.editor.scene.config);
                if let Some(row) = stats.get_mut(dialog.extruder) {
                    *row = dialog.counts.into_iter().collect();
                }
                let value = Value::Strings(save_extruder_nozzle_stats_to_string(&stats));
                let done = self.editor.configure_fields(|s| {
                    s.config.insert("extruder_nozzle_stats", value);
                    Ok(())
                });
                if let Err(e) = done {
                    self.message = e;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_has_room_for_four_small_changers() {
        assert_eq!(page(1, 1, 0), [true, false]);
        assert_eq!(page(4, 0, 0), [true, true]);
        assert_eq!(page(4, 3, 1), [true, true]);
        assert_eq!(page(4, 3, 2), [false; 3]);
        assert_eq!(page(1, 8, 0), [true, false, false]);
        assert_eq!(page(1, 8, 1), [false; 4]);
        assert_eq!(page(3, 8, 1), [true, false, false]);
    }
    #[test]
    fn a_named_variant_is_shown_while_the_nozzle_has_its_diameter() {
        let others = [("0.4HS".to_owned(), "Printer 0.4HS".to_owned())];
        assert_eq!(diameters(0.4, "0.4HS", &others).1, "0.4HS");
        let (all, shown) = diameters(0.6, "0.4HS", &others);
        assert_eq!((all, shown.as_str()), (vec!["0.4HS".into(), "0.6".into()], "0.6"));
    }
    #[test]
    fn counts_need_a_nozzle_and_stay_in_the_limit() {
        let mut c = DynamicConfig::default();
        c.insert("nozzle_diameter", Value::Floats(vec![0.4; 2]));
        c.insert("extruder_max_nozzle_count", Value::Ints(vec![1, 6]));
        c.insert("nozzle_volume_type", Value::Enums(vec![Volume::Standard as i32, Volume::Hybrid as i32]));
        let mut dialog = CountDialog::new(&c, 1).unwrap();
        assert_eq!(dialog.counts, [(Volume::Standard, 6), (Volume::HighFlow, 0), (Volume::E3DHighFlow, 0)]);
        assert_eq!(dialog.error(), None);
        dialog.counts[1].1 = 1;
        assert!(dialog.error().unwrap().contains("%d"));
        dialog.counts.iter_mut().for_each(|c| c.1 = 0);
        assert!(dialog.error().is_some());
        let mut left = CountDialog::new(&c, 0).unwrap();
        left.counts[0].1 = 0;
        assert_eq!(left.error(), None, "the other nozzles remain");
    }
}
