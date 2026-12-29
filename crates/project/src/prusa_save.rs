//! Format/3mf.cpp model-only export. Instance resources refer to the first
//! instance's combined mesh. Face ranges in the sidecar recover its parts.
use super::{
    prusa::{MODEL, PAINT, SETTINGS},
    save::{XML, escape, transform},
    *,
};
use orca_config::cxx::format_g;
use orca_model::{ModelObject, ModelVolume};
use std::io::Write;

const CONTENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
 <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
 <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
 <Default Extension="png" ContentType="image/png"/>
</Types>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
 <Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
 <Relationship Target="/Metadata/thumbnail.png" Id="rel-2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail"/>
</Relationships>"#;

fn volume(s: &mut String, v: &ModelVolume, start: usize, full: bool) -> Result<()> {
    if v.mesh.indices().is_empty() {
        return Err(bad());
    }
    *s += &format!("  <volume firstid=\"{start}\" lastid=\"{}\">\n", start + v.mesh.indices().len() - 1);
    let mut field = |key: &str, value: &str| {
        *s += &format!("   <metadata type=\"volume\" key=\"{}\" value=\"{}\"/>\n", escape(key), escape(value))
    };
    if !v.name.is_empty() {
        field("name", &v.name);
    }
    let kind = TYPES.iter().find(|t| t.1 == v.kind).ok_or_else(bad)?.0;
    let seam = kind.starts_with("precise_seam");
    if seam || v.kind == Kind::ParameterModifier {
        field("modifier", "1");
        field("volume_type", "ParameterModifier");
    } else {
        field("volume_type", kind);
    }
    if seam {
        field("precise_seam_type", kind);
    }
    let src = &v.source;
    let matrix = v.transform.compose(src.transform).matrix;
    let values = matrix.iter().flatten().map(|&v| format_g(v, 17)).collect::<Vec<_>>().join(" ");
    field("matrix", &format!("{values} 0 0 0 1"));
    if !src.input_file.is_empty() {
        let file = if full { &src.input_file } else { src.input_file.rsplit(['/', '\\']).next().unwrap_or_default() };
        field("source_file", file);
        for (key, n) in [("source_object_id", src.object_idx), ("source_volume_id", src.volume_idx)] {
            field(key, &n.map_or_else(|| "-1".into(), |i| i.to_string()));
        }
        for (key, v) in ["source_offset_x", "source_offset_y", "source_offset_z"].into_iter().zip(src.mesh_offset) {
            field(key, &format_g(v, 17));
        }
    }
    if src.from_inches {
        field("source_in_inches", "1")
    } else if src.from_meters {
        field("source_in_meters", "1")
    }
    for (key, opt) in v.config.iter() {
        let name = if seam { format!("precise_seam_config:{key}") } else { key.to_string() };
        field(&name, &opt.serialize().map_err(|_| bad())?);
    }
    let e = v.loaded_stats.map(|s| s.repaired_errors).unwrap_or_default();
    *s += &format!(
        "   <mesh edges_fixed=\"{}\" degenerate_facets=\"{}\" facets_removed=\"{}\" facets_reversed=\"{}\" backwards_edges=\"{}\"/>\n  </volume>\n",
        e.edges_fixed, e.degenerate_facets, e.facets_removed, e.facets_reversed, e.backwards_edges
    );
    Ok(())
}

fn geometry(s: &mut String, o: &ModelObject) {
    *s += "   <mesh>\n    <vertices>\n";
    for v in &o.volumes {
        for p in v.mesh.vertices() {
            let [x, y, z] = v.transform.transform_point(p.map(f64::from)).map(|x| format_g(f64::from(x as f32), 9));
            *s += &format!("     <vertex x=\"{x}\" y=\"{y}\" z=\"{z}\"/>\n");
        }
    }
    *s += "    </vertices>\n    <triangles>\n";
    let mut offset = 0;
    for v in &o.volumes {
        let mirrored = orca_mesh::determinant(v.transform) < 0.;
        for (i, face) in v.mesh.indices().iter().enumerate() {
            let mut ids = face.map(|j| j + offset);
            if mirrored {
                ids.swap(0, 2);
            }
            let [a, b, c] = ids;
            *s += &format!("     <triangle v1=\"{a}\" v2=\"{b}\" v3=\"{c}\"");
            for (key, paint) in PAINT.into_iter().zip([
                &v.supported_facets,
                &v.seam_facets,
                &v.mmu_segmentation_facets,
                &v.fuzzy_skin_facets,
            ]) {
                let value = paint.get_triangle_as_string(i);
                if !value.is_empty() {
                    *s += &format!(" {key}=\"{value}\"");
                }
            }
            *s += "/>\n";
        }
        offset += v.mesh.vertices().len();
    }
    *s += "    </triangles>\n   </mesh>\n";
}

