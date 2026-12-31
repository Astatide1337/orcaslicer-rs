//! A split model file may store several meshes, one per part.
//! Keep those rows out of the metadata DOM. Only consume numeric tags like the
//! ones of save::mesh, with any space around and at the end of them, as other
//! programs write it. Anything else uses the ordinary XML reader.
use super::*;

type Paint<'a> = (usize, usize, &'a str);
type Properties = Vec<(usize, orca_mesh::FaceProperty)>;

pub(super) struct Dense<'a> {
    pub cost: usize,
    pub xml: String,
    meshes: BTreeMap<usize, Mesh<'a>>,
}

pub(super) struct Mesh<'a> {
    paint: Vec<Paint<'a>>,
    properties: Properties,
    cost: usize,
    vertices: Vec<[f32; 3]>,
    faces: Vec<[i32; 3]>,
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r'])
}

/// A kind and maybe an area, as save::mesh writes a finite one.
fn written_property(value: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let (kind, area) = value.split_once(' ').map_or((value, None), |(k, a)| (k, Some(a)));
    matches!(kind, "1" | "2" | "3")
        && area.is_none_or(|a| {
            a.strip_prefix('-')
                .unwrap_or(a)
                .split_once('.')
                .is_some_and(|(whole, part)| digits(whole) && digits(part) && part.len() == 6)
        })
}

// A writer can interleave nonstandard attribute order with ordinary rows.
// Let XML validate these exceptions. Borrow only literal, unqualified values
// that require no entity expansion or whitespace normalization.
fn xml_triangle<'a>(
    line: &'a str,
    face: usize,
    left: &mut usize,
    paint: &mut Vec<Paint<'a>>,
    properties: &mut Properties,
) -> Option<[&'a str; 3]> {
    if !line.starts_with("<triangle ") || !line.ends_with("/>") || line.contains(['&', '\r', '\t']) {
        return None;
    }
    let doc = super::xml(line.as_bytes()).ok()?;
    let node = doc.root_element();
    if node.range() != (0..line.len()) || node.has_children() || node.namespaces().next().is_some() {
        return None;
    }
    let mut indices = [None; 3];
    let mut channels = [None; PAINT.len()];
    for attr in node.attributes() {
        let value = &line[attr.range_value()];
        match &line[attr.range_qname()] {
            "v1" => indices[0] = Some(value),
            "v2" => indices[1] = Some(value),
            "v3" => indices[2] = Some(value),
            "face_property" if written_property(value) => properties.push((face, face_property(value))),
            key => {
                let slot = PAINT.iter().position(|&k| k == key)?;
                if !written_paint(value) {
                    return None;
                }
                *left = left.checked_sub(value.len())?;
                channels[slot] = Some(value);
            }
        }
    }
    for (channel, code) in channels.into_iter().enumerate() {
        if let Some(code) = code {
            paint.push((face, channel, code));
        }
    }
    Some([indices[0]?, indices[1]?, indices[2]?])
}

fn written_paint(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
}

