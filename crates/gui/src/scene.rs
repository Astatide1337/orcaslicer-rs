//! Plater.cpp, Selection.cpp. History snapshots share immutable mesh storage.
use crate::prime_tower::{Relocated, Tower};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::Transformation;
use orca_model::{Model, ModelObject};
use orca_plates::{PartPlateList, Shapes};
use orca_presets::publish;
use orca_project::{self as project, LoadStrategy as Load};
use std::{collections::BTreeSet, path::Path};

/// What the author published, and the values.
pub type Import = (publish::Published, DynamicConfig);

#[derive(Clone)]
pub struct Scene {
    pub cad: Option<std::sync::Arc<Vec<u8>>>,
    pub details: crate::pages::Details,
    pub calibration: Option<(orca_calibration::Mode, orca_calibration::Params)>,
    pub original: Option<std::sync::Arc<project::Project>>,
    pub artwork: Option<std::sync::Arc<crate::bed::Artwork>>,
    pub model: Model,
    pub config: DynamicConfig,
    pub plates: PartPlateList,
    pub current: usize,
    pub focus: Option<orca_model::ObjectId>,
    pub selected: BTreeSet<usize>,
    /// What the purge bar of each plate was made for.
    pub purge: Vec<Option<[i64; 15]>>,
    /// The prime tower that each plate shows.
    pub towers: Vec<Option<Tower>>,
}

impl Default for Scene {
    fn default() -> Self {
        let config = DynamicConfig::full_print_config();
        let plates = bed(&config);
        Self {
            cad: None,
            calibration: None,
            original: None,
            details: Default::default(),
            artwork: None,
            model: Model::default(),
            config,
            plates,
            current: 0,
            focus: None,
            selected: BTreeSet::new(),
            purge: vec![],
            towers: vec![],
        }
    }
}

pub(super) fn bed(c: &DynamicConfig) -> PartPlateList {
    let bed = c.points("printable_area").to_vec();
    let span = |i: usize| {
        bed.iter().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max)
            - bed.iter().map(|p| p[i]).fold(f64::INFINITY, f64::min)
    };
    PartPlateList::new([span(0), span(1), c.float("printable_height").unwrap_or_default()], Shapes::read(c))
}

#[derive(Default)]
pub struct Editor {
    pub scene: Scene,
    past: Vec<Scene>,
    future: Vec<Scene>,
    clipboard: Vec<ModelObject>,
    part_clipboard: Option<ModelObject>,
    pub revision: u64,
    dragging: bool,
    pub placement: crate::arranging::Placement,
    /// What the last arranging has to say.
    pub notices: Vec<orca_plates::Notice>,
    pub relocated: Vec<Relocated>,
}

