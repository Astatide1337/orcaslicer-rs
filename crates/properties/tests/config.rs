use orca_config::{
    DynamicConfig, Value,
    defs::{OptionDef, PRINT_CONFIG},
    escape::{escape_string, escape_strings, unescape_string, unescape_strings},
    placeholder::PlaceholderParser,
};
use proptest::{collection::vec, prelude::*, sample::Index};

/// Text with the characters that the formats treat in a special way.
fn text() -> impl Strategy<Value = String> {
    vec(prop_oneof![3 => any::<char>(), 4 => prop::sample::select(r#""\;,= %[]{}<>()'#:&"#.chars().collect::<Vec<_>>()), 1 => Just('\n'), 1 => Just('\r'), 6 => proptest::char::range('0', 'z')], 0..24)
        .prop_map(|v| v.into_iter().collect())
}
/// A template of the language of custom G-code, with mistakes.
fn template() -> impl Strategy<Value = String> {
    let word = prop::sample::select(vec![
        "{if ",
        "{elsif ",
        "{else}",
        "{endif}",
        "{",
        "}",
        "[",
        "]",
        "layer_height",
        "nozzle_diameter[0]",
        "temperature",
        "first_layer_temperature[",
        "layer_z",
        "1",
        "0",
        "-3.5",
        "1e400",
        "9999999999",
        "+",
        "-",
        "*",
        "/",
        "%",
        "==",
        "!=",
        "<",
        ">=",
        " and ",
        " or ",
        " not ",
        "!",
        "?",
        ":",
        "(",
        ")",
        ",",
        ";",
        "min(",
        "max(",
        "round(",
        "int(",
        "digits(",
        "zdigits(",
        "random(",
        "interpolate_table(",
        "size(",
        "empty(",
        "is_nil(",
        "local a = ",
        "global b = ",
        "a",
        "b",
        "\"text\"",
        "=~",
        "/^x.*/",
        "true",
        "false",
        "printer_model",
        "\n",
        "G1 X",
        "one_of(",
        "strlen",
        "\\",
    ]);
    vec(word, 0..24).prop_map(|v| v.concat())
}

proptest! {
    #[test]
    fn escaped_strings_come_back(items in vec(text(), 1..6)) {
        let mut out = vec![];
        prop_assert!(unescape_strings(&escape_strings(&items), &mut out));
        prop_assert_eq!(&out, &items);
        prop_assert_eq!(unescape_string(&escape_string(&items[0])), Some(items[0].clone()));
    }

    /// What an option writes it reads again without change, and no text makes it panic.
    #[test]
    fn options_read_what_they_write(option: Index, input in prop_oneof![text(), "-?[0-9]{1,12}(\\.[0-9]{0,9})?%?(,-?[0-9]{1,3}(\\.[0-9])?%?){0,4}", Just("nil".to_owned())]) {
        let def = *option.get(&PRINT_CONFIG.iter().collect::<Vec<&OptionDef>>());
        let mut value = def.default_option();
        if !matches!(value.deserialize(&input, false), Ok(true)) {
            return Ok(());
        }
        let Ok(written) = value.serialize() else { return Ok(()) };
        let mut again = def.default_option();
        prop_assert!(again.deserialize(&written, false).unwrap_or(false), "{} {written:?}", def.key);
        prop_assert_eq!(again.serialize().unwrap(), written, "{}", def.key);
    }

    #[test]
    fn templates_never_panic(text in template()) {
        let mut parser = PlaceholderParser::default();
        let mut config = DynamicConfig::default();
        config.insert("layer_height", Value::Float(0.2));
        config.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6]));
        config.insert("temperature", Value::Ints(vec![200]));
        parser.apply_config(&config);
        let first = parser.process(&text, 0, None, None, None);
        if !text.contains("random") {
            prop_assert_eq!(format!("{first:?}"), format!("{:?}", parser.process(&text, 0, None, None, None)));
        }
    }
}
