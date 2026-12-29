//! Scenarios from the pinned tests/libslic3r/test_config.cpp.

use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};

#[path = "upstream_config/bed.rs"]
mod bed;
#[path = "upstream_config/cli.rs"]
mod cli;
#[path = "upstream_config/formats.rs"]
mod formats;
#[path = "upstream_config/settings.rs"]
mod settings;
#[path = "upstream_config/static_options.rs"]
mod static_options;
#[path = "upstream_config/variants.rs"]
mod variants;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).into()).collect()
}

fn strict() -> SubstitutionContext {
    SubstitutionContext::new(SubstitutionRule::Disable)
}

fn deserialize(config: &mut DynamicConfig, key: &str, text: &str) {
    config.set_deserialize(key, text, &mut strict()).unwrap();
}
