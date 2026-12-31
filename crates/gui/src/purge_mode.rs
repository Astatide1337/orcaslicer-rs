//! The choice between full and short purging at filament changes: PurgeModeDialog.cpp.
use crate::controls::Modal;
use crate::{App, release_dialogs::confirmation_buttons};
use eframe::egui::*;
use orca_config::enums::PrimeVolumeMode as Mode;

const STANDARD: &str = "Perform full purging with speed and temperature transition for the best print quality.";
const FAST: &str = "Uses optimized purge temperature, multiplier and stronger extrusion for faster purging. May cause slight color mixing in some extreme cases.";
const SAVING: &str = "Reduces prime waste and prints faster. May cause slight color mixing or small surface defects.";

impl App {
    pub fn purge_mode_dialog(&mut self, ctx: &Context) {
        let Some(mut selected) = self.settings.profiles.purge_mode else { return };
        let fast = self.settings.bundle.as_ref().is_some_and(|b| b.purge_modes()[1]);
        let icons = ["shield", "leaf", "completed_2"].map(|name| self.icon(name));
        let short = if fast { (Mode::Fast, "Fast", FAST) } else { (Mode::Saving, "Prime Saving", SAVING) };
        let mut answer = None;
        let modal = Modal::new(Id::new("purge mode")).show(ctx, |ui| {
            ui.set_width(520.);
            crate::controls::title(ui, self.tr("Purge Mode Settings"));
            ui.add_space(8.);
            ui.columns(2, |columns| {
                for (i, (mode, label, detail)) in [(Mode::Default, "Standard", STANDARD), short].into_iter().enumerate()
                {
                    let ui = &mut columns[i];
                    let name = if i == 0 { self.cat.context("Mode", label).to_owned() } else { self.tr(label) };
                    let on = (selected == Mode::Default) == (mode == Mode::Default);
                    let teal = Color32::from_rgb(0, 0x96, 0x88);
                    let mut frame = Frame::group(ui.style()).corner_radius(8.).inner_margin(12.);
                    if on {
                        frame = frame.fill(teal.gamma_multiply(0.12)).stroke(Stroke::new(1., teal));
                    }
                    let card = frame.show(ui, |ui| {
                        ui.set_min_size(vec2(ui.available_width(), 130.));
                        ui.horizontal(|ui| {
                            icons[i].clone().map(|icon| ui.add(icon));
                            if on {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    icons[2].clone().map(|icon| ui.add(icon))
                                });
                            }
                        });
                        ui.add_space(8.);
                        ui.add(Label::new(RichText::new(name).strong()).selectable(false));
                        ui.add(Label::new(RichText::new(self.tr(detail)).weak()).selectable(false).wrap());
                    });
                    if card.response.interact(Sense::click()).clicked() {
                        selected = mode;
                    }
                }
            });
            ui.add_space(8.);
            answer = confirmation_buttons(ui, &self.tr("Confirm"), &self.tr("Cancel"));
        });
        self.settings.profiles.purge_mode = Some(selected);
        if answer.is_none() && !modal.should_close() {
            return;
        }
        self.settings.profiles.purge_mode = None;
        if answer == Some(true)
            && let Some(b) = &mut self.settings.bundle
        {
            b.set_purge_mode(selected);
            if let Err(e) = self.refresh_profiles() {
                self.message = e.to_string();
            }
        }
    }
}

#[test]
fn a_mode_needs_its_printer() {
    let mut b = orca_presets::PresetBundle::default();
    let printer = |saving: bool, fast: bool| {
        let mut context = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        let json = format!(
            r#"{{"name":"A","version":"1.0.0","extruder_max_nozzle_count":["{}","nil"],"support_fast_purge_mode":"{}"}}"#,
            if saving { 6 } else { 1 },
            u8::from(fast)
        );
        let printers = orca_presets::PresetCollection::default();
        printers.parse_user(orca_presets::Kind::Machine, json.as_bytes(), &mut context).ok()
    };
    // Tab.cpp:6546
    for (saving, fast, kept) in
        [(false, false, [0, 0, 0]), (true, false, [0, 1, 0]), (false, true, [0, 0, 2]), (true, true, [0, 1, 2])]
    {
        b.printers.edited = printer(saving, fast);
        assert_eq!(b.purge_modes(), [saving, fast]);
        for (mode, kept) in (0..).zip(kept) {
            b.set_purge_mode([Mode::Default, Mode::Saving, Mode::Fast][mode as usize]);
            assert_eq!(b.limit_purge_mode(), mode != kept);
            assert_eq!(
                b.project_config.get("prime_volume_mode").unwrap().serialize().unwrap(),
                ["Default", "Saving", "Fast"][kept as usize]
            );
            assert_eq!(b.project_config.enumeration::<Mode>("prime_volume_mode").map(|m| m as i32), Some(kept));
        }
    }
}
