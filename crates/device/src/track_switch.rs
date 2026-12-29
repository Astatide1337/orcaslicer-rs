//! Filament Track Switch state from GUI/DeviceCore/DevFilaSwitch.cpp.

use serde::Serialize;
use serde_json::Value;

use crate::AmsInventory;

/// Input and output arrays are in the printer's B, A order.
#[derive(Clone, Debug, Default, Serialize)]
pub struct TrackSwitch {
    pub installed: bool,
    pub filament: [Option<bool>; 2],
    pub slots: [Option<(u8, u8)>; 2],
    pub extruders: [Option<i32>; 2],
    pub calibration: i32,
}

impl TrackSwitch {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn ready(&self, inventory: &AmsInventory) -> bool {
        self.installed
            && inventory
                .stations
                .values()
                .all(|station| station.extruders.contains(&true) && station.switch_input.is_some())
    }

    pub(crate) fn apply(&mut self, print: &Value) {
        if let Some(aux) = print.get("aux") {
            let installed = crate::inventory::hex(aux).is_some_and(|word| word & (1 << 29) != 0);
            if self.installed && !installed {
                self.reset();
            }
            self.installed = installed;
        }
        let Some(state) = print["device"].get("fila_switch") else { return };
        if let Some([a, b]) = pair(&state["in"]) {
            self.slots = [a, b].map(|word| (word != -1).then_some(((word >> 8) as u8, word as u8)));
        }
        if let Some([a, b]) = pair(&state["out"]) {
            self.extruders = [a, b].map(|word| (word != 14).then_some(word));
        }
        if let Some(value) = state.get("stat") {
            self.calibration = integer(value).unwrap_or_default();
        }
        if let Some(value) = state.get("info") {
            let occupied = integer(value).unwrap_or_default() & 1 != 0;
            // Both upstream inputs use bit zero.
            self.filament = [Some(occupied); 2];
        }
    }
}

fn integer(value: &Value) -> Option<i32> {
    value.as_i64().map(|value| value as i32)
}

fn pair(value: &Value) -> Option<[i32; 2]> {
    let [a, b] = value.as_array()?.as_slice() else { return None };
    Some([integer(a)?, integer(b)?])
}
