//! Option definitions, typed configs, presets and the placeholder parser.

pub mod bed;
pub mod cli;
pub mod cxx;
pub mod defs;
pub mod dynamic;
#[rustfmt::skip]
#[allow(clippy::upper_case_acronyms)]
pub mod enums;
pub mod error;
pub mod escape;
pub mod flush;
pub mod imex;
pub mod json;
pub mod keys;
pub mod legacy;
pub mod mixer;
pub mod nlohmann;
pub mod option;
pub mod placeholder;
pub mod platform;
pub mod plugins;
pub mod rules;
pub mod static_config;
pub mod text;
pub mod thumbnails;
mod validation;
pub mod variants;

pub use dynamic::{DynamicConfig, SubstitutionContext, SubstitutionRule};
pub use error::ConfigError;
pub use option::{ConfigOption, EnumMap, FloatOrPercent, OptionType, Value};
