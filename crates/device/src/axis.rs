//! Machine axis status and movement protocol from DevAxis and DevAxisCtrl.

use serde::Serialize;
use serde_json::{Value, json};

use crate::{Device, DispatchError, Transport};

#[derive(Clone, Debug, Default, Serialize)]
pub struct AxisState {
    pub home_flags: i32,
    pub mqtt_home: bool,
    pub mqtt_move: bool,
}

impl AxisState {
    pub fn at_home(&self) -> [bool; 3] {
        [1, 2, 4].map(|bit| self.home_flags == 0 || self.home_flags & bit != 0)
    }

    pub(crate) fn apply(&mut self, print: &Value) {
        if let Some(value) = print["home_flag"].as_i64() {
            self.home_flags = value as i32;
        }
        if print.get("fun").is_some() {
            let bits = crate::inventory::hex(&print["fun"]).unwrap_or_default();
            self.mqtt_home = bits & (1 << 32) != 0;
            self.mqtt_move = bits & (1 << 38) != 0;
        }
    }
}

impl Device {
    pub fn home_axis<T: Transport>(
        &self,
        transport: &mut T,
        sequence: &mut i32,
        printing: bool,
    ) -> Result<(), DispatchError<T::Error>> {
        let id = sequence.to_string();
        let print = if self.status.axis.mqtt_home {
            json!({"command":"back_to_center", "sequence_id":id})
        } else {
            gcode(id, if printing { "G28 X\n" } else { "G28 \n" })
        };
        *sequence = sequence.wrapping_add(1);
        transport
            .publish(self.mode, &self.id, &json!({"print":print}).to_string(), 0, 0)
            .map_err(DispatchError::Transport)
    }

    pub fn move_axis<T: Transport>(
        &self,
        transport: &mut T,
        sequence: &mut i32,
        core_xy: bool,
        movement: AxisMove<'_>,
    ) -> Result<bool, DispatchError<T::Error>> {
        let AxisMove { name, unit, distance, speed } = movement;
        let id = sequence.to_string();
        let inverted = !core_xy && matches!(name, "Y" | "Z");
        let print = if self.status.axis.mqtt_move {
            let positive = distance > 0.0;
            json!({"command":"xyz_ctrl","axis":name,"dir":if positive != inverted { 1 } else { -1 },
                   "mode":i32::from(distance.abs() >= 10.0),"sequence_id":id})
        } else {
            let amount = if inverted { -distance } else { distance } * unit;
            let command = match name {
                "X" | "Y" | "Z" => format!(
                    "M211 S \nM211 X1 Y1 Z1\nM1002 push_ref_mode\nG91 \nG1 {name}{amount:.1} F{speed}\nM1002 pop_ref_mode\nM211 R\n"
                ),
                "E" => format!("M83 \nG0 {name}{amount:.1} F{speed}\n"),
                _ => return Ok(false),
            };
            gcode(id, &command)
        };
        *sequence = sequence.wrapping_add(1);
        transport
            .publish(self.mode, &self.id, &json!({"print":print}).to_string(), 0, 0)
            .map_err(DispatchError::Transport)?;
        Ok(true)
    }
}

pub struct AxisMove<'a> {
    pub name: &'a str,
    pub unit: f64,
    pub distance: f64,
    pub speed: i32,
}

fn gcode(id: String, text: &str) -> Value {
    json!({"command":"gcode_line","param":text,"sequence_id":id})
}
