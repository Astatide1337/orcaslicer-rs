//! PrintOptionsDialog.cpp and SafetyOptionsDialog.cpp.
use super::dialogs::printing;
use super::*;
use orca_device::{MachineStatus, PrintOption, Sensitivity};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Options {
    pub print: bool,
    pub safety: bool,
    unavailable_until: f64,
    ai_level: Sensitivity,
    /// The option whose activation waits for an answer, and the value to send.
    confirm: Option<(PrintOption, u8)>,
}

/// The rows in the order of `create_settings_group`: name and explanation.
const ROWS: [(PrintOption, &str, &str); 18] = [
    (PrintOption::Ai, "Enable AI monitoring of printing", ""),
    (PrintOption::Spaghetti, "Spaghetti Detection", "Detect spaghetti failures (scattered lose filament)."),
    (PrintOption::Pileup, "Purge Chute Pile-Up Detection", "Monitor if the waste is piled up in the purge chute."),
    (
        PrintOption::Clumping,
        "Nozzle Clumping Detection",
        "Check if the nozzle is clumping by filaments or other foreign objects.",
    ),
    (
        PrintOption::AirPrinting,
        "Air Printing Detection",
        "Detects air printing caused by nozzle clogging or filament grinding.",
    ),
    (
        PrintOption::PlateMarker,
        "Enable detection of build plate position",
        "The localization tag of the build plate will be detected, and printing will be paused if the tag is not in \
         predefined range.",
    ),
    (PrintOption::FirstLayer, "First Layer Inspection", ""),
    (PrintOption::Recovery, "Auto-recover from step loss", ""),
    (
        PrintOption::Cache,
        "Store Sent Files on External Storage",
        "Save the printing files sent from the slicer and other apps on External Storage",
    ),
    (PrintOption::Sound, "Allow Prompt Sound", ""),
    (PrintOption::Tangle, "Filament Tangle Detection", ""),
    (
        PrintOption::Purify,
        "Purify Air at Print End",
        "Purifies the chamber air through internal circulation as each print finishes.",
    ),
    (PrintOption::PlateAlign, "Alignment Detection", "Pauses printing when build plate misalignment is detected."),
    (
        PrintOption::ForeignObject,
        "Foreign Object Detection",
        "Checks for any objects on the build plate at the start of a print to avoid collisions.",
    ),
    (
        PrintOption::Displacement,
        "Printed Part Displacement Detection",
        "Monitors the printed part during printing and alerts immediately if it shifts or collapses.",
    ),
    (PrintOption::SmartBlob, "Nozzle Clumping Detection", ""),
    (PrintOption::Door, "Open Door Detection", ""),
    (
        PrintOption::Snapshot,
        "Print Status Snapshot",
        "Automatically capture and upload print photos, showing defects during printing and the final result for \
         remote viewing.",
    ),
];

