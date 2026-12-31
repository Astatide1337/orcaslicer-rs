//! Projects of OrcaSlicer and Bambu Studio, and the 3MF files of every other program but PrusaSlicer: the reader in
//! upstream `Format/bbs_3mf.cpp`.
mod dense;
use super::*;
use orca_config::Value;
use orca_model::ModelObject;
use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

/// File of an object, empty for the main one, and its number there.
type Key<'a> = (&'a str, i32);

pub fn load_bbs_3mf(path: &Path, flags: LoadStrategy) -> Result<Project> {
    let parts = parts(path, flags)?;
    load(path, flags, 0, parts)
}
/// Without the objects that are not on the plate with this number. The command line reads all files this way.
pub fn load_plate(path: &Path, flags: LoadStrategy, plate: usize) -> Result<Project> {
    let parts = parts(path, flags)?;
    load(path, flags, plate, parts)
}
/// `Model::read_from_archive`, with which the window opens files. Those of PrusaSlicer have a reader of their own.
pub fn read_archive(path: &Path, flags: LoadStrategy) -> Result<Project> {
    let parts = parts(path, flags)?;
    if prusa::is_from_prusa(&parts.entries) {
        let mut project = prusa::load(path, true, &parts.entries)?;
        project.from_prusa = true;
        Ok(project)
    } else {
        load(path, flags, 0, parts)
    }
}
struct Package {
    entries: BTreeMap<String, Vec<u8>>,
    slice_after_settings: bool,
}

fn parts(path: &Path, flags: LoadStrategy) -> Result<Package> {
    // The original visits ZIP entries in order. Slice metadata can only
    // update plates that model_settings.config has already created.
    let mut slice_after_settings = false;
    let mut parts = read_parts(path, |name| {
        if name.eq_ignore_ascii_case(SETTINGS) {
            slice_after_settings = false;
        } else if name.eq_ignore_ascii_case("Metadata/slice_info.config") {
            slice_after_settings = true;
        }
        flags.contains(LoadStrategy::LOAD_AUXILIARY) || !name.starts_with("Auxiliaries/")
    })?;
    if flags.contains(LoadStrategy::RESTORE) {
        archive::restore(path, &mut parts)?;
    }
    Ok(Package { entries: parts, slice_after_settings })
}

/// The model files that a list of relationships names. The first one of all is the main one.
fn relationships<'a>(list: &'a Document<'_>, metadata: &mut BTreeMap<String, String>) -> Vec<&'a str> {
    let mut models = vec![];
    for r in children(list.root_element(), "Relationship") {
        let (kind, target) = (attr(r, "Type"), attr(r, "Target"));
        let bambu = kind.starts_with("http://schemas.bambulab.com/");
        if kind.starts_with("http://schemas.microsoft.com/3dmanufacturing/") && kind.ends_with("3dmodel") {
            models.push(target);
        } else if bambu && kind.ends_with("cover-thumbnail-middle") {
            metadata.insert("Thumbnail_Middle".into(), target.into());
        } else if bambu && kind.ends_with("cover-thumbnail-small") {
            metadata.insert("Thumbnail_Small".into(), target.into());
        }
    }
    models
}

const MODEL_BUDGET: usize = MANY;

