//! The movement and extruder buttons of StatusPanel.cpp.
use super::*;
use orca_device::MachineStatus;

/// TEMP_THRESHOLD_ALLOW_E_CTRL
const MIN_EXTRUDE: f32 = 170.;

pub(super) enum Motion {
    Home,
    Move(&'static str, f64),
    Extrude {
        index: i32,
        length: i32,
    },
    /// The nozzle buttons and those of a failed change.
    SelectExtruder(i32),
    RetrySwitch,
    QuitSwitch,
}

#[derive(Default)]
pub(super) struct Panel {
    /// RecenterDialog
    recenter: bool,
    /// axis_ctrl_e_hint
    cold: bool,
    /// targ_nozzle_id_from_pc: the extruder in use when another was asked for.
    pub asked: Option<i32>,
}

impl Panel {
    /// `ready` is false while a print runs and cannot be resumed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        s: &MachineStatus,
        core_xy: bool,
        ready: bool,
    ) -> Option<Motion> {
        let mut out = None;
        let [x_home, y_home, z_home] = s.axis.at_home();
        if s.extruder_count() >= 2 {
            out = self.extruders(ui, cat, s);
        }
        ui.add_enabled_ui(ready, |ui| {
            ui.horizontal(|ui| {
                // The XY pad does not move an axis that was not homed.
                Grid::new("jog").show(ui, |ui| {
                    for row in [("Y", [10., 1.]), ("X", [-10., -1.]), ("Y", [-10., -1.]), ("X", [10., 1.])] {
                        let (axis, steps) = row;
                        for step in steps {
                            if ui.button(format!("{axis}{step:+}")).clicked() {
                                if if axis == "X" { x_home } else { y_home } {
                                    out = Some(Motion::Move(axis, step));
                                } else {
                                    self.recenter = true;
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
                if ui.button("🏠").on_hover_text(cat.tr("Go Home")).clicked() {
                    out = Some(Motion::Home);
                }
                // Z moves first and then asks to home, as upstream does.
                ui.vertical(|ui| {
                    ui.label(if core_xy { cat.tr("Bed") } else { cat.context("Axis", "Z") });
                    for (label, distance) in [("▲ 10", -10.), ("▲ 1", -1.), ("▼ 1", 1.), ("▼ 10", 10.)] {
                        if ui.button(label).clicked() {
                            out = Some(Motion::Move("Z", distance));
                            self.recenter |= !z_home;
                        }
                    }
                });
                ui.vertical(|ui| {
                    ui.label(cat.tr("Extruder"));
                    for (label, length) in [("▲ E", -10), ("▼ E", 10)] {
                        if ui.button(label).clicked() {
                            if s.nozzle[0] < MIN_EXTRUDE {
                                self.cold = true;
                            } else if s.readiness.new_reports {
                                out = Some(Motion::Extrude { index: s.current_extruder(), length });
                            } else {
                                out = Some(Motion::Move("E", f64::from(length)));
                            }
                        }
                    }
                });
            });
        });
        if self.recenter {
            Window::new(cat.tr("Confirm")).id("recenter".into()).collapsible(false).show(ui.ctx(), |ui| {
                ui.label(
                    cat.tr("Please home all axes (click %1%) to locate the toolhead's position. This prevents device moving beyond the printable boundary and causing equipment wear.")
                        .replace("%1%", "🏠"),
                );
                ui.horizontal(|ui| {
                    if ui.button(cat.tr("Go Home")).clicked() {
                        out = Some(Motion::Home);
                        self.recenter = false;
                    }
                    if ui.button(cat.tr("Close")).clicked() {
                        self.recenter = false;
                    }
                });
            });
        }
        if self.cold {
            Window::new(cat.tr("Warning")).id("cold".into()).collapsible(false).show(ui.ctx(), |ui| {
                ui.label(cat.tr("Please heat the nozzle to above 170℃ before loading or unloading filament."));
                if ui.button(cat.tr("OK")).clicked() {
                    self.cold = false;
                }
            });
        }
        out
    }
    /// The nozzle switch of `StatusPanel` and `ExtruderSwithingStatus`.
    fn extruders(&mut self, ui: &mut Ui, cat: &Language, s: &MachineStatus) -> Option<Motion> {
        let (current, state) = (s.current_extruder(), s.switch_state());
        if self.asked.is_some_and(|before| before != current || state == 3) {
            self.asked = None;
        }
        let paused = s.print_state == "PAUSE";
        let printing = matches!(s.print_state.as_str(), "RUNNING" | "PREPARE" | "SLICING");
        // AMS_STATUS_MAIN_FILAMENT_CHANGE
        let changing = s.job.get("ams_status").and_then(serde_json::Value::as_i64).is_some_and(|v| v >> 8 & 0xff == 1);
        let mut out = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!printing && !changing && self.asked.is_none(), |ui| {
                // The deputy nozzle is on the left, the main one on the right.
                for (id, side) in [(1, "Left"), (0, "Right")] {
                    if ui.selectable_label(current == id, cat.context("Nozzle position", side)).clicked()
                        && current != id
                    {
                        self.asked = Some(current);
                        out = Some(Motion::SelectExtruder(id));
                    }
                }
            });
            if state == 2 {
                ui.label(cat.tr("Switching..."));
            } else if state == 3 {
                ui.colored_label(ui.visuals().error_fg_color, cat.tr("Switching failed"));
                if !printing && !paused && ui.button(cat.context("Quit_Switching", "Quit")).clicked() {
                    out = Some(Motion::QuitSwitch);
                }
                if ui.button(cat.tr("Retry")).clicked() {
                    out = Some(Motion::RetrySwitch);
                }
            }
        });
        out
    }
}
