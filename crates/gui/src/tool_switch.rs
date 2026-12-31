//! The row above the settings that chooses whose values are shown: Tab.cpp `m_extruder_switch`, `m_variant_combo`.
use crate::controls::Tip;
use crate::{
    App,
    changes::{self, Table},
    look::{self, Look},
    profiles::Dialog,
};
use eframe::egui::*;
use orca_config::{
    DynamicConfig,
    enums::{ConfigEnum, ExtruderType as Drive, NozzleVolumeType as Volume},
    variants::{FILAMENT, MACHINE, PROCESS, get_nozzle_volume_type_string},
};
use orca_i18n::Language;
use orca_presets::{Kind, Result};
use std::collections::BTreeMap;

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
    volume: Volume,
}

/// What was clicked in the row.
pub enum Click {
    Tag(usize),
    Copy,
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
                Tag { text, column, extruder: 0, volume: Volume::Standard }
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
            tags.push(Tag { text, column: column.unwrap_or(extruder), extruder, volume });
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
/// The second icon copies values between them, and its text and flag say what it does and whether it can.
pub fn show(
    ui: &mut Ui,
    tags: &[Tag],
    now: usize,
    changed: &[bool],
    [sign, copy]: [Option<Image>; 2],
    (hint, copies): (&str, bool),
) -> Option<Click> {
    let look = Look::of(ui);
    let mut clicked = None;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let middle = row.top() + 22.;
    if let Some(sign) = sign {
        sign.paint_at(ui, Rect::from_center_size(pos2(row.left() + 20.5, middle), Vec2::splat(16.)));
    }
    if let Some(copy) = copy {
        let place = Rect::from_center_size(pos2(row.right() - 20.5, middle), Vec2::splat(16.));
        let r = ui.interact(place, ui.id().with("copy values"), if copies { Sense::click() } else { Sense::hover() });
        let tint = if copies { Color32::WHITE } else { Color32::from_white_alpha(90) };
        copy.tint(tint).paint_at(ui, place);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, copies, hint));
        if r.tip(hint).clicked() {
            clicked = Some(Click::Copy);
        }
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
                clicked = Some(Click::Tag(i));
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

/// `Tab::get_extruder_sync_targets`: the extruders with the same drive and a nozzle of the same volume.
fn targets(c: &DynamicConfig, from: &Tag) -> Vec<usize> {
    let volumes = c.enums("nozzle_volume_type").unwrap_or_default();
    let drives = c.enums("extruder_type").unwrap_or_default();
    let count = volumes.len().min(drives.len());
    let fits = |&i: &usize| {
        let volume = Volume::from_i32(volumes[i]);
        i != from.extruder
            && drives.get(from.extruder) == Some(&drives[i])
            && (volume == Some(from.volume) || volume == Some(Volume::Hybrid))
    };
    (0..count).filter(fits).collect()
}
/// `Tab::extruder_sync_enabled`
pub fn copies(c: &DynamicConfig, kind: Kind, page: &str, from: &Tag) -> bool {
    let (different, count) = c.support_different_extruders();
    kind == Kind::Filament
        || kind == Kind::Machine && page == "Extruder" && count >= 2
        || different && count >= 2 && !targets(c, from).is_empty()
}

/// Copies changed values of one nozzle to others: `Tab::sync_excluder`.
pub struct Copy {
    kind: Kind,
    title: String,
    question: String,
    /// Where the values of a setting are in each column of the table.
    places: BTreeMap<String, Vec<Option<usize>>>,
    stride: usize,
    source: usize,
    table: Table,
}
impl Copy {
    pub fn show(&mut self, ui: &mut Ui, cat: &Language) -> Option<&'static str> {
        crate::controls::title(ui, &self.title);
        ui.add_space(10.);
        let question = RichText::new(&self.question).size(look::TEXT * 13. / 14.).color(Look::of(ui).text);
        self.table.show(ui, cat, None, |ui| {
            ui.add(Label::new(question).wrap());
            ui.add_space(12.);
        });
        ui.add_space(15.);
        let clicked = crate::release_dialogs::dialog_buttons(ui, &[(cat.tr("Yes"), true), (cat.tr("No"), true)], 0);
        clicked.map(|i| ["Yes", "No"][i])
    }
    pub fn apply(&self, app: &mut App) -> Result<()> {
        let mut changes = BTreeMap::new();
        for (key, column) in self.table.copies() {
            let places = &self.places[key];
            let (Some(from), Some(to)) = (places[self.source], places[column]) else { continue };
            let Some(now) = app.editor.scene.config.get(key) else { continue };
            let option = changes.entry(key.to_owned()).or_insert_with(|| now.clone());
            for i in 0..self.stride {
                option.set_at(now, to + i, from + i)?;
            }
        }
        if !changes.is_empty() {
            let before = app.editor.scene.config.clone();
            app.editor.configure_fields(|scene| {
                changes.into_iter().for_each(|(key, option)| scene.config.insert(&key, option.value));
                Ok(())
            })?;
            app.sync_edits(&before, self.kind)?;
        }
        Ok(())
    }
}
impl App {
    /// Offers the changed values of the open page for the other nozzles.
    pub(crate) fn copy_values(&mut self, kind: Kind, tags: &[Tag], now: usize) {
        let page = self.settings.page;
        let c = &self.editor.scene.config;
        let from = &tags[now];
        let stride = if kind == Kind::Machine && page == "Motion ability" { 2 } else { 1 };
        let whole = kind == Kind::Machine && page == "Extruder";
        let set = changes::columns(kind);
        let Some(saved) = self.settings.bundle.as_ref().and_then(|b| {
            let collection = b.collection(kind);
            Some(&collection.find(&collection.edited.as_ref()?.name)?.config)
        }) else {
            return;
        };
        // The tags of the columns, in the order of the extruders or variants.
        let mut columns: Vec<&Tag> = vec![];
        let others = targets(c, from);
        for tag in tags {
            let wanted = match kind {
                Kind::Filament => true,
                _ if whole => true,
                _ => tag.extruder == from.extruder || others.contains(&tag.extruder),
            };
            let known = columns.iter().any(|t| kind != Kind::Filament && t.extruder == tag.extruder);
            let better = tag.volume == from.volume
                || !tags.iter().any(|t| t.extruder == tag.extruder && t.volume == from.volume);
            if wanted && !known && (kind == Kind::Filament || better) {
                columns.push(tag);
            }
        }
        let base = changes::first_column(c, kind, self.settings.profiles.filament);
        let Some(source) = columns.iter().position(|t| **t == *from) else { return };
        let drives = c.enums("extruder_type").unwrap_or_default();
        let place = |key: &str, tag: &Tag| -> Option<usize> {
            let varies = set.keys.contains(&key) || set.pairs.contains(&key);
            if kind == Kind::Filament {
                return varies.then_some(tag.column);
            }
            if whole && !varies {
                return Some(tag.extruder);
            }
            let near = tag.extruder == from.extruder || others.contains(&tag.extruder);
            let drive = drives.get(tag.extruder).copied().and_then(Drive::from_i32)?;
            let at = |set| c.get_index_for_extruder(tag.extruder as i32 + 1, set, drive, from.volume, stride);
            near.then(|| at(set)).flatten()
        };
        let mut places = BTreeMap::new();
        let mut lines = vec![];
        for (_, _, key) in crate::settings::fields(changes::tab(kind)).filter(|f| f.0 == page) {
            let (Some(option), Some(before)) = (c.get(key).filter(|o| o.is_vector()), saved.get(key)) else { continue };
            let Some(first) = place(key, from) else { continue };
            let text = |option, i| crate::fields::text(option, i);
            let differs = |option, a: usize, b: usize| (0..stride).any(|i| text(option, a + i) != text(option, b + i));
            if (first..first + stride).all(|i| text(option, i) == text(before, i - base)) || places.contains_key(key) {
                continue;
            }
            let own: Vec<_> = columns.iter().map(|tag| place(key, tag)).collect();
            let width = own.iter().flatten().max().map_or(0, |i| i + stride);
            let mut all = option.clone();
            if all.len().is_some_and(|n| n < width) && all.resize(width, None).is_err() {
                continue;
            }
            let open: Vec<_> = own.iter().map(|i| i.is_some_and(|i| differs(&all, first, i))).collect();
            if open.contains(&true) {
                lines.push(changes::line(&self.cat, kind, key, &all, own.iter().copied().zip(open).collect()));
                places.insert(key.to_owned(), own);
            }
        }
        if lines.is_empty() || columns.len() < 2 {
            let text = self.tr("No modifications need to be copied.");
            self.settings.profiles.modal = Some(Dialog::Note { title: "Copy parameters".into(), text, then: None });
            return;
        }
        let heads = self.tool_heads(c).filter(|_| kind != Kind::Filament && c.support_different_extruders().1 == 2);
        let name = |tag: &Tag| match &heads {
            Some(heads) => self.tr(&heads[tag.extruder.min(1)].to_lowercase()),
            None => tag.text.clone(),
        };
        let names: Vec<_> = columns.iter().filter(|t| ***t != *from).map(|t| name(t)).collect();
        let names = names.join(", ");
        let question = if heads.is_some() {
            let text = self.tr("Do you want to modify the following parameters of the %s to that of the %s?");
            text.replacen("%s", &names, 1).replacen("%s", &name(from), 1)
        } else {
            let text = self.tr("Do you want to copy the following parameters of %1% to %2%?");
            text.replacen("%1%", &name(from), 1).replacen("%2%", &names, 1)
        };
        let copy = Copy {
            kind,
            title: self.tr("Modify parameters of %s").replacen("%s", &names, 1),
            question,
            places,
            stride,
            source,
            table: Table::copy(lines, columns.iter().map(|t| t.text.clone()).collect(), source),
        };
        self.settings.profiles.modal = Some(Dialog::Copy(copy));
    }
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

