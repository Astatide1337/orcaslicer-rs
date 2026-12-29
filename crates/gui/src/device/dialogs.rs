//! LAN printer dialogs. The monitor owns the transport and sends confirmed actions.
use super::*;
use orca_device::{MachineStatus, PrintOption, PrinterConfig, Sensitivity};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Dialogs {
    pub options: bool,
    pub skip: bool,
    pub parts: Option<Parts>,
    pub dry: Option<Drying>,
    confirm_firmware: Option<bool>,
    confirm_snapshot: bool,
    pub filament_ids: BTreeMap<String, String>,
    config: Option<PrinterConfig>,
}

impl Dialogs {
    pub fn new(root: &Path, model: &str) -> Self {
        let ids: serde_json::Value = std::fs::read(root.join("printers/bambu_filament_ids.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let filament_ids = ids["filaments"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(orca, row)| Some((row["bambu_id"].as_str()?.to_owned(), orca.to_owned())))
            .collect();
        Self {
            options: false,
            skip: false,
            parts: None,
            dry: None,
            confirm_firmware: None,
            confirm_snapshot: false,
            filament_ids,
            config: PrinterConfig::read(root, model).ok(),
        }
    }

    pub fn options(&mut self, ctx: &Context, cat: &Language, s: &MachineStatus) -> Option<Command> {
        if !self.options {
            self.confirm_snapshot = false;
            return None;
        }
        let options = &s.print_options;
        let config = self
            .config
            .as_ref()
            .map(|config| config.settings_for_firmware(s.firmware.get("ota").map_or("", |m| &m.software_version)))
            .unwrap_or_default();
        let names = [
            "AI Monitoring",
            "Spaghetti Detection",
            "Purge Chute Pile-Up Detection",
            "Nozzle Clumping Detection",
            "Air Printing Detection",
            "First Layer Inspection",
            "Build Plate Detection",
            "Auto-recovery from step loss",
            "Prompt Sound",
            "Filament Tangle Detection",
            "Save Remote Print Files to Storage",
            "Door Open Detection",
            "Build Plate Alignment Detection",
            "Foreign Object Detection",
            "Model Displacement Detection",
            "Purify Air at Print End",
            "Smart Nozzle Blob Detection",
            "Print Status Snapshot",
        ];
        let mut command = None;
        Window::new(cat.tr("Print Options")).collapsible(false).default_width(340.).open(&mut self.options).show(
            ctx,
            |ui| {
                ScrollArea::vertical().max_height(500.).show(ui, |ui| {
                    for (option, name) in PrintOption::ALL.into_iter().zip(names) {
                        if !options.visible(option, &config) {
                            continue;
                        }
                        ui.add_enabled_ui(option != PrintOption::Purify || !printing(s), |ui| {
                            let old = match (option, options.value(option)) {
                                (PrintOption::SmartBlob | PrintOption::Purify, 3) => 2,
                                (_, value) => value,
                            };
                            let mut value = old;
                            let original_level = options.sensitivity(option);
                            let mut level = original_level;
                            ui.push_id(option as usize, |ui| {
                                if option == PrintOption::SmartBlob {
                                    ui.label(cat.tr(name));
                                    mode(ui, cat, &mut value, &[(2, "Auto"), (1, "On"), (0, "Off")], true);
                                } else {
                                    let mut enabled = if option == PrintOption::Snapshot { old == 2 } else { old != 0 };
                                    if ui.checkbox(&mut enabled, cat.tr(name)).changed() {
                                        value = u8::from(enabled);
                                    }
                                    if let Some(level) = level.as_mut() {
                                        ui.add_enabled_ui(enabled, |ui| {
                                            ComboBox::from_id_salt("sensitivity")
                                                .selected_text(cat.tr(sensitivity_label(*level)))
                                                .show_ui(ui, |ui| {
                                                    for candidate in Sensitivity::ALL {
                                                        if option == PrintOption::Ai || candidate != Sensitivity::Never
                                                        {
                                                            ui.selectable_value(
                                                                level,
                                                                candidate,
                                                                cat.tr(sensitivity_label(candidate)),
                                                            );
                                                        }
                                                    }
                                                });
                                        });
                                    }
                                    if option == PrintOption::Door {
                                        mode(ui, cat, &mut value, &[(1, "Warning"), (2, "Pause")], enabled);
                                    }
                                    if option == PrintOption::Purify && options.exhaust_fan {
                                        mode(
                                            ui,
                                            cat,
                                            &mut value,
                                            &[(1, "Internal circulation"), (2, "External exhaust")],
                                            enabled,
                                        );
                                    }
                                    if option == PrintOption::Snapshot {
                                        if enabled && old != 2 {
                                            self.confirm_snapshot = true;
                                        } else if !enabled && old == 2 {
                                            command = Some(Command::SetPrintOption(option, 0, None));
                                        }
                                        return;
                                    }
                                }
                                if value != old || level != original_level {
                                    command = Some(Command::SetPrintOption(option, value, level));
                                }
                            });
                        });
                    }
                    if !PrintOption::ALL.into_iter().any(|opt| options.visible(opt, &config)) {
                        ui.label(cat.tr("No print options reported by this printer."));
                    }
                });
            },
        );
        self.confirm_snapshot &= self.options && options.visible(PrintOption::Snapshot, &config);
        if self.confirm_snapshot {
            Window::new(cat.tr("Confirm Enable Print Status Snapshot")).collapsible(false).default_width(360.)
                .show(ctx, |ui| {
                    ui.label(cat.tr("When enabled, the printer will automatically capture photos of printed parts and upload them to the cloud. Would you like to enable this option?"));
                    ui.horizontal(|ui| {
                        if ui.button(cat.tr("Confirm")).clicked() {
                            command = Some(Command::SetPrintOption(PrintOption::Snapshot, 1, None));
                            self.confirm_snapshot = false;
                        }
                        if ui.button(cat.tr("Cancel")).clicked() {
                            self.confirm_snapshot = false;
                        }
                    });
                });
        }
        command
    }

    pub fn firmware(&mut self, ui: &mut Ui, cat: &Language, s: &MachineStatus, serial: &str) -> Option<Command> {
        let state = &s.upgrade;
        let mut command = None;
        ui.heading(cat.tr("Firmware"));
        ui.label(serial.to_uppercase());
        Grid::new("firmware_versions").show(ui, |ui| {
            ui.label(cat.tr("Printer"));
            ui.label(state.printer_version(s.firmware.get("ota")));
            ui.end_row();
            for (key, module) in s.firmware.iter().filter(|(key, _)| key.as_str() != "ota") {
                ui.label(if module.product_name.is_empty() { key } else { &module.product_name });
                if let Some((current, latest)) = state.versions.get(key).filter(|(current, latest)| current != latest) {
                    ui.label(format!("{current}->{latest}"));
                } else {
                    ui.label(&module.software_version);
                }
                ui.end_row();
            }
        });
        if let Some(status) = state.panel_status() {
            ui.label(cat.tr(status));
            let progress = state.progress_percent();
            ui.add(ProgressBar::new(progress as f32 / 100.).text(format!("{progress}%")));
        }
        if ui.button(cat.tr("Refresh")).clicked() {
            command = Some(Command::GetVersion);
        }
        let retry = state.display == 3 && state.status == "UPGRADE_FAIL";
        if ui.add_enabled(state.has_available_upgrade() || retry, Button::new(cat.tr("Update firmware"))).clicked() {
            self.confirm_firmware = Some(false);
        }
        if ui
            .add_enabled(
                state.consistency_request && !state.is_upgrading(),
                Button::new(cat.tr("Synchronize firmware")),
            )
            .clicked()
        {
            self.confirm_firmware = Some(true);
        }
        if let Some(consistency) = self.confirm_firmware {
            let allowed = if consistency {
                state.consistency_request && !state.is_upgrading()
            } else {
                state.has_available_upgrade() || retry
            };
            Window::new(cat.tr("Update firmware")).id(Id::new("confirm_firmware")).collapsible(false).show(ui.ctx(), |ui| {
                ui.label(cat.tr("Are you sure you want to update? This will take about 10 minutes. Do not turn off the power while the printer is updating."));
                ui.horizontal(|ui| {
                    if ui.add_enabled(allowed, Button::new(cat.tr("Confirm"))).clicked() {
                        command = Some(if consistency { Command::ConfirmFirmwareConsistency } else { Command::ConfirmUpgrade });
                        self.confirm_firmware = None;
                    }
                    if ui.button(cat.tr("Cancel")).clicked() {
                        self.confirm_firmware = None;
                    }
                });
            });
        }
        command
    }

    pub fn part_skip(&mut self, ctx: &Context, cat: &Language, s: &MachineStatus) -> Option<Command> {
        if !self.skip {
            return None;
        }
        let mut result = None;
        Window::new(cat.tr("Skip Objects")).collapsible(false).open(&mut self.skip).show(ctx, |ui| {
            if let Some(parts) = self
                .parts
                .as_mut()
                .filter(|p| p.matches(s) && s.print_options.supports_skip && s.print_options.supports_task_media)
            {
                result = parts.show(ui, cat, &s.skipped_objects);
            } else {
                ui.label(cat.tr("The sliced plate for this print is unavailable."));
            }
        });
        self.skip &= result.is_none();
        result
    }
}

fn mode(ui: &mut Ui, cat: &Language, value: &mut u8, choices: &[(u8, &str)], enabled: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            for &(code, label) in choices {
                ui.selectable_value(value, code, cat.tr(label));
            }
        });
    });
}

