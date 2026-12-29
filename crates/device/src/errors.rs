//! Error replies, the action catalog of HMS.cpp and the commands behind DeviceErrorDialog's buttons.
use crate::status::int;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

/// Sequence numbers this program gives its own commands.
const OWN: std::ops::Range<i32> = 20000..30000;

/// What a printer answered to one of our commands.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// The code opens the error dialog. `action` carries the refused command when it can be repeated.
    Error { code: i32, action: Value },
    /// A message with the temperature it mentions.
    Notice(&'static str, Option<i32>),
}

const SOFT_CHAMBER: &str = "The chamber temperature is too high, which may cause the filament to soften. Please wait until the chamber temperature drops below %d℃. You may open the front door or enable fans to cool down.";
const SOFT_AMS: &str = "AMS temperature is too high, which may cause the filament to soften. Please wait until the AMS temperature drops below %d℃.";
const HOT_CHAMBER: &str = "The current chamber temperature or the target chamber temperature exceeds 45℃. In order to avoid extruder clogging, low temperature filament(PLA/PETG/TPU) is not allowed to be loaded.";
const LOW_FILAMENT: &str = "Low temperature filament(PLA/PETG/TPU) is loaded in the extruder. In order to avoid extruder clogging, it is not allowed to set the chamber temperature.";
const LOW_CHAMBER: &str = "When you set the chamber temperature below 40℃, the chamber temperature control will not be activated, and the target chamber temperature will automatically be set to 0℃.";

fn sequence(section: &Value) -> Option<i32> {
    section["sequence_id"].as_str()?.trim().parse().ok()
}

pub(crate) fn replies(message: &Value) -> Vec<Reply> {
    let mut found = vec![];
    let print = &message["print"];
    let own = sequence(print).is_some_and(|n| OWN.contains(&n));
    if let Some(command) = print["command"].as_str() {
        let errno = int(&print["errno"]);
        match (command, errno, int(&print["soft_temp"])) {
            ("ams_change_filament", Some(-2), Some(temp)) => found.push(Reply::Notice(SOFT_CHAMBER, Some(temp))),
            ("ams_change_filament", Some(-4), Some(temp)) => found.push(Reply::Notice(SOFT_AMS, Some(temp))),
            ("ams_change_filament", Some(-2), None) => found.push(Reply::Notice(HOT_CHAMBER, None)),
            ("set_ctt", Some(-2), _) if own => found.push(Reply::Notice(LOW_FILAMENT, None)),
            ("set_ctt", Some(-4), _) if own => found.push(Reply::Notice(LOW_CHAMBER, None)),
            _ => {}
        }
        if own && let Some(code) = int(&print["err_code"]).filter(|code| *code > 0) {
            let action = if print.get("err_index").is_some() { print.clone() } else { Value::Null };
            found.push(Reply::Error { code, action });
        }
    }
    let upgrade = &message["upgrade"];
    if sequence(upgrade).is_none_or(|n| OWN.contains(&n))
        && let Some(code) = int(&upgrade["err_code"]).filter(|code| *code > 0)
    {
        found.push(Reply::Error { code, action: Value::Null });
    }
    found
}

/// Which buttons and which picture belong to an error.
#[derive(Default)]
pub struct ErrorActions {
    entries: BTreeMap<String, (Vec<i32>, Option<String>)>,
}
impl ErrorActions {
    pub fn load(folder: &Path, model: &str) -> Option<Self> {
        let doc = fs::read_to_string(folder.join(format!("hms_action_{model}.json"))).ok()?;
        Some(Self::parse(&serde_json::from_str(&doc).ok()?, model))
    }
    pub fn parse(doc: &Value, model: &str) -> Self {
        let mut all = Self::default();
        for item in doc["data"].as_array().into_iter().flatten() {
            let (Some(code), Some(device)) = (item["ecode"].as_str(), item["device"].as_str()) else { continue };
            if device != "default" && device.to_ascii_uppercase() != model {
                continue;
            }
            let entry = all.entries.entry(code.to_ascii_uppercase()).or_default();
            // The first entry with a picture ends the search. Those before it add their buttons.
            if entry.1.is_none() {
                entry.0.extend(item["actions"].as_array().into_iter().flatten().filter_map(int));
                entry.1 = item["image"].as_str().map(str::to_owned);
            }
        }
        all
    }
    pub fn get(&self, error: i32) -> (&[i32], &str) {
        match self.entries.get(&format!("{:08X}", error as u32)) {
            Some((buttons, image)) => (buttons, image.as_deref().unwrap_or_default()),
            None => (&[], ""),
        }
    }
}

