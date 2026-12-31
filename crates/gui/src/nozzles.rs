//! Widgets/MultiNozzleSync.cpp — session counts, distinct from saved machine presets.
use super::*;
use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, NozzleVolumeType as Volume},
    variants::{
        get_extruder_nozzle_stats, get_nozzle_volume_type_string, has_multi_nozzle_extruder,
        save_extruder_nozzle_stats_to_string,
    },
};
use std::collections::BTreeMap;
type Counts = Vec<BTreeMap<Volume, i32>>;

pub(super) fn counts(c: &DynamicConfig) -> Option<Counts> {
    has_multi_nozzle_extruder(c.ints("extruder_max_nozzle_count")?).then(|| seeded(c))
}
/// `seedExtruderNozzleStats`, for what the session has not set.
fn seeded(c: &DynamicConfig) -> Counts {
    let max = c.ints("extruder_max_nozzle_count").unwrap_or_default();
    let types = c.enums("nozzle_volume_type").unwrap_or_default();
    let mut stats = get_extruder_nozzle_stats(c.strings("extruder_nozzle_stats").unwrap_or_default());
    stats.resize_with(c.floats("nozzle_diameter").map_or(max.len(), <[_]>::len), Default::default);
    for (i, row) in stats.iter_mut().enumerate() {
        if row.is_empty() {
            let t = types.get(i).and_then(|&x| Volume::from_i32(x)).unwrap_or(Volume::Standard);
            let t = if t == Volume::Hybrid { Volume::Standard } else { t };
            let count = max.get(i).copied().filter(|n| *n != i32::MAX).unwrap_or(1).max(1);
            row.insert(t, count);
        }
    }
    stats
}
/// Every slice of the original knows how many nozzles each extruder has.
pub(super) fn seed(c: &mut DynamicConfig) {
    let stats = Value::Strings(save_extruder_nozzle_stats_to_string(&seeded(c)));
    c.insert("extruder_nozzle_stats", stats);
}
impl App {
    pub(super) fn nozzle_controls(&mut self, ui: &mut Ui) {
        let c = &self.editor.scene.config;
        let Some(mut stats) = counts(c) else { return };
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for (i, row) in stats.iter_mut().enumerate() {
                let max = c.ints("extruder_max_nozzle_count").unwrap()[i];
                if !(2..i32::MAX).contains(&max) {
                    continue;
                }
                let total: i32 = row.values().sum();
                ui.menu_button(format!("{} {} × {total}", self.cat.tr("Extruder"), i + 1), |ui| {
                    let mut types = c.get_extruder_supported_nozzle_volume_types(i);
                    types.extend(row.keys().copied());
                    if c.enums("nozzle_volume_type").and_then(|v| v.get(i)).copied() == Some(Volume::Hybrid as i32) {
                        types.extend([Volume::Standard, Volume::HighFlow]);
                    }
                    types.remove(&Volume::Hybrid);
                    for t in types {
                        let n = row.get(&t).copied().unwrap_or(0);
                        let other = row.values().sum::<i32>() - n;
                        ui.horizontal(|ui| {
                            ui.label(self.cat.tr(get_nozzle_volume_type_string(t)));
                            let mut next = n;
                            if ui
                                .add(DragValue::new(&mut next).range(i32::from(other == 0)..=(max - other).max(0)))
                                .changed()
                            {
                                if next == 0 {
                                    row.remove(&t);
                                } else {
                                    row.insert(t, next);
                                }
                                changed = true;
                            }
                        });
                    }
                });
            }
        });
        if changed {
            let value = Value::Strings(save_extruder_nozzle_stats_to_string(&stats));
            if let Err(e) = self.editor.configure_fields(|s| {
                s.config.insert("extruder_nozzle_stats", value);
                Ok(())
            }) {
                self.message = e;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hybrid_and_nil() {
        let mut c = DynamicConfig::default();
        c.insert("extruder_max_nozzle_count", Value::Ints(vec![1, i32::MAX]));
        c.insert("nozzle_volume_type", Value::Enums(vec![Volume::Hybrid as i32, Volume::HighFlow as i32]));
        assert!(counts(&c).is_none());
        c.insert("extruder_max_nozzle_count", Value::Ints(vec![4, i32::MAX]));
        let seeded = counts(&c).unwrap();
        assert_eq!(seeded[0][&Volume::Standard], 4);
        assert_eq!(seeded[1][&Volume::HighFlow], 1);
        c.insert("extruder_nozzle_stats", Value::Strings(save_extruder_nozzle_stats_to_string(&seeded)));
        assert_eq!(counts(&c).unwrap(), seeded);
        let mut plain = DynamicConfig::default();
        plain.insert("nozzle_diameter", Value::Floats(vec![0.4]));
        seed(&mut plain);
        assert_eq!(plain.strings("extruder_nozzle_stats").unwrap(), ["Standard#1"]);
    }
}
