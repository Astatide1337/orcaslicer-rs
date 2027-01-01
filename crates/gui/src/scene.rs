//! Plater.cpp, Selection.cpp. History snapshots share immutable mesh storage.
use crate::prime_tower::{Relocated, Tower};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::Transformation;
use orca_model::{Model, ModelObject};
use orca_plates::{PartPlateList, Shapes};
use orca_presets::publish;
use orca_project::{self as project, LoadStrategy as Load};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// What the author published, and the values.
pub type Import = (publish::Published, DynamicConfig);

#[derive(Clone)]
pub struct Scene {
    /// Names what the undo history holds; a step back or forth brings it along.
    pub(crate) state: u64,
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
    /// More parts or copies of the same object, selected along with the focused one.
    pub also: (Option<orca_model::ObjectId>, BTreeSet<orca_model::ObjectId>),
    pub selected: BTreeSet<usize>,
    /// What the purge bar of each plate was made for.
    pub purge: Vec<Option<[i64; 15]>>,
    /// The prime tower that each plate shows.
    pub towers: Vec<Option<Tower>>,
    /// The sliced towers by plate, until something else than their place changes.
    pub real_towers: BTreeMap<usize, std::sync::Arc<Vec<[glam::Vec3; 3]>>>,
    pub(crate) clearance: crate::clearance::Shown,
}

