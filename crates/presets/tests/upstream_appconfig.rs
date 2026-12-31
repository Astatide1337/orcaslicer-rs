//! tests/libslic3r/test_appconfig.cpp: the scenarios that go through loading and saving.
use orca_presets::AppConfig;
use serde_json::json;

#[test]
fn collision_volume_previews_are_opt_in_and_the_preference_is_retained() {
    let mut config = AppConfig::default();
    assert_eq!(config.settings["app"]["show_collision_volumes"], false);
    config.settings["app"]["show_collision_volumes"] = json!(true);
    let reloaded = AppConfig::parse(&config.encode(false).unwrap()).unwrap();
    assert_eq!(reloaded.settings["app"]["show_collision_volumes"], true);
}

#[test]
fn local_machine_replacements_survive_save_and_reload() {
    let mut machine = json!({"dev_name":"Test printer","dev_ip":"127.0.0.1:7125","printer_type":"test-model",
        "printer_agent_id":"moonraker","access_code":"new-key","ca_file":"new-ca.crt"});
    for (code, ca) in [("", ""), ("new-key", "new-ca.crt"), ("88888888", "")] {
        machine["access_code"] = json!(code);
        machine["ca_file"] = json!(ca);
        if ca.is_empty() {
            machine.as_object_mut().unwrap().remove("ca_file");
        }
        let mut config = AppConfig::default();
        config.settings["local_machines"] = json!({"127.0.0.1:7125": machine});
        let reloaded = AppConfig::parse(&config.encode(false).unwrap()).unwrap();
        assert_eq!(reloaded.settings["local_machines"]["127.0.0.1:7125"], machine);
    }
}

#[test]
fn local_machines_saved_without_an_agent_load_as_bambu_unless_keyed_by_address() {
    for agent in ["", r#""printer_agent_id": "","#] {
        let text = format!(
            r#"{{"local_machines": {{
                "01P00A000000001": {{{agent}"dev_ip": "192.168.1.20"}},
                "192.168.1.30:7125": {{{agent}"dev_ip": "192.168.1.30:7125"}},
                "192.168.1.31:7125": {{{agent}"dev_ip": "192.168.1.32"}},
                "voron": {{{agent}"dev_ip": "voron"}},
                "01P00A000000002": {{"printer_agent_id": "moonraker", "dev_ip": "192.168.1.40"}}}}}}"#
        );
        let config = AppConfig::parse(&text).unwrap();
        let agent = |id: &str| config.settings["local_machines"][id]["printer_agent_id"].clone();
        assert_eq!(agent("01P00A000000001"), "bbl");
        for id in ["192.168.1.30:7125", "192.168.1.31:7125", "voron"] {
            assert_eq!(agent(id), "");
        }
        assert_eq!(agent("01P00A000000002"), "moonraker");
    }
}

#[test]
fn remembered_checkbox_settings_retain_both_selections() {
    for value in ["0", "1"] {
        let config = AppConfig::parse(&format!(r#"{{"recent":{{"checkbox":"{value}"}}}}"#)).unwrap();
        assert_eq!(config.settings["recent"]["checkbox"], value);
    }
}

#[test]
fn a_configuration_without_the_checksum_line_loads() {
    for ending in ["", "\n"] {
        let config = AppConfig::parse(&format!(r#"{{"app":{{"k":"v"}}}}{ending}"#)).unwrap();
        assert_eq!(config.settings["app"]["k"], "v");
    }
}
