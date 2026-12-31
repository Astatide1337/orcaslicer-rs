//! GUI_Preview.cpp, Plater.cpp: one active plate and a read-only standalone viewer.
mod belt;
pub mod plates;
mod shells;
use super::*;
use glam::Mat4;
use orca_gcode_viewer::{
    Kind, Preview, View, render as gpu,
    widget::{self, Controls},
};

/// `GCodeViewer::m_settings_ids`: the presets that a file was sliced with.
fn preset_names(c: &orca_config::DynamicConfig, data: &Preview) -> Vec<(String, String)> {
    let name = |key| c.string(key).unwrap_or_default().to_owned();
    let mut names =
        vec![("Printer".into(), name("printer_settings_id")), ("Print settings".into(), name("print_settings_id"))];
    let filaments = c.strings("filament_settings_id").unwrap_or_default();
    names.extend(data.usage.keys().filter_map(|&i| Some(("Filament".into(), filaments.get(i)?.clone()))));
    names.retain(|(_, name)| !name.is_empty());
    names
}
#[derive(Default)]
pub(super) struct Tab {
    pub active: bool,
    dim: Option<f32>,
    preference: String,
    last: Option<View>,
    applied: Option<String>,
    data: Preview,
    pub controls: Controls,
    source: Option<PathBuf>,
    plates: Vec<usize>,
    cards: std::collections::BTreeMap<usize, plates::Card>,
    /// The revision that the cards show.
    listed: u64,
    /// The item for all plates is chosen.
    pub(super) all: bool,
    pub(crate) plate: usize,
    revision: Option<u64>,
    failed_plate: Option<(u64, usize)>,
    /// The state and plate where only a command at a layer was added, so that the old toolpaths stay.
    pub(crate) stale: Option<(u64, usize)>,
    /// The state and plate shown without toolpaths.
    blank: Option<(u64, usize)>,
    /// Objects behind the toolpaths, until they are on the graphics card.
    shells: Option<Vec<gpu::Shell>>,
    ghosts: Option<gpu::Shells>,
    target: Option<Target>,
    geometry: Option<Geometry>,
    bed: Option<Arc<render::View>>,
    shown: render::Shown,
    standalone: Option<scene::Scene>,
    belt: belt::Belt,
    pub fit: bool,
}
struct Target {
    size: [u32; 2],
    view: wgpu::TextureView,
    id: TextureId,
    renderer: gpu::Renderer,
    surface: gpu::Surface,
    painted: Option<(Mat4, [f32; 4], f32)>,
}
impl Target {
    fn new(rs: &RenderState, size: [u32; 2]) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let view = rs
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Preview"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let id = rs.renderer.write().register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear);
        let renderer = gpu::Renderer::overlay(&rs.device, format);
        let surface = renderer.surface(&rs.device, size);
        Self { size, view, id, renderer, surface, painted: None }
    }
}

struct Geometry {
    frame: Arc<orca_gcode_viewer::Frame>,
    dim: Option<f32>,
    marker: bool,
    buffer: Option<gpu::Geometry>,
}

