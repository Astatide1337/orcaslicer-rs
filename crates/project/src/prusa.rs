//! 3MF files of PrusaSlicer: the reader in upstream `Format/3mf.cpp`. It takes over the objects and what the file says
//! about their parts, but no settings.
use super::*;
use orca_model::{ModelObject, ModelVolume};

pub(super) const RELATIONSHIPS: &str = "3D/_rels/3dmodel.model.rels";
pub(super) const MODEL: &str = "3D/3dmodel.model";
pub(super) const SETTINGS: &str = "Metadata/Slic3r_PE_model.config";
pub(super) const PAINT: [&str; 4] =
    ["slic3rpe:custom_supports", "slic3rpe:custom_seam", "slic3rpe:mmu_segmentation", "slic3rpe:fuzzy_skin"];
/// Everything else that the file says about an object or a part is ignored.
const KEYS: [&str; 12] = [
    "name",
    "volume_type",
    "precise_seam_type",
    "matrix",
    "source_file",
    "source_object_id",
    "source_volume_id",
    "source_offset_x",
    "source_offset_y",
    "source_offset_z",
    "extruder",
    "modifier",
];

pub fn load_3mf(path: &Path, check_version: bool) -> Result<Project> {
    load(path, check_version, &read_parts(path, |_| true)?)
}

/// `PrusaFileParser`: any text after the start of the program's name decides.
pub(super) fn is_from_prusa(parts: &BTreeMap<String, Vec<u8>>) -> bool {
    let Some(doc) = parts.get(MODEL).filter(|_| !parts.contains_key(RELATIONSHIPS)).and_then(|d| xml(d).ok()) else {
        return false;
    };
    let is_name = |n: &Node<'_, '_>| n.has_tag_name("metadata") || n.tag_name().name() == "metadata";
    let mut nodes = doc.descendants().skip_while(|n| !(is_name(n) && attr(*n, "name").contains("Application")));
    nodes.any(|n| n.is_text() && n.text().is_some_and(|t| t.contains("PrusaSlicer")))
}

/// What the model file says until its objects are built.
#[derive(Default)]
struct Reader<'a> {
    shapes: BTreeMap<i32, Shape<'a>>,
    /// Where the objects with a mesh are in the model.
    objects: BTreeMap<i32, usize>,
    components: BTreeMap<i32, Vec<(i32, Transformation)>>,
}
impl<'a> Reader<'a> {
    fn object(&mut self, n: Node<'a, '_>, stem: &str, model: &mut Model, budget: &mut usize) -> Result<()> {
        let mut components = vec![];
        for c in children(n, "components").flat_map(|c| children(c, "component")) {
            let id = integer(c, "objectid");
            if !self.objects.contains_key(&id) && !self.components.contains_key(&id) {
                return Err(bad());
            }
            components.push((id, placement(attr(c, "transform"))));
        }
        if !["", "model"].contains(&attr(n, "type")) {
            return Ok(());
        }
        let id = integer(n, "id");
        let shape = Shape::read(n, &PAINT, budget)?;
        if shape.is_empty() {
            if components.is_empty() {
                self.objects.remove(&id);
                self.components.remove(&id);
            } else {
                self.components.entry(id).or_insert(components);
            }
            return Ok(());
        }
        if self.objects.contains_key(&id) {
            return Err(bad());
        }
        let index = model.objects.len();
        let object = model.add_object();
        object.name = attr(n, "name").into();
        if object.name.is_empty() {
            object.name = format!("{stem}_{}", index + 1);
        }
        self.shapes.entry(id).or_insert(shape);
        self.objects.insert(id, index);
        self.components.entry(id).or_insert_with(|| vec![(id, Transformation::default())]);
        Ok(())
    }
    /// Adds instances of all meshes of an object. A project of PrusaSlicer has no groups, so they lose their connection.
    fn build(
        &self,
        id: i32,
        t: Transformation,
        printable: bool,
        depth: usize,
        model: &mut Model,
        budget: &mut usize,
    ) -> Result<()> {
        *budget = budget.checked_sub(16).filter(|_| depth <= 10).ok_or_else(bad)?;
        let components = self.components.get(&id).ok_or_else(bad)?;
        if let [(only, _)] = components[..]
            && only == id
        {
            let index = *self.objects.get(&id).ok_or_else(bad)?;
            model.objects[index].add_instance(of_instance(t)).printable = printable;
            return Ok(());
        }
        components.iter().try_for_each(|&(id, c)| self.build(id, t.compose(c), printable, depth + 1, model, budget))
    }
}

