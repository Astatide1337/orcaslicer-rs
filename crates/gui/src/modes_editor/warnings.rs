//! What may go wrong when a plate prints on several carriages at once (`collect_imex_warnings`).
use super::*;
use orca_config::{enums::BedType, variants::effective_physical_extruder_map};

/// A question before slicing.
pub struct Question {
    action: &'static str,
    text: String,
    silent: bool,
}
fn bed_key(c: &DynamicConfig) -> Option<&'static str> {
    Some(match c.enumeration::<BedType>("curr_bed_type")? {
        BedType::SuperTack => "supertack_plate_temp",
        BedType::Pc => "cool_plate_temp",
        BedType::Pct => "textured_cool_plate_temp",
        BedType::Ep => "eng_plate_temp",
        BedType::Pei => "hot_plate_temp",
        BedType::Pte => "textured_plate_temp",
        BedType::Default => return None,
    })
}
/// `used`: the filaments of the plate, counted from 1.
fn concerns(c: &DynamicConfig, plate: &DynamicConfig, used: &[i32], cat: &Language) -> Vec<String> {
    let chosen = |c: &DynamicConfig| {
        c.string("imex_parallel_mode").filter(|m| !m.is_empty() && *m != imex::PRIMARY).map(str::to_owned)
    };
    let Some(name) = chosen(plate).or_else(|| chosen(c)) else { return vec![] };
    let tools = imex::table(c).into_iter().find(|m| m.name == name).unwrap_or_default().tools;
    let Some(primary) = imex::primary(&tools) else { return vec![] };
    let count = c.strings("filament_type").map_or(0, <[String]>::len);
    let heads: Vec<_> =
        imex::parse(&tools).into_iter().map(|t| t.0).filter(|h| (*h as usize) < count.min(64)).collect();
    if heads.len() < 2 {
        return vec![];
    }
    let map = effective_physical_extruder_map(
        c.ints("physical_extruder_map"),
        c.floats("nozzle_diameter").map_or(0, <[f64]>::len) as i32,
    );
    let first = |head: i32| map.iter().position(|h| *h == head);
    let main = used
        .iter()
        .filter_map(|id| usize::try_from(id - 1).ok())
        .find(|slot| map.get(*slot) == Some(&primary))
        .or_else(|| first(primary));
    let routes = imex::filaments(plate.string("imex_head_filament_map").unwrap_or_default());
    let other = |head: i32| {
        routes
            .get(&head)
            .map(|slot| *slot as usize - 1)
            .filter(|slot| *slot < map.len())
            .or_else(|| first(head))
            .unwrap_or(head as usize)
    };
    let kind = |slot: Option<usize>| {
        let kind = slot.filter(|slot| *slot < count).map_or("", |slot| c.get_filament_type(slot).1);
        if kind.is_empty() { "unknown" } else { kind }
    };
    let heat = |slot: Option<usize>| bed_key(c).and_then(|key| c.ints(key)?.get(slot?).copied()).unwrap_or(0i32);
    let (main_kind, main_heat) = (kind(main), heat(main));
    let fill = |id: &str, parts: &[String]| {
        let mut text = cat.tr(id).to_owned();
        for part in parts {
            let next = [text.find("%d"), text.find("%s")].into_iter().flatten().min();
            if let Some(at) = next {
                text.replace_range(at..at + 2, part);
            }
        }
        text
    };
    let mut out = vec![];
    for head in heads.into_iter().filter(|h| *h != primary) {
        let slot = Some(other(head));
        let (kind, heat) = (kind(slot), heat(slot));
        let [a, b] = [primary, head].map(|h| (h + 1).to_string());
        if main_heat > 0 && heat > 0 && (heat - main_heat).abs() > 5 {
            out.push(fill(
                "Bed temperature conflict: T%d (%s) sets the bed to %d℃ — T%d (%s) requires %d℃. The primary tool controls the bed; secondary tools print at whatever temperature it sets.",
                &[a.clone(), main_kind.into(), main_heat.to_string(), b.clone(), kind.into(), heat.to_string()],
            ));
        }
        if main_kind != kind && main_kind != "unknown" && kind != "unknown" {
            out.push(fill(
                "Filament type mismatch: T%d uses %s and T%d uses %s. These materials have incompatible requirements and are not designed to print together.",
                &[a, main_kind.into(), b, kind.into()],
            ));
        }
    }
    out
}
impl App {
    /// Whether slicing has to wait for an answer.
    pub fn question_modes(&mut self, action: &'static str) -> bool {
        if self.desktop.text("imex_pre_slice_warnings") == "false" {
            return false;
        }
        let s = &self.editor.scene;
        let all = action == "slice_all";
        let mut text = String::new();
        for (i, plate) in s.plates.plates.iter().enumerate().filter(|(i, _)| all || *i == s.current) {
            let used = plate.get_extruders_under_cli(&s.model, &s.config, true, true).unwrap_or_default();
            let found = concerns(&s.config, &plate.config, &used, &self.cat);
            if found.is_empty() {
                continue;
            }
            let title = if all {
                "Plate %d:\n"
            } else {
                "Plate %d has IDEX/IQEX parallel mode active with the following concerns:\n\n"
            };
            text += &self.cat.tr(title).replace("%d", &(i + 1).to_string());
            for line in found {
                text += &if all { format!("  • {line}\n") } else { format!("• {line}\n\n") };
            }
            text += if all { "\n" } else { "" };
        }
        if text.is_empty() {
            return false;
        }
        if all {
            text = self.tr("The following IDEX/IQEX parallel mode concerns were detected:\n\n") + &text;
        }
        text += self.cat.tr("Continue slicing?");
        self.settings.question = Some(Question { action, text, silent: false });
        true
    }
    pub fn modes_question(&mut self, ctx: &Context) {
        let Some(mut question) = self.settings.question.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("imex question")).show(ctx, |ui| {
            ui.set_max_width(460.);
            crate::controls::title(ui, self.tr("IDEX/IQEX Parallel Mode Warning"));
            ui.label(&question.text);
            crate::controls::tick(ui, &mut question.silent, self.tr("Don't show these warnings again"));
            crate::controls::answers(ui, |ui| {
                for (label, yes) in [("Yes", true), ("No", false)] {
                    let r = if yes {
                        crate::controls::main(ui, true, self.tr(label))
                    } else {
                        crate::controls::other(ui, true, self.tr(label))
                    };
                    if r.clicked() {
                        answer = Some(yes);
                    }
                }
            });
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(false);
            }
        });
        if modal.should_close() {
            answer = Some(false);
        }
        let Some(yes) = answer else {
            self.settings.question = Some(question);
            return;
        };
        if question.silent {
            self.desktop.config.settings["app"]["imex_pre_slice_warnings"] = "false".into();
        }
        if yes {
            self.start_slicing(question.action);
        } else {
            self.preview.active = false;
        }
    }
}
#[cfg(test)]
#[test]
fn differing_filaments_are_named_with_their_tools() {
    let mut c = DynamicConfig::default();
    let list = |v: &[&str]| Value::Strings(v.iter().map(|s| (*s).into()).collect());
    for (key, value) in [
        ("nozzle_diameter", Value::Floats(vec![0.4; 2])),
        ("physical_extruder_map", Value::Ints(vec![0, 1])),
        ("filament_type", list(&["PLA", "ABS"])),
        ("curr_bed_type", Value::Enum(BedType::Pei as i32)),
        ("hot_plate_temp", Value::Ints(vec![60, 100])),
        ("imex_mode_names", list(&["primary", "copy"])),
        ("imex_mode_active_tools", list(&["0:P", "0:P,1:C"])),
    ] {
        c.insert(key, value);
    }
    let mut plate = DynamicConfig::default();
    let cat = Language::load(Path::new("."), "en").unwrap();
    assert!(concerns(&c, &plate, &[1], &cat).is_empty());
    plate.insert("imex_parallel_mode", Value::String("copy".into()));
    let found = concerns(&c, &plate, &[1], &cat);
    assert_eq!(found.len(), 2);
    assert!(found[0].starts_with("Bed temperature conflict: T1 (PLA) sets the bed to 60℃ — T2 (ABS) requires 100℃."));
    assert!(found[1].starts_with("Filament type mismatch: T1 uses PLA and T2 uses ABS."));
    // The plate can feed the second carriage from the first filament.
    plate.insert("imex_head_filament_map", Value::String("1:1".into()));
    assert!(concerns(&c, &plate, &[1], &cat).is_empty());
}
