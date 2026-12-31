//! CalibrationWizard pages. Keep in-flight calibration attached to its LAN session.
use super::*;
use orca_device::{
    CalibrationCommand as Cal, CalibrationFilament, HistoryStatus, NozzleFlow, PaHistoryQuery, PressureAdvance, Tray,
};
use orca_presets::{Kind, Preset};
#[derive(Default, PartialEq, Eq)]
enum Step {
    #[default]
    Start,
    Preset,
    Running,
    History,
    Save,
}
#[derive(Default)]
pub(super) struct Wizard {
    step: Step,
    flow: bool,
    slot: Option<(i32, i32)>,
    preset: String,
    name: String,
    row: Option<PressureAdvance>,
    delete: Option<PressureAdvance>,
    bed: usize,
    diameter: Option<f32>,
    ratio: Option<f32>,
}
pub(super) const BEDS: [(&str, &str); 4] = [
    ("Textured PEI Plate", "textured_plate_temp"),
    ("Smooth PEI Plate / High Temp Plate", "hot_plate_temp"),
    ("Cool Plate", "cool_plate_temp"),
    ("Engineering Plate", "eng_plate_temp"),
];
fn filament(t: &Tray, p: &Preset, bed: usize, diameter: f32) -> Option<CalibrationFilament> {
    let c = &p.config;
    let nozzle_temp = *c.ints("nozzle_temperature")?.first()?;
    let bed_temp = *c.ints(BEDS.get(bed)?.1)?.first()?;
    let max_volumetric_speed = *c.floats("filament_max_volumetric_speed")?.first()? as f32;
    let flow_ratio = *c.floats("filament_flow_ratio")?.first()? as f32;
    if !t.ready
        || nozzle_temp < 0
        || bed_temp < 0
        || !(max_volumetric_speed >= 0. && flow_ratio > 0.)
        || c.strings("filament_type")?.first()? != &t.filament.material
    {
        return None;
    }
    Some(CalibrationFilament {
        tray_id: t.filament.id,
        extruder_id: t.extruders.iter().position(|x| *x)? as i32,
        ams_id: t.ams,
        slot_id: t.slot,
        nozzle_temp,
        bed_temp,
        max_volumetric_speed,
        flow_ratio,
        diameter,
        flow: NozzleFlow::Standard,
        filament_id: p.filament_id.clone(),
        setting_id: p.setting_id.clone(),
    })
}
fn valid(row: &PressureAdvance) -> bool {
    row.k_value > 0. && row.k_value < 2. && !row.name.trim().is_empty()
}
impl App {
    pub(crate) fn wizard_page(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
        let Some(m) = self.monitor.as_mut().filter(|m| m.live) else {
            ui.label(cat.tr("No Printer Connected!"));
            return;
        };
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let s = &m.device.status;
        let w = &mut m.wizard;
        let idle =
            !m.submitted && matches!(s.print_state.as_str(), "IDLE" | "FINISH" | "FAILED") && controls::can_send(s);
        let mut cmd = None;
        let mut history = false;
        let mut save = None;
        let mut manual = false;
        let diameter = *w.diameter.get_or_insert_with(|| {
            self.editor.scene.config.floats("nozzle_diameter").and_then(|v| v.first()).copied().unwrap_or(0.4) as f32
        });
        let title = if w.flow { "Flow Rate Calibration" } else { "Flow Dynamics Calibration" };
        ui.horizontal(|ui| {
            ui.heading(&m.link.printer.dev_name);
            ui.label(&s.print_state);
            if w.step != Step::Start && ui.button(cat.tr("Back")).clicked() {
                w.step = Step::Start;
                w.delete = None;
            }
        });
        ui.separator();
        if w.step == Step::Start {
            for (flow, label) in [(false, "Flow Dynamics Calibration"), (true, "Flow Rate Calibration")] {
                ui.group(|ui| {
                    ui.set_width(ui.available_width());
                    ui.heading(cat.tr(label));
                    ui.horizontal(|ui| {
                        if ui.button(cat.tr("Manual Calibration")).clicked() {
                            w.flow = flow;
                            manual = true;
                        }
                        if ui
                            .add_enabled(
                                matches!(m.link.printer.dev_type.as_str(), "BL-P001" | "BL-P002" | "C13") && idle,
                                Button::new(cat.tr("Auto-Calibration")),
                            )
                            .clicked()
                        {
                            w.flow = flow;
                            w.step = Step::Preset;
                        }
                        if !flow && ui.button(cat.tr("Manage Result")).clicked() {
                            w.flow = false;
                            w.step = Step::History;
                            history = true;
                        }
                    });
                });
            }
        } else if w.step == Step::History {
            ui.heading(cat.tr("Flow Dynamics Calibration Result"));
            ui.horizontal(|ui| {
                ui.label(cat.tr("Nozzle Diameter"));
                for d in [0.2, 0.4, 0.6, 0.8] {
                    history |= ui.selectable_value(&mut w.diameter, Some(d), format!("{d} mm")).clicked();
                }
                history |= ui.button(cat.tr("Refresh")).clicked();
            });
            let cal = &s.calibration;
            if cal.pa_history_status == HistoryStatus::Requested {
                ui.label(cat.tr("Refreshing the previous Flow Dynamics Calibration records"));
            } else if cal.pa_history.is_empty() {
                ui.label(cat.tr("No History Result"));
            }
            Grid::new("pa history").striped(true).show(ui, |ui| {
                for label in ["Name", "Filament", "Nozzle Diameter", "Factor K", "Factor N"] {
                    ui.strong(cat.tr(label));
                }
                ui.end_row();
                for r in &cal.pa_history {
                    ui.label(&r.name);
                    ui.label(&r.filament_id);
                    ui.label(format!("{} mm", r.nozzle_diameter));
                    ui.label(format!("{:.3}", r.k_value));
                    ui.label(format!("{:.3}", r.n_coef));
                    if ui.add_enabled(idle, Button::new(cat.tr("Edit"))).clicked() {
                        w.row = Some(r.clone());
                        w.step = Step::Save;
                    }
                    if ui.add_enabled(idle, Button::new(cat.tr("Delete"))).clicked() {
                        w.delete = Some(r.clone());
                    }
                    ui.end_row();
                }
            });
            if let Some(row) = w.delete.take()
                && !history
                && cal.pa_history.contains(&row)
            {
                ui.horizontal(|ui| {
                    ui.label(format!("{} {}?", cat.tr("Delete"), row.name));
                    if ui.add_enabled(idle, Button::new(cat.tr("Delete"))).clicked() {
                        cmd = Some(Cal::DeletePressureAdvance(row));
                        history = true;
                    } else if !ui.button(cat.tr("Cancel")).clicked() {
                        w.delete = Some(row);
                    }
                });
            }
        } else if w.step == Step::Preset {
            ui.heading(cat.tr(title));
            let trays = mapping::trays(s);
            for t in trays.iter().filter(|t| t.ready) {
                if ui.selectable_value(&mut w.slot, Some((t.ams, t.slot)), mapping::label(t)).changed() {
                    w.preset.clear();
                }
            }
            if let Some(t) = trays.iter().find(|t| t.ready && w.slot == Some((t.ams, t.slot))) {
                ComboBox::from_label(cat.tr("Filament")).selected_text(&w.preset).show_ui(ui, |ui| {
                    for p in b.filaments.ordered().filter(|p| {
                        b.printers.edited.as_ref().is_some_and(|printer| p.compatible_with(printer))
                            && filament(t, p, w.bed, diameter).is_some()
                    }) {
                        crate::controls::row_value(ui, &mut w.preset, p.name.clone(), &p.name);
                    }
                });
                ComboBox::from_label(cat.tr("Plate Type")).selected_text(cat.tr(BEDS[w.bed].0)).show_ui(ui, |ui| {
                    for (i, (name, _)) in BEDS.iter().enumerate() {
                        crate::controls::row_value(ui, &mut w.bed, i, cat.tr(name));
                    }
                });
                if let Some(p) = b.filaments.find(&w.preset)
                    && let Some(f) = filament(t, p, w.bed, diameter)
                {
                    ui.label(format!(
                        "{} mm · {} {} °C · {} °C · {} mm³/s",
                        diameter,
                        cat.tr("Nozzle temperature"),
                        f.nozzle_temp,
                        f.bed_temp,
                        f.max_volumetric_speed
                    ));
                    if ui.add_enabled(idle, Button::new(cat.tr("Start Calibration"))).clicked() {
                        cmd = Some(if w.flow {
                            Cal::StartFlowRatio(vec![f])
                        } else {
                            Cal::StartPressureAdvance { filaments: vec![f], mode: 0 }
                        });
                        w.step = Step::Running;
                    }
                }
            } else {
                ui.label(cat.tr("Please select filament to calibrate."));
            }
        } else if w.step == Step::Running {
            ui.heading(cat.tr(title));
            ui.add(ProgressBar::new(s.progress as f32 / 100.).show_percentage());
            if ui.add_enabled(idle, Button::new(cat.tr("Refresh"))).clicked() {
                cmd = Some(if w.flow { Cal::FlowRatioResult(diameter) } else { Cal::PressureAdvanceResult(diameter) });
            }
            if w.flow {
                for r in &s.calibration.flow_result {
                    if ui.button(format!("{}  {:.4}", r.filament_id, r.flow_ratio)).clicked() {
                        w.ratio = Some(r.flow_ratio);
                        w.name = format!("{} {:.4}", w.preset, r.flow_ratio);
                        w.step = Step::Save;
                    }
                }
            } else {
                for r in &s.calibration.pa_result {
                    if ui.button(format!("{}  K {:.3}", r.filament_id, r.k_value)).clicked() {
                        w.row = Some(r.clone());
                        w.step = Step::Save;
                    }
                }
            }
        } else if w.flow {
            if let Some(ratio) = w.ratio {
                ui.label(format!("{} {ratio:.4}", cat.tr("Flow ratio")));
                ui.text_edit_singleline(&mut w.name);
                if ui
                    .add_enabled(
                        ratio > 0.
                            && ratio.is_finite()
                            && !w.name.trim().is_empty()
                            && b.filaments.find(&w.name).is_none()
                            && !b.filaments.current_is_dirty()
                            && b.filaments.selected().is_ok_and(|p| p.name == w.preset),
                        Button::new(cat.tr("Save")),
                    )
                    .clicked()
                {
                    save = Some((w.name.clone(), ratio));
                }
            }
        } else if let Some(row) = w.row.as_mut() {
            ui.label(cat.tr("Name"));
            ui.text_edit_singleline(&mut row.name);
            ui.label(cat.tr("Factor K"));
            ui.add(DragValue::new(&mut row.k_value).speed(0.001).fixed_decimals(3));
            ui.label(format!("{} {:.3}", cat.tr("Factor N"), row.n_coef));
            if ui.add_enabled(idle && valid(row), Button::new(cat.tr("Save"))).clicked() {
                cmd = Some(Cal::SetPressureAdvance { values: vec![row.clone()], automatic: true });
                history = true;
            }
        }
        if manual {
            self.calibration = Some(crate::calibration::Dialog::new(
                (!w.flow).then_some(orca_calibration::Mode::PressureLine),
                &self.editor.scene.config,
            ));
            self.home = false;
        }
        let diameter = w.diameter.unwrap_or(diameter);
        if let Some(c) = cmd {
            let start = matches!(c, Cal::StartFlowRatio(_) | Cal::StartPressureAdvance { .. });
            if let Err(e) = m.send(Command::Calibration(c)) {
                self.message = e;
                if start {
                    m.wizard.step = Step::Preset;
                }
                return;
            }
            if start {
                m.device.status.calibration.pa_result.clear();
                m.device.status.calibration.flow_result.clear();
            }
        }
        if history {
            m.wizard.step = Step::History;
            let query = PaHistoryQuery {
                filament_id: String::new(),
                nozzle_diameter: diameter,
                extruder_id: None,
                nozzle_flow: None,
                rack_nozzle: None,
            };
            if let Err(e) = m.device.request_pa_history(&mut m.link, &mut m.sequence, query) {
                self.message = format!("{e:?}");
            }
        }
        if let Some((name, ratio)) = save
            && let Err(e) = self.save_ratio(&name, ratio)
        {
            self.message = e.to_string();
        }
    }
    fn save_ratio(&mut self, name: &str, ratio: f32) -> orca_presets::Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No presets")?;
        let old = b.filaments.edited.clone();
        if b.filaments.presets.contains_key(name) && old.as_ref().is_none_or(|p| p.name != name) {
            return Err("The name is the same as another existing preset name".into());
        }
        b.filaments
            .edited
            .as_mut()
            .ok_or("No filament")?
            .config
            .set("filament_flow_ratio", orca_config::Value::Floats(vec![ratio.into()]))?;
        if let Err(e) = self.settings.save_preset(&crate::save_preset::Form::named(Kind::Filament, name), true) {
            if let Some(b) = self.settings.bundle.as_mut() {
                b.filaments.edited = old;
            }
            return Err(e);
        }
        self.refresh_profiles()?;
        if let Some(m) = self.monitor.as_mut() {
            m.wizard.step = Step::Start;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    #[test]
    fn recorded_calibration_packets_and_limits() {
        let cases: Value = serde_json::from_str(include_str!("../../../../oracle/device/fixtures.json")).unwrap();
        let mut tested = 0;
        for case in cases.as_array().unwrap() {
            let Some(rows) = case[0]["calibration_commands"].as_array() else { continue };
            let mut seq = case[0]["sequence"].as_i64().unwrap() as i32 + 2;
            let pressures: Vec<_> = rows
                .iter()
                .map(|r| {
                    let n = |k: &str| r[k].as_i64().unwrap() as i32;
                    let num = |k: &str| r[k].as_f64().unwrap() as f32;
                    let text = |k: &str| r[k].as_str().unwrap().to_owned();
                    PressureAdvance {
                        extruder_id: n("extruder"),
                        nozzle_flow: [
                            NozzleFlow::Standard,
                            NozzleFlow::HighFlow,
                            NozzleFlow::TpuHighFlow,
                            NozzleFlow::E3dHighFlow,
                        ][n("flow") as usize],
                        tray_id: n("tray"),
                        ams_id: n("ams"),
                        slot_id: n("slot"),
                        cali_idx: n("index"),
                        nozzle_pos: n("pos"),
                        nozzle_diameter: num("diameter"),
                        nozzle_sn: text("sn"),
                        filament_id: text("filament"),
                        setting_id: text("setting"),
                        name: text("name"),
                        k_value: num("k"),
                        n_coef: num("n"),
                        confidence: 0,
                    }
                })
                .collect();
            let mut check = |c| {
                let (msg, qos) = Command::Calibration(c).message(seq);
                let index = seq - case[0]["sequence"].as_i64().unwrap() as i32;
                assert_eq!(json!([msg.to_string(), qos, 0]), case[1][index as usize]);
                seq += 1;
                tested += 1;
            };
            check(Cal::SetPressureAdvance { values: pressures.clone(), automatic: case[0]["auto"].as_bool().unwrap() });
            for mut row in pressures {
                check(Cal::DeletePressureAdvance(row.clone()));
                check(Cal::SelectPressureAdvance(row.clone()));
                check(Cal::PressureAdvanceResult(row.nozzle_diameter));
                check(Cal::FlowRatioResult(row.nozzle_diameter));
                row.k_value = 0.;
                assert!(!valid(&row));
                row.k_value = 2.;
                assert!(!valid(&row));
                row.k_value = 0.034;
                assert!(valid(&row));
            }
        }
        assert!(tested > 0);
    }
}
