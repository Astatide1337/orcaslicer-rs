//! tests/libslic3r/test_amf.cpp
use orca_project::load_amf;

/// The smallest AMF the loader accepts: one object holding one tetrahedron.
fn amf(object_metadata: &str) -> String {
    let vertex =
        |[x, y, z]: [u8; 3]| format!("<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>\n");
    let triangle = |[a, b, c]: [u8; 3]| format!("<triangle><v1>{a}</v1><v2>{b}</v2><v3>{c}</v3></triangle>\n");
    let vertices: String = [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]].map(vertex).concat();
    let triangles: String = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]].map(triangle).concat();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<amf unit=\"millimeter\">\n <object id=\"0\">\n  \
         {object_metadata}\n  <mesh>\n   <vertices>\n{vertices}</vertices>\n   <volume>\n{triangles}</volume>\n  \
         </mesh>\n </object>\n</amf>\n"
    )
}

fn with_dtd(declarations: &str, object_metadata: &str) -> String {
    amf(object_metadata).replacen("<amf", &format!("<!DOCTYPE amf [\n{declarations}\n]>\n<amf"), 1)
}

/// The names of the loaded objects, or None when the file is rejected.
fn load(test: &str, content: &str) -> Option<Vec<String>> {
    let path = std::env::temp_dir().join(format!("orca-amf-{}-{test}.amf", std::process::id()));
    std::fs::write(&path, content).unwrap();
    let loaded = load_amf(&path);
    std::fs::remove_file(&path).unwrap();
    loaded.ok().map(|(project, _)| project.model.objects.iter().map(|o| o.name.clone()).collect())
}

#[test]
fn object_metadata_without_a_type_is_rejected() {
    let with = load("typed", &amf("<metadata type=\"name\">tetra</metadata>"));
    assert_eq!(with, Some(vec!["tetra".into()]));
    assert_eq!(load("untyped", &amf("<metadata>tetra</metadata>")), None);
}

#[test]
fn an_entity_amplification_bomb_is_rejected() {
    let mut declarations = "<!ENTITY e1 \"AAAAAAAAAA\">".to_string();
    for level in 2..=7 {
        let body = format!("&e{};", level - 1).repeat(10);
        declarations += &format!("\n<!ENTITY e{level} \"{body}\">");
    }
    assert_eq!(load("bomb", &with_dtd(&declarations, "<metadata type=\"name\">&e7;</metadata>")), None);

    // One long entity referenced many times amplifies without nesting.
    let declarations = format!("<!ENTITY e \"{}\">", "A".repeat(100_000));
    let metadata = format!("<metadata type=\"name\">{}</metadata>", "&e;".repeat(10_000));
    assert_eq!(load("quadratic", &with_dtd(&declarations, &metadata)), None);
}

#[test]
fn an_ordinary_internal_entity_is_expanded() {
    let file = with_dtd("<!ENTITY name \"hello\">", "<metadata type=\"name\">&name;</metadata>");
    assert_eq!(load("entity", &file), Some(vec!["hello".into()]));
}
