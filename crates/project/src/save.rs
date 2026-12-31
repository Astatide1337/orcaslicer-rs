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
pub(crate) const SLICE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <header>
    <header_item key="X-BBL-Client-Type" value="slicer"/>
    <header_item key="X-BBL-Client-Version" value="02.08.01.55"/>
    <header_item key="OrcaSlicer-Version" value="2.5.5"/>
  </header>
</config>
"#;
pub(crate) const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}
// xml_escape_double_quotes_attribute_value preserves whitespace through XML normalization.
fn double_quoted(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
        .replace('\r', "&#xD;")
        .replace('\n', "&#xA;")
        .replace('\t', "&#x9;")
}
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}
pub(super) fn transform(t: Transformation, precision: usize) -> String {
    (0..12).map(|i| format_g(t.matrix[i % 3][i / 3], precision)).collect::<Vec<_>>().join(" ")
}
fn meta(s: &mut String, indent: usize, key: &str, value: &str) {
    *s += &format!("{:indent$}<metadata key=\"{}\" value=\"{}\"/>\n", "", escape(key), escape(value));
}
fn field(key: &str, value: &str) -> String {
    format!(" <metadata name=\"{}\">{}</metadata>\n", escape(key), escape(value))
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
fn part(
    s: &mut String,
    v: &orca_model::ModelVolume,
    id: usize,
    flags: SaveStrategy,
    stack: Option<&str>,
) -> Result<()> {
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
    if let Some(path) = stack {
        meta(s, 6, "texture_displacement", path);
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
    let plates = if skip_static { &[][..] } else { &p.plates[..] };
    for (plate, i) in plates.iter().zip(1..) {
        let path = format!("Metadata/plate_{i}.png");
        if let (Some(small), Some(data)) = (&plate.small_thumbnail, p.parts.get(&path)) {
            add(&path, data)?;
            emitted.insert(path);
            add(&format!("Metadata/plate_{i}_small.png"), small)?;
        }
    }
    for i in 1..=plates.len() {
        for prefix in ["plate", "plate_no_light", "top", "pick"] {
            let path = format!("Metadata/{prefix}_{i}.png");
            if let Some(data) = p.parts.get(&path).filter(|_| !emitted.contains(&path)) {
                add(&path, data)?;
                emitted.insert(path);
            }
        }
    }
    let sliced = || plates.iter().zip(1..).filter_map(|(p, i)| Some((p.sliced.as_ref()?, i)));
    for (sliced, i) in sliced().filter(|s| !s.0.first_layer.is_empty()) {
        let path = format!("Metadata/plate_{i}.json");
        add(&path, sliced.first_layer.as_bytes())?;
        emitted.insert(path);
    }
    let production = flags.contains(SaveStrategy::PRODUCTION_EXT);
    let split = flags.contains(SaveStrategy::SPLIT_MODEL);
    let digits = if flags.contains(SaveStrategy::EXACT) { 17 } else { 9 };
    let uuid = |i: usize, s: &str| if production { format!(" p:UUID=\"{:08x}-{s}\"", i as u32) } else { String::new() };
    let header = model_header(production);
    let mut root = header.clone();
    const PROGRAM: &str = "Application";
    let mut fields = p.metadata.clone();
    if minimal {
        for k in [PROGRAM, "OrcaSlicer", "BambuStudio:3mfVersion", "bamboo_slicer:Version3mf"] {
            fields.remove(k);
        }
    } else {
        fields.insert(PROGRAM.into(), "BambuStudio-02.08.01.55".into());
        fields.insert("BambuStudio:3mfVersion".into(), "1".into());
    }
    fields.values_mut().for_each(|v| *v = unescape(v));
    for k in ["CreationDate", "ModificationDate", "DesignerUserId"] {
        fields.insert(k.into(), String::new());
    }
    // Reading undoes one more escape than XML itself, so these are escaped twice.
    for k in ["Copyright", "Description", "Designer", "DesignerCover", "License", "Origin", "Title"] {
        let value = fields.entry(k.into()).or_default();
        *value = escape(value);
    }
    fields.extend(p.new_metadata.iter().map(|(k, value)| (k.clone(), escape(value))));
    for (k, value) in fields {
        root += &field(&k, &value);
        if k == PROGRAM && !minimal {
            root += " <metadata name=\"OrcaSlicer\">2.5.5</metadata>\n";
        }
    }
    root += " <resources>\n";
    let mut stack_id = 0;
    let mut settings = format!("{XML}<config>\n");
    let mut groups = String::new();
    let mut build = String::new();
    let mut assemble = String::new();
    let mut own_fields = BTreeMap::new();
    if !minimal {
        own_fields.insert("BambuStudio:3mfVersion".to_string(), "1".to_string());
    }
    own_fields.extend(p.new_metadata.iter().map(|(k, value)| (k.clone(), escape(value))));
    let own_fields: String = own_fields.iter().map(|(k, value)| field(k, value)).collect();
    let mut subs = vec![];
    let mut object_ids = Vec::new();
    let mut next = 1;

    let mut shared = BTreeMap::<*const IndexedTriangleSet, (&orca_model::ModelVolume, usize, String)>::new();
    for (o, backup) in p.model.objects.iter().zip(backup_ids(&p.model)) {
        if skip_model {
            break;
        }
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
            sub = header.clone() + &own_fields + " <resources>\n"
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
                transform(v.transform, digits)
            );
            let stack = if let Some(data) = &v.displacement {
                stack_id += 1;
                Some(displacement::write(stack_id, data, &mut add)?)
            } else {
                None
            };
            part(&mut settings, v, *volume_id, flags, stack.as_deref())?;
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
                transform(i.transform, digits),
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
    add("3D/3dmodel.model", root.as_bytes())?;
    if split && !skip_model {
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
            "bed_type",
            "print_sequence",
            "first_layer_print_sequence",
            "other_layers_print_sequence",
            "other_layers_print_sequence_nums",
            "spiral_mode",
            "skirt_start_angle",
            "imex_parallel_mode",
            "imex_head_filament_map",
            "filament_map_mode",
            "filament_maps",
            "filament_volume_maps",
            "gcode_file",
            "thumbnail_file",
            "thumbnail_no_light_file",
            "top_file",
            "pick_file",
            "pattern_bbox_file",
        ];
        for k in keys {
            if k == "filament_maps" && plate.settings.get("filament_map_mode").is_none_or(|mode| mode == "Auto") {
                continue;
            }
            if k == "gcode_file" && !flags.contains(SaveStrategy::WITH_GCODE) {
                continue;
            }
            if let Some(v) = plate.settings.get(k) {
                if matches!(k, "imex_parallel_mode" | "imex_head_filament_map") {
                    if !(v.is_empty() || k == "imex_parallel_mode" && v == orca_config::imex::PRIMARY) {
                        settings += &format!("    <metadata key=\"{k}\" value=\"{}\"/>\n", double_quoted(v));
                    }
                } else {
                    meta(&mut settings, 4, k, v)
                }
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
            let identify = p.identify(i, j, flags.contains(SaveStrategy::USE_LOADED_ID)).ok_or_else(bad)?;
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
    let (heights, ranges, brim) = layer_data(&p.model)?;
    if !heights.is_empty() {
        add(HEIGHTS, heights.as_bytes())?
    }
    if !ranges.is_empty() {
        add(RANGES, ranges.as_bytes())?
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
    // The author did not choose to publish the presets that came with the project.
    for preset in p.presets.iter().filter(|_| !minimal) {
        let count = &mut counts[preset.kind as usize];
        *count += 1;
        let name = format!("{}{count}.config", preset.kind.prefix());
        let json = preset.config.to_json(&preset.name, "project", &preset.version).map_err(|_| bad())?;
        add(&name, json.as_bytes())?;
        emitted.insert(name);
    }
    const GCODE_RELS: &str = "Metadata/_rels/model_settings.config.rels";
    if !skip_static && flags.contains(SaveStrategy::WITH_GCODE) {
        let kept = p.parts.iter().filter(|(name, _)| name.starts_with("Metadata/") && name.ends_with(".gcode"));
        let mut files: BTreeMap<String, &Vec<u8>> = kept.map(|(name, data)| (name.clone(), data)).collect();
        files.extend(sliced().map(|(sliced, i)| (format!("Metadata/plate_{i}.gcode"), &sliced.gcode)));
        for (name, data) in &files {
            let path = format!("{name}.md5");
            add(&path, format!("{:X}", md5::compute(data)).as_bytes())?;
            emitted.insert(path);
        }
        let mut links = String::new();
        for ((name, data), count) in files.into_iter().zip(1..) {
            add(&name, data)?;
            links += &format!(
                " <Relationship Target=\"/{}\" Id=\"rel-{count}\" Type=\"http://schemas.bambulab.com/package/2021/gcode\"/>\n",
                escape(&name)
            );
            emitted.insert(name);
        }
        for (sliced, i) in sliced() {
            if let Some(statistics) = &sliced.statistics {
                let path = format!("Metadata/plate_{i}.statistics.json");
                add(&path, statistics.as_bytes())?;
                emitted.insert(path);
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
    let fresh = sliced().next().is_some();
    let info = p
        .parts
        .get("Metadata/slice_info.config")
        .filter(|_| !fresh && flags.intersects(SaveStrategy::WITH_SLICE_INFO | SaveStrategy::WITH_GCODE));
    match info {
        Some(info) => add("Metadata/slice_info.config", info)?,
        None => {
            let text = p.slice_info_text(flags.contains(SaveStrategy::USE_LOADED_ID));
            add("Metadata/slice_info.config", text.as_bytes())?;
        }
    }
    const SEQUENCE: &str = "Metadata/filament_sequence.json";
    if !p.plates.is_empty() && (fresh || !p.parts.contains_key(SEQUENCE)) {
        add(SEQUENCE, p.sequence_text().as_bytes())?;
        emitted.insert(SEQUENCE.into());
    }
    for (name, data) in &p.parts {
        if name.starts_with(displacement::DIR)
            || emitted.contains(name)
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
    let has_covers = !skip_static && !flags.contains(SaveStrategy::SKIP_AUXILIARY);
    let has_picture = emitted.contains(&format!("Metadata/plate_{}.png", p.export_plate.unwrap_or(0) + 1));
    let rels = RELS.replace("</Relationships>", &(cover_links(p, has_covers, has_picture) + "</Relationships>"));
    add("_rels/.rels", rels.as_bytes())?;
    Ok(zip.finish()?.into_inner())
}

/// Where other programs find a picture of the project: its own covers, or that of the plate.
fn cover_links(p: &Project, has_covers: bool, has_picture: bool) -> String {
    const COVER: &str = "Auxiliaries/.thumbnails/thumbnail_3mf.png";
    let shown = p.export_plate.unwrap_or(0) + 1;
    let has_small = p.plates.get(shown - 1).is_some_and(|p| p.small_thumbnail.is_some());
    let cover = |name: &str, usual: &str| {
        // Only names that begin with a slash can be those of a file.
        let name = p.metadata.get(name).map_or(usual, String::as_str).get(1..).unwrap_or_default().to_string();
        let own = has_covers && p.export_plate.is_none() && name.starts_with("Auxiliaries/");
        Some(name).filter(|n| own && n != COVER && p.parts.contains_key(n))
    };
    let whole = (has_covers && p.export_plate.is_none() && p.parts.contains_key(COVER)).then(|| COVER.to_string());
    let middle = cover("Thumbnail_Middle", "/Auxiliaries/.thumbnails/thumbnail_middle.png");
    let small = cover("Thumbnail_Small", "/Auxiliaries/.thumbnails/thumbnail_small.png");
    let plate = || has_picture.then(|| format!("Metadata/plate_{shown}.png"));
    let plate_small = (has_picture && has_small).then(|| format!("Metadata/plate_{shown}_small.png"));
    // The original forgets the space before the last of these.
    let indent = if small.is_none() && p.export_plate.is_none() { "" } else { " " };
    let mut out = String::new();
    for (indent, target, id, kind) in [
        (" ", whole.or_else(plate), 2, "openxmlformats.org/package/2006/relationships/metadata/thumbnail"),
        (" ", middle.or_else(plate), 4, "bambulab.com/package/2021/cover-thumbnail-middle"),
        (indent, small.or(plate_small), 5, "bambulab.com/package/2021/cover-thumbnail-small"),
    ] {
        if let Some(target) = target {
            out += &format!(
                "{indent}<Relationship Target=\"/{}\" Id=\"rel-{id}\" Type=\"http://schemas.{kind}\"/>\n",
                escape(&target)
            );
        }
    }
    out
}

/// `create_fix`: loading moves the middle of a mesh to the origin. The place with the inverse of this is the one before.
fn create_fix(previous: Option<Transformation>, v: &orca_model::ModelVolume) -> Transformation {
    let (min, max) = v.mesh.bounds();
    let center: [f64; 3] = std::array::from_fn(|i| (f64::from(max[i]) + f64::from(min[i])) / 2.);
    let mut fix = Transformation::default();
    fix.set_offset(center);
    match previous {
        None => fix,
        // `isApprox` with 1e-5 relative to an identity of 4 by 4, whose square is 4.
        Some(previous) if center.iter().map(|x| x * x).sum::<f64>() <= 4e-10 => previous,
        Some(previous) => previous.compose(fix),
    }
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
        writeln!(s, "transform=\"{}\" />", transform(create_fix(e.fix_3mf_transform, v), 17)).unwrap();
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
            double_quoted(&t.text),
            double_quoted(&t.name),
            double_quoted(&t.path)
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
/// `Model::get_object_backup_id`: the numbers of the objects in the names of their files. New objects come after all
/// others.
pub fn backup_ids(model: &Model) -> Vec<usize> {
    let mut used = std::collections::BTreeSet::new();
    // Twice the same number would make two files with one name.
    let mut own: Vec<_> =
        model.objects.iter().map(|o| o.backup_id.map(|id| id as usize).filter(|id| used.insert(*id))).collect();
    let mut next = used.last().map_or(1, |id| id + 1);
    for id in own.iter_mut().filter(|id| id.is_none()) {
        *id = Some(next);
        next += 1;
    }
    own.into_iter().flatten().collect()
}
fn object_path(o: &orca_model::ModelObject, backup: usize) -> String {
    format!("3D/Objects/{}_{backup}.model", o.name.replace(['/', '\\', ':'], "_"))
}

/// Return the relative filename and standalone ZIP for one backup object.
/// `backup` is its number in `backup_ids`.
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

pub(super) fn layer_data(model: &Model) -> Result<(String, String, String)> {
    let mut heights = String::new();
    let mut brim = String::new();
    for (i, o) in model.objects.iter().enumerate() {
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
    let mut ranges = String::new();
    for (index, o) in model.objects.iter().enumerate() {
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
        ranges = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<objects>{ranges}\n</objects>");
    }
    Ok((heights, ranges, brim))
}

#[test]
fn saved_plates_reopen_with_their_own_settings_and_gcodes() {
    use orca_model::custom_gcode::{Info, Item, Mode, Type};
    let settings = |pairs: &[(&str, &str)]| Plate {
        settings: pairs.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())).collect(),
        ..Plate::default()
    };
    let plates = vec![
        settings(&[
            ("plater_id", "1"),
            ("bed_type", "Textured PEI Plate"),
            ("print_sequence", "by object"),
            ("spiral_mode", "true"),
            ("first_layer_print_sequence", "2 1"),
            ("filament_map_mode", "Manual"),
            ("filament_maps", "2 1"),
        ]),
        settings(&[
            ("plater_id", "2"),
            ("bed_type", "Cool Plate"),
            ("print_sequence", "by layer"),
            ("spiral_mode", "false"),
            ("other_layers_print_sequence", "2 5 1 2"),
            ("other_layers_print_sequence_nums", "1"),
        ]),
    ];
    let codes = |print_z, kind, extra: &str| Info {
        mode: Mode::MultiAsSingle,
        gcodes: vec![Item { print_z, kind, extruder: 1, color: String::new(), extra: extra.into() }],
    };
    let mut project = Project { plates, ..Project::default() };
    let gcodes = [codes(1.4, Type::PausePrint, "insert nut"), codes(3.2, Type::Custom, "M117 plate 2")];
    project.model.plates_custom_gcodes = (0..).zip(gcodes).collect();

    // The flags of the window's save.
    let data = store_bbs_3mf(&project, SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH).unwrap();
    let path = std::env::temp_dir().join(format!("orca-plate-settings-{}.3mf", std::process::id()));
    std::fs::File::create_new(&path).unwrap().write_all(&data).unwrap();
    let loaded = crate::load_bbs_3mf(&path, LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG);
    std::fs::remove_file(&path).unwrap();
    let loaded = loaded.unwrap();

    assert_eq!(loaded.plates.len(), 2);
    for (saved, reopened) in project.plates.iter().zip(&loaded.plates) {
        for (key, value) in &saved.settings {
            assert_eq!(reopened.settings.get(key), Some(value), "{key}");
        }
    }
    // Neither plate picks up a setting that only the other one has.
    assert!(!loaded.plates[0].settings.contains_key("other_layers_print_sequence"));
    assert!(!loaded.plates[1].settings.contains_key("first_layer_print_sequence"));
    assert!(!loaded.plates[1].settings.contains_key("filament_maps"));
    assert_eq!(loaded.model.plates_custom_gcodes, project.model.plates_custom_gcodes);
}

#[test]
fn native_emboss_descriptor_survives_xml_attribute_normalization() {
    use orca_model::FontSource;

    let mut model = Model::default();
    let part = model.add_object().add_volume(IndexedTriangleSet::default(), orca_model::ModelVolumeType::ModelPart);
    let descriptor =
        "3;93;0;0;-1;<plist>\n<dict>\t<key>NSFontNameAttribute</key>\r<string>A & B</string></dict>\n</plist>";
    part.text_configuration = Some(orca_model::TextConfiguration {
        source: FontSource::Mac,
        name: "Text\tstyle".into(),
        path: descriptor.into(),
        properties: orca_model::FontProperties {
            collection_number: Some(2),
            face_name: Some("A & B".into()),
            style: Some("italic".into()),
            weight: Some("bold".into()),
            ..Default::default()
        },
        ..Default::default()
    });
    let mut serialized = "<part xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\">\n".to_owned();
    details(&mut serialized, part, SaveStrategy::empty());
    serialized.push_str("</part>");
    let tree = xml(serialized.as_bytes()).unwrap();
    part.text_configuration = None;
    crate::extras::details(tree.root_element(), part, &Default::default(), &mut 0).unwrap();
    let loaded = part.text_configuration.as_ref().unwrap();
    assert_eq!(loaded.source, FontSource::Mac);
    assert_eq!(loaded.path, descriptor);
    assert_eq!(loaded.name, "Text\tstyle");
    assert_eq!(loaded.properties.collection_number, Some(2));
    assert_eq!(loaded.properties.face_name.as_deref(), Some("A & B"));
    assert_eq!(loaded.properties.style.as_deref(), Some("italic"));
    assert_eq!(loaded.properties.weight.as_deref(), Some("bold"));
}

#[test]
fn a_shape_is_saved_with_the_middle_of_its_mesh() {
    let mut model = Model::default();
    let mesh = |by: [f32; 3]| {
        let points = [[0_f32, 0., 0.], [4., 0., 0.], [0., 6., 0.], [0., 0., 8.]];
        let points = points.map(|p| std::array::from_fn(|i| p[i] + by[i])).to_vec();
        IndexedTriangleSet::new(points, vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]).unwrap()
    };
    let part = model.add_object().add_volume(mesh([0.; 3]), orca_model::ModelVolumeType::ModelPart);
    part.mesh = mesh([1., -5.75, -3.5]).into();
    part.emboss_shape = Some(Default::default());
    let read = |part: &mut orca_model::ModelVolume| {
        let mut text = "<part xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\">\n".to_owned();
        details(&mut text, part, SaveStrategy::empty());
        text.push_str("</part>");
        let tree = xml(text.as_bytes()).unwrap();
        crate::extras::details(tree.root_element(), part, &Default::default(), &mut 0).unwrap();
        (text, part.emboss_shape.as_ref().unwrap().fix_3mf_transform.unwrap())
    };
    let (text, fix) = read(part);
    assert!(text.contains(r#"transform="1 0 0 0 1 0 0 0 1 3 -2.75 0.5""#), "{text}");
    assert_eq!(fix.offset(), [3., -2.75, 0.5]);
    // Loading moved the middle of the mesh to the origin. Saved again it keeps the first place.
    part.mesh = mesh([-2., -3., -4.]).into();
    let mut turned = orca_geometry::rotation_z(std::f64::consts::FRAC_PI_2);
    turned.set_offset(fix.offset());
    part.emboss_shape.as_mut().unwrap().fix_3mf_transform = Some(turned);
    assert_eq!(read(part).1, turned);
    // A mesh that was moved since is moved in the frame of the first place.
    part.mesh = mesh([-1., -3., -4.]).into();
    let moved = read(part).1.offset();
    assert!(moved.iter().zip([3., -1.75, 0.5]).all(|(a, b)| (a - b).abs() < 1e-9), "{moved:?}");
}