fn sensitivity_label(level: Sensitivity) -> &'static str {
    match level {
        Sensitivity::Low => "Low",
        Sensitivity::Medium => "Medium",
        Sensitivity::High => "High",
        Sensitivity::Never => "Never stop",
    }
}

pub(super) fn printing(s: &MachineStatus) -> bool {
    matches!(s.print_state.as_str(), "RUNNING" | "PAUSE" | "SLICING" | "PREPARE")
}

pub(super) struct Parts {
    plate: i32,
    task: String,
    preset: String,
    subtask_id: Option<String>,
    plate_data: orca_project::SkipPlate,
    pick: Option<image::RgbaImage>,
    texture: Option<TextureHandle>,
    selected: BTreeSet<i32>,
    confirm: bool,
    was_skipped: Vec<i32>,
    rendered_selection: BTreeSet<i32>,
    canvas: SkipCanvas,
    started: bool,
}

impl Parts {
    pub fn load(params: &PrintParams) -> Option<Self> {
        let data = orca_project::read_skip_plate(Path::new(&params.filename), params.plate_index).ok()?;
        let pick = data.pick.as_deref().and_then(|bytes| image::load_from_memory(bytes).ok()).map(|i| i.into_rgba8());
        Some(Self {
            plate: params.plate_index,
            task: params.task_name.clone(),
            preset: params.preset_name.clone(),
            subtask_id: None,
            plate_data: data,
            pick,
            texture: None,
            selected: BTreeSet::new(),
            confirm: false,
            started: false,
            was_skipped: Vec::new(),
            rendered_selection: BTreeSet::new(),
            canvas: SkipCanvas::default(),
        })
    }

