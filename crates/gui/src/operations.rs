//! Prepare tools. Apply the completed operation in one undo record.
use super::*;

use scene::Scene;
mod emboss;
mod fonts;
mod styles;
mod svg;
mod text;

pub(crate) use text::{Create, TextTool};

#[derive(Default)]
pub(super) struct FontTools {
    fonts: fonts::Fonts,
    styles: Option<styles::Styles>,
    prompt: Option<styles::Prompt>,
    /// The lock that keeps a text upright is open.
    free: bool,
}

use svg::Svg;

#[derive(Default)]
pub(super) struct Layout {
    properties: orca_model::FontProperties,
    spacing: Option<(u32, i32)>,
    collection_count: u32,
    metadata: Option<orca_model::TextConfiguration>,
    face: Option<fonts::Face>,
    missing: bool,
    resolved: bool,
    picker: fonts::Picker,
}
impl Layout {
    fn config(&self, font: &Path, value: &str, size: f32) -> orca_model::TextConfiguration {
        let mut config = self.metadata.clone().unwrap_or_else(|| orca_model::TextConfiguration {
            source: orca_model::FontSource::FilePath,
            path: font.to_string_lossy().into_owned(),
            ..Default::default()
        });
        config.properties.clone_from(&self.properties);
        config.text = value.into();
        config.size_in_mm = size;
        config
    }

    fn load(&mut self, config: &orca_model::TextConfiguration) {
        self.properties.clone_from(&config.properties);
        self.metadata = Some(config.clone());
        self.face = None;
        self.resolved = false;
        self.spacing = None;
        self.collection_count = 0;
    }

    fn read_font(&mut self, font: &Path) {
        self.spacing = None;
        self.collection_count = std::fs::read(font).ok().map_or(0, |bytes| {
            let index = self.properties.collection_number.unwrap_or(0);
            self.spacing = orca_edit::emboss::spacing_limit_at(&bytes, index).map(|limit| (index, limit));
            ttf_parser::fonts_in_collection(&bytes).unwrap_or(1)
        });
    }

    fn resolve(&mut self, catalog: &fonts::Catalog, font: &mut PathBuf) {
        self.resolved = true;
        let Some(config) = &self.metadata else { return };
        use orca_model::FontSource;
        if config.source == FontSource::FilePath && Path::new(&config.path).is_file() {
            *font = PathBuf::from(&config.path);
            self.missing = false;
        } else {
            let exact = catalog.resolve(config);
            self.missing = exact.is_none();
            self.face = exact.or_else(|| catalog.fallback(&config.properties)).cloned();
            if let Some(face) = &self.face {
                font.clone_from(&face.path);
            }
        }
        self.read_font(font);
        if self.properties.collection_number.unwrap_or(0) >= self.collection_count || self.spacing.is_none() {
            self.missing = true;
        }
    }

    fn select(&mut self, face: fonts::Face, font: &mut PathBuf, keep_collection: bool) {
        let config = self.metadata.get_or_insert_with(Default::default);
        config.properties.clone_from(&self.properties);
        let index = self.properties.collection_number;
        face.describe(config);
        self.properties.clone_from(&config.properties);
        font.clone_from(&face.path);
        self.face = Some(face);
        if keep_collection {
            self.properties.collection_number = index;
        }
        self.read_font(font);
        if self.properties.collection_number.unwrap_or(0) >= self.collection_count {
            self.properties.collection_number = None;
            self.spacing = None;
        }
        self.missing = false;
    }

    /// The italic button: another face of the family, or letters that lean.
    fn set_italic(&mut self, on: bool, catalog: &fonts::Catalog, font: &mut PathBuf) {
        let Some(face) = self.face.clone() else { return };
        if !on {
            self.properties.skew = None;
            if face.italic()
                && let Some(other) = catalog.variant(&face, face.weight >= 600, false)
            {
                self.select(other.clone(), font, true);
            }
        } else if let Some(other) =
            catalog.variant(&face, face.weight >= 600, true).filter(|other| other.path != face.path)
        {
            self.select(other.clone(), font, true);
        } else {
            self.properties.skew = Some(0.2);
        }
    }

