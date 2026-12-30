//! MainFrame.cpp, calib_dlg.cpp and Plater.cpp calibration project setup.
mod vfa;
use super::*;
use orca_calibration::{
    Mode::{self, *},
    Params, Project,
    dialog::{self, Adjustment},
    flow::{self, Pass, Pattern},
};
use orca_config::DynamicConfig;
use orca_slicer::print::{Print, grouping::AmsSlots};

struct Notice {
    text: String,
    question: bool,
}

// MainFrame::run_calibration retains one dialog per menu entry except
// cornering and the two input-shaping tests. Device wizards are independent.
#[derive(Default)]
pub(super) struct Forms(Vec<Dialog>);

impl Forms {
    pub(super) fn open(&mut self, mode: Option<Mode>, c: &DynamicConfig) -> Dialog {
        if matches!(mode, Some(Cornering | Frequency | Damping)) {
            return Dialog::new(mode, c);
        }
        let mut d = self
            .0
            .iter()
            .position(|d| d.entry() == mode)
            .map(|i| self.0.swap_remove(i))
            .unwrap_or_else(|| Dialog::new(mode, c));
        d.cached = true;
        if mode == Some(PressureTower) {
            // PA_Calibration_Dlg::on_show resets only the numeric range and
            // print numbers, after applying the belt method restriction.
            if c.bool("belt_printer") == Some(true) {
                d.mode = Some(PressureTower);
            }
            d.p = d.mode.unwrap().defaults(c, d.bowden);
        }
        d
    }

    fn remember(&mut self, mut d: Dialog) {
        if d.cached {
            d.confirm = None;
            d.error.clear();
            self.0.push(d);
        }
    }
}

pub(super) struct Dialog {
    cached: bool,
    mode: Option<Mode>,
    p: Params,
    bowden: bool,
    material: usize,
    speeds: String,
    accelerations: String,
    auto: bool,
    pass: Pass,
    pattern: Pattern,
    error: String,
    confirm: Option<Notice>,
}
impl Dialog {
    fn entry(&self) -> Option<Mode> {
        match self.mode {
            Some(PressureLine | PressurePattern) => Some(PressureTower),
            m => m,
        }
    }

