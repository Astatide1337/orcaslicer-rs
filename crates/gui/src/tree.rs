//! Object list commands use the editor's transaction boundary, including imports.
use super::*;
use object_rules::step;
use orca_config::{DynamicConfig, Value};
use orca_edit::ObjectEdit;
use orca_model::{ModelObject, ModelVolumeType as Kind, ObjectId};
use scene::Scene;
pub(super) mod repair;
pub(super) mod rows;
use rows::Row;
pub(super) fn shape_size(name: &str, side: f64) -> [f64; 3] {
    match name {
        "Disc" => [side, 0.2, side],
        "Torus" => [0.75 * side, 0.25 * side, side],
        _ => [side; 3],
    }
}
const SHAPES: [&str; 6] = ["Cube", "Cylinder", "Sphere", "Cone", "Disc", "Torus"];
const KINDS: [(&str, Kind); 5] = [
    ("Add Part", Kind::ModelPart),
    ("Add Negative Part", Kind::NegativeVolume),
    ("Add Modifier", Kind::ParameterModifier),
    ("Add Support Blocker", Kind::SupportBlocker),
    ("Add Support Enforcer", Kind::SupportEnforcer),
];

fn primitive(name: &str, [x, y, z]: [f64; 3]) -> orca_mesh::IndexedTriangleSet {
    use orca_mesh::*;
    let r = x / 2.;
    match name {
        "Cube" => its_make_cube(x, y, z),
        "Cylinder" | "Disc" => its_make_cylinder(r, y, step(r)),
        "Sphere" => its_make_sphere(r, step(r)),
        "Cone" => its_make_cone(r, y, step(r)),
        "Torus" => its_make_torus(r + y / 2., y / 2., step(r + y), step(y / 2.)),
        _ => unreachable!(),
    }
}
#[derive(Clone, Copy)]
pub(super) enum Action {
    Move(Row, Row),
    Printable(usize, Option<usize>, bool),
    Rename(Option<ObjectId>),
    Shape(Option<Kind>, &'static str, [f64; 3]),
    Type(Kind),
    DeletePart,
    Split(bool),
    Assemble(bool),
    Repair,
    Simplify(usize),
    /// The part to subdivide, or all parts of the object.
    Subdivide(Option<ObjectId>),
    Filament(i32),
    Range([f64; 2]),
    RemoveRange(usize),
    Replace,
    Import(Kind),
    SetRange(ObjectId, usize, [f64; 2]),
    RangeAfter(usize),
    InvalidRange,
    Separate,
}
/// Whether every edge has two triangles, which subdivision needs. Kept by egui, as the menu asks every frame.
pub(super) fn closed(ui: &Ui, v: &orca_model::ModelVolume) -> bool {
    use std::sync::Arc;
    if let Some(stats) = v.loaded_stats {
        return stats.open_edges == 0;
    }
    let key = Id::new(("closed", v.id));
    let known = ui.data(|d| d.get_temp::<(std::sync::Weak<_>, bool)>(key));
    if let Some((mesh, closed)) = known
        && std::ptr::eq(mesh.as_ptr(), Arc::as_ptr(&v.mesh))
    {
        return closed;
    }
    let closed = orca_mesh::TriangleMesh::new((*v.mesh).clone()).stats().open_edges == 0;
    // The weak handle keeps the address from being given to another mesh.
    ui.data_mut(|d| d.insert_temp(key, (Arc::downgrade(&v.mesh), closed)));
    closed
}

fn range_config(o: &ModelObject, parent: &DynamicConfig) -> Result<DynamicConfig, String> {
    let height = o.config.float("layer_height").or(parent.float("layer_height")).ok_or("Layer height")?;
    let mut config = DynamicConfig::default();
    config.insert("layer_height", Value::Float(height));
    config.insert("extruder", Value::Int(0));
    Ok(config)
}

fn parse_range_bound(text: &str) -> Option<f64> {
    let text = text.trim().replacen(',', ".", 1);
    let value = if text == "." { 0. } else { text.parse::<f64>().ok()? };
    (value.is_finite() && value >= 0.).then_some(value)
}

fn new_bound(mut range: [f64; 2], i: usize, value: f64) -> [f64; 2] {
    if i == 0 && value >= range[1] {
        range[1] = value + 0.5;
    }
    if i == 0 || value >= range[0] {
        range[i] = value;
    }
    range
}

fn minimum_height(config: &DynamicConfig, extruder: i32) -> f64 {
    config
        .floats("min_layer_height")
        .and_then(|values| values.get(extruder.saturating_sub(1).max(0) as usize).or_else(|| values.first()))
        .copied()
        .unwrap_or_default()
}

/// Fill a gap or split the following range while preserving its settings on the upper half.
fn range_after(o: &ModelObject, config: &DynamicConfig, n: usize) -> Option<([f64; 2], Option<[f64; 2]>)> {
    let [_, end] = o.layer_config_ranges.iter().nth(n)?.0;
    let Some((&[low, high], old)) = o.layer_config_ranges.iter().nth(n + 1).map(|(range, cfg)| (range, cfg)) else {
        return Some(([end, end + 2.], None));
    };
    let new_min = minimum_height(config, 0);
    if low > end {
        return (low - end >= new_min - 1e-6).then_some(([end, low], None));
    }
    let old_min = minimum_height(config, old.int("extruder").unwrap_or(0));
    let half = (high - low) * 0.5;
    if low != end || 2. * half < old_min + new_min - 1e-6 {
        return None;
    }
    let middle = if new_min > half { high - new_min } else { low + old_min.max(half) };
    Some(([end, middle], Some([middle, high])))
}

impl Scene {
    pub(super) fn focus(&self) -> Option<ObjectId> {
        self.focus.filter(|_| self.selected.len() == 1)
    }
    /// Everything selected within one object. The first is the focused one.
    pub(super) fn chosen(&self) -> Vec<ObjectId> {
        let Some(first) = self.focus() else { return vec![] };
        let more = if self.also.0 == self.focus { &self.also.1 } else { &std::collections::BTreeSet::new() };
        std::iter::once(first).chain(more.iter().copied().filter(|&v| v != first)).collect()
    }
    pub(super) fn picks(&self, id: ObjectId) -> bool {
        self.focus() == Some(id) || self.focus().is_some() && self.also.0 == self.focus && self.also.1.contains(&id)
    }
    /// Whether the picked line is one copy of several, which has no settings of its own.
    pub(super) fn instance_picked(&self) -> bool {
        let among = |o: &ModelObject, id| o.instances.len() > 1 && o.instances.iter().any(|v| v.id == id);
        self.focus().is_some_and(|id| self.model.objects.iter().any(|o| among(o, id)))
    }
    /// Selects a part or copy of an object. With `add` it joins the others of its kind, or leaves them.
    pub(super) fn choose(&mut self, object: usize, id: ObjectId, add: bool) {
        let o = &self.model.objects[object];
        let is_part = |id| o.volumes.iter().any(|v| v.id == id);
        let known = |id| is_part(id) || o.instances.iter().any(|v| v.id == id);
        let mut all = self.chosen();
        let alike = all.first().is_some_and(|&v| known(v) && is_part(v) == is_part(id));
        if !add || !alike || !self.selected.contains(&object) {
            all.clear();
        }
        match all.iter().position(|&v| v == id) {
            Some(k) if all.len() > 1 => _ = all.remove(k),
            Some(_) => (),
            None => all.push(id),
        }
        self.selected = [object].into();
        self.focus = all.first().copied();
        self.also = (self.focus, all.into_iter().collect());
    }
    fn assemble(&mut self, merge: bool) -> Result<(), String> {
        let first = *self.selected.first().ok_or("Select objects")?;
        let mut out = ModelObject { name: self.model.objects[first].name.clone(), ..Default::default() };
        if merge {
            let o = &mut self.model.objects[first];
            let mesh = o.raw_mesh();
            o.volumes.retain(|v| !v.is_model_part());
            let name = o.name.clone();
            o.add_volume(mesh, Kind::ModelPart).name = name;
            self.focus = None;
            return Ok(());
        }
        let base = self.model.objects[first].instances[0].transform;
        out.add_instance(base);
        for &i in &self.selected {
            let o = &self.model.objects[i];
            if !o.layer_config_ranges.is_empty() {
                return Err("Height Range Modifier".into());
            }
            for inst in &o.instances {
                let copy = o.duplicate();
                for mut v in copy.volumes {
                    v.transform = base.inverse().compose(inst.transform).compose(v.transform);
                    let mut cfg = o.config.clone();
                    cfg.apply(&v.config, true).map_err(|e| e.to_string())?;
                    v.config = cfg;
                    out.volumes.push(v);
                }
            }
        }

        for i in std::mem::take(&mut self.selected).into_iter().rev() {
            self.model.objects.remove(i);
        }
        self.model.objects.insert(first, out);
        self.selected.insert(first);
        self.focus = None;
        Ok(())
    }
    fn tree_action(&mut self, a: Action, path: Option<&Path>, keep_paint: bool) -> Result<(), String> {
        if let Action::Printable(i, instance, value) = a {
            let o = &mut self.model.objects[i];
            if let Some(k) = instance {
                o.instances[k].printable = value;
            } else {
                for v in &mut o.instances {
                    v.printable = value;
                }
            }
            o.printable = o.instances.iter().any(|v| v.printable);
            return Ok(());
        }
        if let Action::Move(from, to) = a {
            return self.move_row(from, to);
        }
        if let Action::Assemble(merge) = a {
            return self.assemble(merge);
        }
        if let Action::Shape(None, name, size) = a {
            let mut o = ModelObject { name: format!("Generic-{name}"), ..Default::default() };
            let v = o.add_volume(primitive(name, size), Kind::ModelPart);
            v.source.builtin = true;
            v.name = format!("Generic-{name}");
            v.transform.set_offset([0.; 3]);
            o.add_instance(Default::default()).transform.set_offset(self.center());
            o.ensure_on_bed(false);
            self.selected = [self.model.objects.len()].into();
            self.model.objects.push(o);
            self.start_assembly();
            self.focus = None;
            return Ok(());
        }
        let focus = self.focus();
        let chosen = self.chosen();
        let i = if let Action::SetRange(id, ..) = a {
            self.model.objects.iter().position(|o| o.id == id).ok_or("Missing object")?
        } else {
            *self.selected.first().ok_or("Select an object")?
        };
        let o = &mut self.model.objects[i];
        let j = o.volumes.iter().position(|v| Some(v.id) == focus).unwrap_or(0);
        let k = o.instances.iter().position(|v| Some(v.id) == focus).unwrap_or(0);
        match a {
            Action::Shape(Some(kind), name, size) => {
                let inst = &o.instances[k];
                let bb = o.instance_bounding_box(inst, false);
                let t = inst.transform;
                let mesh = primitive(name, size);
                let (lo, hi) = mesh.bounds();
                let pos = [bb.max[0], bb.min[1], bb.min[2]];
                let extruder = if kind == Kind::ModelPart { o.config.int("extruder").unwrap_or_default() } else { 0 };
                let v = o.add_volume(mesh, kind);
                v.source.builtin = true;
                v.name = format!("Generic-{name}");
                v.transform.set_offset(
                    t.inverse().transform_point(std::array::from_fn(|a| pos[a] + f64::from(hi[a] - lo[a]) / 2.)),
                );
                v.config.insert("extruder", Value::Int(extruder));
                self.focus = Some(v.id);
            }
            Action::Type(kind) => {
                let kept = o.volumes.iter_mut().filter(|v| chosen.contains(&v.id));
                kept.for_each(|v| v.kind = kind);
            }
            Action::DeletePart => {
                return self.delete_parts(i);
            }
            Action::Filament(n) => {
                for &idx in &self.selected {
                    let obj = &mut self.model.objects[idx];
                    if obj.volumes.iter().any(|v| chosen.contains(&v.id)) {
                        for v in obj.volumes.iter_mut().filter(|v| chosen.contains(&v.id)) {
                            v.config.insert("extruder", Value::Int(n));
                        }
                    } else {
                        obj.config.insert("extruder", Value::Int(n));
                    }
                }
            }
            Action::Repair => return Err("Repair must run on the edit worker".into()),
            Action::Split(objects) => {
                let op = if objects {
                    ObjectEdit::SplitObjects { keep_paint }
                } else {
                    ObjectEdit::SplitParts { volume: j, keep_paint }
                };
                let result = orca_edit::edit_object(&self.model, i, op, |_, _| true)?;
                if result.is_empty() {
                    return Err("No parts found".into());
                }
                self.selected = (i..i + result.len()).collect();
                self.model.objects.splice(i..=i, result);
                self.focus = None;
            }
            Action::Separate => {
                if o.instances.len() < 2 {
                    return Err("Select an instance".into());
                }
                let mut copy = o.duplicate();
                copy.instances = vec![copy.instances.remove(k)];
                o.instances.remove(k);
                self.selected = [self.model.objects.len()].into();
                self.model.objects.push(copy);
                self.focus = None;
            }
            Action::Simplify(n) => {
                orca_edit::simplify(&mut o.volumes[j], n, f32::MAX, true, |_, _| true)?;
            }
            Action::Subdivide(part) => {
                for v in &mut o.volumes {
                    if part.is_none_or(|id| v.id == id) {
                        orca_edit::smooth::smooth_volume(v, keep_paint);
                    }
                }
                o.ensure_on_bed(false);
                self.focus = None;
            }
            Action::Range([lo, hi]) => {
                if !lo.is_finite()
                    || !hi.is_finite()
                    || lo < 0.
                    || hi <= lo
                    || o.layer_config_ranges.iter().any(|([a, b], _)| lo < *b && hi > *a)
                {
                    return Err("Invalid numeric.".into());
                }
                let cfg = range_config(o, &self.config)?;
                o.layer_config_ranges.insert([lo, hi], cfg);
            }
            Action::SetRange(_, n, [lo, hi]) => {
                if !lo.is_finite() || !hi.is_finite() || lo < 0. || hi < lo {
                    return Err("Invalid numeric.".into());
                }
                let old = std::mem::take(&mut o.layer_config_ranges);
                for (idx, (range, cfg)) in old.iter().enumerate() {
                    if idx != n {
                        o.layer_config_ranges.insert(*range, cfg.clone());
                    }
                }
                let (_, cfg) = old.iter().nth(n).ok_or("Missing layer range")?;
                o.layer_config_ranges.insert([lo, hi], cfg.clone());
            }
            Action::RangeAfter(n) => {
                let (range, tail) = range_after(o, &self.config, n).ok_or("Invalid numeric.")?;
                let config = range_config(o, &self.config)?;
                if let Some(tail) = tail {
                    let ranges = std::mem::take(&mut o.layer_config_ranges);
                    for (i, (old, cfg)) in ranges.iter().enumerate() {
                        o.layer_config_ranges.insert(if i == n + 1 { tail } else { *old }, cfg.clone());
                    }
                }
                o.layer_config_ranges.insert(range, config);
            }
            Action::RemoveRange(n) => {
                let ranges = std::mem::take(&mut o.layer_config_ranges);
                for (idx, (range, cfg)) in ranges.iter().enumerate() {
                    if idx != n {
                        o.layer_config_ranges.insert(*range, cfg.clone())
                    }
                }
            }
            Action::Import(kind) => {
                let mut m = orca_model::Model::default();
                let path = path.ok_or("Select a file")?;
                if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj")) {
                    orca_project::load_obj(&mut m, path, None).map_err(|e| e.to_string())?;
                } else {
                    orca_project::load_stl(&mut m, path, None, 80).map_err(|e| e.to_string())?;
                }
                if m.objects.iter().all(|o| o.volumes.is_empty()) {
                    return Err("Empty file".into());
                }
                for mut v in m.objects.into_iter().flat_map(|o| o.volumes) {
                    v.kind = kind;
                    v.translate(o.origin_translation);
                    self.focus = Some(v.id);
                    o.volumes.push(v);
                }
            }
            Action::Replace => {
                let mut m = orca_model::Model::default();
                let path = path.ok_or("Select a file")?;
                orca_project::load_stl(&mut m, path, None, 80).map_err(|e| e.to_string())?;
                let mut v = m.objects.into_iter().flat_map(|o| o.volumes).next().ok_or("Empty STL")?;
                let old = &o.volumes[j];
                v.kind = old.kind;
                v.config = old.config.clone();
                v.transform = old.transform;
                if o.volumes.len() == 1 {
                    o.input_file = path.to_string_lossy().into_owned();
                }
                self.focus = Some(v.id);
                o.volumes[j] = v;
                if o.auto_drop {
                    o.ensure_on_bed(false);
                }
            }
            _ => unreachable!(),
        }
        if !self.model.objects[i].volumes.iter().any(|v| v.is_model_part()) {
            return Err(match a {
                Action::Type(_) => "The type of the last solid object part cannot be changed.",
                _ => "The last solid part cannot be removed",
            }
            .into());
        }
        Ok(())
    }
}

