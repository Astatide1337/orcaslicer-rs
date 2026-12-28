//! CustomGCode.hpp and CustomGCode.cpp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    ColorChange,
    PausePrint,
    ToolChange,
    Template,
    Custom,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub print_z: f64,
    pub kind: Type,
    pub extruder: u32,
    pub color: String,
    pub extra: String,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Undef,
    SingleExtruder,
    MultiAsSingle,
    MultiExtruder,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Info {
    pub mode: Mode,
    pub gcodes: Vec<Item>,
}
impl Info {
    pub fn check_mode(&mut self) {
        if self.mode != Mode::Undef {
            return;
        }
        self.mode = Mode::SingleExtruder;
        for item in &self.gcodes {
            match item.kind {
                Type::ToolChange => {
                    self.mode = Mode::MultiAsSingle;
                    return;
                }
                Type::ColorChange if item.extruder > 1 => self.mode = Mode::MultiExtruder,
                _ => {}
            }
        }
    }
    pub fn custom_tool_changes(&self, num_extruders: usize) -> Vec<(f64, u32)> {
        // The source preserves input order even for non-monotone Z.
        self.gcodes
            .iter()
            .filter(|g| g.kind == Type::ToolChange)
            .map(|g| (g.print_z, if g.extruder as usize > num_extruders { 1 } else { g.extruder }))
            .collect()
    }
}