    pub(super) fn new(mode: Option<Mode>, c: &DynamicConfig) -> Self {
        Self {
            cached: false,
            mode,
            p: mode.map(|m| m.defaults(c, false)).unwrap_or_default(),
            bowden: false,
            material: 0,
            speeds: String::new(),
            accelerations: String::new(),
            auto: true,
            pass: Pass::Yolo,
            pattern: Pattern::ArchimedeanChords,
            error: String::new(),
            confirm: None,
        }
    }
    fn title(&self) -> &'static str {
        match self.mode {
            None => "Flow Ratio Calibration",
            Some(PressureTower | PressureLine | PressurePattern) => "PA Calibration",
            Some(Temperature) => "Temperature calibration",
            Some(Damping) => "Input shaping Damp test",
            Some(m) => m.name(),
        }
    }
    fn flow(&mut self, ui: &mut Ui, cat: &Language) {
        ui.heading(cat.tr("Calibration Test Type"));
        for (pass, label) in [
            (Pass::Coarse, "Pass 1 (Coarse)"),
            (Pass::Fine, "Pass 2 (Fine)"),
            (Pass::Yolo, "YOLO (Recommended)"),
            (Pass::Perfectionist, "YOLO (Perfectionist)"),
        ] {
            if ui.radio(std::mem::discriminant(&self.pass) == std::mem::discriminant(&pass), cat.tr(label)).clicked() {
                self.pass = pass;
            }
        }
        ui.separator();
        ui.label(cat.tr("Top Surface Pattern"));
        if ui.radio(matches!(self.pattern, Pattern::ArchimedeanChords), cat.tr("Archimedean Chords")).clicked() {
            self.pattern = Pattern::ArchimedeanChords;
        }
        if ui.radio(matches!(self.pattern, Pattern::Monotonic), cat.tr("Monotonic")).clicked() {
            self.pattern = Pattern::Monotonic;
        }
    }
    fn pa(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language) {
        let old = (self.mode, self.bowden);
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.bowden, false, cat.tr("DDE"));
            ui.radio_value(&mut self.bowden, true, cat.tr("Bowden"));
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.mode, Some(PressureTower), cat.tr("PA Tower"));
            ui.add_enabled_ui(c.bool("belt_printer") != Some(true), |ui| {
                for (method, label) in [(PressureLine, "PA Line"), (PressurePattern, "PA Pattern")] {
                    ui.radio_value(&mut self.mode, Some(method), cat.tr(label)).on_disabled_hover_text(
                        cat.tr("Not enabled yet on belt printers — use the PA Tower method instead."),
                    );
                }
            });
        });
        if old != (self.mode, self.bowden) {
            self.p = self.mode.unwrap().defaults(c, self.bowden);
        }
        range(ui, cat, &mut self.p, ["Start PA: ", "End PA: ", "PA step: "], "");
        ui.add_enabled_ui(self.mode == Some(PressureLine), |ui| {
            ui.checkbox(&mut self.p.print_numbers, cat.tr("Print numbers"));
        });
        ui.add_enabled_ui(self.mode == Some(PressurePattern), |ui| {
            for (label, value, tip) in [
                ("Accelerations: ", &mut self.accelerations, "Comma-separated list of printing accelerations"),
                ("Speeds: ", &mut self.speeds, "Comma-separated list of printing speeds"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(cat.tr(label));
                    if ui.add(TextEdit::singleline(value).desired_width(120.)).on_hover_text(cat.tr(tip)).changed() {
                        value.retain(|c| c.is_ascii_digit() || c == ',');
                    }
                });
            }
        });
    }
    fn fields(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language) {
        let Some(mode) = self.mode else {
            return self.flow(ui, cat);
        };
        let p = &mut self.p;
        match mode {
            PressureTower | PressureLine | PressurePattern => self.pa(ui, c, cat),
            Temperature => {
                ui.horizontal_wrapped(|ui| {
                    for (i, &(name, a, b)) in dialog::TEMPERATURE_RANGES.iter().enumerate() {
                        if ui.radio_value(&mut self.material, i, cat.tr(name)).changed() {
                            p.start = a.into();
                            p.end = b.into();
                        }
                    }
                });
                if c.bool("belt_printer") == Some(true) {
                    ui.label(cat.tr("Test model"));
                    for (index, name) in ["Standard", "Overhang"].into_iter().enumerate() {
                        ui.radio_value(&mut p.test_model, index, cat.context("Test model", name));
                    }
                }
                let unit = cat.tr("℃");
                for (label, value) in [("Start temp: ", &mut p.start), ("End temp: ", &mut p.end)] {
                    if field(ui, cat.tr(label), value, &format!(" {unit}")).lost_focus() {
                        let (n, msg) = dialog::temperature_field(*value as u32);
                        *value = n.into();
                        if msg.is_some() {
                            self.error = cat.tr("Supported range: 170%s - 500%s").replace("%s", cat.tr("℃"));
                        }
                    }
                }
                ui.label(format!("{}5 {unit}", cat.tr("Temp step: ")));
                scale_checkbox(ui, cat, p);
            }
            Retraction => range(ui, cat, p, ["Start retraction length: ", "End retraction length: ", "Step"], " mm"),
            VolumetricSpeed => {
                range(ui, cat, p, ["Start volumetric speed: ", "End volumetric speed: ", "Step"], " mm³/s")
            }
            Vfa => {
                range(ui, cat, p, ["Start speed: ", "End speed: ", "Step"], " mm/s");
                scale_checkbox(ui, cat, p);
                ui.checkbox(&mut self.auto, cat.tr("Auto-adjust to max volumetric speed"));
            }
            Cornering | Frequency | Damping => {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut p.test_model, 0, cat.tr("Ringing Tower"));
                    ui.radio_value(&mut p.test_model, 1, cat.tr("Fast Tower"));
                    if mode == Cornering {
                        ui.radio_value(&mut p.test_model, 2, cat.tr("SCV-V2"));
                    }
                });
                if mode == Cornering {
                    let units = if dialog::cornering_limits(c).0 < 1. { " mm" } else { " mm/s" };
                    field(ui, cat.tr("Start: "), &mut p.start, units);
                    field(ui, cat.tr("End: "), &mut p.end, units);
                    use orca_config::enums::GCodeFlavor;
                    ui.set_max_width(300.);
                    ui.weak(cat.tr("Note: Lower values = sharper corners but slower speeds."));
                    let note = match c.enumeration::<GCodeFlavor>("gcode_flavor") {
                        Some(GCodeFlavor::MarlinFirmware) if dialog::cornering_limits(c).0 < 1. => {
                            "Marlin 2 Junction Deviation detected:\nTo test Classic Jerk, set 'Maximum Junction Deviation' in Motion ability to 0."
                        }
                        Some(GCodeFlavor::MarlinFirmware) => {
                            "Marlin 2 Classic Jerk detected:\nTo test Junction Deviation, set 'Maximum Junction Deviation' in Motion ability to a value > 0."
                        }
                        Some(GCodeFlavor::RepRapFirmware) => {
                            "RepRap detected: Jerk in mm/s.\nOrcaSlicer will convert the values to mm/min when necessary."
                        }
                        _ => return,
                    };
                    ui.weak(cat.tr(note));
                    return;
                }
                use orca_config::enums::GCodeFlavor;
                let flavor = c.enumeration::<GCodeFlavor>("gcode_flavor");
                let shared = flavor == Some(GCodeFlavor::RepRapFirmware);
                ComboBox::from_label(cat.tr("Input shaper type")).selected_text(&p.shaper_type).show_ui(ui, |ui| {
                    for &label in dialog::shapers(c) {
                        ui.selectable_value(&mut p.shaper_type, label.to_owned(), label);
                    }
                });
                ui.weak(cat.tr(match flavor {
                    Some(GCodeFlavor::MarlinFirmware | GCodeFlavor::MarlinLegacy) => {
                        "Marlin version => 2.1.2\nFixed-Time motion not yet implemented."
                    }
                    Some(GCodeFlavor::Klipper) => "Klipper version => 0.9.0",
                    Some(GCodeFlavor::RepRapFirmware) => {
                        "RepRapFirmware version => 3.4.0\nCheck your firmware documentation for supported shaper types."
                    }
                    _ if mode == Frequency => {
                        "Please ensure the selected type is compatible with your firmware version."
                    }
                    _ => "Check firmware compatibility.",
                }));
                ui.label(cat.tr("Frequency settings"));
                if mode == Frequency {
                    for (label, values) in
                        [("X Start / End: ", &mut p.frequency_x), ("Y Start / End: ", &mut p.frequency_y)]
                    {
                        ui.horizontal(|ui| {
                            ui.label(cat.tr(if shared { "Frequency (Start / End): " } else { label }));
                            for v in values {
                                ui.add(DragValue::new(v).suffix(" Hz"));
                            }
                        });
                        if shared {
                            break;
                        }
                    }
                    field(ui, cat.tr("Damp: "), &mut p.start, "");
                    ui.weak(cat.tr("Recommended: Set Damp to 0.\nThis will use the printer's default or saved value."));
                } else {
                    ui.horizontal(|ui| {
                        ui.label(cat.tr(if shared { "Frequency: " } else { "Frequency X / Y: " }));
                        ui.add(DragValue::new(&mut p.frequency_x[0]).suffix(" Hz"));
                        if !shared {
                            ui.add(DragValue::new(&mut p.frequency_y[0]).suffix(" Hz"));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(cat.tr("Damp (Start / End): "));
                        for v in [&mut p.start, &mut p.end] {
                            ui.add(DragValue::new(v).speed(0.001).max_decimals(4));
                        }
                    });
                    ui.weak(cat.tr("Note: Use previously calculated frequencies."));
                }
            }
        }
    }
    fn project(&mut self, app: &App, accepted: bool) -> Result<Option<Project>, String> {
        let bundle = app.settings.bundle.as_ref();
        let reset = bundle.and_then(orca_presets::PresetBundle::after_project_reset);
        let fresh;
        let c = if let Some(b) = &reset {
            fresh = b.full_config_secure().map_err(|e| e.to_string())?;
            &fresh
        } else {
            &app.editor.scene.config
        };
        let Some(mode) = self.mode else {
            return flow::flowrate(&app.root, c, self.pass, self.pattern).map(Some);
        };
        let mut p = self.p.clone();
        if matches!(mode, PressureTower | PressureLine | PressurePattern) {
            mode.validate(c, &p)?;
            // PA_Calibration_Dlg::on_start reads both lists even after switching methods.
            p.accelerations = pattern_values(&self.accelerations);
            p.speeds = pattern_values(&self.speeds);
            if let (Some(min), Some(max)) =
                (p.accelerations.iter().copied().reduce(f64::min), p.speeds.iter().copied().reduce(f64::max))
                && min <= max
            {
                return Err("Acceleration values must be greater than speed values.\nPlease verify the inputs.".into());
            }
        }
        if mode == Cornering {
            let (max, threshold) = dialog::cornering_limits(c);
            let message =
                |key: &str, value: f64| app.cat.tr(key).replace("%s", &app.cat.number(&format!("{value:.3}")));
            if mode.validate(c, &p).is_err() {
                return Err(message("Please input valid values:\n(0 <= Cornering <= %s)", max));
            }
            if !accepted && p.end > threshold {
                self.confirm = Some(Notice {
                    text: message("NOTE: High values may cause Layer shift (>%s)", threshold),
                    question: false,
                });
                return Ok(None);
            }
        }
        if mode == Vfa {
            let mut heights = vec![];
            if let Some(b) = reset.as_ref().or(bundle)
                && let Some(machine) = &b.printers.edited
            {
                heights.extend(
                    b.prints
                        .ordered()
                        .filter(|p| p.compatible_with(machine))
                        .filter_map(|p| p.config.float("layer_height")),
                );
            }
            let adjustment = dialog::vfa_adjustment(c, &p, self.auto, &heights)?;
            if !accepted {
                self.confirm = vfa::notice(&app.cat, c, &p, self.auto, adjustment);
                if self.confirm.is_some() {
                    return Ok(None);
                }
            }
            match adjustment {
                Adjustment::None => {}
                Adjustment::ReducedHeight(h) => p.vfa_layer_height = h,
                Adjustment::ConfirmLowerSpeed { height, end } => {
                    p.vfa_layer_height = height;
                    p.end = end;
                }
                Adjustment::ConfirmClamping { .. } => {}
            }
        }
        orca_calibration::prepare(mode, c, p).map(Some)
    }
}
// ParseStringValues uses istream_iterator<int> on the digit/comma controls.
// Extraction stops on overflow, while zero is read and discarded.
fn pattern_values(input: &str) -> Vec<f64> {
    input
        .split(',')
        .filter(|v| !v.is_empty())
        .map_while(|v| v.parse::<i32>().ok())
        .filter(|v| *v > 0)
        .map(f64::from)
        .collect()
}

