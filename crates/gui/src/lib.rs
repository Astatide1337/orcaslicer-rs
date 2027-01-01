//! Native MainFrame.cpp and Plater.cpp desktop entry.
mod about;
mod arranging;
#[cfg(any(windows, target_os = "linux", test))]
mod associations;
mod bed;
mod bed_shape;
mod belt_tower;
mod benchmark;
mod calibration;
mod camera;
mod canvas_controls;
mod cards;
mod cloud_account;
mod colour;
mod controls;
mod device;
mod drives;
pub use device::{LanAgent, LanSession, MediaPacket};
mod delete_preset;
mod dependencies;
mod design;
mod desktop;
mod dial;
mod dialog;
mod ears;
mod edit_worker;
mod edited;
mod fields;
mod filament_grouping;
mod filament_order;
mod filaments;
mod files;
mod finalize;
mod fit;
mod flush_dialog;
mod frame;
mod gcode_dialog;
mod gizmo;
mod guide;
mod help;
mod hints;
mod import;
mod job;
mod keep;
mod keys_dialog;
mod layers;
mod lines;
mod links;
mod logging;
mod look;
mod manipulation;
#[cfg(unix)]
mod mcp;
mod menus;
mod mesh_export;
mod migrate;
mod mixed_dialog;
mod mixed_sidebar;
mod mode;
mod modes_editor;
mod navigator;
mod notifications;
mod nozzle_cards;
mod nozzle_warning;
mod nozzles;
mod object_ops;
mod pages;
mod plate_controls;
mod plugin_fields;
mod purge_mode;
mod questions;
mod ramming;
mod reload;
mod texture_import;
mod texture_library;
pub use links::is_link;
mod changes;
mod chooser;
mod clearance;
mod clone;
mod compare;
mod connection;
mod imex_picker;
mod object_rules;
mod operations;
mod overrides;
mod painting;
mod panel;
mod parameters;
mod plugin_permissions;
mod plugins;
mod preferences;
mod prepare;
mod preset_dialogs;
mod preview;
mod prime_tower;
mod profiles;
mod project_drop;
mod project_load;
mod publish;
mod release_dialogs;
mod render;
mod rules;
mod save_preset;
mod scene;
mod section;
mod send;
mod settings;
mod sidebar;
mod system_theme;
mod tool_switch;
mod tree;
mod typed;
mod update;
mod vendor_updates;
mod viewport;
mod widgets;

use controls::{Checkbox, ComboBox, Modal, RadioButton, Tip};
use eframe::{
    egui::{self, *},
    egui_wgpu::RenderState,
};
use glam::{Vec2 as V2, Vec3};
use orca_i18n::Language;
use scene::{Editor, Tool};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn run(root: &Path, inputs: &[String], data: &str) -> eframe::Result {
    run_with_lan(root, inputs, data, None)
}
/// Embed the desktop with a caller-owned Bambu LAN connection.
pub fn run_with_lan(root: &Path, inputs: &[String], data: &str, lan: Option<LanSession>) -> eframe::Result {
    run_with_printers(root, inputs, data, lan.into_iter().collect())
}
/// Supply one queued LAN transport per unique printer. The first is selected.
pub fn run_with_printers(root: &Path, inputs: &[String], data: &str, sessions: Vec<LanSession>) -> eframe::Result {
    let mut desktop = desktop::Desktop::default();
    if let Some(dir) = desktop::directory(data) {
        if cfg!(target_os = "linux") && data.is_empty() && Path::new("/.flatpak-info").exists() {
            migrate::flatpak(&dir).map_err(eframe::Error::AppCreation)?;
        }
        if !desktop.start(&dir, inputs).map_err(eframe::Error::AppCreation)? {
            return Ok(());
        }
    }
    let mut options = eframe::NativeOptions {
        depth_buffer: 24,
        multisampling: render::SAMPLES as u16,
        viewport: desktop.viewport(),
        ..Default::default()
    };
    if desktop.flag("prefer_discrete_gpu")
        && let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
    {
        setup.power_preference = wgpu::PowerPreference::HighPerformance;
    }
    eframe::run_native(
        "OrcaSlicer",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let fonts = look::fonts(root);
            cc.egui_ctx.set_fonts(fonts);
            controls::text_sizes(&cc.egui_ctx);
            let mut app = App::new(root);
            app.attach(sessions, root);
            app.desktop = desktop;
            let gpu = cc
                .wgpu_render_state
                .as_ref()
                .map(|rs| {
                    let info = rs.adapter.get_info();
                    format!("{} ({:?}) {} {}", info.name, info.backend, info.driver, info.driver_info)
                })
                .unwrap_or_default();
            app.desktop.system = format!(
                "OrcaSlicer {}\nOS: {} {} ({})\nCPU: {}\nGPU: {}\nResources: {}\nConfiguration: {}",
                env!("CARGO_PKG_VERSION"),
                orca_config::platform::os_type(),
                orca_config::platform::architecture(),
                orca_config::platform::flavor().name(),
                std::thread::available_parallelism().map_or(1, |n| n.get()),
                gpu,
                root.display(),
                app.desktop.path.as_deref().unwrap_or(Path::new("")).display()
            );
            app.settings.mode = app.desktop.effective_mode();
            app.design.enabled = app.desktop.flag("enable_cad_feature");
            #[cfg(unix)]
            app.start_control();
            app.preview.apply_preferences(&app.desktop);
            if let Some(dark) = system_theme::dark()
                && dark != app.desktop.flag("dark_color_mode")
            {
                app.desktop.config.settings["app"]["dark_color_mode"] = u8::from(dark).to_string().into();
                app.desktop.dirty = true;
            }
            app.dark = app.desktop.flag("dark_color_mode");
            app.camera.perspective = app.desktop.flag("use_perspective_camera");
            app.prepare.labels = app.desktop.flag("show_labels");
            app.prepare.collisions = app.desktop.flag("show_collision_volumes");
            if !app.desktop.text("language").is_empty() {
                app.cat = Language::load(root, app.desktop.text("language"))?;
            }
            app.home = inputs.is_empty() && app.desktop.text("default_page") == "0";
            let startup_error = app.start_profiles().err().map(|e| e.to_string());
            if app.settings.profiles.wizard.is_none() {
                app.check_filament_migration(false);
            }
            if app.settings.preset_load.is_some() {
                app.files.start_pending = inputs.to_vec();
            } else {
                app.open_startup_files(inputs, &cc.egui_ctx);
            }
            if let Some(e) = startup_error {
                app.message = format!("{e} {}", app.message);
            }
            Ok(Box::new(app))
        }),
    )
}

fn paint_menu_mark(ui: &Ui, mark: &str) {
    let at = ui.min_rect().left_bottom() + vec2(12., -13.5);
    let colour = look::Look::of(ui).text;
    match mark {
        "✓" => {
            let path = [vec2(-4., 0.), vec2(-1., 3.), vec2(4., -3.)].map(|point| at + point);
            ui.painter().add(Shape::line(path.to_vec(), Stroke::new(1.5, colour)));
        }
        "●" => {
            ui.painter().circle_filled(at, 4., colour);
        }
        "○" => {
            ui.painter().circle_stroke(at, 4., Stroke::new(1., colour));
        }
        _ => {}
    }
}