impl Editor {
    pub fn end_drag(&mut self) {
        // The purge bar waits until the parts are let go.
        if std::mem::take(&mut self.dragging) {
            let purge = self.scene.sync_purge_tower().unwrap_or(true);
            let moved = self.settle(true);
            if purge || moved {
                self.revision += 1;
            }
        }
    }
    pub fn transform(&mut self, tool: Tool, axis: usize, delta: f64, drag: bool) -> Result<(), String> {
        if delta == 0. {
            return Ok(());
        }
        self.stroke(drag, |s| {
            s.transform(tool, axis, delta);
            Ok(())
        })
    }
    pub fn stroke(&mut self, drag: bool, f: impl FnOnce(&mut Scene) -> Result<(), String>) -> Result<(), String> {
        if drag && self.dragging {
            let mut next = self.scene.clone();
            f(&mut next)?;
            next.plates.reload_all_objects(&next.model)?;
            self.scene = next;
            self.revision += 1;
        } else {
            self.edit(f)?;
        }
        self.dragging = drag;
        Ok(())
    }
    /// Says whether a tower changed.
    fn settle(&mut self, compare: bool) -> bool {
        let before = compare.then(|| (self.scene.towers.clone(), self.scene.config.clone()));
        match self.scene.settle_towers() {
            Ok(moved) => self.relocated.extend(moved),
            Err(_) => return true,
        }
        before.is_some_and(|(towers, c)| towers != self.scene.towers || !c.diff(&self.scene.config).is_empty())
    }
    pub fn edit(&mut self, f: impl FnOnce(&mut Scene) -> Result<(), String>) -> Result<(), String> {
        self.end_drag();
        let mut next = self.scene.clone();
        f(&mut next)?;
        next.plates.reload_all_objects(&next.model)?;
        next.current = next.current.min(next.plates.plates.len() - 1);
        next.sync_purge_tower()?;
        let count = self.scene.plates.plates.len();
        // An opened project brings the places of its towers along.
        let opened = next.original.as_ref().map(std::sync::Arc::as_ptr)
            != self.scene.original.as_ref().map(std::sync::Arc::as_ptr);
        if next.plates.plates.len() > count && !opened {
            next.default_towers(count, true)?;
        }
        self.past.push(std::mem::replace(&mut self.scene, next));
        self.settle(false);
        if self.past.len() > 64 {
            self.past.remove(0);
        }
        self.future.clear();
        self.revision += 1;
        Ok(())
    }
    #[cfg(test)]
    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        self.load_project(path, false).map(|_| ())
    }
    /// Returns the settings of a published project, which apply to the user's own presets.
    pub fn load_project(&mut self, path: &Path, geometry_only: bool) -> Result<Option<Import>, String> {
        let mut import = None;
        self.edit(|s| {
            let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if s.calibration.is_some() && ext != "3mf" {
                return Err("Start a new project before importing into a calibration print".into());
            }
            let index = s.model.objects.len();
            match ext.as_str() {
                "obj" => {
                    project::load_obj(&mut s.model, path, None).map_err(|e| e.to_string())?;
                }
                "stl" => project::load_stl(&mut s.model, path, None, 80).map_err(|e| e.to_string())?,
                "3mf" => {
                    let mut p = project::read_archive(
                        path,
                        Load::LOAD_MODEL
                            | Load::LOAD_AUXILIARY
                            | Load::LOAD_CONFIG
                            | Load::ADD_DEFAULT_INSTANCES
                            | Load::CHECK_VERSION,
                    )
                    .map_err(|e| e.to_string())?;
                    if p.model.objects.is_empty() {
                        return Err("Empty project".into());
                    }
                    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
                    let published = publish::read(&p.metadata, &mut ctx).filter(|_| !geometry_only);
                    if (p.native || published.is_some()) && !geometry_only {
                        let config = std::mem::take(&mut s.config);
                        *s = Scene::default();
                        if published.is_some() {
                            s.config = config;
                            p.presets.clear();
                            publish::strip(&mut p.metadata);
                            import = published;
                        } else {
                            s.config.apply(&p.config, true).map_err(|e| e.to_string())?;
                        }
                        s.plates = bed(&s.config);
                        s.model = std::mem::take(&mut p.model);
                        if !p.plates.is_empty() {
                            s.plates.load_from_3mf_structure(&s.model, &p.plates)?;
                        }
                        s.cad = [crate::design::RECIPE, "Metadata/SnapOrca_cad.bin"].into_iter().find_map(|path| {
                            p.parts
                                .iter()
                                .find(|(key, _)| key.eq_ignore_ascii_case(path))
                                .map(|(_, data)| std::sync::Arc::new(data.clone()))
                        });
                        p.parts.retain(|name, _| name.starts_with("Auxiliaries/"));
                        s.original = Some(std::sync::Arc::new(p));
                        return Ok(());
                    }
                    if s.calibration.is_some() {
                        return Err("Start a new project before importing into a calibration print".into());
                    }
                    s.model.objects.extend(p.model.objects);
                }
                _ => return Err("Expected STL, OBJ or 3MF".into()),
            }
            let [x, y, _] = s.center();
            for o in &mut s.model.objects[index..] {
                if o.instances.is_empty() {
                    o.center_around_origin(true);
                    o.add_instance(Default::default());
                }
                let [cx, cy, _] = o.bounding_box_exact().center();
                o.translate_instances([x - cx, y - cy, 0.]);
                o.ensure_on_bed(false);
            }
            s.selected = (index..s.model.objects.len()).collect();
            Ok(())
        })?;
        Ok(import)
    }
    pub fn enabled(&self, id: &str) -> bool {
        match id {
            "undo" => !self.past.is_empty(),
            "redo" => !self.future.is_empty(),
            "reload_from_disk" => {
                !self.scene.selected.is_empty()
                    && self.scene.original.is_none()
                    && self.scene.selected.iter().all(|&i| {
                        let obj = &self.scene.model.objects[i];
                        let ext = Path::new(&obj.input_file)
                            .extension()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_ascii_lowercase();
                        obj.volumes.len() == 1 && matches!(ext.as_str(), "obj" | "stl")
                    })
            }
            "fill_copies" | "fill_instances" => self.fill_source().is_some(),
            "delete_plate" => self.scene.plates.plates.len() > 1,
            "add_instance" => self.scene.selected.len() == 1,
            "remove_instance" => {
                self.scene.selected.len() == 1
                    && self.scene.selected.iter().all(|&i| self.scene.model.objects[i].instances.len() > 1)
            }
            "toggle_printable" => self.scene.printable_target().is_some(),
            "toggle_auto_drop"
            | "clone_selected"
            | "move_selection_left"
            | "move_selection_right"
            | "move_selection_up"
            | "move_selection_down"
            | "rotate_selection_left"
            | "rotate_selection_right"
            | "copy"
            | "cut"
            | "delete_selected"
            | "gizmo_move"
            | "gizmo_scale"
            | "gizmo_rotate" => !self.scene.selected.is_empty(),
            "paste" => !self.clipboard.is_empty() || self.part_clipboard.is_some() && self.scene.selected.len() == 1,
            "arrange_plate" | "orient_plate" => {
                self.scene.plates.plates[self.scene.current].instances().next().is_some()
            }
            "arrange" | "orient" | "select_all_plates" | "select_all" | "delete_all" => {
                !self.scene.model.objects.is_empty()
            }
            "new_project" | "add_plate" => true,
            _ => false,
        }
    }
    /// Pastes the selection next to itself without touching the clipboard.
    pub fn clone_selected(&mut self, times: usize) -> Result<(), String> {
        let (objects, part) = self.scene.copies();
        self.edit(|s| match &part {
            Some(part) => s.paste_part(part, times),
            None => s.paste_objects(&objects, times),
        })
    }
    pub fn command(&mut self, id: &str) -> Result<(), String> {
        self.end_drag();
        if !self.enabled(id) {
            return Err(format!("Unavailable: {id}"));
        }
        match id {
            "undo" | "redo" => {
                let (from, to) =
                    if id == "undo" { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
                if let Some(s) = from.pop() {
                    to.push(std::mem::replace(&mut self.scene, s));
                    self.revision += 1;
                }
                return Ok(());
            }
            "copy" | "cut" => {
                (self.clipboard, self.part_clipboard) = self.scene.copies();
                if id == "copy" {
                    return Ok(());
                }
            }
            "select_all" => {
                self.scene.focus = None;
                self.scene.selected = self.scene.objects_on_plate();
                return Ok(());
            }
            "select_all_plates" => {
                self.scene.focus = None;
                self.scene.selected = (0..self.scene.model.objects.len()).collect();
                return Ok(());
            }
            "paste" => {
                if let Some(part) = self.part_clipboard.clone() {
                    return self.edit(|s| s.paste_part(&part, 1));
                }
                let objects = self.clipboard.clone();
                return self.edit(|s| s.paste_objects(&objects, 1));
            }
            "clone_selected" => return self.clone_selected(1),
            "arrange" => return self.arrange(None),
            "arrange_plate" => return self.arrange(Some(self.scene.current)),
            "fill_copies" | "fill_instances" => return self.fill(id == "fill_instances"),
            _ => {}
        }
        let orient = self.placement.orient;
        self.edit(|s| {
            match id {
                "new_project" => *s = Scene::default(),
                "add_plate" => {
                    s.current = s.plates.create_plate(&mut s.model, true)?;
                    s.selected.clear();
                }
                "delete_plate" => {
                    s.plates.delete_plate(&mut s.model, s.current)?;
                    for key in ["wipe_tower_x", "wipe_tower_y"] {
                        let mut v = s.config.floats(key).unwrap_or_default().to_vec();
                        if v.len() > 1 && s.current < v.len() {
                            v.remove(s.current);
                            s.config.set(key, orca_config::Value::Floats(v)).map_err(|e| e.to_string())?;
                        }
                    }
                    s.selected.clear();
                }
                "rotate_selection_left" => s.transform(Tool::Rotate, 2, 45.),
                "rotate_selection_right" => s.transform(Tool::Rotate, 2, -45.),
                "add_instance" => {
                    let d = s.instance_offset();
                    let o = &mut s.model.objects[*s.selected.first().unwrap()];
                    let t = o
                        .instances
                        .iter()
                        .find(|v| Some(v.id) == s.focus)
                        .or(o.instances.last())
                        .ok_or("Missing instance")?
                        .transform;
                    o.add_instance(t).translate([d, d, 0.]);
                }
                "remove_instance" => {
                    let i = *s.selected.first().unwrap();
                    let o = &mut s.model.objects[i];
                    let k = o.instances.iter().position(|v| Some(v.id) == s.focus).unwrap_or(o.instances.len() - 1);
                    o.instances.remove(k);
                    s.focus = None;
                }
                "reload_from_disk" => {
                    for &i in &s.selected {
                        let obj = &mut s.model.objects[i];
                        let path = Path::new(&obj.input_file);
                        let mut model = Model::default();
                        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("obj")) {
                            project::load_obj(&mut model, path, None).map_err(|e| e.to_string())?;
                        } else {
                            project::load_stl(&mut model, path, None, 80).map_err(|e| e.to_string())?;
                        }
                        let mut source = model.objects.remove(0);
                        source.center_around_origin(true);
                        let mut volume = source.volumes.remove(0);
                        let old = &obj.volumes[0];
                        volume.id = old.id;
                        volume.name.clone_from(&old.name);
                        volume.config.clone_from(&old.config);
                        obj.volumes[0] = volume;
                        if obj.auto_drop {
                            obj.ensure_on_bed(false);
                        }
                    }
                }
                "toggle_printable" | "toggle_auto_drop" => {
                    let target = s.printable_target();
                    let focus = s.focus();
                    for &i in &s.selected {
                        let o = &mut s.model.objects[i];
                        if id == "toggle_printable" {
                            let printable = target.ok_or("Select an object")?;
                            if let Some(inst) = o.instances.iter_mut().find(|v| Some(v.id) == focus) {
                                inst.printable = printable;
                            } else {
                                for inst in &mut o.instances {
                                    inst.printable = printable;
                                }
                            }
                            o.printable = o.instances.iter().any(|v| v.printable);
                        } else {
                            o.auto_drop = !o.auto_drop;
                            if o.auto_drop {
                                o.ensure_on_bed(false);
                            }
                        }
                    }
                }
                "delete_selected" | "cut" | "delete_all" => {
                    if id != "delete_all"
                        && let Some(f) = s.focus()
                    {
                        let o = &mut s.model.objects[*s.selected.first().unwrap()];
                        if let Some(j) = o.volumes.iter().position(|v| v.id == f) {
                            o.volumes.remove(j);
                            if !o.volumes.iter().any(|v| v.is_model_part()) {
                                return Err("Cannot delete the last part".into());
                            }
                            s.focus = None;
                            return Ok(());
                        }
                        if o.instances.len() > 1
                            && let Some(j) = o.instances.iter().position(|v| v.id == f)
                        {
                            o.instances.remove(j);
                            s.focus = None;
                            return Ok(());
                        }
                    }
                    if id == "delete_all" {
                        s.model.objects.clear()
                    } else {
                        for &i in s.selected.iter().rev() {
                            s.model.objects.remove(i);
                        }
                    }
                    s.selected.clear();
                }
                "orient" | "orient_plate" => {
                    let selected = if id == "orient_plate" { s.objects_on_plate() } else { s.selected.clone() };
                    for (i, o) in s.model.objects.iter_mut().enumerate() {
                        if selected.is_empty() || selected.contains(&i) {
                            if o.instances
                                .iter()
                                .enumerate()
                                .any(|(j, _)| s.plates.find_instance((i, j)).is_some_and(|p| s.plates.plates[p].locked))
                            {
                                continue;
                            }
                            let result =
                                orca_arrange::orient_mesh(&o.mesh(), orient).map_err(|_| "Could not orient mesh")?;
                            for volume in &mut o.volumes {
                                volume.rotate(result.angle, result.axis);
                            }
                            o.center_around_origin(true);
                            o.ensure_on_bed(false);
                        }
                    }
                }
                _ => return Err(format!("Unknown command: {id}")),
            }
            Ok(())
        })
    }
}

