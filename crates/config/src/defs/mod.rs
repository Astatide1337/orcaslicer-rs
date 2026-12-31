//! Definitions of all options: types, defaults, limits, labels and help.

#[rustfmt::skip]
mod table;

use crate::option::{ConfigOption, EnumMap, FloatOrPercent, OptionType, Value, Vec2d, Vec3d};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Special editors for an option (`ConfigOptionDef::GUIType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuiType {
    Undefined,
    IntEnumOpen,
    FloatEnumOpen,
    Color,
    SelectOpen,
    Slider,
    Legend,
    OneString,
    PluginPicker,
    PluginConfig,
    PrinterAgentSelect,
}

/// Least experienced user mode that shows an option (`ConfigOptionMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Simple,
    Advanced,
    Expert,
    Develop,
}

/// Printer technology an option applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Technology {
    Fff,
    Sla,
    Unknown,
    Any,
}

/// A default in constant form.
#[derive(Debug, Clone, Copy)]
pub enum DefaultValue {
    Float(f64),
    Floats(&'static [f64]),
    Int(i32),
    Ints(&'static [i32]),
    String(&'static str),
    Strings(&'static [&'static str]),
    Percent(f64),
    Percents(&'static [f64]),
    FloatOrPercent(FloatOrPercent),
    FloatsOrPercents(&'static [FloatOrPercent]),
    Point(Vec2d),
    Points(&'static [Vec2d]),
    Point3(Vec3d),
    Bool(bool),
    Bools(&'static [u8]),
    Enum(i32),
    Enums(&'static [i32]),
    PointsGroups(&'static [&'static [Vec2d]]),
    IntsGroups(&'static [&'static [i32]]),
}

impl DefaultValue {
    fn to_value(self) -> Value {
        match self {
            Self::Float(v) => Value::Float(v),
            Self::Floats(v) => Value::Floats(v.to_vec()),
            Self::Int(v) => Value::Int(v),
            Self::Ints(v) => Value::Ints(v.to_vec()),
            Self::String(v) => Value::String(v.into()),
            Self::Strings(v) => Value::Strings(v.iter().map(ToString::to_string).collect()),
            Self::Percent(v) => Value::Percent(v),
            Self::Percents(v) => Value::Percents(v.to_vec()),
            Self::FloatOrPercent(v) => Value::FloatOrPercent(v),
            Self::FloatsOrPercents(v) => Value::FloatsOrPercents(v.to_vec()),
            Self::Point(v) => Value::Point(v),
            Self::Points(v) => Value::Points(v.to_vec()),
            Self::Point3(v) => Value::Point3(v),
            Self::Bool(v) => Value::Bool(v),
            Self::Bools(v) => Value::Bools(v.to_vec()),
            Self::Enum(v) => Value::Enum(v),
            Self::Enums(v) => Value::Enums(v.to_vec()),
            Self::PointsGroups(v) => Value::PointsGroups(v.iter().map(|g| g.to_vec()).collect()),
            Self::IntsGroups(v) => Value::IntsGroups(v.iter().map(|g| g.to_vec()).collect()),
        }
    }
}

/// Definition of an option (`ConfigOptionDef`). Texts are English message ids.
#[derive(Clone, Debug)]
pub struct OptionDef {
    pub key: &'static str,
    pub option_type: OptionType,
    pub nullable: bool,
    /// Whether a new option takes nil. Some definitions disagree with [`Self::nullable`].
    pub default_nullable: bool,
    pub default: Option<DefaultValue>,
    pub gui_type: GuiType,
    pub gui_flags: &'static str,
    pub plugin_type: &'static str,
    pub label: &'static str,
    pub full_label: &'static str,
    pub technology: Technology,
    pub category: &'static str,
    pub tooltip: &'static str,
    pub sidetext: &'static str,
    pub cli: &'static str,
    pub cli_params: &'static str,
    /// Option that a percentage refers to.
    pub ratio_over: &'static str,
    pub multiline: bool,
    pub full_width: bool,
    pub is_code: bool,
    pub readonly: bool,
    pub height: i32,
    pub width: i32,
    pub min: f32,
    pub max: f32,
    pub max_literal: f64,
    pub mode: Mode,
    pub aliases: &'static [&'static str],
    pub shortcut: &'static [&'static str],
    pub enum_values: &'static [&'static str],
    pub enum_labels: &'static [&'static str],
    pub enum_map: Option<&'static EnumMap>,
}

/// `ConfigOptionDef::nocli`: the option has no command-line form.
const NO_CLI: &str = "~~~noCLI";

impl OptionDef {
    const EMPTY: Self = Self {
        key: "",
        option_type: OptionType::None,
        nullable: false,
        default_nullable: false,
        default: None,
        gui_type: GuiType::Undefined,
        gui_flags: "",
        plugin_type: "",
        label: "",
        full_label: "",
        technology: Technology::Unknown,
        category: "",
        tooltip: "",
        sidetext: "",
        cli: "",
        cli_params: "",
        ratio_over: "",
        multiline: false,
        full_width: false,
        is_code: false,
        readonly: false,
        height: -1,
        width: -1,
        min: f32::MIN,
        max: f32::MAX,
        max_literal: 1.0,
        mode: Mode::Simple,
        aliases: &[],
        shortcut: &[],
        enum_values: &[],
        enum_labels: &[],
        enum_map: None,
    };

