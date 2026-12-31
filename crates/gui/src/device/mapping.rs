//! SelectMachineDialog::get_ams_mapping_result using the reconciled station inventory.
use super::*;
mod rack;
use orca_config::{
    enums::{ConfigEnum, NozzleVolumeType as Volume},
    variants::effective_physical_extruder_map,
};
use orca_device::{
    Choice, Filament, LogicalNozzle, MachineStatus, MappingOptions, Notice, NozzleFlow, PlateFilament, PrintCheck,
    PrintOption, PrintStatus, PrinterConfig, Source, Station, Tray, ams_filament_mapping,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
/// The slots of the stations and the spools beside the printer.
fn sources(s: &MachineStatus) -> Vec<Tray> {
    let mut list = trays(s);
    if s.has_filament_track_switch {
        return list;
    }
    let sides = if s.readiness.extruder_count == 2 { &[255, 254][..] } else { &[255] };
    for &ams in sides {
        let text = |key: &str| s.external_tray(ams).and_then(|t| t[key].as_str()).unwrap_or_default().to_string();
        let color = text("tray_color");
        list.push(Tray {
            station: Station::External,
            ams,
            slot: 0,
            extruders: [ams == 255, ams == 254],
            ready: true,
            loaded: true,
            filament: Filament {
                id: ams,
                material: text("tray_type"),
                filament_id: text("tray_info_idx"),
                rgba: rgba(&color),
            },
            color,
            ctype: 0,
            colors: vec![],
        });
    }
    list
}
pub(crate) fn slot_name(ams: i32, slot: i32) -> String {
    match ams {
        0..=25 => format!("{}{}", (b'A' + ams as u8) as char, slot + 1),
        // GUI_App::transition_tridid names single-slot AMS HT units by station.
        128..=135 => format!("HT-{}", (b'A' + (ams - 128) as u8) as char),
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
/// The steps before a print, with their names in the settings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Timelapse,
    Leveling,
    Flow,
    Offset,
    SharedValue,
}
const STEPS: [(Step, &str, &str); 5] = [
    (Step::Timelapse, "timelapse", "Timelapse"),
    (Step::Leveling, "bed_leveling", "Auto Bed Leveling"),
    (Step::Flow, "flow_cali", "Flow Dynamics Calibration"),
    (Step::Offset, "nozzle_offset_cali", "Nozzle Offset Calibration"),
    (Step::SharedValue, "pa_value", "Shared PA Profile"),
];
const SWITCH: &[Choice] = &[Choice::On, Choice::Off];
const AUTOMATIC: &[Choice] = &[Choice::Auto, Choice::On, Choice::Off];

pub(super) enum Action {
    Print,
    Upload,
    RackPosition(i32, i32),
    Command(Command),
    /// Shows the files on the printer.
    Files,
}
pub(super) struct Dialog {
    revision: (u64, usize),
    all_project: Option<String>,
    /// The printer's model and its settings, then those that the plate was sliced for.
    printer: (String, Value),
    sliced_for: (String, Value),
    filaments: Vec<PlateFilament>,
    colors: Vec<[u8; 4]>,
    /// The IDs of all filaments of the project, without the mixed ones in the second number.
    project: (usize, usize),
    filament_maps: Vec<i32>,
    diameters: Vec<f64>,
    volumes: Vec<Volume>,
    trays: Vec<Tray>,
    selected: Vec<i32>,
    /// Filaments move between nozzles, and the project counts on a track switch.
    switch: (bool, bool),
    no_timelapse: Option<String>,
    slice_warnings: Vec<String>,
    steps: [Choice; 5],
    internal: bool,
    /// The message about the nozzle's diameter that the user accepted.
    accepted: Option<Notice>,
    softens_at: BTreeMap<String, i32>,
    sequence: Option<ams_position::Sequence>,
    times: [f64; 2],
    advice_open: bool,
    confirming: bool,
    external_change_assist: bool,
    rack: rack::Rack,
}

/// The first value of a filament setting.
fn first(config: &orca_config::DynamicConfig, key: &str) -> Option<i32> {
    config.ints(key).and_then(|v| v.first().copied())
}

impl Dialog {
    pub(super) fn new(
        e: &Editor,
        bundle: Option<&orca_presets::PresetBundle>,
        s: &MachineStatus,
        out: &job::Output,
        root: &Path,
        printer: &str,
    ) -> Self {
        let c = &e.scene.config;
        let plate = e.scene.current;
        let file = out.path(plate).with_file_name("sliced.gcode.3mf");
        let needs = orca_project::read_plate_needs(&file, plate + 1).unwrap_or_default();
        let diameters = c.floats("nozzle_diameter").unwrap_or_default().to_vec();
        let physical = effective_physical_extruder_map(c.ints("physical_extruder_map"), diameters.len() as i32);
        let logical_nozzle = |id: &usize| {
            let nozzle = needs.nozzles.iter().find(|n| n.id == *id)?;
            Some(LogicalNozzle {
                group: *id as i32,
                extruder: nozzle.extruder as i32,
                diameter: nozzle.diameter.to_string(),
                flow: match nozzle.volume {
                    Volume::HighFlow => NozzleFlow::HighFlow,
                    Volume::TPUHighFlow => NozzleFlow::TpuHighFlow,
                    Volume::E3DHighFlow => NozzleFlow::E3dHighFlow,
                    _ => NozzleFlow::Standard,
                },
            })
        };
        let nozzle = |id: &usize| {
            let mut nozzle = logical_nozzle(id)?;
            nozzle.extruder = *physical.get(nozzle.extruder as usize)?;
            Some(nozzle)
        };
        let presets = || bundle.into_iter().flat_map(|b| b.filaments.presets.values());
        let (mut hardness, mut softens_at) = (BTreeMap::new(), BTreeMap::new());
        for preset in presets() {
            if preset.vendor.as_deref() == Some("BBL")
                && let Some(kind) = preset.config.strings("filament_type").and_then(|v| v.first())
                && let Some(value) = first(&preset.config, "required_nozzle_HRC")
            {
                hardness.insert(kind.clone(), value);
            }
            if !preset.filament_id.is_empty()
                && let Some(value) = first(&preset.config, "temperature_vitrification")
            {
                softens_at.entry(preset.filament_id.clone()).or_insert(value);
            }
        }
        let texts = |key: &str, i: usize| c.strings(key).and_then(|v| v.get(i)).cloned().unwrap_or_default();
        let filaments: Vec<_> = needs
            .filaments
            .iter()
            .map(|(id, nozzles)| {
                let (material, shown) = c.get_filament_type(*id);
                let preset = bundle.and_then(|b| b.filaments.find(b.filament_names.get(*id)?));
                let filament_id = preset.map(|p| p.filament_id.clone()).unwrap_or_default();
                PlateFilament {
                    id: *id,
                    material: material.into(),
                    shown: shown.into(),
                    name: presets().find(|p| p.filament_id == filament_id).map(|p| p.alias.clone()).unwrap_or_default(),
                    vendor: texts("filament_vendor", *id),
                    chamber: c.ints("chamber_temperature").and_then(|v| v.get(*id)).copied().unwrap_or(0),
                    hardness: hardness.get(shown).copied().unwrap_or(0),
                    nozzles: nozzles.iter().filter_map(nozzle).collect(),
                    filament_id,
                    source: None,
                }
            })
            .collect();
        let count = c.strings("filament_type").map_or(0, <[_]>::len);
        let mixed = c.bools("filament_is_mixed").unwrap_or_default().iter().filter(|m| **m != 0).count();
        let sliced_for = bundle.and_then(|b| {
            let name = c.string("printer_model")?;
            b.vendors.values().flat_map(|v| v.models.values()).find(|m| m.name == name).map(|m| m.model_id.clone())
        });
        let settings = |model: &str| PrinterConfig::read(root, model).map(|c| c.base().clone()).unwrap_or(Value::Null);
        let sliced_for = sliced_for.unwrap_or_default();
        let mut dialog = Self {
            revision: (e.revision, plate),
            all_project: None,
            printer: (
                printer.into(),
                PrinterConfig::read(root, printer).map_or(Value::Null, |c| {
                    c.settings_for_firmware(s.firmware.get("ota").map_or("", |m| &m.software_version))
                }),
            ),
            sliced_for: (sliced_for.clone(), settings(&sliced_for)),
            colors: filaments.iter().map(|f| rgba(&texts("filament_colour", f.id))).collect(),
            selected: vec![-1; filaments.len()],
            filaments,
            project: (count, count - mixed.min(count)),
            filament_maps: needs.filament_maps,
            volumes: c
                .enums("nozzle_volume_type")
                .unwrap_or_default()
                .iter()
                .map(|v| Volume::from_i32(*v).unwrap_or(Volume::Standard))
                .collect(),
            diameters,
            trays: sources(s),
            switch: (needs.moves, c.bool("has_filament_switcher").unwrap_or(false)),
            no_timelapse: needs.no_timelapse,
            slice_warnings: needs.warning_messages,
            steps: [Choice::Off; 5],
            internal: s.readiness.internal_timelapse,
            accepted: None,
            softens_at,
            sequence: ams_position::Sequence::read(&file, plate + 1, &needs.nozzles),
            times: ["machine_load_filament_time", "machine_unload_filament_time"].map(|key| c.float(key).unwrap_or(0.)),
            advice_open: false,
            confirming: false,
            external_change_assist: false,
            rack: rack::Rack::new(needs.nozzles.iter().filter_map(|n| logical_nozzle(&n.id)), c, count),
        };
        dialog.assign(s);
        dialog
    }

    /// `do_ams_mapping`: each side has its own stations, and its own spool when it has none.
    fn assign(&mut self, s: &MachineStatus) {
        let sides = if self.two_sided(s) { &[0, 1][..] } else { &[0] };
        for &side in sides {
            let own: Vec<_> = (0..self.filaments.len()).filter(|i| sides.len() == 1 || self.side(*i) == side).collect();
            let wanted: Vec<_> = own
                .iter()
                .map(|i| Filament {
                    id: *i as i32,
                    material: self.filaments[*i].material.clone(),
                    filament_id: self.filaments[*i].filament_id.clone(),
                    rgba: self.colors[*i],
                })
                .collect();
            let stations = self.trays.iter().any(|t| t.station != Station::External && t.extruders[side]);
            let any = !s.ams_inventory.stations.is_empty();
            let at = |on: bool| std::array::from_fn(|i| on && i == side);
            // A single extruder takes its own spool only on a printer without any station.
            let external = !s.has_filament_track_switch && (!any || sides.len() == 2 && !stations);
            let options = MappingOptions { ams: at(any), external: at(external), prefer_ams: true };
            for (i, found) in own.iter().zip(ams_filament_mapping(&wanted, &self.trays, options).1) {
                self.selected[*i] = found.tray_id;
            }
        }
    }

    fn two_sided(&self, s: &MachineStatus) -> bool {
        self.diameters.len() > 1 && s.readiness.extruder_count > 1
    }
    fn side(&self, i: usize) -> usize {
        self.filaments[i].nozzles.first().map_or(0, |n| usize::from(n.extruder == 1))
    }

    /// `update_option_opts`: what the printer can do before the print.
    fn choices(&self, step: Step, s: &MachineStatus) -> &'static [Choice] {
        let model = &self.printer.1;
        let on = |key: &str| model["print"][key].as_bool().unwrap_or(false);
        let series = model["printer_series"].as_str().unwrap_or_default();
        match step {
            Step::Timelapse => SWITCH,
            Step::Leveling => match model["print"]["support_bed_leveling"].as_i64() {
                Some(2) => AUTOMATIC,
                Some(1) => SWITCH,
                _ => &[],
            },
            Step::Flow if !s.readiness.calibrates_flow(series) => &[],
            Step::Flow => {
                let soft = model["auto_cali_not_support_filaments"].as_array();
                let soft = soft.is_some_and(|l| self.filaments.iter().any(|f| l.contains(&json!(f.filament_id))));
                if on("support_auto_flow_calibration") && !soft { AUTOMATIC } else { SWITCH }
            }
            Step::Offset => {
                if on("support_nozzle_offset_calibration") {
                    AUTOMATIC
                } else {
                    &[]
                }
            }
            Step::SharedValue if s.readiness.shares_pressure_advance => {
                if self.shown(Step::Flow, s) == Some(Choice::Off) { SWITCH } else { &[] }
            }
            Step::SharedValue => &[],
        }
    }
    fn shown(&self, step: Step, s: &MachineStatus) -> Option<Choice> {
        (!self.choices(step, s).is_empty()).then_some(self.steps[step as usize])
    }

    /// `canEnableTimelapse`
    fn timelapse_block(&self, s: &MachineStatus) -> Option<&'static str> {
        use orca_device::SdCard;
        let ready = &s.readiness;
        if self.printer.1["print"]["support_timelapse"] != true {
            return Some("Timelapse is not supported on this printer.");
        }
        if !ready.internal_timelapse && !ready.timelapse_kit {
            match ready.card {
                SdCard::Normal => {}
                SdCard::Missing => return Some("Timelapse is not supported while the storage does not exist."),
                SdCard::Abnormal => return Some("Timelapse is not supported while the storage is unavailable."),
                SdCard::ReadOnly => return Some("Timelapse is not supported while the storage is readonly."),
            }
        }
        self.no_timelapse.as_deref().map(|code| match code {
            "10014001" => {
                "When spiral vase mode is enabled, machines with I3 structure will not generate timelapse videos."
            }
            _ => "The current printer does not support timelapse in Traditional Mode when printing By-Object.",
        })
    }

    /// `load_option_vals`: the choices of the last print on this model.
    pub(super) fn load(&mut self, s: &MachineStatus, settings: &Value) {
        for (step, key, _) in STEPS {
            let saved = &settings[&self.printer.0][key];
            let allowed = self.choices(step, s);
            let saved = allowed.iter().find(|c| *saved == c.name());
            let usual = if allowed.contains(&Choice::Auto) { Choice::Auto } else { Choice::On };
            self.steps[step as usize] = saved.copied().unwrap_or(usual);
        }
        if self.printer.1["printer_arch"] == "i3" || self.timelapse_block(s).is_some() {
            self.steps[0] = Choice::Off;
        }
    }

    fn advice(&self, s: &MachineStatus) -> Option<ams_position::Advice> {
        let current = self
            .filaments
            .iter()
            .enumerate()
            .filter_map(|(i, filament)| {
                let tray = self.mapped(i)?;
                let input = inlet(s, tray.ams)?;
                Some((filament.id, input))
            })
            .collect();
        self.sequence.as_ref()?.advice(s.has_filament_track_switch, &current, self.times)
    }

    fn advice_panel(&mut self, ctx: &Context, cat: &Language, s: &MachineStatus, advice: ams_position::Advice) {
        let response = Modal::new(Id::new("suggested AMS position")).show(ctx, |ui| {
            ui.set_width(560.);
            crate::controls::title(ui, cat.tr("Suggested rearrangement"));
            let time = ams_position::format_time(advice.seconds);
            ui.label(cat.tr("Based on the diagram below, rearrange the filaments on the printer for optimal results to save approximately %s.").replace("%s", &time));
            ui.label(cat.tr("Filament Status:"));
            ui.strong(cat.tr("Filament Track Switch"));
            ui.columns(2, |columns| {
                for (input, ui) in columns.iter_mut().enumerate() {
                    ui.strong(cat.tr(["Filament Inlet A", "Filament Inlet B"][input]));
                    ScrollArea::vertical().id_salt(input).max_height(220.).show(ui, |ui| {
                        for tray in self.trays.iter().filter(|tray| inlet(s, tray.ams) == Some(input as u8)) {
                            let used = self.selected.contains(&tray.filament.id);
                            let adjust = advice.moves.keys().any(|&f| self.mapped_filament(f).is_some_and(|t| t.filament.id == tray.filament.id));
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
                    let Some(tray) = self.mapped_filament(f) else { continue };
                    let text = cat.tr("The No.%d slicing filament is matched to '%s'. Assigning it to '%s' can save printing time.");
                    let (left, right) = text.split_once("%s").unwrap_or((text, ""));
                    ui.label(format!("{}{}{}", left.replace("%d", &(f + 1).to_string()), slot_name(tray.ams, tray.slot),
                        right.replace("%s", cat.tr(["AMS on Filament Inlet A", "AMS on Filament Inlet B"][usize::from(target)]))));
                }
                ui.label(cat.tr("*Tips: If you have moved the spool position on the machine, please close this page and re‑match the filament."));
            }
            crate::controls::answers(ui, |ui| {
                if crate::controls::main(ui, true, cat.tr("Refresh")).clicked() {
                    self.trays = sources(s);
                }
                if crate::controls::other(ui, true, cat.tr("Close")).clicked() { ui.close(); }
            });
        });
        self.advice_open = !response.should_close();
    }

    pub(super) fn select_all(&mut self, project: String) {
        self.all_project = Some(project.replace(['<', '>', '[', ']', ':', '/', '\\', '|', '?', '*', '"'], ""));
    }

    pub(super) fn all_plates(&self) -> bool {
        self.all_project.is_some()
    }

    fn supports_scope(&self) -> bool {
        !self.all_plates() || self.printer.1["print"]["support_print_all"] == true
    }

    pub(super) fn current(&self, e: &Editor, s: &MachineStatus) -> bool {
        self.revision == (e.revision, e.scene.current)
            && (self.advice_open || self.trays.iter().map(identity).eq(sources(s).iter().map(identity)))
    }
    /// The trays that may feed a filament.
    fn fits(&self, i: usize, s: &MachineStatus, t: &Tray) -> bool {
        t.ready
            && (!self.two_sided(s) || t.extruders[self.side(i)])
            && (t.station == Station::External || t.filament.material == self.filaments[i].material)
    }
    // A sliced plate can use a sparse subset of the project filaments.
    fn mapped_filament(&self, id: usize) -> Option<&Tray> {
        self.mapped(self.filaments.iter().position(|f| f.id == id)?)
    }

    fn mapped(&self, i: usize) -> Option<&Tray> {
        self.trays.iter().find(|t| {
            t.ready
                && t.filament.id == *self.selected.get(i).unwrap_or(&-1)
                && (t.station == Station::External || t.filament.material == self.filaments[i].material)
        })
    }
    fn external_change_available(&self, s: &MachineStatus) -> bool {
        s.supports_external_change_assist()
            && shares_external_spool(
                (0..self.filaments.len())
                    .filter_map(|i| self.mapped(i))
                    .filter(|t| t.station == Station::External)
                    .map(|t| t.ams),
            )
    }

    fn valid(&self) -> bool {
        !self.filaments.is_empty() && (0..self.filaments.len()).all(|i| self.mapped(i).is_some())
    }

    pub(super) fn check(
        &self,
        s: &MachineStatus,
        blacklist: &orca_device::FilamentBlacklist,
        settings: &Value,
    ) -> Vec<Notice> {
        if !self.supports_scope() {
            return vec![Notice {
                status: PrintStatus::NotSupportedPrintAll,
                sentences: vec![("This printer does not support printing all plates.".into(), vec![])],
                wiki: String::new(),
            }];
        }
        let filaments: Vec<_> = (0..self.filaments.len())
            .map(|i| {
                let source = self.mapped(i).map(|t| {
                    let tray = s.ams_inventory.stations.get(&t.ams.to_string());
                    let tray = tray.and_then(|a| a.trays.get(&t.slot.to_string()));
                    let value = match s.external_tray(t.ams).filter(|_| t.station == Station::External) {
                        Some(tray) => tray["cali_idx"].as_i64().map(|n| n as i32),
                        // The original looks the slot up by its number among all stations.
                        None => tray.filter(|_| t.filament.id == t.slot).and_then(|t| t.calibration_index),
                    };
                    Source {
                        ams: t.ams,
                        slot: t.slot,
                        extruder: if s.readiness.extruder_count > 1 { self.side(i) as i32 } else { 0 },
                        material: t.filament.material.clone(),
                        calibrated: value.is_some_and(|n| n != -1),
                    }
                });
                PlateFilament { source, ..self.filaments[i].clone() }
            })
            .collect();
        let app = |key: &str| &settings["app"][key];
        PrintCheck {
            status: s,
            model: &self.printer.1,
            printer: &self.printer.0,
            sliced_for: &self.sliced_for.0,
            sliced_model: &self.sliced_for.1,
            project_filaments: self.project.1,
            filaments: &filaments,
            diameters: &self.diameters,
            dynamic: self.switch.0,
            with_track_switch: self.switch.1,
            flow_calibration: self.shown(Step::Flow, s),
            timelapse: self.steps[0] == Choice::On,
            timelapse_internal: self.internal,
            timelapse_warning: self.no_timelapse.as_deref(),
            allow_abnormal_storage: *app("allow_abnormal_storage") == true || *app("allow_abnormal_storage") == "true",
            allow_memory_print: ["0", "false"].iter().any(|v| app("disable_emmc_print") == v)
                || *app("disable_emmc_print") == false,
            blacklist,
            softens_at: &|id| self.softens_at.get(id).copied(),
        }
        .run()
    }
    /// SelectMachineDialog::on_ok_btn checks the IDs of the sliced filaments,
    /// independently for the two virtual AMS slots, before comparing materials.
    fn confirmations(&self, cat: &Language, s: &MachineStatus, notices: &[Notice]) -> Vec<String> {
        let external = self.filaments.iter().enumerate().filter_map(|(i, f)| {
            let t = self.mapped(i)?;
            (t.station == Station::External).then_some((
                t.ams,
                f.filament_id.as_str(),
                !t.filament.material.is_empty() && t.filament.material != f.material,
            ))
        });
        let mut messages = vec![];
        let assist = self.external_change_assist && self.external_change_available(s);
        if let Some(text) = spool_warning(external, assist) {
            messages.push(cat.tr(text).to_owned());
        }
        let (source, target) = (self.sliced_for.0.as_str(), self.printer.0.as_str());
        if model_warning(source, target, s.readiness.upgraded) {
            messages.push(cat.tr("The printer type selected when generating G-code is not consistent with the currently selected printer. It is recommended that you use the same printer type for slicing.").to_owned());
        }
        for n in notices.iter().filter(|n| n.status == PrintStatus::FilamentCaution) {
            messages.push(n.text(|t| cat.tr(t).into()));
        }
        for text in slice_confirmations(&self.slice_warnings, self.steps[0] == Choice::On) {
            messages.push(cat.tr(text).to_owned());
        }
        messages
    }

    /// Whether nothing stops the print and the user accepted a different nozzle.
    pub(super) fn allowed(&self, notices: &[Notice]) -> bool {
        self.valid()
            && notices.iter().all(|n| {
                !n.status.blocks()
                    && (n.status != PrintStatus::NozzleDiameterMismatch || self.accepted.as_ref() == Some(n))
            })
    }

    fn notices(&mut self, ui: &mut Ui, cat: &Language, notices: &[Notice], filament: bool) -> Option<Action> {
        let mut action = None;
        for notice in notices.iter().filter(|n| n.status.about_filament() == filament) {
            let color = if notice.status.blocks() { [0xD0, 0x1B, 0x1B] } else { [0xFF, 0x6F, 0] };
            let color = Color32::from_rgb(color[0], color[1], color[2]);
            let text = notice.text(|t| cat.tr(t).into());
            let link = match notice.status {
                PrintStatus::BlobDetection => "Switch",
                PrintStatus::TimelapseStorageLow => "Clean up files",
                _ if !notice.wiki.is_empty() => "Please refer to Wiki before use->",
                _ => "",
            };
            if link.is_empty() {
                ui.add(Label::new(RichText::new(text).color(color)).wrap());
            } else {
                let text = RichText::new(format!("{text} {}", cat.tr(link))).color(color);
                let label = ui.add(Label::new(text).wrap().sense(Sense::click()));
                if label.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    match notice.status {
                        PrintStatus::BlobDetection => {
                            action = Some(Action::Command(Command::SetPrintOption(PrintOption::SmartBlob, 2, None)));
                        }
                        PrintStatus::TimelapseStorageLow => action = Some(Action::Files),
                        _ => ui.ctx().open_url(OpenUrl::new_tab(&notice.wiki)),
                    }
                }
            }
            if notice.status == PrintStatus::NozzleDiameterMismatch {
                let mut accepted = self.accepted.as_ref() == Some(notice);
                let text = cat.tr("I have checked the installed nozzle and want to print anyway.");
                if crate::controls::tick(ui, &mut accepted, RichText::new(text).color(color)).changed() {
                    self.accepted = accepted.then(|| notice.clone());
                }
            }
        }
        action
    }

    fn steps(&mut self, ui: &mut Ui, cat: &Language, s: &MachineStatus, settings: &mut Value) {
        for (step, key, label) in STEPS {
            let choices = self.choices(step, s);
            if choices.is_empty() {
                continue;
            }
            let block = (step == Step::Timelapse).then(|| self.timelapse_block(s)).flatten();
            let choice = &mut self.steps[step as usize];
            if block.is_some() {
                *choice = Choice::Off;
            }
            let before = *choice;
            ui.horizontal(|ui| {
                let label = ui.label(cat.tr(label));
                match (step, choices.len()) {
                    (Step::SharedValue, _) => {
                        label.tip(cat.tr("Nozzles and filaments of the same type share the same PA profile."));
                    }
                    (Step::Leveling, 3) => {
                        label.tip(cat.tr("This checks the flatness of heatbed. Leveling makes extruded height uniform.\n*Automatic mode: Run a leveling check(about 10 seconds). Skip if surface is fine."));
                    }
                    (Step::Leveling, _) => {
                        label.tip(cat.tr("This checks the flatness of heatbed. Leveling makes extruded height uniform."));
                    }
                    (Step::Flow, 3) => {
                        label.tip(cat.tr("This process determines the dynamic flow values to improve overall print quality.\n*Automatic mode: Skip if the filament was calibrated recently."));
                    }
                    (Step::Flow, _) => {
                        label.tip(cat.tr("This process determines the dynamic flow values to improve overall print quality."));
                    }
                    (Step::Offset, _) => {
                        label.tip(cat.tr("Calibrate nozzle offsets to enhance print quality.\n*Automatic mode: Check for calibration before printing. Skip if unnecessary."));
                    }
                    (Step::Timelapse, _) => {}
                }
                let row = ui.add_enabled_ui(block.is_none(), |ui| {
                    for value in choices {
                        let name = cat.tr(["Off", "On", "Auto"][*value as usize]);
                        ui.selectable_value(choice, *value, name);
                    }
                });
                if let Some(text) = block {
                    row.response.tip_disabled(cat.tr(text));
                }
                if step == Step::Timelapse && s.readiness.internal_timelapse {
                    for (value, name) in [(true, "Internal"), (false, "External")] {
                        crate::controls::radio_value(ui, &mut self.internal, value, cat.tr(name));
                    }
                }
            });
            if self.steps[step as usize] != before {
                if !settings[&self.printer.0].is_object() {
                    settings[&self.printer.0] = json!({});
                }
                settings[&self.printer.0][key] = self.steps[step as usize].name().into();
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        cat: &Language,
        s: &MachineStatus,
        blacklist: &orca_device::FilamentBlacklist,
        settings: &mut Value,
        can_upload: bool,
    ) -> (bool, Option<Action>) {
        if self.advice_open {
            if let Some(advice) = self.advice(s) {
                self.advice_panel(ctx, cat, s, advice);
                return (true, None);
            }
            self.advice_open = false;
        }
        let mut open = true;
        let mut action = None;
        let mut cancel = false;
        let notices = self.check(s, blacklist, settings);
        Window::new(cat.tr("Send print job")).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.set_width(460.);
            if let Some(project) = &self.all_project {
                ui.strong(project);
            }
            action = self.notices(ui, cat, &notices, false);
            ui.heading(cat.tr("Filament"));
            let two_sided = self.two_sided(s);
            for i in 0..self.filaments.len() {
                let tray_label = |tray: &Tray| {
                    if two_sided && tray.station == Station::External {
                        let side = cat.tr(if tray.ams == 255 { "Ext-R" } else { "Ext-L" });
                        format!("{side}  {}  {}", tray.filament.material, tray.color)
                    } else {
                        label(tray)
                    }
                };
                let selected = self.mapped(i).map(tray_label).unwrap_or_else(|| cat.tr("Select").to_owned());
                ui.horizontal(|ui| {
                    let [r, g, b, a] = self.colors[i];
                    ui.label(RichText::new("■").color(Color32::from_rgba_unmultiplied(r, g, b, a)));
                    ui.label(format!("{} · {}", self.filaments[i].id + 1, self.filaments[i].shown));
                    ComboBox::from_id_salt(i).width(220.).selected_text(selected).show_ui(ui, |ui| {
                        let list = self.trays.iter().filter(|t| self.fits(i, s, t));
                        let list: Vec<_> = list.map(|t| (t.filament.id, tray_label(t))).collect();
                        for (id, text) in list {
                            crate::controls::row_value(ui, &mut self.selected[i], id, text);
                        }
                    });
                    if s.supports_nozzle_rack {
                        if let Some(position) = self.rack.choose(ui, cat, s, &self.filaments[i], self.switch.0) {
                            action = Some(Action::RackPosition(self.filaments[i].id as i32, position));
                        }
                    } else if two_sided {
                        let sides = &self.filaments[i].nozzles;
                        let mut heads = Vec::new();
                        if sides.iter().any(|n| n.extruder == 1) {
                            heads.push("L");
                        }
                        if sides.iter().any(|n| n.extruder == 0) {
                            heads.push("R");
                        }
                        ui.label(heads.join(" "));
                    }
                });
            }
            let from_filaments = self.notices(ui, cat, &notices, true);
            action = action.take().or(from_filaments);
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
            let dries = |i| {
                let tray = self.mapped(i)?;
                Some(s.ams_inventory.stations.get(&tray.ams.to_string())?.drying.is_drying())
            };
            if (0..self.filaments.len()).any(|i| dries(i) == Some(true)) {
                let text = cat.tr("To ensure print quality, the drying temperature will be lowered during printing.");
                ui.add(Label::new(RichText::new(text).color(Color32::from_rgb(0xF0, 0x9A, 0x17))).wrap());
            }
            ui.separator();
            self.steps(ui, cat, s, settings);
            if s.supports_external_change_assist() {
                let enabled = self.external_change_available(s);
                if !enabled {
                    self.external_change_assist = false;
                }
                ui.add_enabled(
                    enabled,
                    Checkbox::new(&mut self.external_change_assist, cat.tr("Multi-color with external")),
                )
                .tip(cat.tr("Manually change external spool during printing for multi-color printing"));
            }
            ui.separator();
            let allowed = self.allowed(&notices) && self.rack_ready(s);
            ui.horizontal(|ui| {
                if ui.add_enabled(allowed, Button::new(cat.tr("Print"))).clicked() {
                    if self.confirmations(cat, s, &notices).is_empty() {
                        action = Some(Action::Print);
                    } else {
                        self.confirming = true;
                    }
                }
                if can_upload && ui.button(cat.tr("Send only")).clicked() {
                    action = Some(Action::Upload);
                }
                cancel = ui.button(cat.tr("Cancel")).clicked();
            });
        });
        if self.confirming {
            let messages = self.confirmations(cat, s, &notices);
            if messages.is_empty() || !self.allowed(&notices) || !self.rack_ready(s) {
                self.confirming = false;
            } else {
                let response = Modal::new(Id::new("confirm before send")).show(ctx, |ui| {
                    ui.set_width(420.);
                    crate::controls::title(ui, cat.tr("Warning"));
                    for message in messages {
                        ui.label(message);
                    }
                    crate::controls::answers(ui, |ui| {
                        if crate::controls::main(ui, true, cat.tr("Confirm")).clicked() {
                            action = Some(Action::Print);
                            self.confirming = false;
                        }
                        if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                            self.confirming = false;
                        }
                    });
                });
                if response.should_close() {
                    self.confirming = false;
                }
            }
        }
        (open && !cancel, action)
    }

    pub(super) fn archive_params(&self, out: &job::Output, e: &Editor) -> Result<PrintParams, String> {
        let plate = e.scene.current;
        let path = out.path(plate).with_file_name("sliced.gcode.3mf");
        if !path.is_file() || self.revision != (e.revision, plate) || (self.all_plates() && !out.all) {
            return Err("Slice again before sending".into());
        }
        let name = self
            .all_project
            .clone()
            .unwrap_or_else(|| e.scene.model.objects.first().map(|o| o.name.clone()).unwrap_or_default());
        Ok(PrintParams {
            filename: path.to_str().ok_or("Invalid filename")?.into(),
            config_filename: path.with_file_name("project.3mf").to_str().ok_or("Invalid filename")?.into(),
            print_type: "from_normal".into(),
            preset_name: format!("{}_plate_{}", name, plate + 1),
            task_name: name.clone(),
            project_name: name,
            plate_index: (plate + 1) as i32,
            connection_type: "lan".into(),
            ..Default::default()
        })
    }

    pub(super) fn params(
        &self,
        printer: &Discovery,
        out: &job::Output,
        e: &Editor,
        s: &MachineStatus,
    ) -> Result<PrintParams, String> {
        if !self.valid() || !self.supports_scope() || !self.rack_ready(s) {
            return Err("Slice again before printing".into());
        }
        let params = self.archive_params(out, e)?;
        let step = |step: Step| self.steps[step as usize];
        let external = |t: &Tray| t.station == Station::External;
        let has_ams = !s.ams_inventory.stations.is_empty();
        let from_ams = (0..self.filaments.len()).filter_map(|i| self.mapped(i)).any(|t| !external(t));
        // `get_ams_mapping_result`: one entry for each filament of the project, also for those without use.
        let mut old = vec![-1; self.project.0];
        let mut new = vec![json!({"ams_id":255,"slot_id":255}); self.project.0];
        let mut info = vec![json!({"ams":-1,"targetColor":"","filamentId":"","filamentType":""}); self.project.0];
        for (i, f) in self.filaments.iter().enumerate() {
            let t = self.mapped(i).ok_or("Incomplete AMS mapping")?;
            let (Some(old), Some(new), Some(info)) = (old.get_mut(f.id), new.get_mut(f.id), info.get_mut(f.id)) else {
                return Err("Incomplete AMS mapping".into());
            };
            *old = if external(t) { -1 } else { t.filament.id };
            *new = json!({"ams_id":t.ams,"slot_id":t.slot});
            *info = json!({"ams":t.filament.id,"filamentType":f.material,"filamentId":f.filament_id,
                "sourceColor":format!("#{:08X}", u32::from_be_bytes(self.colors[i])),"targetColor":t.color});
            if let Some(side) = self.filament_maps.get(f.id) {
                info["nozzleId"] = json!(match side {
                    1 => 1,
                    2 => 0,
                    _ => -1,
                });
            }
        }
        // Only printers with two nozzles want to know them.
        let nozzles = self.diameters.iter().zip(&self.volumes).filter(|_| self.diameters.len() == 2);
        let nozzles: Vec<_> = nozzles
            .enumerate()
            .map(|(i, (diameter, volume))| {
                let flow = match volume {
                    Volume::HighFlow => "high_flow",
                    Volume::TPUHighFlow => "tpu_high_flow",
                    Volume::E3DHighFlow => "e3d_high_flow",
                    Volume::Hybrid => "hybrid_flow",
                    Volume::Standard => "standard_flow",
                    Volume::ExtraHighFlow => "",
                };
                json!({"id":1 - i,"type":null,"flowSize":flow,"diameter":diameter})
            })
            .collect();
        Ok(PrintParams {
            dev_name: printer.dev_name.clone(),
            dev_ip: printer.dev_ip.clone(),
            ams_mapping: json!(old).to_string(),
            ams_mapping2: json!(new).to_string(),
            ams_mapping_info: json!(info).to_string(),
            nozzles_info: json!(nozzles).to_string(),
            nozzle_mapping: s
                .rack_mapping
                .raw_positions
                .as_ref()
                .filter(|positions| self.needs_rack(s) && !positions.is_empty())
                .map(|positions| json!(positions).to_string())
                .unwrap_or_default(),
            task_ext_change_assist: self.external_change_assist && self.external_change_available(s),
            task_use_ams: has_ams && from_ams,
            task_bed_type: "auto".into(),
            task_layer_inspect: true,
            task_record_timelapse: step(Step::Timelapse) == Choice::On,
            task_timelapse_use_internal: step(Step::Timelapse) == Choice::On
                && s.readiness.internal_timelapse
                && self.internal,
            task_bed_leveling: step(Step::Leveling) == Choice::On,
            task_flow_cali: step(Step::Flow) == Choice::On,
            auto_bed_leveling: step(Step::Leveling) as i32,
            auto_flow_cali: step(Step::Flow) as i32,
            auto_offset_cali: step(Step::Offset) as i32,
            extruder_cali_manual_mode: if s.readiness.shares_pressure_advance {
                i32::from(step(Step::SharedValue) != Choice::On)
            } else {
                -1
            },
            ..params
        })
    }
}

fn shares_external_spool(spools: impl Iterator<Item = i32>) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    spools.into_iter().any(|slot| !seen.insert(slot))
}

fn spool_warning<'a>(external: impl Iterator<Item = (i32, &'a str, bool)>, assist: bool) -> Option<&'static str> {
    let mut ids = BTreeMap::new();
    let mut mismatch = false;
    for (slot, id, different) in external {
        if ids.insert(slot, id).is_some_and(|previous| previous != id) {
            return (!assist).then_some(
                "More than one filament types have been mapped to the same external spool, which may cause printing issues. The printer won't pause during printing.",
            );
        }
        mismatch |= different;
    }
    mismatch
        .then_some("The filament type setting of external spool is different from the filament in the slicing file.")
}