struct Reader<'a, 'i> {
    dense: BTreeMap<&'a str, &'a dense::Dense<'a>>,
    objects: BTreeMap<Key<'a>, Node<'a, 'i>>,
    /// Objects whose meshes were read.
    seen: BTreeSet<Key<'a>>,
    /// The original knows a mesh by the number of its object alone, whatever file it is in. When it restores a project
    /// it gives all objects new numbers.
    restoring: bool,
    exact: bool,
    shared: BTreeMap<Key<'a>, (Arc<IndexedTriangleSet>, Transformation)>,
    parts: &'a BTreeMap<String, Vec<u8>>,
    // Limit expansion independently of the compressed input. A compact
    // component graph may reference the same mesh or metadata many times.
    budget: usize,
    text_left: usize,
}
impl<'a> Reader<'a, '_> {
    fn shape(&mut self, key: Key<'a>, channels: &[&str]) -> Result<Shape<'a>> {
        let object = self.objects[&key];
        if let Some(rows) = self.dense.get(key.0).and_then(|d| d.get(object)) {
            return rows.shape(&mut self.budget);
        }
        Shape::read(object, channels, &mut self.budget)
    }
    /// The meshes that an object consists of, level by level.
    fn meshes(&self, key: Key<'a>) -> Result<Vec<(Key<'a>, Transformation)>> {
        let mut queue = VecDeque::from([(key, Transformation::default())]);
        let mut meshes = vec![];
        let mut left = 100_000usize;
        while let Some((key, t)) = queue.pop_front() {
            let Some(&n) = self.objects.get(&key) else { continue };
            let before = queue.len();
            for c in children(n, "components").flat_map(|c| children(c, "component")) {
                left = left.checked_sub(1).ok_or_else(bad)?;
                let file = if key.0.is_empty() { attr(c, "p:path") } else { key.0 };
                queue.push_back(((file, integer(c, "objectid")), t.compose(placement(attr(c, "transform")))));
            }
            if queue.len() == before {
                meshes.push((key, t));
            }
        }
        Ok(meshes)
    }
    /// `_generate_volumes_new`: gives an object its parts, with the settings of the project for them.
    fn fill(
        &mut self,
        obj: &mut ModelObject,
        meshes: &[(Key<'a>, Transformation)],
        dropped: &mut Vec<usize>,
        settings: Option<Node<'a, '_>>,
        ctx: &mut SubstitutionContext,
    ) -> Result<()> {
        let mut unnamed = 0;
        let name = obj.name.clone();
        for &(key, t) in meshes {
            self.budget = self.budget.checked_sub(128).ok_or_else(bad)?;
            self.seen.insert(key);
            let shape = self.shape(key, &PAINT)?;
            if shape.is_empty() {
                continue;
            }
            let part = settings.and_then(|s| {
                let mut parts = children(s, "part").filter(|v| integer(*v, "id") == key.1);
                let first = parts.next()?;
                children(s, "part").nth(obj.volumes.len()).filter(|v| integer(*v, "id") == key.1).or(Some(first))
            });
            let kind = part.map_or(Kind::ModelPart, |s| kind(attr(s, "subtype")));
            let shared = if self.restoring {
                key
            } else {
                let given = part.and_then(|s| children(s, "metadata").find(|m| attr(*m, "key") == "mesh_shared"));
                ("", given.map(|m| decimal(attr(m, "value")) as i32).filter(|id| *id != -1).unwrap_or(key.1))
            };
            let v = if let Some((mesh, centre)) = self.shared.get(&shared) {
                let v = obj.add_shared_volume(mesh.clone(), kind);
                // The original turns the centre by itself, which adds up the last coordinate in another order than `compose`.
                let [x, y, z] = centre.offset();
                let offset = t.matrix.map(|[a, b, c, d]| a * x + b * y + c * z + d);
                v.transform = t;
                v.transform.set_offset(offset);
                v
            } else {
                let mut its = mesh_of(shape.vertices, shape.faces.into_iter())?;
                for (i, property) in shape.properties {
                    its.properties_mut()[i] = property;
                }
                let v = if self.exact {
                    obj.add_shared_volume(Arc::new(its), kind)
                } else {
                    if its.volume() < 0. {
                        its.flip_triangles()
                    }
                    obj.add_volume(its, kind)
                };
                self.shared.insert(shared, (v.mesh.clone(), v.transform));
                v.transform = t.compose(v.transform);
                v
            };
            for (i, slot, text) in shape.paint {
                paint(v, i, slot, text, dropped);
            }
            if let Some(s) = part {
                self.text_left = self.text_left.checked_sub(s.range().len()).ok_or_else(bad)?;
                if let Some(item) = children(s, "metadata").find(|n| attr(*n, "key") == "texture_displacement") {
                    v.displacement =
                        displacement::read(attr(item, "value"), self.parts, &mut self.text_left)?.map(Into::into);
                }
                extras::details(s, v, self.parts, &mut self.budget)?;
                volume_metadata(s, v, ctx)?;
            }
            name_volume(v, &name, &mut unnamed);
            self.text_left = self.text_left.checked_sub(name.len()).ok_or_else(bad)?;
        }
        Ok(())
    }
}

/// The filament that each group of colours stands for. Groups with the same last colour share one.
fn filaments_of_colors(docs: &[(&str, &Document<'_>)]) -> BTreeMap<i32, i32> {
    let mut colors = BTreeMap::new();
    let groups = |doc: &Document<'_>| -> BTreeMap<i32, String> {
        children(doc.root_element(), "resources")
            .flat_map(|r| children(r, "m:colorgroup"))
            .filter_map(|g| Some((integer(g, "id"), attr(children(g, "m:color").last()?, "color").into())))
            .collect()
    };
    for (_, doc) in docs.iter().skip(1) {
        for (id, color) in groups(doc) {
            colors.entry(id).or_insert(color);
        }
    }
    colors.extend(docs.first().map(|d| groups(d.1)).unwrap_or_default());
    let mut filaments = BTreeMap::new();
    let mut of = |color| {
        let next = filaments.len() as i32 + 1;
        *filaments.entry(color).or_insert(next)
    };
    colors.into_iter().map(|(id, color)| (id, of(color))).collect()
}

/// Filaments that the project does not have become the first one.
fn check_filaments(obj: &mut ModelObject, count: usize) {
    let known = |id: i32| id != 0 && (id < 0 || id as usize <= count);
    if !obj.config.int("extruder").is_some_and(known) {
        obj.config.insert("extruder", Value::Int(1));
    }
    if let [v] = obj.volumes.as_mut_slice() {
        v.config.remove("extruder");
        return;
    }
    for v in &mut obj.volumes {
        match v.config.int("extruder") {
            Some(0) => _ = v.config.remove("extruder"),
            Some(id) if !known(id) => v.config.insert("extruder", Value::Int(1)),
            _ => {}
        }
    }
}

/// A single part sits where its object is.
fn center_on_part(obj: &mut ModelObject) {
    if let [v] = obj.volumes.as_mut_slice()
        && let Some(first) = obj.instances.first()
        && !is_approx(first.transform.compose(v.transform).offset(), first.transform.offset())
    {
        for i in &mut obj.instances {
            let d = i.transform.compose(v.transform).offset();
            i.transform.set_offset(d)
        }
        v.transform.set_offset([0.; 3])
    }
}

// bbs_3mf.cpp reads successive signed int prefixes with operator>>.
fn map_entries(mut text: &str) -> String {
    let mut ids = String::new();
    loop {
        text = text.trim_ascii_start();
        let sign = usize::from(text.starts_with(['-', '+']));
        let end = sign + text[sign..].bytes().take_while(u8::is_ascii_digit).count();
        let Ok(id) = text[..end].parse::<i32>() else { break };
        if !ids.is_empty() {
            ids.push(' ');
        }
        ids.push_str(&id.max(1).to_string());
        text = &text[end..];
    }
    ids
}

fn restore_maps(plates: &mut [Plate], doc: &Document<'_>) {
    let mut by_id = plates
        .iter_mut()
        .filter_map(|plate| {
            let id = plate.settings.get("plater_id")?.parse::<i32>().ok()?;
            Some((id, plate))
        })
        .collect::<BTreeMap<_, _>>();
    for node in children(doc.root_element(), "plate") {
        let mut target = None;
        for item in children(node, "metadata") {
            let value = attr(item, "value");
            match attr(item, "key") {
                "index" => target = Some(integer(item, "value")),
                "filament_maps" => {
                    if let Some(plate) = target.and_then(|id| by_id.get_mut(&id)) {
                        plate.settings.insert("filament_maps".into(), map_entries(value));
                    }
                }
                _ => {}
            }
        }
    }
}

fn load(path: &Path, flags: LoadStrategy, only_plate: usize, package: Package) -> Result<Project> {
    let parts = package.entries;
    let mut p = Project::default();
    if flags.contains(LoadStrategy::LOAD_CONFIG) {
        if let Some(data) = parts.get(CONFIG)
            && let Err(e) = p.config.load_json(data, &mut p.substitutions, true)
        {
            p.warnings.push(format!("{CONFIG} {e:?}"))
        }
        extras::presets(&parts, &mut p);
    }
    if flags.contains(LoadStrategy::LOAD_MODEL) {
        read_model(path, flags, only_plate, &parts, &mut p)?;
    }
    if flags.contains(LoadStrategy::LOAD_CONFIG)
        && package.slice_after_settings
        && !p.plates.is_empty()
        && let Some(bytes) = parts.get("Metadata/slice_info.config")
        && let Ok(doc) = xml(bytes)
    {
        restore_maps(&mut p.plates, &doc);
    }
    p.parts = parts;
    Ok(p)
}

fn read_model(
    path: &Path,
    flags: LoadStrategy,
    only_plate: usize,
    parts: &BTreeMap<String, Vec<u8>>,
    p: &mut Project,
) -> Result<()> {
    let list = xml(parts.get("_rels/.rels").ok_or_else(bad)?)?;
    let mut names = relationships(&list, &mut p.metadata);
    let main = *names.first().ok_or_else(bad)?;
    let more = main.rsplit_once('/').map(|(folder, name)| format!("{folder}/_rels/{name}.rels"));
    let more = more.and_then(|name| archive::find(parts, &name)).map(|d| xml(d.1)).transpose()?;
    match &more {
        Some(more) => names.extend(relationships(more, &mut p.metadata)),
        // Other files only count with a list of their own.
        None => names.truncate(1),
    }
    // Many relationships may name the same file.
    let files = names.iter().map(|name| archive::find(parts, name).ok_or_else(bad)).collect::<Result<Vec<_>>>()?;
    let mut compact = BTreeMap::new();
    let mut available = MODEL_BUDGET;
    for &(file, data) in &files {
        if data.len() >= 1024 * 1024 {
            // Cache failed recognition too. Many relationships can alias one large file.
            compact.entry(file).or_insert_with(|| {
                let rows = dense::Dense::extract(data, available)?;
                available -= rows.cost;
                Some(rows)
            });
        }
    }
    let rows = |file: &str| compact.get(file).and_then(Option::as_ref);
    let mut read = BTreeMap::new();
    for &(file, data) in &files {
        if let std::collections::btree_map::Entry::Vacant(e) = read.entry(file) {
            e.insert(xml(rows(file).map_or(data, |d| d.xml.as_bytes()))?);
        }
    }
    let docs: Vec<(&str, &Document<'_>)> = names
        .iter()
        .zip(&files)
        .enumerate()
        .map(|(i, (name, f))| (if i == 0 { "" } else { *name }, &read[f.0]))
        .collect();

    let root = docs[0].1.root_element();
    if root.tag_name().name() != "model" {
        return Err(bad());
    }
    for m in children(root, "metadata") {
        p.metadata.insert(attr(m, "name").into(), m.text().unwrap_or_default().into());
    }
    let written_by = |program| p.metadata.get("Application").and_then(|v| v.strip_prefix(program));
    let generator = written_by("BambuStudio-").or_else(|| written_by("OrcaSlicer-"));
    let orca = p.metadata.get("OrcaSlicer").and_then(|v| FileVersion::parse(v));
    p.native = generator.is_some() || orca.is_some();
    p.version = orca.or_else(|| FileVersion::parse(generator?)).unwrap_or_default();
    let foreign = !p.native && p.metadata.get("orca_published").is_none_or(|v| v != "1");

    // bbs_3mf.cpp emits slic3rpe:text and slic3rpe:shape under a bare
    // <config> root. Expat accepts the prefix, roxmltree requires a binding.
    // Bind it only in the parse buffer, preserving original archive bytes.
    let settings_bytes = parts
        .get(SETTINGS)
        .map(|s| {
            let text = std::str::from_utf8(s).map_err(|_| bad())?;
            Ok::<_, std::io::Error>(if text.contains("<slic3rpe:") && text.contains("<config>") {
                std::borrow::Cow::Owned(text.replacen(
                    "<config>",
                    r#"<config xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">"#,
                    1,
                ))
            } else {
                std::borrow::Cow::Borrowed(text)
            })
        })
        .transpose()?;
    let settings = settings_bytes.as_ref().map(|s| xml(s.as_bytes())).transpose()?;
    let config = settings.as_ref().map(Document::root_element);
    for n in config.into_iter().flat_map(|c| children(c, "plate")) {
        let mut settings = metadata(n);
        // Both spellings update the same option in document order.
        if settings.remove("ixex_parallel_mode").is_some()
            && let Some(item) = children(n, "metadata")
                .filter(|m| matches!(attr(*m, "key"), "ixex_parallel_mode" | "imex_parallel_mode"))
                .last()
        {
            settings.insert("imex_parallel_mode".into(), attr(item, "value").into());
        }
        p.plates.push(Plate {
            settings,
            instances: children(n, "model_instance").map(metadata).collect(),
            ..Plate::default()
        })
    }
    let mut objects = BTreeMap::new();
    for &(name, doc) in &docs {
        for n in children(doc.root_element(), "resources").flat_map(|r| children(r, "object")) {
            let known = ["", "model", "other"].contains(&attr(n, "type"));
            if !known || objects.len() >= MANY || objects.insert((name, integer(n, "id")), n).is_some() {
                return Err(bad());
            }
        }
    }
    let dense = docs.iter().zip(&files).filter_map(|((name, _), (file, _))| rows(file).map(|d| (*name, d))).collect();
    let mut reader = Reader {
        dense,
        objects,
        seen: BTreeSet::new(),
        restoring: flags.contains(LoadStrategy::RESTORE),
        exact: flags.contains(LoadStrategy::EXACT),
        shared: BTreeMap::new(),
        parts,
        budget: MODEL_BUDGET,
        text_left: LIMIT as usize,
    };

    // The objects that are built, in the order of their files and numbers.
    let mut built: BTreeMap<Key<'_>, usize> = BTreeMap::new();
    let mut undropped = BTreeSet::new();
    for item in children(root, "build").flat_map(|b| children(b, "item")) {
        reader.budget = reader.budget.checked_sub(16).ok_or_else(bad)?;
        let key = (attr(item, "p:path"), integer(item, "objectid"));
        if attribute(item, "auto_drop").is_some_and(|v| decimal(v) as i32 == 0) {
            undropped.insert(key.1);
        }
        let resource = *reader.objects.get(&key).ok_or_else(bad)?;
        let index = *built.entry(key).or_insert_with(|| {
            let obj = p.model.add_object();
            let id = attribute(resource, "p:UUID").filter(|id| !id.is_empty()).unwrap_or(attr(resource, "p:uuid"));
            if let Some(number) = id.strip_suffix("-61cb-4c03-9d28-80fed5dfa1dc").filter(|_| p.native) {
                obj.backup_id = u32::from_str_radix(number, 16).ok().filter(|n| *n <= i32::MAX as u32);
            }
            p.model.objects.len() - 1
        });
        let transform = of_instance(placement(attr(item, "transform")));
        let instance = p.model.objects[index].add_instance(transform);
        instance.printable = attribute(item, "printable").is_none_or(|v| decimal(v) as i32 != 0);
    }
    let number = |plate: &&Plate| plate.settings.get("plater_id").and_then(|id| id.parse().ok()) == Some(only_plate);
    let only: Option<BTreeSet<i32>> =
        p.plates.iter().find(number).filter(|_| only_plate <= p.plates.len()).map(|plate| {
            plate.instances.iter().filter_map(|m| m.get("object_id")).map(|id| decimal(id) as i32).collect()
        });
    if foreign {
        if let [obj] = p.model.objects.as_mut_slice() {
            obj.name = path.file_stem().unwrap_or_default().to_string_lossy().into();
        }
        // Every further instance becomes an object, the last one first.
        for (&key, &index) in &built {
            let meshes = reader.meshes(key)?;
            while let Some(mut copy) = p.model.objects[index].split_last_instance() {
                reader.fill(&mut copy, &meshes, &mut p.dropped_paint, None, &mut p.substitutions)?;
                p.model.objects.push(copy);
            }
        }
    }
    let filaments = filaments_of_colors(&docs);
    for (&key, &index) in &built {
        if only.as_ref().is_some_and(|on_plate| !on_plate.contains(&key.1)) {
            continue;
        }
        let meshes = reader.meshes(key)?;
        let settings = config.and_then(|c| children(c, "object").find(|n| integer(*n, "id") == key.1));
        let obj = &mut p.model.objects[index];
        obj.auto_drop = !undropped.contains(&key.1);
        if let Some(s) = settings {
            if let Some(value) = s.attribute("auto_drop") {
                obj.auto_drop = value != "0"
            }
            for (k, v) in metadata(s) {
                if k == "name" { obj.name = v } else { option(&mut obj.config, &k, &v, &mut p.substitutions)? }
            }
        } else {
            let resource = reader.objects[&key];
            obj.name = attr(resource, "name").into();
            if obj.name.is_empty() {
                obj.name = format!("Object_{}", index + 1)
            }
            if let Some(&filament) = filaments.get(&integer(resource, "pid")) {
                obj.config.insert("extruder", Value::Int(filament));
            }
        }
        reader.fill(obj, &meshes, &mut p.dropped_paint, settings, &mut p.substitutions)?;
    }
    // A point that is no number makes the original refuse the file wherever it is.
    for (key, n) in &reader.objects {
        if !reader.seen.contains(key) {
            if let Some(mesh) = reader.dense.get(key.0).and_then(|d| d.get(*n)) {
                reader.budget = reader.budget.checked_sub(mesh.geometry_cost()).ok_or_else(bad)?;
            } else {
                Shape::read(*n, &[], &mut reader.budget)?;
            }
        }
    }
    let numbered: BTreeMap<i32, usize> = built.iter().rev().map(|(key, &index)| (key.1, index)).collect();
    for plate in &p.plates {
        for m in &plate.instances {
            if let Some(i) = m.get("object_id").and_then(|id| numbered.get(&(decimal(id) as i32)))
                && let Some(j) = m.get("instance_id").and_then(|j| j.parse::<usize>().ok())
                && let Some(instance) = p.model.objects[*i].instances.get_mut(j)
            {
                instance.loaded_id = m.get("identify_id").and_then(|v| v.parse().ok()).filter(|&i| i > 0);
            }
        }
    }
    if !flags.contains(LoadStrategy::EXACT) {
        p.model.objects.iter_mut().for_each(center_on_part);
    }
    set_sources(&mut p.model, path);
    let count = p.config.strings("filament_settings_id").map_or(i32::MAX as usize, <[String]>::len);
    p.model.objects.iter_mut().for_each(|o| check_filaments(o, count));
    for a in config.into_iter().flat_map(|c| children(c, "assemble")).flat_map(|a| children(a, "assemble_item")) {
        if let Some(&idx) = numbered.get(&integer(a, "object_id"))
            && let Ok(j) = attr(a, "instance_id").parse::<usize>()
            && let Some(i) = p.model.objects[idx].instances.get_mut(j)
        {
            i.assemble =
                Some((matrix(attr(a, "transform"))?, numbers(attr(a, "offset"))?.try_into().map_err(|_| bad())?));
        }
    }
    profiles(parts, p)?;
    extras::load(parts, p, flags.contains(LoadStrategy::LOAD_CONFIG))?;
    if only.is_some() {
        p.model.objects.retain(|o| !o.volumes.is_empty());
    }
    Ok(())
}

#[test]
fn slice_maps_follow_plate_ids_and_metadata_order() {
    let mut plates = ["3", "1"].map(|id| Plate {
        settings: BTreeMap::from([("plater_id".into(), id.into()), ("filament_maps".into(), "4".into())]),
        ..Plate::default()
    });
    let doc = xml(br#"<config>
        <plate><metadata key="index" value="1"/><metadata key="filament_maps" value="2 0 -1x 7"/></plate>
        <plate><metadata key="index" value="2"/><metadata key="filament_maps" value="9"/></plate>
        <plate><metadata key="filament_maps" value="5"/><metadata key="index" value="3"/></plate>
    </config>"#)
    .unwrap();
    restore_maps(&mut plates, &doc);
    assert_eq!(plates[0].settings["filament_maps"], "4");
    assert_eq!(plates[1].settings["filament_maps"], "2 1 1");
}

#[test]
fn model_only_load_keeps_the_original_plate_map() {
    let package = || {
        Package {
        entries: [
            ("_rels/.rels", r#"<Relationships><Relationship Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="model"/></Relationships>"#),
            ("model", "<model><resources/><build/></model>"),
            (SETTINGS, r#"<config><plate><metadata key="plater_id" value="1"/><metadata key="filament_maps" value="2"/></plate></config>"#),
            ("Metadata/slice_info.config", r#"<config><plate><metadata key="index" value="1"/><metadata key="filament_maps" value="1"/></plate></config>"#),
        ].into_iter().map(|(name,xml)| (name.to_owned(),xml.as_bytes().to_vec())).collect(),
        slice_after_settings: true,
    }
    };
    let model = LoadStrategy::LOAD_MODEL;
    for (flags, expected) in [(model, "2"), (model | LoadStrategy::LOAD_CONFIG, "1")] {
        let p = load(Path::new("project.3mf"), flags, 0, package()).unwrap();
        assert_eq!(p.plates[0].settings["filament_maps"], expected);
    }
}