    pub fn observe(&mut self, s: &MachineStatus) -> bool {
        if self.matches(s) {
            self.started = true;
            if self.subtask_id.is_none() {
                self.subtask_id = report_text(s, "subtask_id").map(str::to_owned);
            }
            return true;
        }
        !self.started
    }

    fn matches(&self, s: &MachineStatus) -> bool {
        matches!(s.print_state.as_str(), "RUNNING" | "PAUSE")
            && s.print_plate.is_none_or(|plate| plate == self.plate)
            && report_text(s, "subtask_name").is_some_and(|name| name == self.task || name == self.preset)
            && self.subtask_id.as_deref().is_none_or(|id| report_text(s, "subtask_id") == Some(id))
    }

    fn show(&mut self, ui: &mut Ui, cat: &Language, skipped: &[i32]) -> Option<Command> {
        let parts = &self.plate_data.objects;
        if self.was_skipped != skipped {
            self.confirm = false;
            self.was_skipped = skipped.to_vec();
            self.texture = None;
            self.selected.retain(|id| !skipped.contains(id));
        }
        if self.rendered_selection != self.selected {
            self.texture = None;
            self.rendered_selection.clone_from(&self.selected);
        }
        if let Some(pick) = &self.pick {
            let texture = self.texture.get_or_insert_with(|| {
                let from_top = self
                    .plate_data
                    .top
                    .as_deref()
                    .and_then(|bytes| image::load_from_memory(bytes).ok())
                    .map(|i| i.into_rgba8());
                let mut colored = pick.clone();
                if let Some(top) = from_top.filter(|top| top.dimensions() == pick.dimensions()) {
                    colored = top;
                } else {
                    for pixel in colored.pixels_mut().filter(|pixel| pixel[3] == 255) {
                        let seed = (pixel[0] ^ pixel[1] ^ pixel[2]).wrapping_mul(31);
                        *pixel = image::Rgba([80 + seed % 100, 190, 125 + seed % 100, 255]);
                    }
                }
                for (color, id) in colored.pixels_mut().zip(pick.pixels()) {
                    if let Some(id) = pick_id(*id) {
                        if skipped.contains(&id) {
                            *color = image::Rgba([159, 159, 159, 255]);
                        } else if self.selected.contains(&id) {
                            *color = image::Rgba([239, 175, 175, 255]);
                        }
                    }
                }
                ui.ctx().load_texture(
                    "skip plate",
                    ColorImage::from_rgba_unmultiplied(
                        [colored.width() as usize, colored.height() as usize],
                        colored.as_raw(),
                    ),
                    TextureOptions::NEAREST,
                )
            });
            if let Some(id) = self.canvas.show(ui, cat, texture.id(), pick, !self.confirm)
                && parts.contains_key(&id)
                && !skipped.contains(&id)
                && !self.selected.remove(&id)
            {
                self.selected.insert(id);
            }
        }
        ui.add_enabled_ui(!self.confirm, |ui| {
            ScrollArea::vertical().max_height(150.).show(ui, |ui| {
                let mut all = parts.keys().all(|id| skipped.contains(id) || self.selected.contains(id));
                if !parts.is_empty() && ui.checkbox(&mut all, cat.tr("Select All")).changed() {
                    self.selected = if all {
                        parts.keys().copied().filter(|id| !skipped.contains(id)).collect()
                    } else {
                        BTreeSet::new()
                    };
                }
                for (id, name) in parts {
                    let already = skipped.contains(id);
                    let mut selected = already || self.selected.contains(id);
                    if ui.add_enabled(!already, Checkbox::new(&mut selected, name)).changed() {
                        if selected {
                            self.selected.insert(*id);
                        } else {
                            self.selected.remove(id);
                        }
                    }
                }
            });
        });
        let total = parts.keys().filter(|id| !skipped.contains(id)).count();
        ui.label(format!("{}{}", self.selected.len(), cat.tr("/%d Selected").replace("%d", &total.to_string())));
        let action = orca_device::skip_objects(parts, &self.selected, skipped, self.plate_data.labeled);
        if self.confirm {
            if matches!(action, Ok(Command::Stop)) {
                ui.label(cat.tr("Skipping all objects."));
                ui.label(cat.tr("The printing job will be stopped. Continue?"));
            } else {
                if let Ok(Command::SkipObjects(ids)) = &action {
                    let format = if ids.len() == 1 { "Skipping %d object." } else { "Skipping %d objects." };
                    ui.label(cat.tr(format).replace("%d", &ids.len().to_string()));
                }
                ui.label(cat.tr("This action cannot be undone. Continue?"));
            }
            if ui.add_enabled(action.is_ok(), Button::new(cat.tr("Confirm"))).clicked() {
                self.confirm = false;
                self.selected.clear();
                return action.ok();
            }
            if ui.button(cat.tr("Cancel")).clicked() {
                self.confirm = false;
            }
        } else {
            let mut apply = ui.add_enabled(action.is_ok(), Button::new(cat.tr("Skip")));
            if let Err(reason) = action {
                apply = apply.on_disabled_hover_text(cat.tr(reason));
            }
            self.confirm = apply.clicked();
        }
        None
    }
}