/// PrimitiveSizeDialog.cpp: the choices beside the dimensions.
struct ShapeForm {
    uniform: bool,
    save: bool,
    hide: bool,
    /// What is written in the fields.
    texts: [String; 3],
    focused: bool,
}
/// How many of the three dimensions a shape uses.
fn shape_labels(name: &str) -> &'static [&'static str] {
    match name {
        "Cube" => &["X", "Y", "Z"],
        "Sphere" => &["Diameter"],
        "Torus" => &["Inner diameter", "Tube diameter"],
        _ => &["Diameter", "Height"],
    }
}
/// Numbers separated by spaces. Anything else leaves the size alone.
fn apply_saved(size: &mut [f64], saved: &str) {
    let values = saved.split_whitespace().map(|v| v.parse().ok()).collect::<Option<Vec<f64>>>();
    if let Some(values) = values.filter(|v| v.len() == size.len() && v.iter().all(|v| v.is_finite() && *v > 0.)) {
        size.copy_from_slice(&values);
    }
}
/// `PrimitiveSizeDialog`'s fields. Returns whether Enter was pressed in one.
fn shape_fields(ui: &mut Ui, cat: &Language, labels: &[&str], size: &mut [f64; 3], form: &mut ShapeForm) -> bool {
    let mut entered = false;
    let before = *size;
    let wide = labels.iter().any(|l| l.len() > 1);
    for (i, label) in labels.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(if wide { 110. } else { 16. }, 27.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(cat.tr(label));
                },
            );
            let r = crate::controls::field(ui, &mut form.texts[i], 120.);
            let unit = FontId::proportional(crate::look::TEXT - 2.);
            let soft = crate::look::Look::of(ui).soft;
            ui.painter().text(r.rect.right_center() - vec2(8., 0.), Align2::RIGHT_CENTER, "mm", unit, soft);
            if !ui.is_sizing_pass() && !std::mem::replace(&mut form.focused, true) {
                crate::controls::select_all(ui, &r, &form.texts[i]);
            }
            if r.changed()
                && let Ok(value) = form.texts[i].trim().parse::<f64>()
                && value > 0.
                && value <= 10000.
            {
                size[i] = value;
            }
            entered |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        });
    }
    if labels.len() > 1 {
        crate::controls::tick(ui, &mut form.uniform, cat.tr("Uniform scale"))
            .tip(cat.tr("Changing one dimension changes the others in proportion."));
    }
    if form.uniform
        && let Some(k) = (0..labels.len()).find(|&k| size[k] != before[k])
    {
        for i in (0..labels.len()).filter(|&i| i != k) {
            size[i] = before[i] * size[k] / before[k];
            form.texts[i] = ((size[i] * 1000.).round() / 1000.).to_string();
        }
    }
    crate::controls::tick(ui, &mut form.save, cat.tr("Save these settings as default")).tip(
        cat.tr("If enabled, these dimensions are used for this shape from now on, also when this dialog is not shown."),
    );
    crate::controls::tick(ui, &mut form.hide, cat.tr("Don't show again")).tip(cat.tr(
        "If enabled, shapes are added at their default size without asking. The dialog can be turned back on in Preferences.",
    ));
    entered
}
#[derive(Default)]
pub(super) struct Tree {
    /// What the object list asked for in this frame.
    pub choice: Choices,
    pending: Option<(Action, u64)>,
    name: String,
    shape: Option<ShapeForm>,
    /// The line whose name is being written, and what it says.
    editing: Option<(Row, String)>,
}
impl Tree {
    /// Writes a name in its line. Returns whether this line is being written.
    pub fn edit_name(&mut self, ui: &mut Ui, line: &Response, left: f32, row: Row, choice: &mut Choices) -> bool {
        let Some((edited, text)) = &mut self.editing else { return false };
        if *edited != row {
            return false;
        }
        let right = line.rect.right() - PRINT - 16.;
        let place = Rect::from_min_max(line.rect.left_top() + vec2(left, 0.), pos2(right, line.rect.bottom()));
        let id = Id::new("name in place");
        let font = FontId::proportional(40. / 3.);
        let field = TextEdit::singleline(text).id(id).font(font).vertical_align(Align::Center);
        let r = ui.put(place, field);
        if ui.data_mut(|d| d.remove_temp::<bool>(id)).is_some() {
            crate::controls::select_all(ui, &r, text);
        } else if r.lost_focus() {
            if !ui.input(|i| i.key_pressed(Key::Escape)) {
                let part = match row {
                    Row::Part(_, part) => Some(part),
                    Row::Object(_) => None,
                };
                self.name.clone_from(text);
                choice.0 = Some(Action::Rename(part));
            }
            self.editing = None;
        }
        true
    }
    /// A click on the name of a line that is already selected starts writing it.
    pub fn start_name(&mut self, ui: &Ui, row: Row, name: &str) {
        self.editing = Some((row, name.to_owned()));
        ui.data_mut(|d| d.insert_temp(Id::new("name in place"), true));
    }
    /// Whether the selected object or part can come apart.
    pub fn can_split(scene: &crate::scene::Scene, objects: bool) -> bool {
        let Some(o) = scene.selected.first().and_then(|&i| scene.model.objects.get(i)) else { return false };
        if scene.selected.len() != 1 {
            return false;
        }
        let part = scene.focus().and_then(|id| o.volumes.iter().find(|v| v.id == id));
        let Some(v) = part.or(o.volumes.first()) else { return false };
        object_rules::split(part.is_some(), o.volumes.len(), v.mesh.is_splittable(), objects)
    }
    pub fn split(&mut self, objects: bool, revision: u64) {
        self.pending = Some((Action::Split(objects), revision));
    }
    /// Asks for the size of a new object. The name may be in lower case.
    pub fn add_shape(&mut self, name: &str, side: f64, revision: u64) {
        if let Some(name) = SHAPES.into_iter().find(|s| s.eq_ignore_ascii_case(name)) {
            self.pending = Some((Action::Shape(None, name, shape_size(name, side)), revision));
        }
    }
}
/// The height of a line of `ObjectList`.
pub(super) const ROW: f32 = 28.;
/// The middles of the columns, counted from the right.
pub(super) const PRINT: f32 = 115.;
pub(super) const FILAMENT: f32 = 67.;
/// A line of the list: the whole width takes the colour of the selection.
pub(super) fn line(ui: &mut Ui, left: f32, text: &str, chosen: bool) -> Response {
    let size = vec2(ui.available_width(), ROW);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let look = crate::look::Look::of(ui);
    let mut ink = look.text;
    if chosen {
        ui.painter().rect_filled(rect, 0., crate::look::Look::of(ui).table_selection());
        ink = Color32::WHITE;
    }
    let font = FontId::proportional(40. / 3.);
    let mut job = text::LayoutJob::simple_singleline(text.into(), font, ink);
    job.wrap = text::TextWrapping::truncate_at_width((rect.width() - left - PRINT - 14.).max(20.));
    let text_ = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(rect.left() + left, rect.center().y - text_.size().y / 2.), text_, ink);
    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, chosen, text));
    r
}
/// The place of a column in a line.
pub(super) fn cell(ui: &mut Ui, line: Rect, column: f32) -> Ui {
    let place = Rect::from_center_size(line.right_center() - vec2(column, 0.), vec2(26., ROW));
    ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::centered_and_justified(Direction::LeftToRight)))
}
/// The mark that folds the lines below. Returns whether they show.
pub(super) fn fold(ui: &mut Ui, line: Rect, left: f32, id: Id) -> bool {
    let folded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
    let center = pos2(line.left() + left, line.center().y);
    let r = ui.interact(Rect::from_center_size(center, Vec2::splat(18.)), id, Sense::click());
    let points = if folded {
        [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
    } else {
        [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
    };
    let ink = crate::look::Look::of(ui).text;
    ui.painter().add(Shape::line(points.map(|v| center + v).to_vec(), Stroke::new(2., ink)));
    if r.clicked() {
        ui.data_mut(|d| d.insert_temp(id, !folded));
    }
    !folded
}
#[derive(Default)]
pub(super) struct Choices(
    Option<Action>,
    Option<[Image<'static>; 2]>,
    [Option<Image<'static>>; 5],
    /// The lines that have a menu on the right button.
    Vec<Response>,
    /// The pictures of the height ranges.
    [Option<Image<'static>>; 2],
);
impl Choices {
    pub fn new(app: &mut App) -> Self {
        let icons = app.icon("check_off_focused").zip(app.icon("check_on")).map(|(off, on)| [off, on]);
        let kinds = [
            "menu_add_part",
            "menu_add_negative",
            "menu_add_modifier",
            "menu_support_blocker",
            "menu_support_enforcer",
        ];
        let ranges = ["height_range_modifier", "height_range_layer"].map(|name| app.icon(name));
        Self(None, icons, kinds.map(|name| app.icon(name)), vec![], ranges)
    }
    /// What another menu has picked.
    pub fn of(action: Action) -> Self {
        Self(Some(action), None, Default::default(), vec![], Default::default())
    }
    pub fn take_rows(&mut self) -> Vec<Response> {
        std::mem::take(&mut self.3)
    }
    pub fn printable(&mut self, ui: &mut Ui, cat: &Language, i: usize, k: Option<usize>, value: bool) {
        let response = if let Some(icons) = &self.1 {
            ui.add(icons[usize::from(value)].clone().fit_to_exact_size(Vec2::splat(15.)).sense(Sense::click()))
        } else {
            let mut checked = value;
            crate::controls::tick(ui, &mut checked, "")
        };
        if response.tip(cat.tr("Printable")).clicked() {
            self.0 = Some(Action::Printable(i, k, !value));
        }
    }

    fn item(&mut self, ui: &mut Ui, label: String, enabled: bool, a: Action) {
        if ui.add_enabled(enabled, Button::new(label)).clicked() {
            self.0 = Some(a);
            ui.close();
        }
    }
    pub fn children(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        plate: usize,
        i: usize,
        s: &Scene,
        (scope, tree): (&mut fields::Scope, &mut Tree),
    ) -> Option<Option<ObjectId>> {
        let o = &s.model.objects[i];
        let mut focus = None;
        if o.volumes.len() > 1 {
            for (j, v) in o.volumes.iter().enumerate() {
                if !rows::visible(o, j) {
                    continue;
                }
                let kind = KINDS.iter().position(|x| x.1 == v.kind);
                let r = line(ui, 77., &v.name, s.picks(v.id));
                if let Some(icon) = kind.and_then(|k| self.2[k].as_ref()) {
                    let place = Rect::from_center_size(r.rect.left_center() + vec2(66., 0.), Vec2::splat(16.));
                    icon.clone().paint_at(ui, place);
                }
                let r = r.tip(cat.tr(kind.map_or("Part", |k| &KINDS[k].0[4..])));
                // Only what prints or modifies has a filament. A part without one has its object's.
                let printing = matches!(v.kind, Kind::ModelPart | Kind::ParameterModifier);
                if printing && s.config.strings("filament_colour").is_some_and(|v| v.len() > 1) {
                    let own = v.config.int("extruder").unwrap_or(0);
                    let inherited = own == 0 && v.kind == Kind::ModelPart;
                    let slot = if inherited { o.config.int("extruder").unwrap_or(1).max(1) } else { own };
                    self.slot(&mut cell(ui, r.rect, FILAMENT), cat, s, slot, |_| {
                        focus = Some(Some(v.id));
                    });
                }
                self.drag_row(ui, &r, Row::Part(o.id, v.id), s);
                let row = Row::Part(o.id, v.id);
                if tree.edit_name(ui, &r, 77., row, self) {
                } else if r.clicked() && s.chosen() == [v.id] && !ui.input(|i| i.modifiers.any()) {
                    tree.start_name(ui, row, &v.name);
                }
                if r.clicked() || r.secondary_clicked() && !s.picks(v.id) {
                    *scope = fields::Scope::Part(o.id, v.id);
                    focus = Some(Some(v.id))
                }
                self.3.push(r);
            }
        }
        if o.layer_config_ranges.is_empty() {
            return self.instances(ui, cat, plate, i, s, scope).or(focus);
        }
        // The "Layers" line and the ranges below it, like `ObjectDataViewModel`.
        let unfocused = s.focus().is_none();
        let root = line(ui, 75., cat.tr("Layers"), false);
        let open = fold(ui, root.rect, 47., Id::new(("fold layers", o.id)));
        if let Some(icon) = &self.4[0] {
            let place = Rect::from_center_size(root.rect.left_center() + vec2(66., 0.), Vec2::splat(16.));
            icon.clone().paint_at(ui, place);
        }
        if root.clicked() {
            *scope = fields::Scope::Layer(o.id, 0);
            focus = Some(None);
        }
        for (n, ([lo, hi], _)) in o.layer_config_ranges.iter().enumerate().filter(|_| open) {
            let label = format!("{} {lo:.2}-{hi:.2} ({})", cat.tr("Range"), cat.tr("mm"));
            let r = line(ui, 95., &label, unfocused && *scope == fields::Scope::Layer(o.id, n));
            if let Some(icon) = &self.4[1] {
                let place = Rect::from_center_size(r.rect.left_center() + vec2(83., 0.), Vec2::splat(16.));
                icon.clone().paint_at(ui, place);
            }
            if s.config.strings("filament_colour").is_some_and(|v| v.len() > 1) {
                let config = o.layer_config_ranges.iter().nth(n).map(|(_, c)| c);
                let slot = config.and_then(|c| c.int("extruder")).unwrap_or(0);
                self.slot(&mut cell(ui, r.rect, FILAMENT), cat, s, slot, |_| {});
            }
            if r.clicked() || r.secondary_clicked() {
                *scope = fields::Scope::Layer(o.id, n);
                focus = Some(None);
            }
        }
        self.instances(ui, cat, plate, i, s, scope).or(focus)
    }
    /// The "Instances" line, which the original keeps below the parts and layers.
    fn instances(
        &mut self,
        ui: &mut Ui,
        cat: &Language,
        plate: usize,
        i: usize,
        s: &Scene,
        scope: &mut fields::Scope,
    ) -> Option<Option<ObjectId>> {
        let o = &s.model.objects[i];
        if o.instances.len() < 2 {
            return None;
        }
        let mut focus = None;
        let root = line(ui, 57., cat.tr("Instances"), false);
        let open = fold(ui, root.rect, 47., Id::new(("fold instances", o.id)));
        if root.clicked() {
            *scope = fields::Scope::Object(o.id);
            focus = Some(None);
        }
        for (k, inst) in o.instances.iter().enumerate().filter(|_| open) {
            if s.plates.find_instance((i, k)).unwrap_or(s.plates.plates.len()) != plate {
                continue;
            }
            let name = cat.tr("Instance %d").replace("%d", &(k + 1).to_string());
            let r = line(ui, 75., &name, s.picks(inst.id));
            self.printable(&mut cell(ui, r.rect, PRINT), cat, i, Some(k), inst.printable);
            if r.clicked() || r.secondary_clicked() && !s.picks(inst.id) {
                *scope = fields::Scope::Object(o.id);
                focus = Some(Some(inst.id))
            }
            self.3.push(r);
        }
        focus
    }
    /// The number of the filament in its colour, with the list of filaments below it.
    pub fn slot(&mut self, ui: &mut Ui, cat: &Language, s: &Scene, slot: i32, pressed: impl FnOnce(&mut Ui)) {
        let colors = s.config.strings("filament_colour").unwrap_or_default();
        let (rect, r) = ui.allocate_exact_size(vec2(53., 24.), Sense::click());
        if let Some(color) = usize::try_from(slot - 1).ok().and_then(|i| colors.get(i)) {
            let [red, green, blue, _] = orca_config::flush::parse_color4(color);
            let light = 299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue) > 128_000;
            let ink = if light { Color32::BLACK } else { Color32::WHITE };
            ui.painter().rect_filled(rect, 0., Color32::from_rgb(red, green, blue));
            let font = FontId::proportional(crate::look::TEXT);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, slot, font, ink);
        } else {
            ui.painter().rect_filled(rect, 0., Color32::BLACK);
        }
        r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, slot.to_string()));
        if r.clicked() {
            pressed(ui);
        }
        crate::controls::list(&r, |ui| self.filaments(ui, cat, s));
    }
    fn filaments(&mut self, ui: &mut Ui, cat: &Language, s: &Scene) {
        let part = s.focus().and_then(|id| {
            let o = s.model.objects.get(*s.selected.first()?)?;
            o.volumes.iter().find(|v| v.id == id)
        });
        if part.is_some_and(|v| v.kind == Kind::ParameterModifier) {
            self.item(ui, cat.tr("Default").into(), true, Action::Filament(0));
        }
        let colors = s.config.strings("filament_colour").unwrap_or_default();
        for (n, color) in colors.iter().enumerate() {
            let r = crate::controls::row(ui, false, format!("{}", n + 1));
            crate::menus::number_mark(ui, r.rect.left_center() + vec2(12., 0.), color, n + 1);
            if r.clicked() {
                self.0 = Some(Action::Filament(n as i32 + 1));
                ui.close();
            }
        }
    }
}
impl App {
    /// `ObjectLayers`: the bounds of the chosen height range, at the foot of the sidebar.
    pub(super) fn range_editor(&mut self, ui: &mut Ui) {
        let fields::Scope::Layer(id, n) = self.settings.scope else { return };
        let scene = &self.editor.scene;
        let Some(o) = scene.model.objects.iter().find(|o| o.id == id) else { return };
        let Some(&[lo, hi]) = o.layer_config_ranges.iter().nth(n).map(|(range, _)| range) else { return };
        let more = range_after(o, &scene.config, n).is_some();
        let icons = ["height_range_layer", "delete", "add"].map(|name| self.icon(name));
        let mut action = None;
        let look = crate::look::Look::of(ui);
        let frame =
            Frame::new().fill(look.panel).stroke(Stroke::new(1., look.line)).inner_margin(Margin::symmetric(4, 6));
        TopBottomPanel::bottom("height range").frame(frame).show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                if let Some(icon) = &icons[0] {
                    ui.add(icon.clone().fit_to_exact_size(Vec2::splat(16.)));
                }
                ui.label(self.cat.tr("Range"));
                for (index, value) in [lo, hi].into_iter().enumerate() {
                    if index != 0 {
                        ui.label("-");
                    }
                    let key = Id::new(("range", id, n, index));
                    let mut draft = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| value.to_string());
                    let r = crate::controls::field(ui, &mut draft, 137.);
                    let unit = FontId::proportional(crate::look::TEXT - 2.);
                    let soft = crate::look::Look::of(ui).soft;
                    let at = r.rect.right_center() - vec2(8., 0.);
                    ui.painter().text(at, Align2::RIGHT_CENTER, self.cat.tr("mm"), unit, soft);
                    if r.has_focus() {
                        ui.data_mut(|d| d.insert_temp(key, draft.clone()));
                    }
                    if r.lost_focus() {
                        ui.data_mut(|d| d.remove::<String>(key));
                        if !ui.input(|i| i.key_pressed(Key::Escape)) {
                            match parse_range_bound(&draft) {
                                None => action = Some(Action::InvalidRange),
                                Some(next) if (next - value).abs() >= 1e-6 => {
                                    let range = new_bound([lo, hi], index, next);
                                    if range != [lo, hi] {
                                        action = Some(Action::SetRange(id, n, range));
                                    }
                                }
                                Some(_) => {}
                            }
                        }
                    }
                }
                ui.add_space(10.);
                let buttons = [
                    (true, "Remove height range", Action::RemoveRange(n)),
                    (more, "Add height range", Action::RangeAfter(n)),
                ];
                for ((on, tip, what), icon) in buttons.into_iter().zip(&icons[1..]) {
                    let Some(icon) = icon else { continue };
                    let button = Button::image(icon.clone().fit_to_exact_size(Vec2::splat(16.))).frame(false);
                    if ui.add_enabled(on, button).tip(self.cat.tr(tip)).clicked() {
                        action = Some(what);
                    }
                }
            });
        });
        if let Some(action) = action {
            self.tree_dialog(ui.ctx(), Choices::of(action));
        }
    }
    pub(super) fn tree_dialog(&mut self, ctx: &Context, choice: Choices) {
        if let Some(Action::Repair) = choice.0 {
            if self.prepare.pending.is_none() {
                match crate::edit_worker::Pending::repair(&self.editor, ctx, self.desktop.flag("keep_painting")) {
                    Ok(task) => self.prepare.pending = Some(task),
                    Err(e) => self.message = e,
                }
            }
            return;
        }
        if let Some(action) = choice.0 {
            self.prepare.tree.pending = Some((action, self.editor.revision));
        }
        let Some((mut a, rev)) = self.prepare.tree.pending.take() else { return };
        if rev != self.editor.revision {
            return;
        }
        if matches!(a, Action::InvalidRange) {
            self.message = self.tr("Invalid numeric.");
            return;
        }
        let mut ask = true;
        if let Action::Shape(_, name, size) = &mut a
            && self.prepare.tree.shape.is_none()
        {
            let saved = self.desktop.config.settings["primitive_size"][*name].as_str().unwrap_or_default();
            apply_saved(&mut size[..shape_labels(name).len()], saved);
            ask = self.desktop.flag("enable_primitive_size_dialog");
            let mut texts: [String; 3] = Default::default();
            for (text, value) in texts.iter_mut().zip(size.iter()) {
                *text = value.to_string();
            }
            let form = ShapeForm { uniform: false, save: false, hide: false, texts, focused: false };
            self.prepare.tree.shape = ask.then_some(form);
        }
        // The warning for more than a million triangles names what is subdivided.
        let mut large = None;
        if let Action::Subdivide(part) = a {
            let s = &self.editor.scene;
            if let Some(o) = s.selected.first().and_then(|&i| s.model.objects.get(i)) {
                let chosen = o.volumes.iter().filter(|v| part.map_or(v.is_model_part(), |id| v.id == id));
                if chosen.map(|v| v.mesh.indices().len()).sum::<usize>() * 4 > 1_000_000 {
                    let name = o.volumes.iter().find(|v| Some(v.id) == part).map_or(&o.name, |v| &v.name);
                    let text = self.tr("\"%s\" will exceed 1 million faces after this subdivision, which may increase slicing time. Do you want to continue?");
                    let kind = self.tr(if part.is_some() { "Part" } else { "Object" });
                    large = Some(format!("{kind} {}", text.replace("%s", name)));
                }
            }
        }
        let title = match a {
            _ if !ask => None,
            Action::Subdivide(_) => large.is_some().then_some("Warning"),
            Action::Shape(_, name, _) => Some(name),
            Action::Simplify(_) => Some("Simplify Model"),
            _ => None,
        };
        if let Some(title) = title {
            let mut ok = false;
            let response = Modal::new(Id::new("tree-edit")).show(ctx, |ui| {
                crate::controls::title(ui, self.tr(title));
                match &mut a {
                    Action::Shape(_, name, size) => {
                        if let Some(form) = self.prepare.tree.shape.as_mut() {
                            ok = shape_fields(ui, &self.cat, shape_labels(name), size, form);
                        }
                    }
                    Action::Simplify(n) => {
                        ui.label(self.tr("Triangles"));
                        ui.add(DragValue::new(n).range(4..=usize::MAX));
                    }
                    _ => {
                        if let Some(text) = &large {
                            ui.label(text);
                        }
                    }
                }
                let [yes, no] = if large.is_some() { ["Yes", "No"] } else { ["OK", "Cancel"] };
                crate::controls::answers(ui, |ui| {
                    ok |= crate::controls::main(ui, true, self.tr(yes)).clicked();
                    if crate::controls::other(ui, true, self.tr(no)).clicked() {
                        ui.close();
                    }
                });
            });
            if !ok {
                if !response.should_close() {
                    self.prepare.tree.pending = Some((a, rev));
                } else {
                    self.prepare.tree.shape = None;
                }
                return;
            }
        }
        if let Action::Shape(_, name, size) = &a
            && let Some(form) = self.prepare.tree.shape.take()
        {
            let settings = &mut self.desktop.config.settings;
            if form.hide {
                settings["app"]["enable_primitive_size_dialog"] = false.into();
            }
            if form.save {
                let size = size[..shape_labels(name).len()].iter().map(f64::to_string).collect::<Vec<_>>();
                settings["primitive_size"][*name] = size.join(" ").into();
            }
        }
        if let Action::Rename(part) = a {
            let name = &self.prepare.tree.name;
            if name.is_empty() {
                return;
            }
            if rows::invalid(name) {
                self.message = rows::warning(&self.cat);
                return;
            }
            if let Err(err) = self.editor.edit(|s| {
                let index = *s.selected.first().ok_or("Select an object")?;
                rows::rename(&mut s.model.objects[index], part, name)
            }) {
                self.message = err;
            }
            return;
        }
        let path = if matches!(a, Action::Replace | Action::Import(_)) {
            match dialog::pick(if matches!(a, Action::Replace) { "*.stl *.STL" } else { "*.stl *.STL *.obj *.OBJ" }) {
                Ok(Some(p)) => Some(p),
                Ok(None) => return,
                Err(e) => {
                    self.message = e;
                    return;
                }
            }
        } else {
            None
        };
        let keep_paint = self.desktop.flag("keep_painting");
        let modifier =
            matches!(a, Action::Shape(Some(Kind::ParameterModifier), ..) | Action::Import(Kind::ParameterModifier));
        if let Err(e) = self.editor.edit(|s| s.tree_action(a, path.as_deref(), keep_paint)) {
            self.message = self.tr(&e);
        } else {
            self.view = None;
            if modifier {
                self.modifier_added();
            }
            if let Action::SetRange(id, _, range) = a
                && let Some(object) =
                    self.editor.scene.selected.first().and_then(|i| self.editor.scene.model.objects.get(*i))
                && object.id == id
                && let Some(index) = object.layer_config_ranges.iter().position(|(key, _)| *key == range)
            {
                self.settings.scope = fields::Scope::Layer(object.id, index);
            }
            if let Action::Move(_, _) = a {
                let s = &self.editor.scene;
                let oid = s.model.objects[*s.selected.first().unwrap()].id;
                self.settings.scope = s.focus().map_or(fields::Scope::Object(oid), |v| fields::Scope::Part(oid, v));
            }
            if matches!(a, Action::RemoveRange(_)) {
                self.settings.scope = fields::Scope::Global;
            }
        }
    }
}