#[derive(Default, PartialEq, Clone, Copy)]
pub enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
}
impl Scene {
    /// The selected objects, or one object holding only the selected part.
    fn copies(&self) -> (Vec<ModelObject>, Option<ModelObject>) {
        let focus = self.focus();
        let (mut objects, mut part) = (vec![], None);
        for &i in &self.selected {
            let mut copy = self.model.objects[i].clone();
            if copy.volumes.iter().any(|v| Some(v.id) == focus) {
                copy.volumes.retain(|v| Some(v.id) == focus);
                part = Some(copy);
            } else {
                if copy.instances.iter().any(|v| Some(v.id) == focus) {
                    copy.instances.retain(|v| Some(v.id) == focus);
                }
                objects.push(copy);
            }
        }
        (objects, part)
    }
    pub(crate) fn instance_offset(&self) -> f64 {
        0.05 * self.plates.size[0].max(self.plates.size[1])
    }
    pub fn objects_on_plate(&self) -> BTreeSet<usize> {
        self.plates.plates[self.current].instances().map(|k| k.0).collect()
    }
    /// One instance is selected, and it is not a part of a cut object.
    pub fn can_mirror(&self) -> bool {
        let [i] = self.selected.iter().copied().collect::<Vec<_>>()[..] else { return false };
        let o = &self.model.objects[i];
        o.cut_id.is_none() && (o.instances.len() == 1 || o.instances.iter().any(|v| Some(v.id) == self.focus()))
    }
    /// `Selection::mirror` about the middle of the selected instance, or part of it.
    pub fn mirror(&mut self, axis: usize) -> Result<(), String> {
        let focus = self.focus();
        let o = &mut self.model.objects[*self.selected.first().ok_or("Select an object first.")?];
        let one = o.instances.iter().position(|v| Some(v.id) == focus).unwrap_or(0);
        let part = o.volumes.iter().position(|v| Some(v.id) == focus);
        let old = o.instances.get(one).ok_or("Missing instance")?.transform;
        let bounds = match part {
            Some(p) => orca_mesh::TriangleMesh::new((*o.volumes[p].mesh).clone())
                .transformed_bounding_box(old.compose(o.volumes[p].transform)),
            None => o.instance_bounding_box(&o.instances[one], false),
        };
        let mut mirror = Transformation::default();
        mirror.matrix[axis][axis] = -1.;
        mirror.matrix[axis][3] = bounds.min[axis] + bounds.max[axis];
        let low: Vec<_> = o.instances.iter().map(|i| o.instance_bounding_box(i, false).min[2]).collect();
        if let Some(p) = part {
            let t = &mut o.volumes[p].transform;
            *t = old.inverse().compose(mirror).compose(old).compose(*t);
        } else {
            let new = mirror.compose(old);
            for (i, instance) in o.instances.iter_mut().enumerate() {
                if i == one {
                    instance.transform = new;
                    continue;
                }
                // The other instances keep their place and their turn to this one.
                let mut offset = instance.transform.offset();
                offset[2] = new.offset()[2];
                let turn = instance.transform.without_offset().compose(old.without_offset().inverse());
                instance.transform = turn.compose(new.without_offset());
                instance.transform.set_offset(offset);
            }
        }
        const SINKING: f64 = -0.001f32 as f64;
        for (i, before) in low.into_iter().enumerate().filter(|_| o.auto_drop) {
            let z = o.instance_bounding_box(&o.instances[i], false).min[2];
            if before >= SINKING || z > SINKING {
                o.instances[i].translate([0., 0., -z]);
            }
        }
        Ok(())
    }
    /// `PartPlateList::duplicate_plate`
    pub fn duplicate_plate(&mut self) -> Result<(), String> {
        let from = self.current;
        let to = self.plates.create_plate(&mut self.model, true)?;
        let [a, b] = [from, to].map(|i| self.plates.plates[i].origin);
        for i in self.plates.plates[from].instances().map(|(o, _)| o).collect::<BTreeSet<_>>() {
            let mut copy = self.model.objects[i].duplicate();
            copy.translate_instances(std::array::from_fn(|k| b[k] - a[k]));
            self.model.objects.push(copy);
        }
        Ok(())
    }
    /// The usual size of a new shape.
    pub fn primitive_side(&self) -> f64 {
        0.1 * self.plates.size[0].max(self.plates.size[1])
    }
    pub fn center(&self) -> [f64; 3] {
        let [x, y, _] = self.plates.plates[self.current].origin;
        let [w, h, _] = self.plates.size;
        // The middle of a round plate is usually its origin.
        let low = |i: usize| self.plates.shapes.bed.iter().map(|p| p[i]).reduce(f64::min).unwrap_or(0.);
        [x + low(0) + w / 2., y + low(1) + h / 2., 0.]
    }
    pub fn transform(&mut self, tool: Tool, axis: usize, delta: f64) {
        let focus = self.focus();
        for &i in &self.selected {
            let o = &mut self.model.objects[i];
            let part = o.volumes.iter().position(|v| Some(v.id) == focus);
            let one = o.instances.iter().any(|v| Some(v.id) == focus);
            let targets = o
                .instances
                .iter_mut()
                .filter(|v| part.is_none() && (!one || Some(v.id) == focus))
                .map(|v| &mut v.transform)
                .chain(o.volumes.iter_mut().filter(|v| Some(v.id) == focus).map(|v| &mut v.transform));
            for t in targets {
                match tool {
                    Tool::Move => {
                        let mut v = t.offset();
                        v[axis] += delta;
                        t.set_offset(v);
                    }
                    Tool::Rotate => {
                        let mut v = t.decompose().map_or([0.; 3], |d| d.angles());
                        v[axis] += delta.to_radians();
                        t.set_rotation(v);
                    }
                    Tool::Scale => {
                        let mut v = t.decompose().map_or([1.; 3], |d| d.scaling_factor());
                        v[axis] = (v[axis] + delta / 100.).max(0.001);
                        t.set_scaling_factor(v);
                    }
                }
            }
            if tool != Tool::Move && part.is_none() && !one {
                o.ensure_on_bed(false);
            }
        }
    }
}