fn rows<'a, T: std::str::FromStr>(
    s: &'a str,
    fields: [&str; 3],
    left: &mut usize,
    mut extra: Option<(&mut Vec<Paint<'a>>, &mut Properties)>,
) -> Option<Vec<[T; 3]>> {
    let mut result = Vec::new();
    let mut numeric = false;
    let mut rest = trim(s);
    while !rest.is_empty() {
        *left = left.checked_sub(1)?;
        let (line, after) = rest.split_at(rest.find('>')? + 1);
        let name = fields[0].trim_start_matches('<').split(' ').next()?;
        rest = if line.ends_with("/>") {
            after
        } else {
            after.strip_prefix("</")?.strip_prefix(name)?.strip_prefix('>')?
        };
        rest = rest.trim_start_matches([' ', '\t', '\n', '\r']);
        if !line.starts_with(fields[0]) {
            let (paint, properties) = extra.as_mut()?;
            let [x, y, z] = xml_triangle(line, result.len(), left, paint, properties)?;
            result.push([x.parse().ok()?, y.parse().ok()?, z.parse().ok()?]);
            continue;
        }
        numeric = true;
        let line = line.strip_prefix(fields[0])?.strip_suffix('>')?;
        let line = line.strip_suffix('/').unwrap_or(line).trim_end_matches(' ').strip_suffix('"')?;
        let (x, rest) = line.split_once(fields[1])?;
        let (y, z) = rest.split_once(fields[2])?;
        let mut attrs = z.split("\" ");
        let z = attrs.next()?;
        // Keep channel order independent of XML order. Duplicates, unknown fields and
        // encoded values must pass through XML attribute and namespace checks.
        let mut seen = 0u16;
        let mut property = false;
        for attr in attrs {
            let (key, value) = attr.split_once("=\"")?;
            // face_property is written once, after all the paint.
            if property {
                return None;
            }
            let (paint, properties) = extra.as_mut()?;
            if key == "face_property" {
                if !written_property(value) {
                    return None;
                }
                properties.push((result.len(), face_property(value)));
                property = true;
                continue;
            }
            // Materials of other programs, which the original does not read.
            if let Some(i) = ["pid", "p1", "p2", "p3"].iter().position(|&k| k == key) {
                if seen & (1 << (12 + i)) != 0 || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                seen |= 1 << (12 + i);
                continue;
            }
            let channel = PAINT.iter().position(|&k| k == key)?;
            if seen & (1 << channel) != 0 {
                return None;
            }
            seen |= 1 << channel;
            if !written_paint(value) {
                return None;
            }
            *left = left.checked_sub(value.len())?;
            // Insert ahead of higher channels on this face. In the writer's
            // normal ascending order this always appends.
            let higher = ((seen & 0xfff) >> (channel + 1)).count_ones() as usize;
            paint.insert(paint.len() - higher, (result.len(), channel, value));
        }
        result.push([x.parse().ok()?, y.parse().ok()?, z.parse().ok()?]);
    }
    // Entirely nonstandard sections stay with the document reader.
    numeric.then_some(result)
}

impl<'a> Dense<'a> {
    pub fn extract(data: &'a [u8], available: usize) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        let mut xml = String::new();
        let mut meshes = BTreeMap::new();
        let mut left = available;
        let mut rest = text;
        while let Some((before, tail)) = rest.split_once("<mesh>") {
            let (body, after) = tail.split_once("</mesh>")?;
            xml.push_str(before);
            if let Some(mesh) = Mesh::parse(body, left) {
                left -= mesh.cost;
                meshes.insert(xml.len(), mesh);
                xml.push_str("<mesh></mesh>");
            } else {
                xml.push_str("<mesh>");
                xml.push_str(body);
                xml.push_str("</mesh>");
            }
            rest = after;
        }
        if meshes.is_empty() {
            return None;
        }
        xml.push_str(rest);
        // Every removed range must belong to an object's first mesh. A
        // literal tag in a comment, CDATA or nested extension cannot count.
        let doc = super::xml(xml.as_bytes()).ok()?;
        let root = doc.root_element();
        if !matches!(attr(root, "unit"), "" | "millimeter")
            || children(root, "resources")
                .flat_map(|r| children(r, "object"))
                .filter_map(|o| children(o, "mesh").next())
                .filter(|m| meshes.contains_key(&m.range().start))
                .count()
                != meshes.len()
        {
            return None;
        }
        Some(Self { xml, meshes, cost: available - left })
    }

    pub fn get(&self, object: Node<'_, '_>) -> Option<&Mesh<'a>> {
        self.meshes.get(&children(object, "mesh").next()?.range().start)
    }
}

impl<'a> Mesh<'a> {
    fn parse(body: &'a str, available: usize) -> Option<Self> {
        let (points, triangles) = trim(body).strip_prefix("<vertices>")?.split_once("</vertices>")?;
        let triangles = trim(triangles).strip_prefix("<triangles>")?.strip_suffix("</triangles>")?;
        let mut left = available;
        let vertices = rows::<f32>(points, ["<vertex x=\"", "\" y=\"", "\" z=\""], &mut left, None)?;
        if vertices.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let (mut paint, mut properties) = (Vec::new(), Vec::new());
        let extra = Some((&mut paint, &mut properties));
        let faces = rows(triangles, ["<triangle v1=\"", "\" v2=\"", "\" v3=\""], &mut left, extra)?;
        Some(Self { vertices, faces, paint, properties, cost: available - left })
    }