fn shortcuts() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    let table = include_str!("shortcuts.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        Some((fields.next()?, fields.next()?, fields.nth(1).unwrap_or_default()))
    });
    // `GLCanvas3D::on_char` has this one outside the table.
    table.chain([("deselect_all", "Deselect All", "ESC")])
}
/// Works on every tab.
fn global(id: &str) -> bool {
    include_str!("shortcuts.tsv").lines().any(|line| {
        let mut fields = line.split('\t');
        fields.next() == Some(id) && fields.nth(1) == Some("GLOBAL")
    })
}
struct App {
    plugins: plugins::Plugins,
    desktop: desktop::Desktop,
    design: design::Design,
    /// What the slicing buttons take of the tab bar.
    pills_width: f32,
    #[cfg(unix)]
    control: Option<mcp::Server>,
    requests: links::Requests,
    help: help::Help,
    cloud_account: cloud_account::Account,
    vendor_updates: vendor_updates::Updates,
    root: PathBuf,
    icons: HashMap<String, ImageSource<'static>>,
    value_icons: std::rc::Rc<HashMap<&'static str, Image<'static>>>,
    thumbnails: HashMap<PathBuf, Option<TextureHandle>>,
    buttons: frame::Buttons,
    languages: Vec<(&'static str, &'static str)>,
    cat: Language,
    editor: Editor,
    job: Option<job::Job>,
    output: Option<((u64, usize), job::Output)>,
    history: job::History,
    settings: settings::Settings,
    camera: camera::Camera,
    benchmark: benchmark::Benchmark,
    view: Option<Arc<render::View>>,
    fit: Option<camera::Fit>,
    previous_size: Option<V2>,
    tool: Option<Tool>,
    dark: bool,
    calibration: Option<calibration::Dialog>,
    calibration_forms: calibration::Forms,
    cloning: Option<clone::Form>,
    printers: send::Printers,
    questions: Vec<questions::Question>,
    finishing: Option<finalize::Finishing>,
    connection: Option<connection::Window>,
    preview: preview::Tab,
    home: bool,
    monitor: Option<device::Monitor>,
    bambu: device::Bambu,
    moonraker: Option<device::Moonraker>,
    fleet: device::Fleet,
    pages: pages::Pages,
    keys: bool,
    v_pressed: bool,
    files: files::Files,
    prepare: prepare::Prepare,
    emboss_fonts: operations::FontTools,
    grouping: Option<filament_grouping::Grouping>,
    publish: publish::Publish,
    message: String,
    notices: notifications::Manager,
    /// resources/info/nozzle_incompatibles.json, read once.
    nozzle_table: Option<serde_json::Value>,
}
/// An SVG with white in place of every colour written as hexadecimal digits.
fn whiten(svg: &str) -> String {
    let mut parts = svg.split('#');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part.bytes().take_while(u8::is_ascii_hexdigit).count();
        out.push('#');
        if matches!(digits, 3 | 6) {
            out += &"FFFFFF"[..digits];
            out += &part[digits..];
        } else {
            out += part;
        }
    }
    out
}