/// A temporary file beside the file it will replace.
struct Staged {
    target: PathBuf,
    file: tempfile::NamedTempFile,
    old: Option<std::fs::Permissions>,
}
impl Staged {
    fn new(path: &Path) -> std::io::Result<Self> {
        // Write through a link, as overwriting in place would.
        let target = match std::fs::symlink_metadata(path) {
            Ok(_) => {
                let target = std::fs::canonicalize(path)?;
                if !target.is_file() {
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "Expected a regular file"));
                }
                target
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => path.to_owned(),
            Err(e) => return Err(e),
        };
        // Opening without truncation refuses directories and read-only files before anything changes.
        let old = match std::fs::OpenOptions::new().write(true).open(&target) {
            Ok(file) => Some(file.metadata()?.permissions()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = tempfile::Builder::new();
        // A new export gets the usual umask permissions, not a private temporary file's.
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
        let file = builder.tempfile_in(folder(&target))?;
        if let Some(permissions) = &old {
            file.as_file().set_permissions(permissions.clone())?;
        }
        Ok(Self { target, file, old })
    }
    /// A copy of the file about to be replaced, to put back if its partner fails.
    fn backup(&self) -> std::io::Result<Option<tempfile::NamedTempFile>> {
        let Some(permissions) = &self.old else { return Ok(None) };
        let mut copy = tempfile::NamedTempFile::new_in(folder(&self.target))?;
        std::io::copy(&mut std::fs::File::open(&self.target)?, &mut copy)?;
        copy.as_file().set_permissions(permissions.clone())?;
        copy.as_file().sync_all()?;
        Ok(Some(copy))
    }
}
fn folder(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub const VIEW_NAMES: &[(View, &str)] = &[
    (View::Summary, "summary"),
    (View::FeatureType, "feature_type"),
    (View::ColorPrint, "color_print"),
    (View::Speed, "speed"),
    (View::ActualSpeed, "actual_speed"),
    (View::Acceleration, "acceleration"),
    (View::Jerk, "jerk"),
    (View::Height, "height"),
    (View::Width, "width"),
    (View::VolumetricFlowRate, "volumetric_flow_rate"),
    (View::ActualVolumetricFlowRate, "actual_volumetric_flow_rate"),
    (View::LayerTimeLinear, "layer_time_linear"),
    (View::LayerTimeLogarithmic, "layer_time_logarithmic"),
    (View::FanSpeed, "fan_speed"),
    (View::Temperature, "temperature"),
    (View::PressureAdvance, "pressure_advance"),
];
fn view_for(name: &str) -> Option<View> {
    VIEW_NAMES.iter().find(|v| v.1 == name).map(|v| v.0)
}
impl Tab {
    pub fn last_layer(&self) -> Option<usize> {
        self.data.layers.len().checked_sub(1).filter(|&last| last > 0)
    }
    pub fn counts(&self) -> (usize, usize) {
        (self.data.vertices.len(), self.data.layers.len())
    }
    pub fn layers(&self) -> [usize; 2] {
        self.controls.settings.layers
    }
    pub fn set_layers(&mut self, layers: [usize; 2]) {
        self.controls.settings.layers = layers;
        self.controls.settings.moves = [0, usize::MAX];
    }
    /// Draws the cards again, for a result that came in.
    pub fn relist(&mut self) {
        self.listed = u64::MAX;
        self.blank = None;
    }
    pub fn enter(&mut self) {
        // `reset_select_plate_toolbar_selection`
        if !self.active {
            self.all = false;
        }
        self.active = true;
    }
    pub fn invalidate_slice(&mut self) {
        self.revision = None;
        self.failed_plate = None;
    }
    pub fn current_for(&self, editor: &Editor) -> bool {
        self.source.is_some() || (self.revision == Some(editor.revision) && self.plate == editor.scene.current + 1)
    }
    pub fn has_toolpaths(&self) -> bool {
        self.data.vertices.iter().any(|v| v.kind == Kind::Extrude)
    }
    /// The visible toolpaths, and their colours in a file beside it.
    /// Both are staged first, so an error leaves an existing pair as it was.
    pub fn export_obj(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        let materials = path.with_extension("mtl");
        let name = materials.file_name().unwrap_or_default().to_string_lossy();
        let text = |e: std::io::Error| e.to_string();
        let mut obj = Staged::new(path).map_err(text)?;
        let mut mtl = Staged::new(&materials).map_err(text)?;
        if obj.target == mtl.target {
            return Err("OBJ and MTL paths must be different".into());
        }
        let colors = self
            .data
            .write_obj(&self.controls.settings, &name, std::io::BufWriter::new(obj.file.as_file_mut()))
            .map_err(text)?;
        mtl.file.write_all(colors.as_bytes()).map_err(text)?;
        obj.file.as_file().sync_all().map_err(text)?;
        mtl.file.as_file().sync_all().map_err(text)?;
        let backup = mtl.backup().map_err(text)?;
        let target = mtl.target.clone();
        mtl.file.persist(&target).map_err(|e| e.to_string())?;
        if let Err(e) = obj.file.persist(&obj.target) {
            let restored = match backup {
                Some(old) => old.persist(&target).map(drop).map_err(|e| {
                    let kept = e.file.keep().map(|(_, kept)| format!(", old colours kept in {}", kept.display()));
                    format!("{}{}", e.error, kept.unwrap_or_default())
                }),
                None => std::fs::remove_file(&target).map_err(text),
            };
            return Err(match restored {
                Ok(()) => e.error.to_string(),
                Err(restore) => format!("{}; restoring {}: {restore}", e.error, target.display()),
            });
        }
        Ok(())
    }
    pub fn jump(&mut self, layer: usize) {
        if layer < self.data.layers.len() {
            self.active = true;
            self.all = false;
            self.controls.settings.layers = [if self.controls.one_layer { layer } else { 0 }, layer];
            self.controls.settings.moves = [0, usize::MAX];
        }
    }

    pub fn apply_preferences(&mut self, d: &desktop::Desktop) {
        self.dim = d
            .flag("preview_dim_previous_layers")
            .then(|| d.number("preview_dim_previous_layers_brightness", 40).min(100) as f32 * 0.01);
        self.controls.settings.translucent = d.flag("preview_translucent_filaments");
        let settings = &d.config.settings["app"];
        self.preference = settings["preview_default_view_type"].as_str().unwrap_or("auto").to_owned();
        self.last = view_for(d.text("preview_last_view_type"));
        self.controls.collapsed = d.flag("preview_collapsed");
        self.controls.inches = d.flag("use_inches");
        self.controls.show_text = d.shown("show_gcode_window");
        if let Ok(opts) = serde_json::from_str(d.text("preview_options")) {
            self.controls.settings.options = opts;
        }
        self.applied = None;
    }
    fn save(&self, d: &mut desktop::Desktop) {
        let prefs = &mut d.config.settings["app"];
        if let Some((_, name)) = self.last.and_then(|v| VIEW_NAMES.iter().find(|p| p.0 == v)) {
            prefs["preview_last_view_type"] = (*name).into();
        }
        prefs["preview_translucent_filaments"] = self.controls.settings.translucent.into();
        prefs["preview_collapsed"] = self.controls.collapsed.into();
        prefs["show_gcode_window"] = self.controls.show_text.into();
        prefs["preview_options"] = serde_json::json!(self.controls.settings.options).to_string().into();
        d.dirty = true;
    }
    fn defaults(&mut self, multi: bool) {
        let mut key = self.preference.clone();
        let view = if key == "last" {
            self.last.unwrap_or(View::FeatureType)
        } else if let Some(v) = view_for(&key) {
            v
        } else {
            key = if multi { "auto_multi_material" } else { "auto_single_material" }.into();
            if multi { View::ColorPrint } else { View::FeatureType }
        };
        if self.applied.as_ref() != Some(&key) {
            self.controls.settings.view = view;
            self.applied = Some(key);
        }
    }

    pub fn leave_file(&mut self) {
        self.active = false;
        self.source = None;
    }
    pub fn external_name(&self) -> Option<String> {
        self.external_path()?.file_name().map(|name| name.to_string_lossy().into_owned())
    }
    pub fn external_path(&self) -> Option<&Path> {
        self.source.as_deref()
    }
    pub fn belt(&self) -> bool {
        self.data.belt_tilt > 0.
    }
    pub fn external(&self) -> bool {
        self.active && self.source.is_some()
    }
    fn load(&mut self, path: &Path, plate: usize, editor: Option<&Editor>) -> Result<(), String> {
        self.show(Preview::open(path, plate).map_err(|e| e.to_string())?, plate, editor)
    }
    fn show(&mut self, mut data: Preview, plate: usize, editor: Option<&Editor>) -> Result<(), String> {
        if data.layers.is_empty() {
            return Err("No moves".into());
        }
        let mut shells = Vec::new();
        // A file that was opened on its own has no layers to add something to.
        let mut plate_info = widget::Plate { sequential: true, ..Default::default() };
        if let Some(e) = editor {
            let scene = &e.scene;
            plate_info = layer_commands(scene);
            data.set_commands(&scene.model.plates_custom_gcodes.get(&(plate - 1)).cloned().unwrap_or_default());
            shells = shells::build(scene, plate - 1);
        }
        let standalone = editor.is_none().then(|| {
            let mut scene = scene::Scene::default();
            let mut ctx = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::EnableSilent);
            if data.lines.iter().any(|l| l.starts_with("; CONFIG_BLOCK_START"))
                && scene.config.load_gcode(data.lines.join("\n").as_bytes(), &mut ctx).is_ok()
            {
                let _ = scene.refresh_bed();
            }
            scene
        });
        let scene = editor.map(|e| &e.scene).or(standalone.as_ref()).unwrap();
        if let Some(colors) = scene.config.strings("filament_colour").filter(|v| !v.is_empty()) {
            data.set_filaments(colors);
        }
        self.belt = belt::Belt::new(&data, scene, &shells)?;
        self.belt.select(&mut data, !self.controls.raw_belt);
        self.bed = None;
        self.shells = Some(shells);
        self.blank = None;
        self.standalone = standalone;
        self.controls.ids = self.standalone.as_ref().map(|scene| preset_names(&scene.config, &data));
        self.controls.plate = plate_info;
        let mut tools = data.vertices.iter().filter(|v| v.kind == Kind::Extrude).map(|v| v.tool);
        let first = tools.next();
        let multi = tools.any(|t| Some(t) != first);
        self.defaults(multi);
        if self.plate != plate || !self.active || self.source.is_some() || editor.is_none() {
            self.controls.settings.layers = [0, usize::MAX];
            self.fit = editor.is_none();
        }
        self.controls.settings.moves = [0, usize::MAX];
        self.controls.settings.top_layer_only = true;
        self.revision = editor.map(|e| e.revision);
        self.failed_plate = None;
        self.controls.invalidate();
        self.geometry = None;
        self.data = data;
        self.plate = plate;
        self.active = true;
        Ok(())
    }
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let plates = orca_gcode_viewer::plate_numbers(path).map_err(|e| e.to_string())?;
        self.load(path, *plates.first().ok_or("No G-code found")?, None)?;
        self.cards.clear();
        self.all = false;
        self.cards.insert(self.plate, plates::Card::from_preview(&self.data));
        for &id in plates.iter().skip(1) {
            if let Ok(data) = Preview::open(path, id) {
                self.cards.insert(id, plates::Card::from_preview(&data));
            }
        }
        self.plates = plates;
        self.source = Some(path.to_owned());
        Ok(())
    }
    pub fn sliced(&mut self, out: &job::Output, editor: &Editor) -> Result<(), String> {
        self.failed_plate = Some((editor.revision, editor.scene.current));
        let plate = editor.scene.current + 1;
        self.show(out.preview(plate)?, plate, Some(editor))?;
        self.source = None;
        self.list_plates(Some(out), editor)
    }
    /// `Preview::load_print_as_fff` before there are toolpaths: the bed with the objects.
    fn show_unsliced(&mut self, out: Option<&job::Output>, editor: &Editor) -> Result<(), String> {
        let plate = editor.scene.current + 1;
        self.plate = plate;
        self.revision = None;
        self.source = None;
        self.data = Preview::default();
        self.belt = Default::default();
        self.standalone = None;
        self.bed = None;
        self.geometry = None;
        self.controls.invalidate();
        self.controls.ids = None;
        self.shells = Some(shells::build(&editor.scene, plate - 1));
        self.blank = Some((editor.revision, editor.scene.current));
        self.list_plates(out, editor)
    }
    /// The toolpaths shown stay valid after an edit if their plate kept its result.
    pub fn keep(&mut self, out: &job::Output, old: u64, new: u64) {
        if self.revision == Some(old) && self.plate > 0 && out.contains(self.plate - 1) {
            self.revision = Some(new);
        }
    }
    fn list_plates(&mut self, out: Option<&job::Output>, editor: &Editor) -> Result<(), String> {
        self.listed = editor.revision;
        self.plates = (1..=editor.scene.plates.plates.len()).collect();
        self.cards.clear();
        for &id in &self.plates {
            let card = match out.filter(|out| out.contains(id - 1)) {
                Some(_) if id == self.plate && self.current_for(editor) => plates::Card::from_preview(&self.data),
                Some(out) => out.card(id)?,
                _ => plates::Card::default(),
            };
            self.cards.insert(id, card.with_model(&editor.scene, id));
        }
        Ok(())
    }
    fn paint(
        &mut self,
        ui: &mut Ui,
        rs: &RenderState,
        scene: &scene::Scene,
        camera: &camera::Camera,
        (cat, section, statistics): (&orca_i18n::Language, Option<section::Section>, bool),
    ) {
        let rect = ui.max_rect();
        let scene = self.standalone.as_ref().unwrap_or(scene);
        let size = V2::new(rect.width(), rect.height()).max(V2::ONE);
        let m = camera.matrix(size);
        ui.painter().rect_filled(rect, 0., look::Look::of(ui).canvas);
        // The statistics of all plates hide the bed and the toolpaths.
        if statistics {
            return;
        }
        let bed = self.bed.get_or_insert_with(|| {
            Arc::new(render::View::build(
                rs,
                scene,
                self.revision.unwrap_or_default(),
                true,
                false,
                None,
                self.shown.axes,
            ))
        });
        bed.paint(rs, ui.painter(), rect, m, render::Extra { shown: self.shown, ..Default::default() });
        crate::canvas_controls::preview_number(ui, scene, m, rect);
        let origin = Vec3::from_array(scene.plates.plates[scene.current].origin.map(|x| x as f32));
        let slot = ui.painter().add(Shape::Noop);
        let frame = if self.data.layers.is_empty() {
            self.geometry.as_ref().map(|g| g.frame.clone()).unwrap_or_default()
        } else {
            self.controls.show_cached(ui, &mut self.data, &|s| cat.tr(s).to_owned())
        };
        if self.belt.select(&mut self.data, !self.controls.raw_belt) {
            self.controls.invalidate();
            self.geometry = None;
            ui.ctx().request_repaint();
        }
        let eye = camera.target + camera.rotation().transpose().transform_vector3(Vec3::Z * 1000.) - origin;
        let view = camera.rotation() * Mat4::from_translation(-eye);
        // The viewer's shader expects OpenGL depth, Prepare uses WebGPU depth.
        let gl = Mat4::from_translation(-Vec3::Z) * Mat4::from_scale(Vec3::new(1., 1., 2.));
        let projection = gl * m * Mat4::from_translation(origin) * view.inverse();
        let cam =
            gpu::Camera { eye: eye.to_array(), view: view.to_cols_array(), projection: projection.to_cols_array() };
        let size = (size * ui.pixels_per_point()).as_uvec2().to_array();
        if self.target.as_ref().is_some_and(|t| t.size != size) {
            rs.renderer.write().free_texture(&self.target.take().unwrap().id);
        }
        self.target.get_or_insert_with(|| Target::new(rs, size));
        let marker = self.controls.show_marker;
        let ghosts = self.shells.take().map(|list| self.ghosts = gpu::Shells::new(&rs.device, &list)).is_some();
        let changed = self
            .geometry
            .as_ref()
            .is_none_or(|g| !Arc::ptr_eq(&g.frame, &frame) || g.dim != self.dim || g.marker != marker);
        if changed {
            let dimmed = self.dimmed_frame(&frame);
            let buffer = gpu::Renderer::geometry(
                &rs.device,
                &gpu::Scene {
                    preview: &self.data,
                    frame: dimmed.as_ref().unwrap_or(&frame),
                    camera: &cam,
                    show_marker: marker,
                    marker_orientation: self.belt.marker_orientation(),
                },
            );
            self.geometry = Some(Geometry { frame, dim: self.dim, marker, buffer });
        }
        let target = self.target.as_mut().unwrap();
        let clip = section.map_or([0.; 4], |s| s.normal.extend(s.distance - s.normal.dot(origin)).to_array());
        let alpha = if self.data.layers.is_empty() { 0.5 } else { 0.2 };
        if changed || ghosts || target.painted != Some((m, clip, alpha)) {
            let mut encoder = rs.device.create_command_encoder(&Default::default());
            target.renderer.draw_prepared(
                &rs.device,
                &mut encoder,
                &target.view,
                &target.surface,
                (self.geometry.as_ref().and_then(|g| g.buffer.as_ref()), self.ghosts.as_ref().map(|g| (g, alpha))),
                (&cam, clip),
            );
            rs.queue.submit([encoder.finish()]);
            target.painted = Some((m, clip, alpha));
        }
        ui.painter()
            .set(slot, Shape::image(target.id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE));
    }
    fn dimmed_frame(&self, frame: &orca_gcode_viewer::Frame) -> Option<orca_gcode_viewer::Frame> {
        let brightness = self.dim.filter(|_| self.controls.settings.top_layer_only && !self.data.layers.is_empty())?;
        let [lo, hi] = self.controls.settings.layers;
        let last = self.data.layers.len() - 1;
        let hi = hi.min(last);
        let top = hi < last || frame.full[1] != frame.visible[1];
        if lo == 0 && !top {
            return None;
        }
        let mut frame = frame.clone();
        frame.grey_below = 0;
        for (i, (color, vertex)) in frame.colors.iter_mut().zip(&self.data.vertices).enumerate() {
            let layer = vertex.layer_id as usize;
            if (lo > 0 && lo == layer) || (top && hi == layer) || (self.data.spiral && i == frame.enabled[0]) {
                continue;
            }
            for v in &mut color[..3] {
                *v = (*v as f32 * brightness).round() as u8;
            }
        }
        Some(frame)
    }
}

