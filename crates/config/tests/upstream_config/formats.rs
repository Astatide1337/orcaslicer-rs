use super::{strict, strings};
use orca_config::{DynamicConfig, Value};

// test_config.cpp:247
#[test]
fn loads_the_ini_filament_colour() {
    // tests/data/test_config/new_from_ini.ini
    let mut config = DynamicConfig::default();
    config.load_ini("filament_colour = #ABCD\n", &mut strict()).unwrap();
    assert_eq!(config.strings("filament_colour").unwrap(), ["#ABCD"]);
}

// test_config.cpp:698
#[test]
fn plugin_references_round_trip_through_json_as_strings() {
    let key = "slicing_pipeline_plugin";
    let refs = ["local_plugin;;inset", "cloud_plugin;550e8400-e29b-41d4-a716-446655440000;inset"];
    let mut config = DynamicConfig::new_from_defaults_keys(&[key]);
    config.set(key, Value::Strings(strings(&refs))).unwrap();
    let json = config.to_json("test_preset", "User", "1.0.0.0").unwrap();
    let document: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(document[key], serde_json::json!(refs));
    assert!(document.get("plugins").is_none());

    let mut reloaded = DynamicConfig::full_print_config();
    reloaded.load_json(json.as_bytes(), &mut strict(), true).unwrap();
    assert_eq!(reloaded.strings(key).unwrap(), refs);
}

// test_config.cpp:728
#[test]
fn preset_include_list_is_returned_as_header_metadata() {
    let json = br#"{"type":"machine","name":"P","instantiation":"true","include":["T start","T end"],"machine_end_gcode":"M84"}"#;
    let mut config = DynamicConfig::default();
    let mut substitutions = strict();
    let header = config.load_json(json, &mut substitutions, false).unwrap();
    assert_eq!(header["include"], r#"["T start","T end"]"#);
    assert!(!config.has("include"));
    assert!(substitutions.unrecognized_keys.is_empty());
    assert_eq!(config.string("machine_end_gcode"), Some("M84"));
}

// test_config.cpp:799
#[test]
fn plugin_references_survive_serialized_option_text() {
    let key = "slicing_pipeline_plugin";
    let refs =
        ["master_plugin;;header-stamp", "Sample Plugin;1f998ea9-0183-4cc5-957f-4eef659ba4e6;G-code Benchmark (.py)"];
    let mut config = DynamicConfig::full_print_config();
    config.set(key, Value::Strings(strings(&refs))).unwrap();
    let text = config.get(key).unwrap().serialize().unwrap();
    assert!(text.contains(r#""master_plugin;;header-stamp""#));

    let mut reloaded = DynamicConfig::full_print_config();
    reloaded.set_deserialize(key, &text, &mut strict()).unwrap();
    assert_eq!(reloaded.strings(key).unwrap(), refs);
}

// test_config.cpp:819
#[test]
fn parses_local_and_cloud_capability_references() {
    use orca_config::plugins::{CapabilityRef, parse_capability_ref};
    assert_eq!(
        parse_capability_ref("local_plugin;;post_process"),
        Some(CapabilityRef { name: "local_plugin", capability_name: "post_process", uuid: "" }),
    );
    assert_eq!(
        parse_capability_ref("cloud_plugin;550e8400-e29b-41d4-a716-446655440000;post_process"),
        Some(CapabilityRef {
            name: "cloud_plugin",
            capability_name: "post_process",
            uuid: "550e8400-e29b-41d4-a716-446655440000",
        }),
    );
}

// test_config.cpp:834
#[test]
fn rejects_malformed_capability_references() {
    use orca_config::plugins::parse_capability_ref;
    for input in ["", "plugin", "plugin;uuid", ";;capability", ";uuid;capability", "plugin;;", "plugin;uuid;"] {
        assert_eq!(parse_capability_ref(input), None, "{input}");
    }
}

// test_config.cpp:859
#[test]
fn manifests_resolve_scalar_and_vector_options_using_definition_metadata() {
    let mut config = DynamicConfig::new_from_defaults_keys(&["slicing_pipeline_plugin", "printer_agent"]);
    config.set("slicing_pipeline_plugin", Value::Strings(strings(&["sp"]))).unwrap();
    config.set("printer_agent", Value::String("agent".into())).unwrap();
    config.update_plugin_manifest(|name, kind| format!("{name};;{kind}")).unwrap();
    let refs = config.strings("plugins").unwrap();
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().any(|entry| entry == "sp;;slicing-pipeline"));
    assert!(refs.iter().any(|entry| entry == "agent;;printer-connection"));
}

// test_config.cpp:881
#[test]
fn manifests_skip_unset_options_and_deduplicate_resolved_references() {
    let mut config = DynamicConfig::new_from_defaults_keys(&["slicing_pipeline_plugin", "printer_agent"]);
    config.set("slicing_pipeline_plugin", Value::Strings(strings(&["x", "x"]))).unwrap();
    config.update_plugin_manifest(|name, kind| format!("{name};;{kind}")).unwrap();
    assert_eq!(config.strings("plugins").unwrap(), ["x;;slicing-pipeline"]);
}
