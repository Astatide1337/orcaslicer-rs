//! GUI_App.cpp keeps the last ordinary mode when developer mode is enabled.
use crate::desktop::Desktop;
use eframe::egui::Color32;
use orca_config::defs::Mode;

fn saved(value: &str) -> Mode {
    match value {
        "expert" => Mode::Expert,
        "advanced" | "develop" => Mode::Advanced,
        _ => Mode::Simple,
    }
}
pub(super) fn name(mode: Mode) -> &'static str {
    match mode {
        Mode::Simple => "simple",
        Mode::Advanced => "advanced",
        Mode::Expert => "expert",
        Mode::Develop => "develop",
    }
}

/// What the switch above the settings says about its position.
pub(super) fn hint(mode: Mode) -> &'static str {
    match mode {
        Mode::Simple => "Simple settings",
        Mode::Advanced => "Advanced settings",
        Mode::Expert | Mode::Develop => "Expert settings",
    }
}

impl Desktop {
    pub(super) fn effective_mode(&self) -> Mode {
        if self.flag("developer_mode") { Mode::Develop } else { saved(self.text("user_mode")) }
    }

    pub(super) fn select_mode(&mut self, mode: Mode) {
        if mode != Mode::Develop {
            self.config.settings["app"]["user_mode"] = name(mode).into();
        }
        self.config.settings["app"]["developer_mode"] = (mode == Mode::Develop).into();
        self.dirty = true;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Labels {
    system: Color32,
    modified: Color32,
    normal: Color32,
}
impl Labels {
    pub fn new(d: &Desktop, dark: bool) -> Self {
        let colour = |key, fallback| Color32::from_hex(d.text(key)).unwrap_or(fallback);
        Self {
            system: colour(
                "label_clr_sys",
                if dark { Color32::from_rgb(178, 179, 181) } else { Color32::from_rgb(54, 54, 54) },
            ),
            modified: colour("label_clr_modified", Color32::from_rgb(241, 117, 78)),
            normal: if dark { Color32::from_gray(250) } else { Color32::from_gray(54) },
        }
    }
    pub fn modified(self) -> Color32 {
        self.modified
    }
    pub fn field(self, system: bool, changed: bool) -> Color32 {
        if system {
            self.system
        } else if changed {
            self.modified
        } else {
            self.normal
        }
    }
}

#[test]
fn ordinary_mode_survives_developer_override_and_restart() -> orca_presets::Result<()> {
    let dir = tempfile::tempdir()?;
    {
        let mut d = Desktop::default();
        assert!(d.start(dir.path(), &[])?);
        assert_eq!(d.effective_mode(), Mode::Simple);
        d.select_mode(Mode::Expert);
        d.select_mode(Mode::Develop);
        d.save()?;
    }
    let mut d = Desktop::default();
    assert!(d.start(dir.path(), &[])?);
    assert_eq!(d.effective_mode(), Mode::Develop);
    assert_eq!(d.text("user_mode"), "expert");
    d.config.settings["app"]["developer_mode"] = false.into();
    assert_eq!(d.effective_mode(), Mode::Expert);
    d.config.settings["app"]["user_mode"] = "develop".into();
    assert_eq!(d.effective_mode(), Mode::Advanced);
    d.select_mode(Mode::Develop);
    d.select_mode(Mode::Simple);
    assert!(!d.flag("developer_mode"));
    assert_eq!(d.text("user_mode"), "simple");
    Ok(())
}

#[test]
fn saved_colours_override_only_their_own_label_state() {
    let mut d = Desktop::default();
    d.config.settings["app"]["label_clr_sys"] = "#112233".into();
    d.config.settings["app"]["label_clr_modified"] = "#abcdef".into();
    let labels = Labels::new(&d, true);
    assert_eq!(labels.field(true, true), Color32::from_rgb(17, 34, 51));
    assert_eq!(labels.field(false, true), Color32::from_rgb(171, 205, 239));
    assert_eq!(labels.field(false, false), Color32::from_gray(250));
}
