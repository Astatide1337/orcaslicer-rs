//! SelectMachineDialog::get_ams_mapping_result using the reconciled station inventory.
use super::*;
use orca_device::{Filament, MachineStatus, MappingOptions, Station, Tray, ams_filament_mapping};
use serde_json::json;

fn rgba(color: &str) -> [u8; 4] {
    let hex = color.trim_start_matches('#');
    match u32::from_str_radix(hex, 16) {
        Ok(c) if hex.len() == 6 => ((c << 8) | 255).to_be_bytes(),
        Ok(c) if hex.len() == 8 => c.to_be_bytes(),
        _ => [255; 4],
    }
}
pub(super) fn trays(s: &MachineStatus) -> Vec<Tray> {
    let inventory = &s.ams_inventory;
    let mut result = vec![];
    for (key, unit) in &inventory.stations {
        let Ok(ams @ 0..=253) = key.parse::<i32>() else { continue };
        let station = match unit.kind {
            2 => Station::AmsLite,
            3 => Station::N3f,
            4 => Station::N3s,
            5 => Station::AmsLiteMixed,
            _ => Station::Ams,
        };
        for (name, data) in &unit.trays {
            let Ok(slot @ 0..=31) = name.parse::<i32>() else { continue };
            let Some(id) = inventory.tray_index(ams, slot) else { continue };
            // Older saved reports have neither occupancy bits nor preset IDs.
            let sparse = s.ams.get("tray_exist_bits").is_none() && inventory.tray_bits == 0;
            let mut material = data.material.clone();
            if sparse && material.is_empty() {
                material = s.ams["ams"]
                    .as_array()
                    .and_then(|units| units.iter().find(|u| u["id"] == *key))
                    .and_then(|u| u["tray"].as_array())
                    .and_then(|slots| slots.iter().find(|t| t["id"] == *name))
                    .and_then(|t| t["tray_type"].as_str())
                    .unwrap_or_default()
                    .into();
            }
            let loaded = !data.placeholder && (data.exists || sparse && !material.is_empty());
            let bit = if station == Station::N3s { ams - 128 + 16 } else { id };
            let reading = inventory.reading_bits & 1u64.checked_shl(bit as u32).unwrap_or(0) != 0;
            let ready = loaded && !reading && !material.is_empty() && !data.color.is_empty();
            let filament = Filament { id, material, filament_id: data.filament_id.clone(), rgba: rgba(&data.color) };
            result.push(Tray {
                station,
                ams,
                slot,
                extruders: unit.extruders,
                ready,
                loaded,
                filament,
                color: data.color.clone(),
                ctype: data.color_type,
                colors: data.colors.clone(),
            });
        }
    }
    result
}
pub(crate) fn slot_name(ams: i32, slot: i32) -> String {
    match ams {
        0..=25 => format!("{}{}", (b'A' + ams as u8) as char, slot + 1),
        254 | 255 => format!("Ext {}", 256 - ams),
        _ => format!("{}-{}", ams, slot + 1),
    }
}
pub(super) fn label(t: &Tray) -> String {
    format!("{}  {}  {}", slot_name(t.ams, t.slot), t.filament.material, t.color)
}
fn inlet(s: &MachineStatus, ams: i32) -> Option<u8> {
    s.ams_inventory.stations.get(&ams.to_string())?.switch_input.map(|input| 1 - input)
}
fn identity(t: &Tray) -> (&Filament, bool, [bool; 2], i32, i32, &[String]) {
    (&t.filament, t.ready, t.extruders, t.ams, t.slot, &t.colors)
}
pub(super) struct Dialog {
    revision: (u64, usize),
    filaments: Vec<Filament>,
    trays: Vec<Tray>,
    selected: Vec<i32>,
    use_ams: bool,
    switch: (bool, bool),
    timelapse: bool,
    leveling: bool,
    sequence: Option<ams_position::Sequence>,
    times: [f64; 2],
    advice_open: bool,
}
impl Dialog {
    pub(super) fn new(e: &Editor, bundle: Option<&orca_presets::PresetBundle>, s: &MachineStatus) -> Self {
        let c = &e.scene.config;
        let colors = c.strings("filament_colour").unwrap_or_default();
        let filaments: Vec<_> = c
            .strings("filament_type")
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, material)| {
                let id = bundle
                    .and_then(|b| b.filaments.find(b.filament_names.get(i)?))
                    .map(|p| p.filament_id.clone())
                    .unwrap_or_default();
                Filament {
                    id: i as i32,
                    material: material.clone(),
                    filament_id: id,
                    rgba: colors.get(i).map_or([255; 4], |s| rgba(s)),
                }
            })
            .collect();
        let trays = trays(s);
        let (_, matches) = ams_filament_mapping(
            &filaments,
            &trays,
            MappingOptions { ams: [true, false], external: [false; 2], prefer_ams: true },
        );
        let selected = matches.into_iter().map(|m| m.tray_id).collect();
        Self {
            revision: (e.revision, e.scene.current),
            filaments,
            switch: (
                c.bool("enable_filament_dynamic_map").unwrap_or(false),
                c.bool("has_filament_switcher").unwrap_or(false),
            ),
            timelapse: false,
            leveling: false,
            sequence: None,
            times: ["machine_load_filament_time", "machine_unload_filament_time"].map(|key| c.float(key).unwrap_or(0.)),
            advice_open: false,
            use_ams: trays.iter().any(|t| t.ready),
            trays,
            selected,
        }
    }
    pub(super) fn load_advice(&mut self, out: &job::Output, e: &Editor) {
        let plate = e.scene.current;
        let file = out.path(plate).with_file_name("sliced.gcode.3mf");
        self.sequence = ams_position::Sequence::read(&file, plate + 1);
    }

    fn advice(&self, s: &MachineStatus) -> Option<ams_position::Advice> {
        if !self.use_ams {
            return None;
        }
        let current = self
            .filaments
            .iter()
            .enumerate()
            .filter_map(|(i, _)| {
                let tray = self.mapped(i)?;
                let input = inlet(s, tray.ams)?;
                Some((i, input))
            })
            .collect();
        self.sequence.as_ref()?.advice(s.has_filament_track_switch, &current, self.times)
    }

    fn advice_panel(&mut self, ctx: &Context, cat: &Language, s: &MachineStatus, advice: ams_position::Advice) {
        let response = Modal::new(Id::new("suggested AMS position")).show(ctx, |ui| {
            ui.set_width(560.);
            ui.heading(cat.tr("Suggested rearrangement"));
            let time = ams_position::format_time(advice.seconds);
            ui.label(cat.tr("Based on the diagram below, rearrange the filaments on the printer for optimal results to save approximately %s.").replace("%s", &time));
            ui.label(cat.tr("Filament Status:"));
            ui.strong(cat.tr("Filament Track Switch"));
            ui.columns(2, |columns| {
                for (input, ui) in columns.iter_mut().enumerate() {
                    ui.strong(cat.tr(["Filament Inlet A", "Filament Inlet B"][input]));
                    ScrollArea::vertical().id_salt(input).max_height(220.).show(ui, |ui| {
                        for tray in self.trays.iter().filter(|tray| inlet(s, tray.ams) == Some(input as u8)) {
                            let used = self.selected.iter().any(|&slot| slot == tray.filament.id);
                            let adjust = advice.moves.keys().any(|&f| self.mapped(f).is_some_and(|t| t.filament.id == tray.filament.id));
                            let status = if adjust {cat.tr("Position adjustment required")} else if !used {cat.tr("Unused")} else {""};
                            ui.horizontal(|ui| {
                                let [r, g, b, a] = tray.filament.rgba;
                                ui.label(RichText::new("■").color(Color32::from_rgba_unmultiplied(r, g, b, a)));
                                ui.label(slot_name(tray.ams, tray.slot));
                                ui.label(if tray.loaded { &tray.filament.material } else { cat.tr("Empty") });
                                ui.weak(status);
                            });
                        }
                    });
                }
            });
            if advice.moves.is_empty() {
                ui.label(cat.tr("Summary: This is currently the most suitable position for placement."));
            } else {
                ui.label(cat.tr("Summary:"));
                for (&f, &target) in &advice.moves {
                    let Some(tray) = self.mapped(f) else { continue };
                    let text = cat.tr("The No.%d slicing filament is matched to '%s'. Assigning it to '%s' can save printing time.");
                    let (left, right) = text.split_once("%s").unwrap_or((text, ""));
                    ui.label(format!("{}{}{}", left.replace("%d", &(f + 1).to_string()), slot_name(tray.ams, tray.slot),
                        right.replace("%s", cat.tr(["AMS on Filament Inlet A", "AMS on Filament Inlet B"][usize::from(target)]))));
                }
                ui.label(cat.tr("*Tips: If you have moved the spool position on the machine, please close this page and re‑match the filament."));
            }
            ui.horizontal(|ui| {
                if ui.button(cat.tr("Refresh")).clicked() {
                    self.trays = trays(s);
                }
                if ui.button(cat.tr("Close")).clicked() { ui.close(); }
            });
        });
        self.advice_open = !response.should_close();
    }

    pub(super) fn current(&self, e: &Editor, s: &MachineStatus) -> bool {
        self.revision == (e.revision, e.scene.current)
            && (self.advice_open || self.trays.iter().map(identity).eq(trays(s).iter().map(identity)))
    }
    fn mapped(&self, i: usize) -> Option<&Tray> {
        self.trays.iter().find(|t| {
            t.ready
                && t.filament.id == *self.selected.get(i).unwrap_or(&-1)
                && t.filament.material == self.filaments[i].material
        })
    }
    fn valid(&self) -> bool {
        !self.filaments.is_empty()
            && if self.use_ams {
                (0..self.filaments.len()).all(|i| self.mapped(i).is_some())
            } else {
                self.filaments.len() == 1
            }
    }
    pub(super) fn allowed(
        &self,
        s: &MachineStatus,
        blacklist: &orca_device::FilamentBlacklist,
        model: &str,
        mut note: impl FnMut(&str),
    ) -> bool {
        let mut allowed = controls::can_send(s);
        let ready = s.ams_inventory.stations.values().all(|u| u.switch_input.is_some() && u.extruders.contains(&true));
        let (warning, blocker) = orca_device::track_switch_issues(
            s.checks_track_switch,
            self.switch.0 || self.switch.1,
            s.has_filament_track_switch,
            ready,
            self.switch.0,
        );
        if let Some(w) = warning {
            note(w.message());
        }
        if let Some(b) = blocker {
            note(b.message());
            allowed = false;
        }
        if s.rack_mapping.pending.is_some() {
            note("The printer is calculating nozzle mapping.");
        }
        if self.use_ams {
            for (i, f) in self.filaments.iter().enumerate() {
                let Some(t) = self.mapped(i) else { continue };
                let check = orca_device::FilamentCheck {
                    model_id: model.into(),
                    fila_id: f.filament_id.clone(),
                    fila_type: f.material.clone(),
                    ams_id: t.ams,
                    slot_id: t.slot,
                    has_filament_switch: s.has_filament_track_switch,
                    ..Default::default()
                };
                for (kind, notices) in blacklist.check(&check, false) {
                    allowed &= kind != "prohibition";
                    for notice in notices {
                        note(&notice.message);
                    }
                }
            }
        }
        allowed && self.valid()
    }
    pub(super) fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        s: &MachineStatus,
        blacklist: &orca_device::FilamentBlacklist,
        model: &str,
    ) -> (bool, bool) {
        if self.advice_open {
            if let Some(advice) = self.advice(s) {
                self.advice_panel(ctx, cat, s, advice);
                return (true, false);
            }
            self.advice_open = false;
        }
        let mut open = true;
        let mut print = false;
        let mut cancel = false;
        Window::new(cat.tr("Print plate")).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.heading(cat.tr("AMS mapping"));
            ui.add_enabled(!self.trays.is_empty(), Checkbox::new(&mut self.use_ams, cat.tr("Use AMS")));
            for (i, f) in self.filaments.iter().enumerate() {
                let selected_label = self.mapped(i).map(label).unwrap_or_else(|| cat.tr("Select").to_owned());
                ui.horizontal(|ui| {
                    ui.label(format!("{} · {}  {:08X}", i + 1, f.material, u32::from_be_bytes(f.rgba)));
                    if self.use_ams {
                        ComboBox::from_id_salt(i).selected_text(selected_label).show_ui(ui, |ui| {
                            for tray in self.trays.iter().filter(|t| t.ready && t.filament.material == f.material) {
                                ui.selectable_value(&mut self.selected[i], tray.filament.id, label(tray));
                            }
                        });
                    } else {
                        ui.label(cat.tr("External spool"));
                    }
                });
            }
            if let Some(advice) = self.advice(s)
                && advice.seconds >= 1.
                && !advice.moves.is_empty()
                && ui
                    .link(
                        cat.tr("Recommended filament arrangement saves %s->")
                            .replace("%s", &ams_position::format_time(advice.seconds)),
                    )
                    .clicked()
            {
                self.advice_open = true;
            }
            let allowed = self.allowed(s, blacklist, model, |msg| {
                ui.label(cat.tr(msg));
            });
            ui.horizontal(|ui| {
                print = ui.add_enabled(allowed, Button::new(cat.tr("Print"))).clicked();
                cancel = ui.button(cat.tr("Cancel")).clicked();
            });
            ui.checkbox(&mut self.leveling, cat.tr("Auto Bed Leveling"));
            ui.checkbox(&mut self.timelapse, cat.tr("Timelapse"));
            if s.storage.timelapse_requires_sdcard(true, self.timelapse, false, false) {
                ui.label("Timelapse requires an SD card.");
            } else if self.timelapse && s.storage.timelapse_storage_low("external") {
                ui.label(cat.tr("Low external storage. This timelapse will overwrite the oldest video files."));
            }
        });
        (open && !cancel, print)
    }
    pub(super) fn params(&self, printer: &Discovery, out: &job::Output, e: &Editor) -> Result<PrintParams, String> {
        let path = out.path(e.scene.current).with_file_name("sliced.gcode.3mf");
        if !path.is_file() || !self.valid() || self.revision != (e.revision, e.scene.current) {
            return Err("Slice again before printing".into());
        }
        let name = e.scene.model.objects.first().map(|o| o.name.clone()).unwrap_or_default();
        let mut p = PrintParams {
            config_filename: path.with_file_name("project.3mf").to_str().ok_or("Invalid filename")?.into(),
            filename: path.to_str().ok_or("Invalid filename")?.into(),
            print_type: "from_normal".into(),
            preset_name: format!("{}_plate_{}", name, e.scene.current + 1),
            task_name: name.clone(),
            project_name: name,
            plate_index: (e.scene.current + 1) as i32,
            dev_name: printer.dev_name.clone(),
            dev_ip: printer.dev_ip.clone(),
            connection_type: "lan".into(),
            task_use_ams: self.use_ams,
            task_record_timelapse: self.timelapse,
            task_bed_leveling: self.leveling,
            ..Default::default()
        };
        if self.use_ams {
            let mut v1 = vec![];
            let mut info = vec![];
            for (i, f) in self.filaments.iter().enumerate() {
                let t = self.mapped(i).ok_or("Incomplete AMS mapping")?;
                v1.push(json!({"ams_id":t.ams,"slot_id":t.slot}));
                info.push(json!({"ams":t.filament.id,"filamentType":f.material,"filamentId":f.filament_id,"sourceColor":format!("{:08X}",u32::from_be_bytes(f.rgba)),"targetColor":t.color}));
            }
            p.ams_mapping = json!(self.selected).to_string();
            p.ams_mapping2 = json!(v1).to_string();
            p.ams_mapping_info = json!(info).to_string();
        }
        Ok(p)
    }
}
