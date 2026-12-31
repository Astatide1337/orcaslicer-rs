//! The choice between full and short purging at filament changes: PurgeModeDialog.cpp.
use crate::controls::Modal;
use crate::look::{self, Look};
use crate::{App, release_dialogs::confirmation_buttons};
use eframe::egui::text::LayoutJob;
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
        let modal = Modal::new(Id::new("purge mode")).margin(0).show(ctx, |ui| {
            ui.set_width(515.);
            ui.spacing_mut().item_spacing.y = 0.;
            crate::controls::title(ui, self.tr("Purge Mode Settings"));
            let (row, _) = ui.allocate_exact_size(vec2(515., 191.), Sense::hover());
            for (i, (mode, label, detail)) in [(Mode::Default, "Standard", STANDARD), short].into_iter().enumerate() {
                let name = if i == 0 { self.cat.context("Mode", label).to_owned() } else { self.tr(label) };
                let on = (selected == Mode::Default) == (mode == Mode::Default);
                let at = row.min + vec2(if i == 0 { 21. } else { 268. }, 21.);
                let rect = Rect::from_min_size(at, vec2(222., 149.));
                let icon = icons[i].clone();
                let check = icons[2].clone().filter(|_| on);
                if card(ui, rect, on, (&name, &self.tr(detail)), [icon, check]) {
                    selected = mode;
                }
            }
            Frame::new().inner_margin(Margin { left: 10, right: 10, top: 0, bottom: 10 }).show(ui, |ui| {
                ui.set_width(495.);
                crate::controls::keep_margin(ui);
                answer = confirmation_buttons(ui, &self.tr("Confirm"), &self.tr("Cancel"));
            });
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

/// `PurgeModeBtnPanel`: the icon and the tick of the chosen one over the name and the explanation.
fn card(ui: &mut Ui, rect: Rect, on: bool, (name, detail): (&str, &str), icons: [Option<Image<'_>>; 2]) -> bool {
    let look = Look::of(ui);
    let r = ui.interact(rect, ui.id().with(name), Sense::click());
    r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, on, name));
    let fill = if on { look.pick(0xE5F0EE, 0x3D4E4A) } else { look.panel };
    let edge = if on || r.hovered() { look::TEAL } else { look.line };
    ui.painter().rect(rect, 8., fill, Stroke::new(1., edge), StrokeKind::Inside);
    for (icon, x) in icons.into_iter().zip([12., rect.width() - 32.]) {
        if let Some(icon) = icon {
            icon.paint_at(ui, Rect::from_min_size(rect.min + vec2(x, 13.), Vec2::splat(20.)));
        }
    }
    let at = rect.min + vec2(11., 52.);
    ui.painter().text(at, Align2::LEFT_CENTER, name, look::bold(ui, look::TEXT), look.text);
    let font = FontId::proportional(look::TEXT * 12. / 14.);
    let mut words = LayoutJob::simple(detail.to_owned(), font, look.pick(0x6B6B6B, 0x818183), 200.);
    words.sections[0].format.line_height = Some(15.);
    let words = ui.painter().layout_job(words);
    ui.painter().galley(rect.min + vec2(11., 67.), words, look.soft);
    r.clicked()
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