impl Default for Scene {
    fn default() -> Self {
        let config = DynamicConfig::full_print_config();
        let plates = bed(&config);
        Self {
            state: 0,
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
            also: Default::default(),
            selected: BTreeSet::new(),
            purge: vec![],
            towers: vec![],
            real_towers: Default::default(),
            clearance: Default::default(),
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
    /// Revisions accounted for by the undo stack or the saved configuration.
    tracked: u64,
    /// The steps of the Design tab, which are apart from those of the plate.
    pub recipes: crate::design::Recipes,
    dragging: bool,
    /// The button was let go in this frame. What comes now still belongs to the drag.
    released: bool,
    pub placement: crate::arranging::Placement,
    /// What the last arranging has to say.
    pub notices: Vec<orca_plates::Notice>,
    pub relocated: Vec<Relocated>,
    /// Parts that a tool holds, and the tool.
    pub landing: Option<(crate::manipulation::Places, Tool)>,
}

impl Scene {
    /// A copy is where it stands in the assembly view until it is moved there.
    pub fn start_assembly(&mut self) {
        for i in self.model.objects.iter_mut().flat_map(|o| &mut o.instances) {
            i.assemble.get_or_insert((i.transform, [0.; 3]));
        }
    }
}
impl Editor {
    pub fn dragging(&self) -> bool {
        self.dragging
    }
    pub fn end_drag(&mut self) {
        // The purge bar waits until the parts are let go.
        self.released = std::mem::take(&mut self.dragging);
        if self.released {
            if let Some((places, tool)) = self.landing.take() {
                self.scene.land(&places, tool);
                let _ = self.scene.plates.reload_all_objects(&self.scene.model);
                self.changed();
            }
            let purge = self.scene.sync_purge_tower().unwrap_or(true);
            let moved = self.settle(true);
            if purge || moved {
                self.changed();
            }
        }
    }
    #[cfg(test)]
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
        if drag && (self.dragging || self.released) {
            let mut next = self.scene.clone();
            f(&mut next)?;
            next.plates.reload_all_objects(&next.model)?;
            self.scene = next;
            self.changed();
            if std::mem::take(&mut self.released) {
                self.dragging = true;
                self.end_drag();
                self.released = false;
                return Ok(());
            }
        } else {
            self.edit(f)?;
        }
        self.dragging = drag;
        Ok(())
    }
    /// Goes on with the edit before, so that one step of undo takes back both.
    pub fn amend(&mut self, f: impl FnOnce(&mut Scene)) {
        f(&mut self.scene);
        self.changed();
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
    /// Changes settings of the whole project, which leave no step to undo.
    pub fn configure(&mut self, f: impl FnOnce(&mut Scene) -> Result<(), String>) -> Result<(), String> {
        self.end_drag();
        let (past, future) = (std::mem::take(&mut self.past), std::mem::take(&mut self.future));
        let (state, history) = (self.scene.state, self.tracked);
        let result = self.edit(f);
        // No step takes this back, so it counts as a change outside the history.
        (self.scene.state, self.tracked) = (state, history);
        (self.past, self.future) = (past, future);
        result
    }
    /// Only for edits whose entire effect is represented by the configuration.
    /// Other operations (e.g. remapping filaments) can also modify model geometry.
    pub fn configure_fields(&mut self, apply: impl FnOnce(&mut Scene) -> Result<(), String>) -> Result<(), String> {
        self.configure(apply)?;
        self.tracked += 1;
        Ok(())
    }
    fn changed(&mut self) {
        self.revision += 1;
        self.tracked += 1;
        self.scene.state = self.revision;
    }
    /// The undo position and revisions outside both history and field edits.
    pub fn saved_state(&self) -> (u64, u64) {
        (self.scene.state, self.revision - self.tracked + self.recipes.revision)
    }
    /// `Plater::priv::undo_redo_to`: the settings stay as they are, and the towers get their places back.
    fn step(&mut self, undo: bool) -> Result<(), String> {
        let (from, to) = if undo { (&mut self.past, &mut self.future) } else { (&mut self.future, &mut self.past) };
        let Some(mut next) = from.pop() else { return Ok(()) };
        let mut config = self.scene.config.clone();
        for key in ["wipe_tower_x", "wipe_tower_y"] {
            if let Some(v) = next.config.get(key) {
                config.insert(key, v.value.clone());
            }
        }
        let changed = !next.config.diff(&config).is_empty();
        next.artwork.clone_from(&self.scene.artwork);
        next.cad.clone_from(&self.scene.cad);
        next.config = config;
        if changed {
            next.real_towers.clear();
            next.plates.set_shapes(self.scene.plates.shapes.clone());
            next.plates.reset_size(&mut next.model, self.scene.plates.size, true)?;
            next.sync_purge_tower()?;
        }
        to.push(std::mem::replace(&mut self.scene, next));
        if changed {
            self.settle(false);
        }
        self.revision += 1;
        self.tracked += 1;
        Ok(())
    }
    pub fn edit(&mut self, f: impl FnOnce(&mut Scene) -> Result<(), String>) -> Result<(), String> {
        self.end_drag();
        self.released = false;
        let mut next = self.scene.clone();
        next.real_towers.clear();
        f(&mut next)?;
        next.plates.reload_all_objects(&next.model)?;
        next.current = next.current.min(next.plates.plates.len() - 1);
        next.sync_purge_tower()?;
        // Undo keeps the settings, so a change of them stays unsaved after it.
        let kept = self.scene.config.diff(&next.config).iter().any(|k| k != "wipe_tower_x" && k != "wipe_tower_y");
        let count = self.scene.plates.plates.len();
        // An opened project brings the places of its towers along.
        let opened = next.original.as_ref().map(std::sync::Arc::as_ptr)
            != self.scene.original.as_ref().map(std::sync::Arc::as_ptr);
        if next.plates.plates.len() > count && !opened {
            next.default_towers(count, true)?;
        }
        if next.cad.as_ref().map(std::sync::Arc::as_ptr) != self.scene.cad.as_ref().map(std::sync::Arc::as_ptr) {
            self.recipes.forget();
        }
        self.past.push(std::mem::replace(&mut self.scene, next));
        self.settle(false);
        if self.past.len() > 64 {
            self.past.remove(0);
        }
        self.future.clear();
        if opened {
            self.past.clear();
        }
        self.changed();
        if kept && !opened {
            self.tracked -= 1;
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn load(&mut self, path: &Path) -> Result<(), String> {
        self.load_project(path, false).map(|_| ())
    }
    #[cfg(test)]
    pub fn load_project(&mut self, path: &Path, geometry_only: bool) -> Result<Option<Import>, String> {
        self.load_project_with(path, geometry_only, |_| false)
    }
    /// Reports the parsed archive before installing it and returns any published settings.
    pub fn load_project_with(
        &mut self,
        path: &Path,
        geometry_only: bool,
        inspect: impl FnOnce(&mut project::Project) -> bool,
    ) -> Result<Option<Import>, String> {
        let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let archive = if ext == "3mf" {
            let mut project = project::read_archive(
                path,
                Load::LOAD_MODEL
                    | Load::LOAD_AUXILIARY
                    | Load::LOAD_CONFIG
                    | Load::ADD_DEFAULT_INSTANCES
                    | Load::CHECK_VERSION,
            )
            .map_err(|e| e.to_string())?;
            if inspect(&mut project) {
                return Ok(None);
            }
            Some(project)
        } else {
            None
        };
        let mut import = None;
        self.edit(|s| {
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
                    let mut p = archive.unwrap();
                    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
                    let published = publish::read(&p.metadata, &mut ctx).filter(|_| !geometry_only);
                    let has_cad = crate::project_load::has_recipe(&p);
                    if p.model.objects.is_empty() && !has_cad {
                        return Err("The file does not contain any geometry data.".into());
                    }
                    if (p.native && !p.config.is_empty() || published.is_some() || has_cad) && !geometry_only {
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
                            s.plates.load_project_plates(&s.model, &p.plates)?;
                        }
                        s.cad = [crate::design::RECIPE, "Metadata/SnapOrca_cad.bin"].into_iter().find_map(|path| {
                            p.parts
                                .iter()
                                .find(|(key, _)| key.eq_ignore_ascii_case(path))
                                .map(|(_, data)| std::sync::Arc::new(data.clone()))
                        });
                        p.parts.retain(|name, _| name.starts_with("Auxiliaries/"));
                        s.original = Some(std::sync::Arc::new(p));
                        s.start_assembly();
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
                    place_new(o, [x, y]);
                } else {
                    let [cx, cy, _] = o.bounding_box_exact().center();
                    o.translate_instances([x - cx, y - cy, 0.]);
                }
                o.ensure_on_bed(false);
            }
            s.start_assembly();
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
                let s = &self.scene;
                s.selected.iter().all(|&i| s.model.objects[i].cut_id.is_none()) && !s.reloadable().is_empty()
            }
            "fill_copies" | "fill_instances" => self.fill_source().is_some(),
            "move_plate_front" => self.scene.current > 0 && self.scene.calibration.is_none(),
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
        self.released = false;
        if !self.enabled(id) {
            return Err(format!("Unavailable: {id}"));
        }
        match id {
            "undo" | "redo" => return self.step(id == "undo"),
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
            "new_project" => {
                self.configure(|s| {
                    *s = Scene::default();
                    Ok(())
                })?;
                self.past.clear();
                self.future.clear();
                return Ok(());
            }
            "arrange_plate" => return self.arrange(Some(self.scene.current)),
            "fill_copies" | "fill_instances" => return self.fill(id == "fill_instances"),
            _ => {}
        }
        let orient = self.placement.orient;
        self.edit(|s| {
            match id {
                "add_plate" => {
                    // The selection stays, as in the original.
                    s.current = s.plates.create_plate(&mut s.model, true)?;
                }
                "move_plate_front" => {
                    s.plates.move_plate_to_index(&mut s.model, &mut s.config, s.current, 0)?;
                    s.current = 0;
                    s.selected.clear();
                    s.focus = None;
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
                "toggle_printable" | "toggle_auto_drop" => {
                    let target = s.printable_target();
                    let chosen = s.chosen();
                    for &i in &s.selected {
                        let o = &mut s.model.objects[i];
                        if id == "toggle_printable" {
                            let printable = target.ok_or("Select an object")?;
                            if o.instances.iter().any(|v| chosen.contains(&v.id)) {
                                let own = o.instances.iter_mut().filter(|v| chosen.contains(&v.id));
                                own.for_each(|v| v.printable = printable);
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
                    if id != "delete_all" && s.focus().is_some() {
                        let chosen = s.chosen();
                        let i = *s.selected.first().unwrap();
                        if s.model.objects[i].volumes.iter().any(|v| chosen.contains(&v.id)) {
                            return s.delete_parts(i);
                        }
                        let o = &mut s.model.objects[i];
                        if o.instances.iter().any(|v| !chosen.contains(&v.id)) {
                            o.instances.retain(|v| !chosen.contains(&v.id));
                            s.focus = None;
                            return Ok(());
                        }
                    }
                    if id == "delete_all" {
                        s.model.objects.clear()
                    } else {
                        let gone: Vec<_> = s.selected.iter().rev().map(|&i| s.model.objects.remove(i)).collect();
                        // Pieces of a cut that lost one of them are objects of their own.
                        for cut in gone.iter().filter_map(|o| o.cut_id.as_ref()) {
                            let rest = s.model.objects.iter_mut().filter(|o| o.cut_id.as_ref() == Some(cut));
                            rest.for_each(orca_model::ModelObject::invalidate_cut);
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

/// Plater::load_model_objects gives an object without a position the exact
/// middle of the bed. Moving its box there instead leaves a rounding error
/// that can turn the direction of infill lines.
pub(crate) fn place_new(object: &mut ModelObject, [x, y]: [f64; 2]) {
    object.center_around_origin(true);
    let z = -object.origin_translation[2];
    object.add_instance(Default::default());
    object.translate_instances([x, y, z]);
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
}
impl Tool {
    pub fn id(self) -> &'static str {
        match self {
            Self::Move => "gizmo_move",
            Self::Rotate => "gizmo_rotate",
            Self::Scale => "gizmo_scale",
        }
    }
}
impl Scene {
    /// The selected objects, or one object holding only the selected part.
    fn copies(&self) -> (Vec<ModelObject>, Option<ModelObject>) {
        let (mut objects, mut part) = (vec![], None);
        for &i in &self.selected {
            let mut copy = self.model.objects[i].clone();
            if copy.volumes.iter().any(|v| self.picks(v.id)) {
                copy.volumes.retain(|v| self.picks(v.id));
                part = Some(copy);
            } else {
                if copy.instances.iter().any(|v| self.picks(v.id)) {
                    copy.instances.retain(|v| self.picks(v.id));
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
    /// `ObjectList::del_subobject_from_object` for the selected parts, last first until one is refused.
    pub(crate) fn delete_parts(&mut self, object: usize) -> Result<(), String> {
        let chosen = self.chosen();
        let o = &mut self.model.objects[object];
        let before = o.volumes.len();
        for k in (0..before).rev() {
            if !chosen.contains(&o.volumes[k].id) {
                continue;
            }
            if o.volumes[k].is_model_part() && o.volumes.iter().filter(|v| v.is_model_part()).count() == 1 {
                break;
            }
            o.volumes.remove(k);
        }
        if o.volumes.len() == before {
            return Err("Deleting the last solid part is not allowed.".into());
        }
        // The only part left hands its settings to the object.
        if let [last] = &mut o.volumes[..] {
            let own = std::mem::take(&mut last.config);
            o.config.apply(&own, true).map_err(|e| e.to_string())?;
        }
        o.ensure_on_bed(false);
        self.focus = None;
        Ok(())
    }
    /// The copy that a tool works on, if one object is selected.
    pub(crate) fn active_instance(&self) -> Option<(usize, usize)> {
        let object = *self.selected.first().filter(|_| self.selected.len() == 1)?;
        let copies = &self.model.objects.get(object)?.instances;
        Some((object, copies.iter().position(|v| self.picks(v.id)).unwrap_or(0)))
    }
    /// One instance is selected, and it is not a part of a cut object.
    pub fn can_mirror(&self) -> bool {
        let [i] = self.selected.iter().copied().collect::<Vec<_>>()[..] else { return false };
        let o = &self.model.objects[i];
        let copies = o.instances.iter().filter(|v| self.picks(v.id)).count();
        o.cut_id.is_none() && (copies == 1 || copies == 0 && o.instances.len() == 1)
    }
    /// `Selection::mirror` about the middle of the selected instance, or of the parts selected in it.
    pub fn mirror(&mut self, axis: usize) -> Result<(), String> {
        let chosen = self.chosen();
        let o = &mut self.model.objects[*self.selected.first().ok_or("Select an object first.")?];
        let one = o.instances.iter().position(|v| chosen.contains(&v.id)).unwrap_or(0);
        let parts: Vec<_> = (0..o.volumes.len()).filter(|&p| chosen.contains(&o.volumes[p].id)).collect();
        let old = o.instances.get(one).ok_or("Missing instance")?.transform;
        let bounds = if parts.is_empty() {
            o.instance_bounding_box(&o.instances[one], false)
        } else {
            let mut all = orca_geometry::BoundingBoxf3::default();
            for &p in &parts {
                let b = orca_mesh::TriangleMesh::new((*o.volumes[p].mesh).clone())
                    .transformed_bounding_box(old.compose(o.volumes[p].transform));
                all.merge(b.min);
                all.merge(b.max);
            }
            all
        };
        let mut mirror = Transformation::default();
        mirror.matrix[axis][axis] = -1.;
        mirror.matrix[axis][3] = bounds.min[axis] + bounds.max[axis];
        let low: Vec<_> = o.instances.iter().map(|i| o.instance_bounding_box(i, false).min[2]).collect();
        if !parts.is_empty() {
            for p in parts {
                let t = &mut o.volumes[p].transform;
                *t = old.inverse().compose(mirror).compose(old).compose(*t);
            }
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
        let [low, high] = self.plate_box(self.current);
        [(low[0] + high[0]) / 2., (low[1] + high[1]) / 2., 0.]
    }
    pub fn bed_size(&self) -> [f64; 2] {
        [self.plates.size[0], self.plates.size[1]]
    }
    /// The lowest and the highest corner of a plate.
    pub fn plate_box(&self, plate: usize) -> [[f64; 2]; 2] {
        let [x, y, _] = self.plates.plates[plate].origin;
        let [w, h, _] = self.plates.size;
        // The middle of a round plate is usually its origin.
        let low = |i: usize| self.plates.shapes.bed.iter().map(|p| p[i]).reduce(f64::min).unwrap_or(0.);
        let (x, y) = (x + low(0), y + low(1));
        [[x, y], [x + w, y + h]]
    }
    /// Moves by mm, turns by degrees or grows by percent.
    pub fn transform(&mut self, tool: Tool, axis: usize, delta: f64) {
        use crate::manipulation::Space::World;
        let Some(places) = self.places() else { return };
        let by = glam::DVec3::AXES[axis];
        match tool {
            Tool::Move => self.translate(&places, by * delta, World),
            Tool::Rotate => self.rotate(&places, (by * delta.to_radians()).into(), World, false),
            Tool::Scale => self.resize(&places, (by * delta / 100. + 1.).into(), glam::DVec3::ZERO, World),
        }
        self.land(&places, tool);
    }
}

impl Scene {
    /// The first plate initializes its tower before the printer applies its bed.
    pub fn initialize_bed(&mut self) -> Result<(), String> {
        self.plates = PartPlateList::new([0.; 3], Shapes::default());
        self.default_towers(0, true)?;
        self.apply_bed().map(|_| ())
    }

    pub(super) fn apply_bed(&mut self) -> Result<bool, String> {
        let next = bed(&self.config);
        if next.size.iter().any(|x| !x.is_finite() || *x <= 0.) {
            return Err("Invalid bed dimensions".into());
        }
        let changed = next.size != self.plates.size
            || next.shapes.bed != self.plates.shapes.bed
            || next.shapes.areas != self.plates.shapes.areas;
        self.plates.set_shapes(next.shapes);
        self.plates.reset_size(&mut self.model, next.size, true)?;
        Ok(changed)
    }

    pub fn refresh_bed(&mut self) -> Result<(), String> {
        if self.apply_bed()? { self.default_towers(0, false) } else { Ok(()) }
    }
}

impl Editor {
    #[cfg(test)]
    pub fn load_many(&mut self, paths: &[std::path::PathBuf], multipart: bool, auto: bool) -> Result<(), String> {
        let paint = crate::import::Batch::new(paths.to_vec(), multipart, auto).map_err(|e| e.to_string())?.decode()?;
        self.insert_models(paint.model, multipart, auto, None, &BTreeMap::new())
    }
    pub fn insert_models(
        &mut self,
        model: Model,
        multipart: bool,
        auto: bool,
        config: Option<DynamicConfig>,
        moves: &BTreeMap<usize, usize>,
    ) -> Result<(), String> {
        let remap = |model: &mut Model| {
            publish::remap_filaments(model, moves);
            crate::filaments::move_tool_changes(model, None, moves);
        };
        self.edit(|s| {
            if s.calibration.is_some() {
                return Err("Start a new project before importing into a calibration print".into());
            }
            if let Some(c) = config {
                s.config = c;
            }
            if !moves.is_empty() {
                remap(&mut s.model);
            }
            let first = s.model.objects.len();
            for (id, material) in model.materials {
                s.model.materials.entry(id).or_insert(material);
            }
            let mut incoming = Model { objects: model.objects, ..Default::default() };
            if multipart {
                crate::import::preflight::combine_parts(&mut incoming);
            }
            s.model.objects.append(&mut incoming.objects);
            let [x, y, _] = s.center();
            for o in &mut s.model.objects[first..] {
                o.auto_drop = auto;
                if auto && o.instances.is_empty() {
                    place_new(o, [x, y]);
                } else if auto {
                    let [cx, cy, _] = o.bounding_box_exact().center();
                    o.translate_instances([x - cx, y - cy, 0.]);
                } else {
                    if o.instances.is_empty() {
                        o.add_instance(Default::default());
                    }
                    o.translate_instances([x, y, 0.]);
                }
                if auto {
                    o.ensure_on_bed(false);
                }
            }
            s.start_assembly();
            s.selected = (first..s.model.objects.len()).collect();
            Ok(())
        })?;
        // Undo retains global filament settings. Update snapshots only after
        // a successful insertion so a failed import leaves them untouched.
        if !moves.is_empty() {
            for scene in &mut self.past {
                remap(&mut scene.model);
            }
            publish::remap_objects(&mut self.clipboard, moves);
            publish::remap_objects(self.part_clipboard.as_mut_slice(), moves);
        }
        Ok(())
    }
    pub fn clear_history(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}