/// SkipPartCanvas.cpp. Keep the displayed crop and the pick image in the same coordinates.
struct SkipCanvas {
    zoom: i32,
    offset: Vec2,
    pan: bool,
}

impl Default for SkipCanvas {
    fn default() -> Self {
        Self { zoom: 100, offset: Vec2::ZERO, pan: false }
    }
}

impl SkipCanvas {
    fn crop(&mut self) -> Rect {
        let span = 100. / self.zoom as f32;
        self.offset = self.offset.clamp(Vec2::ZERO, Vec2::splat(1. - span));
        Rect::from_min_size(self.offset.to_pos2(), Vec2::splat(span))
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        texture: TextureId,
        pick: &image::RgbaImage,
        enabled: bool,
    ) -> Option<i32> {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.zoom > 100, Button::new("−"))
                    .on_disabled_hover_text(cat.tr("Zoom Out"))
                    .on_hover_text(cat.tr("Zoom Out"))
                    .clicked()
                {
                    self.zoom = (self.zoom - 20).max(100);
                }
                ui.label(format!("{}%", self.zoom));
                if ui
                    .add_enabled(self.zoom < 1000, Button::new("+"))
                    .on_disabled_hover_text(cat.tr("Zoom In"))
                    .on_hover_text(cat.tr("Zoom In"))
                    .clicked()
                {
                    self.zoom = (self.zoom + 20).min(1000);
                }
                ui.toggle_value(&mut self.pan, cat.tr("Drag"));
            });
        });
        let aspect = vec2(pick.width() as f32, pick.height() as f32);
        let sense = if self.pan { Sense::drag() } else { Sense::click() };
        let (rect, response) = ui.allocate_exact_size(aspect * (280. / aspect.max_elem()), sense);
        if enabled && response.hovered() {
            let wheel = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            if wheel != 0. {
                self.zoom = (self.zoom + wheel.signum() as i32 * 10).clamp(100, 1000);
            }
        }
        if enabled && self.pan && response.dragged() {
            self.offset -= response.drag_delta() / rect.size() * (100. / self.zoom as f32);
        }
        let crop = self.crop();
        ui.painter().image(texture, rect, crop, Color32::WHITE);
        if enabled && !self.pan && response.clicked() {
            let pos = response.interact_pointer_pos()?;
            let fraction = (pos - rect.min) / rect.size();
            return pick_object(pick, crop, fraction);
        }
        None
    }
}

