//! ExtrusionCalibration.cpp. The legacy recipe uses a single tray and fixed N.
use super::*;
use orca_device::{
    MachineStatus,
    lan_controls::{ExtrusionFilament, LanControl},
};
use orca_presets::PresetBundle;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Extrusion {
    open: bool,
    tray: Option<i32>,
    preset: String,
    bed: usize,
    result: bool,
    k: String,
    started: Option<Instant>,
}

impl Extrusion {
    pub(super) fn sent(&mut self, action: &LanControl) {
        if matches!(action, LanControl::ExtrusionStart { .. }) {
            self.started = Some(Instant::now());
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        bundle: Option<&PresetBundle>,
        idle: bool,
        cmd: &mut Option<Command>,
    ) {
        let Some(bundle) = bundle.filter(|_| !s.supports_modern_calibration) else { return };
        let trays = mapping::trays(s);
        let trays = trays.iter().filter(|t| (0..=253).contains(&t.ams) && (0..4).contains(&t.slot));
        let now_running = matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "PAUSE" | "SLICING");
        let recipe =
            s.job.get("gcode_file").and_then(|v| v.as_str()).is_some_and(|name| name.contains("extrusion_cali"));
        let starting = self.started.is_some_and(|start| start.elapsed() < Duration::from_secs(20));
        let running = starting || (now_running && recipe && s.lan_controls.print_type == "system");
        if ui.button(cat.tr("Extrusion Calibration")).clicked() {
            self.open = true;
        }
        if !self.open {
            return;
        }
        let mut open = true;
        Window::new(cat.tr("Extrusion Calibration")).collapsible(false).open(&mut open).show(ui.ctx(), |ui| {
            if running {
                ui.label(format!("{} {}%", cat.tr("Calibrating..."), if starting { 0 } else { s.progress }));
                if ui.button(cat.tr("Cancel")).clicked() {
                    *cmd = Some(Command::Stop);
                }
                return;
            }
            if self.result {
                ui.label(cat.tr("Factor K"));
                ui.text_edit_singleline(&mut self.k);
                let k = self.k.trim().parse::<f64>().ok().filter(|k| *k > 0. && *k < 2.);
                if ui.add_enabled(idle && k.is_some() && self.tray.is_some(), Button::new(cat.tr("Save"))).clicked()
                    && let (Some(tray), Some(k)) = (self.tray, k)
                {
                    let filament = self.filament(bundle);
                    *cmd = Some(Command::LanControl(LanControl::ExtrusionSave { tray, k: k as f32, filament }));
                    self.open = false;
                    self.result = false;
                }
                if ui.button(cat.tr("Back")).clicked() {
                    self.result = false;
                }
                return;
            }
            let mut current = self.tray.filter(|id| *id == 255);
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_value(&mut self.tray, Some(255), cat.tr("External Spool")).changed() {
                    self.preset.clear();
                    current = Some(255);
                }
                for t in trays {
                    let id = t.ams * 4 + t.slot;
                    if ui.selectable_value(&mut self.tray, Some(id), mapping::label(t)).changed() {
                        self.preset.clear();
                    }
                    if self.tray == Some(id) {
                        current = Some(id);
                    }
                }
            });
            ComboBox::from_label(cat.tr("Filament")).selected_text(&self.preset).show_ui(ui, |ui| {
                for p in bundle
                    .filaments
                    .ordered()
                    .filter(|p| bundle.printers.edited.as_ref().is_some_and(|printer| p.compatible_with(printer)))
                {
                    crate::controls::row_value(ui, &mut self.preset, p.name.clone(), &p.name);
                }
            });
            ComboBox::from_label(cat.tr("Plate Type")).selected_text(cat.tr(super::wizard::BEDS[self.bed].0)).show_ui(
                ui,
                |ui| {
                    for (i, (label, _)) in super::wizard::BEDS.iter().enumerate() {
                        crate::controls::row_value(ui, &mut self.bed, i, cat.tr(label));
                    }
                },
            );
            if let Some(f) = self.filament(bundle) {
                ui.label(format!(
                    "{} {} °C · {} {} °C · {} mm³/s",
                    cat.tr("Nozzle"),
                    f.nozzle,
                    cat.tr("Bed"),
                    f.bed,
                    f.speed
                ));
                if f.bed == 0 {
                    ui.label(cat.tr("The selected plate does not support this filament."));
                }
                if ui.add_enabled(idle && current.is_some() && f.bed > 0, Button::new(cat.tr("Calibrate"))).clicked()
                    && let Some(tray) = current
                {
                    *cmd = Some(Command::LanControl(LanControl::ExtrusionStart { tray, filament: f }));
                }
            }
            if recipe && s.progress == 100 {
                ui.label(cat.tr("Calibration completed"));
                if ui.add_enabled(current.is_some(), Button::new(cat.tr("Next"))).clicked() {
                    self.result = true;
                }
            }
        });
        self.open &= open;
    }

    fn filament(&self, bundle: &PresetBundle) -> Option<ExtrusionFilament> {
        let config = &bundle.filaments.find(&self.preset)?.config;
        let nozzle = *config.ints("nozzle_temperature")?.first()?;
        let bed = *config.ints(super::wizard::BEDS[self.bed].1)?.first()?;
        let speed = *config.floats("filament_max_volumetric_speed")?.first()? as f32;
        (nozzle >= 0 && bed >= 0 && speed.is_finite() && speed >= 0.).then_some(ExtrusionFilament {
            nozzle,
            bed,
            speed,
        })
    }
}
