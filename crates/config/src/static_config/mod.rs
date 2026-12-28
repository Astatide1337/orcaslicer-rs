//! Typed configurations for the slicing pipeline (`StaticPrintConfig` classes).
//!
//! The option names, order-independent, come from the reference headers; values
//! convert to and from [`ConfigOption`] by name.

#[rustfmt::skip]
mod fields;

pub use fields::{PrintConfig, PrintObjectConfig, PrintRegionConfig};

use crate::dynamic::DynamicConfig;
use crate::enums::ConfigEnum;
use crate::option::{ConfigOption, FloatOrPercent, Value, Vec2d, Vec3d};

/// A typed member of a static configuration.
trait Field: Sized {
    /// `None` when the option has a different type.
    fn read(value: &Value) -> Option<Self>;
    fn write(&self, value: &mut Value);
}

macro_rules! field {
    ($t:ty, $($variant:ident)|+) => {
        impl Field for $t {
            fn read(value: &Value) -> Option<Self> {
                match value {
                    $(Value::$variant(v) => Some(v.clone()),)+
                    _ => None,
                }
            }
            fn write(&self, value: &mut Value) {
                match value {
                    $(Value::$variant(v) => v.clone_from(self),)+
                    _ => unreachable!("member type matches its definition"),
                }
            }
        }
    };
}

field!(f64, Float | Percent);
field!(i32, Int);
field!(bool, Bool);
field!(String, String);
field!(FloatOrPercent, FloatOrPercent);
field!(Vec2d, Point);
field!(Vec3d, Point3);
field!(Vec<f64>, Floats | Percents);
field!(Vec<i32>, Ints | Enums);
field!(Vec<u8>, Bools);
field!(Vec<String>, Strings);
field!(Vec<FloatOrPercent>, FloatsOrPercents);
field!(Vec<Vec2d>, Points);
field!(Vec<Vec<Vec2d>>, PointsGroups);
field!(Vec<Vec<i32>>, IntsGroups);

impl<E: ConfigEnum> Field for E {
    fn read(value: &Value) -> Option<Self> {
        match value {
            Value::Enum(v) => E::from_i32(*v),
            _ => None,
        }
    }
    fn write(&self, value: &mut Value) {
        *value = Value::Enum(self.to_i32());
    }
}

macro_rules! static_config {
    ($(#[$doc:meta])* $name:ident { $($key:ident: $t:ty,)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone)]
        #[allow(non_snake_case)] // Members carry the names of their options.
        pub struct $name {
            $(pub $key: $t,)*
        }

        impl $name {
            pub const KEYS: &'static [&'static str] = &[$(stringify!($key),)*];

            /// The value of an option; `None` when it is not a member.
            pub fn option(&self, key: &str) -> Option<$crate::ConfigOption> {
                let mut option = $crate::defs::PRINT_CONFIG.get(key)?.default_option();
                match key {
                    $(stringify!($key) => super::Field::write(&self.$key, &mut option.value),)*
                    _ => return None,
                }
                Some(option)
            }

            /// Sets one member. Returns false when the option is not a member.
            pub fn set(&mut self, key: &str, option: &$crate::ConfigOption) -> Result<bool, $crate::ConfigError> {
                match key {
                    $(stringify!($key) => match super::Field::read(&option.value) {
                        Some(v) => self.$key = v,
                        None => return Err(super::incompatible(key)),
                    },)*
                    _ => return Ok(false),
                }
                Ok(true)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($key: super::default_of(stringify!($key)),)* }
            }
        }

        impl super::StaticConfig for $name {
            const KEYS: &'static [&'static str] = Self::KEYS;
            fn option(&self, key: &str) -> Option<$crate::ConfigOption> {
                self.option(key)
            }
            fn set(&mut self, key: &str, option: &$crate::ConfigOption) -> Result<bool, $crate::ConfigError> {
                self.set(key, option)
            }
        }
    };
}
use static_config;

fn incompatible(key: &str) -> crate::ConfigError {
    crate::ConfigError::Configuration(format!("Assigning an incompatible type to {key}"))
}

fn default_of<T: Field>(key: &str) -> T {
    let def = crate::defs::PRINT_CONFIG.get(key).expect("members are generated from definitions");
    T::read(&def.default_option().value).expect("member type matches its definition")
}

/// Behaviour shared by the typed configurations.
pub trait StaticConfig: Default {
    const KEYS: &'static [&'static str];
    fn option(&self, key: &str) -> Option<ConfigOption>;
    fn set(&mut self, key: &str, option: &ConfigOption) -> Result<bool, crate::ConfigError>;

    /// `apply(other, ignore_nonexistent = true)`
    fn apply(&mut self, other: &DynamicConfig) -> Result<(), crate::ConfigError> {
        for (key, option) in other.iter() {
            self.set(key, option)?;
        }
        Ok(())
    }
}

/// Object, region and print options together (`FullPrintConfig`).
#[derive(Debug, Clone, Default)]
pub struct FullPrintConfig {
    pub object: PrintObjectConfig,
    pub region: PrintRegionConfig,
    pub print: PrintConfig,
}

impl StaticConfig for FullPrintConfig {
    const KEYS: &'static [&'static str] = &[];

    fn option(&self, key: &str) -> Option<ConfigOption> {
        self.object.option(key).or_else(|| self.region.option(key)).or_else(|| self.print.option(key))
    }

    fn set(&mut self, key: &str, option: &ConfigOption) -> Result<bool, crate::ConfigError> {
        Ok(self.object.set(key, option)? || self.region.set(key, option)? || self.print.set(key, option)?)
    }
}

impl FullPrintConfig {
    pub fn keys() -> impl Iterator<Item = &'static str> {
        PrintObjectConfig::KEYS.iter().chain(PrintRegionConfig::KEYS).chain(PrintConfig::KEYS).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_survive_a_round_trip() {
        let full = FullPrintConfig::default();
        let mut n = 0;
        for key in FullPrintConfig::keys() {
            let option = full.option(key).unwrap();
            let expected = crate::defs::PRINT_CONFIG.get(key).unwrap().default_option();
            assert_eq!(format!("{:?}", option.value), format!("{:?}", expected.value), "{key}");
            n += 1;
        }
        // The count the reference reports for FullPrintConfig::defaults().keys().
        assert_eq!(n, 728);
    }
}
