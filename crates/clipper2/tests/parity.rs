// Expected records are emitted verbatim by the two oracle/clipper2 builds.
#[path = "../examples/clipper2_replay.rs"]
mod replay;

#[test]
fn cpp_fixtures() {
    let inputs = include_str!("cases.txt").lines();
    let expected = include_str!("expected.txt").lines();
    assert_eq!(inputs.clone().count(), expected.clone().count());
    for (i, (line, answer)) in inputs.zip(expected).enumerate() {
        assert_eq!(replay::replay(line), answer, "case {} {line}", i + 1);
    }
}

#[test]
fn point_layouts() {
    assert_eq!(size_of::<orca_clipper2::Point64>(), 16);
    assert_eq!(size_of::<orca_clipper2::z::Point64>(), 24);
}
