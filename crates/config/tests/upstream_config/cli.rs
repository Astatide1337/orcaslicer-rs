use super::strings;
use orca_config::{ConfigOption, DynamicConfig, FloatOrPercent, Value, cli::CliArguments, defs::PRINT_AND_CLI};

fn read(args: &[&str]) -> (DynamicConfig, CliArguments) {
    let mut config = DynamicConfig::new(&PRINT_AND_CLI);
    let result = config.read_cli(&strings(args)).unwrap();
    (config, result)
}

// test_config.cpp:1140
#[test]
fn reads_values_and_collects_non_options() {
    let (config, result) = read(&["--nozzle-temperature", "210,190", "--reduce-crossing-wall=1", "model.3mf"]);
    assert_eq!(config.ints("nozzle_temperature").unwrap(), [210, 190]);
    assert_eq!(config.bool("reduce_crossing_wall"), Some(true));
    assert_eq!(result.extra, ["model.3mf"]);
    assert_eq!(result.keys, ["nozzle_temperature", "reduce_crossing_wall"]);
}

// test_config.cpp:1151, 1158, 1230, 1237, 1272, 1346, 1370
#[test]
fn rejects_invalid_values() {
    for args in [
        &["--nozzle-temperature", "nil"][..],
        &["--reduce-crossing-wall=maybe"],
        &["--filament-soluble=true,,1"],
        &["--filament-soluble=true,affirmative"],
        &["--top-shell-layers", "several"],
        &["--filament-soluble=1,maybe"],
        &["--filament-colour", "\"oops"],
    ] {
        assert!(DynamicConfig::default().read_cli(&strings(args)).is_err(), "{args:?}");
    }
}

// test_config.cpp:1165
#[test]
fn accepts_common_boolean_spellings() {
    for (values, expected) in [
        (["1", "true", "Yes", "on", "enabled", "TRUE", "oN"], true),
        (["0", "false", "No", "off", "disabled", "FALSE", "DiSaBlEd"], false),
    ] {
        for value in values {
            let (config, _) = read(&[&format!("--reduce-crossing-wall={value}")]);
            assert_eq!(config.bool("reduce_crossing_wall"), Some(expected), "{value}");
        }
    }
}

// test_config.cpp:1192, 1209, 1338, 1353
#[test]
fn reads_boolean_vectors() {
    for (args, expected) in [
        (&["--filament-soluble=true,no,1"][..], &[1, 0, 1][..]),
        (&["--filament-soluble=true", "--filament-soluble=off"], &[1, 0]),
        (&["--filament-soluble=1,0,1"], &[1, 0, 1]),
        (&["--filament-soluble"], &[1]),
    ] {
        assert_eq!(read(args).0.bools("filament_soluble").unwrap(), expected, "{args:?}");
    }
}

// test_config.cpp:1200
#[test]
fn trims_boolean_spellings() {
    let (config, _) = read(&["--reduce-crossing-wall= true ", "--filament-soluble= true , no ,1"]);
    assert_eq!(config.bool("reduce_crossing_wall"), Some(true));
    assert_eq!(config.bools("filament_soluble").unwrap(), [1, 0, 1]);
}

// test_config.cpp:1217
#[test]
fn reads_nil_alongside_boolean_spellings() {
    let (config, _) = read(&["--enable-overhang-speed=nil,yes,off"]);
    let option = config.get("enable_overhang_speed").unwrap();
    assert!(option.is_nil_at(0));
    let values = config.bools("enable_overhang_speed").unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(values[1..], [1, 0]);
}

// test_config.cpp:1246
#[test]
fn leaves_boolean_spellings_in_strings() {
    assert_eq!(read(&["--logfile=true"]).0.string("logfile"), Some("true"));
    assert_eq!(read(&["--filament-colour=on;off"]).0.strings("filament_colour").unwrap(), ["on", "off"]);
}

