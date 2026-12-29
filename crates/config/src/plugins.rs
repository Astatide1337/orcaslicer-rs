//! Capability references stored in printer and process configurations.

use crate::{ConfigError, DynamicConfig, Value};

/// A local or cloud plugin capability stored as `name;uuid;capability`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapabilityRef<'a> {
    pub name: &'a str,
    pub capability_name: &'a str,
    pub uuid: &'a str,
}

pub fn parse_capability_ref(value: &str) -> Option<CapabilityRef<'_>> {
    let (name, rest) = value.split_once(';')?;
    let (uuid, capability_name) = rest.split_once(';')?;
    (!name.is_empty() && !capability_name.is_empty()).then_some(CapabilityRef { name, capability_name, uuid })
}

impl DynamicConfig {
    /// Rebuild the manifest when the caller supplies a capability resolver.
    /// The resolver returns an empty reference for capabilities it cannot resolve.
    pub fn update_plugin_manifest(&mut self, resolve: impl Fn(&str, &str) -> String) -> Result<(), ConfigError> {
        let mut refs = Vec::new();
        for (key, option) in self.iter() {
            let Some(def) = self.def().get(key).filter(|def| !def.plugin_type.is_empty()) else { continue };
            let mut append = |name: &str| {
                if !name.is_empty() {
                    let reference = resolve(name, def.plugin_type);
                    if !reference.is_empty() && !refs.contains(&reference) {
                        refs.push(reference);
                    }
                }
            };
            if let Value::String(value) = &option.value {
                append(value);
            } else if option.is_vector() {
                for value in option.serialize_items()? {
                    append(&value);
                }
            }
        }
        self.set("plugins", Value::Strings(refs))
    }
}
