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
            /// Iteration order used by the C++ configuration hash.
            pub const DECLARATION_ORDER: &'static [&'static str] = &[$(stringify!($key),)*];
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
                let member = match key {
                    $(stringify!($key) => super::read(key, option).map(|v| self.$key = v),)*
                    _ => return Ok(false),
                };
                member.map(|()| true)
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($key: super::default_of(stringify!($key)),)* }
            }
        }

        impl super::StaticConfig for $name {
            fn keys() -> Vec<&'static str> {
                let mut keys = vec![$(stringify!($key),)*];
                keys.sort_unstable();
                keys
            }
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

/// The value of an option for the member `key`. A percentage does not fit a
/// plain number, although both are stored as one.
fn read<T: Field>(key: &str, option: &ConfigOption) -> Result<T, crate::ConfigError> {
    let def = crate::defs::PRINT_CONFIG.get(key).expect("members are generated from definitions");
    // An invalid list becomes empty. The original then still finds the default value in the memory behind it.
    let default = (option.is_vector() && option.is_empty()).then(|| def.default_option());
    let value = default.as_ref().unwrap_or(option);
    (option.option_type() == def.option_type)
        .then(|| T::read(&value.value))
        .flatten()
        .ok_or_else(|| crate::ConfigError::Configuration(format!("Assigning an incompatible type to {key}")))
}

fn default_of<T: Field>(key: &str) -> T {
    let def = crate::defs::PRINT_CONFIG.get(key).expect("members are generated from definitions");
    T::read(&def.default_option().value).expect("member type matches its definition")
}

/// Behaviour shared by the typed configurations.
pub trait StaticConfig: Default {
    /// The option names in alphabetical order.
    fn keys() -> Vec<&'static str>;
    fn option(&self, key: &str) -> Option<ConfigOption>;
    fn set(&mut self, key: &str, option: &ConfigOption) -> Result<bool, crate::ConfigError>;

    /// `apply(other, ignore_nonexistent = true)`
    fn apply(&mut self, other: &DynamicConfig) -> Result<(), crate::ConfigError> {
        for (key, option) in other.iter() {
            self.set(key, option)?;
        }
        Ok(())
    }
    /// The options of `other` that differ from the ones here. Numbers that are almost equal do not differ.
    fn diff(&self, other: &DynamicConfig) -> Result<Vec<&'static str>, crate::ConfigError> {
        let mut diff = vec![];
        for key in Self::keys() {
            if let (Some(mine), Some(theirs)) = (self.option(key), other.get(key))
                && !mine.equals(theirs)?
            {
                diff.push(key);
            }
        }
        Ok(diff)
    }
    /// `apply_only(other, keys, true)`
    fn apply_only(&mut self, other: &DynamicConfig, keys: &[&str]) -> Result<(), crate::ConfigError> {
        for key in keys {
            if let Some(option) = other.get(key) {
                self.set(key, option)?;
            }
        }
        Ok(())
    }
    /// `operator==`
    fn same(&self, other: &Self) -> bool {
        Self::keys().iter().all(|key| match (self.option(key), other.option(key)) {
            (Some(a), Some(b)) => a.equals(&b).unwrap_or(false),
            _ => false,
        })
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
    fn keys() -> Vec<&'static str> {
        let mut keys = [PrintObjectConfig::keys(), PrintRegionConfig::keys(), PrintConfig::keys()].concat();
        keys.sort_unstable();
        keys
    }

    fn option(&self, key: &str) -> Option<ConfigOption> {
        self.object.option(key).or_else(|| self.region.option(key)).or_else(|| self.print.option(key))
    }

    fn set(&mut self, key: &str, option: &ConfigOption) -> Result<bool, crate::ConfigError> {
        Ok(self.object.set(key, option)? || self.region.set(key, option)? || self.print.set(key, option)?)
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
        // What the reference reports for FullPrintConfig::defaults().keys().
        assert_eq!((n, FullPrintConfig::keys()[0]), (728, "accel_to_decel_enable"));
    }

    #[test]
    fn a_percentage_does_not_replace_a_number() {
        let mut full = FullPrintConfig::default();
        assert!(full.set("layer_height", &ConfigOption::from(Value::Percent(50.0))).is_err());
        assert_eq!(full.object.layer_height, 0.2);
        assert!(!full.set("no_such_option", &ConfigOption::from(Value::Percent(50.0))).unwrap());
    }
}