#[test]
fn spool_confirmation_uses_distinct_ids_per_external_slot() {
    let warning = |rows: &[(i32, &str, bool)]| spool_warning(rows.iter().copied(), false);
    let pla = (255, "GFA00", false);
    let petg = (254, "GFG00", false);
    assert_eq!(warning(&[pla, pla, petg]), None);
    let mismatch = (255, "GFG00", true);
    assert!(warning(&[mismatch]).unwrap().starts_with("The filament type"));
    assert!(warning(&[mismatch, petg, pla]).unwrap().starts_with("More than one"));
    assert!(warning(&[petg, (254, "GFA00", false)]).unwrap().starts_with("More than one"));
    assert!(shares_external_spool([255, 254, 255].into_iter()));
    assert!(!shares_external_spool([255, 254].into_iter()));
    assert_eq!(spool_warning([mismatch, petg, pla].into_iter(), true), None);
}

/// Plater::get_slice_warning_string, filtered as in SelectMachineDialog::on_ok_btn.
fn slice_confirmations(warnings: &[String], timelapse: bool) -> impl Iterator<Item = &'static str> {
    let mut traditional = false;
    warnings.iter().filter_map(move |warning| match warning.as_str() {
        "not_support_traditional_timelapse" if timelapse && !traditional => {
            traditional = true;
            Some("Enabling traditional timelapse photography may cause surface imperfections. It is recommended to change to smooth mode.")
        }
        "smooth_timelapse_without_prime_tower" if timelapse => Some("Smooth mode for timelapse is enabled, but the prime tower is off, which may cause print defects. Please enable the prime tower, re-slice and print again."),
        "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc" => Some("The nozzle hardness required by the filament is higher than the default nozzle hardness of the printer. Please replace the hardened nozzle or filament, otherwise, the nozzle will be worn down or damaged."),
        _ => None,
    })
}