impl Scene {
    pub fn refresh_bed(&mut self) -> Result<(), String> {
        let next = bed(&self.config);
        if next.size.iter().any(|x| !x.is_finite() || *x <= 0.) {
            return Err("Invalid bed dimensions".into());
        }
        let changed = next.size != self.plates.size
            || next.shapes.bed != self.plates.shapes.bed
            || next.shapes.areas != self.plates.shapes.areas;
        self.plates.set_shapes(next.shapes);
        self.plates.reset_size(&mut self.model, next.size, true)?;
        if changed { self.default_towers(0, true) } else { Ok(()) }
    }
}

impl Editor {
    #[cfg(test)]
    pub fn load_many(&mut self, paths: &[std::path::PathBuf], multipart: bool, auto: bool) -> Result<(), String> {
        let paint = crate::import::Batch::new(paths.to_vec(), multipart, auto).map_err(|e| e.to_string())?.decode()?;
        self.insert_models(paint.model, multipart, auto, None)
    }
    pub fn insert_models(
        &mut self,
        model: Model,
        multipart: bool,
        auto: bool,
        config: Option<DynamicConfig>,
    ) -> Result<(), String> {
        self.edit(|s| {
            if s.calibration.is_some() {
                return Err("Start a new project before importing into a calibration print".into());
            }
            if let Some(c) = config {
                s.config = c;
            }
            let first = s.model.objects.len();
            for (id, material) in model.materials {
                s.model.materials.entry(id).or_insert(material);
            }
            s.model.objects.extend(model.objects);
            if multipart && s.model.objects.len() > first + 1 {
                let rest = s.model.objects.split_off(first + 1);
                for object in rest {
                    s.model.objects[first].volumes.extend(object.volumes);
                }
            }
            let [x, y, _] = s.center();
            for o in &mut s.model.objects[first..] {
                o.auto_drop = auto;
                if o.instances.is_empty() {
                    if auto {
                        o.center_around_origin(true);
                    }
                    o.add_instance(Default::default());
                }
                if auto {
                    let [cx, cy, _] = o.bounding_box_exact().center();
                    o.translate_instances([x - cx, y - cy, 0.]);
                    o.ensure_on_bed(false);
                } else {
                    o.translate_instances([x, y, 0.]);
                }
            }
            s.selected = (first..s.model.objects.len()).collect();
            Ok(())
        })
    }
    pub fn clear_history(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}