fn kind(name: &str) -> Kind {
    match name {
        "1" | "ParameterModifier" => Kind::ParameterModifier,
        "NegativeVolume" => Kind::NegativeVolume,
        "SupportEnforcer" => Kind::SupportEnforcer,
        "SupportBlocker" => Kind::SupportBlocker,
        name if name.starts_with("precise_seam_") => super::kind(name),
        _ => Kind::ModelPart,
    }
}

/// What the file says of an object or a part, for the keys that count.
fn known<'a>(n: Node<'a, '_>, kind: &str) -> Result<Vec<(&'a str, &'a str)>> {
    let mut known = vec![];
    for m in children(n, "metadata") {
        let (key, given) = (attr(m, "key"), attr(m, "type"));
        if KEYS.contains(&key) || given == "volume" && key.starts_with("precise_seam_config:") {
            match given {
                "object" | "volume" if given == kind => known.push((key, attr(m, "value"))),
                // The original gives them to the last part. PrusaSlicer writes none in the wrong place.
                "object" | "volume" => {}
                _ => return Err(bad()),
            }
        }
    }
    Ok(known)
}

fn describe(v: &mut ModelVolume, known: &[(&str, &str)], ctx: &mut SubstitutionContext) -> Result<()> {
    let mut mode = Kind::ModelPart;
    for &(key, value) in known {
        match key {
            "name" => v.name = value.into(),
            "modifier" if value == "1" => v.kind = Kind::ParameterModifier,
            "volume_type" => v.kind = kind(value),
            "precise_seam_type" => mode = super::kind(value),
            "matrix" => v.source.transform = matrix(value)?,
            "source_file" => v.source.input_file = value.into(),
            "source_object_id" => v.source.object_idx = Some(decimal(value) as usize),
            "source_volume_id" => v.source.volume_idx = Some(decimal(value) as usize),
            "source_offset_x" => v.source.mesh_offset[0] = decimal(value),
            "source_offset_y" => v.source.mesh_offset[1] = decimal(value),
            "source_offset_z" => v.source.mesh_offset[2] = decimal(value),
            key if key.starts_with("precise_seam_config:") => {}
            _ => option(&mut v.config, key, value, ctx)?,
        }
    }
    if v.kind == Kind::ParameterModifier && mode as i32 >= 5 {
        v.kind = mode;
    }
    if v.kind as i32 >= 5 {
        for (key, value) in known {
            if let Some(key) = key.strip_prefix("precise_seam_config:").filter(|k| !k.is_empty()) {
                option(&mut v.config, key, value, ctx)?;
            }
        }
    }
    Ok(())
}

/// First and last face of a part and what the file says of it.
type Part<'a> = (usize, usize, Vec<(&'a str, &'a str)>);