fn scale_checkbox(ui: &mut Ui, cat: &Language, p: &mut Params) {
    ui.checkbox(&mut p.nozzle_based_resize, cat.tr("Auto-scale for nozzle")).on_hover_text(cat.tr(concat!(
        "This model is designed around a 0.4 mm nozzle with a 0.2 mm layer height.\n",
        "When the scaling option is enabled (recommended), it dynamically resizes to match your current nozzle diameter",
        " and an appropriate layer height, making the test both accurate and easy to read.\n",
        "Turn scaling off only if you wish to print the reference model exactly as-is."
    )));
}

fn field(ui: &mut Ui, label: &str, x: &mut f64, unit: &str) -> Response {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(DragValue::new(x).speed(0.001).max_decimals(4).suffix(unit))
    })
    .inner
}
fn range(ui: &mut Ui, cat: &Language, p: &mut Params, labels: [&str; 3], unit: &str) {
    for (label, x) in labels.into_iter().zip([&mut p.start, &mut p.end, &mut p.step]) {
        if label == "Step" {
            field(ui, &format!("{}: ", cat.context("Increment", label)), x, unit);
        } else {
            field(ui, cat.tr(label), x, unit);
        }
    }
}
impl App {
    pub fn calibration_menu(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
        ui.add_enabled_ui(!self.home && !self.preview.active && self.job.is_none(), |ui| {
            ui.menu_button(cat.tr("Calibration"), |ui| {
                let mut item = |ui: &mut Ui, name: &str, m| {
                    if ui.button(cat.tr(name)).clicked() {
                        self.calibration = Some(self.calibration_forms.open(m, &self.editor.scene.config));
                        ui.close();
                    }
                };
                item(ui, "Temperature", Some(Temperature));
                item(ui, "Max flowrate", Some(VolumetricSpeed));
                item(ui, "Pressure advance", Some(PressureTower));
                item(ui, "Flow ratio", None);
                item(ui, "Retraction", Some(Retraction));
                item(ui, "Cornering", Some(Cornering));
                ui.menu_button(cat.tr("Input Shaping"), |ui| {
                    item(ui, "Input Shaping Frequency", Some(Frequency));
                    item(ui, "Input Shaping Damping/zeta factor", Some(Damping));
                });
                item(ui, "VFA", Some(Vfa));
                if ui.button(cat.tr("Calibration Guide")).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab("https://www.orcaslicer.com/wiki/calibration_guide"));
                    ui.close();
                }
            });
        });
    }
    pub(super) fn install_calibration(&mut self, mut project: Project) -> Result<(), String> {
        let mut plates = scene::bed(&project.settings);
        for _ in 0..project.object_plates.iter().copied().max().unwrap_or(0) {
            plates.create_plate(&mut project.model, false)?;
        }
        for plate in &mut plates.plates {
            plate.config.remove("filament_map_mode");
        }
        for (object, plate) in project.model.objects.iter_mut().zip(&project.object_plates) {
            object.translate_instances(plates.plates[*plate].origin);
        }
        self.editor.edit(|s| {
            *s = scene::Scene {
                plates,
                model: project.model,
                config: project.settings,
                calibration: project.mode.map(|m| (m, project.params)),
                artwork: s.artwork.clone(),
                ..Default::default()
            };
            Ok(())
        })?;
        self.fit = true;
        self.home = false;
        self.preview.leave_file();
        self.output = None;
        self.message.clear();
        Ok(())
    }
    pub fn calibration_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.calibration.take() else {
            return;
        };
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        let accepted = d.confirm.is_some();
        let blocked = accepted || !d.error.is_empty();
        Window::new(self.tr(d.title())).enabled(!blocked).open(&mut open).collapsible(false).show(ctx, |ui| {
            let layer = ui.layer_id();
            ui.memory_mut(|memory| memory.set_modal_layer(layer));
            d.fields(ui, &self.editor.scene.config, &self.cat);
            ui.horizontal(|ui| {
                submit = ui.add_enabled(self.job.is_none(), Button::new(self.tr("OK"))).clicked();
                cancel = ui.button(self.tr("Cancel")).clicked();
            });
        });
        if !d.error.is_empty() {
            // A validation warning always returns to the same form. Acknowledging
            // it must never take the path that accepts a proposed adjustment.
            let warning = Modal::new(Id::new("Calibration warning")).show(ctx, |ui| {
                ui.set_width(430.);
                ui.label(self.cat.tr(&d.error));
                let ok = ui.button(self.tr("OK"));
                if ui.memory(|m| m.focused().is_none()) {
                    ok.request_focus();
                }
                ok.clicked()
            });
            if warning.inner || (!warning.backdrop_response.clicked() && warning.should_close()) {
                d.error.clear();
            }
        } else if let Some(notice) = &d.confirm {
            let modal = Modal::new(Id::new("Calibration notice")).show(ctx, |ui| {
                ui.set_width(430.);
                ui.heading(self.tr(d.title()));
                ui.label(&notice.text);
                ui.horizontal(|ui| {
                    let label = if notice.question { "Yes" } else { "OK" };
                    let accept = ui.add_enabled(self.job.is_none(), Button::new(self.tr(label)));
                    submit = accept.clicked();
                    if notice.question {
                        let no = ui.button(self.tr("No"));
                        if ui.memory(|m| m.focused().is_none()) {
                            no.request_focus();
                        }
                        cancel = no.clicked();
                    } else if ui.memory(|m| m.focused().is_none()) {
                        accept.request_focus();
                    }
                });
            });
            // The original ignores the return value of the informational OK dialog.
            // A backdrop click is not a dismissal in the native dialog.
            if !modal.backdrop_response.clicked() && modal.should_close() {
                if notice.question {
                    cancel = true;
                } else {
                    submit = self.job.is_none();
                }
            }
        }
        if submit && d.error.is_empty() {
            d.confirm = None;
            match d.project(self, accepted) {
                Ok(Some(project)) => {
                    self.calibration_forms.remember(d);
                    self.request(files::Next::Calibration(Box::new(project)), ctx);
                    return;
                }
                Ok(None) => d.error.clear(),
                Err(e) => d.error = e,
            }
        }
        if cancel && accepted {
            d.confirm = None;
            cancel = false;
        }
        if open && !cancel {
            self.calibration = Some(d);
        } else {
            self.calibration_forms.remember(d);
        }
    }
}

