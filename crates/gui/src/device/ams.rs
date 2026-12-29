//! AMSControl and AMSMaterialsSetting. Never update the inventory optimistically.
use super::*;
use orca_device::{AmsFilamentSettings, AmsTray, MachineStatus, Tray};

const CARD: Vec2 = vec2(52., 80.);
const MIN_TEMP: i32 = 120;
const MAX_TEMP: i32 = 300;
const COLORS: [&str; 24] = [
    "#FFFFFF", "#fff144", "#DCF478", "#0ACC38", "#057748", "#0d6284", "#0EE2A0", "#76D9F4", "#46a8f9", "#2850E0",
    "#443089", "#A03CF7", "#F330F9", "#D4B1DD", "#f95d73", "#f72323", "#7c4b00", "#f98c36", "#fcecd6", "#D3C5A3",
    "#AF7933", "#898989", "#BCBCBC", "#161616",
];

pub(crate) fn palette(ui: &mut Ui, color: &mut [u8; 3]) {
    Grid::new("filament colors").spacing([4., 4.]).show(ui, |ui| {
        for row in COLORS.chunks(8) {
            for hex in row {
                let [r, g, b, _] = orca_config::flush::parse_color4(hex);
                let button = Button::new("").fill(Color32::from_rgb(r, g, b)).selected(*color == [r, g, b]);
                if ui.add_sized([22., 22.], button).on_hover_text(*hex).clicked() {
                    *color = [r, g, b];
                }
            }
            ui.end_row();
        }
    });
}