/// `_generate_volumes`. Files without a version get the transform of a single instance baked into their first part.
fn fill(
    obj: &mut ModelObject,
    shape: &Shape<'_>,
    parts: &[Part<'_>],
    bake: bool,
    dropped: &mut Vec<usize>,
    budget: &mut usize,
    ctx: &mut SubstitutionContext,
) -> Result<()> {
    let mut unnamed = 0;
    let name = obj.name.clone();
    for (first, last, known) in parts {
        let faces = shape.faces.get(*first..=*last).filter(|f| !f.is_empty()).ok_or_else(bad)?;
        let low = *faces.iter().flatten().min().ok_or_else(bad)?;
        let high = *faces.iter().flatten().max().ok_or_else(bad)?;
        let range = usize::try_from(low).map_err(|_| bad())?..=high as usize;
        let vertices = shape.vertices.get(range).ok_or_else(bad)?;
        *budget = budget.checked_sub(vertices.len() + faces.len()).ok_or_else(bad)?;
        let vertices = vertices.to_vec();
        let mut its = mesh_of(vertices, faces.iter().map(|f| f.map(|i| i - low)))?;
        let mut volume = its.volume();
        if let [instance] = obj.instances.as_mut_slice()
            && bake
        {
            let t = std::mem::take(&mut instance.transform);
            its.transform(t, false);
            // The original calculates the new volume from the old one, so mirrored meshes are turned inside out.
            volume = (f64::from(volume) * orca_mesh::determinant(t)) as f32;
        }
        if volume < 0. {
            its.flip_triangles();
        }
        let v = obj.add_volume(its, Kind::ModelPart);
        let painted = &shape.paint[shape.paint.partition_point(|p| p.0 < *first)..];
        for &(face, slot, text) in painted.iter().take_while(|p| p.0 <= *last) {
            paint(v, face - first, slot, text, dropped);
        }
        describe(v, known, ctx)?;
        name_volume(v, &name, &mut unnamed);
    }
    Ok(())
}

pub(super) fn load(path: &Path, check_version: bool, parts: &BTreeMap<String, Vec<u8>>) -> Result<Project> {
    let mut p = Project::default();
    let ctx = &mut p.substitutions;
    let model = &mut p.model;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let doc = xml(parts.get(MODEL).ok_or_else(bad)?)?;
    let root = doc.root_element();
    let version = |key: &str| {
        children(root, "metadata")
            .filter(|m| attr(*m, "name") == key)
            .last()
            .map_or(0, |m| decimal(m.text().unwrap_or_default()) as u32)
    };
    let format = version("slic3rpe:Version3mf");
    let painting = ["FdmSupports", "Seam", "Mm"].map(|kind| version(&format!("slic3rpe:{kind}PaintingVersion")));
    if check_version && format > 2 || painting.iter().any(|v| *v > 1) {
        return Err(bad());
    }

    let mut budget = 8_000_000;
    // Parts may overlap, and every one of them holds a copy of its vertices and faces.
    let mut copied = 32_000_000;
    let mut reader = Reader::default();
    for n in children(root, "resources").flat_map(|r| children(r, "object")) {
        reader.object(n, &stem, model, &mut budget)?;
    }
    for item in children(root, "build").flat_map(|b| children(b, "item")) {
        let printable = attribute(item, "printable").is_none_or(|v| decimal(v) as i32 != 0);
        let t = placement(attr(item, "transform"));
        reader.build(integer(item, "objectid"), t, printable, 1, model, &mut budget)?;
    }
    // The original removes objects that are not built, but still finds the others by their old places.
    for index in reader.objects.values() {
        if model.objects.get(*index).ok_or_else(bad)?.instances.is_empty() {
            model.objects.remove(*index);
        }
    }
    let bake = format == 0;
    if bake {
        if let [object] = model.objects.as_mut_slice() {
            object.name = stem.into_owned();
        }
        for index in 0..model.objects.len() {
            if model.objects[index].instances.len() < 2 {
                continue;
            }
            let id = reader.objects.iter().find(|o| *o.1 == index).ok_or_else(bad)?.0;
            let shape = &reader.shapes[id];
            while let Some(mut copy) = split_last(&mut model.objects[index]) {
                fill(
                    &mut copy,
                    shape,
                    &[(0, shape.faces.len() - 1, vec![])],
                    bake,
                    &mut p.dropped_paint,
                    &mut copied,
                    ctx,
                )?;
                model.objects.push(copy);
            }
        }
    }
    let settings = parts.get(SETTINGS).map(|s| xml(s)).transpose()?;
    let mut described = BTreeMap::new();
    for n in settings.iter().flat_map(|s| children(s.root_element(), "object")) {
        if described.insert(integer(n, "id"), n).is_some() {
            return Err(bad());
        }
    }
    for (id, &index) in &reader.objects {
        let object = model.objects.get_mut(index).ok_or_else(bad)?;
        let shape = &reader.shapes[id];
        let mut parts = vec![(0, shape.faces.len() - 1, vec![])];
        if let Some(n) = described.get(id) {
            for (key, value) in known(*n, "object")? {
                if key == "name" {
                    object.name = value.into();
                } else {
                    option(&mut object.config, key, value, ctx)?;
                }
            }
            let face = |n, key| usize::try_from(integer(n, key)).map_err(|_| bad());
            parts = children(*n, "volume")
                .map(|v| Ok((face(v, "firstid")?, face(v, "lastid")?, known(v, "volume")?)))
                .collect::<Result<_>>()?;
        }
        if !object.volumes.is_empty() || parts.iter().any(|p| p.0 > p.1) {
            return Err(bad());
        }
        fill(object, shape, &parts, bake, &mut p.dropped_paint, &mut copied, ctx)?;
    }
    set_sources(model, path);
    for index in 0..model.objects.len() {
        while let Some(copy) = split_last(&mut model.objects[index]) {
            model.objects.push(copy);
        }
    }
    Ok(p)
}

/// A copy of an object that takes its last instance over. Copies have a filament.
fn split_last(object: &mut ModelObject) -> Option<ModelObject> {
    let mut copy = object.split_last_instance()?;
    if copy.config.int("extruder").unwrap_or_default() == 0 {
        copy.config.insert("extruder", orca_config::Value::Int(1));
    }
    Some(copy)
}