    fn set_bold(&mut self, on: bool, catalog: &fonts::Catalog, font: &mut PathBuf) {
        let Some(face) = self.face.clone() else { return };
        if !on {
            self.properties.boldness = None;
            if face.weight >= 600
                && let Some(other) = catalog.variant(&face, false, face.italic())
            {
                self.select(other.clone(), font, true);
            }
        } else if let Some(other) = catalog.variant(&face, true, face.italic()).filter(|other| other.path != face.path)
        {
            self.select(other.clone(), font, true);
        } else {
            self.properties.boldness = Some(20.);
        }
    }
}

impl Operation {
    /// The entry of the toolbar that opened it.
    pub(super) fn tool(&self) -> Option<&'static str> {
        match self {
            Self::Face(_) => Some("gizmo_flatten"),
            Self::Boolean => Some("gizmo_mesh_boolean"),
            Self::Assemble { .. } => Some("gizmo_assembly"),
            Self::Text(_) | Self::Svg(_) => Some("gizmo_emboss"),
            Self::Ears { .. } => Some("gizmo_brim_ears"),
            Self::Window(g) => Some(g.id),
        }
    }
}
pub(super) enum Operation {
    Face(Vec<orca_edit::Plane>),
    Boolean,
    Assemble { planes: [Vec<orca_edit::Plane>; 2], selected: [usize; 2] },
    Text(Box<TextTool>),
    Window(Box<gizmo::Gizmo>),
    Ears { radius: f32, detection: f32, angle: f32, xy: [f64; 2] },
    Svg(Box<Svg>),
}

fn has_emboss_base(o: &orca_model::ModelObject, target: Option<usize>) -> bool {
    o.volumes.iter().enumerate().any(|(j, v)| Some(j) != target && v.is_model_part())
}

// EmbossJob.cpp CreateObjectJob projects the viewport center onto the bed.
fn emboss_position(s: &Scene, camera: &camera::Camera) -> [f64; 3] {
    use orca_geometry::{Point, Polygon};
    let [ox, oy, _] = s.plates.plates[s.current].origin;
    let bed = Polygon::new(s.plates.shapes.bed.iter().map(|p| Point::new(p[0] as i64, p[1] as i64)).collect());
    let dir = camera.rotation().transpose().transform_vector3(glam::Vec3::Z).as_dvec3();
    if dir.z.abs() >= 1e-4 {
        let target = camera.target.as_dvec3();
        let hit = target - dir * (target.z / dir.z);
        if bed.contains(Point::new((hit.x - ox) as i64, (hit.y - oy) as i64), false) {
            return [hit.x, hit.y, 0.];
        }
    }
    bed.centroid().map_or_else(|| s.center(), |p| [ox + p.x as f64, oy + p.y as f64, 0.])
}

