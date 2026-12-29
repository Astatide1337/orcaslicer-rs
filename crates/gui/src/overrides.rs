//! TabFilament::update_filament_overrides_page. A disabled value is inherited,
//! never copied into the filament until its override checkbox is selected.
use crate::{fields, rules::number};
use orca_config::{ConfigOption, DynamicConfig};

pub struct Override {
    pub checked: bool,
    pub reason: Option<&'static str>,
    pub inherited: Option<String>,
    ironing: bool,
}
impl Override {
    pub fn new(c: &DynamicConfig, key: &str, slot: usize) -> Option<Self> {
        let parent = key.strip_prefix("filament_")?;
        let opt = c.get(key)?;
        let ironing = parent.starts_with("ironing_");
        let length = c.get("filament_retraction_length");
        let retract = length.is_none_or(|v| v.is_nil_at(slot)) || number(c, "filament_retraction_length", slot) > 0.;
        let dependency = ironing
            || retract
            || matches!(parent, "retraction_length" | "retract_length_toolchange" | "retract_restart_extra_toolchange");
        let long = c.int("enable_long_retraction_when_cut") == Some(2);
        let reason = if !dependency {
            Some("Set the filament retraction length above zero, or use the printer's value, to edit this setting.")
        } else if parent == "long_retractions_when_cut" && !long {
            Some("The printer profile must allow filament overrides for long retraction when cutting.")
        } else if parent == "retraction_distances_when_cut"
            && (!long || number(c, "filament_long_retractions_when_cut", slot) != 1.)
        {
            Some(
                "Allow long retraction when cutting in the printer profile and enable it in the filament profile to use this setting.",
            )
        } else {
            None
        };
        let inherited =
            c.get(parent).and_then(|v| fields::text(v, if ironing { 0 } else { slot })).filter(|s| s != "nil");
        Some(Self { checked: dependency && !opt.is_nil_at(slot), reason, inherited, ironing })
    }
    pub fn toggle(&self, option: &ConfigOption, slot: usize, previous: Option<&str>) -> Result<ConfigOption, String> {
        if let Some(reason) = self.reason {
            return Err(reason.into());
        }
        if self.checked {
            let mut value = option.clone();
            if slot >= value.len().unwrap_or(0) {
                return Err("Missing filament value".into());
            }
            value.set_at_to_nil(slot);
            return Ok(value);
        }
        let initial = if self.ironing { self.inherited.as_deref() } else { previous.or(self.inherited.as_deref()) };
        fields::parse(option, slot, initial.ok_or("N/A")?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fields::{Change, Scope},
        scene::Editor,
        settings,
    };
    use orca_config::Value;
    use orca_presets::Kind;

    fn defaults() -> DynamicConfig {
        let mut c = DynamicConfig::full_print_config();
        for kind in [Kind::Machine, Kind::Process, Kind::Filament] {
            c.merge(&kind.defaults());
        }
        c
    }
    #[test]
    fn every_override_can_inherit_and_commit() -> Result<(), String> {
        let mut e = Editor::default();
        e.scene.config = defaults();
        e.scene.config.insert("enable_long_retraction_when_cut", Value::Int(2));
        for (_, _, key) in settings::fields("Filament").filter(|(page, _, _)| *page == "Setting Overrides") {
            let c = &mut e.scene.config;
            let mut value = c.get(key).ok_or(key)?.clone();
            value.set_at_to_nil(0);
            c.insert(key, value.clone());
            if key == "filament_retraction_distances_when_cut" {
                let k = "filament_long_retractions_when_cut";
                c.insert(k, fields::parse(c.get(k).unwrap(), 0, "1")?);
            }
            let state = Override::new(c, key, 0).unwrap();
            assert!(!state.checked, "{key}");
            let next = state.toggle(&value, 0, None).map_err(|err| format!("{key}: {err}"))?;
            assert_eq!(fields::text(&next, 0), state.inherited, "{key}");
            let mut change = Change {
                key,
                value: next,
                scope: Scope::Global,
                kind: Kind::Filament,
                index: 0,
                bambu: false,
                wrapping: false,
                answers: Default::default(),
                revision: e.revision,
            };
            change.commit(&mut e)?;
            let c = &e.scene.config;
            let state = Override::new(c, key, 0).unwrap();
            assert!(state.checked, "{key}");
            let off = state.toggle(c.get(key).unwrap(), 0, None)?;
            assert!(off.is_nil_at(0), "{key}");
            change.value = off;
            change.revision = e.revision;
            change.commit(&mut e)?;
            assert!(e.scene.config.get(key).unwrap().is_nil_at(0), "{key}");
            e.command("undo")?;
            assert!(!e.scene.config.get(key).unwrap().is_nil_at(0), "{key}");
            e.command("redo")?;
        }
        Ok(())
    }
    #[test]
    fn zero_length_does_not_erase_or_block_independent_values() {
        let mut c = defaults();
        c.insert("filament_retraction_length", Value::Floats(vec![0., 1.]));
        let key = "filament_retraction_speed";
        let mut speed = c.get(key).unwrap().clone();
        speed.resize(2, None).unwrap();
        speed.set_at_to_nil(1);
        c.insert(key, speed);
        let blocked = Override::new(&c, key, 0).unwrap();
        assert!(blocked.reason.is_some() && !blocked.checked);
        for key in ["filament_retract_length_toolchange", "filament_ironing_speed", "filament_retraction_length"] {
            assert!(Override::new(&c, key, 0).unwrap().reason.is_none());
        }
        let other = Override::new(&c, key, 1).unwrap();
        let next = other.toggle(c.get(key).unwrap(), 1, Some("37")).unwrap();
        assert_eq!(fields::text(&next, 1).unwrap(), "37");
        assert_eq!(fields::text(&next, 0), fields::text(c.get(key).unwrap(), 0));
    }
}
