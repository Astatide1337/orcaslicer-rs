//! Format/bbs_3mf.cpp, OrcaSlicer 2.5.5, AGPL-3.0.
use super::*;
use orca_config::cxx::format_g;
use std::io::Write;
const CONTENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
 <Default Extension="png" ContentType="image/png"/>
 <Default Extension="jpg" ContentType="image/jpeg"/>
 <Default Extension="jpeg" ContentType="image/jpeg"/>
 <Default Extension="json" ContentType="application/json"/>
 <Default Extension="gcode" ContentType="text/x.gcode"/>
</Types>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
</Relationships>"#;
const SLICE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <header>
    <header_item key="X-BBL-Client-Type" value="slicer"/>
    <header_item key="X-BBL-Client-Version" value="02.08.01.55"/>
    <header_item key="OrcaSlicer-Version" value="2.5.5"/>
  </header>
</config>
"#;
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}
fn transform(t: Transformation, precision: usize) -> String {
    (0..12).map(|i| format_g(t.matrix[i % 3][i / 3], precision)).collect::<Vec<_>>().join(" ")
}
fn meta(s: &mut String, indent: usize, key: &str, value: &str) {
    *s += &format!("{:indent$}<metadata key=\"{}\" value=\"{}\"/>\n", "", escape(key), escape(value));
}
fn config(s: &mut String, indent: usize, c: &DynamicConfig) -> Result<()> {
    for (key, v) in c.iter() {
        meta(s, indent, key, &v.serialize().map_err(|_| bad())?)
    }
    Ok(())
}
fn mesh(s: &mut String, v: &orca_model::ModelVolume, id: usize, uuid: &str) {
    use std::fmt::Write;
    *s += &format!("  <object id=\"{id}\"{uuid} type=\"model\">\n   <mesh>\n    <vertices>\n");
    for p in v.mesh.vertices() {
        let [x, y, z] = p.map(|x| format_g(x.into(), 9));
        writeln!(s, "     <vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>").unwrap();
    }
    *s += "    </vertices>\n    <triangles>\n";
    let masks = [&v.supported_facets, &v.seam_facets, &v.mmu_segmentation_facets, &v.fuzzy_skin_facets]
        .into_iter()
        .chain(&v.texture_displacement_facets)
        .zip(PAINT)
        .filter(|(a, _)| !a.is_empty())
        .collect::<Vec<_>>();
    for (j, [a, b, c]) in v.mesh.indices().iter().enumerate() {
        write!(s, "     <triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"").unwrap();
        for (mask, key) in &masks {
            let value = mask.get_triangle_as_string(j);
            if !value.is_empty() {
                write!(s, " {key}=\"{value}\"").unwrap()
            }
        }
        let prop = v.mesh.properties()[j];
        if prop.kind != orca_mesh::FaceType::Normal {
            write!(s, " face_property=\"{}", prop.kind as u8).unwrap();
            if prop.area != 0. {
                write!(s, " {:.6}", prop.area).unwrap()
            }
            s.push('"');
        }
        *s += "/>\n";
    }
    *s += "    </triangles>\n   </mesh>\n  </object>\n";
}
fn part(s: &mut String, v: &orca_model::ModelVolume, id: usize, flags: SaveStrategy) -> Result<()> {
    let ty = TYPES.iter().find(|t| t.1 == v.kind).ok_or_else(bad)?.0;
    let seam = ty.starts_with("precise_seam");
    *s += &format!("    <part id=\"{id}\" subtype=\"{}\">\n", if seam { "modifier_part" } else { ty });
    if !v.name.is_empty() {
        meta(s, 6, "name", &v.name)
    }
    let t = v.transform.compose(v.source.transform);
    let matrix = t.matrix.iter().flatten().map(|&x| format_g(x, 17)).collect::<Vec<_>>().join(" ");
    meta(s, 6, "matrix", &(matrix + " 0 0 0 1"));
    let src = &v.source;
    if !src.input_file.is_empty() {
        let path = if flags.contains(SaveStrategy::FULL_PATH_SOURCES) {
            &src.input_file
        } else {
            src.input_file.rsplit(['/', '\\']).next().unwrap_or_default()
        };
        meta(s, 6, "source_file", path);
        for (key, n) in [("source_object_id", src.object_idx), ("source_volume_id", src.volume_idx)] {
            meta(s, 6, key, &n.map_or_else(|| "-1".into(), |i| i.to_string()))
        }
        for (k, x) in ["source_offset_x", "source_offset_y", "source_offset_z"].into_iter().zip(src.mesh_offset) {
            meta(s, 6, k, &format_g(x, 17))
        }
        if src.from_inches {
            meta(s, 6, "source_in_inches", "1")
        }
        if src.from_meters {
            meta(s, 6, "source_in_meters", "1")
        }
    }
    if seam {
        meta(s, 6, "precise_seam_type", ty);
        for (k, x) in v.config.iter() {
            meta(s, 6, &format!("precise_seam_config:{k}"), &x.serialize().map_err(|_| bad())?)
        }
    } else {
        config(s, 6, &v.config)?
    }
    details(s, v, flags);
    *s += "      <mesh_stat edges_fixed=\"0\" degenerate_facets=\"0\" facets_removed=\"0\" facets_reversed=\"0\" backwards_edges=\"0\"/>\n    </part>\n";
    Ok(())
}
pub fn store_bbs_3mf(p: &Project, flags: SaveStrategy) -> Result<Vec<u8>> {
    if flags.contains(SaveStrategy::SECURE_CONTENT_EXT) {
        return Err(Error::new(io::ErrorKind::Unsupported, "secure content extension"));
    }
    let backup_save = flags.contains(SaveStrategy::BACKUP);
    let skip_model = flags.contains(SaveStrategy::SKIP_MODEL);
    let skip_static = flags.contains(SaveStrategy::SKIP_STATIC);
    let minimal = flags.contains(SaveStrategy::MINIMAL_PUBLISHED);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, data: &[u8]| -> Result<()> {
        if !safe(name) {
            return Err(bad());
        }
        zip.start_file(name, zip::write::SimpleFileOptions::default().large_file(flags.contains(SaveStrategy::ZIP64)))?;
        zip.write_all(data)
    };
    add("[Content_Types].xml", CONTENT.as_bytes())?;
    let mut emitted = std::collections::BTreeSet::new();
    for i in 1..=if skip_static { 0 } else { p.plates.len() } {
        for prefix in ["plate", "plate_no_light", "top", "pick"] {
            let path = format!("Metadata/{prefix}_{i}.png");
            if let Some(data) = p.parts.get(&path) {
                add(&path, data)?;
                emitted.insert(path);
            }
        }
    }
    let production = flags.contains(SaveStrategy::PRODUCTION_EXT);
    let split = flags.contains(SaveStrategy::SPLIT_MODEL);
    let uuid = |i: usize, s: &str| if production { format!(" p:UUID=\"{i:08x}-{s}\"") } else { String::new() };
    let header = model_header(production);
    let mut root = header.clone();
    if !minimal {
        root += " <metadata name=\"Application\">BambuStudio-02.08.01.55</metadata>\n <metadata name=\"OrcaSlicer\">2.5.5</metadata>\n <metadata name=\"BambuStudio:3mfVersion\">1</metadata>\n";
    }
    let mut fields = p.metadata.clone();
    if minimal {
        fields.remove("OrcaSlicer");
        fields.remove("bamboo_slicer:Version3mf");
    }
    fields.remove("Application");
    fields.remove("BambuStudio:3mfVersion");
    for k in [
        "Copyright",
        "CreationDate",
        "Description",
        "Designer",
        "DesignerCover",
        "DesignerUserId",
        "License",
        "ModificationDate",
        "Origin",
        "Title",
    ] {
        if matches!(k, "CreationDate" | "ModificationDate" | "DesignerUserId") {
            fields.insert(k.to_string(), String::new());
        } else {
            fields.entry(k.to_string()).or_default();
        }
    }
    for (k, value) in fields {
        root += &format!(" <metadata name=\"{}\">{}</metadata>\n", escape(&k), escape(&value));
    }
    root += " <resources>\n";
    let mut settings = format!("{XML}<config>\n");
    let mut groups = String::new();
    let mut build = String::new();
    let mut assemble = String::new();
    let mut subs = vec![];
    let mut object_ids = Vec::new();
    let mut next = 1;

    let mut shared = BTreeMap::<*const IndexedTriangleSet, (&orca_model::ModelVolume, usize, String)>::new();
    for (index, o) in p.model.objects.iter().enumerate() {
        if skip_model {
            break;
        }
        let backup = index + 1;
        let path = object_path(o, backup);
        let mut volumes = Vec::with_capacity(o.volumes.len());
        let mut has_shared = false;
        for (j, v) in o.volumes.iter().enumerate() {
            let key = std::sync::Arc::as_ptr(&v.mesh);
            if flags.contains(SaveStrategy::SHARE_MESH)
                && let Some((first, ref_id, source)) = shared.get(&key)
                && first.supported_facets == v.supported_facets
                && first.seam_facets == v.seam_facets
                && first.mmu_segmentation_facets == v.mmu_segmentation_facets
                && first.fuzzy_skin_facets == v.fuzzy_skin_facets
                && first.texture_displacement_facets == v.texture_displacement_facets
            {
                volumes.push((*ref_id, source.clone(), false));
                has_shared = true;
            } else {
                let volume_id = if backup_save { ((j + 1) << 16) | backup } else { next };
                if flags.contains(SaveStrategy::SHARE_MESH) {
                    shared.entry(key).or_insert((v, volume_id, path.clone()));
                }
                volumes.push((volume_id, path.clone(), true));
                next += 1;
            }
        }
        let id = if backup_save { backup } else { next };
        object_ids.push(id);
        let mut sub = String::new();
        if split {
            sub = header.clone() + " <metadata name=\"BambuStudio:3mfVersion\">1</metadata>\n <resources>\n"
        }
        settings += &format!("  <object id=\"{id}\" auto_drop=\"{}\">\n", o.auto_drop as u8);
        if !o.name.is_empty() {
            meta(&mut settings, 4, "name", &o.name)
        }
        config(&mut settings, 4, &o.config)?;
        let mut components = format!(
            "  <object id=\"{id}\"{} type=\"model\">\n   <components>\n",
            uuid(backup, if has_shared { "71cb-4c03-9d28-80fed5dfa1dc" } else { "61cb-4c03-9d28-80fed5dfa1dc" })
        );
        for (j, v) in o.volumes.iter().enumerate() {
            let code = (backup << 16) + j;
            let (volume_id, source, write_mesh) = &volumes[j];
            if *write_mesh && !backup_save {
                mesh(
                    if split { &mut sub } else { &mut root },
                    v,
                    *volume_id,
                    &uuid(code, "81cb-4c03-9d28-80fed5dfa1dc"),
                );
            }
            let target = if split { format!(" p:path=\"/{}\"", escape(source)) } else { String::new() };
            components += &format!(
                "    <component{target} objectid=\"{volume_id}\"{} transform=\"{}\"/>\n",
                uuid(code, "b206-40ff-9872-83e8017abed1"),
                transform(v.transform, 9)
            );
            part(&mut settings, v, *volume_id, flags)?;
        }
        if split {
            subs.push((path, sub + " </resources>\n <build/>\n</model>\n"))
        }
        groups += &components;
        groups += "   </components>\n  </object>\n";
        settings += "  </object>\n";
        for (j, i) in o.instances.iter().enumerate() {
            build += &format!(
                "  <item objectid=\"{id}\"{} transform=\"{}\" printable=\"{}\"/>\n",
                uuid(id, "b1ec-4553-aec9-835e5b724bb4"),
                transform(i.transform, 9),
                i.printable as u8
            );
            if let Some((t, d)) = i.assemble {
                assemble += &format!(
                    "   <assemble_item object_id=\"{id}\" instance_id=\"{j}\" transform=\"{}\" offset=\"{}\" />\n",
                    transform(t, 17),
                    d.map(|x| format_g(x, 17)).join(" ")
                )
            }
        }
        next += 1;
    }
    root += &groups;
    root += " </resources>\n <build";
    if build.is_empty() {
        root += "/>\n</model>\n";
    } else {
        if production {
            root += " p:UUID=\"2c7c17d8-22b5-4d84-8835-1976022ea369\""
        }
        root += ">\n";
        root += &build;
        root += " </build>\n</model>\n";
    }
    add(ROOT, root.as_bytes())?;
    if split {
        let mut rel = RELS.split(" <Relationship ").next().unwrap().to_string();
        for (i, (path, _)) in subs.iter().enumerate() {
            rel += &format!(
                " <Relationship Target=\"/{}\" Id=\"rel-{}\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\"/>\n",
                escape(path),
                i + 1
            )
        }
        rel += "</Relationships>";
        add("3D/_rels/3dmodel.model.rels", rel.as_bytes())?;
        for (path, data) in subs {
            if backup_save {
                break;
            }
            add(&path, data.as_bytes())?
        }
    }
    for plate in &p.plates {
        settings += "  <plate>\n";
        let keys = [
            "plater_id",
            "plater_name",
            "locked",
            "first_layer_print_sequence",
            "other_layers_print_sequence",
            "filament_map_mode",
            "filament_maps",
            "gcode_file",
            "thumbnail_file",
            "thumbnail_no_light_file",
            "top_file",
            "pick_file",
        ];
        for k in keys {
            if k == "gcode_file" && !flags.contains(SaveStrategy::WITH_GCODE) {
                continue;
            }
            if let Some(v) = plate.settings.get(k) {
                meta(&mut settings, 4, k, v)
            }
        }
        for (k, v) in &plate.settings {
            if !keys.contains(&k.as_str()) {
                meta(&mut settings, 4, k, v)
            }
        }
        for &(i, j) in &plate.objects_and_instances {
            if skip_model {
                break;
            }
            let instance = p.model.objects.get(i).and_then(|o| o.instances.get(j)).ok_or_else(bad)?;
            let identify = if flags.contains(SaveStrategy::USE_LOADED_ID) {
                instance.loaded_id.unwrap_or(instance.id.0)
            } else {
                instance.id.0
            };
            settings += "    <model_instance>\n";
            for (k, id) in [("object_id", object_ids[i]), ("instance_id", j), ("identify_id", identify)] {
                meta(&mut settings, 6, k, &id.to_string())
            }
            settings += "    </model_instance>\n";
        }
        settings += "  </plate>\n"
    }
    if !skip_model {
        settings += "  <assemble>\n";
        settings += &assemble;
        settings += "  </assemble>\n";
    }
    settings += "</config>\n";
    let mut heights = String::new();
    let mut brim = String::new();
    for (i, o) in p.model.objects.iter().enumerate() {
        let h = o.layer_height_profile.get();
        if h.len() >= 4 && h.len() % 2 == 0 {
            heights +=
                &format!("object_id={}|{}\n", i + 1, h.iter().map(|x| format!("{x:.6}")).collect::<Vec<_>>().join(";"))
        }
        if !o.brim_points.is_empty() {
            if brim.is_empty() {
                brim += "brim_points_format_version=0\n"
            }
            brim += &format!(
                "object_id={}|{}\n",
                i + 1,
                o.brim_points
                    .iter()
                    .flat_map(|b| b.pos.into_iter().chain([b.head_front_radius]))
                    .map(|x| format!("{x:.6}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
    }
    if !heights.is_empty() {
        add(HEIGHTS, heights.as_bytes())?
    }
    let mut ranges = String::new();
    for (index, o) in p.model.objects.iter().enumerate() {
        if o.layer_config_ranges.is_empty() {
            continue;
        }
        ranges += &format!("\n <object id=\"{}\">", index + 1);
        for ([lo, hi], c) in o.layer_config_ranges.iter() {
            ranges += &format!("\n  <range min_z=\"{}\" max_z=\"{}\">", format_g(*lo, 17), format_g(*hi, 17));
            for (k, v) in c.iter() {
                ranges += &format!(
                    "\n   <option opt_key=\"{}\">{}</option>",
                    escape(k),
                    escape(&v.serialize().map_err(|_| bad())?)
                )
            }
            ranges += "\n  </range>";
        }
        ranges += "\n </object>";
    }
    if !ranges.is_empty() {
        add(RANGES, format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<objects>{ranges}\n</objects>").as_bytes())?
    }
    if !brim.is_empty() {
        add(BRIM, brim.as_bytes())?
    }
    let code = codes(p);
    if !code.is_empty() {
        add(extras::CUSTOM, code.as_bytes())?
    }
    if !minimal {
        add(CONFIG, p.config.to_json("project_settings", "project", "02.08.01.55").map_err(|_| bad())?.as_bytes())?;
    }
    let mut counts = [0; 3];
    for preset in &p.presets {
        let count = &mut counts[preset.kind as usize];
        *count += 1;
        let name = format!("{}{count}.config", preset.kind.prefix());
        let json = preset.config.to_json(&preset.name, "project", &preset.version).map_err(|_| bad())?;
        add(&name, json.as_bytes())?;
        emitted.insert(name);
    }
    const GCODE_RELS: &str = "Metadata/_rels/model_settings.config.rels";
    if !skip_static && flags.contains(SaveStrategy::WITH_GCODE) {
        let mut links = String::new();
        let mut count = 0;
        for (name, data) in &p.parts {
            if name.starts_with("Metadata/") && name.ends_with(".gcode") {
                add(name, data)?;
                count += 1;
                links += &format!(
                    " <Relationship Target=\"/{}\" Id=\"rel-{count}\" Type=\"http://schemas.bambulab.com/package/2021/gcode\"/>\n",
                    escape(name)
                );
                let md5 = format!("{name}.md5");
                add(&md5, format!("{:X}", md5::compute(data)).as_bytes())?;
                emitted.insert(name.clone());
                emitted.insert(md5);
            }
        }
        if !links.is_empty() {
            let rels = format!(
                "{XML}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n{links}</Relationships>"
            );
            add(GCODE_RELS, rels.as_bytes())?;
        }
    }
    let mut svg_paths = std::collections::BTreeSet::new();
    for v in p.model.objects.iter().flat_map(|o| &o.volumes) {
        if let Some(svg) = v.emboss_shape.as_ref().and_then(|e| e.svg_file.as_ref())
            && !svg.path_in_3mf.is_empty()
            && let Some(data) = &svg.file_data
            && svg_paths.insert(svg.path_in_3mf.as_str())
        {
            add(&svg.path_in_3mf, data)?
        }
    }
    add(SETTINGS, settings.as_bytes())?;
    let cut = cuts(&p.model);
    if !cut.is_empty() {
        add(extras::CUT, cut.as_bytes())?
    }
    add(
        "Metadata/slice_info.config",
        if flags.intersects(SaveStrategy::WITH_SLICE_INFO | SaveStrategy::WITH_GCODE) {
            p.parts.get("Metadata/slice_info.config").map_or(SLICE.as_bytes(), Vec::as_slice)
        } else {
            SLICE.as_bytes()
        },
    )?;
    if !p.plates.is_empty() && !p.parts.contains_key("Metadata/filament_sequence.json") {
        let sequence = (1..=p.plates.len())
            .map(|i| format!(r#""plate_{i}":{{"nozzle_sequence":[],"optimal_assignment":[],"sequence":[]}}"#))
            .collect::<Vec<_>>()
            .join(",");
        add("Metadata/filament_sequence.json", format!("{{{sequence}}}").as_bytes())?;
    }
    for (name, data) in &p.parts {
        if emitted.contains(name)
            || name == GCODE_RELS
            || name == "Metadata/thumbnail.png"
            || name.starts_with("Metadata/plate_") && name.ends_with("_small.png")
            || svg_paths.contains(name.as_str())
            || matches!(
                name.as_str(),
                extras::CUT
                    | extras::CUSTOM
                    | CONFIG
                    | SETTINGS
                    | HEIGHTS
                    | RANGES
                    | BRIM
                    | "Metadata/slice_info.config"
            )
            || name.starts_with("3D/")
            || name == "[Content_Types].xml"
            || name == "_rels/.rels"
            || skip_static && (name.starts_with("Auxiliaries/") || name.ends_with(".png") || name.contains(".gcode"))
            || flags.contains(SaveStrategy::SKIP_AUXILIARY) && name.starts_with("Auxiliaries/")
            || !flags.contains(SaveStrategy::WITH_GCODE) && name.contains(".gcode")
        {
            continue;
        }
        add(name, data)?;
    }
    let rels = if emitted.contains("Metadata/plate_1.png") {
        RELS.replace("</Relationships>",concat!(
" <Relationship Target=\"/Metadata/plate_1.png\" Id=\"rel-2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail\"/>\n",
" <Relationship Target=\"/Metadata/plate_1.png\" Id=\"rel-4\" Type=\"http://schemas.bambulab.com/package/2021/cover-thumbnail-middle\"/>\n</Relationships>"))
    } else {
        RELS.into()
    };
    add("_rels/.rels", rels.as_bytes())?;
    Ok(zip.finish()?.into_inner())
}

fn details(s: &mut String, v: &orca_model::ModelVolume, flags: SaveStrategy) {
    use orca_model::{FontSource, HorizontalAlign, VerticalAlign};
    use std::fmt::Write;
    if let Some(e) = &v.emboss_shape {
        *s += "   <slic3rpe:shape ";
        if let Some(svg) = &e.svg_file
            && !svg.path_in_3mf.is_empty()
        {
            if !svg.path.is_empty() {
                let path = if flags.contains(SaveStrategy::FULL_PATH_SOURCES) {
                    &svg.path
                } else {
                    svg.path.rsplit(['/', '\\']).next().unwrap_or_default()
                };
                write!(s, "filepath=\"{}\" ", escape(path)).unwrap();
            }
            write!(s, "filepath3mf=\"{}\" ", escape(&svg.path_in_3mf)).unwrap();
        }
        write!(s, "scale=\"{}\" ", format_g(e.scale, 17)).unwrap();
        if !e.is_healed {
            *s += "unhealed=\"1\" "
        }
        write!(s, "depth=\"{}\" ", format_g(e.depth, 17)).unwrap();
        if e.use_surface {
            *s += "use_surface=\"1\" "
        }
        writeln!(s, "transform=\"{}\" />", transform(e.fix_3mf_transform.unwrap_or_default(), 17)).unwrap();
    }
    if let Some(t) = &v.text_configuration {
        let ty = match t.source {
            FontSource::Undefined => "undefined",
            FontSource::Windows => "wxFontDescriptor_Windows",
            FontSource::Linux => "wxFontDescriptor_Linux",
            FontSource::Mac => "wxFontDescriptor_MacOsX",
            FontSource::FilePath => "file_name",
        };
        write!(
            s,
            "   <slic3rpe:text text=\"{}\" style_name=\"{}\" font_descriptor=\"{}\" font_descriptor_type=\"{ty}\" ",
            escape(&t.text),
            escape(&t.name),
            escape(&t.path)
        )
        .unwrap();
        let f = &t.properties;
        for (k, x) in [("char_gap", f.char_gap), ("line_gap", f.line_gap)] {
            if let Some(x) = x {
                write!(s, "{k}=\"{x}\" ").unwrap()
            }
        }
        for (k, x) in [("line_height", Some(t.size_in_mm)), ("boldness", f.boldness), ("skew", f.skew)] {
            if let Some(x) = x {
                write!(s, "{k}=\"{}\" ", format_g(x.into(), 17)).unwrap()
            }
        }
        if f.per_glyph {
            *s += "per_glyph=\"1\" "
        }
        let h = match f.align.0 {
            HorizontalAlign::Left => "left",
            HorizontalAlign::Center => "center",
            HorizontalAlign::Right => "right",
        };
        let vertical = match f.align.1 {
            VerticalAlign::Top => "top",
            VerticalAlign::Center => "middle",
            VerticalAlign::Bottom => "bottom",
        };
        write!(s, "horizontal=\"{h}\" vertical=\"{vertical}\" ").unwrap();
        if let Some(n) = f.collection_number {
            write!(s, "collection=\"{n}\" ").unwrap()
        }
        for (k, x) in [("family", &f.family), ("face_name", &f.face_name), ("style", &f.style), ("weight", &f.weight)] {
            if let Some(x) = x {
                write!(s, "{k}=\"{}\" ", escape(x)).unwrap()
            }
        }
        *s += "/>\n";
    }
}
fn cuts(model: &Model) -> String {
    let mut s = String::new();
    for (i, o) in model.objects.iter().enumerate() {
        let Some(id) = &o.cut_id else { continue };
        if id.id == 0 {
            continue;
        }
        s += &format!(
            "\n <object id=\"{}\">\n  <cut_id id=\"{}\" check_sum=\"{}\" connectors_cnt=\"{}\"/>",
            i + 1,
            id.id,
            id.check_sum,
            id.connectors_cnt
        );
        let mut connectors = String::new();
        for (j, v) in o.volumes.iter().enumerate() {
            if let Some(c) = &v.cut_info {
                connectors += &format!(
                    "\n   <connector volume_id=\"{j}\" type=\"{}\" r_tolerance=\"{}\" h_tolerance=\"{}\"/>",
                    c.connector_type,
                    format_g(c.radius_tolerance.into(), 9),
                    format_g(c.height_tolerance.into(), 9)
                );
            }
        }
        if !connectors.is_empty() {
            s += &format!("\n  <connectors>{connectors}\n  </connectors>")
        }
        s += "\n </object>";
    }
    if s.is_empty() { s } else { format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<objects>{s}\n</objects>") }
}
fn codes(p: &Project) -> String {
    use orca_model::custom_gcode::{Mode, Type};
    let mut s = String::new();
    for (i, c) in &p.model.plates_custom_gcodes {
        s += &format!("\n<plate>\n<plate_info id=\"{}\"/>", i + 1);
        for l in &c.gcodes {
            let code = match l.kind {
                Type::PausePrint => p.config.string("machine_pause_gcode").unwrap_or_default(),
                Type::Template => p.config.string("template_custom_gcode").unwrap_or_default(),
                Type::ToolChange => "tool_change",
                _ => &l.extra,
            };
            s += &format!(
                "\n<layer top_z=\"{}\" type=\"{}\" extruder=\"{}\" color=\"{}\" extra=\"{}\" gcode=\"{}\"/>",
                format_g(l.print_z, 17),
                l.kind as u8,
                l.extruder as i32,
                escape(&l.color),
                escape(&l.extra),
                escape(code)
            );
        }
        let mode = match c.mode {
            Mode::SingleExtruder => "SingleExtruder",
            Mode::MultiAsSingle => "MultiAsSingle",
            _ => "MultiExtruder",
        };
        s += &format!("\n<mode value=\"{mode}\"/>\n</plate>");
    }
    if s.is_empty() {
        s
    } else {
        format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<custom_gcodes_per_layer>{s}\n</custom_gcodes_per_layer>")
    }
}

fn model_header(production: bool) -> String {
    let mut header = format!(
        "{XML}<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" xmlns:BambuStudio=\"http://schemas.bambulab.com/package/2021\""
    );
    if production {
        header +=
            " xmlns:p=\"http://schemas.microsoft.com/3dmanufacturing/production/2015/06\" requiredextensions=\"p\""
    }
    header += ">\n";
    header
}
fn object_path(o: &orca_model::ModelObject, backup: usize) -> String {
    format!("3D/Objects/{}_{backup}.model", o.name.replace(['/', '\\', ':'], "_"))
}

/// Return the relative filename and standalone ZIP for one backup object.
/// Pass the same one-based index as the corresponding BACKUP export.
pub fn save_object_mesh(object: &orca_model::ModelObject, backup: usize) -> Result<(String, Vec<u8>)> {
    if !(1..=65535).contains(&backup) || object.volumes.len() > 65535 {
        return Err(bad());
    }
    let path = object_path(object, backup);
    if !safe(&path) {
        return Err(bad());
    }
    let mut text = model_header(true) + " <metadata name=\"BambuStudio:3mfVersion\">1</metadata>\n <resources>\n";
    for (j, v) in object.volumes.iter().enumerate() {
        let id = ((j + 1) << 16) | backup;
        let code = (backup << 16) + j;
        mesh(&mut text, v, id, &format!(" p:UUID=\"{code:08x}-81cb-4c03-9d28-80fed5dfa1dc\""));
    }
    text += " </resources>\n <build/>\n</model>\n";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(&path, zip::write::SimpleFileOptions::default())?;
    zip.write_all(text.as_bytes())?;
    Ok((path, zip.finish()?.into_inner()))
}
