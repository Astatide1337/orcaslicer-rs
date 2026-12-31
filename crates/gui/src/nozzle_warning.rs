//! `PartPlate::check_compatible_of_nozzle_and_filament`: filaments that the nozzle should not print.
//! The original says so only in the window; its command line has no such check.
use super::*;
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};

/// `get_nozzle_volume_type_string`
const VOLUME_TYPES: [&str; 6] =
    ["Standard", "High Flow", "Hybrid", "TPU High Flow", "E3D High Flow", "Extra High Flow"];

/// The text of the warning. `table` is resources/info/nozzle_incompatibles.json.
fn message(table: &Json, diameter: f64, volumes: &[i32], presets: &[String], cat: &Language) -> Option<String> {
    let diameter = format!("{:.1}", diameter as f32);
    let aliases: BTreeSet<&str> =
        presets.iter().map(|name| name.split('@').next().unwrap_or_default().trim_matches(' ')).collect();
    let found: BTreeMap<i32, Vec<&str>> = volumes
        .iter()
        .filter_map(|&volume| {
            let kind = VOLUME_TYPES.get(usize::try_from(volume).ok()?)?;
            let listed = table["incompatible_nozzles"][*kind][&diameter].as_array()?;
            let chosen: Vec<&str> =
                aliases.iter().copied().filter(|alias| listed.iter().any(|v| v.as_str() == Some(alias))).collect();
            (!chosen.is_empty()).then_some((volume, chosen))
        })
        .collect();
    let nozzle = |volume: i32| {
        cat.tr("%1%mm %2% nozzle").replace("%1%", &diameter).replace("%2%", cat.tr(VOLUME_TYPES[volume as usize]))
    };
    let fill = |template: &str, volume, names: &[&str]| {
        template.replace("%1%", &nozzle(volume)).replace("%2%", &names.join(","))
    };
    match found.len() {
        0 => None,
        1 => found.iter().next().map(|(&volume, names)| {
            let template = cat.plural(
                "It is not recommended to print the following filament with %1%: %2%\n",
                "It is not recommended to print the following filaments with %1%: %2%\n",
                names.len() as u32,
            );
            fill(template, volume, names)
        }),
        _ => Some(found.iter().fold(
            cat.tr("It is not recommended to use the following nozzle and filament combinations:\n").to_owned(),
            |text, (&volume, names)| text + &fill(cat.tr("%1% with %2%\n"), volume, names),
        )),
    }
}

impl App {
    /// `GLCanvas3D::reload_scene` shows the warning while the canvas holds a model.
    pub(super) fn nozzle_notice(&mut self) {
        let table = self.nozzle_table.get_or_insert_with(|| {
            let bytes = std::fs::read(self.root.join("info/nozzle_incompatibles.json")).unwrap_or_default();
            serde_json::from_slice(&bytes).unwrap_or_default()
        });
        let scene = &self.editor.scene;
        let presets = match &self.settings.bundle {
            Some(b) if !b.filament_names.is_empty() => &b.filament_names[..],
            _ => scene.config.strings("filament_settings_id").unwrap_or_default(),
        };
        let text = (!scene.model.objects.is_empty())
            .then(|| {
                let diameter = *scene.config.floats("nozzle_diameter")?.first()?;
                let volumes = match scene.config.get("nozzle_volume_type").map(|o| &o.value) {
                    Some(orca_config::Value::Enums(v)) => &v[..],
                    _ => &[0],
                };
                message(table, diameter, volumes, presets, &self.cat)
            })
            .flatten();
        self.notices.standing(self.editor.revision, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_of_listed_filaments_in_the_words_of_the_original() {
        let table = serde_json::json!({"incompatible_nozzles": {
            "Standard": {"0.2": ["Bambu PLA Marble", "Bambu PLA Wood"], "0.4": []},
            "High Flow": {"0.2": ["Bambu PLA-CF"]},
        }});
        let cat = Language::load(Path::new("."), "en").unwrap();
        let presets = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let two = presets(&["Bambu PLA Wood @BBL X1C 0.2 nozzle", "Bambu PLA Marble @BBL X1C", "Bambu PLA-CF"]);
        assert_eq!(
            message(&table, 0.2, &[0, 0], &two, &cat).unwrap(),
            "It is not recommended to print the following filaments with 0.2mm Standard nozzle: Bambu PLA Marble,Bambu PLA Wood\n"
        );
        assert_eq!(
            message(&table, 0.2, &[1], &two, &cat).unwrap(),
            "It is not recommended to print the following filament with 0.2mm High Flow nozzle: Bambu PLA-CF\n"
        );
        assert_eq!(
            message(&table, 0.2, &[1, 0], &two, &cat).unwrap(),
            "It is not recommended to use the following nozzle and filament combinations:\n\
             0.2mm Standard nozzle with Bambu PLA Marble,Bambu PLA Wood\n\
             0.2mm High Flow nozzle with Bambu PLA-CF\n"
        );
        assert_eq!(message(&table, 0.4, &[0, 1], &two, &cat), None);
    }
}
