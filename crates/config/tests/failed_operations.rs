//! What an operation leaves behind when it fails, recorded with
//! oracle/config/operations.cpp.

use orca_config::{ConfigOption, Value};

fn ints(v: &[i32]) -> ConfigOption {
    ConfigOption::from(Value::Ints(v.to_vec()))
}

#[test]
fn a_failed_assignment_still_resizes() {
    let mut dst = ints(&[1, 2]);
    assert!(dst.set_at(&ints(&[]), 3, 0).is_err());
    assert_eq!(dst.serialize().unwrap(), "1,2,1,1");
    assert!(dst.set_range(&ints(&[7, 8, 9]), 2, 2).is_err());
    assert_eq!(dst.serialize().unwrap(), "1,2");
}

#[test]
fn overriding_a_scalar_reports_a_change_but_keeps_the_value() {
    let mut x = ConfigOption::from(Value::Int(1));
    assert!(x.apply_override(&ConfigOption::from(Value::Int(2)), &[]).unwrap());
    assert_eq!(x.serialize().unwrap(), "1");
}
