//! `--export-3mf`: the plates, their objects, settings, pictures and G-code as a project file.

use crate::project::Source;
use crate::report::{EXPORT_3MF_ERROR, Result};
use crate::run::Run;
use crate::slice::Load;
use orca_config::DynamicConfig;
use orca_export::{Export, plate, sliced};
use orca_model::Model;
use orca_plates::{PartPlate, PartPlateList};
use orca_project::{Picture, Plate, Project, SaveStrategy, Sliced, store_bbs_3mf};
use orca_slicer::print::Print;
use std::collections::BTreeMap;
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// What happened to the objects since the pictures of the project were made.
#[derive(Debug, Default, Clone, Copy)]
pub struct Changes {
    /// The plate that this happened on, 0 for all.
    pub plate: usize,
    pub oriented: bool,
    pub arranged: bool,
    pub recolored: bool,
}

/// The settings of a plate that the original knows how to save.
const PLATE_KEYS: [&str; 15] = [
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
];
use orca_project::thumbnails::{PICTURES, SaveMode};

/// What a project tells about a plate that has just been sliced.
#[allow(clippy::too_many_arguments)]
pub fn describe(
    run: &Run,
    config: &DynamicConfig,
    print: &Print,
    sliced: &plate::Plate,
    plate: &PartPlate,
    export: Export,
    limits: Vec<u64>,
    load: Load,
) -> Sliced {
    let options = sliced::Options {
        left_out: load.left_out,
        statistics: run.flag("export_statistics"),
        skip_useless_pick: run.flag("skip_useless_pick") && load.objects == 1,
        limits,
    };
    sliced::describe(config, print, sliced, plate, export, options)
}

/// Takes over the pictures of the project as far as they still show what is on the plates. New ones need OpenGL,
/// which the original does without if there is no display.
fn pictures(source: &Source, changes: Changes, chosen: usize, plates: &mut [Plate]) -> BTreeMap<String, Vec<u8>> {
    let mut parts = BTreeMap::new();
    let wanted = |i: usize| chosen == 0 || chosen == i + 1;
    let outdated = source.has_old_pictures();
    let find = |name: &str| source.parts.get(name).filter(|_| !name.is_empty());
    let mut complete = !outdated && !changes.oriented && !changes.arranged;
    let mut names: Vec<[&str; 4]> = vec![];
    for (i, plate) in plates.iter().enumerate() {
        // A picture that shows an object that was left out is no longer right.
        let whole = plate.sliced.as_ref().is_none_or(|s| s.left_out.is_empty());
        let own = source.plates.get(i).filter(|_| !outdated && whole);
        let cleared = (changes.plate == 0 || changes.plate == i + 1) && (changes.arranged || changes.recolored);
        let of = |key| own.filter(|_| !cleared).and_then(|p| p.settings.get(key)).map_or("", String::as_str);
        let mut own = PICTURES.map(|(key, _)| of(key));
        if changes.arranged || changes.oriented {
            own[0] = "";
        }
        complete &= !wanted(i) || own.iter().all(|name| find(name).is_some());
        names.push(own);
    }
    for (i, plate) in plates.iter_mut().enumerate().filter(|(i, _)| !complete || wanted(*i)) {
        for (own, (key, prefix)) in names[i].iter().zip(PICTURES) {
            let target = format!("Metadata/{prefix}_{}.png", i + 1);
            let mut data = find(own).cloned();
            if key == "thumbnail_file" {
                if data.is_none() {
                    continue;
                }
                if let Some(picture) = data.as_deref().filter(|_| complete).and_then(Picture::from_png) {
                    data = Some(picture.to_png());
                    plate.small_thumbnail = Some(picture.small().to_png());
                }
            } else if own.is_empty() {
                continue;
            }
            // The original names a missing picture too.
            plate.settings.insert(key.into(), target.clone());
            parts.extend(data.map(|data| (target, data)));
        }
    }
    parts
}