#[test]
fn range_bounds_accept_both_decimal_separators() {
    assert_eq!(parse_range_bound("1,75"), Some(1.75));
    assert_eq!(parse_range_bound("."), Some(0.));
    for bad in ["-0.3", "inf", "NaN", "broken", "1.2,3"] {
        assert_eq!(parse_range_bound(bad), None);
    }
    assert_eq!(new_bound([0., 2.], 0, 3.), [3., 3.5]);
    assert_eq!(new_bound([1., 2.], 1, 0.5), [1., 2.]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reorder_and_rename_round_trip() -> Result<(), String> {
        let mut e = cube()?;
        e.edit(|s| rows::rename(&mut s.model.objects[0], None, "Box"))?;
        assert_eq!(e.scene.model.objects[0].volumes[0].name, "Box");
        e.command("clone_selected")?;
        let ids = e.scene.model.objects.iter().map(|o| Row::Object(o.id)).collect::<Vec<_>>();
        e.edit(|s| s.move_row(ids[1], ids[0]))?;
        assert_eq!(Row::Object(e.scene.model.objects[0].id), ids[1]);
        e.command("undo")?;
        assert_eq!(Row::Object(e.scene.model.objects[0].id), ids[0]);
        e.command("redo")?;
        e.edit(|s| s.tree_action(Action::Shape(Some(Kind::ModelPart), "Cube", [5.; 3]), None, false))?;
        let o = &e.scene.model.objects[0];
        let id = o.volumes[1].id;
        let from = Row::Part(o.id, id);
        let to = Row::Part(o.id, o.volumes[0].id);
        e.edit(|s| rows::rename(&mut s.model.objects[0], Some(id), "Small"))?;
        e.edit(|s| s.move_row(from, to))?;
        assert_eq!(e.scene.focus(), Some(id));
        let copy = reopen(&e)?;
        assert_eq!(copy.scene.model.objects[0].volumes[0].name, "Small");
        assert_eq!(copy.scene.model.objects[0].volumes[1].name, "Box");
        Ok(())
    }
    #[test]
    fn subdivision_splits_the_parts_and_undoes() -> Result<(), String> {
        let mut e = cube()?;
        let faces = e.scene.model.objects[0].volumes[0].mesh.indices().len();
        e.edit(|s| s.tree_action(Action::Subdivide(None), None, false))?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), faces * 4);
        assert_eq!(
            e.scene.model.objects[0].instance_bounding_box(&e.scene.model.objects[0].instances[0], false).min[2],
            0.
        );
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), faces);
        Ok(())
    }
    #[test]
    fn printable_propagates_first_selection_and_aggregates_instances() -> Result<(), String> {
        let mut e = cube()?;
        e.command("clone_selected")?;
        e.command("toggle_printable")?;
        e.command("select_all_plates")?;
        e.command("toggle_printable")?;
        assert!(e.scene.model.objects.iter().all(|o| !rows::printed(o)));
        e.command("undo")?;
        assert!(rows::printed(&e.scene.model.objects[0]));
        assert!(!rows::printed(&e.scene.model.objects[1]));
        e.scene.selected = [0].into();
        e.command("add_instance")?;
        for n in 0..2 {
            e.scene.focus = Some(e.scene.model.objects[0].instances[n].id);
            e.command("toggle_printable")?;
            assert_eq!(rows::printed(&e.scene.model.objects[0]), n == 0);
        }
        e.command("toggle_printable")?;
        assert!(rows::printed(&e.scene.model.objects[0]));
        Ok(())
    }
    fn cube() -> Result<Editor, String> {
        let mut editor = Editor::default();
        editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        Ok(editor)
    }
    #[test]
    fn toolbar_splits_while_the_object_list_is_hidden() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        app.editor = cube()?;
        let mut mesh = orca_mesh::its_make_cube(5., 5., 5.);
        let mut other = mesh.clone();
        other.translate([20., 0., 0.]);
        mesh.merge(&other);
        app.editor.scene.model.objects[0].volumes[0].mesh = mesh.into();
        app.editor.scene.selected = [0].into();
        app.home = false;
        assert!(!app.prepare.object_settings && Tree::can_split(&app.editor.scene, true));
        app.prepare.tree.split(true, app.editor.revision);
        let ctx = Context::default();
        for _ in 0..2 {
            let _ = ctx.run(Default::default(), |ctx| app.draw(ctx, None));
        }
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        Ok(())
    }
    #[test]
    fn repair_object_changes_all_parts_in_one_undo_step() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut app = App::new(temp.path());
        app.editor = cube()?;
        let o = &mut app.editor.scene.model.objects[0];
        let mesh = orca_mesh::its_make_cube(20., 20., 20.);
        let open = orca_mesh::IndexedTriangleSet::new(mesh.vertices().to_vec(), mesh.indices()[..10].to_vec()).unwrap();
        o.volumes.clear();
        let v = o.add_volume(open.clone(), Kind::ModelPart);
        assert!(v.supported_facets.set_triangle_from_string(0, "4"));
        o.add_volume(open, Kind::NegativeVolume);
        let ctx = Context::default();
        let counts = |app: &App| {
            app.editor.scene.model.objects[0].volumes.iter().map(|v| v.mesh.indices().len()).collect::<Vec<_>>()
        };
        let apply = |app: &mut App| {
            let _ = ctx.run(Default::default(), |ctx| app.tree_dialog(ctx, Choices::of(Action::Repair)));
            let start = std::time::Instant::now();
            while app.prepare.pending.is_some() {
                let _ = ctx.run(Default::default(), |ctx| app.poll_edit(ctx));
                assert!(start.elapsed().as_secs() < 10);
            }
        };
        apply(&mut app);
        assert_eq!(counts(&app), [12, 12]);
        assert!(app.message.is_empty(), "{}", app.message);
        let notice = app.notices.last_short_info();
        assert!(notice.contains("Custom supports and color painting were removed"), "{notice}");
        let revision = app.editor.revision;
        apply(&mut app);
        assert_eq!(app.editor.revision, revision);
        assert!(app.message.is_empty(), "{}", app.message);
        let notice = app.notices.last_short_info();
        assert!(notice.contains("needed no repair"), "{notice}");
        app.editor.command("undo")?;
        assert_eq!(counts(&app), [10, 10]);
        let id = app.editor.scene.model.objects[0].volumes[1].id;
        app.editor.scene.choose(0, id, false);
        apply(&mut app);
        assert_eq!(counts(&app), [10, 12]);
        Ok(())
    }
    fn reopen(e: &Editor) -> Result<Editor, String> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("object-list.3mf");
        job::save_new(&file, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&file)?;
        Ok(copy)
    }
    #[test]
    fn original_archives_keep_placements_after_edit() -> Result<(), String> {
        for file in ["saved.3mf", "split.3mf"] {
            let mut e = Editor::default();
            e.load(&Path::new("../project/examples/fixtures").join(file))?;
            let obj = &e.scene.model.objects[0];
            assert_eq!(obj.name, "part210");
            let original = obj.instances[0].transform.offset();
            e.command("select_all_plates")?;
            e.edit(|s| s.tree_action(Action::Shape(Some(Kind::ParameterModifier), "Cube", [2.; 3]), None, false))?;
            let r = reopen(&e)?;
            let obj = &r.scene.model.objects[0];
            assert_eq!(obj.volumes.len(), 2);
            assert_eq!(obj.volumes[1].kind, Kind::ParameterModifier);
            assert_eq!(obj.instances[0].transform.offset(), original);
            e.command("undo")?;
            assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
        }
        Ok(())
    }
    #[test]
    fn instance_isolation_and_separation() -> Result<(), String> {
        let mut e = cube()?;
        e.command("add_instance")?;
        let obj = &e.scene.model.objects[0];
        let first = obj.instances[0].transform.offset();
        let second = obj.instances[1].transform.offset();
        e.scene.focus = Some(obj.instances[1].id);
        e.transform(Tool::Move, 0, 4., false)?;
        let obj = &e.scene.model.objects[0];
        assert_eq!(obj.instances[0].transform.offset(), first);
        assert_eq!(obj.instances[1].transform.offset()[0], second[0] + 4.);
        e.command("toggle_printable")?;
        assert!(e.scene.model.objects[0].instances[0].printable);
        assert!(!e.scene.model.objects[0].instances[1].printable);
        e.command("undo")?;
        e.edit(|s| s.tree_action(Action::Separate, None, false))?;
        assert_eq!(e.scene.model.objects.len(), 2);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].instances.len(), 2);
        e.command("delete_selected")?;
        assert_eq!(e.scene.model.objects[0].instances.len(), 1);
        e.command("undo")?;
        assert_eq!(reopen(&e)?.scene.model.objects[0].instances.len(), 2);
        Ok(())
    }
    #[test]
    fn finishing_a_range_edit_does_not_depend_on_selection() -> Result<(), String> {
        let mut e = cube()?;
        e.edit(|s| s.tree_action(Action::Range([0., 2.]), None, false))?;
        let id = e.scene.model.objects[0].id;
        e.scene.selected.clear();
        e.edit(|s| s.tree_action(Action::SetRange(id, 0, [1.5, 2.]), None, false))?;
        assert_eq!(e.scene.model.objects[0].layer_config_ranges.iter().next().unwrap().0, [1.5, 2.]);
        Ok(())
    }

    #[test]
    fn adjacent_ranges_split_the_next_range_and_keep_its_settings() -> Result<(), String> {
        let mut e = cube()?;
        e.edit(|s| s.tree_action(Action::Range([0., 2.]), None, false))?;
        e.edit(|s| s.tree_action(Action::Range([2., 4.]), None, false))?;
        e.scene.model.objects[0].layer_config_ranges.configs_mut().nth(1).unwrap().insert("wall_loops", Value::Int(7));
        e.edit(|s| s.tree_action(Action::RangeAfter(0), None, false))?;
        let ranges: Vec<_> = e.scene.model.objects[0].layer_config_ranges.iter().collect();
        assert_eq!(ranges.iter().map(|(key, _)| *key).collect::<Vec<_>>(), [[0., 2.], [2., 3.], [3., 4.]]);
        assert_eq!(ranges[1].1.int("wall_loops"), None);
        assert_eq!(ranges[2].1.int("wall_loops"), Some(7));
        Ok(())
    }

    #[test]
    fn parts_and_height_ranges_round_trip() -> Result<(), String> {
        let mut e = cube()?;
        let rev = e.revision;
        assert!(e.edit(|s| s.tree_action(Action::DeletePart, None, false)).is_err());
        assert_eq!(e.revision, rev);
        for (_, kind) in KINDS {
            e.edit(|s| s.tree_action(Action::Shape(Some(kind), "Cube", [5.; 3]), None, false))?;
        }
        e.edit(|s| s.tree_action(Action::Range([1., 3.]), None, false))?;
        assert!(e.edit(|s| s.tree_action(Action::Range([2., 4.]), None, false)).is_err());
        let saved = reopen(&e)?;
        let obj = &saved.scene.model.objects[0];
        for (_, kind) in KINDS {
            assert!(obj.volumes.iter().any(|v| v.kind == kind), "{kind:?}");
        }
        let (range, cfg) = obj.layer_config_ranges.iter().next().ok_or("missing layer range")?;
        assert_eq!(*range, [1., 3.]);
        assert_eq!(cfg.float("layer_height"), e.scene.config.float("layer_height"));
        e.command("undo")?;
        assert!(e.scene.model.objects[0].layer_config_ranges.is_empty());
        Ok(())
    }
    #[test]
    fn part_clipboard_and_range_resize_are_atomic() -> Result<(), String> {
        let mut e = cube()?;
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.edit(|s| s.tree_action(Action::Import(Kind::SupportEnforcer), Some(path), false))?;
        let first = e.scene.focus().unwrap();
        e.command("copy")?;
        e.command("paste")?;
        assert_ne!(first, e.scene.focus().unwrap());
        assert_eq!(e.scene.model.objects[0].volumes.len(), 3);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
        e.edit(|s| s.tree_action(Action::Type(Kind::NegativeVolume), None, false))?;
        assert_eq!(e.scene.model.objects[0].volumes[1].kind, Kind::NegativeVolume);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[1].kind, Kind::SupportEnforcer);
        e.edit(|s| s.tree_action(Action::Range([1., 2.]), None, false))?;
        let id = e.scene.model.objects[0].id;
        e.edit(|s| s.tree_action(Action::SetRange(id, 0, [3., 4.]), None, false))?;
        assert_eq!(e.scene.model.objects[0].layer_config_ranges.iter().next().unwrap().0, [3., 4.]);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].layer_config_ranges.iter().next().unwrap().0, [1., 2.]);
        Ok(())
    }
    #[test]
    fn assembly_preserves_world_coordinates() -> Result<(), String> {
        let mut e = cube()?;
        e.command("clone_selected")?;
        e.transform(Tool::Rotate, 2, 37., false)?;
        let before: Vec<_> = e
            .scene
            .model
            .objects
            .iter()
            .map(|o| o.instances[0].transform.compose(o.volumes[0].transform).transform_point([1., 2., 3.]))
            .collect();
        e.command("select_all_plates")?;
        e.edit(|s| s.tree_action(Action::Assemble(false), None, false))?;
        let out = &e.scene.model.objects[0];
        assert_eq!(out.volumes.len(), before.len());
        for (v, p) in out.volumes.iter().zip(before) {
            let q = out.instances[0].transform.compose(v.transform).transform_point([1., 2., 3.]);
            for (x, y) in p.into_iter().zip(q) {
                assert!((x - y).abs() < 1e-8);
            }
        }
        assert_eq!(reopen(&e)?.scene.model.objects[0].volumes.len(), 2);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects.len(), 2);
        Ok(())
    }
}
#[test]
fn saved_shape_sizes_need_every_dimension() {
    let sizes = ["1 2.5  3", "1 2", "1 2 x", "1 2 0", "", "1 2 inf"].map(|saved| {
        let mut size = [9.; 3];
        apply_saved(&mut size, saved);
        size
    });
    assert_eq!(sizes, [[1., 2.5, 3.], [9.; 3], [9.; 3], [9.; 3], [9.; 3], [9.; 3]]);
}
