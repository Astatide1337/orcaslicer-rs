//! Filament-box status served by the Creality Moonraker API (Utils/CrealityCfs.cpp).
use std::collections::BTreeMap;

use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CrealityCfsSlot {
    pub slot: usize,
    pub material: String,
    pub color: String,
}

pub fn parse_creality_cfs_response(response: &str) -> Option<Vec<CrealityCfsSlot>> {
    let data: Value = serde_json::from_str(response)
        .or_else(|_| serde_json::from_slice(&without_comments(response).unwrap_or_default()))
        .ok()?;
    let details = &data["result"]["status"]["box"];
    details.as_object()?;
    let mut branded = BTreeMap::new();
    for row in details["same_material"].as_array().into_iter().flatten() {
        if let Some(id) = row[0].as_str().filter(|id| !id.is_empty())
            && let Some(kind) = row[3].as_str().filter(|kind| !kind.is_empty())
        {
            branded.entry(id).or_insert(kind);
        }
    }

    let mut slots = Vec::new();
    for unit in 1..=4 {
        let tray = &details[format!("T{unit}")];
        if tray["state"] != "connect" {
            continue;
        }
        for index in 0..4 {
            let id = tray["material_type"][index].as_str().unwrap_or_default();
            let material = match id {
                "000001" => Some("PLA"),
                "000002" => Some("ABS"),
                "000003" => Some("PETG"),
                "000004" => Some("TPU"),
                "000005" => Some("ASA"),
                "000006" => Some("PA"),
                "000007" => Some("PC"),
                "000008" => Some("PLA-CF"),
                "000009" => Some("PETG-CF"),
                "000010" => Some("PA-CF"),
                _ => branded.get(id).copied(),
            };
            let Some(material) = material else { continue };
            let color = tray["color_value"][index].as_str().unwrap_or_default();
            let color = if color.len() == 7 && color.starts_with('0') { &color[1..] } else { color };
            slots.push(CrealityCfsSlot {
                slot: (unit - 1) * 4 + index,
                material: material.into(),
                color: color.into(),
            });
        }
    }
    Some(slots)
}

/// nlohmann parses C and C++ comments in the Creality reply.
fn without_comments(text: &str) -> Option<Vec<u8>> {
    let mut input = text.bytes().peekable();
    let mut output = Vec::with_capacity(text.len());
    let mut in_string = false;
    while let Some(byte) = input.next() {
        match (in_string, byte, input.peek().copied()) {
            (true, b'\\', _) => {
                output.push(byte);
                output.push(input.next()?);
            }
            (_, b'"', _) => {
                in_string = !in_string;
                output.push(byte);
            }
            (false, b'/', Some(b'/')) => {
                input.next();
                while input.next().is_some_and(|byte| byte != b'\n') {}
                output.push(b'\n');
            }
            (false, b'/', Some(b'*')) => {
                input.next();
                loop {
                    if input.next()? == b'*' && input.peek() == Some(&b'/') {
                        input.next();
                        break;
                    }
                }
                output.push(b' ');
            }
            _ => output.push(byte),
        }
    }
    Some(output)
}