fn pick_object(pick: &image::RgbaImage, crop: Rect, fraction: Vec2) -> Option<i32> {
    let uv = crop.min + crop.size() * fraction;
    let x = (uv.x * pick.width() as f32) as u32;
    let y = (uv.y * pick.height() as f32) as u32;
    pick.get_pixel_checked(x, y).copied().and_then(pick_id)
}

#[cfg(test)]
#[test]
fn picking_respects_crop_and_alpha() {
    let mut pick = image::RgbaImage::new(4, 4);
    pick.put_pixel(3, 2, image::Rgba([67, 4, 0, 255]));
    let mut canvas = SkipCanvas { zoom: 200, offset: vec2(0.7, 0.5), pan: true };
    let crop = canvas.crop();
    assert_eq!(crop.min, pos2(0.5, 0.5));
    assert_eq!(pick_object(&pick, crop, vec2(0.8, 0.2)), Some(1091));
    assert_eq!(pick_object(&pick, crop, vec2(0.2, 0.2)), None);
}

fn pick_id(pixel: image::Rgba<u8>) -> Option<i32> {
    (pixel[3] == 255).then_some(i32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]))
}

fn printing_from(s: &MachineStatus, ams: i32) -> bool {
    if !printing(s) {
        return false;
    }
    if let Some(state) = s.extruders["state"].as_i64() {
        let id = (state >> 4) & 15;
        return s.extruders["info"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["id"] == id)
            .and_then(|e| e["snow"].as_i64())
            .is_some_and(|snow| ((snow >> 8) & 255) == i64::from(ams));
    }
    s.ams["tray_now"].as_str().and_then(|tray| tray.parse::<i32>().ok()).is_some_and(|tray| {
        let station = if (128..=135).contains(&tray) || tray >= 254 { tray } else { tray >> 2 };
        station == ams
    })
}

fn report_text<'a>(s: &'a MachineStatus, key: &str) -> Option<&'a str> {
    s.job.get(key)?.as_str().filter(|s| !s.is_empty() && *s != "0")
}

pub(super) struct Drying {
    station: String,
    filament: String,
    temperature: i32,
    hours: i32,
    rotate: bool,
    confirm: bool,
}

impl Drying {
    pub fn new(
        station: &str,
        s: &MachineStatus,
        bundle: Option<&orca_presets::PresetBundle>,
        ids: &BTreeMap<String, String>,
    ) -> Self {
        let mut dialog = Self {
            station: station.into(),
            filament: String::new(),
            temperature: 45,
            hours: 8,
            rotate: false,
            confirm: false,
        };
        if let Some(ams) = s.ams_inventory.stations.get(station) {
            let printing = station.parse().is_ok_and(|id| printing_from(s, id));
            let (_, preset) = recommended(ams, bundle, ids, printing);
            if let Some(preset) = preset {
                dialog.select(preset, ams.kind, printing);
            }
        }
        dialog
    }

