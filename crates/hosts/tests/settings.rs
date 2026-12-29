use orca_config::{
    DynamicConfig, Value,
    defs::PRINT_CONFIG,
    enums::{ConfigEnum, PrintHostType, PrinterTechnology},
};
use orca_hosts::{from_config, web_ui_url};

#[test]
fn selects_the_host_and_web_ui_from_a_printer_config() {
    let mut config = DynamicConfig::new(&PRINT_CONFIG);
    config.insert("print_host", Value::String("127.0.0.1".into()));
    assert_eq!(from_config(&config, "en_US").unwrap().name(), "OctoPrint");
    config.insert("host_type", Value::Enum(PrintHostType::Moonraker.to_i32()));
    assert_eq!(from_config(&config, "en_US").unwrap().name(), "Moonraker");
    config.insert("host_type", Value::Enum(PrintHostType::UltiMaker.to_i32()));
    assert!(from_config(&config, "en_US").is_err());
    config.insert("printer_technology", Value::Enum(PrinterTechnology::Sla.to_i32()));
    assert_eq!(from_config(&config, "en_US").unwrap().name(), "SL1Host");
    assert_eq!(web_ui_url(&config), "http://127.0.0.1");
    config.insert("print_host_webui", Value::String("https://127.0.0.1/ui".into()));
    assert_eq!(web_ui_url(&config), "https://127.0.0.1/ui");
}