#[derive(Default)]
pub(super) struct Panel {
    station: Option<i32>,
    selected: Option<(i32, i32)>,
    edit: Option<Edit>,
}
struct Edit {
    key: (i32, i32),
    original: (String, String, String, String, String, String, String),
    preset: String,
    rgb: [u8; 3],
    settings: AmsFilamentSettings,
    reset: bool,
}
fn identity(data: &AmsTray) -> (String, String, String, String, String, String, String) {
    (
        data.uuid.clone(),
        data.tag_uid.clone(),
        data.filament_id.clone(),
        data.setting_id.clone(),
        data.color.clone(),
        data.nozzle_temp_min.clone(),
        data.nozzle_temp_max.clone(),
    )
}
fn tray_data<'a>(s: &'a MachineStatus, t: &Tray) -> Option<&'a AmsTray> {
    s.ams_inventory.stations.get(&t.ams.to_string())?.trays.get(&t.slot.to_string())
}
fn third_party(s: &MachineStatus, t: &Tray, data: &AmsTray) -> bool {
    let bit = if t.station == orca_device::Station::N3s { t.ams - 128 + 16 } else { t.filament.id };
    let mask = 1u64.checked_shl(bit as u32).unwrap_or_default();
    mask != 0
        && (s.ams_inventory.branded_bits | s.ams_inventory.reading_bits) & mask == 0
        && data.tag_uid.trim_matches('0').is_empty()
        && data.uuid.trim_matches('0').is_empty()
}
impl Edit {
    fn new(t: &Tray, data: &AmsTray) -> Self {
        let [r, g, b, _] = t.filament.rgba;
        Self {
            key: (t.ams, t.slot),
            original: identity(data),
            preset: data.filament_id.clone(),
            rgb: [r, g, b],
            reset: false,
            settings: AmsFilamentSettings {
                ams_id: t.ams,
                slot_id: t.slot,
                filament_id: data.filament_id.clone(),
                setting_id: data.setting_id.clone(),
                material: t.filament.material.clone(),
                color: data.color.clone(),
                nozzle_temp_min: data.nozzle_temp_min.parse().unwrap_or_default(),
                nozzle_temp_max: data.nozzle_temp_max.parse().unwrap_or_default(),
                colors: data.colors.clone(),
                color_type: data.color_type,
            },
        }
    }
    fn valid(&self) -> bool {
        let v = &self.settings;
        !v.filament_id.is_empty()
            && !v.material.is_empty()
            && MIN_TEMP <= v.nozzle_temp_min
            && v.nozzle_temp_min <= v.nozzle_temp_max
            && v.nozzle_temp_max <= MAX_TEMP
    }
    fn clear(&self) -> Command {
        Command::SetAmsFilament(AmsFilamentSettings {
            ams_id: self.key.0,
            slot_id: self.key.1,
            filament_id: String::new(),
            setting_id: String::new(),
            material: String::new(),
            color: "FFFFFF00".into(),
            nozzle_temp_min: 0,
            nozzle_temp_max: 0,
            colors: vec![],
            color_type: 0,
        })
    }
    fn form(&mut self, ui: &mut Ui, cat: &Language, bundle: Option<&orca_presets::PresetBundle>) {
        let v = &mut self.settings;
        ui.label(cat.tr("Filament"));
        if let Some(b) = bundle {
            ComboBox::from_id_salt("material").selected_text(&self.preset).width(256.).show_ui(ui, |ui| {
                for p in b.filaments.ordered().filter(|p| {
                    !p.filament_id.is_empty() && b.printers.edited.as_ref().is_some_and(|m| p.compatible_with(m))
                }) {
                    if ui.selectable_label(self.preset == p.name, &p.name).clicked() {
                        self.preset.clone_from(&p.name);
                        v.filament_id.clone_from(&p.filament_id);
                        v.setting_id.clone_from(&p.setting_id);
                        v.material =
                            p.config.strings("filament_type").and_then(|v| v.first()).cloned().unwrap_or_default();
                        let temp = |key| p.config.ints(key).and_then(|v| v.first()).copied().unwrap_or_default();
                        v.nozzle_temp_min = temp("nozzle_temperature_range_low");
                        v.nozzle_temp_max = temp("nozzle_temperature_range_high");
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(&v.material);
            ui.color_edit_button_srgb(&mut self.rgb);
        });
        palette(ui, &mut self.rgb);
        ui.horizontal(|ui| {
            ui.label(cat.tr("Nozzle\nTemperature"));
            ui.add(DragValue::new(&mut v.nozzle_temp_min).suffix(" °C"));
            ui.label("–");
            ui.add(DragValue::new(&mut v.nozzle_temp_max).suffix(" °C"));
        });
        if !self.valid() {
            ui.weak(format!("{MIN_TEMP} – {MAX_TEMP} °C"));
        }
    }
}

impl Panel {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        bundle: Option<&orca_presets::PresetBundle>,
        idle: bool,
        cmd: &mut Option<Command>,
    ) {
        let trays = mapping::trays(s);
        let stations = &s.ams_inventory.stations;
        if !trays.iter().any(|t| Some(t.ams) == self.station) {
            self.station = trays.first().map(|t| t.ams);
        }
        if trays.is_empty() {
            ui.weak(cat.tr("Not connected"));
        }
        ui.horizontal_wrapped(|ui| {
            for (id, u) in stations {
                let Ok(n) = id.parse::<i32>() else { continue };
                let title = if u.name.is_empty() {
                    {
                        let prefix = match u.kind {
                            2 | 5 => "AMS Lite",
                            3 => "AMS 2 PRO",
                            4 => "AMS HT",
                            _ => "AMS",
                        };
                        let number = if n > 127 { n - 127 } else { n + 1 };
                        format!("{prefix}-{number}")
                    }
                } else {
                    u.name.clone()
                };
                if ui.selectable_value(&mut self.station, Some(n), title).changed() {
                    self.selected = None;
                }
            }
        });
        if let Some(unit) = self.station.and_then(|id| stations.get(&id.to_string())) {
            ui.horizontal(|ui| {
                if let Some(temp) = unit.temperature {
                    ui.label(format!("{temp:.1} °C"));
                }
                if let Some(h) = unit.humidity_percent {
                    ui.label(format!("{} {h}%", cat.tr("Humidity")));
                } else if let Some(h) = unit.humidity_level {
                    ui.label(format!("{} {h}", cat.tr("Humidity")));
                }
                if unit.drying.is_drying() {
                    ui.label(format!("{} {} min", cat.tr("Drying"), unit.dry_minutes.unwrap_or_default()));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            for t in trays.iter().filter(|t| Some(t.ams) == self.station) {
                let Some(data) = tray_data(s, t) else { continue };
                let key = (t.ams, t.slot);
                let [r, g, b, _] = t.filament.rgba;
                let material = if t.ready {
                    &t.filament.material
                } else if t.loaded {
                    "?"
                } else {
                    "–"
                };
                let label = format!("{}\n\n{}", slot_name(t.ams, t.slot), material);
                let response = ui.add_sized(CARD, Button::new(label).selected(self.selected == Some(key)));
                let mut bar = response.rect.shrink(6.);
                bar.min.y = bar.center().y - 5.;
                bar.max.y = bar.min.y + 10.;
                if t.loaded {
                    ui.painter().rect_filled(bar, 2., ui.visuals().faint_bg_color);
                    if data.remaining >= 0 {
                        bar.max.x = bar.min.x + bar.width() * data.remaining.min(100) as f32 / 100.;
                    }
                    ui.painter().rect_filled(bar, 2., Color32::from_rgb(r, g, b));
                }
                if response.clicked() {
                    self.selected = Some(key);
                }
                if response.double_clicked() && t.loaded {
                    self.edit = Some(Edit::new(t, data));
                }
                response.on_hover_text(mapping::label(t));
            }
        });
        if let Some(t) = trays.iter().find(|t| self.selected == Some((t.ams, t.slot)))
            && let Some(data) = tray_data(s, t)
        {
            ui.horizontal(|ui| {
                if data.remaining >= 0 {
                    ui.label(format!("{}%", data.remaining));
                }
                ui.label(format!("K {:.3}  N {:.3}", data.k, data.n));
                if ui.add_enabled(t.loaded, Button::new(cat.tr("Edit"))).clicked() {
                    self.edit = Some(Edit::new(t, data));
                }
                let enabled = idle && !s.has_filament_track_switch && t.ready && self.edit.is_none();
                for load in [true, false] {
                    if ui.add_enabled(enabled, Button::new(cat.tr(if load { "Load" } else { "Unload" }))).clicked() {
                        *cmd = Some(change(s, t, load));
                    }
                }
            });
        }
        let Some(mut edit) = self.edit.take() else { return };
        let Some(t) = trays.iter().find(|t| edit.key == (t.ams, t.slot) && t.loaded) else { return };
        let Some(data) = tray_data(s, t).filter(|d| identity(d) == edit.original) else { return };
        let printing = matches!(s.print_state.as_str(), "RUNNING" | "PAUSE" | "PREPARE");
        let editable = (idle || printing && s.supports_filament_edit_during_print) && third_party(s, t, data);
        let mut open = true;
        let mut close = ui.input(|i| i.key_pressed(Key::Escape));
        let mut submit = false;
        Window::new(format!("{} · {}", cat.tr("Filament"), slot_name(t.ams, t.slot)))
            .open(&mut open)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                if edit.reset && editable {
                    ui.label(cat.tr("Are you sure you want to clear the filament information?"));
                    ui.horizontal(|ui| {
                        if ui.button(cat.tr("OK")).clicked() {
                            *cmd = Some(edit.clear());
                            close = true;
                        }
                        if ui.button(cat.tr("Cancel")).clicked() {
                            edit.reset = false;
                        }
                    });
                } else {
                    edit.reset = false;
                    if printing && !s.supports_filament_edit_during_print && third_party(s, t, data) {
                        ui.label(cat.tr("Setting AMS slot information while printing is not supported"));
                    }
                    ui.add_enabled_ui(editable, |ui| edit.form(ui, cat, bundle));
                    ui.horizontal(|ui| {
                        submit = ui.add_enabled(editable && edit.valid(), Button::new(cat.tr("Confirm"))).clicked();
                        edit.reset = ui.add_enabled(editable, Button::new(cat.tr("Reset"))).clicked();
                        close |= ui.button(cat.tr("Cancel")).clicked();
                    });
                }
            });
        if submit && open && !close {
            let [r, g, b] = edit.rgb;
            let color = format!("{r:02X}{g:02X}{b:02X}FF");
            if !color.eq_ignore_ascii_case(&edit.settings.color) {
                edit.settings.colors.clear();
                edit.settings.color_type = 0;
                edit.settings.color = color;
            }
            *cmd = Some(Command::SetAmsFilament(edit.settings));
        } else if open && !close {
            self.edit = Some(edit);
        }
    }
}
fn change(s: &MachineStatus, t: &Tray, load: bool) -> Command {
    let mut temps = [210; 2];
    if load {
        temps = [-1; 2];
        let current = s.ams["tray_now"].as_str().and_then(|v| v.parse::<i32>().ok());
        if let Some(old) = mapping::trays(s).iter().find(|t| Some(t.filament.id) == current) {
            for (temp, tray) in temps.iter_mut().zip([old, t]) {
                if let Some(d) = tray_data(s, tray)
                    && let (Ok(a), Ok(b)) = (d.nozzle_temp_min.parse::<i32>(), d.nozzle_temp_max.parse::<i32>())
                {
                    *temp = a.midpoint(b);
                }
            }
        }
    }
    Command::ChangeAmsFilament { load, ams_id: t.ams, slot_id: t.slot, temps }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn mixed_station_presence_and_rfid() {
        let mut s = MachineStatus::default();
        let mut report = json!({"ams_exist_bits":"1010","tray_exist_bits":"2010000","ams":[
            {"id":"128","info":"4","tray":[{"id":"0","tray_info_idx":"GFL99","tray_type":"PLA","tray_color":"112233FF","tag_uid":"00AB"}]},
            {"id":"6","info":"5","tray":[{"id":"1","tray_info_idx":"GFL99","tray_type":"PLA","tray_color":"ABCDEF00","nozzle_temp_min":"190","nozzle_temp_max":"230"}]}]});
        s.ams_inventory.apply(&report, false, false);
        let trays = mapping::trays(&s);
        assert_eq!(trays.len(), 2);
        let ht = trays.iter().find(|t| t.ams == 128).unwrap();
        assert!(ht.ready && ht.filament.id == 128 && !third_party(&s, ht, tray_data(&s, ht).unwrap()));
        let mixed = trays.iter().find(|t| t.ams == 6).unwrap();
        assert!(mixed.ready && mixed.filament.id == 25);
        let data = tray_data(&s, mixed).unwrap();
        assert!(third_party(&s, mixed, data));
        let mut edit = Edit::new(mixed, data);
        assert!(edit.valid());
        edit.settings.nozzle_temp_min = 231;
        assert!(!edit.valid());
        report["tray_reading_bits"] = json!("2000000");
        s.ams_inventory.apply(&report, false, false);
        assert!(!third_party(&s, mixed, tray_data(&s, mixed).unwrap()));
        assert!(!mapping::trays(&s).iter().find(|t| t.ams == 6).unwrap().ready);
        s.ams_inventory.apply(&json!({"ams":[]}), false, false);
        assert!(tray_data(&s, mixed).is_none() && mapping::trays(&s).is_empty());
    }
}
