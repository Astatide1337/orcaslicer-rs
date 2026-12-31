//! The row above the settings that chooses whose values are shown: Tab.cpp `m_extruder_switch`, `m_variant_combo`.
use crate::look::{self, Look};
use eframe::egui::*;
use orca_config::{
    DynamicConfig,
    enums::{ConfigEnum, ExtruderType as Drive, NozzleVolumeType as Volume},
    variants::{FILAMENT, MACHINE, PROCESS, get_nozzle_volume_type_string},
};
use orca_i18n::Language;
use orca_presets::Kind;

const VOLUMES: [Volume; 6] = [
    Volume::ExtraHighFlow,
    Volume::TPUHighFlow,
    Volume::E3DHighFlow,
    Volume::HighFlow,
    Volume::Standard,
    Volume::Hybrid,
];

/// A choice of the switch and the position of its values in the lists of the settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub text: String,
    pub column: usize,
    /// Its number from 0, which stays selected when the nozzle gets another volume.
    extruder: usize,
}

/// `short_nozzle_volume_name`
fn short(cat: &Language, volume: Volume) -> String {
    let text = match volume {
        Volume::Standard => "SF",
        Volume::HighFlow => "HF",
        Volume::TPUHighFlow => "TPU HF",
        Volume::E3DHighFlow => "E3D HF",
        Volume::ExtraHighFlow => "XHF",
        Volume::Hybrid => return get_nozzle_volume_type_string(volume).into(),
    };
    cat.context("Nozzle flow type", text).into()
}

/// `Tab::generate_extruder_options`, or nothing where all the values are for one nozzle. `names` are those of the two
/// tool heads of a printer of Bambu Lab, and `slot` is a filament.
pub fn tags(cat: &Language, c: &DynamicConfig, kind: Kind, slot: usize, names: Option<&[String; 2]>) -> Vec<Tag> {
    if kind == Kind::Filament {
        let ids = c.ints(FILAMENT.id).unwrap_or_default();
        let variants = c.strings(FILAMENT.variant).unwrap_or_default();
        let own = variants.iter().enumerate().filter(|(i, _)| ids.get(*i) == Some(&(slot as i32 + 1)));
        let tags: Vec<_> = own
            .map(|(column, name)| {
                let known = VOLUMES.into_iter().find_map(|volume| {
                    Some((name.strip_suffix(get_nozzle_volume_type_string(volume))?.strip_suffix(' ')?, volume))
                });
                let text = match known {
                    Some((drive, volume)) => format!("{} {}", cat.tr(drive), short(cat, volume)),
                    None => name.clone(),
                };
                Tag { text, column, extruder: 0 }
            })
            .collect();
        return if tags.len() > 1 { tags } else { vec![] };
    }
    let (different, count) = c.support_different_extruders();
    if count < 2 || kind == Kind::Process && !different {
        return vec![];
    }
    let columns = if kind == Kind::Machine { MACHINE } else { PROCESS };
    let list = |key: &str, i: usize| c.enums(key).and_then(|v| v.get(i)).copied();
    let mut tags = vec![];
    for extruder in 0..count {
        let drive = list("extruder_type", extruder).and_then(Drive::from_i32).unwrap_or(Drive::DirectDrive);
        let volume = list("nozzle_volume_type", extruder).and_then(Volume::from_i32).unwrap_or(Volume::Standard);
        let mut add = |text: String, volume| {
            let column = c.get_index_for_extruder(extruder as i32 + 1, columns, drive, volume, 1);
            tags.push(Tag { text, column: column.unwrap_or(extruder), extruder });
        };
        if kind == Kind::Machine {
            let name = match names {
                Some(_) if count == 2 => cat.tr(["Left Extruder", "Right Extruder"][extruder]).to_owned(),
                _ => format!("{} {}", cat.tr("Extruder"), extruder + 1),
            };
            let named = different && volume != Volume::Hybrid;
            let full = || cat.tr("%s: %s").replacen("%s", &name, 1).replacen("%s", &short(cat, volume), 1);
            add(if named { full() } else { name.clone() }, volume);
            continue;
        }
        let name = match names {
            Some(names) if count == 2 => cat.tr(names[extruder].split(' ').next().unwrap_or_default()).to_owned(),
            _ => format!("T{}", extruder + 1),
        };
        let both = [Volume::Standard, Volume::HighFlow];
        let volumes = if volume == Volume::Hybrid { &both[..] } else { &[volume] };
        for &volume in volumes {
            add(format!("{name} {}", short(cat, volume)), volume);
        }
    }
    tags
}

/// The tag for a position, else one of the same extruder.
pub fn selected(tags: &[Tag], c: &DynamicConfig, kind: Kind, column: usize) -> Option<usize> {
    let ids = if kind == Kind::Machine { MACHINE.id } else { PROCESS.id };
    let extruder = c.ints(ids).and_then(|ids| ids.get(column)).map_or(column, |id| (id - 1).max(0) as usize);
    let same = |tag: &Tag| tag.extruder == extruder && kind != Kind::Filament;
    let at = tags.iter().position(|tag| tag.column == column).or_else(|| tags.iter().position(same));
    at.or((!tags.is_empty()).then_some(0))
}