    #[test]
    fn values_are_offered_to_nozzles_of_the_same_kind() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = crate::preset_dialogs::tests::test_app(temp.path())?;
        let mut c = two([Volume::Standard, Volume::Standard]);
        c.insert("outer_wall_speed", Value::Floats(vec![50., 60., 50., 60.]));
        c.insert("inner_wall_speed", Value::Floats(vec![70., 80., 70., 80.]));
        let prints = &mut app.settings.bundle.as_mut().unwrap().prints;
        let name = prints.selected()?.name.clone();
        prints.presets.get_mut(&name).unwrap().config = c.clone();
        c.insert("outer_wall_speed", Value::Floats(vec![55., 60., 50., 60.]));
        prints.edited.as_mut().unwrap().config = c.clone();
        app.editor.scene.config = c.clone();
        app.settings.page = "Speed";
        let tags = tags(&english(), &c, Kind::Process, 0, None);
        assert!(super::copies(&c, Kind::Process, "Speed", &tags[0]));
        app.copy_values(Kind::Process, &tags, 0);
        let Some(Dialog::Copy(copy)) = app.settings.profiles.modal.take() else { panic!("nothing to copy") };
        assert_eq!(copy.question, "Do you want to copy the following parameters of T1 SF to T2 SF?");
        assert_eq!(copy.table.copies(), [("outer_wall_speed", 1)]);
        app.answer_profile(Dialog::Copy(copy), "Yes")?;
        assert_eq!(app.editor.scene.config.floats("outer_wall_speed"), Some(&[55., 60., 55., 60.][..]));
        let edited = app.settings.bundle.as_ref().unwrap().prints.edited.as_ref().unwrap();
        assert_eq!(
            edited.config.floats("outer_wall_speed"),
            Some(&[55., 60., 55., 60.][..]),
            "the preset has them too"
        );
        app.copy_values(Kind::Process, &tags, 1);
        let Some(Dialog::Note { text, .. }) = app.settings.profiles.modal.take() else { panic!("the second is equal") };
        assert_eq!(text, "No modifications need to be copied.");
        c.insert("extruder_type", Value::Enums(vec![0, 1]));
        assert!(!super::copies(&c, Kind::Process, "Speed", &tags[0]), "another drive");
        Ok(())
    }
}