// test_config.cpp:1263
#[test]
fn bare_boolean_does_not_consume_the_next_argument() {
    let (config, result) = read(&["--reduce-crossing-wall", "model.3mf"]);
    assert_eq!(config.bool("reduce_crossing_wall"), Some(true));
    assert_eq!(result.extra, ["model.3mf"]);
}

// test_config.cpp:1279
#[test]
fn failed_deserialization_preserves_scalar_values() {
    for (value, input) in [
        (Value::Float(7.5), "abc"),
        (Value::Int(3), "abc"),
        (Value::Percent(40.), "abc%"),
        (Value::FloatOrPercent(FloatOrPercent { value: 0.4, percent: false }), "abc%"),
        (Value::Point([1., 2.]), "5,abc"),
        (Value::Point3([1., 2., 3.]), "5,6,abc"),
    ] {
        let mut option = ConfigOption::from(value.clone());
        assert!(!option.deserialize(input, false).unwrap(), "{input}");
        match (option.value, value) {
            (Value::Float(actual), Value::Float(expected)) | (Value::Percent(actual), Value::Percent(expected)) => {
                assert!((actual - expected).abs() <= 1e-9, "{input}: {actual}");
            }
            (Value::Int(actual), Value::Int(expected)) => assert_eq!(actual, expected),
            (Value::FloatOrPercent(actual), Value::FloatOrPercent(expected)) => {
                assert!((actual.value - expected.value).abs() <= 1e-9, "{input}: {actual:?}");
                assert_eq!(actual.percent, expected.percent);
            }
            (Value::Point(actual), Value::Point(expected)) => assert_eq!(actual, expected),
            (Value::Point3(actual), Value::Point3(expected)) => assert_eq!(actual, expected),
            _ => panic!("option type changed while parsing {input}"),
        }
    }
}

// test_config.cpp:1315
#[test]
fn valid_deserialization_updates_scalar_values() {
    let mut width = ConfigOption::from(Value::FloatOrPercent(FloatOrPercent { value: 0.4, percent: false }));
    assert!(width.deserialize("50%", false).unwrap());
    assert!(matches!(width.value, Value::FloatOrPercent(FloatOrPercent { value: 50., percent: true })));

    let mut point = ConfigOption::from(Value::Point([0., 0.]));
    assert!(point.deserialize("3x4", false).unwrap());
    assert!(matches!(point.value, Value::Point([3., 4.])));
}

// test_config.cpp:1328
#[test]
fn repeated_vectors_append_and_report_one_key() {
    let (config, result) = read(&["--nozzle-temperature", "210", "--nozzle-temperature", "190,200"]);
    assert_eq!(config.ints("nozzle_temperature").unwrap(), [210, 190, 200]);
    assert_eq!(result.keys, ["nozzle_temperature"]);
}

// test_config.cpp:1361
#[test]
fn splits_and_unescapes_string_vectors() {
    let (config, _) = read(&["--filament-colour", "#FF0000;\"a\\nb\";#00FF00"]);
    assert_eq!(config.strings("filament_colour").unwrap(), ["#FF0000", "a\nb", "#00FF00"]);
}

// test_config.cpp:1377
#[test]
fn reads_coordinate_pairs() {
    let (config, _) = read(&["--printable-area", "0x0,200x0,200x200,0x200"]);
    assert_eq!(config.points("printable_area"), [[0., 0.], [200., 0.], [200., 200.], [0., 200.]]);
}

// test_config.cpp:1391
#[test]
fn reads_log_file_path() {
    assert_eq!(read(&["--logfile", "orca.log"]).0.string("logfile"), Some("orca.log"));
}

// test_config.cpp:1399
#[test]
fn reads_nullable_vector_entries() {
    let (config, _) = read(&["--filament-retraction-length", "nil,2.5"]);
    let option = config.get("filament_retraction_length").unwrap();
    assert_eq!(option.len(), Some(2));
    assert!(option.is_nil_at(0));
    assert!(!option.is_nil_at(1));
    assert_eq!(config.floats("filament_retraction_length").unwrap()[1], 2.5);
}
