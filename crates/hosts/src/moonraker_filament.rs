//! Utils/MoonrakerFilamentSources.hpp and the Moonraker lane, MMU and CFS readers.
use serde_json::{Value, json};

#[derive(Default)]
pub(super) struct Slot {
    pub index: usize,
    pub material: String,
    pub color: String,
    vendor: String,
    filament_id: String,
    bed: i32,
    nozzle: i32,
}

#[derive(Debug, PartialEq, Eq)]
enum Source {
    Lanes,
    HappyHare,
    CrealityCfs,
    EmptyLanes,
    None,
}

fn select(
    lanes: Option<(Vec<Slot>, usize)>,
    hh: impl FnOnce() -> Option<(Vec<Slot>, usize)>,
    cfs: impl FnOnce() -> Option<(Vec<Slot>, usize)>,
) -> (Source, Vec<Slot>, usize) {
    let mut empty = None;
    if let Some((slots, max)) = lanes {
        if slots.iter().any(|s| !s.material.is_empty()) {
            return (Source::Lanes, slots, max);
        }
        empty = Some(max);
    }
    if let Some((slots, max)) = hh() {
        return (Source::HappyHare, slots, max.max(empty.unwrap_or_default()));
    }
    if let Some((slots, max)) = cfs() {
        return (Source::CrealityCfs, slots, max);
    }
    match empty {
        Some(max) => (Source::EmptyLanes, Vec::new(), max),
        None => (Source::None, Vec::new(), 0),
    }
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn int(value: &Value) -> i32 {
    value.as_f64().unwrap_or_default() as i32
}

pub(super) fn topology(slots: Vec<Slot>) -> Option<(Vec<Slot>, usize)> {
    let max = slots.iter().map(|slot| slot.index).max()?;
    Some((slots, max))
}

pub(super) fn lanes(value: &Value) -> Option<(Vec<Slot>, usize)> {
    topology(
        value["result"]["value"]
            .as_object()?
            .values()
            .filter_map(|lane| {
                let s = lane["lane"].as_str()?.trim_start();
                let digits = s.trim_start_matches(['+', '-']);
                let end = digits.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(digits.len());
                let index = s[..s.len() - digits.len() + end].parse::<usize>().ok()?;
                (index < 64).then(|| Slot {
                    index,
                    material: string(&lane["material"]),
                    color: string(&lane["color"]),
                    filament_id: string(&lane["filament_id"]),
                    vendor: String::new(),
                    bed: int(&lane["bed_temp"]),
                    nozzle: int(&lane["nozzle_temp"]),
                })
            })
            .collect(),
    )
}

pub(super) fn happy_hare(value: &Value) -> Option<(Vec<Slot>, usize)> {
    let mmu = &value["result"]["status"]["mmu"];
    if ["gate_status", "gate_material", "gate_color", "gate_temperature"]
        .into_iter()
        .any(|key| mmu.get(key).is_some_and(|field| !field.is_array()))
    {
        return None;
    }
    topology(
        (0..int(&mmu["num_gates"]).clamp(0, 64) as usize)
            .filter_map(|index| {
                let material = string(&mmu["gate_material"][index]);
                (int(&mmu["gate_status"][index]) > 0 && !material.is_empty()).then(|| Slot {
                    index,
                    material,
                    color: string(&mmu["gate_color"][index]),
                    nozzle: int(&mmu["gate_temperature"][index]),
                    ..Default::default()
                })
            })
            .collect(),
    )
}

// Utils/SnapmakerPrinterAgent.cpp reports one unit, with parallel slot arrays and optional NFC data.
pub(super) fn snapmaker(value: &Value) -> Option<(Vec<Slot>, usize)> {
    let status = &value["result"]["status"];
    let config = &status["print_task_config"];
    let exists = config["filament_exist"].as_array()?;
    if exists.is_empty() {
        return None;
    }
    topology(
        exists
            .iter()
            .take(4)
            .enumerate()
            .map(|(index, loaded)| {
                if loaded != &Value::Bool(true) {
                    return Slot { index, ..Slot::default() };
                }
                let nfc = &status["filament_detect"]["info"][index];
                let has_nfc = nfc["VENDOR"].as_str().is_some_and(|vendor| !vendor.is_empty() && vendor != "NONE");
                let base = string(&config["filament_type"][index]).trim().to_ascii_uppercase();
                let subtype = string(&config["filament_sub_type"][index]).trim().to_ascii_uppercase();
                let material = if base.is_empty() {
                    "PLA".to_owned()
                } else {
                    let suffix = match subtype.as_str() {
                        "CF" => "-CF",
                        "GF" => "-GF",
                        "SNAPSPEED" | "HS" => " HIGH SPEED",
                        "SILK" => " SILK",
                        "WOOD" => " WOOD",
                        "MATTE" => " MATTE",
                        "MARBLE" => " MARBLE",
                        _ => "",
                    };
                    base + suffix
                };
                Slot {
                    index,
                    material,
                    color: config["filament_color_rgba"][index].as_str().unwrap_or("FFFFFFFF").into(),
                    vendor: string(&config["filament_vendor"][index]),
                    bed: if has_nfc { int(&nfc["BED_TEMP"]) } else { 0 },
                    nozzle: if has_nfc { int(&nfc["FIRST_LAYER_TEMP"]) } else { 0 },
                    ..Slot::default()
                }
            })
            .collect(),
    )
}

fn color(text: &str) -> String {
    let text = text.trim();
    let text = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    let mut text: String = text.chars().filter(char::is_ascii_hexdigit).map(|c| c.to_ascii_uppercase()).collect();
    match text.len() {
        6 => {
            text.push_str("FF");
            text
        }
        8 => text,
        _ => "00000000".into(),
    }
}

pub(super) fn ams(
    lanes: Option<(Vec<Slot>, usize)>,
    hh: impl FnOnce() -> Option<(Vec<Slot>, usize)>,
    cfs: impl FnOnce() -> Option<(Vec<Slot>, usize)>,
    id_for: impl Fn(&str, &str, &str) -> String,
) -> Value {
    let (source, slots, max) = select(lanes, hh, cfs);
    let count = if source == Source::None { 0 } else { max / 4 + 1 };
    let mut occupied = 0u64;
    let units: Vec<_> = (0..count)
        .map(|unit| {
            let trays: Vec<_> = (unit * 4..=(unit * 4 + 3).min(max))
                .map(|index| {
                    let mut tray = json!({"id": (index % 4).to_string(), "tag_uid": "0000000000000000"});
                    if let Some(slot) = slots.iter().find(|slot| slot.index == index).filter(|s| !s.material.is_empty())
                    {
                        occupied |= 1u64 << index;
                        let id = if slot.filament_id.is_empty() {
                            id_for(&slot.vendor, &slot.material, &color(&slot.color))
                        } else {
                            slot.filament_id.clone()
                        };
                        let color = color(&slot.color);
                        tray["tray_info_idx"] = json!(if id.is_empty() { "__unknown__".into() } else { id });
                        tray["tray_type"] = json!(slot.material);
                        tray["tray_color"] = json!(color);
                        tray["cols"] = json!([color]);
                        tray["ctype"] = json!(1);
                        if slot.bed > 0 {
                            tray["bed_temp"] = json!(slot.bed.to_string());
                        }
                        if slot.nozzle > 0 {
                            tray["nozzle_temp_max"] = json!(slot.nozzle.to_string());
                        }
                    } else {
                        tray["tray_info_idx"] = json!("");
                        tray["tray_type"] = json!("");
                        tray["tray_color"] = json!("00000000");
                        tray["tray_slot_placeholder"] = json!("1");
                    }
                    tray
                })
                .collect();
            json!({"id":unit.to_string(),"info":"0002","tray":trays})
        })
        .collect();
    json!({"ams":units,"ams_exist_bits":format!("{:X}", (1u64 << count) - 1),"tray_exist_bits":format!("{occupied:X}")})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn snapmaker_reports_parallel_slots_and_nfc_temperatures() {
        let reply = json!({"result":{"status":{
            "print_task_config":{"filament_exist":[true,false,true,true],
                "filament_type":[" pla ", "PETG", "PA", ""],
                "filament_sub_type":["Snapspeed", "", "cf", "silk"],
                "filament_color_rgba":["0x12ab34", "#11223344"],
                "filament_vendor":["Snapmaker"]},
            "filament_detect":{"info":[{"VENDOR":"Snapmaker","BED_TEMP":55,"FIRST_LAYER_TEMP":225}]}
        }}});
        let report = ams(
            snapmaker(&reply),
            || None,
            || None,
            |vendor, material, color| {
                if (vendor, material, color) == ("Snapmaker", "PLA HIGH SPEED", "12AB34FF") {
                    "named".into()
                } else {
                    "".into()
                }
            },
        );
        assert_eq!(report["ams_exist_bits"], "1");
        assert_eq!(report["tray_exist_bits"], "D");
        let trays = report["ams"][0]["tray"].as_array().unwrap();
        assert_eq!(trays[0]["tray_info_idx"], "named");
        assert_eq!(trays[0]["bed_temp"], "55");
        assert_eq!(trays[0]["nozzle_temp_max"], "225");
        assert_eq!(trays[1]["tray_slot_placeholder"], "1");
        assert_eq!(trays[2]["tray_type"], "PA-CF");
        assert_eq!(trays[2]["tray_color"], "FFFFFFFF");
        assert_eq!(trays[3]["tray_type"], "PLA");
    }

    #[test]
    fn upstream_source_selection() {
        use Source::{CrealityCfs, EmptyLanes, HappyHare, Lanes};
        type Read<'a> = Option<(&'a [(usize, &'a str)], usize)>;
        fn read(input: Read<'_>) -> Option<(Vec<Slot>, usize)> {
            input.map(|(rows, max)| {
                (
                    rows.iter()
                        .map(|&(index, material)| Slot { index, material: material.into(), ..Default::default() })
                        .collect(),
                    max,
                )
            })
        }
        let check =
            |lanes: Read<'_>, hh: Read<'_>, cfs: Read<'_>, expected: (Source, &[(usize, &str)], usize, i32, i32)| {
                let hh_calls = Cell::new(0);
                let cfs_calls = Cell::new(0);
                let (source, slots, max) = select(
                    read(lanes),
                    || {
                        hh_calls.set(hh_calls.get() + 1);
                        read(hh)
                    },
                    || {
                        cfs_calls.set(cfs_calls.get() + 1);
                        read(cfs)
                    },
                );
                let slots: Vec<_> = slots.iter().map(|s| (s.index, s.material.as_str())).collect();
                assert_eq!((source, slots.as_slice(), max, hh_calls.get(), cfs_calls.get()), expected);
            };
        check(
            Some((&[(0, ""), (4, "PLA")], 7)),
            Some((&[(2, "PETG")], 2)),
            Some((&[(1, "ABS")], 1)),
            (Lanes, &[(0, ""), (4, "PLA")], 7, 0, 0),
        );
        for index in [2, 9] {
            check(
                Some((&[(0, ""), (7, "")], 7)),
                Some((&[(index, "PETG")], index)),
                None,
                (HappyHare, &[(index, "PETG")], index.max(7), 1, 0),
            );
        }
        check(Some((&[(0, ""), (7, "")], 7)), None, None, (EmptyLanes, &[], 7, 1, 1));
        check(Some((&[(7, "")], 7)), None, Some((&[(1, "ABS")], 3)), (CrealityCfs, &[(1, "ABS")], 3, 1, 1));
        check(None, Some((&[(4, "PETG")], 4)), None, (HappyHare, &[(4, "PETG")], 4, 1, 0));
        check(None, None, None, (Source::None, &[], 0, 1, 1));
    }
}
