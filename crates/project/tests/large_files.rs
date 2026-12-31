//! The original reads files of any size. Ours only stops at sizes that no real file has.
use std::{io::Write, path::Path};

fn padded(name: &str, text: &str, at: &str, line: &str, bytes: usize) -> tempfile::TempPath {
    let mut file = tempfile::Builder::new().suffix(name).tempfile().unwrap();
    let place = text.find(at).unwrap() + at.len();
    file.write_all(&text.as_bytes()[..place]).unwrap();
    file.write_all(line.repeat(bytes / line.len()).as_bytes()).unwrap();
    file.write_all(&text.as_bytes()[place..]).unwrap();
    file.into_temp_path()
}

#[test]
fn step_files_can_be_large() {
    let text = include_str!("../examples/fixtures/cylinder.step");
    let path = padded(".step", text, "DATA;", "\n/* A comment that takes some space in the file. */", 20 << 20);
    let faces = |path: &Path| orca_project::load_step(path).unwrap().objects[0].volumes[0].mesh.indices().len();
    let small = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/cylinder.step");
    assert_eq!(faces(&path), faces(&small));
}

#[test]
fn models_can_have_millions_of_elements() {
    let text = "<amf><object id=\"0\"><mesh><vertices><vertex><coordinates><x>0</x><y>0</y><z>0</z></coordinates></vertex>\
        <vertex><coordinates><x>1</x><y>0</y><z>0</z></coordinates></vertex>\
        <vertex><coordinates><x>0</x><y>1</y><z>0</z></coordinates></vertex></vertices>\
        <volume><!-- not plain --><triangle><v1>0</v1><v2>1</v2><v3>2</v3></triangle></volume></mesh></object></amf>";
    // The comment sends the file to the document reader.
    let path = padded(".amf", text, "<amf>", "<a/>", 20 << 20);
    let (project, _) = orca_project::load_amf(&path).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(project.model.objects[0].volumes[0].mesh.indices().len(), 1);
}

/// Every node takes about 76 bytes, so without a limit a file of a few hundred kilobytes could take all memory.
#[test]
fn documents_have_a_limit() {
    let path = padded(".amf", "<amf></amf>", "<amf>", "<a/>", 31_000_000 * 4);
    assert!(orca_project::load_amf(&path).is_err());
}