pub fn write(
    run: &Run,
    source: Source,
    model: Option<Model>,
    config: DynamicConfig,
    list: &PartPlateList,
    sliced: Vec<Option<Sliced>>,
    changes: Changes,
) -> Result<()> {
    let failed = |error: &dyn std::fmt::Display| {
        eprintln!("{error}");
        EXPORT_3MF_ERROR
    };
    let model = model.ok_or_else(|| failed(&"There is no model to export."))?;
    let mut plates = list.store_to_3mf_structure().map_err(|e| failed(&e))?;
    for plate in &mut plates {
        plate.settings.retain(|key, _| PLATE_KEYS.contains(&key.as_str()));
        plate.settings.insert("gcode_file".into(), String::new());
    }
    for (i, (plate, sliced)) in plates.iter_mut().zip(sliced).enumerate().filter(|(_, p)| p.1.is_some()) {
        plate.sliced = sliced;
        plate.settings.insert("gcode_file".into(), format!("Metadata/plate_{}.gcode", i + 1));
    }
    let chosen = run.chosen() as usize;
    run.pipe.progress(94, "Generate thumbnails");
    let mut parts = pictures(&source, changes, chosen, &mut plates);
    parts.extend(source.parts.into_iter().filter(|(name, _)| name.starts_with("Auxiliaries/")));

    let mut new_metadata = vec![];
    let program = run.text("makerlab_name");
    if !program.is_empty() {
        new_metadata.push(("MakerLab".into(), program.into()));
        let version = run.text("makerlab_version");
        new_metadata.extend((!version.is_empty()).then(|| ("MakerLabVersion".into(), version.into())));
    }
    new_metadata.extend(run.list("metadata_name").into_iter().zip(run.list("metadata_value")));
    run.pipe.progress(97, "Exporting 3mf");
    let mut project = Project {
        model,
        config,
        metadata: source.metadata,
        new_metadata,
        plates,
        presets: source.presets,
        parts,
        export_plate: chosen.checked_sub(1),
        ..Project::default()
    };
    // GLFW needs a display in the Linux CLI. The desktop always supplies a renderer.
    let desktop = std::env::var_os("ORCA_GUI_THUMBNAILS").is_some();
    if desktop || !cfg!(target_os = "linux") || std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        for (i, plate) in list.plates.iter().enumerate() {
            if chosen == 0 || chosen == i + 1 {
                let bed = plate.get_build_volume(false);
                project.render_plate(
                    i,
                    [bed.min, bed.max],
                    if desktop { SaveMode::Sliced } else { SaveMode::Cli },
                    run.flag("skip_useless_pick"),
                );
            }
        }
    }
    let mut flags = SaveStrategy::SILENCE
        | SaveStrategy::WITH_GCODE
        | SaveStrategy::SPLIT_MODEL
        | SaveStrategy::USE_LOADED_ID
        | SaveStrategy::SHARE_MESH;
    if run.flag("min_save") {
        flags |= SaveStrategy::SKIP_MODEL;
    }
    let mut path = run.text("export_3mf").to_string();
    if !run.report.directory.is_empty() {
        path = format!("{}/{path}", run.report.directory);
    }
    store_bbs_3mf(&project, flags)
        .and_then(|data| publish(Path::new(&path), |file| file.write_all(&data)))
        .map_err(|e| failed(&format!("Project export to {path} failed: {e}")).into())
}

/// The input can also be the export destination. A short write must not destroy it.
fn publish(path: &Path, write: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    let target = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => path.canonicalize()?,
        Ok(_) => path.to_owned(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(e) => return Err(e),
    };
    let old = match fs::metadata(&target) {
        Ok(meta) if meta.is_file() => {
            // Check write access even if the directory allows replacing a read-only file.
            fs::OpenOptions::new().write(true).open(&target)?;
            Some(meta.permissions())
        }
        Ok(_) => return Err(io::ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    if old.is_none() {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut file = builder.prefix(".orca-").tempfile_in(parent)?;
    write(file.as_file_mut())?;
    if let Some(permissions) = old {
        file.as_file().set_permissions(permissions)?;
    }
    file.as_file().sync_all()?;
    file.persist(target).map_err(|e| e.error)?;
    Ok(())
}

#[test]
fn short_project_write_leaves_previous_archive_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("model.3mf");
    fs::write(&path, b"original").unwrap();
    let failed = publish(&path, |f| {
        f.write_all(b"partial")?;
        Err(io::ErrorKind::WriteZero.into())
    });
    assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::WriteZero);
    assert_eq!(fs::read(&path).unwrap(), b"original");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    publish(&path, |f| f.write_all(b"complete")).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"complete");
}

#[cfg(unix)]
#[test]
fn project_overwrite_keeps_link_and_target_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("model.3mf");
    let link = dir.path().join("shortcut.3mf");
    fs::write(&path, b"original").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("model.3mf", &link).unwrap();
    publish(&link, |f| f.write_all(b"complete")).unwrap();
    assert!(link.is_symlink());
    assert_eq!(fs::read(&path).unwrap(), b"complete");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o640);
}