    /// `create_default_option`: the default, or an empty value of the type.
    pub fn default_option(&self) -> ConfigOption {
        let value = self.default.map(DefaultValue::to_value).unwrap_or_else(|| self.empty_value());
        ConfigOption { value, nullable: self.default_nullable, enum_map: self.enum_map }
    }

    fn empty_value(&self) -> Value {
        match self.option_type {
            OptionType::Float => Value::Float(0.0),
            OptionType::Floats => Value::Floats(vec![]),
            OptionType::Int => Value::Int(0),
            OptionType::Ints => Value::Ints(vec![]),
            OptionType::None | OptionType::String => Value::String(String::new()),
            OptionType::Strings => Value::Strings(vec![]),
            OptionType::Percent => Value::Percent(0.0),
            OptionType::Percents => Value::Percents(vec![]),
            OptionType::FloatOrPercent => Value::FloatOrPercent(FloatOrPercent::default()),
            OptionType::FloatsOrPercents => Value::FloatsOrPercents(vec![]),
            OptionType::Point => Value::Point([0.0; 2]),
            OptionType::Points => Value::Points(vec![]),
            OptionType::Point3 => Value::Point3([0.0; 3]),
            OptionType::Bool => Value::Bool(false),
            OptionType::Bools => Value::Bools(vec![]),
            OptionType::Enum => Value::Enum(0),
            OptionType::Enums => Value::Enums(vec![]),
            OptionType::PointsGroups => Value::PointsGroups(vec![]),
            OptionType::IntsGroups => Value::IntsGroups(vec![]),
        }
    }

    /// Command-line names, without dashes.
    pub fn cli_args(&self) -> Vec<String> {
        match self.cli {
            NO_CLI => vec![],
            "" => vec![self.key.replace('_', "-")],
            cli => cli.split('|').map(str::to_string).collect(),
        }
    }

    /// `is_value_valid` with the default precision of 4 digits.
    pub fn is_value_valid(&self, value: f64) -> bool {
        if value.is_nan() {
            return self.nullable;
        }
        if self.min == 0.0 && value < 0.0 {
            return false;
        }
        let ep = 0.1f64.powf(4.0);
        let (min, max) = (f64::from(self.min), f64::from(self.max));
        (value - min).abs() < ep || (value - max).abs() < ep || (min <= value && value <= max)
    }
}

/// A set of option definitions, iterated in key order (`ConfigDef`).
#[derive(Debug)]
pub struct ConfigDef {
    by_key: BTreeMap<&'static str, &'static OptionDef>,
}

impl ConfigDef {
    fn new(sets: &[&'static [OptionDef]]) -> Self {
        Self { by_key: sets.iter().flat_map(|s| s.iter()).map(|d| (d.key, d)).collect() }
    }

    pub fn get(&self, key: &str) -> Option<&'static OptionDef> {
        self.by_key.get(key).copied()
    }

    pub fn has(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = &'static OptionDef> + '_ {
        self.by_key.values().copied()
    }

    /// The option by name, or the first option that lists the name as an alias.
    pub fn resolve(&self, key: &str) -> Option<&'static OptionDef> {
        self.get(key).or_else(|| self.iter().find(|d| d.aliases.contains(&key)))
    }
}

/// All print, filament and printer options (`print_config_def`).
pub static PRINT_CONFIG: LazyLock<ConfigDef> = LazyLock::new(|| ConfigDef::new(&[&table::PRINT]));
pub static CLI_ACTIONS: LazyLock<ConfigDef> = LazyLock::new(|| ConfigDef::new(&[&table::CLI_ACTIONS]));
pub static CLI_TRANSFORM: LazyLock<ConfigDef> = LazyLock::new(|| ConfigDef::new(&[&table::CLI_TRANSFORM]));
pub static CLI_MISC: LazyLock<ConfigDef> = LazyLock::new(|| ConfigDef::new(&[&table::CLI_MISC]));
/// Everything the command line accepts (`PrintAndCLIConfigDef`).
pub static PRINT_AND_CLI: LazyLock<ConfigDef> =
    LazyLock::new(|| ConfigDef::new(&[&table::PRINT, &table::CLI_ACTIONS, &table::CLI_TRANSFORM, &table::CLI_MISC]));
