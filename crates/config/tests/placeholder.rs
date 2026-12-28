//! Reference answers from oracle/placeholder/run.sh generate.
#[path = "../examples/placeholder.rs"]
mod placeholder;

use orca_config::{
    DynamicConfig, Value,
    placeholder::{Context, PlaceholderParser},
};

#[test]
fn reference_answers() {
    let mut ctx = Context::default();
    for row in include_str!("placeholder.jsonl").lines() {
        let [request, expected]: [serde_json::Value; 2] = serde_json::from_str(row).unwrap();
        assert_eq!(placeholder::replay(&request, &mut ctx), expected, "{request}");
    }
}

#[test]
fn outputs_and_globals_persist_but_locals_expire() {
    let parser = PlaceholderParser::default();
    let mut ctx = Context::default();
    let mut outputs = DynamicConfig::default();
    outputs.insert("position", Value::Floats(vec![1., 2., 3.]));
    let script = "{local offset = 4;global height = position[2]+offset; position[2]=height}";
    assert_eq!(parser.process(script, 0, None, Some(&mut outputs), Some(&mut ctx)).unwrap(), "");
    assert_eq!(outputs.floats("position").unwrap(), &[1., 2., 7.]);
    assert_eq!(parser.process("{height}", 0, None, None, Some(&mut ctx)).unwrap(), "7");
    assert!(parser.process("{offset}", 0, None, None, Some(&mut ctx)).unwrap_err().contains("Not a variable name"));
}

#[test]
fn overrides_take_priority_without_mutating_the_parser() {
    let mut parser = PlaceholderParser::default();
    parser.external.insert("v", Value::Int(1));
    parser.config.insert("v", Value::Int(2));
    let mut overrides = DynamicConfig::default();
    overrides.insert("v", Value::Int(3));
    assert_eq!(parser.process("[v]{v}", 0, Some(&overrides), None, None).unwrap(), "33");
    assert_eq!(parser.process("[v]{v}", 0, None, None, None).unwrap(), "22");
}