/// Serialize model geometry, volume settings and painted triangles with no print preset or thumbnail.
pub fn store_3mf(model: &Model, path: &Path, fullpath_sources: bool) -> Result<Vec<u8>> {
    let mut s = format!(
        "{XML}<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" xmlns:slic3rpe=\"http://schemas.slic3r.org/3mf/2017/06\">\n"
    );
    let mut meta = |key: &str, value: &str| s += &format!(" <metadata name=\"{key}\">{}</metadata>\n", escape(value));
    meta("slic3rpe:Version3mf", "1");
    for (i, key) in ["FdmSupports", "Seam", "Mm"].iter().enumerate() {
        if model
            .objects
            .iter()
            .flat_map(|o| &o.volumes)
            .any(|v| ![&v.supported_facets, &v.seam_facets, &v.mmu_segmentation_facets][i].is_empty())
        {
            meta(&format!("slic3rpe:{key}PaintingVersion"), "1");
        }
    }
    let name = path.file_stem().ok_or_else(bad)?.to_string_lossy();
    for key in
        ["Title", "Designer", "Description", "Copyright", "LicenseTerms", "Rating", "CreationDate", "ModificationDate"]
    {
        meta(key, if matches!(key, "Title" | "Description") { &name } else { "" });
    }
    meta("Application", "OrcaSlicer-02.08.01.55");
    s += " <resources>\n";
    let mut config = format!("{XML}<config>\n");
    let mut build = String::new();
    let mut id = 1;
    for o in &model.objects {
        config += &format!(" <object id=\"{id}\" instances_count=\"{}\">\n", o.instances.len());
        if !o.name.is_empty() {
            config += &format!("  <metadata type=\"object\" key=\"name\" value=\"{}\"/>\n", escape(&o.name));
        }
        for (key, opt) in o.config.iter() {
            config += &format!(
                "  <metadata type=\"object\" key=\"{key}\" value=\"{}\"/>\n",
                escape(&opt.serialize().map_err(|_| bad())?)
            );
        }
        for (j, inst) in o.instances.iter().enumerate() {
            let current = id + j;
            s += &format!("  <object id=\"{current}\" type=\"model\">\n");
            if j == 0 {
                geometry(&mut s, o);
                let mut start = 0;
                for v in &o.volumes {
                    volume(&mut config, v, start, fullpath_sources)?;
                    start += v.mesh.indices().len();
                }
            } else {
                s += &format!("   <components>\n    <component objectid=\"{id}\"/>\n   </components>\n");
            }
            s += "  </object>\n";
            build += &format!(
                "  <item objectid=\"{current}\" transform=\"{}\" printable=\"{}\"/>\n",
                transform(inst.transform, 9),
                inst.printable as u8
            );
        }
        config += " </object>\n";
        id += o.instances.len();
    }
    s += " </resources>\n";
    if !build.is_empty() {
        s += " <build>\n";
        s += &build;
        s += " </build>\n";
    }
    s += "</model>\n";
    config += "</config>\n";
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [("[Content_Types].xml", CONTENT), ("_rels/.rels", RELS), (MODEL, &s), (SETTINGS, &config)] {
        zip.start_file(name, zip::write::SimpleFileOptions::default().large_file(true))?;
        zip.write_all(data.as_bytes())?;
    }
    let (heights, ranges, _) = save::layer_data(model)?;
    for (name, data) in [
        ("Metadata/Slic3r_PE_layer_heights_profile.txt", heights),
        ("Metadata/Prusa_Slicer_layer_config_ranges.xml", ranges),
    ] {
        if !data.is_empty() {
            zip.start_file(name, zip::write::SimpleFileOptions::default().large_file(true))?;
            zip.write_all(data.as_bytes())?;
        }
    }
    Ok(zip.finish()?.into_inner())
}
