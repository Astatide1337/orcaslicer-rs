//! MainFrame.cpp, calib_dlg.cpp and Plater.cpp calibration project setup.
mod form;
mod vfa;
use super::*;
use crate::look;
use orca_calibration::{
    Mode::{self, *},
    Params, Project,
    dialog::{self, Adjustment},
    flow::{self, Pass, Pattern},
};
use orca_config::DynamicConfig;
use orca_slicer::print::{Print, grouping::AmsSlots};

#[derive(Clone)]
struct Notice {
    text: String,
    question: bool,
}

// MainFrame::run_calibration retains one dialog per menu entry except
// cornering and the two input-shaping tests. Device wizards are independent.
#[derive(Default)]
pub(super) struct Forms(Vec<Dialog>, Option<Dialog>);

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
        d.opened = true;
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
        self.1 = Some(d.clone());
        if d.cached {
            d.confirm = None;
            d.error.clear();
            self.0.push(d);
        }
    }
}

#[derive(Clone)]
pub(super) struct Dialog {
    /// Just opened: the first field takes the keyboard.
    opened: bool,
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
            opened: true,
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
            Some(VolumetricSpeed) => "Max volumetric speed test",
            Some(Vfa) => "VFA test",
            Some(Retraction) => "Retraction",
            Some(Cornering) => "Cornering test",
            Some(Frequency) => "Input shaping Frequency test",
            Some(Damping) => "Input shaping Damp test",
        }
    }
    fn wiki(&self) -> &'static str {
        match self.mode {
            None => "https://www.orcaslicer.com/wiki/flow_ratio_calib",
            Some(PressureTower | PressureLine | PressurePattern) => {
                "https://www.orcaslicer.com/wiki/pressure_advance_calib"
            }
            Some(Temperature) => "https://www.orcaslicer.com/wiki/temp_calib",
            Some(VolumetricSpeed) => "https://www.orcaslicer.com/wiki/volumetric_speed_calib",
            Some(Vfa) => "https://www.orcaslicer.com/wiki/vfa_calib",
            Some(Retraction) => "https://www.orcaslicer.com/wiki/retraction_calib",
            Some(Cornering) => "https://www.orcaslicer.com/wiki/cornering_calib",
            Some(Frequency | Damping) => "https://www.orcaslicer.com/wiki/input_shaping_calib",
        }
    }
    fn flow(&mut self, ui: &mut Ui, cat: &Language, icons: &[Option<Image<'_>>; 2]) {
        let passes = [Pass::Coarse, Pass::Fine, Pass::Yolo, Pass::Perfectionist];
        let names = ["Pass 1 (Coarse)", "Pass 2 (Fine)", "YOLO (Recommended)", "YOLO (Perfectionist)"];
        let kind = std::mem::discriminant(&self.pass);
        let mut at = passes.iter().position(|p| std::mem::discriminant(p) == kind).unwrap_or_default();
        form::group(ui, cat.tr("Calibration Test Type"), |ui| {
            if form::radios(ui, "pass", 1, &names.map(|n| cat.tr(n)), &mut at) {
                self.pass = passes[at];
            }
        });
        form::group(ui, cat.tr("Settings"), |ui| {
            let label = cat.tr("Top Surface Pattern");
            let column = form::column(ui, std::slice::from_ref(&label));
            form::row(ui, column, label, |ui| {
                let name = match self.pattern {
                    Pattern::Monotonic => "Monotonic",
                    _ => "Archimedean Chords",
                };
                const PATTERNS: [(Pattern, &str); 2] =
                    [(Pattern::ArchimedeanChords, "Archimedean Chords"), (Pattern::Monotonic, "Monotonic")];
                let now = usize::from(matches!(self.pattern, Pattern::Monotonic));
                let box_ = look::choice(ui, vec2(120., 27.), 0, "", None);
                let at = look::choice_text(ui, &box_, cat.tr(name), icons[now].is_some());
                if let Some(picture) = &icons[now] {
                    picture.paint_at(ui, at);
                }
                crate::controls::list(&box_, |ui| {
                    for (i, (pattern, name)) in PATTERNS.into_iter().enumerate() {
                        let icon = icons[i].clone();
                        if crate::controls::picture_row(ui, i == now, cat.tr(name), icon).clicked() {
                            self.pattern = pattern;
                        }
                    }
                });
            });
        });
    }
    fn pa(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language) {
        let old = (self.mode, self.bowden);
        form::group(ui, cat.tr("Extruder type"), |ui| {
            let mut at = usize::from(self.bowden);
            form::radios(ui, "extruder", 2, &["DDE", "Bowden"].map(|n| cat.tr(n)), &mut at);
            self.bowden = at == 1;
        });
        form::group(ui, cat.tr("Method"), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.;
                crate::controls::radio_value(ui, &mut self.mode, Some(PressureTower), cat.tr("PA Tower"));
                ui.add_enabled_ui(c.bool("belt_printer") != Some(true), |ui| {
                    for (method, label) in [(PressureLine, "PA Line"), (PressurePattern, "PA Pattern")] {
                        crate::controls::radio_value(ui, &mut self.mode, Some(method), cat.tr(label)).tip_disabled(
                            cat.tr("Not enabled yet on belt printers — use the PA Tower method instead."),
                        );
                    }
                });
            });
        });
        if old != (self.mode, self.bowden) {
            self.p = self.mode.unwrap().defaults(c, self.bowden);
        }
        form::group(ui, cat.tr("Settings"), |ui| {
            let labels = ["Start PA: ", "End PA: ", "PA step: ", "Print numbers", "Accelerations: ", "Speeds: "]
                .map(|l| cat.tr(l));
            let column = form::column(ui, &labels);
            let p = &mut self.p;
            for (label, value) in labels.iter().zip([&mut p.start, &mut p.end, &mut p.step]) {
                form::row(ui, column, label, |ui| form::number(ui, value, ""));
            }
            ui.add_enabled_ui(self.mode == Some(PressureLine), |ui| {
                form::row(ui, column, labels[3], |ui| crate::controls::tick(ui, &mut p.print_numbers, ""));
            });
            ui.add_enabled_ui(self.mode == Some(PressurePattern), |ui| {
                for (label, value, tip) in [
                    (&labels[4], &mut self.accelerations, "Comma-separated list of printing accelerations"),
                    (&labels[5], &mut self.speeds, "Comma-separated list of printing speeds"),
                ] {
                    form::row(ui, column, label, |ui| {
                        if form::text(ui, value, "").tip(cat.tr(tip)).changed() {
                            value.retain(|c| c.is_ascii_digit() || c == ',');
                        }
                    });
                }
            });
        });
    }
    fn fields(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language, icons: &[Option<Image<'_>>; 2]) {
        let Some(mode) = self.mode else {
            return self.flow(ui, cat, icons);
        };
        match mode {
            PressureTower | PressureLine | PressurePattern => self.pa(ui, c, cat),
            Temperature => self.temperature(ui, c, cat),
            Retraction => {
                let labels = ["Start retraction length: ", "End retraction length: "];
                range(ui, cat, &mut self.p, labels, "mm", |_, _| {});
            }
            VolumetricSpeed => {
                let labels = ["Start volumetric speed: ", "End volumetric speed: "];
                range(ui, cat, &mut self.p, labels, "mm³/s", |_, _| {});
            }
            Vfa => {
                let auto = &mut self.auto;
                range(ui, cat, &mut self.p, ["Start speed: ", "End speed: "], "mm/s", |ui, p| {
                    scale_checkbox(ui, cat, p);
                    crate::controls::tick(ui, auto, cat.tr("Auto-adjust to max volumetric speed"))
                        .tip(cat.tr(concat!(
                        "If the end speed would exceed the filament's maximum volumetric speed, automatically lower ",
                        "the layer height so the target speed can still be reached."
                    )));
                });
            }
            Cornering => self.cornering(ui, c, cat),
            Frequency | Damping => self.shaping(ui, c, cat, mode),
        }
    }
    fn temperature(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language) {
        let p = &mut self.p;
        form::group(ui, cat.tr("Filament type"), |ui| {
            let names: Vec<_> = dialog::TEMPERATURE_RANGES.iter().map(|r| cat.tr(r.0)).collect();
            if form::radios(ui, "material", 2, &names, &mut self.material) {
                let (_, start, end) = dialog::TEMPERATURE_RANGES[self.material];
                p.start = start.into();
                p.end = end.into();
            }
        });
        if c.bool("belt_printer") == Some(true) {
            form::group(ui, cat.tr("Test model"), |ui| {
                let names = ["Standard", "Overhang"].map(|n| cat.context("Test model", n));
                form::radios(ui, "model", 1, &names, &mut p.test_model);
            });
        }
        form::group(ui, cat.tr("Settings"), |ui| {
            let unit = cat.tr("℃");
            let labels = ["Start temp: ", "End temp: ", "Temp step: "].map(|l| cat.tr(l));
            let column = form::column(ui, &labels);
            for (label, value) in labels.iter().zip([&mut p.start, &mut p.end]) {
                if form::row(ui, column, label, |ui| form::number(ui, value, unit)).lost_focus() {
                    let (n, message) = dialog::temperature_field(*value as u32);
                    *value = n.into();
                    if message.is_some() {
                        self.error = cat.tr("Supported range: 170%s - 500%s").replace("%s", unit);
                    }
                }
            }
            ui.add_enabled_ui(false, |ui| {
                form::row(ui, column, labels[2], |ui| form::text(ui, &mut "5".to_owned(), unit));
            });
            scale_checkbox(ui, cat, p);
        });
    }
    fn cornering(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language) {
        use orca_config::enums::GCodeFlavor;
        let p = &mut self.p;
        form::group(ui, cat.tr("Test model"), |ui| {
            let names = ["Ringing Tower", "Fast Tower", "SCV-V2"].map(|n| cat.tr(n));
            form::radios(ui, "model", 1, &names, &mut p.test_model);
        });
        form::group(ui, cat.tr("Cornering settings"), |ui| {
            let unit = if dialog::cornering_limits(c).0 < 1. { "mm" } else { "mm/s" };
            let labels = ["Start: ", "End: "].map(|l| cat.tr(l));
            let column = form::column(ui, &labels);
            for (label, value) in labels.iter().zip([&mut p.start, &mut p.end]) {
                form::row(ui, column, label, |ui| form::fraction(ui, value, unit));
            }
            note(ui, cat.tr("Note: Lower values = sharper corners but slower speeds."));
            let second = match c.enumeration::<GCodeFlavor>("gcode_flavor") {
                Some(GCodeFlavor::MarlinFirmware) if dialog::cornering_limits(c).0 < 1. => {
                    "Marlin 2 Junction Deviation detected:
To test Classic Jerk, set 'Maximum Junction Deviation' in Motion ability to 0."
                }
                Some(GCodeFlavor::MarlinFirmware) => {
                    "Marlin 2 Classic Jerk detected:
To test Junction Deviation, set 'Maximum Junction Deviation' in Motion ability to a value > 0."
                }
                Some(GCodeFlavor::RepRapFirmware) => {
                    "RepRap detected: Jerk in mm/s.
OrcaSlicer will convert the values to mm/min when necessary."
                }
                _ => return,
            };
            note(ui, cat.tr(second));
        });
    }
    fn shaping(&mut self, ui: &mut Ui, c: &DynamicConfig, cat: &Language, mode: Mode) {
        use orca_config::enums::GCodeFlavor;
        let p = &mut self.p;
        let flavor = c.enumeration::<GCodeFlavor>("gcode_flavor");
        let shared = flavor == Some(GCodeFlavor::RepRapFirmware);
        form::group(ui, cat.tr("Test model"), |ui| {
            let names = ["Ringing Tower", "Fast Tower"].map(|n| cat.tr(n));
            form::radios(ui, "model", 1, &names, &mut p.test_model);
        });
        form::group(ui, cat.tr("Input shaper type"), |ui| {
            let types: Vec<_> = dialog::shapers(c).iter().map(|&t| t.to_owned()).collect();
            let mut at = types.iter().position(|t| *t == p.shaper_type).unwrap_or_default();
            form::radios(ui, "shaper", 3, &types, &mut at);
            if let Some(kind) = types.get(at) {
                p.shaper_type.clone_from(kind);
            }
            note(
                ui,
                cat.tr(match flavor {
                    Some(GCodeFlavor::MarlinFirmware | GCodeFlavor::MarlinLegacy) => {
                        "Marlin version => 2.1.2
Fixed-Time motion not yet implemented."
                    }
                    Some(GCodeFlavor::Klipper) => "Klipper version => 0.9.0",
                    Some(GCodeFlavor::RepRapFirmware) => {
                        "RepRapFirmware version => 3.4.0
Check your firmware documentation for supported shaper types."
                    }
                    _ if mode == Frequency => {
                        "Please ensure the selected type is compatible with your firmware version."
                    }
                    _ => "Check firmware compatibility.",
                }),
            );
        });
        form::group(ui, cat.tr("Frequency settings"), |ui| {
            if mode == Frequency {
                let x = if shared { "Frequency (Start / End): " } else { "X Start / End: " };
                let labels = [x, "Y Start / End: ", "Damp: "].map(|l| cat.tr(l));
                let column = form::column(ui, &labels);
                let axes = [&mut p.frequency_x, &mut p.frequency_y];
                for (label, values) in labels.iter().zip(axes).take(if shared { 1 } else { 2 }) {
                    form::row(ui, column, label, |ui| {
                        for value in values {
                            form::number(ui, value, "Hz");
                        }
                    });
                }
                form::row(ui, column, labels[2], |ui| form::fraction(ui, &mut p.start, ""));
            } else {
                let x = if shared { "Frequency: " } else { "Frequency X / Y: " };
                let labels = [x, "Damp (Start / End): "].map(|l| cat.tr(l));
                let column = form::column(ui, &labels);
                form::row(ui, column, labels[0], |ui| {
                    form::number(ui, &mut p.frequency_x[0], "Hz");
                    if !shared {
                        form::number(ui, &mut p.frequency_y[0], "Hz");
                    }
                });
                form::row(ui, column, labels[1], |ui| {
                    form::fraction(ui, &mut p.start, "");
                    form::fraction(ui, &mut p.end, "");
                });
            }
            note(
                ui,
                cat.tr(if mode == Frequency {
                    "Recommended: Set Damp to 0.\nThis will use the printer's default or saved value."
                } else {
                    "Note: Use previously calculated frequencies."
                }),
            );
        });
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
    crate::controls::tick(ui, &mut p.nozzle_based_resize, cat.tr("Auto-scale for nozzle")).tip(cat.tr(concat!(
        "This model is designed around a 0.4 mm nozzle with a 0.2 mm layer height.\n",
        "When the scaling option is enabled (recommended), it dynamically resizes to match your current nozzle diameter",
        " and an appropriate layer height, making the test both accurate and easy to read.\n",
        "Turn scaling off only if you wish to print the reference model exactly as-is."
    )));
}

/// The "Settings" group of a test over a range: start, end and step, then what `more` adds.
fn range(
    ui: &mut Ui,
    cat: &Language,
    p: &mut Params,
    labels: [&str; 2],
    unit: &str,
    more: impl FnOnce(&mut Ui, &mut Params),
) {
    form::group(ui, cat.tr("Settings"), |ui| {
        let step = format!("{}: ", cat.context("Increment", "Step"));
        let labels = [cat.tr(labels[0]), cat.tr(labels[1]), &step];
        let column = form::column(ui, &labels);
        for (label, value) in labels.iter().zip([&mut p.start, &mut p.end, &mut p.step]) {
            form::row(ui, column, label, |ui| form::number(ui, value, unit));
        }
        more(ui, p);
    });
}
fn note(ui: &mut Ui, text: &str) {
    ui.add(eframe::egui::Label::new(text).wrap());
    ui.add_space(6.);
}
impl App {
    pub fn calibration_menu(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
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
    }
    /// Makes the calibration that was asked for last once more, with the present settings.
    pub(crate) fn repeat_calibration(&mut self, project: &mut Project) -> Result<(), String> {
        let Some(mut d) = self.calibration_forms.1.take() else { return Ok(()) };
        if let Some(again) = d.project(self, true)? {
            *project = again;
        }
        Ok(())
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
        self.fit = Some(camera::Fit::Bed);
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
        let mut submit = false;
        let mut cancel = false;
        let accepted = d.confirm.is_some();
        let blocked = accepted || !d.error.is_empty();
        let icon = self.icon("toolbar_wiki:white");
        let hint = self.tr("Wiki Guide");
        let wiki = (d.wiki(), hint.as_str());
        let title = self.tr(d.title());
        let patterns = ["param_archimedeanchords", "param_monotonic"].map(|name| self.icon(name));
        if std::mem::take(&mut d.opened) {
            form::focus_first(ctx);
        }
        let closed = form::show(ctx, &title, |ui| {
            ui.add_enabled_ui(!blocked, |ui| {
                d.fields(ui, &self.editor.scene.config, &self.cat, &patterns);
                submit = form::footer(ui, wiki, icon, (self.job.is_none(), &self.tr("OK")));
            });
        });
        let open = blocked || !closed;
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
            if warning.inner || warning.should_close() {
                d.error.clear();
            }
        } else if let Some(notice) = &d.confirm {
            let modal = Modal::new(Id::new("Calibration notice")).show(ctx, |ui| {
                ui.set_width(430.);
                crate::controls::title(ui, self.tr(d.title()));
                ui.label(&notice.text);
                crate::controls::answers(ui, |ui| {
                    let label = if notice.question { "Yes" } else { "OK" };
                    let accept = crate::controls::main(ui, self.job.is_none(), self.tr(label));
                    submit = accept.clicked();
                    if notice.question {
                        let no = crate::controls::other(ui, true, self.tr("No"));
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
            if modal.should_close() {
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
    pub seams: f32,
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
    let seams = result.result.seam_gap + result.result.seam_scarf;
    let sliced = orca_export::sliced::describe(&config, &print, &plate, part, result, Default::default());
    let pattern = matches!(s.calibration, Some((PressurePattern, _))).then(|| print.model.custom_gcode.clone());
    Ok(Slice { sliced, config, filename, gcode, seams, warnings, pattern, postprocess })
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
    fn the_first_field_takes_the_keyboard_when_a_test_opens() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        app.calibration = Some(Dialog::new(Some(Temperature), &app.editor.scene.config));
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(Default::default(), |ctx| app.calibration_dialog(ctx));
        }
        assert!(ctx.memory(|m| m.focused()).is_some());
        assert!(!app.calibration.unwrap().opened);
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
            let key = Key::Escape;
            let events =
                vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.calibration_dialog(ctx));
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
            let options = job::Options { filename_base: case.into(), ..Default::default() };
            let job =
                job::Job::with_options(app.editor.scene.clone(), app.editor.revision, PathBuf::new(), false, options);
            assert!(matches!(job.events.recv().unwrap(), job::Event::Slicing));
            let mut stages = vec![];
            let result = loop {
                match job.events.recv().unwrap() {
                    job::Event::Progress(1, percent, text) => stages.push((percent, text)),
                    job::Event::Done(result) => break *result,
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