impl Operation {
    fn new(id: &'static str, s: &Scene, i: usize) -> Result<Self, String> {
        let obj = &s.model.objects[i];
        Ok(match id {
            "gizmo_assembly" => {
                let planes = |idx: usize| {
                    let faces = orca_edit::lay_on_face_planes(&s.model.objects[idx])
                        .map_err(|_| "Unable to generate convex hull")?;
                    if faces.is_empty() {
                        return Err("No flat faces found");
                    }
                    Ok(faces)
                };
                Self::Assemble { planes: [planes(i)?, planes(*s.selected.last().unwrap())?], selected: [0, 0] }
            }
            "gizmo_mesh_boolean" => Self::Boolean,
            "gizmo_flatten" => {
                let faces = orca_edit::lay_on_face_planes(obj).map_err(|_| "Unable to generate convex hull")?;
                if faces.is_empty() {
                    return Err("No flat faces found".into());
                }
                Self::Face(faces)
            }
            id if gizmo::window(id) => Self::Window(Box::new(gizmo::Gizmo::new(id, s, i).ok_or("No editable volume")?)),
            "svg" => Self::Svg(Box::default()),
            "gizmo_brim_ears" => {
                let nozzle = s
                    .config
                    .floats("nozzle_diameter")
                    .and_then(|v| v.first())
                    .copied()
                    .ok_or("Missing nozzle diameter")?;
                let Some(orca_config::Value::FloatOrPercent(width)) =
                    s.config.get("initial_layer_line_width").map(|o| &o.value)
                else {
                    return Err("Missing first layer width".into());
                };
                let width = if width.percent { width.value * nozzle / 100. } else { width.value };
                Self::Ears {
                    radius: ((8. * width) as f32).clamp(0.1, 100.),
                    detection: 1.,
                    angle: 125.,
                    xy: obj.bounding_box_exact().center()[..2].try_into().unwrap(),
                }
            }
            _ => return Err("Unknown tool".into()),
        })
    }
    fn create_object(&self, s: &mut Scene, position: [f64; 3]) -> Result<(), String> {
        let i = s.model.objects.len();
        s.model.add_object().add_instance(Default::default());
        if let Err(e) = self.apply(s, i, 0) {
            s.model.objects.pop();
            return Err(e);
        }
        let object = &mut s.model.objects[i];
        object.name = object.volumes[0].name.clone();
        object.center_around_origin(false);
        object.instances[0].transform.set_offset(position);
        object.ensure_on_bed(false);
        s.start_assembly();
        s.selected = [i].into();
        s.focus = None;
        Ok(())
    }
    fn apply(&self, s: &mut Scene, i: usize, choice: usize) -> Result<(), String> {
        if let Self::Assemble { planes, selected } = self {
            use glam::{DMat3, DQuat, DVec3};
            let j = *s.selected.last().unwrap();
            let plane = |side: usize, index: usize| {
                let p = &planes[side][selected[side]];
                let t = s.model.objects[index].instances[0].transform;
                // The inverse rows become columns for the normal transform.
                let n = DMat3::from_cols_array_2d(&t.block_inverse()) * DVec3::from(p.normal);
                (DVec3::from(t.transform_point(p.center)), n.normalize())
            };
            let (target, normal) = plane(0, i);
            let (start, moving) = plane(1, j);
            if !normal.is_finite() || !moving.is_finite() {
                return Err("Invalid face normal".into());
            }
            let rotation = DQuat::from_rotation_arc(moving, -normal);
            let rows = DMat3::from_quat(rotation).transpose().to_cols_array_2d();
            let mut delta = orca_geometry::Transformation::from_linear(rows);
            delta.set_offset((target - rotation * start).to_array());
            let t = &mut s.model.objects[j].instances[0].transform;
            *t = delta.compose(*t);
            return Ok(());
        }
        if matches!(self, Self::Boolean) {
            let j = *s.selected.last().unwrap();
            let (kind, name) = match choice {
                0 => (orca_edit::BooleanOp::Union, "Union"),
                1 => (orca_edit::BooleanOp::Difference, "Difference"),
                _ => (orca_edit::BooleanOp::Intersection, "Intersection"),
            };
            let mesh = orca_edit::boolean_mesh(
                &s.model.objects[i].mesh(),
                &s.model.objects[j].mesh(),
                kind,
                orca_edit::BooleanBackend::Cgal,
                crate::edit_worker::progress,
            )?;
            if mesh.indices().is_empty() {
                return Err("Empty result".into());
            }
            s.model.objects.remove(j);
            let obj = &mut s.model.objects[i];
            let mut mesh = mesh;
            mesh.transform(obj.instances[0].transform.inverse(), true);
            obj.volumes.clear();
            obj.add_volume(mesh, orca_model::ModelVolumeType::ModelPart).name = name.into();
            obj.input_file.clear();
            s.selected = [i].into();
            return Ok(());
        }
        let obj = &mut s.model.objects[i];
        match self {
            Self::Assemble { .. } | Self::Boolean => unreachable!(),
            Self::Text(_) => unreachable!(),
            Self::Face(planes) => orca_edit::lay_on_face(obj, 0, planes[choice].normal)?,
            Self::Window(g) => return g.apply(s),
            Self::Svg(settings) => settings.apply(obj)?,
            Self::Ears { radius, detection, angle, xy } => {
                if choice == 2 {
                    let pos =
                        obj.instances[0].transform.inverse().transform_point([xy[0], xy[1], 0.]).map(|x| x as f32);
                    if !orca_edit::add_brim_ear(obj, orca_model::BrimPoint { pos, head_front_radius: *radius }) {
                        return Err("Point already exists".into());
                    }
                    return Ok(());
                }
                if choice >= 3 {
                    obj.brim_points.remove(choice - 3);
                    return Ok(());
                }
                if choice == 0 {
                    obj.brim_points.clear();
                } else {
                    orca_edit::auto_brim_ears(obj, 0, *detection, *angle, *radius, crate::edit_worker::progress)?;
                }
            }
        }
        Ok(())
    }
}