/// Repeats the refused command without the check that refused it.
pub(crate) fn proceed(mut action: Value) -> Option<Value> {
    action["command"].as_str().filter(|s| !s.is_empty())?;
    let index = action["err_index"].clone();
    match action["err_ignored"].as_array_mut() {
        Some(ignored) => ignored.push(index),
        None => action["err_ignored"] = json!([index]),
    }
    let removed = action["err_ignored"].as_array()?.iter().map(int).collect::<Option<Vec<_>>>()?;
    if !action["rm_idx"].is_array() {
        action["rm_idx"] = json!([]);
    }
    action["rm_idx"].as_array_mut()?.extend(removed.iter().map(|i| json!({"idx":i,"mode":0})));
    action["err_code"] = json!(0);
    Some(action)
}
/// Asks the printer not to report this error of a command again.
pub(crate) fn silence(action: &Value) -> Option<Value> {
    let command = action["command"].as_str()?;
    let mut ignored = action["err_ignored"].as_array().cloned().unwrap_or_default();
    ignored.push(json!(int(&action["err_index"])?));
    let removed = ignored.iter().filter_map(int).map(|i| json!({"idx":i,"mode":1})).collect::<Vec<_>>();
    Some(json!({"command":command,"err_ignored":ignored,"rm_idx":removed}))
}

#[test]
fn catalog_follows_the_original_search() {
    let doc = json!({"data":[
        {"ecode":"0300800a","device":"20P","actions":[9],"image":"no.png"},
        {"ecode":"0300800a","device":"093","actions":[2,6]},
        {"ecode":"0300800A","device":"default","actions":[5],"image":"a.png"},
        {"ecode":"0300800A","device":"default","actions":[11],"image":"b.png"}]});
    let actions = ErrorActions::parse(&doc, "093");
    assert_eq!(actions.get(0x0300_800A), (&[2, 6, 5][..], "a.png"));
    assert_eq!(actions.get(1), (&[][..], ""));
}
#[test]
fn replies_belong_to_our_commands() {
    let refused = json!({"print":{"command":"project_file","sequence_id":"20007","err_code":83918884,"err_index":3}});
    assert_eq!(replies(&refused), [Reply::Error { code: 83918884, action: refused["print"].clone() }]);
    assert!(replies(&json!({"print":{"command":"project_file","sequence_id":"3","err_code":5}})).is_empty());
    assert_eq!(replies(&json!({"upgrade":{"err_code":5}})).len(), 1);
    assert_eq!(
        replies(&json!({"print":{"command":"ams_change_filament","errno":-4,"soft_temp":50}})),
        [Reply::Notice(SOFT_AMS, Some(50))]
    );
    let again = proceed(refused["print"].clone()).unwrap();
    assert_eq!((&again["err_ignored"], &again["rm_idx"]), (&json!([3]), &json!([{"idx":3,"mode":0}])));
    assert_eq!(again["err_code"], 0);
    let quiet = silence(&json!({"command":"x","err_index":2,"err_ignored":[1]})).unwrap();
    assert_eq!(quiet["rm_idx"], json!([{"idx":1,"mode":1},{"idx":2,"mode":1}]));
    assert!(proceed(json!({"err_index":1})).is_none());
}
