//! "Export plate sliced file" out of the archive of a whole project. As `Plater::export_gcode_3mf`
//! saves it: every plate keeps its number and name, only the chosen one has its G-code and slice
//! data, and the model is left out (`SaveStrategy::SkipModel`).
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MODEL: &str = "3D/3dmodel.model";
const SETTINGS: &str = "Metadata/model_settings.config";
const LINKS: &str = "Metadata/_rels/model_settings.config.rels";
const INFO: &str = "Metadata/slice_info.config";
const SEQUENCE: &str = "Metadata/filament_sequence.json";
const COVERS: &str = "_rels/.rels";

/// Writes `input`, an archive that our CLI sliced, into `file` with the G-code of `plate`
/// (counted from 1) alone.
pub(super) fn selected(input: &Path, file: &mut File, plate: usize) -> Result<(), String> {
    let mut source = ZipArchive::new(File::open(input).map_err(text)?).map_err(text)?;
    let gcode = format!("Metadata/plate_{plate}.gcode");
    if source.index_for_name(&gcode).is_none() {
        return Err(format!("Plate {plate} has no G-code"));
    }
    let covers: Vec<_> = [(2, "", THUMBNAIL), (4, "", MIDDLE), (5, "_small", SMALL)]
        .into_iter()
        .map(|(id, suffix, kind)| (id, format!("Metadata/plate_{plate}{suffix}.png"), kind))
        .filter(|(_, name, _)| source.index_for_name(name).is_some())
        .collect();
    let mut target = ZipWriter::new(file);
    let (mut listed, mut described) = (false, false);
    for i in 0..source.len() {
        let entry = source.by_index_raw(i).map_err(text)?;
        let name = entry.name().map_err(text)?.into_owned();
        if !wanted(&name, plate) {
            continue;
        }
        if ![MODEL, SETTINGS, LINKS, INFO, SEQUENCE, COVERS].contains(&name.as_str()) {
            target.raw_copy_file(entry).map_err(text)?;
            continue;
        }
        drop(entry);
        let mut old = String::new();
        source.by_index(i).map_err(text)?.read_to_string(&mut old).map_err(text)?;
        let new = match name.as_str() {
            MODEL => without_model(&old)?,
            SETTINGS => {
                let (new, found) = settings(&old, plate)?;
                listed = found;
                new
            }
            LINKS => links(&gcode),
            INFO => {
                let (new, found) = slice_info(&old, plate)?;
                described = found;
                new
            }
            SEQUENCE => sequence(&old, plate)?,
            _ => cover_links(&old, &covers),
        };
        target.start_file(name, SimpleFileOptions::default()).map_err(text)?;
        target.write_all(new.as_bytes()).map_err(text)?;
    }
    if !listed || !described {
        return Err(format!("Plate {plate} has no slice data"));
    }
    target.finish().map_err(text)?;
    Ok(())
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Whether the archive of one plate has this part.
fn wanted(name: &str, plate: usize) -> bool {
    if name.starts_with("3D/") {
        // Meshes and what belongs to them.
        return name == MODEL;
    }
    let Some(own) = name.strip_prefix("Metadata/") else { return true };
    if let Some((number, kind)) = own.strip_prefix("plate_").and_then(|rest| rest.split_once('.'))
        && let Ok(number) = number.parse::<usize>()
        && kind != "png"
    {
        return number == plate;
    }
    !own.ends_with(".gcode") && !own.ends_with(".gcode.md5")
}

// The parts below are as our own writer (orca-project, save.rs) makes them. It escapes every `<`
// in names and values, so a tag cannot be found inside of one.

/// The blocks from `<tag>` to `</tag>`, and everything else.
fn split<'a>(text: &'a str, tag: &str) -> Result<(Vec<&'a str>, String), String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let (mut blocks, mut rest, mut left) = (vec![], String::new(), text);
    while let Some(start) = left.find(&open) {
        let end = start + left[start..].find(&close).ok_or("Broken sliced archive")? + close.len();
        rest += left[..start].trim_end_matches(' ');
        blocks.push(&left[start..end]);
        left = left[end..].strip_prefix('\n').unwrap_or(&left[end..]);
    }
    Ok((blocks, rest + left))
}

fn without_model(old: &str) -> Result<String, String> {
    let (head, _) = old.split_once("<resources>").ok_or("Broken sliced archive")?;
    Ok(format!("{head}<resources>\n </resources>\n <build/>\n</model>\n"))
}

/// The plates alone: no objects, their places on the plates or their assembly.
fn settings(old: &str, plate: usize) -> Result<(String, bool), String> {
    let (head, _) = old.split_once("<config").ok_or("Broken sliced archive")?;
    let mut new = format!("{head}<config>\n");
    let own = format!("<metadata key=\"plater_id\" value=\"{plate}\"/>");
    let mut found = false;
    for block in split(old, "plate")?.0 {
        let chosen = block.contains(&own);
        found |= chosen;
        new += "  ";
        for line in split(block, "model_instance")?.1.split_inclusive('\n') {
            if !chosen && line.contains("key=\"pattern_bbox_file\"") {
                continue;
            }
            match line.split_once("key=\"gcode_file\"") {
                Some((indent, _)) if !chosen => {
                    new += indent;
                    new += "key=\"gcode_file\" value=\"\"/>\n";
                }
                _ => new += line,
            }
        }
        new += "\n";
    }
    Ok((new + "</config>\n", found))
}