    pub fn geometry_cost(&self) -> usize {
        self.vertices.len() + self.faces.len()
    }

    pub fn shape(&self, budget: &mut usize) -> Result<Shape<'a>> {
        *budget = budget.checked_sub(self.cost).ok_or_else(bad)?;
        Ok(Shape {
            vertices: self.vertices.clone(),
            faces: self.faces.clone(),
            paint: self.paint.clone(),
            properties: self.properties.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r#"<model unit="millimeter"><resources><object id="1">
<mesh>
    <vertices>
     <vertex x="0" y="-0" z="0"/>
     <vertex x="1.23456789" y="0" z="3.4e-10"/>
     <vertex x="0" y="1" z="-3.5"/>
    </vertices>
    <triangles>
     <triangle v1="0" v2="1" v3="2"/>
    </triangles>
</mesh>
</object></resources></model>"#;

    fn read(xml: String) -> Project {
        let rel = br#"<Relationships><Relationship Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="model"/></Relationships>"#;
        let entries = [("_rels/.rels".to_owned(), rel.to_vec()), ("model".to_owned(), xml.into_bytes())].into();
        load(Path::new("project.3mf"), LoadStrategy::LOAD_MODEL, 0, Package { entries, slice_after_settings: false })
            .unwrap()
    }
    // Upstream test_3mf.cpp: a truncated split tree must not consume
    // another triangle's valid paint or another channel on the same face.
    #[test]
    fn malformed_paint_only_drops_the_damaged_facet() {
        let model = MODEL
            .replace(
                r#"<triangle v1="0" v2="1" v3="2"/>"#,
                r#"<triangle v1="0" v2="1" v3="2" paint_seam="4" paint_color="FFFFFFFFFFFFFFFF3"/>
     <triangle v1="2" v2="1" v3="0" paint_color="0C"/>"#,
            )
            .replace("</resources>", r#"</resources><build><item objectid="1"/></build>"#);
        for padding in [0, 1024 * 1024] {
            let p = read(model.replace("<resources>", &format!("<resources>{}", " ".repeat(padding))));
            assert_eq!(p.dropped_paint, [0]);
            let v = &p.model.objects[0].volumes[0];
            assert_eq!(v.mesh.indices().len(), 2);
            assert_eq!(v.seam_facets.get_triangle_as_string(0), "4");
            assert_eq!(v.mmu_segmentation_facets.get_triangle_as_string(0), "");
            assert_eq!(v.mmu_segmentation_facets.get_triangle_as_string(1), "0C");
        }
    }

    #[test]
    fn mixed_triangle_order_preserves_face_indices_and_checks_xml() {
        let row = r#"<triangle paint_color="0C" v1="2" v2="1" v3="0"/>"#;
        let mixed = MODEL.replace("</triangles>", &format!("{row}\n</triangles>"));
        let dense = Dense::extract(mixed.as_bytes(), 7).unwrap();
        let mesh = dense.meshes.values().next().unwrap();
        assert_eq!(mesh.faces, [[0, 1, 2], [2, 1, 0]]);
        assert_eq!(mesh.paint, [(1, 2, "0C")]);
        assert!(Dense::extract(mixed.as_bytes(), 6).is_none());
        for bad in [r#"v1="1" "#, r#"paint_color="4" "#, r#"x="0" "#] {
            let invalid = mixed.replace(row, &row.replace("v1=", &format!("{bad}v1=")));
            assert!(Dense::extract(invalid.as_bytes(), 100).is_none());
        }
    }

    #[test]
    fn dense_paint_preserves_channel_numbers_hex_codes_and_budget() {
        let attrs = PAINT.iter().map(|key| format!(" {key}=\"4\"")).collect::<String>();
        let input = MODEL.replace("v3=\"2\"", &format!("v3=\"2\"{attrs}"));
        let rows = Dense::extract(input.as_bytes(), 16).expect("writer paint layout");
        let mut budget = 31;
        let shape = rows.meshes.values().next().unwrap().shape(&mut budget).unwrap();
        assert_eq!(shape.paint, (0..12).map(|slot| (0, slot, "4")).collect::<Vec<_>>());
        assert_eq!(budget, 15);
        assert!(rows.meshes.values().next().unwrap().shape(&mut budget).is_err());
        assert!(Dense::extract(input.as_bytes(), 15).is_none());
        for bad in ["paint_color=\"4\" paint_color=\"4\"", "paint_seam=\"&#52;\"", "paint_seam=\"4\" extra=\"A\""] {
            let invalid = MODEL.replace("v3=\"2\"", &format!("v3=\"2\" {bad}"));
            assert!(Dense::extract(invalid.as_bytes(), 100).is_none());
        }
    }

    #[test]
    fn dense_face_properties_match_the_xml_reader() {
        for attrs in [
            "face_property=\"1\"",
            "face_property=\"2 0.250000\"",
            "paint_color=\"4\" paint_seam=\"8\" face_property=\"3 1234.567890\"",
            "face_property=\"1 -0.500000\"",
        ] {
            let input = MODEL.replace("v3=\"2\"", &format!("v3=\"2\" {attrs}"));
            let dense = Dense::extract(input.as_bytes(), 100).expect(attrs);
            let doc = xml(input.as_bytes()).unwrap();
            let object = doc.descendants().find(|n| n.has_tag_name("object")).unwrap();
            let (mut left, mut budget) = (100, 100);
            let expected = Shape::read(object, &PAINT, &mut left).unwrap();
            let actual = dense.meshes.values().next().unwrap().shape(&mut budget).unwrap();
            assert_eq!(actual.properties.len(), 1, "{attrs}");
            assert_eq!(actual.properties, expected.properties, "{attrs}");
            assert_eq!(actual.paint, expected.paint, "{attrs}");
            assert_eq!(budget, left, "{attrs}");
        }
        for bad in [
            "face_property=\"\"",
            "face_property=\"4\"",
            "face_property=\"2 \"",
            "face_property=\"2 1.5\"",
            "face_property=\"2 0.250000 1\"",
            "face_property=\"&#50;\"",
            "face_property=\"2\" face_property=\"2\"",
            "face_property=\"2\" paint_color=\"4\"",
            "face_property=\"2\" extra=\"A\"",
        ] {
            let input = MODEL.replace("v3=\"2\"", &format!("v3=\"2\" {bad}"));
            assert!(Dense::extract(input.as_bytes(), 100).is_none(), "{bad}");
        }
        let vertex = MODEL.replace("z=\"0\"/>", "z=\"0\" face_property=\"2\"/>");
        assert!(Dense::extract(vertex.as_bytes(), 100).is_none());
    }

    #[test]
    fn large_model_routes_each_part_to_its_own_numeric_rows() {
        let second = MODEL
            .split_once("<resources>")
            .unwrap()
            .1
            .split_once("</resources>")
            .unwrap()
            .0
            .replace("id=\"1\"", "id=\"2\"")
            .replace("1.23456789", "5");
        let model = MODEL.replace(
            "</resources>",
            &format!("{second}</resources><build><item objectid=\"1\"/><item objectid=\"2\"/></build>"),
        );
        let compact = Dense::extract(model.as_bytes(), 8).unwrap();
        assert_eq!(compact.xml.matches("<vertex ").count(), 0);
        assert_eq!(compact.cost, 8);
        // An ordinary XML part may precede or follow the compacted one.
        for mixed in [model.replace("1.23456789", "&#49;"), model.replace("x=\"5\"", "x=\"&#53;\"")] {
            let partial = Dense::extract(mixed.as_bytes(), 8).unwrap();
            assert_eq!(partial.cost, 4);
            assert_eq!(partial.xml.matches("<vertex ").count(), 3);
            let doc = xml(partial.xml.as_bytes()).unwrap();
            for obj in doc.descendants().filter(|n| n.has_tag_name("object")) {
                let original = &partial.xml[obj.range()];
                assert_eq!(partial.get(obj).is_some(), !original.contains("&#"));
            }
        }
        let hidden = model.replace(&second, &format!("<!--{second}-->"));
        assert!(Dense::extract(hidden.as_bytes(), 8).is_none());
        let small = read(model.clone());
        let large = read(model.replace("<resources>", &format!("<resources>{}", " ".repeat(1024 * 1024))));
        assert_eq!(large.model.objects.len(), 2);
        for (a, b) in small.model.objects.iter().zip(&large.model.objects) {
            assert_eq!(a.volumes[0].mesh.vertices(), b.volumes[0].mesh.vertices());
            assert_eq!(a.volumes[0].mesh.indices(), b.volumes[0].mesh.indices());
            assert_eq!(a.volumes[0].transform.matrix, b.volumes[0].transform.matrix);
        }
    }

    #[test]
    fn exact_rows_use_the_same_bits_and_expansion_budget_as_xml() {
        let dense = Dense::extract(MODEL.as_bytes(), 4).unwrap();
        assert!(Dense::extract(MODEL.as_bytes(), 3).is_none());
        let doc = xml(MODEL.as_bytes()).unwrap();
        let object = doc.descendants().find(|n| n.has_tag_name("object")).unwrap();
        let mut budget = 7;
        let expected = Shape::read(object, &PAINT, &mut budget).unwrap();
        assert_eq!(budget, 3);
        let mut budget = 7;
        let actual = dense.meshes.values().next().unwrap().shape(&mut budget).unwrap();
        assert_eq!(budget, 3);
        assert!(dense.meshes.values().next().unwrap().shape(&mut budget).is_err());
        let bits = |s: Shape<'_>| s.vertices.into_iter().map(|v| v.map(f32::to_bits)).collect::<Vec<_>>();
        assert_eq!(actual.faces, expected.faces);
        assert_eq!(bits(actual), bits(expected));
    }

    #[test]
    fn preserve_nonstandard_rows_and_markup_for_the_xml_reader() {
        for (from, to) in [
            ("millimeter", "inch"),
            ("<mesh>", "<!--<mesh>"),
            ("<mesh>", "<![CDATA[<mesh>"),
            ("<triangle ", "<triangle paint_color=\"12\" "),
            ("<triangle ", "<triangle face_property=\"2\" "),
            ("<vertex ", "<vertex x=\"2\" "),
            ("-3.5", "NaN"),
            ("-3.5", "&#49;"),
            ("-3.5", "1\u{b}"),
        ] {
            let input = MODEL.replace(from, to).replace(
                "</mesh>",
                match to {
                    "<!--<mesh>" => "</mesh>-->",
                    "<![CDATA[<mesh>" => "</mesh>]]>",
                    _ => "</mesh>",
                },
            );
            assert!(Dense::extract(input.as_bytes(), 100).is_none(), "{to}");
        }
    }

    #[test]
    fn other_layouts_read_like_the_document() {
        let row = r#"<triangle v1="0" v2="1" v3="2"/>"#;
        for changed in [
            MODEL.replace("\"/>", "\" />"),
            MODEL.replace("\n", ""),
            MODEL.replace("z=\"0\"/>", "z=\"0\"></vertex>").replace("v3=\"2\"/>", "v3=\"2\"></triangle>"),
            MODEL.replace(row, r#"<triangle v1="0" v2="1" v3="2" pid="1" p1="0" paint_seam="4" p3="2"/>"#),
        ] {
            let dense = Dense::extract(changed.as_bytes(), 100).expect(&changed);
            let mut shape = dense.meshes.values().next().unwrap().shape(&mut 100).unwrap();
            let doc = xml(changed.as_bytes()).unwrap();
            let object = doc.descendants().find(|n| n.tag_name().name() == "object").unwrap();
            let other = Shape::read(object, &PAINT, &mut 100).unwrap();
            assert_eq!(shape.vertices, other.vertices);
            assert_eq!(shape.faces, other.faces);
            assert_eq!(std::mem::take(&mut shape.paint), other.paint);
        }
        for broken in [
            MODEL.replace(row, r#"<triangle v1="0" v2="1" v3="2">"#),
            MODEL.replace(row, r#"<triangle v1="0" v2="1" v3="2"></vertex>"#),
            MODEL.replace(row, r#"<triangle v1="0" v2="1" v3="2" p1="0" p1="0"/>"#),
            MODEL.replace(row, r#"<triangle v1="0" v2="1" v3="2"/>text"#),
        ] {
            assert!(Dense::extract(broken.as_bytes(), 100).is_none(), "{broken}");
        }
    }
}