impl App {
    fn new(root: &Path) -> Self {
        let languages = orca_i18n::available(root);
        let cat = Language::load(root, &orca_i18n::system()).unwrap_or_else(|_| Language::load(root, "en").unwrap());
        Self {
            plugins: Default::default(),
            desktop: Default::default(),
            design: Default::default(),
            pills_width: 353.,
            #[cfg(unix)]
            control: None,
            requests: Default::default(),
            help: Default::default(),
            cloud_account: Default::default(),
            vendor_updates: Default::default(),
            root: root.to_owned(),
            icons: Default::default(),
            value_icons: Default::default(),
            thumbnails: Default::default(),
            buttons: Default::default(),
            languages,
            cat,
            editor: Editor::default(),
            job: None,
            output: None,
            history: Default::default(),
            settings: settings::Settings::new(root),
            camera: Default::default(),
            benchmark: Default::default(),
            view: None,
            fit: Some(camera::Fit::Bed),
            previous_size: None,
            tool: None,
            dark: false,
            calibration: None,
            calibration_forms: Default::default(),
            cloning: None,
            printers: Default::default(),
            questions: Vec::new(),
            finishing: None,
            connection: None,
            preview: Default::default(),
            home: false,
            monitor: None,
            bambu: Default::default(),
            moonraker: None,
            fleet: Default::default(),
            pages: Default::default(),
            keys: false,
            v_pressed: false,
            files: Default::default(),
            prepare: Default::default(),
            emboss_fonts: Default::default(),
            grouping: None,
            publish: Default::default(),
            message: String::new(),
            notices: Default::default(),
            nozzle_table: None,
        }
    }
    fn tr(&self, msg: &str) -> String {
        self.cat.tr(msg).to_owned()
    }
    fn icon(&mut self, name: &str) -> Option<Image<'static>> {
        if !self.icons.contains_key(name) {
            let (file, white) = name.strip_suffix(":white").map_or((name, false), |file| (file, true));
            let mut bytes = std::fs::read(self.root.join(format!("images/{file}.svg"))).ok()?;
            if white {
                // One tint gives the whole picture its colour, as in `load_from_svg_files_as_sprites_array`.
                bytes = whiten(&String::from_utf8(bytes).ok()?).into();
            }
            self.icons.insert(
                name.to_owned(),
                ImageSource::Bytes { uri: format!("bytes://{name}.svg").into(), bytes: bytes.into() },
            );
        }
        Some(Image::new(self.icons[name].clone()).fit_to_exact_size(Vec2::splat(21.)))
    }
    fn load(&mut self, path: &Path) {
        if let Some(url) = path.to_str().filter(|s| is_link(s)) {
            if let Err(e) = self.requests.open(url) {
                self.message = e
            }
            return;
        }
        let name = path.to_string_lossy().to_ascii_lowercase();
        if files::is_gcode(path) || name.ends_with(".gcode.3mf") {
            match self.preview.open(path) {
                Ok(()) => {
                    self.home = false;
                    self.message.clear();
                }
                Err(e) => self.message = e,
            }
            return;
        }
        if !name.ends_with(".3mf") {
            self.begin_import(vec![path.to_owned()], false, true);
            return;
        }
        self.load_3mf(path, self.desktop.text("project_load_behaviour") == "load_geometry_only");
    }
    // A preset warning can occur after the editor has already adopted the project.
    pub(crate) fn load_3mf(&mut self, path: &Path, geometry_only: bool) -> bool {
        let previous = self.editor.scene.original.clone();
        let mut notices = Vec::new();
        let mut geometry = None;
        let loaded = self.editor.load_project_with(path, geometry_only, |project| {
            notices = project_load::notices(
                project,
                path,
                geometry_only,
                self.settings.bundle.as_ref(),
                self.desktop.flag(project_load::GCODE_PREFERENCE),
                &self.cat,
            );
            let geometry_import = geometry_only
                || ((!project.native || project.config.is_empty())
                    && !project_load::has_recipe(project)
                    && project.metadata.get("orca_published").is_none_or(|flag| flag != "1"));
            if geometry_import {
                geometry = Some(std::mem::take(&mut project.model));
            }
            geometry_import
        });
        self.files.notices.extend(notices);
        if let Some(model) = geometry {
            // `Plater::load_project` empties the plate first and takes the name of any file.
            if !self.reset_project() {
                return false;
            }
            if let Err(error) = self.open_archive_geometry(path, model) {
                self.message = error;
                return false;
            }
            if !self.desktop.is_backup(path) {
                self.files.project = Some(path.into());
                self.desktop.remember(&files::absolute(path).unwrap_or_else(|_| path.into()));
            }
            self.camera.select_view("view_plate", &mut self.desktop);
            self.fit = Some(camera::Fit::Plates);
            return true;
        }
        match loaded {
            Ok(import) => {
                self.home = false;
                self.desktop.opened_from(path);
                self.desktop.log("Model opened");
                self.preview.leave_file();
                self.camera.select_view("view_plate", &mut self.desktop);
                self.fit = Some(camera::Fit::Plates);
                self.message.clear();
                if self
                    .editor
                    .scene
                    .original
                    .as_ref()
                    .is_some_and(|p| previous.as_ref().is_none_or(|old| !Arc::ptr_eq(p, old)))
                {
                    self.editor.clear_history();
                    self.design.reset_body_view();
                    self.publish = Default::default();
                    if let Some(import) = import {
                        self.files.project = None;
                        self.desktop.remember(path);
                        if let Err(error) = self.open_published(import) {
                            self.message = error.to_string();
                        }
                        return true;
                    }
                    self.notices.check_project(&self.editor.scene.config, &self.cat);
                    self.plugins.event("ProjectOpened", &path.to_string_lossy());
                    if let Err(error) = self.settings.project(&self.root, &mut self.editor.scene) {
                        self.message = error.to_string();
                    }
                    self.settings.profiles.filament = 0;
                    self.correct_loaded_presets(&orca_presets::Kind::ALL);
                    // Record the effective configuration after printer-specific adjustments.
                    if !self.desktop.is_backup(path) {
                        self.remember_project(path);
                    } else {
                        self.files.project = None;
                    }
                } else {
                    self.plugins.event("ObjectAdded", &path.to_string_lossy());
                    self.desktop.remember(path);
                }
                true
            }
            Err(e) => {
                self.desktop.record("error", &e);
                if e == "The file does not contain any geometry data." {
                    let mut notice = project_load::Notice::info(&self.tr("Warning"), self.tr(&e));
                    notice.icon = "exclamation";
                    self.files.notices.push_back(notice);
                } else {
                    self.message = format!("{} — {e}", path.display());
                }
                false
            }
        }
    }
    fn enabled(&self, id: &str) -> bool {
        if matches!(id, "undo" | "redo") && self.design_shown() {
            return self.can_step_design(id == "redo");
        }
        if id == "search" {
            return !self.home;
        }
        if !self.files.notices.is_empty() || self.settings.preset_load.is_some() {
            return false;
        }
        if matches!(id, "new_project" | "open_project" | "import_model" | "import_zip" | "add_plate")
            && self.job.is_some()
        {
            return false;
        }
        // The G-code that scripts work on is still needed.
        if self.finishing.is_some() && (id.starts_with("slice_") || id.starts_with("export_")) {
            return false;
        }
        if matches!(id, "import_model" | "import_zip") && self.preview.external() {
            return false;
        }
        if matches!(id, "save_project" | "save_project_as") {
            return !self.preview.external() && (id == "save_project_as" || self.dirty());
        }
        if id == "deselect_all" {
            return !self.home && !self.preview.active && !self.editor.scene.selected.is_empty();
        }
        if id == "duplicate_plate" {
            return self.job.is_none()
                && !self.preview.external()
                && self.editor.scene.plates.plates.len() < orca_plates::MAX_PLATES;
        }
        if id == "go_to_design" {
            return self.design.enabled;
        }
        if self.editor.scene.calibration.is_some()
            && matches!(id, "add_plate" | "import_model" | "import_zip" | "export_all_archive")
        {
            return false;
        }
        if id == "show_collision_volumes" {
            return !self.home && !self.preview.active;
        }
        if id.starts_with("paint_tool_") {
            return self.prepare.brush.is_some() && !self.home && !self.preview.active;
        }
        if gizmo::tools().any(|row| row.0 == id) {
            return self.gizmo_enabled(id);
        }
        if matches!(id, "speed_dial" | "preferences" | "go_to_home" | "go_to_prepare" | "go_to_preview") {
            return true;
        }
        if matches!(id, "tab_next" | "tab_previous") {
            return true;
        }
        if matches!(id, "show_wireframe" | "switch_view" | "collapse_sidebar" | "show_labels") {
            return !self.home
                && (!self.preview.active || !matches!(id, "collapse_sidebar" | "show_labels" | "show_wireframe"));
        }
        if id == "print_plate" {
            return self.can_send() && self.finished_output().is_some_and(|out| out.ready(self.editor.scene.current));
        }
        if id == "reload_gcode" {
            return !self.home && self.preview.external() && self.preview.external_path().is_some_and(files::is_gcode);
        }
        if id == "print_host_queue" {
            return true;
        }
        if self.preview.external()
            && matches!(
                id,
                "slice_plate"
                    | "slice_all"
                    | "export_gcode"
                    | "export_sliced_file"
                    | "export_all_archive"
                    | "export_generic_3mf"
                    | "export_stl"
                    | "export_drc"
                    | "export_config"
                    | "publish_3mf"
                    | "save_project"
                    | "save_project_as"
            )
        {
            return false;
        }
        if self.preview.active && self.editor.enabled(id) && !matches!(id, "new_project" | "undo" | "redo") {
            return false;
        }
        if matches!(id, "slice_plate" | "slice_all") {
            let scene = &self.editor.scene;
            return self.job.is_none()
                && !self.notices.mixed_broken(self.editor.revision, scene.current)
                && (id == "slice_all"
                    || !self.sliced() && scene.plates.plates[scene.current].has_printable_instances(&scene.model));
        }
        if id == "fit_print_volume" {
            return !self.preview.active && !self.home && self.editor.scene.can_fit();
        }
        if id == "export_toolpaths" {
            return self.preview.active
                && !self.home
                && self.preview.current_for(&self.editor)
                && self.preview.has_toolpaths();
        }
        if matches!(id, "export_gcode" | "export_sliced_file" | "export_all_archive" | "export_toolbar_gcode") {
            return self.finished_output().is_some_and(|out| match id {
                "export_toolbar_gcode" => true,
                "export_all_archive" => out.all_ready(),
                _ => out.ready(self.editor.scene.current),
            });
        }
        if matches!(id, "save_project" | "save_project_as") && self.editor.scene.cad.is_some() {
            return true;
        }
        if matches!(
            id,
            "export_project"
                | "export_generic_3mf"
                | "save_project"
                | "save_project_as"
                | "export_stl"
                | "export_drc"
                | "export_config"
                | "publish_3mf"
        ) {
            return !self.editor.scene.model.objects.is_empty();
        }
        matches!(
            id,
            "reload_device_page"
                | "preferences"
                | "open_project"
                | "import_model"
                | "import_zip"
                | "keyboard_shortcuts"
                | "quit"
                | "zoom_in"
                | "zoom_out"
        ) || id.starts_with("view_")
            || self.editor.enabled(id)
    }
    fn finished_output(&self) -> Option<&job::Output> {
        self.output
            .as_ref()
            .filter(|((revision, _), out)| {
                !self.preview.external() && *revision == self.editor.revision && out.contains(self.editor.scene.current)
            })
            .map(|(_, out)| out)
    }

    fn start_slicing(&mut self, id: &str) {
        match std::env::current_exe() {
            Ok(exe) => {
                self.notices.tips.slicing(&self.root);
                let mut snapshot = self.editor.scene.clone();
                if let Err(err) = self.plugins.prepare_slice(&mut snapshot.config) {
                    self.message = err;
                    return;
                }
                self.preview.invalidate_slice();
                if id == "slice_all" {
                    self.output = None;
                } else if let Some((_, output)) = self.output.as_mut() {
                    output.invalidate_plate(self.editor.scene.current);
                }
                let name = self.files.project.as_ref().and_then(|p| p.file_stem()?.to_str());
                let options = job::Options {
                    inventory: self.grouping_inventory(),
                    filename_base: name.unwrap_or_default().to_owned(),
                    allow_mixed_temperatures: self.desktop.flag("enable_high_low_temp_mixed_printing"),
                    before: self.history.before(&self.editor.scene),
                    scripts: self.slice_scripts(),
                };
                let mut job = job::Job::with_options(snapshot, self.editor.revision, exe, id == "slice_all", options);
                let scene = &self.editor.scene;
                let plates =
                    if id == "slice_all" { 0..scene.plates.plates.len() } else { scene.current..scene.current + 1 };
                job.inputs = plates.filter_map(|i| Some((i + 1, job::Input::new(scene, i)?))).collect();
                job.labels = job::labels(scene);
                self.job = Some(job);
                self.message.clear();
                // `Plater::priv::on_action_slice_plate`
                self.home = false;
                self.pages.selected = None;
                self.preview.enter();
                self.preview.all = id == "slice_all";
            }
            Err(e) => self.message = e.to_string(),
        }
    }
    fn action(&mut self, id: &'static str, ctx: &Context) {
        if id.starts_with("gizmo_") || matches!(id, "svg" | "simplify") {
            if self.prepare.brush.is_some() && self.close_brush().is_none() {
                return;
            }
            // The tool's own icon closes the Text panel, and another tool does too.
            if self.close_text() && id == "gizmo_emboss" {
                return;
            }
            if id == "gizmo_brim_ears"
                && self.prepare.operation.as_ref().is_some_and(|(_, _, op)| op.tool() == Some(id))
            {
                self.prepare.operation = None;
                return;
            }
            if self.prepare.window().is_none_or(|g| g.id != id) {
                self.prepare.operation = None;
            }
            self.view = None;
        }
        match id {
            "undo" | "redo" if self.design_shown() => self.step_design(id == "redo"),
            "mesh_boolean" => self.join_parts(),
            "gizmo_measure" | "simplify" => self.begin_operation(id),
            "gizmo_displacement"
            | "gizmo_fdm_supports"
            | "gizmo_seam"
            | "gizmo_mmu_segmentation"
            | "gizmo_fuzzy_skin" => self.prepare.brush = Some(painting::Brush::new(id)),
            key if key.starts_with("paint_tool_") => {
                if let Some(brush) = &mut self.prepare.brush {
                    brush.kind = key;
                }
            }
            "gizmo_assembly" | "gizmo_mesh_boolean" | "svg" | "gizmo_emboss" | "gizmo_cut" | "gizmo_flatten"
            | "gizmo_brim_ears" => self.begin_operation(id),
            "speed_dial" => self.open_dial(),
            "show_wireframe" => {
                self.prepare.wireframe = !self.prepare.wireframe;
                self.view = None;
            }
            "switch_view" if self.preview.active => self.preview.active = false,
            "switch_view" => self.open_preview(ctx),
            "go_to_design" if self.design.enabled => {
                self.home = true;
                self.preview.active = false;
                self.pages.selected = Some("Design");
            }
            "tab_next" | "tab_previous" => {
                let from = self.tab();
                let mut tabs = self.tabs();
                // A tab that would ask something or open a browser is skipped.
                tabs.retain(|t| match t.0 {
                    "Device" => from == "Device" || self.has_device_page(),
                    "Prepare" => !self.preview.external(),
                    _ => true,
                });
                let at = tabs.iter().position(|t| t.0 == from).unwrap_or_default();
                let step = if id == "tab_next" { 1 } else { tabs.len() - 1 };
                self.open_tab(tabs[(at + step) % tabs.len()].0, ctx);
            }
            "go_to_home" | "go_to_prepare" | "go_to_preview" => {
                let next = match id {
                    "go_to_home" => 0,
                    "go_to_prepare" => 1,
                    _ => 2,
                };
                self.pages.selected = None;
                self.home = next == 0;
                self.preview.active = false;
                if next == 2 {
                    self.open_preview(ctx);
                }
            }
            "show_labels" | "show_collision_volumes" => {
                let shown = if id == "show_labels" { &mut self.prepare.labels } else { &mut self.prepare.collisions };
                *shown = !*shown;
                self.desktop.config.settings["app"][id] = (*shown).into();
                self.desktop.dirty = true;
            }
            "collapse_sidebar" => self.prepare.collapsed = !self.prepare.collapsed,
            "print_host_queue" => self.queue(),
            "print_plate" if self.monitor.is_some() => self.device(ctx),
            "print_plate" => self.print(),
            "reload_gcode" => {
                if let Some(path) = self.preview.external_path().filter(|p| files::is_gcode(p)).map(Path::to_owned) {
                    self.load(&path);
                }
            }
            "deselect_all" => {
                self.editor.scene.selected.clear();
                self.editor.scene.focus = None;
                self.view = None;
            }
            "duplicate_plate" => match self.editor.edit(scene::Scene::duplicate_plate) {
                Ok(()) => {
                    self.home = false;
                    self.preview.active = false;
                    self.view = None;
                }
                Err(e) => self.message = e,
            },
            "quit" => self.request(files::Next::Close, ctx),
            "new_project" => self.confirm_new_project(ctx),
            "search" => {
                self.home = false;
                self.settings.focus_search = true;
                self.settings.searching = true;
            }
            "reload_device_page" if self.enabled("reload_gcode") => self.action("reload_gcode", ctx),
            "reload_device_page" => self.device(ctx),
            "preferences" => self.desktop.preferences = true,
            "publish_3mf" => self.open_publish(),
            "keyboard_shortcuts" => self.keys = true,
            "slice_plate" | "slice_all" => {
                if !self.before_grouped_slice(id) && !self.question_modes(id) {
                    self.start_slicing(id);
                }
            }
            "open_project" => self.request(files::Next::Choose, ctx),
            "import_zip" => {
                let title = format!("{}:", self.tr("Choose ZIP file"));
                match dialog::Chooser::new(title)
                    .at([self.desktop.last_folder()])
                    .kind(self.tr("ZIP files"))
                    .pick("*.zip *.ZIP")
                {
                    Ok(path) => self.import_paths(path.into_iter().collect(), ctx),
                    Err(e) => self.message = e,
                }
            }
            "import_model" => {
                let title = self.tr("Choose one or more files (3MF/STEP/STL/SVG/OBJ/AMF):");
                match dialog::Chooser::new(title)
                    .at([self.desktop.last_folder()])
                    .kind(self.tr("Supported files"))
                    .pick_many(dialog::MODELS)
                {
                    Ok(paths) => self.import_paths(paths, ctx),
                    Err(e) => self.message = e,
                }
            }
            "clone_selected" if self.editor.enabled(id) => self.ask_clone(),
            "fit_print_volume" => {
                if let Err(e) = self.editor.edit(scene::Scene::fit_print_volume) {
                    self.message = e;
                }
                self.view = None;
            }
            "save_project" | "save_project_as" | "export_sliced_file" | "export_gcode" => {
                if let Err(e) = self.save_file(id) {
                    self.message = e;
                }
            }
            "move_selection_left" | "move_selection_right" | "move_selection_up" | "move_selection_down" => {
                let mods = ctx.input(|i| i.modifiers);
                let direction = match id {
                    "move_selection_left" => -Vec3::X,
                    "move_selection_right" => Vec3::X,
                    "move_selection_up" => Vec3::Y,
                    _ => -Vec3::Y,
                };
                let d = self.camera.step(direction, mods.shift, mods.command);
                if let Err(e) = self.editor.edit(|scene| {
                    if let Some(places) = scene.places() {
                        scene.translate(&places, d.into(), manipulation::Space::World);
                        scene.land(&places, Tool::Move);
                    }
                    Ok(())
                }) {
                    self.message = e;
                }
            }
            "gizmo_move" => self.toggle_tool(Tool::Move),
            "gizmo_rotate" => self.toggle_tool(Tool::Rotate),
            "gizmo_scale" => self.toggle_tool(Tool::Scale),
            "zoom_in" | "zoom_out" => self.camera.wheel(if id == "zoom_in" { 1. } else { -1. }, 0.01),
            "view_default" => {
                self.camera.select_view("view_plate", &mut self.desktop);
                self.fit = Some(camera::Fit::Bed);
            }
            key if key.starts_with("view_") => self.camera.select_view(key, &mut self.desktop),
            "reload_from_disk" => self.reload_from_disk(),
            _ if self.before_delete(id) => {}
            _ => self.edit_command(id),
        }
    }
    /// A command that the editor carries out by itself.
    pub(crate) fn edit_command(&mut self, id: &str) {
        self.load_arrange_options();
        match self.editor.command(id) {
            Ok(()) => {
                self.view = None;
                match id {
                    "new_project" => self.fit = Some(camera::Fit::Bed),
                    "add_plate" => self.fit = Some(camera::Fit::Plates),
                    _ => {}
                }
                self.home = false;
                self.preview.leave_file();
                self.message.clear();
                if id == "new_project"
                    && let Err(e) = self.settings.project(&self.root, &mut self.editor.scene)
                {
                    self.message = e.to_string();
                }
            }
            Err(e) => self.message = e,
        }
    }
    fn help_items(&mut self, ui: &mut Ui) {
        self.menu_action(ui, "keyboard_shortcuts", "Keyboard Shortcuts", "", false);
        if self.menu_item(ui, "Setup Wizard", "", "", true) {
            self.start_guide(guide::Page::Welcome, false);
        }
        frame::menu_separator(ui);
        if self.menu_item(ui, "Show Configuration Folder", "", "", self.desktop.path.is_some())
            && let Some(Err(e)) = self.desktop.path.as_deref().and_then(Path::parent).map(pages::open_path)
        {
            self.message = e;
        }
        self.help_menu(ui);
        frame::menu_separator(ui);
        if self.menu_item(ui, "Show Tip of the Day", "", "", self.root.join("data/hints.ini").is_file()) {
            self.notices.tips.open = true;
        }
        if self.menu_item(ui, "Check for Updates", "", "", true) {
            self.update_check();
        }
        let about = self.tr("&About %s").replace('&', "").replace("%s", "Orca Slicer");
        if self.menu_row(ui, &about, "", "", true).clicked() {
            ui.close();
            self.desktop.about = true;
        }
        #[cfg(target_os = "linux")]
        if self.menu_item(ui, "Desktop Integration", "", "", true) {
            self.desktop.integration = true;
        }
    }
    fn view_items(&mut self, ui: &mut Ui) {
        for (id, label) in [
            ("view_default", "Default View"),
            ("view_top", "Top"),
            ("view_bottom", "Bottom"),
            ("view_front", "Front"),
            ("view_rear", "Rear"),
            ("view_left", "Left"),
            ("view_right", "Right"),
        ] {
            let label =
                if id == "view_default" { self.tr(label) } else { self.cat.context("Camera View", label).to_owned() };
            if self.menu_row(ui, &label, &frame::menu_shortcut(id), "", self.enabled(id)).clicked() {
                ui.close();
                self.action(id, ui.ctx());
            }
        }
        frame::menu_separator(ui);
        for (perspective, label) in [(true, "Use Perspective View"), (false, "Use Orthogonal View")] {
            let mark = if self.camera.perspective == perspective { "●" } else { "○" };
            if self.menu_item(ui, label, "", "", !self.home) {
                self.camera.set_type(perspective, &mut self.desktop);
            }
            paint_menu_mark(ui, mark);
        }
        self.view_flag(ui, "Auto Perspective", "auto_perspective", !self.home, false);
        frame::menu_separator(ui);
        self.menu_item(ui, "Show G-code Window", "C", "", false);
        self.view_flag(ui, "Show 3D Navigator", "show_3d_navigator", !self.home, true);
        self.view_flag(ui, "Show Gridlines", "show_plate_gridlines", !self.home, true);
        self.menu_item(ui, "Show IDEX/IQEX Toolhead", "", "", false);
        if self.menu_item(ui, "Reset Window Layout", "", "", !self.home) {
            self.reset_window_layout(ui.ctx());
        }
        frame::menu_separator(ui);
        self.menu_item(ui, "Show 3Dconnexion Settings", "Ctrl+M", "", false);
        frame::menu_separator(ui);
        let prepare = !self.home && !self.preview.active;
        for (id, label, selected) in [
            ("show_labels", "Show Labels", self.prepare.labels),
            ("show_collision_volumes", "Show all collision volumes", self.prepare.collisions),
        ] {
            self.menu_action(ui, id, label, "", false);
            paint_menu_mark(ui, if selected { "✓" } else { "" });
        }
        self.view_flag(ui, "Show Overhang", "show_overhang", prepare, false);
        self.view_flag(ui, "Show Selected Outline (beta)", "show_outline", prepare, false);
        frame::menu_separator(ui);
        self.view_flag(ui, "Zoom to mouse position", "zoom_to_mouse", true, false);
    }
    fn view_flag(&mut self, ui: &mut Ui, label: &str, key: &str, on: bool, default: bool) {
        let set = if default { self.desktop.shown(key) } else { self.desktop.flag(key) };
        if self.menu_item(ui, label, "", "", on) {
            self.desktop.config.settings["app"][key] = (!set).into();
            self.desktop.dirty = true;
            self.view = None;
        }
        paint_menu_mark(ui, if set { "✓" } else { "" });
    }
    /// The name of the tab on show.
    fn tab(&self) -> &'static str {
        if self.home {
            self.pages.selected.unwrap_or("Home")
        } else if self.preview.active {
            "Preview"
        } else {
            "Prepare"
        }
    }
    /// The tabs in their order, with their pictures.
    fn tabs(&self) -> Vec<(&'static str, &'static str)> {
        let multi = self.pages.multi || !self.fleet.others.is_empty();
        let design = self.design.enabled;
        let tabs = include_str!("tabs.tsv").lines().filter_map(|l| l.split_once('\t'));
        // `MainFrame::show_device` keeps some tabs for printers with the native device tab.
        let native = self.desktop.flag("use_printer_agents") || self.printer_kind(&self.editor.scene.config).0;
        let tabs = tabs.filter(|(n, _)| match *n {
            "Device (Web)" => false,
            "Design" => design,
            "Multi-device" => multi && native,
            "Calibration" => native,
            _ => true,
        });
        std::iter::once(("Home", "tab_home_active")).chain(tabs).collect()
    }
    fn open_tab(&mut self, name: &str, ctx: &Context) {
        let Some((name, _)) = self.tabs().into_iter().find(|t| t.0 == name) else { return };
        if name == "Prepare" && self.preview.external() {
            self.confirm_new_project(ctx);
        } else if name == "Device" {
            self.device(ctx);
        } else {
            self.home = matches!(name, "Home" | "Design" | "Project" | "Multi-device" | "Calibration");
            self.pages.selected = self.home.then_some(name);
            if name == "Preview" {
                self.open_preview(ctx);
            } else {
                self.preview.active = false;
            }
        }
    }
    /// `Plater::priv::set_current_panel`: the preview slices a plate that has no toolpaths yet.
    fn open_preview(&mut self, ctx: &Context) {
        self.preview.enter();
        if self.preview.external() {
            return;
        }
        if let Some(job) = &self.job {
            if job.revision.0 == self.editor.revision
                && let Some((plate, ..)) = job.progress
            {
                self.editor.scene.current = plate - 1;
            }
        } else if self.enabled("slice_plate") {
            self.action("slice_plate", ctx);
        }
    }
    /// The slicer reports every layer, which is more often than the window draws.
    fn poll_job(&mut self) {
        while self.poll_event() {}
    }
    /// Takes one message of the slicer. False if there is no other one.
    fn poll_event(&mut self) -> bool {
        let Some(job) = &mut self.job else { return false };
        match job.events.try_recv() {
            Ok(job::Event::Postprocess(text)) => {
                if job.revision.0 == self.editor.revision {
                    self.notices.postprocess(text, job.revision.0);
                }
            }
            Ok(job::Event::Lifecycle(name)) => self.plugins.event(&name, ""),
            Ok(job::Event::Slicing) => {
                self.plugins.event("SliceStarted", "");
                let first = job.inputs.iter().find(|(_, input)| !input.is_empty());
                let plate = first.map_or(job.revision.1 + 1, |(&plate, _)| plate);
                job.progress = Some((plate, 0, "Slicing".into()));
            }
            Ok(job::Event::Progress(n, p, msg)) => {
                // SlicingProgressNotification rejects both a lower percentage and its label.
                if job.progress.as_ref().is_none_or(|(plate, previous, _)| n != *plate || p >= *previous) {
                    if job.all
                        && self.preview.active
                        && job.revision.0 == self.editor.revision
                        && self.editor.scene.plates.plates.get(n.wrapping_sub(1)).is_some()
                        && self.editor.scene.current != n - 1
                    {
                        self.editor.scene.current = n - 1;
                        self.camera.look_at_plate(&self.editor.scene, &mut self.desktop);
                    }
                    job.progress = Some((n, p, msg));
                }
            }
            Ok(job::Event::PlateChecked(plate, ready)) => {
                job.checked.insert(plate, ready);
            }
            Ok(job::Event::Done(result)) => {
                if job.cancelled() {
                    self.notices.cancelled(job.revision.0);
                    self.plugins.event("SlicingJobComplete", "");
                } else if job.revision.0 != self.editor.revision {
                    self.message = "Plate changed. Slice again.".into();
                } else {
                    match *result {
                        Ok(mut output) => {
                            // Publish the paths to the project only after checking
                            // cancellation and the revision of the sliced scene.
                            let model = &mut self.editor.scene.model;
                            let mut patterns = std::mem::take(&mut output.patterns);
                            if let Some(pattern) = patterns.get(&self.editor.scene.current) {
                                model.custom_gcode = pattern.clone();
                            }
                            model.plates_custom_gcodes.append(&mut patterns);
                            output.inputs = std::mem::take(&mut job.inputs);
                            output.labels = std::mem::take(&mut job.labels);
                            output.all &= job::complete(&self.editor.scene, &output);
                            if let Err(e) = output.relabel(job::labels(&self.editor.scene)) {
                                self.message = e;
                            }
                            if !output.all
                                && let Some(((revision, _), old)) = self.output.take()
                                && revision == job.revision.0
                            {
                                output.keep_other_plates(old);
                            }
                            self.notices.result(&self.editor.scene, job.revision.0, &output.warnings);
                            self.notices.clear_slice_checks();
                            self.preview.relist();
                            if !self.preview.external() && output.contains(self.editor.scene.current) {
                                self.home = false;
                                if let Err(e) = self.preview.sliced(&output, &self.editor) {
                                    self.message = e;
                                }
                            }
                            self.plugins.event("SlicingJobComplete", "");
                            self.editor.scene.show_real_towers(&output.towers);
                            self.view = None;
                            self.output = Some((job.revision, output));
                        }
                        Err(e) => self.notices.failed(e, job.revision.0),
                    }
                }
                self.job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => {
                self.message = "Slicing worker stopped".into();
                self.job = None;
            }
        }
        true
    }
    fn draw(&mut self, ctx: &Context, rs: Option<&RenderState>) {
        // egui-winit consumes Ctrl+V and only emits Paste for nonempty text.
        // Geometry is in the editor clipboard. Recover the missing shortcut from
        // the unmatched release, without synthesizing a paste into a text field.
        let paste_release = ctx.input(|i| {
            let mut missing = false;
            for event in &i.events {
                match event {
                    Event::Paste(_) => self.v_pressed = true,
                    Event::Key { key: Key::V, pressed, modifiers, .. } => {
                        if !pressed && !self.v_pressed && modifiers.command && !modifiers.shift && !modifiers.alt {
                            missing = true;
                        }
                        self.v_pressed = *pressed;
                    }
                    Event::WindowFocused(_) => self.v_pressed = false,
                    _ => {}
                }
            }
            missing
        });
        if ctx.input(|i| i.pointer.any_pressed() || !i.pointer.any_down()) {
            self.editor.end_drag();
        }
        ctx.set_visuals(look::Look::new(self.dark).visuals());
        if self.recovery_pending(ctx) {
            return;
        }
        self.file_input(ctx);
        #[cfg(unix)]
        self.poll_control(ctx);
        self.check_plate(ctx);
        if self.settings.profiles.modal.is_none()
            && self.settings.profiles.wizard.is_none()
            && !self.settings.profiles.tools.active()
            && !self.settings.profiles.flush
            && self.settings.profiles.mix.is_none()
            && self.settings.profiles.decompose.is_none()
            && self.settings.profiles.question.is_none()
            && self.settings.pending.is_none()
            && self.settings.preset_load.is_none()
            && self.settings.string_hell.is_none()
            && self.settings.code.is_none()
            && self.settings.plugin.is_none()
            && self.settings.colour.is_none()
            && self.settings.bed.is_none()
            && !ctx.wants_keyboard_input()
            && !panel::typing(ctx)
            && ctx.memory(|m| m.top_modal_layer().is_none())
            && self.prepare.pending.is_none()
            && self.prepare.dial.is_none()
            && !self.prepare.operation.as_ref().is_some_and(|(_, _, op)| op.asks())
            && !self.files.modal()
            && self.calibration.is_none()
            && !self.keys
            && !self.publish.open()
        {
            for (id, _, chord) in shortcuts().filter(|r| !r.2.is_empty()) {
                // `MainFrame::handle_global_shortcut`: the other keys belong to the canvas and the list of objects.
                if self.home && !global(id) && id != "reload_device_page" {
                    continue;
                }
                if id == "speed_dial" && !self.desktop.flag("enable_speed_dial") {
                    continue;
                }
                if self.prepare.brush.is_some() && !id.starts_with("paint_tool_") && !chord.contains("Ctrl") {
                    continue;
                }
                // Escape closes the open tool alone.
                if id == "deselect_all"
                    && (Popup::is_any_open(ctx)
                        || self.tool.is_some()
                        || self.prepare.operation.is_some()
                        || self.prepare.brush.is_some())
                {
                    continue;
                }
                if id == "toggle_auto_drop" && !self.prepare.object_focus {
                    continue;
                }
                if !self.enabled(id) {
                    continue;
                }
                let Some(key) = prepare::shortcut(chord) else { continue };
                if (id == "paste" && paste_release) || ctx.input(|i| {
                    i.events.iter().any(|event| {
                        matches!((id,event),("copy",Event::Copy)|("cut",Event::Cut)|("paste",Event::Paste(_))) ||
                        matches!(event,Event::Key{key:pressed,pressed:true,modifiers,..}
                        if *pressed==key && (id.starts_with("move_selection_")||modifiers.command==chord.contains("Ctrl"))
                        && (id.starts_with("move_selection_")||matches!(key,Key::Questionmark|Key::Plus)||modifiers.shift==chord.contains("Shift"))&&!modifiers.alt)
                    })
                }) {
                    if key==Key::Tab {ctx.memory_mut(|m|m.move_focus(FocusDirection::None));}
                    if id == "delete_selected" && self.delete_selected_ears()
                        || id == "select_all" && self.select_all_ears()
                    {
                        break;
                    }
                    if let Some((_, _, operations::Operation::Window(g))) = &mut self.prepare.operation
                        && (g.connector_key(id) || id == "delete_selected" && g.restart_measure())
                    {
                        break;
                    }
                    self.action(id, ctx);
                    break;
                }
            }
        }
        self.benchmark_step(ctx);
        self.poll_device(ctx);
        self.poll_fleet(ctx);
        self.keep_results();
        self.poll_job();
        self.connection_window(ctx);
        self.printer_ui(ctx);
        self.calibration_dialog(ctx);
        self.clone_dialog(ctx);
        self.top(ctx);
        self.preferences(ctx);
        self.desktop_frame(ctx);
        self.plugin_dialog(ctx);
        self.poll_requests(ctx);
        self.help_dialogs(ctx);
        if !self.home && !self.preview.external() && !self.prepare.collapsed {
            self.side(ctx);
        }
        let homepage = self.home && matches!(self.pages.selected, None | Some("Home"));
        // The Design tab, like the home page, goes to the edges of the window.
        let frame = if self.home && !homepage && self.pages.selected != Some("Design") {
            Frame::central_panel(&ctx.style())
        } else {
            Frame::NONE
        };
        CentralPanel::default().frame(frame).show(ctx, |ui| {
            if self.home {
                match self.pages.selected {
                    Some("Device") => self.device_page(ui),
                    Some("Calibration") => self.wizard_page(ui),
                    Some("Project") => self.project_page(ui),
                    Some("Design") => self.design_page(ui, rs),
                    Some("Multi-device") => self.multiple(ui),
                    _ => self.homepage(ui),
                }
            } else if self.preview.active {
                self.show_preview(ui, rs);
            } else {
                self.canvas(ui, rs);
            }
        });
        // The toolbar and the speed dial use these dialogs while the object list is hidden.
        let choice = std::mem::take(&mut self.prepare.tree.choice);
        if !self.home && !self.preview.active {
            self.tree_dialog(ctx, choice);
            self.list_dialog(ctx);
        }
        self.question_dialog(ctx);
        self.arrange_notices();
        self.tower_notices();
        self.nozzle_notice();
        self.check_plate(ctx);
        self.vendor_update_tick(ctx);
        self.cloud_tick(ctx);
        self.notifications(ctx);
        self.settings_dialogs(ctx);
        self.filament_dialogs(ctx);
        self.filament_grouping_dialog(ctx);
        self.daily_tips(ctx);
        self.modes_question(ctx);
        self.string_hell_question(ctx);
        self.profile_dialog(ctx);
        self.vendor_update_dialog(ctx);
        self.cloud_dialogs(ctx);
        self.preset_tools(ctx);
        self.flush_dialog(ctx);
        self.publish_dialog(ctx);
        self.shortcuts_dialog(ctx);
        self.file_dialogs(ctx, rs);
        self.operation_dialog(ctx);
        self.poll_edit(ctx);
        self.speed_dial(ctx);
        self.bed_shape(ctx);
        self.nozzle_count_dialog(ctx);
        self.ramming_dialog(ctx);
        self.purge_mode_dialog(ctx);
        self.check_plate(ctx);
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let start = std::time::Instant::now();
        self.draw(ctx, frame.wgpu_render_state());
        self.benchmark_dialog(ctx, start);
        self.statistics(ctx, start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_matches_camera_hpp() {
        for line in include_str!("zoom.tsv").lines() {
            let mut numbers = line.split_whitespace().map(|s| s.parse::<f64>().unwrap());
            let mut cam = camera::Camera { zoom: numbers.next().unwrap(), ..Default::default() };
            cam.wheel(numbers.next().unwrap(), 0.5);
            assert_eq!(cam.zoom, numbers.next().unwrap(), "{line}");
        }
    }
    #[test]
    fn model_paste_does_not_require_system_clipboard_text() {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        let v = |pressed| Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        let frame = |app: &mut App, events| {
            let input = RawInput { events, modifiers: Modifiers::COMMAND, ..Default::default() };
            let _ = ctx.run(input, |ctx| app.draw(ctx, None));
            app.editor.scene.model.objects.len()
        };
        assert_eq!(frame(&mut app, vec![Event::Copy]), 1);
        // egui-winit consumes Ctrl+V even when there is no text to paste.
        assert_eq!(frame(&mut app, vec![v(false)]), 2);
        assert_eq!(frame(&mut app, vec![Event::Paste("text".into())]), 3);
        assert_eq!(frame(&mut app, vec![v(false)]), 3);
        assert_eq!(frame(&mut app, vec![v(true), v(false)]), 4);
    }
    #[test]
    fn dropped_mesh_and_shortcuts() {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        let file =
            DroppedFile { path: Some("../../oracle/export/cases/s3913_29/20mm_cube.obj".into()), ..Default::default() };
        let _ = ctx.run(RawInput { dropped_files: vec![file], ..Default::default() }, |ctx| app.draw(ctx, None));
        assert!(app.message.is_empty(), "{}", app.message);
        let original = app.editor.scene.model.bounding_box_exact();
        assert_eq!(render::pick(&app.editor.scene, app.camera.matrix(V2::splat(600.)), V2::ZERO), Some(0));
        let key = |app: &mut App, key: Key, modifiers: Modifiers| {
            let events = [true, false]
                .map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers })
                .to_vec();
            let _ = ctx.run(RawInput { events, modifiers, ..Default::default() }, |ctx| app.draw(ctx, None));
            assert!(app.message.is_empty(), "{}", app.message);
        };
        key(&mut app, Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(app.editor.scene.model.bounding_box_exact().center()[0], original.center()[0] - 10.);
        key(&mut app, Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(app.editor.scene.model.bounding_box_exact().center()[0], original.center()[0] - 9.);
        for _ in 0..2 {
            key(&mut app, Key::Z, Modifiers::COMMAND);
        }
        key(&mut app, Key::Plus, Modifiers::NONE);
        assert_eq!(app.editor.scene.model.objects[0].instances.len(), 2);
        key(&mut app, Key::Minus, Modifiers::NONE);
        assert_eq!(app.editor.scene.model.objects[0].instances.len(), 1);
        key(&mut app, Key::E, Modifiers::COMMAND);
        assert!(app.prepare.labels);
        assert!(app.desktop.flag("show_labels"));
        assert!(app.desktop.dirty);
        for shown in [true, false] {
            app.desktop.dirty = false;
            key(&mut app, Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
            assert_eq!(app.prepare.collisions, shown);
            assert_eq!(app.desktop.flag("show_collision_volumes"), shown);
            assert!(app.desktop.dirty);
            assert!(app.desktop.flag("show_labels"));
        }
        key(&mut app, Key::Tab, Modifiers::SHIFT);
        assert!(app.prepare.collapsed && !app.preview.active);
        key(&mut app, Key::Tab, Modifiers::SHIFT);
        assert!(!app.prepare.collapsed);
        key(&mut app, Key::C, Modifiers::COMMAND);
        key(&mut app, Key::V, Modifiers::COMMAND);
        assert_eq!(app.editor.scene.model.objects.len(), 2);
        key(&mut app, Key::Z, Modifiers::COMMAND);
        assert_eq!(app.editor.scene.model.bounding_box_exact(), original);
        key(&mut app, Key::Y, Modifiers::COMMAND);
        key(&mut app, Key::A, Modifiers::NONE);
        let objects = &app.editor.scene.model.objects;
        assert_eq!(objects.len(), 2);
        assert_ne!(objects[0].bounding_box_exact().center(), objects[1].bounding_box_exact().center());
        key(&mut app, Key::Delete, Modifiers::NONE);
        assert_eq!(app.editor.scene.model.objects.len(), 1);
    }
}

#[cfg(test)]
mod editing {
    use super::*;
    #[test]
    fn stl_orientation_and_plates() {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s11_173/2x20x10.obj")).unwrap();
        let mesh = orca_mesh::TriangleMesh::new(orca_project::model_mesh(&e.scene.model));
        let path = std::env::temp_dir().join(format!("orca-gui-{}.stl", std::process::id()));
        let file = std::fs::File::create_new(&path).unwrap();
        orca_project::store_stl(&mesh, file, true).unwrap();
        e.command("add_plate").unwrap();
        let result = e.load(&path);
        std::fs::remove_file(path).unwrap();
        result.unwrap();
        assert_eq!(e.scene.plates.find_instance((1, 0)), Some(e.scene.current));
        let before = e.scene.model.objects[1].bounding_box_exact();
        e.command("orient").unwrap();
        e.command("undo").unwrap();
        assert_eq!(e.scene.model.objects[1].bounding_box_exact(), before);
        for tool in [Tool::Move, Tool::Rotate, Tool::Scale] {
            e.edit(|s| {
                s.transform(tool, 0, 30.);
                Ok(())
            })
            .unwrap();
            assert_ne!(e.scene.model.objects[1].bounding_box_exact(), before);
            e.command("undo").unwrap();
            assert_eq!(e.scene.model.objects[1].bounding_box_exact(), before);
        }
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;
    #[test]
    fn project_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.3mf");
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        e.command("arrange").unwrap();
        let bounds = e.scene.model.bounding_box_exact();
        job::save_new(&path, &e.scene.project().unwrap()).unwrap();
        assert!(job::save_new(&path, &[]).is_err());
        let mut reopened = Editor::default();
        reopened.load(&path).unwrap();
        assert_eq!(reopened.scene.model.bounding_box_exact(), bounds);
        assert_eq!(reopened.scene.plates.find_instance((0, 0)), Some(0));
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;
    #[test]
    fn pointer_drags_on_handles_undo_once() {
        let ctx = Context::default();
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        let start = app.editor.scene.model.bounding_box_exact();
        let frame = |app: &mut App, events| {
            let raw = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 820.))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| app.draw(ctx, None));
        };
        for (tool, id) in [
            (Tool::Move, Id::new(("axis", 0usize))),
            (Tool::Rotate, Id::new(("axis", 2usize))),
            (Tool::Scale, Id::new(("size", 1usize))),
            (Tool::Scale, Id::new(("size", 8usize))),
        ] {
            app.tool = Some(tool);
            frame(&mut app, vec![]);
            frame(&mut app, vec![]);
            let pos = ctx.read_response(id).expect("visible handle").rect.center();
            frame(&mut app, vec![Event::PointerMoved(pos)]);
            let button = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(&mut app, vec![button(pos, true)]);
            for dx in [12., 20., 31., 45.] {
                frame(&mut app, vec![Event::PointerMoved(pos + vec2(dx, 0.))]);
            }
            frame(&mut app, vec![button(pos + vec2(45., 0.), false)]);
            assert_ne!(app.editor.scene.model.bounding_box_exact(), start, "{pos}");
            app.editor.command("undo").unwrap();
            assert_eq!(app.editor.scene.model.bounding_box_exact(), start, "{pos}");
        }
    }
    #[test]
    fn drag_is_one_undo_record_even_after_history_limit() {
        let mut editor = Editor::default();
        editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        let original = editor.scene.model.bounding_box_exact();
        for tool in [Tool::Move, Tool::Rotate, Tool::Scale] {
            for _ in 0..90 {
                editor.transform(tool, 0, 0.25, true).unwrap();
            }
            editor.end_drag();
            let after = editor.scene.model.bounding_box_exact();
            assert_ne!(after, original);
            editor.command("undo").unwrap();
            assert_eq!(editor.scene.model.bounding_box_exact(), original);
            editor.command("redo").unwrap();
            assert_eq!(editor.scene.model.bounding_box_exact(), after);
            editor.command("undo").unwrap();
        }
        editor.command("undo").unwrap();
        assert!(editor.scene.model.objects.is_empty());
    }
}

#[test]
fn projection_follows_camera_preferences_and_manual_overrides() {
    let mut app = App::new(Path::new("."));
    let ctx = Context::default();
    app.desktop.config.settings["app"]["use_perspective_camera"] = true.into();
    app.action("view_top", &ctx);
    assert!(app.camera.perspective, "automatic projection defaults to off");
    app.desktop.config.settings["app"]["auto_perspective"] = true.into();
    app.action("view_front", &ctx);
    assert!(!app.camera.perspective);
    assert!(!app.desktop.flag("use_perspective_camera"));
    assert!(app.desktop.dirty);
    app.action("view_default", &ctx);
    assert_eq!((app.camera.yaw, app.camera.zenith, app.fit), (0., 45., Some(camera::Fit::Bed)));
    assert!(app.camera.perspective);
    assert!(app.desktop.flag("use_perspective_camera"));
    app.command("view_toggle_perspective", "", &ctx);
    app.action("view_default", &ctx);
    assert!(!app.camera.perspective, "manual orthographic choice is sticky");
    app.command("view_left", "", &ctx);
    app.command("view_iso", "", &ctx);
    assert!(app.camera.perspective);
}