#[derive(Debug)]
pub struct Slice {
    pub sliced: orca_project::Sliced,
    pub config: DynamicConfig,
    pub filename: Result<String, String>,
    pub postprocess: Vec<String>,
    pub gcode: String,
    pub warnings: String,
    pub pattern: Option<orca_model::custom_gcode::Info>,
}

// Calibration parameters are transient in Plater. A 3MF round trip alone would
// silently drop per-layer changes, so use the same export entry as the oracle.
pub fn slice(
    s: &scene::Scene,
    current: usize,
    filename_base: &str,
    inventory: Option<AmsSlots>,
    mut progress: impl FnMut(u32, &str) -> Result<(), String>,
) -> Result<Slice, String> {
    let part = &s.plates.plates[current];
    let mut config = s.config.clone();
    config.apply(&part.config, false).map_err(|e| e.to_string())?;
    let mut model = s.model.clone();
    if s.plates.plates.len() > 1 {
        let mut object = 0;
        model.objects.retain_mut(|o| {
            let mut instance = 0;
            o.instances.retain(|_| {
                let keep = part.contain_instance((object, instance));
                instance += 1;
                keep
            });
            object += 1;
            !o.instances.is_empty()
        });
    }
    if let Some((PressurePattern, params)) = &s.calibration {
        let [x, y, _] = part.origin;
        orca_calibration::refresh_pressure_pattern_on_plate(&mut model, &config, params, current, [x, y])?;
    } else {
        model.custom_gcode = model.plates_custom_gcodes.get(&current).cloned().unwrap_or_default();
    }
    let mut print = Print::default();
    print.settings.plate_index = current;
    print.settings.plate_name.clone_from(&part.name);
    print.settings.origin = part.origin;
    // Match cli/slice.rs::is_bambu before Print::validate and export.
    let bambu = config
        .string("printer_model")
        .filter(|name| !name.is_empty())
        .or_else(|| config.string("printer_settings_id"))
        .is_some_and(|name| name.starts_with("Bambu Lab"));
    print.apply(model, config).map_err(|e| e.to_string())?;
    print.settings.is_bbl_printer = bambu;
    print.settings.ams_slots = inventory;
    if print.objects.is_empty() {
        return Err("Nothing to slice on this plate".into());
    }
    let validation = print.validate();
    if let Some(e) = validation.error {
        return Err(e.message);
    }
    let plate = orca_export::plate::try_process_with_cache(
        &mut print,
        None,
        |p, text| progress(p, text).map_err(orca_slicer::print::Error::Slicing),
        &[],
    )
    .map_err(|e| e.to_string())?;
    progress(80, "Generating G-code")?;
    let mut result = orca_export::run::export_calibrated(
        &print,
        &plate,
        orca_export::run::template_seed(),
        s.calibration.as_ref().map(|(m, p)| (*m, p)),
    )
    .map_err(|e| e.to_string())?;
    let filename = orca_export::finished_output_filename(&print, &result, filename_base).map_err(|e| e.to_string());
    let postprocess = std::mem::take(&mut result.result.postprocess_warnings);
    let warnings = validation
        .warnings
        .into_iter()
        .map(|i| i.message)
        .chain(std::mem::take(&mut result.warnings))
        .chain(std::mem::take(&mut result.notices))
        .collect::<Vec<_>>()
        .join("\n");
    let config = print.settings.full_config.clone();
    let gcode = result.gcode.clone();
    let sliced = orca_export::sliced::describe(&config, &print, &plate, part, result, Default::default());
    let pattern = matches!(s.calibration, Some((PressurePattern, _))).then(|| print.model.custom_gcode.clone());
    Ok(Slice { sliced, config, filename, gcode, warnings, pattern, postprocess })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{SubstitutionContext, SubstitutionRule};
    use std::io::Read;
    fn unstamped(mut s: String) -> String {
        let prefix = "; generated by OrcaSlicer 2.5.5 on ";
        let i = s.find(prefix).unwrap() + prefix.len();
        let end = i + "YYYY-MM-DD at HH:MM:SS".len();
        assert_eq!(s.as_bytes()[end], b'\n');
        s.replace_range(i..end, "");
        s
    }
    #[test]
    fn calibration_waits_for_unsaved_objects_and_opens_a_separate_project() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.load(cube);
        let original = root.path().join("work.3mf");
        app.write_file("save_project_as", &original).unwrap();
        app.load(cube);
        assert!(app.dirty());
        let old = std::fs::read(&original).unwrap();
        let mut d = Dialog::new(Some(PressureTower), &app.editor.scene.config);
        let project = d.project(&app, false).unwrap().unwrap();
        app.request(files::Next::Calibration(Box::new(project)), &Context::default());
        assert!(app.files.modal(), "calibration replaced the unsaved plate without asking");
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        assert_eq!(app.files.project.as_ref(), Some(&original));
        assert!(app.editor.scene.calibration.is_none());
        assert_eq!(std::fs::read(&original).unwrap(), old);
    }

    #[test]
    fn saving_before_calibration_keeps_the_original_project_and_resets_history() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.load(cube);
        let original = root.path().join("work.3mf");
        app.write_file("save_project_as", &original).unwrap();
        app.load(cube);
        app.desktop.config.settings["app"]["save_project_choise"] = "yes".into();
        let mut d = Dialog::new(Some(PressureTower), &app.editor.scene.config);
        let project = d.project(&app, false).unwrap().unwrap();
        app.request(files::Next::Calibration(Box::new(project)), &Context::default());
        assert!(app.editor.scene.calibration.is_some(), "{}", app.message);
        assert!(app.files.project.is_none());
        let saved = orca_project::read_archive(&original, orca_project::LoadStrategy::LOAD_MODEL).unwrap();
        assert_eq!(saved.model.objects.len(), 2);
        app.editor.command("undo").unwrap();
        assert!(app.editor.scene.model.objects.is_empty());
        assert!(!app.editor.enabled("undo"));
    }

    #[test]
    fn calibration_uses_parent_after_dropping_embedded_preset() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::preset_dialogs::tests::test_app(root.path()).unwrap();
        let prints = &mut app.settings.bundle.as_mut().unwrap().prints;
        let original = app.editor.scene.config.floats("travel_speed").unwrap().to_vec();
        assert_ne!(original, [123.]);
        prints.edited.as_mut().unwrap().config.insert("travel_speed", orca_config::Value::Floats(vec![123.]));
        prints.save_in_project("Project walls", "2.5.5", false).unwrap();
        app.refresh_profiles().unwrap();
        assert_eq!(app.editor.scene.config.string("print_settings_id"), Some("Project walls"));
        let mut d = Dialog::new(Some(PressureTower), &app.editor.scene.config);
        let project = d.project(&app, false).unwrap().unwrap();
        assert_eq!(app.editor.scene.config.floats("travel_speed").unwrap(), [123.]);
        assert_eq!(app.settings.bundle.as_ref().unwrap().prints.selected().unwrap().name, "Project walls");
        assert_eq!(app.editor.scene.config.string("print_settings_id"), Some("Project walls"));
        app.request(files::Next::Calibration(Box::new(project)), &Context::default());
        assert!(app.editor.scene.calibration.is_some(), "{}", app.message);
        let prints = &app.settings.bundle.as_ref().unwrap().prints;
        assert!(!prints.is_embedded("Project walls"));
        assert_eq!(prints.edited.as_ref().unwrap().name, "Standard");
        assert_eq!(app.editor.scene.config.floats("travel_speed").unwrap(), original);
        assert_eq!(app.editor.scene.config.string("print_settings_id"), Some("Standard"));
    }

    #[test]
    fn scale_checkbox_controls_temperature_and_vfa_projects() {
        for mode in [Temperature, Vfa] {
            let root = tempfile::tempdir().unwrap();
            let mut app = App::new(root.path());
            app.cat = Language::load(root.path(), "en").unwrap();
            app.editor.scene.config.insert("nozzle_diameter", orca_config::Value::Floats(vec![0.6]));
            app.editor.scene.config.insert("initial_layer_print_height", orca_config::Value::Float(0.22));
            app.editor.scene.config.insert("filament_max_volumetric_speed", orca_config::Value::Floats(vec![100.]));
            app.calibration = Some(Dialog::new(Some(mode), &app.editor.scene.config));
            let ctx = Context::default();
            let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            let output = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            let pos = output
                .shapes
                .into_iter()
                .find_map(|s| match s.shape {
                    Shape::Text(t) if t.galley.text() == "Auto-scale for nozzle" => Some(t.pos + vec2(5., 5.)),
                    _ => None,
                })
                .expect("missing scale checkbox");
            assert!(app.calibration.as_ref().unwrap().p.nozzle_based_resize);
            let mut d = app.calibration.take().unwrap();
            let scaled = d.project(&app, false).unwrap().unwrap();
            assert_eq!(scaled.settings.float("initial_layer_print_height"), Some(0.3));
            app.calibration = Some(d);
            for pressed in [true, false] {
                let events = vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
                ];
                let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
            }
            assert!(!app.calibration.as_ref().unwrap().p.nozzle_based_resize, "{mode:?}");
            let unscaled = app.calibration.take().unwrap().project(&app, false).unwrap().unwrap();
            assert_eq!(unscaled.settings.float("initial_layer_print_height"), Some(0.22));
        }
    }

    #[test]
    fn vfa_announces_reduced_height_before_starting() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::preset_dialogs::tests::test_app(root.path()).unwrap();
        let prints = &mut app.settings.bundle.as_mut().unwrap().prints;
        prints.presets.get_mut("High strength").unwrap().config.insert("layer_height", orca_config::Value::Float(0.1));
        let c = &mut app.editor.scene.config;
        c.insert("filament_max_volumetric_speed", orca_config::Value::Floats(vec![10.]));
        let mut d = Dialog::new(Some(Vfa), c);
        app.cat = Language::load(root.path(), "en").unwrap();
        assert!(d.project(&app, false).unwrap().is_none(), "missing layer height notice");
        let notice = d.confirm.as_ref().unwrap();
        assert!(!notice.question);
        assert!(notice.text.contains("reduced to 0.10 mm"), "{}", notice.text);
        let project = d.project(&app, true).unwrap().unwrap();
        assert_eq!(project.params.vfa_layer_height, 0.1);
        assert_eq!(project.params.end, 200.);
    }

    #[test]
    fn vfa_proposes_lower_speed_or_warns_about_clamping() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::preset_dialogs::tests::test_app(root.path()).unwrap();
        app.cat = Language::load(root.path(), "en").unwrap();
        let c = &mut app.editor.scene.config;
        c.insert("filament_max_volumetric_speed", orca_config::Value::Floats(vec![6.]));
        let mut d = Dialog::new(Some(Vfa), c);
        d.p.end = 400.;
        assert!(d.project(&app, false).unwrap().is_none());
        let notice = d.confirm.as_ref().unwrap();
        assert!(notice.question);
        assert!(notice.text.contains("end speed lowered to"), "{}", notice.text);
        assert!(!notice.text.contains('%'));
        assert!(d.project(&app, true).unwrap().unwrap().params.end < 400.);
        d.auto = false;
        assert!(d.project(&app, false).unwrap().is_none());
        let notice = d.confirm.as_ref().unwrap();
        assert!(notice.question);
        assert!(notice.text.contains("Enable \"Auto-adjust\""), "{}", notice.text);
        assert!(!notice.text.contains('%'));
        assert_eq!(d.project(&app, true).unwrap().unwrap().params.end, 400.);
        d.p.nozzle_based_resize = false;
        assert!(d.project(&app, false).unwrap().is_none());
        assert!(d.confirm.as_ref().unwrap().text.contains("Auto-scale for nozzle"));
    }

    #[test]
    fn vfa_notice_keyboard_distinguishes_information_from_a_question() {
        for (question, key) in [(true, Key::Enter), (true, Key::Escape), (false, Key::Escape), (false, Key::Enter)] {
            let root = tempfile::tempdir().unwrap();
            let mut app = crate::preset_dialogs::tests::test_app(root.path()).unwrap();
            let prints = &mut app.settings.bundle.as_mut().unwrap().prints;
            prints
                .presets
                .get_mut("High strength")
                .unwrap()
                .config
                .insert("layer_height", orca_config::Value::Float(0.1));
            let c = &mut app.editor.scene.config;
            c.insert("filament_max_volumetric_speed", orca_config::Value::Floats(vec![10.]));
            let mut d = Dialog::new(Some(Vfa), c);
            d.auto = !question;
            assert!(d.project(&app, false).unwrap().is_none());
            assert_eq!(d.confirm.as_ref().unwrap().question, question);
            app.calibration = Some(d);
            let ctx = Context::default();
            for _ in 0..2 {
                let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            }
            let events =
                vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
            if question {
                let form = app.calibration.unwrap();
                assert!(form.confirm.is_none(), "{key:?}");
                assert_eq!(form.p.end, 200.);
                assert!(app.editor.scene.calibration.is_none());
            } else {
                assert!(app.calibration.is_none(), "{key:?}");
                assert_eq!(app.editor.scene.calibration.unwrap().1.vfa_layer_height, 0.1);
            }
        }
    }

    #[test]
    fn cornering_warns_once_and_only_for_valid_high_values() {
        let root = tempfile::tempdir().unwrap();
        let app = App::new(root.path());
        let mut d = Dialog::new(Some(Cornering), &app.editor.scene.config);
        d.p.end = 101.;
        assert_eq!(
            d.project(&app, false).err().as_deref(),
            Some("Please input valid values:\n(0 <= Cornering <= 100.000)")
        );
        assert!(d.confirm.is_none());
        d.p.end = 20.;
        assert!(d.project(&app, false).unwrap().is_some());
        d.p.end = 21.;
        assert!(d.project(&app, false).unwrap().is_none());
        let notice = d.confirm.take().unwrap();
        assert!(!notice.question);
        assert_eq!(notice.text, "NOTE: High values may cause Layer shift (>20.000)");
        let result = d.project(&app, true).unwrap().unwrap();
        assert_eq!(result.params.end, 21.);
    }

    #[test]
    fn cached_calibrations_preserve_independent_choices_and_clear_messages() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let forms = &mut app.calibration_forms;
        let c = &app.editor.scene.config;
        for mode in [Temperature, Retraction, VolumetricSpeed, Vfa, Cornering, Frequency, Damping] {
            let mut d = forms.open(Some(mode), c);
            d.p.end = 123.75;
            d.auto = false;
            d.error = "old error".into();
            d.p.test_model = 1;
            forms.remember(d);
        }
        for mode in [Vfa, Temperature, VolumetricSpeed, Retraction] {
            let d = forms.open(Some(mode), c);
            assert_eq!(d.p.end, 123.75, "{mode:?}");
            assert_eq!(d.p.test_model, 1);
            assert!(!d.auto);
            assert!(d.error.is_empty());
        }
        for mode in [Cornering, Frequency, Damping] {
            let d = forms.open(Some(mode), c);
            assert_eq!(d.p.end, mode.defaults(c, false).end);
            assert_eq!(d.p.test_model, 0);
        }
    }

    #[test]
    fn belt_temperature_overhang_selects_the_engraved_tower() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        app.cat = Language::load(root.path(), "en").unwrap();
        let ctx = Context::default();
        let picker = |app: &mut App| {
            app.command("calib_temperature", "", &ctx);
            let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            let output = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            output.shapes.into_iter().find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == "Overhang" => Some(t.pos + vec2(4., 4.)),
                _ => None,
            })
        };
        assert!(picker(&mut app).is_none());
        app.editor.scene.config.set("belt_printer", orca_config::Value::Bool(true)).unwrap();
        let pos = picker(&mut app).expect("missing belt temperature model selector");
        for pressed in [true, false] {
            let events = vec![
                Event::PointerMoved(pos),
                Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ];
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
        }
        let mut d = app.calibration.take().unwrap();
        let project = d.project(&app, false).unwrap().unwrap();
        assert_eq!(project.params.test_model, 1);
        assert_eq!(project.model.objects.len(), 1);
        let codes = &project.model.custom_gcode.gcodes;
        assert_eq!(codes.len(), 8);
        assert_eq!(codes[0].extra, "M104 S225 ; belt temp zone 225");
        assert_eq!(codes[7].extra, "M104 S190 ; belt temp zone 190");
    }

    #[test]
    fn dismissing_invalid_calibration_keeps_the_form_without_starting_a_project() {
        for key in [Key::Escape, Key::Enter] {
            let root = tempfile::tempdir().unwrap();
            let mut app = App::new(root.path());
            let mut d = Dialog::new(Some(Cornering), &app.editor.scene.config);
            d.p.end = 101.;
            d.error = d.project(&app, false).err().unwrap();
            app.calibration = Some(d);
            let ctx = Context::default();
            for _ in 0..2 {
                let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            }
            let view = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            assert!(
                view.shapes.iter().any(|s| matches!(&s.shape,
                    Shape::Text(t) if t.galley.text() == app.tr("Ringing Tower")
                )),
                "the warning should leave the form visible"
            );
            let events =
                vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
            let d = app.calibration.as_ref().unwrap();
            assert!(d.error.is_empty(), "warning still open after {key:?}");
            assert_eq!(d.p.end, 101.);
            assert!(d.confirm.is_none());
            assert!(app.editor.scene.model.objects.is_empty());
        }
    }

    #[test]
    fn pressure_reopen_keeps_method_and_lists_but_resets_range() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        app.command("calib_pressure_advance", "", &ctx);
        let d = app.calibration.as_mut().unwrap();
        d.mode = Some(PressurePattern);
        d.bowden = true;
        d.accelerations = "0,1500".into();
        d.speeds = "100,200".into();
        d.p.end = 0.7;
        let cancel = |app: &mut App| {
            let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            let output = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
            let pos = output
                .shapes
                .into_iter()
                .find_map(|s| match s.shape {
                    Shape::Text(t) if t.galley.text() == app.tr("Cancel") => Some(t.pos + vec2(4., 4.)),
                    _ => None,
                })
                .unwrap();
            for pressed in [true, false] {
                let events = vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
                ];
                let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
            }
            assert!(app.calibration.is_none());
        };
        cancel(&mut app);
        app.command("calib_pressure_advance", "", &ctx);
        let d = app.calibration.as_ref().unwrap();
        assert_eq!(d.mode, Some(PressurePattern));
        assert!(d.bowden);
        assert_eq!((d.p.end, d.p.step), (1., 0.05));
        assert_eq!(d.accelerations, "0,1500");
        assert_eq!(d.speeds, "100,200");
        cancel(&mut app);
        // The separate manual device wizard must not replace MainFrame's selection.
        app.calibration = Some(Dialog::new(Some(PressureLine), &app.editor.scene.config));
        cancel(&mut app);
        assert_eq!(
            app.calibration_forms.0.iter().find(|d| d.entry() == Some(PressureTower)).unwrap().mode,
            Some(PressurePattern)
        );
        app.editor.scene.config.set("belt_printer", orca_config::Value::Bool(true)).unwrap();
        app.command("calib_pressure_advance", "", &ctx);
        let d = app.calibration.unwrap();
        assert_eq!(d.mode, Some(PressureTower));
        assert_eq!((d.p.end, d.p.step), (1., 0.02));
        assert_eq!(d.speeds, "100,200");
    }

    #[test]
    fn pattern_lists_ignore_zero_and_stop_at_integer_overflow() {
        let root = tempfile::tempdir().unwrap();
        let app = App::new(root.path());
        let mut d = Dialog::new(Some(PressurePattern), &app.editor.scene.config);
        d.accelerations = "0,1000,,2000,0,".into();
        d.speeds = "80,0,100,2147483648,160".into();
        let project = d.project(&app, false).unwrap().unwrap();
        assert_eq!(project.params.accelerations, [1000., 2000.]);
        assert_eq!(project.params.speeds, [80., 100.]);
        d.mode = Some(PressureTower);
        d.speeds = "1000".into();
        assert_eq!(
            d.project(&app, false).err().as_deref(),
            Some("Acceleration values must be greater than speed values.\nPlease verify the inputs.")
        );
    }

    #[test]
    fn pressure_dialog_uses_the_selected_catalogue() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("i18n/de");
        std::fs::create_dir_all(&dir).unwrap();
        // GNU MO with an empty header and the German PA Tower entry.
        let mut mo: Vec<_> = [0x950412de_u32, 0, 2, 28, 44, 0, 0, 0, 60, 8, 61, 0, 60, 7, 70]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        mo.extend_from_slice(b"\0PA Tower\0PA Turm\0");
        std::fs::write(dir.join("OrcaSlicer.mo"), mo).unwrap();
        let mut app = App::new(root.path());
        app.cat = Language::load(root.path(), "de").unwrap();
        assert_eq!(app.cat.tr("PA Tower"), "PA Turm");
        app.calibration = Some(Dialog::new(Some(PressureTower), &app.editor.scene.config));
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
        let output = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert!(labels.contains(&"PA Turm"), "{labels:?}");
        assert!(labels.contains(&"PA Line"));
        for label in ["Accelerations:", "Speeds:"] {
            assert!(labels.iter().any(|s| s.trim() == label), "{labels:?}");
        }
    }

    #[test]
    fn pressure_pattern_slices_each_arranged_plate() {
        let mut app = App::new(Path::new("."));
        let config = &mut app.editor.scene.config;
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        config.set_deserialize("nozzle_diameter", "0.4,0.6", &mut context).unwrap();
        config.set_deserialize("printable_area", "0x0,108x0,108x108,0x108", &mut context).unwrap();
        config.set_deserialize("layer_change_gcode", "G92 E0", &mut context).unwrap();
        let mut dialog = Dialog::new(Some(PressurePattern), config);
        dialog.p.end = 0.02;
        dialog.p.step = 0.005;
        dialog.speeds = "80,100".into();
        dialog.accelerations = "500,1000".into();
        let project = dialog.project(&app, false).unwrap().unwrap();
        app.install_calibration(project).unwrap();
        let scene = &app.editor.scene;
        assert!(scene.plates.plates.len() > 1);
        assert_eq!(scene.model.objects.len(), 4);
        let job = job::Job::start(scene.clone(), app.editor.revision, PathBuf::new(), true);
        let output = loop {
            if let job::Event::Done(result) = job.events.recv().unwrap() {
                break result.unwrap();
            }
        };
        assert!(output.all);
        for (i, plate) in scene.plates.plates.iter().enumerate() {
            let initial = &scene.model.plates_custom_gcodes[&i];
            let refreshed = &output.patterns[&i];
            assert_eq!(refreshed.gcodes, initial.gcodes, "pattern changed coordinates on plate {i}");
            let pattern_count = plate.instances().count();
            let gcode = std::fs::read_to_string(output.path(i)).unwrap();
            assert_eq!(gcode.matches("; start pressure advance pattern for layer").count(), 4 * pattern_count);
            let upload = output.upload(i, true, None).unwrap();
            let mut archive = zip::ZipArchive::new(upload).unwrap();
            let mut embedded = String::new();
            archive.by_name(&format!("Metadata/plate_{}.gcode", i + 1)).unwrap().read_to_string(&mut embedded).unwrap();
            assert!(gcode == embedded, "archive contents differ on plate {i}");
        }
    }

    #[test]
    fn dialog_to_preview_matches_cpp() {
        for (case, mode) in [
            ("tower", PressureTower),
            ("line", PressureLine),
            ("pattern", PressurePattern),
            ("retraction", Retraction),
            ("belt", PressureTower),
            ("dual-line", PressureLine),
            ("dual-tower", PressureTower),
        ] {
            let dir = Path::new("../../oracle/calibration/cases").join(case);
            let input = std::fs::read_to_string(dir.join("input")).unwrap();
            let mut lines = input.lines();
            let args: Vec<_> = lines.next().unwrap().split_whitespace().collect();
            let mut app = App::new(Path::new("."));
            let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
            for line in lines {
                let (key, v) = line.split_once('=').unwrap();
                app.editor.scene.config.set_deserialize(key, v, &mut ctx).unwrap();
            }
            let mut dialog = Dialog::new(Some(mode), &app.editor.scene.config);
            dialog.p.start = args[1].parse().unwrap();
            dialog.p.end = args[2].parse().unwrap();
            dialog.p.step = args[3].parse().unwrap();
            if mode == PressureLine {
                dialog.p.print_numbers = args[4] == "1";
            }
            dialog.p.nozzle_based_resize = args[5] == "1";
            let project = dialog.project(&app, false).unwrap().unwrap();
            app.request(files::Next::Calibration(Box::new(project)), &Context::default());
            assert!(app.message.is_empty(), "{}", app.message);
            if case == "tower" {
                let mut reached = vec![];
                let stopped = slice(&app.editor.scene, 0, "", None, |p, _| {
                    reached.push(p);
                    if p == 15 { Err("Slicing cancelled".into()) } else { Ok(()) }
                });
                assert_eq!(stopped.unwrap_err(), "Slicing cancelled");
                assert_eq!(reached, [5, 15]);
            }
            let job = job::Job::with_inventory(
                app.editor.scene.clone(),
                app.editor.revision,
                PathBuf::new(),
                false,
                None,
                case.into(),
            );
            assert!(matches!(job.events.recv().unwrap(), job::Event::Slicing));
            let mut stages = vec![];
            let result = loop {
                match job.events.recv().unwrap() {
                    job::Event::Progress(1, percent, text) => stages.push((percent, text)),
                    job::Event::Done(result) => break result,
                    _ => panic!("Unexpected event in {case}"),
                }
            };
            let support = if case == "belt" { "Generating support" } else { "Checking support necessity" };
            assert_eq!(
                stages.iter().map(|(p, text)| (*p, text.as_str())).collect::<Vec<_>>(),
                [
                    (5, "Slicing mesh"),
                    (15, "Generating walls"),
                    (25, "Generating infill regions"),
                    (35, "Generating infill toolpath"),
                    (50, support),
                    (71, "Detect overhangs for auto-lift"),
                    (70, "Generating skirt & brim"),
                    (75, "Optimizing toolpath"),
                    (80, "Generating G-code"),
                ],
                "{case}"
            );
            let output = result.unwrap();
            let mut expected = String::new();
            flate2::read::GzDecoder::new(std::fs::File::open(dir.join("cpp.gcode.gz")).unwrap())
                .read_to_string(&mut expected)
                .unwrap();
            let time = expected
                .lines()
                .find_map(|line| {
                    line.strip_prefix("; estimated printing time (normal mode) = ")
                        .or_else(|| line.split_once("; total estimated time: ").map(|(_, time)| time))
                })
                .unwrap()
                .replace(' ', "");
            assert_eq!(output.names[&1], Ok(format!("{case}_PLA_{time}.gcode")));
            let got = unstamped(std::fs::read_to_string(output.path(0)).unwrap());
            let expected = unstamped(expected);
            assert!(
                got == expected,
                "{case} differs at byte {:?}",
                got.bytes().zip(expected.bytes()).position(|(a, b)| a != b)
            );
            if case == "pattern" {
                let mut moved = app.editor.scene.clone();
                moved.model.objects[0].translate_instances([7., -4., 0.]);
                let mut reference = String::new();
                flate2::read::GzDecoder::new(std::fs::File::open(dir.join("moved.gcode.gz")).unwrap())
                    .read_to_string(&mut reference)
                    .unwrap();
                let actual = slice(&moved, 0, "", None, |_, _| Ok(())).unwrap().gcode;
                let (actual, reference) = (unstamped(actual), unstamped(reference));
                assert!(
                    actual == reference,
                    "moved pattern differs at byte {:?}",
                    actual.bytes().zip(reference.bytes()).position(|(a, b)| a != b)
                );

                // A completed slice must publish the same paths to the project
                // that were sent to preview, including after saving and reopening.
                let mut changed = app.editor.scene.clone();
                changed.model.objects[0].translate_instances([7., -4., 0.]);
                let mut reopened = App::new(&app.root);
                reopened.editor.scene = changed;
                reopened.start_slicing("slice_plate");
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
                while reopened.job.is_some() {
                    assert!(std::time::Instant::now() < deadline);
                    reopened.poll_job();
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert!(reopened.output.is_some(), "{}", reopened.message);
                let tmp = tempfile::tempdir().unwrap();
                let path = tmp.path().join("moved.3mf");
                std::fs::write(&path, reopened.editor.scene.project().unwrap()).unwrap();
                let saved = orca_project::load_bbs_3mf(
                    &path,
                    orca_project::LoadStrategy::LOAD_CONFIG | orca_project::LoadStrategy::LOAD_MODEL,
                )
                .unwrap();
                let mut expected_model = reopened.editor.scene.model.clone();
                orca_calibration::refresh_pressure_pattern(
                    &mut expected_model,
                    &reopened.editor.scene.config,
                    &dialog.p,
                )
                .unwrap();
                let stored = &saved.model.plates_custom_gcodes[&0].gcodes;
                let expected = &expected_model.plates_custom_gcodes[&0].gcodes;
                assert_eq!(stored.len(), 4);
                assert!(stored == expected, "saved pattern still uses the old position");

                let mut edited = app.editor.scene.clone();
                let mut invalid = edited.clone();
                invalid.config.set("wall_loops", orca_config::Value::Int(i32::MAX)).unwrap();
                assert!(slice(&invalid, 0, "", None, |_, _| Ok(())).is_err());
                let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
                for (key, v) in [
                    ("initial_layer_speed", "22"),
                    ("wall_loops", "2"),
                    ("initial_layer_line_width", "120%"),
                    ("line_width", "0.65"),
                ] {
                    edited.config.set_deserialize(key, v, &mut context).unwrap();
                }
                let obj = &mut edited.model.objects[0];
                obj.config.set("outer_wall_speed", orca_config::Value::Floats(vec![75.])).unwrap();
                obj.volumes[0].config.set("outer_wall_speed", orca_config::Value::Floats(vec![65.])).unwrap();
                let mut reference = String::new();
                flate2::read::GzDecoder::new(std::fs::File::open(dir.join("edited.gcode.gz")).unwrap())
                    .read_to_string(&mut reference)
                    .unwrap();
                let actual = slice(&edited, 0, "", None, |_, _| Ok(())).unwrap().gcode;
                let (actual, reference) = (unstamped(actual), unstamped(reference));
                assert!(
                    actual == reference,
                    "edited pattern differs at byte {:?}",
                    actual.bytes().zip(reference.bytes()).position(|(a, b)| a != b)
                );
            }
            let upload = output.upload(0, true, None).unwrap();
            let mut package = zip::ZipArchive::new(upload).unwrap();
            let mut embedded = Vec::new();
            package.by_name("Metadata/plate_1.gcode").unwrap().read_to_end(&mut embedded).unwrap();
            assert_eq!(embedded, std::fs::read(output.path(0)).unwrap());
            assert!(
                !package
                    .file_names()
                    .map(|n| n.unwrap())
                    .any(|name| name.starts_with("3D/Objects/") || name.starts_with("Auxiliaries/"))
            );
            let mut info = String::new();
            package.by_name("Metadata/slice_info.config").unwrap().read_to_string(&mut info).unwrap();
            assert!(info.contains("<filament "), "{info}");
            app.preview.sliced(&output, &app.editor).unwrap();
            assert!(app.preview.active);
            app.editor.command("undo").unwrap();
            assert!(app.editor.scene.calibration.is_none());
        }
    }
}