/// `Preview::update_layers_slider_mode`
fn layer_commands(scene: &scene::Scene) -> widget::Plate {
    let config = &scene.config;
    let text = |key| config.string(key).unwrap_or_default().to_owned();
    let filaments = config.strings("filament_colour").unwrap_or_default().to_vec();
    let objects = scene.objects_on_plate();
    let objects = objects.iter().filter_map(|&i| scene.model.objects.get(i));
    let used: std::collections::BTreeSet<_> =
        objects.flat_map(|o| o.volumes.iter().flat_map(|v| v.get_extruders(&o.config))).collect();
    let several = filaments.len() > 1;
    widget::Plate {
        codes: ["machine_pause_gcode", "template_custom_gcode"].map(text),
        only: used.first().filter(|_| several).map(|&n| n as u32),
        can_change: (!several || used.len() < 2) && config.bool("spiral_mode") != Some(true),
        sequential: config.get("print_sequence").and_then(|v| v.serialize().ok()).as_deref() == Some("by object"),
        filaments,
    }
}
impl App {
    /// The plates as the strip shows them.
    pub(super) fn plate_items(&self) -> Vec<plates::Item> {
        let tab = &self.preview;
        let revision = self.editor.revision;
        let job = self.job.as_ref().filter(|job| job.revision.0 == revision);
        let output = self.output.as_ref().filter(|(rev, _)| rev.0 == revision).map(|(_, out)| out);
        tab.plates
            .iter()
            .map(|&id| {
                let plate = self.editor.scene.plates.plates.get(id - 1).filter(|_| tab.source.is_none());
                let Some(plate) = plate else {
                    return plates::Item { id, empty: false, state: plates::State::Sliced };
                };
                let empty = plate.instances().next().is_none();
                let refused = self.notices.refused(revision, id - 1) || self.notices.mixed_broken(revision, id - 1);
                let ready = job
                    .and_then(|job| job.checked.get(&id).copied())
                    .or_else(|| output.filter(|out| out.contains(id - 1)).map(|out| out.ready(id - 1)));
                let fits =
                    !refused && ready != Some(false) && plate.instances().all(|k| plate.contain_instance_totally(k));
                let percent = job.and_then(|job| {
                    let (number, percent, _) = job.progress.as_ref()?;
                    (*number == id).then_some(*percent)
                });
                let valid = ready.is_some();
                plates::Item { id, empty, state: plates::State::of(empty, fits, valid, percent) }
            })
            .collect()
    }
    fn click_plate(&mut self, click: plates::Click, items: &[plates::Item], ctx: &Context) {
        match click {
            plates::Click::All => {
                self.preview.all = true;
                if plates::All::new(items).is_some_and(|all| all.state != plates::State::Sliced) {
                    self.action("slice_all", ctx);
                }
            }
            plates::Click::Plate(id) => {
                let Some(&item) = items.iter().find(|item| item.id == id) else { return };
                let failed = item.state == plates::State::Failed && !item.empty;
                // While a job runs only a failed plate answers, to be reviewed.
                if self.job.is_some() && !failed {
                    return;
                }
                let tab = &mut self.preview;
                if let Some(path) = tab.source.clone() {
                    tab.all = false;
                    if id != tab.plate
                        && let Err(e) = tab.load(&path, id, None)
                    {
                        self.message = e;
                    }
                    return;
                }
                if failed {
                    self.preview.all = false;
                    self.open_tab("Prepare", ctx);
                    self.editor.scene.current = id - 1;
                    self.fit = Some(camera::Fit::Bed);
                    return;
                }
                tab.all = false;
                self.editor.scene.current = id - 1;
                self.camera.look_at_plate(&self.editor.scene, &mut self.desktop);
                if tab.current_for(&self.editor) {
                    return;
                }
                if let Some((_, out)) =
                    self.output.as_ref().filter(|(rev, out)| rev.0 == self.editor.revision && out.contains(id - 1))
                {
                    if let Err(e) = tab.sliced(out, &self.editor) {
                        self.message = e;
                    }
                } else if self.enabled("slice_plate") {
                    self.action("slice_plate", ctx);
                }
            }
        }
    }
    pub fn show_preview(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        let state = if self.preview.controls.one_layer { "on" } else { "off" };
        let mode = if self.dark { "_dark" } else { "" };
        self.preview.controls.tick_icons = ["im_gcode_pause", "im_gcode_custom", "im_slider_delete"]
            .map(|name| self.icon(name).map(|icon| icon.fit_to_exact_size(Vec2::splat(14.))));
        self.preview.controls.lock_icon =
            self.icon(&format!("one_layer_{state}{mode}")).map(|icon| icon.fit_to_exact_size(Vec2::splat(33.6)));
        self.preview.controls.icons = ["im_fold", "im_unfold", "im_code", "im_visible", "im_hidden"]
            .map(|name| self.icon(name).map(|icon| icon.fit_to_exact_size(Vec2::splat(16.))));
        let all_icons =
            ["stats", "idle", "slicing", "failed"].map(|state| self.icon(&format!("im_all_plates_{state}{mode}")));
        let shown = self.shown_parts();
        let section = (!self.preview.external()).then(|| self.view_section()).flatten();
        let tab = &mut self.preview;
        if tab.shown != shown {
            tab.shown = shown;
            tab.bed = None;
        }
        // The sidebar and object tree can select a plate without using the preview cards.
        // Don't reopen a failed file on every repaint.
        let key = (self.editor.revision, self.editor.scene.current);
        if self.job.is_none() && tab.source.is_none() && tab.plate != 0 && tab.plate != key.1 + 1 {
            tab.all = false;
        }
        if tab.failed_plate != Some(key) {
            tab.failed_plate = None;
            if !tab.current_for(&self.editor)
                && let Some((_, out)) = self.output.as_ref().filter(|(rev, out)| rev.0 == key.0 && out.contains(key.1))
                && let Err(e) = tab.sliced(out, &self.editor)
            {
                self.message = e;
            }
        }
        if tab.source.is_none()
            && tab.listed != self.editor.revision
            && tab.current_for(&self.editor)
            && let Some((_, out)) = &self.output
            && let Err(e) = tab.list_plates(Some(out), &self.editor)
        {
            self.message = e;
        }
        // What is kept belongs to one plate. Another one may be shown since then.
        let kept = tab.stale == Some(key) && tab.plate == key.1 + 1;
        if !tab.current_for(&self.editor) && (!kept && tab.blank != Some(key) || tab.listed != key.0) {
            let out = self.output.as_ref().filter(|(rev, _)| rev.0 == key.0).map(|(_, out)| out);
            let done = if kept { tab.list_plates(out, &self.editor) } else { tab.show_unsliced(out, &self.editor) };
            if let Err(e) = done {
                self.message = e;
            }
        }
        let before = tab.data.ticks.clone();
        let previous = (
            tab.controls.settings.view,
            tab.controls.collapsed,
            tab.controls.settings.options,
            tab.controls.settings.translucent,
            tab.controls.show_text,
        );
        let items = self.plate_items();
        let tab = &mut self.preview;
        // `m_render_preview` is off while the statistics are shown.
        let statistics = tab.all
            && plates::All::new(&items).is_some_and(|all| all.state == plates::State::Sliced)
            && items
                .iter()
                .filter(|item| !item.empty)
                .all(|item| tab.cards.get(&item.id).is_some_and(|card| card.has_moves));
        let rect = ui.available_rect_before_wrap();
        let r = ui.interact(rect, ui.id().with("preview canvas"), Sense::click_and_drag());
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            if let Some(rs) = rs {
                tab.paint(ui, rs, &self.editor.scene, &self.camera, (&self.cat, section, statistics));
            } else if !statistics {
                tab.controls.show_cached(ui, &mut tab.data, &|s| self.cat.tr(s).to_owned());
            }
        });
        if previous.0 != tab.controls.settings.view {
            tab.last = Some(tab.controls.settings.view);
        }
        if previous
            != (
                tab.controls.settings.view,
                tab.controls.collapsed,
                tab.controls.settings.options,
                tab.controls.settings.translucent,
                tab.controls.show_text,
            )
        {
            tab.save(&mut self.desktop);
        }
        if tab.fit || r.dragged() || r.double_clicked() || r.hovered() && ui.input(|i| i.raw_scroll_delta.y != 0.) {
            ui.ctx().request_repaint();
        }
        self.camera.navigate(
            ui,
            &r,
            tab.standalone.as_ref().unwrap_or(&self.editor.scene),
            &mut tab.fit,
            &mut self.previous_size,
            &mut self.desktop,
        );
        let strip = plates::Strip {
            items: &items,
            plate: tab.plate,
            running: self.job.is_some(),
            navigator: self.desktop.shown("show_3d_navigator"),
            icons: &all_icons,
            cat: &self.cat,
        };
        let click = tab.plate_list(ui, rect, strip);
        if statistics {
            let scene = tab.standalone.as_ref().unwrap_or(&self.editor.scene);
            tab.statistics(ui, rect, &scene.config, &self.cat);
        }
        if tab.data.ticks != before {
            let result = self.editor.edit(|s| {
                let info = s.model.plates_custom_gcodes.entry(s.current).or_default();
                // Keep commands outside the displayed layer range and original Z precision.
                for (layer, tick) in &before {
                    if tab.data.ticks.get(layer) != Some(tick)
                        && let Some(i) = info
                            .gcodes
                            .iter()
                            .position(|t| (t.print_z - tick.print_z).abs() < 0.0011 && t.kind == tick.kind)
                    {
                        info.gcodes.remove(i);
                    }
                }
                for (layer, tick) in &tab.data.ticks {
                    if before.get(layer) != Some(tick) {
                        info.gcodes.push(tick.clone());
                    }
                }
                info.gcodes.sort_by(|a, b| a.print_z.total_cmp(&b.print_z));
                info.check_mode();
                Ok(())
            });
            match result {
                Ok(()) => {
                    tab.stale = Some((self.editor.revision, self.editor.scene.current));
                    tab.controls.plate = layer_commands(&self.editor.scene);
                }
                Err(e) => {
                    tab.data.ticks = before;
                    self.message = e;
                }
            }
        }
        if let Some(click) = click {
            self.click_plate(click, &items, ui.ctx());
            ui.ctx().request_repaint();
        }
        self.collapse_button(ui, rect);
        self.corner(ui, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remember_view() -> orca_presets::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut app = orca_presets::AppConfig::default();
        app.settings["app"]["preview_default_view_type"] = "last".into();
        app.save(&dir.path().join("OrcaSlicer.conf"))?;
        let mut tab = Tab { last: Some(View::Jerk), ..Default::default() };
        tab.controls.collapsed = true;
        let mut desktop = desktop::Desktop::default();
        assert!(desktop.start(dir.path(), &[])?);
        tab.controls.settings.options[0] = true;
        tab.controls.settings.translucent = false;
        tab.save(&mut desktop);
        desktop.save()?;
        drop(desktop);
        let mut desktop = desktop::Desktop::default();
        assert!(desktop.start(dir.path(), &[])?);
        let mut restored = Tab::default();
        restored.apply_preferences(&desktop);
        assert!(restored.controls.settings.options[0]);
        assert!(!restored.controls.settings.translucent);
        restored.defaults(false);
        assert_eq!(restored.controls.settings.view, View::Jerk);
        assert!(restored.controls.collapsed);
        Ok(())
    }
    #[test]
    fn opening_an_unsliced_plate_shows_its_objects_and_slices_it() -> Result<(), String> {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        app.home = false;
        app.open_tab("Preview", &ctx);
        assert!(app.job.is_none(), "an empty plate");
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        app.preview.show_unsliced(None, &app.editor)?;
        assert_eq!(app.preview.shells.as_ref().map(Vec::len), Some(12));
        assert!(app.preview.data.layers.is_empty() && !app.preview.cards.is_empty());
        app.open_tab("Prepare", &ctx);
        app.open_tab("Preview", &ctx);
        let job = app.job.take().ok_or("Preview did not start slicing")?;
        job.cancel();
        app.editor.scene.model.objects[0].instances[0].printable = false;
        app.open_tab("Preview", &ctx);
        assert!(app.job.is_none() && app.preview.active);
        Ok(())
    }
    #[test]
    fn cards_tell_empty_unsliced_slicing_sliced_and_failed_plates() -> Result<(), String> {
        use plates::{All, State};
        let root = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut app = App::new(root.path());
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.editor.load(cube)?;
        app.editor.command("add_plate")?;
        app.editor.load(cube)?;
        app.editor.command("add_plate")?;
        app.editor.scene.current = 0;
        app.preview.show_unsliced(None, &app.editor)?;
        let states = |app: &App| app.plate_items().iter().map(|item| (item.empty, item.state)).collect::<Vec<_>>();
        let unsliced = (false, State::Unsliced);
        assert_eq!(states(&app), [unsliced, unsliced, (true, State::Unsliced)]);

        let revision = app.editor.revision;
        let mut job = job::Job::start(app.editor.scene.clone(), revision, "missing".into(), true);
        job.checked.insert(1, true);
        job.progress = Some((2, 40, String::new()));
        app.job = Some(job);
        assert_eq!(states(&app), [(false, State::Sliced), (false, State::Slicing(40)), (true, State::Unsliced)]);
        let all = All::new(&app.plate_items()).ok_or("no item for all plates")?;
        assert_eq!(all.texts(true, &str::to_owned), ["Slicing: 2", "1 / 2"]);
        app.job.as_mut().unwrap().checked.insert(1, false);
        assert_eq!(states(&app)[0], (false, State::Failed));
        let all = All::new(&app.plate_items()).ok_or("no item for all plates")?;
        assert_eq!(all.texts(true, &str::to_owned), ["Failed", "0 / 2"]);

        let ctx = Context::default();
        app.home = false;
        app.preview.active = true;
        app.editor.scene.current = 1;
        app.fit = None;
        let items = app.plate_items();
        app.click_plate(plates::Click::Plate(3), &items, &ctx);
        assert!(app.preview.active && app.editor.scene.current == 1, "only a failed plate answers during a job");
        app.click_plate(plates::Click::Plate(1), &items, &ctx);
        assert!(
            app.fit.is_some() && !app.preview.active && app.editor.scene.current == 0,
            "a failed plate is shown in Prepare"
        );
        Ok(())
    }
    #[test]
    fn export_obj_keeps_pair_on_error() -> Result<(), Box<dyn std::error::Error>> {
        let mut tab = Tab::default();
        tab.open(Path::new("../gcode-viewer/tests/small.gcode"))?;
        let mut expected = Vec::new();
        let colors = tab.data.write_obj(&tab.controls.settings, "out.mtl", &mut expected)?;
        let dir = tempfile::tempdir()?;
        let [obj, mtl] = ["out.obj", "out.mtl"].map(|name| dir.path().join(name));
        let count = || std::fs::read_dir(dir.path()).map(Iterator::count);

        std::fs::write(&obj, "old obj")?;
        std::fs::create_dir(&mtl)?;
        assert!(tab.export_obj(&obj).is_err());
        assert_eq!(std::fs::read(&obj)?, b"old obj");
        assert_eq!(count()?, 2);

        std::fs::remove_dir(&mtl)?;
        std::fs::remove_file(&obj)?;
        std::fs::write(&mtl, "old mtl")?;
        assert!(tab.export_obj(&mtl).is_err());
        assert_eq!(std::fs::read(&mtl)?, b"old mtl");
        std::fs::create_dir(&obj)?;
        assert!(tab.export_obj(&obj).is_err());
        assert_eq!(std::fs::read(&mtl)?, b"old mtl");
        assert_eq!(count()?, 2);

        std::fs::remove_dir(&obj)?;
        // New file, then an existing pair.
        for _ in 0..2 {
            tab.export_obj(&obj)?;
            assert_eq!(std::fs::read(&obj)?, expected);
            assert_eq!(std::fs::read_to_string(&mtl)?, colors);
            assert_eq!(count()?, 2);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let plain = dir.path().join("plain");
            std::fs::File::create(&plain)?;
            let mode = |p: &Path| std::fs::metadata(p).map(|m| m.permissions().mode() & 0o777);
            assert_eq!(mode(&obj)?, mode(&plain)?);
            std::fs::set_permissions(&obj, std::fs::Permissions::from_mode(0o640))?;
            tab.export_obj(&obj)?;
            assert_eq!(mode(&obj)?, 0o640);
        }
        Ok(())
    }
    #[test]
    fn standalone_scrub() {
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../gcode-viewer/tests/small.gcode"));
        assert!(app.preview.external() && app.preview.controls.plate.sequential, "{}", app.message);
        let ctx = Context::default();
        let mut key = |key| {
            let events = [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec();
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.draw(ctx, None));
        };
        key(Key::C);
        key(Key::Home);
        assert!(app.preview.controls.show_text && app.preview.controls.show_marker);
        let frame = app.preview.data.frame(&app.preview.controls.settings);
        assert_eq!(frame.visible[1], frame.enabled[0]);
        assert!(!app.enabled("export_sliced_file"));
    }

    #[test]
    fn standalone_reload_updates_the_preview_and_keeps_it_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preview.gcode");
        let text = include_str!("../../gcode-viewer/tests/small.gcode");
        std::fs::write(&path, text).unwrap();
        let mut app = App::new(Path::new("."));
        app.load(&path);
        assert!(app.enabled("reload_gcode"));
        let original = app.preview.counts();
        assert!(original.0 > 0);
        let ctx = Context::default();
        let reload = |app: &mut App| {
            let events = [true, false].map(|pressed| Event::Key {
                key: Key::F5,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let _ = ctx.run(RawInput { events: events.to_vec(), ..Default::default() }, |ctx| app.draw(ctx, None));
        };
        std::fs::write(&path, format!("{text}G1 X20 E0.4\n")).unwrap();
        reload(&mut app);
        let edited = app.preview.counts();
        assert!(edited.0 > original.0);
        std::fs::remove_file(&path).unwrap();
        app.action("reload_gcode", &ctx);
        assert_eq!(app.preview.counts(), edited);
        assert!(app.enabled("reload_gcode"));
        assert!(!app.message.is_empty());
    }
}