impl App {
    /// Opens the Text panel: on the chosen text, else on a new one in the chosen object or on the bed.
    pub(crate) fn open_text(
        &mut self,
        kind: Option<orca_model::ModelVolumeType>,
        at: Option<(glam::DVec3, glam::DVec3)>,
    ) {
        let scene = &self.editor.scene;
        let object = scene.selected.first().copied().filter(|_| scene.selected.len() == 1);
        let chosen = object.filter(|_| kind.is_none()).and_then(|i| {
            let volumes = &scene.model.objects[i].volumes;
            let v = match scene.focus() {
                Some(id) => volumes.iter().find(|v| v.id == id),
                None => (volumes.len() == 1).then(|| &volumes[0]),
            };
            v.filter(|v| v.text_configuration.is_some()).map(|v| v.id)
        });
        let mut tool = TextTool::default();
        match chosen {
            Some(id) => tool.volume = id,
            None => {
                let kind = kind.unwrap_or(orca_model::ModelVolumeType::ModelPart);
                tool.create = Some(Create { object, kind, at });
            }
        }
        if chosen.is_some() && !tool.load(&self.editor.scene, self.editor.revision) {
            return;
        }
        self.emboss_fonts.prompt = None;
        let i = object.unwrap_or(0);
        self.prepare.operation = Some((i, self.editor.revision, Operation::Text(Box::new(tool))));
    }
    /// Closes the Text panel, which takes a text without letters with it. Whether it was open.
    pub(crate) fn close_text(&mut self) -> bool {
        let Some((_, _, Operation::Text(tool))) = &self.prepare.operation else { return false };
        let (id, empty) = (tool.volume, tool.create.is_none() && tool.text.trim().is_empty());
        self.prepare.operation = None;
        if empty && let Err(e) = self.editor.edit(|s| emboss::remove(s, id)) {
            self.message = e;
        }
        true
    }
    /// "Add text" and "Add SVG" of the menus. Where the right button was pressed is where a part goes.
    pub(crate) fn add_emboss(&mut self, kind: Option<orca_model::ModelVolumeType>, text: bool) {
        self.close_text();
        let object = self.editor.scene.selected.first().copied();
        let at = self.prepare.clicked.filter(|c| Some(c.0) == object).map(|c| (c.1, c.2));
        match (kind, text) {
            (Some(_), true) => self.open_text(kind, at),
            (None, _) => {
                self.editor.scene.selected.clear();
                self.begin_standalone_emboss(text);
            }
            (Some(kind), false) => {
                if let Some(i) = object {
                    let negative = kind == orca_model::ModelVolumeType::NegativeVolume;
                    let tool = Svg { negative, ..Default::default() };
                    self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::new(tool))));
                }
            }
        }
    }
    // Reserve the next object index only in the dialog. Cancel leaves the scene untouched.
    pub(super) fn begin_standalone_emboss(&mut self, text: bool) {
        let i = self.editor.scene.model.objects.len();
        if text {
            self.open_text(None, None);
        } else {
            self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::default())));
        }
    }
    pub(super) fn begin_operation(&mut self, id: &'static str) {
        self.prepare.ear_drag = None;
        if id == "gizmo_emboss" {
            if !self.close_text() {
                self.open_text(None, None);
            }
            return;
        }
        let Some(&i) = self.editor.scene.selected.first() else {
            return;
        };
        if self.prepare.window().is_some_and(|g| g.id == id) {
            self.prepare.operation = None;
            return;
        }
        if gizmo::window(id) {
            self.prepare.operation = gizmo::Gizmo::new(id, &self.editor.scene, i)
                .map(|g| (i, self.editor.revision, Operation::Window(Box::new(g.with_zoom(self.camera.zoom)))));
            return;
        }
        match Operation::new(id, &self.editor.scene, i) {
            Ok(op) => self.prepare.operation = Some((i, self.editor.revision, op)),
            Err(e) => self.message = e,
        }
    }
    pub(super) fn operation_dialog(&mut self, ctx: &Context) {
        if self.prepare.window().is_some() {
            return;
        }
        let Some((i, revision, mut op)) = self.prepare.operation.take() else {
            return;
        };
        if let Operation::Text(tool) = &mut op {
            let open = self.text_panel(ctx, tool);
            let revision = self.editor.revision;
            self.prepare.operation = Some((i, revision, op));
            if !open {
                self.close_text();
            }
            return;
        }
        if revision != self.editor.revision {
            return;
        }
        let standalone = i == self.editor.scene.model.objects.len();
        let mut selected = None;
        let mut closed = false;
        let ears = matches!(op, Operation::Ears { .. });
        if let Operation::Ears { radius, detection, angle, .. } = &mut op {
            let anchor = self.tool_anchor(ctx.available_rect());
            (selected, closed) = self.ears_panel(ctx, anchor, i, [radius, angle, detection]);
        }
        let tr = |label| self.cat.tr(label).to_owned();
        let controls = |ui: &mut Ui| {
            match &mut op {
                Operation::Assemble { planes, selected: indices } => {
                    crate::controls::title(ui, tr("Assemble"));
                    for (side, faces) in planes.iter().enumerate() {
                        ui.label(
                            &self.editor.scene.model.objects
                                [if side == 0 { i } else { *self.editor.scene.selected.last().unwrap() }]
                            .name,
                        );
                        ScrollArea::vertical().id_salt(side).max_height(145.).show(ui, |ui| {
                            for (index, face) in faces.iter().enumerate() {
                                let [x, y, z] = face.normal;
                                ui.selectable_value(
                                    &mut indices[side],
                                    index,
                                    format!("{:.2} mm²    ({x:.2}, {y:.2}, {z:.2})", face.area),
                                );
                            }
                        });
                    }
                    if ui.button(tr("Coincide")).clicked() {
                        selected = Some(0);
                    }
                }
                Operation::Boolean => {
                    crate::controls::title(ui, tr("Mesh boolean"));
                    for (index, label) in ["Union", "Difference", "Intersection"].iter().enumerate() {
                        if ui.button(tr(label)).clicked() {
                            selected = Some(index);
                        }
                    }
                }
                Operation::Text(_) => unreachable!(),
                Operation::Face(planes) => {
                    crate::controls::title(ui, tr("Lay on Face"));
                    ScrollArea::vertical().max_height(340.).show(ui, |ui| {
                        for (j, p) in planes.iter().enumerate() {
                            let [x, y, z] = p.normal;
                            if ui.button(format!("{:.2} mm²    ({x:.2}, {y:.2}, {z:.2})", p.area)).clicked() {
                                selected = Some(j);
                            }
                        }
                    });
                }
                Operation::Window(_) => unreachable!(),
                Operation::Svg(settings) => {
                    if settings.controls(ui, self.editor.scene.model.objects.get(i), &mut self.message, &self.cat) {
                        selected = Some(0);
                    }
                }
                Operation::Ears { .. } => (),
            }
            closed = ui.button(tr("Cancel")).clicked();
        };
        let dismiss = if ears {
            ctx.input(|i| i.key_pressed(Key::Escape))
        } else {
            Modal::new(Id::new("object tool")).show(ctx, controls).should_close()
        };
        if let Some(choice) = selected {
            if standalone {
                let position = emboss_position(&self.editor.scene, &self.camera);
                self.run_edit(ctx, move |s| op.create_object(s, position));
            } else if matches!(op, Operation::Svg(_) | Operation::Boolean) || (ears && choice == 1) {
                self.run_edit(ctx, move |s| op.apply(s, i, choice));
            } else if let Err(e) = self.editor.edit(|s| op.apply(s, i, choice)) {
                self.message = e;
            }
        } else if !closed && !dismiss {
            self.prepare.operation = Some((i, revision, op));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boolean_two_disjoint_meshes() -> Result<(), String> {
        let mut e = Editor::default();
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(path)?;
        e.load(path)?;
        e.transform(scene::Tool::Move, 0, 50., false)?;
        e.command("select_all")?;
        let before = e.scene.model.bounding_box_exact();
        let op = Operation::new("gizmo_assembly", &e.scene, 0)?;
        e.edit(|s| op.apply(s, 0, 0))?;
        let a = e.scene.model.objects[0].bounding_box_exact();
        let b = e.scene.model.objects[1].bounding_box_exact();
        let delta = glam::DVec3::from(a.center()) - glam::DVec3::from(b.center());
        assert!((delta.length() - a.size()[0]).abs() < 1e-5);
        e.command("undo")?;
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        e.edit(|s| Operation::Boolean.apply(s, 0, 0))?;
        assert_eq!(e.scene.model.objects.len(), 1);
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects.len(), 2);
        Ok(())
    }
    #[test]
    fn boolean_rotated_cubes_with_overlapping_bounds() -> Result<(), String> {
        let mut e = Editor::default();
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(path)?;
        e.load(path)?;
        for (i, obj) in e.scene.model.objects.iter_mut().enumerate() {
            let t = &mut obj.instances[0].transform;
            t.set_rotation([0., 0., std::f64::consts::FRAC_PI_4]);
            let offset = 50. + 16. * i as f64;
            t.set_offset([offset, offset, 10.]);
        }
        e.command("select_all")?;
        let before = e.scene.model.bounding_box_exact();
        let a = e.scene.model.objects[0].bounding_box_exact();
        let b = e.scene.model.objects[1].bounding_box_exact();
        assert!((0..3).all(|i| a.max[i] > b.min[i] && b.max[i] > a.min[i]));
        e.edit(|s| Operation::Boolean.apply(s, 0, 0))?;
        assert_eq!(e.scene.model.objects.len(), 1);
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.indices().len(), 24);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects.len(), 2);
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        Ok(())
    }
    #[test]
    fn multiline_font_matches_cpp() {
        use std::fmt::Write;
        let fonts = FontDefinitions::default();
        let font = &fonts.font_data[&fonts.families[&FontFamily::Monospace][0]];
        for (mode, properties, expected) in [
            (
                "text",
                orca_model::FontProperties::default(),
                include_str!("../../../oracle/edit/multiline_expected.txt"),
            ),
            (
                "align",
                orca_model::FontProperties {
                    char_gap: Some(31),
                    line_gap: Some(-81),
                    align: (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top),
                    ..Default::default()
                },
                include_str!("../../../oracle/edit/aligned_expected.txt"),
            ),
        ] {
            let mut out = String::from(mode);
            for glyph in
                orca_edit::emboss::layout_text(font.font.as_ref(), "Hi\nII", 5., &properties, |_, _| true).unwrap()
            {
                write!(out, " g{}", glyph.letter as u32).unwrap();
                for poly in glyph.shape {
                    for ring in std::iter::once(poly.contour).chain(poly.holes) {
                        out.push_str(" p");
                        for p in ring.points {
                            write!(out, " {} {}", p.x, p.y).unwrap();
                        }
                    }
                }
            }
            out.push('\n');
            assert_eq!(out, expected);
        }
    }
    #[test]
    fn apply_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let bounds = e.scene.model.bounding_box_exact();
        for (tool, choice) in [("gizmo_cut", 0), ("gizmo_flatten", 0), ("gizmo_brim_ears", 1)] {
            let op = Operation::new(tool, &e.scene, 0)?;
            e.edit(|s| op.apply(s, 0, choice))?;
            let objects = &e.scene.model.objects;
            match tool {
                "gizmo_cut" => {
                    assert_eq!(objects.len(), 2);
                    for obj in objects {
                        assert!((obj.bounding_box_exact().size()[2] - bounds.size()[2] / 2.).abs() < 1e-4);
                    }
                }
                "gizmo_flatten" => assert!(objects[0].bounding_box_exact().min[2].abs() < 1e-5),
                _ => assert!(!objects[0].brim_points.is_empty()),
            }
            e.command("undo")?;
            assert_eq!(e.scene.model.bounding_box_exact(), bounds);
            assert!(e.scene.model.objects[0].brim_points.is_empty());
        }
        Ok(())
    }

    #[test]
    fn standalone_emboss_uses_view_center_or_bed_centroid() {
        let mut s = Scene::default();
        s.plates.shapes.bed = vec![[0., 0.], [150., 0.], [0., 150.]];
        let mut camera = camera::Camera::default();
        camera.view("view_top");
        camera.target = glam::Vec3::new(34.5, 63., 5.);
        assert_eq!(emboss_position(&s, &camera), [34.5, 63., 0.]);
        camera.target = glam::Vec3::new(125., 120., 5.);
        assert_eq!(emboss_position(&s, &camera), [50., 50., 0.]);
        camera.view("view_front");
        assert_eq!(emboss_position(&s, &camera), [50., 50., 0.]);
    }

    #[test]
    fn standalone_emboss_creates_one_editable_part_on_the_bed() -> Result<(), String> {
        let mut e = Editor::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(),br#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><path d="M0 0L96 0L96 96L0 96Z"/></svg>"#).unwrap();
        {
            let op = Operation::Svg(Box::new(Svg { file: file.path().into(), ..Default::default() }));
            e.edit(|s| op.create_object(s, [88., 100., 0.]))?;
            assert_eq!(e.scene.selected, [0].into());
            let o = &e.scene.model.objects[0];
            assert_eq!(o.volumes.len(), 1);
            assert!(o.volumes[0].is_model_part());
            let b = o.bounding_box_exact();
            assert_eq!(b.min[2], 0.);
            assert_eq!(b.max[2], 1.);
            assert_eq!(b.center(), [88., 100., 0.5]);
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("emboss.3mf");
            std::fs::write(&path, e.scene.project_bytes(true)?).unwrap();
            let mut reopened = Editor::default();
            reopened.load_project(&path, false)?;
            let v = &reopened.scene.model.objects[0].volumes[0];
            let shape = v.emboss_shape.as_ref().unwrap();
            let Operation::Svg(mut svg) = op else { unreachable!() };
            assert!(shape.svg_file.as_ref().unwrap().file_data.is_some());
            svg.target = Some(0);
            svg.depth = 2.;
            let edit = Operation::Svg(svg);
            reopened.edit(|s| edit.apply(s, 0, 0))?;
            let bounds = reopened.scene.model.objects[0].bounding_box_exact();
            assert_eq!(bounds.min[2], 0.);
            assert_eq!(bounds.max[2], 2.);
            e.command("undo")?;
            assert!(e.scene.model.objects.is_empty());
        }
        Ok(())
    }

    #[test]
    fn svg_and_manual_ears() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(),br#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><path d="M0 0L96 0L96 96L0 96Z"/></svg>"#).unwrap();
        for negative in [false, true] {
            let op =
                Operation::Svg(Box::new(Svg { file: file.path().into(), scale: 50., negative, ..Default::default() }));
            e.edit(|s| op.apply(s, 0, 0))?;
            let part = &e.scene.model.objects[0].volumes[1];
            assert_eq!(part.is_model_part(), !negative);
            let (min, max) = part.mesh.bounds();
            assert!((max[0] - min[0] - 12.7).abs() < 0.001);
            e.command("undo")?;
            assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
        }
        let op = Operation::new("gizmo_brim_ears", &e.scene, 0)?;
        e.edit(|s| op.apply(s, 0, 2))?;
        assert!(e.edit(|s| op.apply(s, 0, 2)).is_err());
        e.edit(|s| op.apply(s, 0, 3))?;
        assert!(e.scene.model.objects[0].brim_points.is_empty());
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].brim_points.len(), 1);
        e.command("undo")?;
        assert!(e.scene.model.objects[0].brim_points.is_empty());
        Ok(())
    }

    #[test]
    fn add_text_of_a_menu_keeps_the_kind_and_the_clicked_point() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path());
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        app.editor.scene.selected = [0].into();
        app.prepare.clicked = Some((0, glam::DVec3::new(1., 2., 3.), glam::DVec3::Y));
        let kind = orca_model::ModelVolumeType::ParameterModifier;
        app.add_emboss(Some(kind), true);
        let Some((_, _, Operation::Text(tool))) = &app.prepare.operation else { return Err("no text tool".into()) };
        let create = tool.create.ok_or("nothing to make")?;
        assert_eq!((create.object, create.kind), (Some(0), kind));
        assert_eq!(create.at, Some((glam::DVec3::new(1., 2., 3.), glam::DVec3::Y)));
        assert!(app.close_text());
        assert_eq!(app.editor.scene.model.objects[0].volumes.len(), 1);
        Ok(())
    }
}