/// `MultiSwitchButton`: one pill for each tag, all as wide as the widest. `changed` says which have changed values.
pub fn show(ui: &mut Ui, tags: &[Tag], now: usize, changed: &[bool], sign: Option<Image>) -> Option<usize> {
    let look = Look::of(ui);
    let mut clicked = None;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let middle = row.top() + 22.;
    if let Some(sign) = sign {
        sign.paint_at(ui, Rect::from_center_size(pos2(row.left() + 20.5, middle), Vec2::splat(16.)));
    }
    let gap = match tags.len() {
        ..3 => 36.,
        3..5 => 20.,
        5..7 => 10.,
        _ => 6.,
    };
    let font = FontId::proportional(11.5);
    let texts: Vec<_> =
        tags.iter().map(|t| ui.painter().layout_no_wrap(t.text.clone(), font.clone(), Color32::PLACEHOLDER)).collect();
    let wide = texts.iter().map(|t| t.size().x).fold(0., f32::max).ceil() + 2. * gap;
    let room = Rect::from_x_y_ranges(row.left() + 36.0..=row.right() - 36., middle - 10.0..=middle + 10.);
    let all = wide * tags.len() as f32;
    let start = if all <= room.width() { room.center().x - all / 2. } else { room.left() };
    let pills = |ui: &mut Ui, start: f32| {
        for (i, text) in texts.into_iter().enumerate() {
            let place = Rect::from_min_size(pos2(start + wide * i as f32, middle - 9.5), vec2(wide, 19.));
            let r = ui.interact(place, ui.id().with(("tool", i)), Sense::click());
            let changed = changed.get(i) == Some(&true);
            let (fill, ink) = match (i == now, changed) {
                (true, true) => (Color32::from_rgb(0xF1, 0x75, 0x4F), Color32::WHITE),
                (true, false) => (look::TEAL, Color32::WHITE),
                (false, true) => (look.track, Color32::from_rgb(0xF1, 0x75, 0x4E)),
                (false, false) => (look.track, look.soft),
            };
            ui.painter().rect_filled(place, 9.5, fill);
            ui.painter().galley(place.center() - text.size() / 2., text, ink);
            r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, i == now, &tags[i].text));
            if r.clicked() {
                clicked = Some(i);
            }
        }
    };
    if all <= room.width() {
        pills(ui, start);
    } else {
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| {
            ScrollArea::horizontal().show(ui, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(all, 20.), Sense::hover());
                pills(ui, rect.left());
            });
        });
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::Value;

    fn english() -> Language {
        Language::load(tempfile::tempdir().unwrap().path(), "en").unwrap()
    }
    fn two(volumes: [Volume; 2]) -> DynamicConfig {
        let mut c = DynamicConfig::full_print_config();
        let names = ["Direct Drive Standard", "Direct Drive High Flow"].map(String::from);
        c.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.4]));
        c.insert("extruder_type", Value::Enums(vec![0, 0]));
        c.insert("extruder_variant_list", Value::Strings(vec![names.join(","); 2]));
        c.insert("nozzle_volume_type", Value::Enums(volumes.map(|v| v as i32).to_vec()));
        for columns in [PROCESS, MACHINE] {
            c.insert(columns.id, Value::Ints(vec![1, 1, 2, 2]));
            c.insert(columns.variant, Value::Strings([names.clone(), names.clone()].concat()));
        }
        c
    }
    fn texts(tags: &[Tag]) -> Vec<(&str, usize)> {
        tags.iter().map(|t| (t.text.as_str(), t.column)).collect()
    }

    #[test]
    fn one_tag_for_each_nozzle_in_use() {
        let cat = english();
        let c = two([Volume::Standard, Volume::HighFlow]);
        let heads = ["Left Nozzle", "Right Nozzle"].map(String::from);
        let found = tags(&cat, &c, Kind::Process, 0, Some(&heads));
        assert_eq!(texts(&found), [("Left SF", 0), ("Right HF", 3)]);
        assert_eq!(selected(&found, &c, Kind::Process, 2), Some(1), "the right nozzle stays selected");
        assert_eq!(texts(&tags(&cat, &c, Kind::Process, 0, None)), [("T1 SF", 0), ("T2 HF", 3)]);
        assert_eq!(texts(&tags(&cat, &c, Kind::Machine, 0, None)), [("Extruder 1: SF", 0), ("Extruder 2: HF", 3)]);
        let c = two([Volume::Standard, Volume::Hybrid]);
        assert_eq!(texts(&tags(&cat, &c, Kind::Process, 0, None)), [("T1 SF", 0), ("T2 SF", 2), ("T2 HF", 3)]);
    }

    #[test]
    fn a_filament_has_a_tag_for_each_variant() {
        let cat = english();
        let mut c = DynamicConfig::full_print_config();
        let names = ["Direct Drive Standard", "Direct Drive Standard", "Direct Drive TPU High Flow"].map(String::from);
        c.insert(FILAMENT.variant, Value::Strings(names.to_vec()));
        c.insert(FILAMENT.id, Value::Ints(vec![1, 2, 2]));
        assert_eq!(
            texts(&tags(&cat, &c, Kind::Filament, 1, None)),
            [("Direct Drive SF", 1), ("Direct Drive TPU HF", 2)]
        );
        assert!(tags(&cat, &c, Kind::Filament, 0, None).is_empty());
    }
}