impl Options {
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn show(&mut self, ctx: &Context, cat: &Language, s: &MachineStatus, model: &Value) -> Option<Command> {
        let mut command = None;
        let mut open = self.print;
        Window::new(cat.tr("Print Options")).collapsible(false).default_width(420.).open(&mut open).show(ctx, |ui| {
            ScrollArea::vertical().max_height(500.).show(ui, |ui| {
                let mut heading = false;
                for (option, name, note) in ROWS {
                    if !s.print_options.visible(option, model) {
                        continue;
                    }
                    if option != PrintOption::Ai && option.has_sensitivity() && !std::mem::replace(&mut heading, true) {
                        ui.strong(cat.tr("AI Detections"));
                        ui.weak(cat.tr(
                            "Printer will send assistant message or pause printing if any of the following problem is \
                             detected.",
                        ));
                    }
                    let enabled = option != PrintOption::Purify || !printing(s);
                    ui.push_id(option as usize, |ui| {
                        ui.add_enabled_ui(enabled, |ui| self.row(ui, cat, s, (option, name, note), &mut command));
                    });
                    ui.add_space(6.);
                }
            });
        });
        self.print = open;
        if let Some(idle_heating) = s.print_options.safety(model) {
            let mut open = self.safety;
            Window::new(cat.tr("Safety Options")).collapsible(false).default_width(420.).open(&mut open).show(
                ctx,
                |ui| {
                    self.row(ui, cat, s, (PrintOption::Door, "Open Door Detection", ""), &mut command);
                    if idle_heating {
                        let note = "Stops heating automatically after 5 mins of idle to ensure safety.";
                        let available = s.print_options.value(PrintOption::IdleHeating) != 2;
                        ui.add_space(12.);
                        let row = ui.add_enabled_ui(available, |ui| {
                            self.row(
                                ui,
                                cat,
                                s,
                                (PrintOption::IdleHeating, "Idle Heating Protection", note),
                                &mut command,
                            );
                        });
                        if !available {
                            let now = ctx.input(|i| i.time);
                            let rect = row.response.rect;
                            if ui.interact(rect, ui.id().with("maintenance"), Sense::click()).clicked() {
                                self.unavailable_until = now + 3.;
                            }
                            if now < self.unavailable_until {
                                Area::new(Id::new("maintenance toast"))
                                    .order(Order::Tooltip)
                                    .fixed_pos(rect.left_bottom())
                                    .interactable(false)
                                    .show(ctx, |ui| {
                                        Frame::popup(ui.style()).fill(Color32::BLACK).show(ui, |ui| {
                                            ui.colored_label(
                                                Color32::WHITE,
                                                cat.tr("Unavailable while heating maintenance function is on."),
                                            );
                                        });
                                    });
                                ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                                    self.unavailable_until - now,
                                ));
                            }
                        }
                    }
                },
            );
            self.safety = open;
        }
        if !self.print {
            self.confirm = None;
        }
        self.ask(ctx, cat, &mut command);
        command
    }

    // PrintOptionsDialog starts with Low and only changes the selection
    // when the reported level matches an entry in the three-item list.
    fn ai_selection(&mut self, reported: Sensitivity) -> Sensitivity {
        if reported != Sensitivity::Never {
            self.ai_level = reported;
        }
        self.ai_level
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        (option, name, note): (PrintOption, &str, &str),
        command: &mut Option<Command>,
    ) {
        let options = &s.print_options;
        let old = options.value(option);
        let mut value = old;
        let (name, note) = match option {
            PrintOption::PlateMarker if options.detects_plate_type => (
                "Build Plate Detection",
                "Identifies the type and position of the build plate on the heatbed. Pausing printing if a mismatch is \
                 detected.",
            ),
            PrintOption::Purify if options.exhaust_fan => {
                (name, "Purifies the chamber air as the print finishes, based on the selected mode.")
            }
            _ => (name, note),
        };
        if option == PrintOption::SmartBlob {
            let mode = if old <= 2 { old } else { 2 };
            value = mode;
            ui.label(cat.tr(name));
            ui.weak(cat.tr(match mode {
                1 => "Detect whether the nozzle is wrapped by filament or other foreign matter.",
                0 => {
                    "After disabling, nozzle wrapping cannot be detected, which may lead to print failure or nozzle \
                     damage."
                }
                _ => {
                    "Automatically match the corresponding switch strategy for leak-prone filaments (disable blob \
                     detection) and regular filaments (enable blob detection)."
                }
            }));
            choose(ui, cat, &mut value, &[(2, "Auto"), (1, "On"), (0, "Off")], true);
            if value != mode {
                if value == 1 && old == 2 && printing(s) && s.prints_stringing_filament() {
                    self.confirm = Some((option, 1));
                } else {
                    *command = Some(Command::SetPrintOption(option, value, None));
                }
            }
            return;
        }
        let mut on = match option {
            PrintOption::Snapshot => old == 2,
            PrintOption::IdleHeating => old != 0 && old != 2,
            _ => old != 0,
        };
        if crate::controls::tick(ui, &mut on, cat.tr(name)).changed() {
            value = u8::from(on);
            if option == PrintOption::Snapshot && on {
                self.confirm = Some((option, 1));
                return;
            }
        }
        if !note.is_empty() {
            ui.weak(cat.tr(note));
        }
        let old_level = options
            .sensitivity(option)
            .map(|level| if option == PrintOption::Ai { self.ai_selection(level) } else { level });
        let mut level = old_level;
        if let Some(level) = level.as_mut() {
            ui.horizontal(|ui| {
                ui.weak(cat.tr("Pausing Sensitivity:"));
                ui.add_enabled_ui(on, |ui| {
                    let label = |level| match level {
                        Sensitivity::Low => cat.tr("Low"),
                        Sensitivity::Medium => cat.tr("Medium"),
                        Sensitivity::High => cat.tr("High"),
                        Sensitivity::Never => "",
                    };
                    ComboBox::from_id_salt("sensitivity").selected_text(label(*level)).show_ui(ui, |ui| {
                        for candidate in [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High] {
                            crate::controls::row_value(ui, level, candidate, label(candidate));
                        }
                    });
                });
            });
        }
        if option == PrintOption::Door {
            choose(ui, cat, &mut value, &[(1, "Notification"), (2, "Pause printing")], on);
        }
        if option == PrintOption::Purify && options.exhaust_fan {
            // Every value but the first stands for the exhaust.
            let mut mode = value.min(2);
            choose(ui, cat, &mut mode, &[(1, "Internal Circulation"), (2, "Exhaust")], on);
            if mode != value.min(2) {
                value = mode;
            }
        }
        let changed = if option == PrintOption::Snapshot { !on && old == 2 } else { value != old };
        if changed || level != old_level {
            *command = Some(Command::SetPrintOption(option, value, level));
        }
    }

    fn ask(&mut self, ctx: &Context, cat: &Language, command: &mut Option<Command>) {
        let Some((option, value)) = self.confirm else { return };
        let (title, text) = if option == PrintOption::Snapshot {
            (
                "Confirm Enable Print Status Snapshot",
                "When enabled, the printer will automatically capture photos of printed parts and upload them to the \
                 cloud. Would you like to enable this option?",
            )
        } else {
            (
                "Enable Nozzle Clumping Detection",
                "There is stringing-prone filament in the current print job. Enabling nozzle clumping detection now \
                 may degrade print quality. Are you sure you want to enable it?",
            )
        };
        let modal = Modal::new(Id::new("confirm print option")).show(ctx, |ui| {
            ui.set_max_width(400.);
            crate::controls::title(ui, cat.tr(title));
            ui.label(cat.tr(text));
            crate::controls::answers(ui, |ui| {
                if crate::controls::main(ui, true, cat.tr("Confirm")).clicked() {
                    *command = Some(Command::SetPrintOption(option, value, None));
                    self.confirm = None;
                }
                if crate::controls::other(ui, true, cat.tr("Cancel")).clicked() {
                    self.confirm = None;
                }
            });
        });
        if modal.should_close() {
            self.confirm = None;
        }
    }
}

fn choose(ui: &mut Ui, cat: &Language, value: &mut u8, choices: &[(u8, &str)], enabled: bool) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            for &(code, label) in choices {
                ui.selectable_value(value, code, cat.tr(label));
            }
        });
    });
}

#[test]
fn unlisted_level_preserves_the_ai_combo_selection() {
    let mut dialog = Options::default();
    assert_eq!(dialog.ai_selection(Sensitivity::Never), Sensitivity::Low);
    assert_eq!(dialog.ai_selection(Sensitivity::High), Sensitivity::High);
    assert_eq!(dialog.ai_selection(Sensitivity::Never), Sensitivity::High);
}
