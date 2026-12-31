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

#[derive(PartialEq)]
pub(super) enum Scope {
    Plate,
    All,
    Printer,
    PrinterAll,
}

fn put_gcode(target: &mut ZipWriter<impl Write + std::io::Seek>, name: &str, path: &Path) -> Result<(), String> {
    let mut processed = File::open(path).map_err(text)?;
    target.start_file(name, SimpleFileOptions::default()).map_err(text)?;
    let mut hash = md5::Context::new();
    let mut buffer = [0; 32768];
    loop {
        let size = processed.read(&mut buffer).map_err(text)?;
        if size == 0 {
            break;
        }
        hash.consume(&buffer[..size]);
        target.write_all(&buffer[..size]).map_err(text)?;
    }
    target.start_file(format!("{name}.md5"), SimpleFileOptions::default()).map_err(text)?;
    write!(target, "{:X}", hash.finalize()).map_err(text)
}

/// Puts the G-code of the files beside the archive into it, after scripts have changed them.
pub(super) fn refresh(package: &Path, plates: &[usize]) -> Result<(), String> {
    let mut source = ZipArchive::new(File::open(package).map_err(text)?).map_err(text)?;
    let folder = package.parent().ok_or("Broken sliced archive")?;
    let mut file = tempfile::NamedTempFile::new_in(folder).map_err(text)?;
    let mut target = ZipWriter::new(file.as_file_mut());
    for i in 0..source.len() {
        let entry = source.by_index_raw(i).map_err(text)?;
        let name = entry.name().map_err(text)?.into_owned();
        let plate = name.strip_prefix("Metadata/").filter(|n| plates.iter().any(|p| *n == format!("plate_{p}.gcode")));
        if let Some(plate) = plate {
            put_gcode(&mut target, &name, &folder.join(plate))?;
        } else if !plates.iter().any(|p| name == format!("Metadata/plate_{p}.gcode.md5")) {
            target.raw_copy_file(entry).map_err(text)?;
        }
    }
    target.finish().map_err(text)?;
    // Windows does not replace an open file.
    drop(source);
    file.persist(package).map_err(text)?;
    Ok(())
}

