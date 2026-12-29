//! SelectMachineDialog::get_ams_mapping_result for the standard four-slot AMS.
use super::*;
use orca_device::{Filament, MachineStatus, MappingOptions, Station, Tray, ams_filament_mapping};
use serde_json::{Value, json};

fn number(v: &Value) -> Option<i32> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64()?.try_into().ok())
}
fn rgba(color: &str) -> [u8; 4] {
    let hex = color.trim_start_matches('#');
    match u32::from_str_radix(hex, 16) {
        Ok(c) if hex.len() == 6 => ((c << 8) | 255).to_be_bytes(),
        Ok(c) if hex.len() == 8 => c.to_be_bytes(),
        _ => [255; 4],
    }
}
pub(super) fn trays(s: &MachineStatus) -> Vec<Tray> {
    let mut result = vec![];
    for unit in s.ams["ams"].as_array().into_iter().flatten() {
        let Some(ams @ 0..=3) = number(&unit["id"]) else { continue };
        for slot_data in unit["tray"].as_array().into_iter().flatten() {
            let Some(slot @ 0..=3) = number(&slot_data["id"]) else { continue };
            let text = |k: &str| slot_data[k].as_str().unwrap_or_default().to_owned();
            let material = text("tray_type");
            let color = text("tray_color");
            let ready = !material.is_empty();
            let filament =
                Filament { id: ams * 4 + slot, material, filament_id: text("tray_info_idx"), rgba: rgba(&color) };
            result.push(Tray {
                station: Station::Ams,
                ams,
                slot,
                extruders: [true, false],
                ready,
                loaded: ready,
                filament,
                color,
                ctype: number(&slot_data["ctype"]).unwrap_or_default(),
                colors: slot_data["cols"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
            });
        }
    }
    result
}
pub(super) fn label(t: &Tray) -> String {
    format!("{}{}  {}  {}", (b'A' + t.ams as u8) as char, t.slot + 1, t.filament.material, t.color)
}
pub(super) struct Dialog {
    revision: (u64, usize),
    filaments: Vec<Filament>,
    trays: Vec<Tray>,
    selected: Vec<i32>,
    use_ams: bool,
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
            use_ams: trays.iter().any(|t| t.ready),
            trays,
            selected,
        }
    }
    pub(super) fn current(&self, e: &Editor, s: &MachineStatus) -> bool {
        self.revision == (e.revision, e.scene.current)
            && self.trays.iter().map(|t| &t.filament).eq(trays(s).iter().map(|t| &t.filament))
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
    pub(super) fn show(&mut self, ctx: &Context, cat: &Language) -> (bool, bool) {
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
            ui.horizontal(|ui| {
                print = ui.add_enabled(self.valid(), Button::new(cat.tr("Print"))).clicked();
                cancel = ui.button(cat.tr("Cancel")).clicked();
            });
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