#[test]
fn traditional_compatibility_warning_only_appears_once() {
    let warnings = [
        "not_generate_timelapse",
        "not_support_traditional_timelapse",
        "not_support_traditional_timelapse",
        "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc",
        "smooth_timelapse_without_prime_tower",
    ]
    .map(String::from);
    let first_words =
        |on| slice_confirmations(&warnings, on).map(|s| s.split_whitespace().next().unwrap()).collect::<Vec<_>>();
    assert_eq!(first_words(true), ["Enabling", "The", "Smooth"]);
    assert_eq!(first_words(false), ["The"]);
}

/// SelectMachineDialog::is_same_printer_model treats matching model IDs with
/// an installed upgrade differently from the C11/C12 interchange case.
fn model_warning(source: &str, target: &str, upgraded: bool) -> bool {
    match (source, target) {
        ("", _) | (_, "") | ("C11", "C12") | ("C12", "C11") => false,
        (a, b) if a == b => upgraded,
        ("C12", _) if upgraded => false,
        _ => true,
    }
}

#[test]
fn upgraded_printer_can_require_confirmation_even_for_the_same_model() {
    assert!(model_warning("C11", "C11", true));
    assert!(!model_warning("C11", "C11", false));
    assert!(!model_warning("C12", "C11", true));
    assert!(!model_warning("C11", "C12", false));
    assert!(!model_warning("C12", "other", true));
    assert!(model_warning("C12", "other", false));
    assert!(!model_warning("", "C11", true));
    assert!(!model_warning("C11", "", false));
}

#[test]
fn high_temperature_ams_uses_station_letters() {
    assert_eq!(slot_name(128, 0), "HT-A");
    assert_eq!(slot_name(135, 0), "HT-H");
    assert_eq!(slot_name(0, 3), "A4");
    assert_eq!(slot_name(3, 0), "D1");
}