    fn select(&mut self, preset: &orca_presets::Preset, kind: u8, printing: bool) {
        self.filament.clone_from(&preset.filament_id);
        let (temperature, hours) = drying_defaults(preset, kind, printing);
        self.temperature = temperature as i32;
        self.hours = hours as i32;
        self.confirm = false;
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        s: &MachineStatus,
        bundle: Option<&orca_presets::PresetBundle>,
        ids: &BTreeMap<String, String>,
    ) -> (bool, Option<Command>) {
        let Some(ams) =
            s.ams_inventory.stations.get(&self.station).filter(|a| a.supports_drying(s.supports_remote_dry))
        else {
            return (false, None);
        };
        let Ok(ams_id) = self.station.parse() else { return (false, None) };
        let printing = printing_from(s, ams_id);
        let mut open = true;
        let mut command = None;
        Window::new(cat.tr("AMS Drying")).collapsible(false).default_width(330.).open(&mut open).show(ctx, |ui| {
            ui.strong(if ams.name.is_empty() { &self.station } else { &ams.name });
            if let Some(temp) = ams.temperature {
                ui.label(format!("{temp:.1} ℃"));
            }
            if let Some(percent) = ams.humidity_percent {
                ui.label(format!("{percent}%"));
            }
            let blockers = ams.drying_blockers();
            if !blockers.is_empty() {
                self.confirm = false;
                for code in blockers {
                    let (title, text) = orca_device::drying_error(code);
                    ui.strong(cat.tr(title));
                    if !text.is_empty() {
                        ui.label(cat.tr(text));
                    }
                }
                if ams.drying.cannot_dry.as_ref().is_some_and(|codes| codes.contains(&3))
                    && ui.button(cat.tr("Unload")).clicked()
                {
                    command = Some(Command::ChangeAmsFilament { load: false, ams_id, slot_id: 255, temps: [210, 210] });
                }
                return;
            }
            if !ams.drying_idle() {
                self.confirm = false;
                if ams.drying.status == Some(5) {
                    ui.strong(cat.tr("Drying Error"));
                    ui.label(cat.tr("Please check the Assistant for troubleshooting"));
                } else {
                    ui.label(cat.tr(match ams.drying.substatus {
                        Some(1) => "Drying-Heating",
                        Some(2) => "Drying-Dehumidifying",
                        _ => "Drying",
                    }));
                }
                if let Some(minutes) = ams.dry_minutes {
                    ui.label(format!("{:02} : {:02}", minutes / 60, minutes % 60));
                }
                if let Some((filament, temperature, hours)) = ams.drying.settings.as_ref() {
                    ui.label(format!("{filament} · {temperature} ℃ · {hours} h"));
                }
                if ui.button(cat.tr("Stop")).clicked() {
                    command = Some(Command::AmsDrying { ams_id, request: None });
                }
                return;
            }

            ui.label(cat.tr("Idle"));
            let all = || bundle.into_iter().flat_map(|b| b.filaments.presets.values()).filter(|p| !p.filament_id.is_empty());
            let mut listed = BTreeSet::new();
            let current = all().find(|preset| preset.filament_id == self.filament);
            let label = current.map_or("Select filament", |p| &p.name);
            ui.add_enabled_ui(!self.confirm, |ui| {
                ComboBox::from_id_salt("dry_filament").selected_text(cat.tr(label)).show_ui(ui, |ui| {
                    for preset in all().filter(|p| listed.insert(&p.filament_id)) {
                        if ui.selectable_label(preset.filament_id == self.filament, &preset.name).clicked() {
                            self.select(preset, ams.kind, printing);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(cat.tr("Temperature"));
                    ui.add(DragValue::new(&mut self.temperature).suffix(" ℃"));
                    ui.label(cat.tr("Time"));
                    ui.add(DragValue::new(&mut self.hours).suffix(" h"));
                });
                ui.checkbox(&mut self.rotate, cat.tr("Rotate spool when drying"));
            });
            let Some(preset) = all().find(|preset| preset.filament_id == self.filament) else { return };
            let (model, minimum, maximum) = ams.drying_limits();
            let mut valid = (minimum..=maximum).contains(&self.temperature);
            if self.temperature > maximum {
                ui.label(format!("{model} maximum drying temperature is {maximum}℃."));
            } else if self.temperature < minimum {
                ui.label(format!("{model} minimum drying temperature is {minimum}℃."));
            }
            let kind = if ams.kind == 3 { "0" } else { "1" };
            if !preset.config.strings("filament_dev_ams_drying_ams_limitations")
                .is_some_and(|types| types.iter().any(|name| name.eq_ignore_ascii_case(kind)))
            {
                ui.label(cat.tr("This filament may not be completely dried."));
            }
            let (recommended, _) = recommended(ams, bundle, ids, printing);
            // Every stored spool has to stand the heat, not only the chosen filament.
            let distortion = bundle.map_or(f64::MAX, |b| distortion(ams, b, ids, Some(preset)));
            if printing && f64::from(self.temperature) > recommended {
                ui.label(cat.tr("This AMS is currently printing. To ensure print quality, the drying temperature cannot exceed the recommended drying temperature."));
                valid = false;
            } else if f64::from(self.temperature) > distortion {
                ui.label(format!("{}({}℃)", cat.tr("The temperature shall not exceed the filament's heat distortion temperature"), distortion as i32));
                valid = false;
            }
            if self.hours < 1 {
                ui.label(cat.tr("Minimum time value cannot be less than 1."));
                valid = false;
            } else if self.hours > 24 {
                ui.label(cat.tr("Maximum time value cannot be greater than 24."));
                valid = false;
            }

            if self.confirm {
                ui.label(cat.tr("Start drying this filament?"));
                if ui.add_enabled(valid, Button::new(cat.tr("Start"))).clicked() {
                    let filament = preset.config.strings("filament_type").and_then(|v| v.first()).cloned().unwrap_or_default();
                    if !filament.is_empty() {
                        command = Some(Command::AmsDrying { ams_id, request: Some(orca_device::AmsDryingRequest {
                            filament,
                            temperature: self.temperature,
                            hours: self.hours,
                            rotate_tray: self.rotate,
                            cooling_temp: drying_scalar(preset, "filament_dev_drying_softening_temperature", 50.) as i32,
                            close_power_conflict: false,
                        }) });
                    }
                    self.confirm = false;
                }
                if ui.button(cat.tr("Cancel")).clicked() {
                    self.confirm = false;
                }
            } else if ui.add_enabled(valid, Button::new(cat.tr("Next"))).clicked() {
                self.confirm = true;
            }
        });
        (open, command)
    }
}

fn drying_scalar(preset: &orca_presets::Preset, key: &str, default: f64) -> f64 {
    preset
        .config
        .floats(key)
        .and_then(|values| values.first())
        .copied()
        .or_else(|| preset.config.float(key))
        .unwrap_or(default)
}

fn drying_defaults(preset: &orca_presets::Preset, kind: u8, printing: bool) -> (f64, f64) {
    let index = usize::from(kind == 4) + if printing { 2 } else { 0 };
    let read = |key, fallback| {
        preset.config.floats(key).and_then(|v| v.get(index).or_else(|| v.first())).copied().unwrap_or(fallback)
    };
    (read("filament_dev_ams_drying_temperature", 45.), read("filament_dev_ams_drying_time", 8.))
}

/// `GetFilamentDryingPreset` of a spool. Unknown filaments count as PLA.
fn stored<'a>(
    tray: &orca_device::AmsTray,
    kind: u8,
    bundle: &'a orca_presets::PresetBundle,
    ids: &BTreeMap<String, String>,
) -> Option<&'a orca_presets::Preset> {
    let presets = &bundle.filaments.presets;
    let own = presets.values().find(|p| {
        !p.filament_id.is_empty()
            && (p.filament_id == *ids.get(&tray.filament_id).unwrap_or(&tray.filament_id)
                || p.setting_id == tray.setting_id && !tray.setting_id.is_empty())
    });
    own.filter(|_| !tray.material.is_empty()).or_else(|| pla(kind, bundle, ids))
}
/// The lowest temperature that softens a spool in the AMS (`update_filament_guide_info`).
fn distortion(
    ams: &orca_device::AmsStation,
    bundle: &orca_presets::PresetBundle,
    ids: &BTreeMap<String, String>,
    chosen: Option<&orca_presets::Preset>,
) -> f64 {
    let spools: Vec<_> = ams.trays.values().filter(|tray| tray.exists).collect();
    let presets = spools.iter().filter_map(|tray| stored(tray, ams.kind, bundle, ids));
    presets
        .chain(chosen.filter(|_| !spools.is_empty()))
        .map(|p| drying_scalar(p, "filament_dev_ams_drying_heat_distortion_temperature", f64::MAX))
        .fold(f64::MAX, f64::min)
}
fn pla<'a>(
    kind: u8,
    bundle: &'a orca_presets::PresetBundle,
    ids: &BTreeMap<String, String>,
) -> Option<&'a orca_presets::Preset> {
    let presets = &bundle.filaments.presets;
    let id = ids.get("GFA00").map_or("GFA00", String::as_str);
    presets.values().find(|p| p.filament_id == id).or_else(|| {
        presets.values().find(|p| {
            !p.filament_id.is_empty()
                && drying_defaults(p, kind, false).0 > 0.
                && p.config.strings("filament_type").and_then(|v| v.first()).is_some_and(|t| t == "PLA")
        })
    })
}

