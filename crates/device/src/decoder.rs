//! Push-status restoration from Utils/json_diff.cpp.

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub(crate) struct PushDecoder {
    full: Value,
    restored: Value,
    settings: Value,
    decode_errors: u64,
}

impl PushDecoder {
    pub fn needs_snapshot(&self) -> bool {
        self.decode_errors > 5
    }

    pub fn configure(&mut self, settings: Value) {
        self.settings = settings;
        if !self.full.is_null() {
            self.restored.clone_from(&self.full);
            if self.settings.is_object() {
                overlay(&mut self.restored, &self.settings);
            }
        }
    }

    pub fn restore(&mut self, mut message: Value) -> Option<Value> {
        let print = &message["print"];
        if print["command"] != "push_status" {
            return Some(message);
        }
        match print["msg"].as_i64() {
            Some(1) => {
                if self.restored.is_null() {
                    self.decode_errors = self.decode_errors.saturating_add(1);
                    return None;
                }
                overlay(&mut self.restored, &message);
                self.decode_errors = 0;
                Some(self.restored.clone())
            }
            None | Some(0) => {
                self.full.clone_from(&message);
                if self.settings.is_object() {
                    overlay(&mut message, &self.settings);
                }
                self.restored.clone_from(&message);
                Some(message)
            }
            _ => Some(message),
        }
    }
}

pub(crate) fn overlay(target: &mut Value, patch: &Value) {
    if let (Some(target), Some(patch)) = (target.as_object_mut(), patch.as_object()) {
        for (key, value) in patch {
            overlay(target.entry(key.clone()).or_insert(Value::Null), value);
        }
    } else {
        target.clone_from(patch);
    }
}