fn slice_info(old: &str, plate: usize) -> Result<(String, bool), String> {
    let (blocks, rest) = split(old, "plate")?;
    let (head, _) = rest.split_once("</config>").ok_or("Broken sliced archive")?;
    let own = format!("<metadata key=\"index\" value=\"{plate}\"/>");
    let block = blocks.into_iter().find(|block| block.contains(&own));
    let new = block.map_or_else(String::new, |block| format!("  {block}\n"));
    Ok((format!("{head}{new}</config>\n"), block.is_some()))
}

fn links(gcode: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n \
         <Relationship Target=\"/{gcode}\" Id=\"rel-1\" Type=\"http://schemas.bambulab.com/package/2021/gcode\"/>\n\
         </Relationships>"
    )
}

/// The other plates keep their names here, without any changes of filament.
fn sequence(old: &str, plate: usize) -> Result<String, String> {
    let mut plates: serde_json::Map<String, serde_json::Value> = serde_json::from_str(old).map_err(text)?;
    let own = format!("plate_{plate}");
    for (_, value) in plates.iter_mut().filter(|(name, _)| **name != own) {
        *value = serde_json::json!({"nozzle_sequence": [], "optimal_assignment": [], "sequence": []});
    }
    serde_json::to_string(&plates).map_err(text)
}

const THUMBNAIL: &str = "openxmlformats.org/package/2006/relationships/metadata/thumbnail";
const MIDDLE: &str = "bambulab.com/package/2021/cover-thumbnail-middle";
const SMALL: &str = "bambulab.com/package/2021/cover-thumbnail-small";

/// Other programs show the picture of the exported plate, not that of the project.
fn cover_links(old: &str, covers: &[(u8, String, &str)]) -> String {
    let mut new = String::new();
    for line in old.split_inclusive('\n') {
        if line.contains("</Relationships>") {
            for (id, name, kind) in covers {
                new += &format!(" <Relationship Target=\"/{name}\" Id=\"rel-{id}\" Type=\"http://schemas.{kind}\"/>\n");
            }
        }
        if ![THUMBNAIL, MIDDLE, SMALL].iter().any(|kind| line.contains(kind)) {
            new += line;
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::selected;
    use orca_project::{LoadStrategy, Plate, Project, SaveStrategy, Sliced, load_bbs_3mf, store_bbs_3mf};
    use std::{fs, io::Read, path::Path};

    fn sliced_project(path: &Path) {
        let mut project = Project::default();
        let object = project.model.add_object();
        object.name = "cube".into();
        object.add_instance(Default::default());
        // The third plate was not sliced.
        for (number, name) in (1..).zip(["first", "a <plate> & \"b\"", "empty"]) {
            let mut plate = Plate::default();
            plate.settings.insert("plater_id".into(), number.to_string());
            plate.settings.insert("plater_name".into(), name.into());
            let gcode = if number < 3 { format!("Metadata/plate_{number}.gcode") } else { String::new() };
            plate.settings.insert("gcode_file".into(), gcode);
            if number < 3 {
                plate.objects_and_instances.push((0, 0));
                plate.sliced = Some(Sliced { gcode: format!("; plate {number}\n").into_bytes(), ..Sliced::default() });
            }
            project.plates.push(plate);
        }
        let flags = SaveStrategy::SILENCE | SaveStrategy::WITH_GCODE | SaveStrategy::SPLIT_MODEL;
        fs::write(path, store_bbs_3mf(&project, flags).unwrap()).unwrap();
    }

    fn read(path: &Path, name: &str) -> String {
        let mut archive = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        let mut out = String::new();
        archive.by_name(name).unwrap().read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn exports_the_chosen_plate_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (all, one) = (dir.path().join("all.gcode.3mf"), dir.path().join("one.gcode.3mf"));
        sliced_project(&all);
        selected(&all, &mut fs::File::create(&one).unwrap(), 2).unwrap();

        let archive = zip::ZipArchive::new(fs::File::open(&one).unwrap()).unwrap();
        let names: Vec<_> = archive.file_names().map(|name| name.unwrap().into_owned()).collect();
        let mut gcode: Vec<_> = names.iter().filter(|n| n.contains(".gcode")).collect();
        gcode.sort_unstable();
        assert_eq!(gcode, ["Metadata/plate_2.gcode", "Metadata/plate_2.gcode.md5"]);
        assert!(!names.iter().any(|n| n.starts_with("3D/Objects/")));
        assert_eq!(read(&one, "Metadata/plate_2.gcode"), "; plate 2\n");
        assert_eq!(read(&one, "Metadata/plate_2.gcode.md5"), read(&all, "Metadata/plate_2.gcode.md5"));

        let info = read(&one, "Metadata/slice_info.config");
        assert_eq!(info.matches("<plate>").count(), 1);
        assert!(info.contains("key=\"index\" value=\"2\""));
        let links = read(&one, "Metadata/_rels/model_settings.config.rels");
        assert!(links.contains("/Metadata/plate_2.gcode\"") && !links.contains("plate_1"));

        let project = load_bbs_3mf(&one, LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG).unwrap();
        let of = |key: &str| project.plates.iter().map(|p| p.settings[key].as_str()).collect::<Vec<_>>();
        assert_eq!(of("plater_id"), ["1", "2", "3"]);
        assert_eq!(of("plater_name"), ["first", "a <plate> & \"b\"", "empty"]);
        assert_eq!(of("gcode_file"), ["", "Metadata/plate_2.gcode", ""]);
        assert!(project.model.objects.is_empty());
    }

    #[test]
    fn refuses_a_plate_without_gcode() {
        let dir = tempfile::tempdir().unwrap();
        let all = dir.path().join("all.gcode.3mf");
        sliced_project(&all);
        for plate in [0, 3, 4] {
            let mut file = tempfile::tempfile().unwrap();
            assert!(selected(&all, &mut file, plate).is_err(), "plate {plate}");
        }
    }
}
