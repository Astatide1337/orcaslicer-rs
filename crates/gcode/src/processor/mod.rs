//! GCode/GCodeProcessor.cpp
mod planner;
pub use planner::{SpeedMove, TimeBlock, TimeMachine};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoveType {
    #[default]
    Noop,
    Retract,
    Unretract,
    Seam,
    ToolChange,
    ColorChange,
    PausePrint,
    CustomGCode,
    Travel,
    Wipe,
    Extrude,
}
impl MoveType {
    fn has_speed(self) -> bool {
        matches!(self, Self::Travel | Self::Wipe | Self::Extrude)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkipType {
    Timelapse,
    HeadWrapDetect,
    Other,
    #[default]
    None,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct MoveVertex {
    pub gcode_id: u32,
    pub kind: MoveType,
    pub role: Option<orca_toolpath::ExtrusionRole>,
    pub tool: u8,
    pub color: u8,
    pub position: [f32; 3],
    pub delta_e: f32,
    pub feedrate: f32,
    pub actual_feedrate: f32,
    pub width: f32,
    pub height: f32,
    pub mm3_per_mm: f32,
    pub travel_dist: f32,
    pub fan_speed: f32,
    pub temperature: f32,
    pub pressure_advance: f32,
    pub acceleration: f32,
    pub jerk: f32,
    pub time: [f32; 2],
    pub layer_duration: f32,
    pub layer_id: u32,
    pub internal_only: bool,
    pub object_label_id: Option<i32>,
    pub print_z: f32,
}
#[derive(Default)]
pub struct ProcessorResult {
    pub moves: Vec<MoveVertex>,
    pub skippable_time: [f32; 3],
}
