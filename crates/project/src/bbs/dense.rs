//! Split model files written by Orca often contain a single mesh.
//! Keep those rows out of the metadata DOM. Only consume the exact numeric
//! tags emitted by save::mesh. Anything else uses the ordinary XML reader.
use super::*;

type Paint<'a> = (usize, usize, &'a str);

pub(super) struct Dense<'a> {
    paint: Vec<Paint<'a>>,
    pub cost: usize,
    pub xml: String,
    offset: usize,
    vertices: Vec<[f32; 3]>,
    faces: Vec<[i32; 3]>,
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r'])
}

fn rows<'a, T: std::str::FromStr>(
    s: &'a str,
    fields: [&str; 3],
    left: &mut usize,
    mut paint: Option<&mut Vec<Paint<'a>>>,
) -> Option<Vec<[T; 3]>> {
    let mut result = Vec::new();
    for line in trim(s).split('\n') {
        *left = left.checked_sub(1)?;
        let line = trim(line).strip_prefix(fields[0])?.strip_suffix("\"/>")?;
        let (x, rest) = line.split_once(fields[1])?;
        let (y, z) = rest.split_once(fields[2])?;
        let mut attrs = z.split("\" ");
        let z = attrs.next()?;
        // Writer order is strictly increasing. Duplicates, unknown fields and
        // encoded values must pass through XML attribute and namespace checks.
        let mut next = 0;
        for attr in attrs {
            let (key, value) = attr.split_once("=\"")?;
            let channel = next + PAINT[next..].iter().position(|&k| k == key)?;
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()) {
                return None;
            }
            *left = left.checked_sub(value.len())?;
            paint.as_mut()?.push((result.len(), channel, value));
            next = channel + 1;
        }
        result.push([x.parse().ok()?, y.parse().ok()?, z.parse().ok()?]);
    }
    Some(result)
}

impl<'a> Dense<'a> {
    pub fn extract(data: &'a [u8], available: usize) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        let (before, body) = text.split_once("<mesh>")?;
        let (body, after) = body.split_once("</mesh>")?;
        let (points, triangles) = trim(body).strip_prefix("<vertices>")?.split_once("</vertices>")?;
        let triangles = trim(triangles).strip_prefix("<triangles>")?.strip_suffix("</triangles>")?;
        let mut left = available;
        let vertices = rows::<f32>(points, ["<vertex x=\"", "\" y=\"", "\" z=\""], &mut left, None)?;
        if vertices.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let mut paint = Vec::new();
        let faces = rows(triangles, ["<triangle v1=\"", "\" v2=\"", "\" v3=\""], &mut left, Some(&mut paint))?;
        let xml = format!("{before}<mesh></mesh>{after}");
        let offset = before.len();
        // A literal <mesh> inside a comment or CDATA must never become geometry.
        let doc = super::xml(xml.as_bytes()).ok()?;
        let root = doc.root_element();
        if !matches!(attr(root, "unit"), "" | "millimeter")
            || !children(root, "resources")
                .flat_map(|r| children(r, "object"))
                .filter_map(|o| children(o, "mesh").next())
                .any(|m| m.range().start == offset)
        {
            return None;
        }
        Some(Self { xml, offset, vertices, faces, paint, cost: available - left })
    }

    pub fn geometry_cost(&self) -> usize {
        self.vertices.len() + self.faces.len()
    }

    pub fn matches(&self, object: Node<'_, '_>) -> bool {
        children(object, "mesh").next().is_some_and(|m| m.range().start == self.offset)
    }

    pub fn shape(&self, budget: &mut usize) -> Result<Shape<'a>> {
        *budget = budget.checked_sub(self.cost).ok_or_else(bad)?;
        Ok(Shape {
            vertices: self.vertices.clone(),
            faces: self.faces.clone(),
            paint: self.paint.clone(),
            ..Shape::default()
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

    #[test]
    fn dense_paint_preserves_channel_numbers_hex_codes_and_budget() {
        let attrs = PAINT.iter().map(|key| format!(" {key}=\"4\"")).collect::<String>();
        let input = MODEL.replace("v3=\"2\"", &format!("v3=\"2\"{attrs}"));
        let rows = Dense::extract(input.as_bytes(), 16).expect("writer paint layout");
        let mut budget = 31;
        let shape = rows.shape(&mut budget).unwrap();
        assert_eq!(shape.paint, (0..12).map(|slot| (0, slot, "4")).collect::<Vec<_>>());
        assert_eq!(budget, 15);
        assert!(rows.shape(&mut budget).is_err());
        assert!(Dense::extract(input.as_bytes(), 15).is_none());
        for bad in ["paint_color=\"4\" paint_color=\"4\"", "paint_seam=\"&#52;\"", "paint_seam=\"4\" extra=\"A\""] {
            let invalid = MODEL.replace("v3=\"2\"", &format!("v3=\"2\" {bad}"));
            assert!(Dense::extract(invalid.as_bytes(), 100).is_none());
        }
    }

    #[test]
    fn large_model_routes_only_the_compacted_object_to_the_numeric_reader() {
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
        let read = |xml: String| {
            let rel = br#"<Relationships><Relationship Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="model"/></Relationships>"#;
            let entries = [("_rels/.rels".to_owned(), rel.to_vec()), ("model".to_owned(), xml.into_bytes())].into();
            load(
                Path::new("project.3mf"),
                LoadStrategy::LOAD_MODEL,
                0,
                Package { entries, slice_after_settings: false },
            )
            .unwrap()
        };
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
        let actual = dense.shape(&mut budget).unwrap();
        assert_eq!(budget, 3);
        assert!(dense.shape(&mut budget).is_err());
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
}
