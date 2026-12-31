//! Prepare tools. Apply the completed operation in one undo record.
use super::*;

use scene::Scene;
mod fonts;
mod styles;
mod svg;

#[derive(Default)]
pub(super) struct FontTools {
    fonts: fonts::Fonts,
    styles: Option<styles::Styles>,
}

use svg::Svg;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Top,
    Bottom,
    Front,
    Back,
    Left,
    Right,
}
impl Side {
    fn label(self) -> &'static str {
        match self {
            Self::Top => "Top",
            Self::Bottom => "Bottom",
            Self::Front => "Front",
            Self::Back => "Back",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
    const ALL: [Self; 6] = [Self::Top, Self::Bottom, Self::Front, Self::Back, Self::Left, Self::Right];
    fn frame(self) -> orca_geometry::Transformation {
        orca_geometry::Transformation::from_linear(match self {
            Self::Top => [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            Self::Bottom => [[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
            Self::Front => [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
            Self::Back => [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
            Self::Left => [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
            Self::Right => [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
        })
    }
    fn from_frame(t: orca_geometry::Transformation) -> Self {
        let m = t.linear();
        Self::ALL
            .into_iter()
            .max_by(|a, b| {
                let score = |s: Self| s.frame().linear().iter().zip(m).map(|(row, r)| row[2] * r[2]).sum::<f64>();
                score(*a).total_cmp(&score(*b))
            })
            .unwrap()
    }
}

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
    styles: styles::StylePicker,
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

    fn font_controls(&mut self, ui: &mut Ui, cat: &Language, catalog: &fonts::Catalog, font: &mut PathBuf, text: &str) {
        if self.missing
            && let Some(config) = &self.metadata
        {
            let requested = config.properties.face_name.as_deref().unwrap_or(&config.path);
            let replacement = self.face.as_ref().map_or(" --- ", |face| &face.name);
            let warning = cat.tr("Can't load exactly same font (\"%1%\"). Application selected a similar one (\"%2%\"). You have to specify font for enable edit text.")
                .replace("%1%", requested).replace("%2%", replacement);
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        ui.horizontal(|ui| {
            ui.label(cat.tr("Font"));
            let name = self.face.as_ref().map_or_else(
                || font.file_name().and_then(|v| v.to_str()).unwrap_or(" --- "),
                |face| face.name.as_str(),
            );
            if let Some(face) = self.picker.show(ui, cat, catalog, name, text) {
                self.select(face, font, false);
            }
            if self.missing {
                if ui.add_enabled(self.face.is_some(), Button::new(cat.tr("Apply"))).clicked()
                    && let Some(face) = self.face.clone()
                {
                    self.select(face, font, false);
                }
                return;
            }
            let Some(face) = self.face.clone() else { return };
            let italic = face.italic() || self.properties.skew.is_some();
            let bold = face.weight >= 600 || self.properties.boldness.is_some();
            let italic_help = if italic { cat.tr("Unset italic") } else { cat.tr("Set italic") };
            let bold_help = if bold { cat.tr("Unset bold") } else { cat.tr("Set bold") };
            if ui.add(Button::selectable(italic, RichText::new("I").italics())).tip(italic_help).clicked() {
                if italic {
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
            if ui.add(Button::selectable(bold, RichText::new("B").strong())).tip(bold_help).clicked() {
                if bold {
                    self.properties.boldness = None;
                    if face.weight >= 600
                        && let Some(other) = catalog.variant(&face, false, face.italic())
                    {
                        self.select(other.clone(), font, true);
                    }
                } else if let Some(other) =
                    catalog.variant(&face, true, face.italic()).filter(|other| other.path != face.path)
                {
                    self.select(other.clone(), font, true);
                } else {
                    self.properties.boldness = Some(20.);
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui, cat: &Language, font: &Path, multiline: bool) {
        use orca_model::{HorizontalAlign as H, VerticalAlign as V};
        if self.collection_count > 1 {
            let mut index = self.properties.collection_number.unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(cat.tr("Collection"));
                ComboBox::from_id_salt("font collection").selected_text(index.to_string()).show_ui(ui, |ui| {
                    ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                        for i in 0..self.collection_count {
                            if crate::controls::row_value(ui, &mut index, i, i.to_string()).clicked() {
                                ui.close();
                            }
                        }
                    });
                });
            });
            self.properties.collection_number = (index != 0).then_some(index);
        }
        let index = self.properties.collection_number.unwrap_or(0);
        if self.spacing.is_none_or(|(cached, _)| cached != index) {
            self.read_font(font);
        }
        let limit = self.spacing.map_or(0, |(_, limit)| limit);
        let props = &mut self.properties;
        ui.label(cat.tr("Alignment"));
        ui.horizontal(|ui| {
            for (a, label) in [(H::Left, "Left"), (H::Center, "Center"), (H::Right, "Right")] {
                ui.selectable_value(&mut props.align.0, a, cat.tr(label));
            }
        });
        ui.horizontal(|ui| {
            for (a, label) in [(V::Top, "Top"), (V::Center, "Center"), (V::Bottom, "Bottom")] {
                ui.selectable_value(&mut props.align.1, a, cat.tr(label));
            }
        });
        for (label, field, enabled) in
            [("Char gap", &mut props.char_gap, true), ("Line gap", &mut props.line_gap, multiline)]
        {
            let mut value = field.unwrap_or(0);
            if ui
                .add_enabled(enabled && limit > 0, Slider::new(&mut value, -limit..=limit).text(cat.tr(label)))
                .changed()
            {
                *field = (value != 0).then_some(value);
            }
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
            Self::Text { .. } | Self::Svg(_) => Some("gizmo_emboss"),
            Self::Ears { .. } => Some("gizmo_brim_ears"),
            Self::Window(g) => Some(g.id),
        }
    }
}
pub(super) enum Operation {
    Face(Vec<orca_edit::Plane>),
    Boolean,
    Assemble {
        planes: [Vec<orca_edit::Plane>; 2],
        selected: [usize; 2],
    },
    Text {
        target: Option<usize>,
        layout: Box<Layout>,
        side: Side,
        surface: bool,
        value: String,
        font: PathBuf,
        size: f32,
        depth: f64,
        negative: bool,
    },
    Window(Box<gizmo::Gizmo>),
    Ears {
        radius: f32,
        detection: f32,
        angle: f32,
        xy: [f64; 2],
    },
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
            Self::Text { target, layout, side, surface, value, font, size, depth, negative } => {
                let bytes = std::fs::read(font).map_err(|e| e.to_string())?;
                let shapes = orca_edit::emboss::layout_text(
                    &bytes,
                    value,
                    *size,
                    &layout.properties,
                    crate::edit_worker::progress,
                )?;
                let paths = shapes.into_iter().flat_map(|g| g.shape).collect::<Vec<_>>();
                if paths.is_empty() {
                    return Err("No printable characters".into());
                }
                let scale =
                    orca_edit::emboss::text_scale_at(&bytes, *size, layout.properties.collection_number.unwrap_or(0))?;
                let has_base = has_emboss_base(obj, *target);
                if !has_base && (*negative || *surface) {
                    return Err("No base mesh".into());
                }
                let original =
                    (!has_base && target.is_some()).then(|| obj.instance_bounding_box(&obj.instances[0], false));
                let previous = target.map(|index| obj.volumes.remove(index));
                let instance = obj.instances[0].transform;
                let frame = if *surface { side.frame() } else { Side::Top.frame() };
                let local = frame.inverse().compose(instance);
                let mut base = obj.raw_mesh();
                base.transform(local, true);
                let (lo, hi) = if base.indices().is_empty() { ([0.; 3], [0.; 3]) } else { base.bounds() };
                let center = previous
                    .as_ref()
                    .map(|v| local.compose(v.transform))
                    .filter(|t| Side::from_frame(*t) == Side::Top)
                    .map_or_else(
                        || std::array::from_fn(|j| (f64::from(lo[j]) + f64::from(hi[j])) * 0.5),
                        |t| t.offset(),
                    );
                let [x, y, _] = center;
                let z = original.as_ref().map_or(f64::from(hi[2]), |b| b.min[2]);
                let mut mesh = if *surface {
                    orca_edit::emboss::surface::cut_surface(&paths, scale, [x, y], &base, crate::edit_worker::progress)?
                        .model(*depth as f32, *negative)?
                } else {
                    let mut t = orca_geometry::Transformation::default();
                    t.set_scaling_factor([scale, scale, 1.]);
                    t.set_offset([x, y, z - if *negative { *depth } else { 0. }]);
                    orca_edit::emboss::polygons_to_model(&paths, t, [0., 0., *depth], crate::edit_worker::progress)?
                };
                let kind = if *negative {
                    orca_model::ModelVolumeType::NegativeVolume
                } else {
                    orca_model::ModelVolumeType::ModelPart
                };
                // Keep the alignment origin stable when the text width changes.
                let anchor = [x, y, z];
                if let Some(bounds) = original {
                    let center = bounds.center();
                    let (lo, hi) = mesh.bounds();
                    mesh.translate([
                        (center[0] as f32) - (lo[0] + hi[0]) * 0.5,
                        (center[1] as f32) - (lo[1] + hi[1]) * 0.5,
                        0.,
                    ]);
                }
                mesh.translate(anchor.map(|v| -(v as f32)));
                let v = obj.add_shared_volume(Arc::new(mesh), kind);
                v.transform.set_offset(anchor);
                v.transform = local.inverse().compose(v.transform);
                v.name.clone_from(value);
                v.text_configuration = Some(layout.config(font, value, *size));
                v.emboss_shape = Some(orca_model::EmbossShape {
                    scale,
                    depth: *depth,
                    use_surface: *surface,
                    final_shape: paths,
                    ..Default::default()
                });
                if let (Some(index), Some(old)) = (*target, previous) {
                    v.id = old.id;
                    v.config = old.config;
                    v.material_id = old.material_id;
                    let replacement = obj.volumes.pop().unwrap();
                    obj.volumes.insert(index, replacement);
                }
            }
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
    fn open_text(&mut self, i: usize) {
        let font = self.root.join("fonts/HarmonyOS_Sans_SC_Regular.ttf");
        let target = self.editor.scene.model.objects.get(i).and_then(|object| {
            let candidates = object.volumes.iter().enumerate().filter(|(_, v)| v.text_configuration.is_some());
            if let Some(focus) = self.editor.scene.focus {
                candidates.clone().find(|(_, v)| v.id == focus).map(|(j, _)| j)
            } else {
                (object.volumes.len() == 1 && object.volumes[0].text_configuration.is_some()).then_some(0)
            }
        });
        self.prepare.operation = Some((
            i,
            self.editor.revision,
            Operation::Text {
                layout: Default::default(),
                side: Side::Top,
                target,
                surface: false,
                value: self.cat.tr("Embossed text").into(),
                font,
                size: 10.,
                depth: 1.,
                negative: false,
            },
        ));
    }
    // Reserve the next object index only in the dialog. Cancel leaves the scene untouched.
    pub(super) fn begin_standalone_emboss(&mut self, text: bool) {
        let i = self.editor.scene.model.objects.len();
        if text {
            self.open_text(i);
        } else {
            self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::default())));
        }
    }
    pub(super) fn begin_operation(&mut self, id: &'static str) {
        self.prepare.ear_drag = None;
        let Some(&i) = self.editor.scene.selected.first() else {
            return;
        };
        if id == "gizmo_emboss" {
            self.open_text(i);
            return;
        }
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
        let Some((i, mut revision, mut op)) = self.prepare.operation.take() else {
            return;
        };
        if revision != self.editor.revision {
            return;
        }
        let standalone = i == self.editor.scene.model.objects.len();
        let mut rename = None;
        if matches!(op, Operation::Text { .. }) {
            self.emboss_fonts.fonts.load(&self.root, ctx);
            if let Some(catalog) = &self.emboss_fonts.fonts.catalog {
                self.emboss_fonts
                    .styles
                    .get_or_insert_with(|| styles::Styles::read(&self.desktop.config.settings, catalog, &self.cat));
            }
        }

        let mut selected = None;
        let mut closed = false;
        let tr = |label| self.cat.tr(label).to_owned();
        let ears = matches!(op, Operation::Ears { .. });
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
                Operation::Text { target, layout, side, surface, value, font, size, depth, negative } => {
                    crate::controls::title(ui, tr("Text"));
                    let objects = &self.editor.scene.model.objects;
                    let mut load_target = layout.metadata.is_none();
                    if let Some(o) = objects.get(i)
                        && o.volumes.iter().any(|v| v.text_configuration.is_some())
                    {
                        let old = *target;
                        ComboBox::from_id_salt("text target")
                            .selected_text(target.map_or_else(|| tr("None"), |j| o.volumes[j].name.clone()))
                            .show_ui(ui, |ui| {
                                crate::controls::row_value(ui, target, None, tr("None"));
                                for (j, v) in
                                    o.volumes.iter().enumerate().filter(|(_, v)| v.text_configuration.is_some())
                                {
                                    crate::controls::row_value(ui, target, Some(j), &v.name);
                                }
                            });
                        load_target |= old != *target;
                        if load_target && let Some(j) = *target {
                            let v = &o.volumes[j];
                            let tc = v.text_configuration.as_ref().unwrap();
                            layout.load(tc);
                            value.clone_from(&tc.text);
                            *side = Side::from_frame(o.instances[0].transform.compose(v.transform));
                            *size = tc.size_in_mm;
                            *depth = v.emboss_shape.as_ref().map_or(1., |e| e.depth);
                            *surface = v.emboss_shape.as_ref().is_some_and(|e| e.use_surface);
                            *negative = !v.is_model_part();
                        }
                    }
                    let has_base = objects.get(i).is_some_and(|o| has_emboss_base(o, *target));
                    let (Some(catalog), Some(saved)) =
                        (&self.emboss_fonts.fonts.catalog, &mut self.emboss_fonts.styles)
                    else {
                        ui.label(tr("Loading"));
                        closed = ui.button(tr("Cancel")).clicked();
                        return;
                    };
                    if load_target && target.is_none() {
                        if let Some(style) = saved.items.get(saved.active) {
                            layout.load(&style.config);
                            *size = style.config.size_in_mm;
                            *depth = style.depth;
                            *surface = style.surface && has_base;
                        } else {
                            let config = layout.config(font, value, *size);
                            layout.load(&config);
                        }
                    }
                    if !layout.resolved {
                        layout.resolve(catalog, font);
                    }
                    ui.add_enabled_ui(!layout.missing, |ui| ui.text_edit_multiline(value));
                    let config = layout.config(font, "", *size);
                    let current = styles::Style::new(config, *depth, *surface);
                    if let Some(action) = layout.styles.show(ui, &self.cat, saved, &current, !layout.missing) {
                        use styles::Action;
                        let mut updated = saved.clone();
                        let mut apply_style = false;
                        let mut renamed = None;
                        match action {
                            Action::Load(j) => {
                                updated.active = j;
                                apply_style = true;
                            }
                            Action::Save(j) => {
                                let mut style = current;
                                style.inherit_transform(&updated.items[j]);
                                updated.items[j] = style;
                                updated.active = j;
                            }
                            Action::Add(name) => {
                                let mut style = current;
                                style.config.name = name;
                                updated.active = updated.items.len();
                                updated.items.push(style);
                            }
                            Action::Rename(j, name) => {
                                let old = std::mem::replace(&mut updated.items[j].config.name, name.clone());
                                renamed = Some((old, name));
                                updated.active = j;
                            }
                            Action::Delete(j) => {
                                updated.items.remove(j);
                                updated.active = j.min(updated.items.len() - 1);
                                apply_style = true;
                            }
                        }
                        match self.desktop.save_with(|cfg| {
                            updated.write(&mut cfg.settings);
                            Ok(())
                        }) {
                            Ok(()) => {
                                *saved = updated;
                                let style = &saved.items[saved.active];
                                if apply_style {
                                    layout.load(&style.config);
                                    layout.resolve(catalog, font);
                                    *size = style.config.size_in_mm;
                                    *depth = style.depth;
                                    *surface = style.surface && has_base;
                                } else if let Some(config) = &mut layout.metadata {
                                    config.name.clone_from(&style.config.name);
                                }
                                rename = renamed;
                            }
                            Err(error) => self.message = error.to_string(),
                        }
                    }
                    layout.font_controls(ui, &self.cat, catalog, font, value);
                    ui.add_enabled_ui(!layout.missing, |ui| {
                        ui.add(Slider::new(size, 1.0..=100.).text(tr("Height")).suffix(" mm"));
                        ui.add(Slider::new(depth, 0.1..=20.).text(tr("Depth")).suffix(" mm"));
                        egui::CollapsingHeader::new(tr("Advanced")).show(ui, |ui| {
                            ui.add_enabled(has_base, Checkbox::new(surface, tr("Use surface")));
                            if *surface {
                                ComboBox::from_id_salt("text surface").selected_text(tr(side.label())).show_ui(
                                    ui,
                                    |ui| {
                                        for s in Side::ALL {
                                            crate::controls::row_value(ui, side, s, tr(s.label()));
                                        }
                                    },
                                );
                            }
                            layout.controls(ui, &self.cat, font, value.contains('\n'));
                        });
                        if has_base {
                            ui.horizontal(|ui| {
                                ui.label(tr("Operation"));
                                crate::controls::radio_value(ui, negative, false, tr("Join"));
                                crate::controls::radio_value(
                                    ui,
                                    negative,
                                    true,
                                    self.cat.context("EmbossOperation", "Cut"),
                                );
                            });
                        }
                    });
                    if ui
                        .add_enabled(
                            !layout.missing
                                && !value.trim().is_empty()
                                && layout.collection_count > 0
                                && (has_base || !*negative && !*surface),
                            Button::new(tr("Apply")),
                        )
                        .clicked()
                    {
                        selected = Some(0);
                    }
                }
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
                Operation::Ears { radius, detection, angle, xy } => {
                    crate::controls::title(ui, tr("Brim ears"));
                    ui.add(Slider::new(radius, 0.1..=100.).text(tr("Radius")).suffix(" mm"));
                    ui.add(Slider::new(detection, 0.0..=100.).text(tr("Detection radius")).suffix(" mm"));
                    ui.add(Slider::new(angle, 0.0..=180.).text(tr("Max angle")).suffix("°"));
                    ui.horizontal(|ui| {
                        for (v, label) in xy.iter_mut().zip(["X ", "Y "]) {
                            ui.add(DragValue::new(v).speed(0.1).prefix(label).suffix(" mm"));
                        }
                        if ui.button(tr("Add point")).clicked() {
                            selected = Some(2);
                        }
                    });
                    let obj = &self.editor.scene.model.objects[i];
                    ScrollArea::vertical().max_height(140.).show(ui, |ui| {
                        for (j, p) in obj.brim_points.iter().enumerate() {
                            let [x, y, _] = obj.instances[0].transform.transform_point_f32(p.pos);
                            if ui.button(format!("{} ({x:.2}, {y:.2})", tr("Remove"))).clicked() {
                                selected = Some(j + 3);
                            }
                        }
                    });
                    if ui.button(tr("Auto-generate")).clicked() {
                        selected = Some(1);
                    }
                    if ui.button(format!("{} {}", tr("Remove"), tr("All"))).clicked() {
                        selected = Some(0);
                    }
                }
            }
            closed = ui.button(tr(if ears { "Done" } else { "Cancel" })).clicked();
        };
        let dismiss = if ears {
            Window::new(tr("Brim ears")).default_pos(pos2(8., 110.)).show(ctx, controls);
            ctx.input(|i| i.key_pressed(Key::Escape))
        } else {
            Modal::new(Id::new("object tool")).show(ctx, controls).should_close()
        };
        if let Some((old, new)) = rename
            && old != new
            && self
                .editor
                .scene
                .model
                .objects
                .iter()
                .flat_map(|object| &object.volumes)
                .any(|part| part.text_configuration.as_ref().is_some_and(|config| config.name == old))
        {
            if let Err(error) = self.editor.edit(|scene| {
                for part in scene.model.objects.iter_mut().flat_map(|object| &mut object.volumes) {
                    if let Some(config) = &mut part.text_configuration
                        && config.name == old
                    {
                        config.name.clone_from(&new);
                    }
                }
                Ok(())
            }) {
                self.message = error;
            }
            revision = self.editor.revision;
        }
        if let Some(choice) = selected {
            if standalone {
                let position = emboss_position(&self.editor.scene, &self.camera);
                self.run_edit(ctx, move |s| op.create_object(s, position));
            } else if matches!(op, Operation::Text { .. } | Operation::Svg(_) | Operation::Boolean)
                || (ears && choice == 1)
            {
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
    fn surface_text_edit_and_reopen() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let obj = &mut e.scene.model.objects[0];
        obj.volumes[0].mesh = Arc::new(orca_mesh::its_make_sphere(15., 0.1));
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), fonts.font_data[&fonts.families[&FontFamily::Monospace][0]].font.as_ref()).unwrap();
        let op = |target, value: &str| Operation::Text {
            layout: Box::new(Layout {
                properties: orca_model::FontProperties {
                    char_gap: Some(31),
                    line_gap: Some(-81),
                    align: (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top),
                    ..Default::default()
                },
                ..Default::default()
            }),
            side: Side::Top,
            target,
            surface: true,
            font: file.path().into(),
            value: value.into(),
            size: 4.,
            depth: 1.,
            negative: false,
        };
        e.edit(|s| op(None, "Hi").apply(s, 0, 0))?;
        let id = e.scene.model.objects[0].volumes[1].id;
        e.edit(|s| op(Some(1), "Hi\nII").apply(s, 0, 0))?;
        let obj = &e.scene.model.objects[0];
        assert_eq!(obj.volumes.len(), 2);
        let v = &obj.volumes[1];
        assert_eq!(v.id, id);
        let (lo, hi) = v.mesh.bounds();
        assert!(hi[2] - lo[2] > 1.05);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text.3mf");
        job::save_new(&path, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&path)?;
        let v = &copy.scene.model.objects[0].volumes[1];
        assert_eq!(v.text_configuration.as_ref().unwrap().text, "Hi\nII");
        let props = &v.text_configuration.as_ref().unwrap().properties;
        assert_eq!(props.char_gap, Some(31));
        assert_eq!(props.line_gap, Some(-81));
        assert_eq!(props.align, (orca_model::HorizontalAlign::Right, orca_model::VerticalAlign::Top));
        assert!(v.emboss_shape.as_ref().unwrap().use_surface);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[1].text_configuration.as_ref().unwrap().text, "Hi");
        Ok(())
    }
    #[test]
    fn surface_sides_round_trip() -> Result<(), String> {
        let dir = tempfile::tempdir().unwrap();
        let font = dir.path().join("Hack.ttf");
        std::fs::write(&font, FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
        for side in Side::ALL {
            for negative in [false, true] {
                let mut e = Editor::default();
                e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
                let o = &e.scene.model.objects[0];
                let mut base = o.raw_mesh();
                base.transform(side.frame().inverse().compose(o.instances[0].transform), true);
                let z = base.bounds().1[2];
                let op = Operation::Text {
                    layout: Default::default(),
                    target: None,
                    side,
                    surface: true,
                    font: font.clone(),
                    value: "O".into(),
                    size: 5.,
                    depth: 1.,
                    negative,
                };
                e.edit(|s| op.apply(s, 0, 0))?;
                let path = dir.path().join(format!("{side:?}-{negative}.3mf"));
                job::save_new(&path, &e.scene.project()?)?;
                let mut copy = Editor::default();
                copy.load(&path)?;
                let o = &copy.scene.model.objects[0];
                let v = &o.volumes[1];
                let world = o.instances[0].transform.compose(v.transform);
                assert_eq!(Side::from_frame(world), side);
                let mut mesh = (*v.mesh).clone();
                mesh.transform(side.frame().inverse().compose(world), true);
                let (lo, hi) = mesh.bounds();
                let (back, front) = if negative { (-1., 0.015) } else { (-0.015, 1.) };
                assert!(
                    (lo[2] - z - back).abs() < 1e-4 && (hi[2] - z - front).abs() < 1e-4,
                    "{side:?} {negative} {lo:?} {hi:?} {z}"
                );
                let mut edges = std::collections::HashSet::new();
                for &[a, b, c] in mesh.indices() {
                    for (i, j) in [(a, b), (b, c), (c, a)] {
                        assert!(edges.remove(&(j, i)) || edges.insert((i, j)));
                    }
                }
                assert!(edges.is_empty());
                e.command("undo")?;
                assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
            }
        }
        Ok(())
    }
    #[test]
    fn raised_text_on_cube() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let fonts = FontDefinitions::default();
        let file = tempfile::NamedTempFile::new().unwrap();
        let font = &fonts.font_data[&fonts.families[&FontFamily::Monospace][0]];
        std::fs::write(file.path(), font.font.as_ref()).unwrap();
        let op = Operation::Text {
            layout: Default::default(),
            side: Side::Top,
            target: None,
            surface: false,
            font: file.path().into(),
            value: "Hi".into(),
            size: 5.,
            depth: 1.,
            negative: false,
        };
        let before = e.scene.model.bounding_box_exact();
        e.edit(|s| op.apply(s, 0, 0))?;
        assert_eq!(e.scene.model.objects[0].volumes.len(), 2);
        assert!((e.scene.model.bounding_box_exact().max[2] - before.max[2] - 1.).abs() < 1e-4);
        e.command("undo")?;
        assert_eq!(e.scene.model.bounding_box_exact(), before);
        Ok(())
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
        let font = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(font.path(), FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
        for op in [
            Operation::Svg(Box::new(Svg { file: file.path().into(), ..Default::default() })),
            Operation::Text {
                layout: Default::default(),
                side: Side::Top,
                target: None,
                surface: false,
                font: font.path().into(),
                value: "AB".into(),
                size: 5.,
                depth: 1.,
                negative: false,
            },
        ] {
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
            match op {
                Operation::Text { font, .. } => {
                    assert_eq!(v.text_configuration.as_ref().unwrap().text, "AB");
                    let edit = |surface, negative| Operation::Text {
                        layout: Default::default(),
                        font: font.clone(),
                        value: "A".into(),
                        size: 5.,
                        depth: 2.,
                        target: Some(0),
                        side: Side::Top,
                        surface,
                        negative,
                    };
                    for invalid in [edit(false, true), edit(true, false)] {
                        assert_eq!(reopened.edit(|s| invalid.apply(s, 0, 0)).unwrap_err(), "No base mesh");
                    }
                    reopened.edit(|s| edit(false, false).apply(s, 0, 0))?;
                    let bounds = reopened.scene.model.objects[0].bounding_box_exact();
                    assert_eq!(bounds.min[2], 0.);
                    assert_eq!(bounds.max[2], 2.);
                }
                Operation::Svg(mut svg) => {
                    assert!(shape.svg_file.as_ref().unwrap().file_data.is_some());
                    svg.target = Some(0);
                    svg.depth = 2.;
                    let edit = Operation::Svg(svg);
                    reopened.edit(|s| edit.apply(s, 0, 0))?;
                    let bounds = reopened.scene.model.objects[0].bounding_box_exact();
                    assert_eq!(bounds.min[2], 0.);
                    assert_eq!(bounds.max[2], 2.);
                }
                _ => unreachable!(),
            }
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
    fn text_from_font_creates_engraving() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let font = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(font.path(), FontDefinitions::default().font_data["Hack"].font.as_ref()).unwrap();
        let op = Operation::Text {
            layout: Default::default(),
            side: Side::Top,
            target: None,
            surface: false,
            font: font.path().into(),
            value: "A".into(),
            size: 5.,
            depth: 1.,
            negative: true,
        };
        let top = e.scene.model.objects[0].raw_mesh_bounding_box().max[2];
        e.edit(|s| op.apply(s, 0, 0))?;
        let v = &e.scene.model.objects[0].volumes[1];
        assert_eq!(v.kind, orca_model::ModelVolumeType::NegativeVolume);
        assert!(!v.mesh.indices().is_empty());
        assert!((v.transform.offset()[2] + f64::from(v.mesh.bounds().0[2]) - (top - 1.)).abs() < 0.0001);
        Ok(())
    }
}