/// Writes `input`, an archive that our CLI sliced, into `file` with the G-code of `plate`
/// (counted from 1) alone, or all sliced plates. Both omit the source meshes.
pub(super) fn selected(
    input: &Path,
    file: &mut File,
    plate: usize,
    scope: Scope,
    mut process: Option<&mut super::Processor<'_>>,
) -> Result<(), String> {
    let all = matches!(scope, Scope::All | Scope::PrinterAll);
    let printer = matches!(scope, Scope::Printer | Scope::PrinterAll);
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
        if !wanted(&name, plate, all) || (printer && name.starts_with("Auxiliaries/")) {
            continue;
        }
        if let Some(process) = process.as_deref_mut()
            && name.starts_with("Metadata/plate_")
        {
            if name.ends_with(".gcode.md5") {
                continue;
            }
            if name.ends_with(".gcode") {
                // A plugin can replace the file. Reopen its path to read the final bytes.
                drop(entry);
                let mut tmp = tempfile::Builder::new().suffix(".gcode").tempfile().map_err(text)?;
                std::io::copy(&mut source.by_index(i).map_err(text)?, &mut tmp).map_err(text)?;
                let path = tmp.into_temp_path();
                process(&path)?;
                put_gcode(&mut target, &name, &path)?;
                continue;
            }
        }
        if ![MODEL, SETTINGS].contains(&name.as_str())
            && (all || ![LINKS, INFO, SEQUENCE, COVERS].contains(&name.as_str()))
        {
            target.raw_copy_file(entry).map_err(text)?;
            continue;
        }
        drop(entry);
        let mut old = String::new();
        source.by_index(i).map_err(text)?.read_to_string(&mut old).map_err(text)?;
        let new = match name.as_str() {
            MODEL => without_model(&old)?,
            SETTINGS => {
                let (new, found) = settings(&old, plate, all)?;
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
    if !listed || (!all && !described) {
        return Err(format!("Plate {plate} has no slice data"));
    }
    target.finish().map_err(text)?;
    Ok(())
}

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Whether the archive of one plate has this part.
fn wanted(name: &str, plate: usize, all: bool) -> bool {
    if name.starts_with("3D/") {
        // Meshes and what belongs to them.
        return name == MODEL;
    }
    if all {
        return true;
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
fn settings(old: &str, plate: usize, all: bool) -> Result<(String, bool), String> {
    let (head, _) = old.split_once("<config").ok_or("Broken sliced archive")?;
    let mut new = format!("{head}<config>\n");
    let own = format!("<metadata key=\"plater_id\" value=\"{plate}\"/>");
    let mut found = false;
    for block in split(old, "plate")?.0 {
        found |= block.contains(&own);
        let chosen = all || block.contains(&own);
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

/// Gives the plates of an archive new names and lock states.
pub(super) fn relabel(package: &Path, labels: &[(String, bool)]) -> Result<(), String> {
    let mut source = ZipArchive::new(File::open(package).map_err(text)?).map_err(text)?;
    let folder = package.parent().ok_or("Broken sliced archive")?;
    let mut file = tempfile::NamedTempFile::new_in(folder).map_err(text)?;
    let mut target = ZipWriter::new(file.as_file_mut());
    for i in 0..source.len() {
        let entry = source.by_index_raw(i).map_err(text)?;
        if entry.name().map_err(text)? != SETTINGS {
            target.raw_copy_file(entry).map_err(text)?;
            continue;
        }
        drop(entry);
        let mut old = String::new();
        source.by_index(i).map_err(text)?.read_to_string(&mut old).map_err(text)?;
        let mut new = String::new();
        let mut label = None;
        // The number comes before the name.
        for line in old.split_inclusive('\n') {
            let value = |key: &str| line.split_once(&format!("key=\"{key}\" value=\""));
            if line.contains("<plate>") {
                label = None;
            }
            if let Some((_, rest)) = value("plater_id") {
                let number = rest.split('"').next().and_then(|n| n.parse::<usize>().ok());
                label = number.and_then(|n| labels.get(n.checked_sub(1)?));
            }
            let changed = label.and_then(|(name, locked)| {
                let (key, text) = match (value("plater_name"), value("locked")) {
                    (Some((head, _)), _) => (head, format!("plater_name\" value=\"{}", orca_project::escape(name))),
                    (_, Some((head, _))) => (head, format!("locked\" value=\"{locked}")),
                    _ => return None,
                };
                Some(format!("{key}key=\"{text}\"/>\n"))
            });
            new += changed.as_deref().unwrap_or(line);
        }
        target.start_file(SETTINGS, SimpleFileOptions::default()).map_err(text)?;
        target.write_all(new.as_bytes()).map_err(text)?;
    }
    target.finish().map_err(text)?;
    // Windows does not replace an open file.
    drop(source);
    file.persist(package).map_err(text)?;
    Ok(())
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
    use super::{Scope, relabel, selected};
    use orca_project::{LoadStrategy, Plate, Project, SaveStrategy, Sliced, load_bbs_3mf, store_bbs_3mf};
    use std::{fs, io::Read, path::Path};

    fn sliced_project(path: &Path) {
        let mut project = Project::default();
        project.parts.insert("Auxiliaries/private.txt".into(), b"private".to_vec());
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
        selected(&all, &mut fs::File::create(&one).unwrap(), 2, Scope::Plate, None).unwrap();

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

        relabel(&all, &["new".into(), "<b> & \"c\"".into(), "empty".into()].map(|name| (name, false))).unwrap();
        selected(&all, &mut fs::File::create(&one).unwrap(), 2, Scope::Plate, None).unwrap();
        let project = load_bbs_3mf(&one, LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG).unwrap();
        let names: Vec<_> = project.plates.iter().map(|p| p.settings["plater_name"].as_str()).collect();
        assert_eq!(names, ["new", "<b> & \"c\"", "empty"]);
        assert_eq!(read(&one, "Metadata/plate_2.gcode"), "; plate 2\n");
    }

    #[test]
    fn all_plates_export_keeps_both_paths_but_not_the_source_meshes() {
        let dir = tempfile::tempdir().unwrap();
        let (source, result) = (dir.path().join("source.3mf"), dir.path().join("result.gcode.3mf"));
        sliced_project(&source);
        selected(&source, &mut fs::File::create(&result).unwrap(), 2, Scope::All, None).unwrap();
        for entry in [super::INFO, super::LINKS, super::SEQUENCE, "Metadata/plate_1.gcode", "Metadata/plate_2.gcode"] {
            assert_eq!(read(&result, entry), read(&source, entry));
        }
        assert!(!read(&result, super::SETTINGS).contains("<model_instance>"));
        assert!(!read(&result, super::MODEL).contains("<object "));
        selected(&source, &mut fs::File::create(&result).unwrap(), 2, Scope::PrinterAll, None).unwrap();
        let mut printer = zip::ZipArchive::new(fs::File::open(&result).unwrap()).unwrap();
        for entry in [super::INFO, super::LINKS, super::SEQUENCE, "Metadata/plate_1.gcode", "Metadata/plate_2.gcode"] {
            assert_eq!(read(&result, entry), read(&source, entry));
        }
        assert!(printer.by_name("Auxiliaries/private.txt").is_err());
    }

    #[test]
    fn plugins_process_only_exported_paths_and_update_checksums() {
        use super::super::{Export, Output};
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sliced.gcode.3mf");
        sliced_project(&source);
        let output = Output::new(dir, vec![1, 2], true);
        assert_eq!(read(&source, "Auxiliaries/private.txt"), "private");
        let mut upload = zip::ZipArchive::new(
            output
                .upload(
                    1,
                    true,
                    Some(&mut |path| {
                        fs::write(path, "modified").unwrap();
                        Ok(())
                    }),
                )
                .unwrap(),
        )
        .unwrap();
        assert!(upload.index_for_name("Auxiliaries/private.txt").is_none());
        assert!(upload.index_for_name("Metadata/plate_1.gcode").is_none());
        assert!(!upload.file_names().any(|n| n.unwrap().starts_with("3D/Objects/")));
        let mut data = String::new();
        upload.by_name("Metadata/plate_2.gcode").unwrap().read_to_string(&mut data).unwrap();
        assert_eq!(data, "modified");
        fs::write(output.path(1), "original").unwrap();
        let mut raw = output
            .upload(
                1,
                false,
                Some(&mut |path| {
                    fs::write(path, "processed").unwrap();
                    Ok(())
                }),
            )
            .unwrap();
        data.clear();
        raw.read_to_string(&mut data).unwrap();
        assert_eq!(data, "processed");
        assert_eq!(fs::read(output.path(1)).unwrap(), b"original");
        let path = output.dir.path().join("result.gcode.3mf");
        for all in [false, true] {
            let mut count = 0;
            assert!(output.exportable(if all { &Export::All } else { &Export::Plate }, 1));
            crate::job::export_archive(&output.path(1), &path, 1, all, &mut |tmp| {
                count += 1;
                let mut data = fs::read_to_string(tmp).unwrap();
                data.push_str("; processed");
                fs::write(tmp, data).unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(count, if all { 2 } else { 1 });
            for plate in (if all { 1 } else { 2 })..=2 {
                let name = format!("Metadata/plate_{plate}.gcode");
                let data = format!("; plate {plate}\n; processed");
                assert_eq!(read(&path, &name), data);
                assert_eq!(read(&path, &format!("{name}.md5")), format!("{:X}", md5::compute(data)));
                assert_eq!(read(&source, &name), format!("; plate {plate}\n"));
            }
        }
        let before = fs::read(&path).unwrap();
        assert_eq!(
            crate::job::export_archive(&output.path(1), &path, 1, false, &mut |_| Err("plugin failure".into()))
                .unwrap_err(),
            "plugin failure"
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn changed_gcode_gets_into_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let all = dir.path().join("all.gcode.3mf");
        sliced_project(&all);
        let names = |path: &Path| {
            let zip = super::ZipArchive::new(super::File::open(path).unwrap()).unwrap();
            let mut names: Vec<_> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
            names.sort();
            names
        };
        let before = names(&all);
        fs::write(dir.path().join("plate_2.gcode"), "changed").unwrap();
        super::refresh(&all, &[2]).unwrap();
        assert_eq!(names(&all), before);
        assert_eq!(read(&all, "Metadata/plate_1.gcode"), "; plate 1\n");
        assert_eq!(read(&all, "Metadata/plate_2.gcode"), "changed");
        assert_eq!(read(&all, "Metadata/plate_2.gcode.md5"), format!("{:X}", md5::compute("changed")));
    }

    #[test]
    fn refuses_a_plate_without_gcode() {
        let dir = tempfile::tempdir().unwrap();
        let all = dir.path().join("all.gcode.3mf");
        sliced_project(&all);
        for plate in [0, 3, 4] {
            let mut file = tempfile::tempfile().unwrap();
            assert!(selected(&all, &mut file, plate, Scope::Plate, None).is_err(), "plate {plate}");
        }
    }
}