fn recommended<'a>(
    ams: &orca_device::AmsStation,
    bundle: Option<&'a orca_presets::PresetBundle>,
    ids: &BTreeMap<String, String>,
    printing: bool,
) -> (f64, Option<&'a orca_presets::Preset>) {
    let Some(bundle) = bundle else { return (f64::MAX, None) };
    let limit = |preset: &orca_presets::Preset| {
        let (temperature, _) = drying_defaults(preset, ams.kind, printing);
        if printing {
            temperature
                .min(drying_scalar(preset, "filament_dev_drying_softening_temperature", f64::MAX))
                .min(drying_scalar(preset, "filament_dev_ams_drying_heat_distortion_temperature", f64::MAX))
        } else {
            temperature
        }
    };
    let best = ams
        .trays
        .values()
        .filter(|tray| tray.exists && !tray.material.is_empty())
        .filter_map(|tray| stored(tray, ams.kind, bundle, ids))
        .min_by(|a, b| limit(a).total_cmp(&limit(b)))
        .or_else(|| pla(ams.kind, bundle, ids));
    best.map_or((f64::MAX, None), |p| (limit(p), Some(p)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_image_ids_use_all_three_color_bytes_and_ignore_transparent_pixels() {
        assert_eq!(pick_id(image::Rgba([0x23, 0x45, 0x01, 255])), Some(0x14523));
        assert_eq!(pick_id(image::Rgba([0x23, 0x45, 0x01, 0])), None);
    }

    #[test]
    fn drying_is_limited_by_every_stored_spool() -> orca_presets::Result<()> {
        use orca_config::{SubstitutionContext, SubstitutionRule};
        let mut b = orca_presets::PresetBundle::default();
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        for (name, id, limit) in [("PLA", "GFA00", "55"), ("ABS", "GFB00", "100"), ("PETG", "GFG00", "70")] {
            let data = serde_json::json!({"name": name, "version": "2.5.5", "filament_type": [name],
                "filament_dev_ams_drying_heat_distortion_temperature": [limit]});
            let kind = orca_presets::Kind::Filament;
            let mut preset = b.filaments.parse_user(kind, &serde_json::to_vec(&data)?, &mut context)?;
            preset.filament_id = id.into();
            b.filaments.presets.insert(name.into(), preset);
        }
        let mut status = MachineStatus::default();
        let mut limit = |trays: &str| {
            let text = format!(
                r#"{{"print":{{"command":"push_status","ams":{{"ams_exist_bits":"1","tray_exist_bits":"3","ams":[{{"id":"0","tray":[{trays}]}}]}}}}}}"#
            );
            status.apply(&text).unwrap();
            distortion(&status.ams_inventory.stations["0"], &b, &BTreeMap::new(), b.filaments.find("ABS"))
        };
        let abs = r#"{"id":"0","tray_type":"ABS","tray_info_idx":"GFB00"}"#;
        assert_eq!(limit(&format!(r#"{abs},{{"id":"1","tray_type":"PETG","tray_info_idx":"GFG00"}}"#)), 70.);
        // A spool that nobody knows is treated as PLA.
        assert_eq!(limit(&format!(r#"{abs},{{"id":"1","tray_type":"","tray_info_idx":""}}"#)), 55.);
        Ok(())
    }

    #[test]
    fn only_the_ams_feeding_the_current_extruder_has_printing_limits() {
        let mut status = MachineStatus::default();
        status.apply(r#"{"print":{"command":"push_status","gcode_state":"RUNNING","ams":{"tray_now":"5"}}}"#).unwrap();
        assert!(printing_from(&status, 1));
        assert!(!printing_from(&status, 0));
        status.apply(r#"{"print":{"command":"push_status","device":{"extruder":{"state":18,"info":[{"id":0,"snow":256},{"id":1,"snow":32769}]}}}}"#).unwrap();
        assert!(printing_from(&status, 128));
        assert!(!printing_from(&status, 1));
    }
}
