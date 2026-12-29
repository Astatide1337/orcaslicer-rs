//! Native MainFrame.cpp and Plater.cpp desktop entry.
#[cfg(any(windows, target_os = "linux", test))]
mod associations;
mod bed;
mod calibration;
mod camera;
mod desktop;
mod dialog;
mod fields;
mod filaments;
mod files;
mod job;
mod links;
mod logging;
mod migrate;
pub use links::is_link;
mod plugins;
mod preferences;
mod preview;
mod profiles;
mod render;
mod rules;
mod scene;
mod send;
mod settings;
mod sidebar;
mod update;
mod widgets;

use eframe::{egui::*, egui_wgpu::RenderState};
use glam::{Vec2 as V2, Vec3};
use orca_i18n::Language;
use scene::{Editor, Tool};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn run(root: &Path, inputs: &[String], data: &str) -> eframe::Result {
    let mut desktop = desktop::Desktop::default();
    if let Some(dir) = desktop::directory(data) {
        if cfg!(target_os = "linux") && data.is_empty() && Path::new("/.flatpak-info").exists() {
            migrate::flatpak(&dir).map_err(eframe::Error::AppCreation)?;
        }
        if !desktop.start(&dir, inputs).map_err(eframe::Error::AppCreation)? {
            return Ok(());
        }
    }
    let mut options = eframe::NativeOptions { depth_buffer: 24, viewport: desktop.viewport(), ..Default::default() };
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
            let mut fonts = FontDefinitions::default();
            for name in ["HarmonyOS_Sans_SC_Regular", "NanumGothic-Regular", "Sarabun-Medium"] {
                if let Ok(bytes) = std::fs::read(root.join(format!("fonts/{name}.ttf"))) {
                    fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                    fonts.families.entry(FontFamily::Proportional).or_default().push(name.into());
                }
            }
            cc.egui_ctx.set_fonts(fonts);
            let mut app = App::new(root);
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
                "OrcaSlicer {}\nOS: {} {}\nCPU: {}\nGPU: {}\nResources: {}\nConfiguration: {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                std::thread::available_parallelism().map_or(1, |n| n.get()),
                gpu,
                root.display(),
                app.desktop.path.as_deref().unwrap_or(Path::new("")).display()
            );
            app.preview.apply_preferences(&app.desktop);
            app.dark = app.desktop.flag("dark_color_mode");
            app.camera.perspective = app.desktop.flag("use_perspective_camera");
            if !app.desktop.text("language").is_empty() {
                app.cat = Language::load(root, app.desktop.text("language"))?;
            }
            app.home = inputs.is_empty() && app.desktop.text("default_page") == "0";
            let startup_error = app.start_profiles().err().map(|e| e.to_string());
            for path in inputs {
                app.load(Path::new(path));
            }
            if let Some(e) = startup_error {
                app.message = format!("{e} {}", app.message);
            }
            Ok(Box::new(app))
        }),
    )
}

fn shortcuts() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    include_str!("shortcuts.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        Some((fields.next()?, fields.next()?, fields.nth(1).unwrap_or_default()))
    })
}
struct App {
    plugins: plugins::Plugins,
    desktop: desktop::Desktop,
    requests: links::Requests,
    root: PathBuf,
    icons: HashMap<String, ImageSource<'static>>,
    languages: Vec<(&'static str, &'static str)>,
    cat: Language,
    editor: Editor,
    job: Option<job::Job>,
    output: Option<((u64, usize), job::Output)>,
    settings: settings::Settings,
    camera: camera::Camera,
    view: Option<Arc<render::View>>,
    fit: bool,
    previous_fit: Option<f64>,
    tool: Tool,
    dark: bool,
    calibration: Option<calibration::Dialog>,
    printers: send::Printers,
    preview: preview::Tab,
    home: bool,
    keys: bool,
    files: files::Files,
    message: String,
}
impl App {
    fn new(root: &Path) -> Self {
        let languages = orca_i18n::available(root);
        let cat = Language::load(root, &orca_i18n::system()).unwrap_or_else(|_| Language::load(root, "en").unwrap());
        Self {
            plugins: Default::default(),
            desktop: Default::default(),
            requests: Default::default(),
            root: root.to_owned(),
            icons: Default::default(),
            languages,
            cat,
            editor: Editor::default(),
            job: None,
            output: None,
            settings: settings::Settings::new(root),
            camera: Default::default(),
            view: None,
            fit: true,
            previous_fit: None,
            tool: Tool::Move,
            dark: false,
            calibration: None,
            printers: Default::default(),
            preview: Default::default(),
            home: false,
            keys: false,
            files: Default::default(),
            message: String::new(),
        }
    }
    fn tr(&self, msg: &str) -> String {
        self.cat.tr(msg).to_owned()
    }
    fn icon(&mut self, name: &str) -> Option<Image<'static>> {
        if !self.icons.contains_key(name) {
            let bytes = std::fs::read(self.root.join(format!("images/{name}.svg"))).ok()?;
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
        if name.ends_with(".gcode") || name.ends_with(".gcode.3mf") {
            match self.preview.open(path) {
                Ok(()) => {
                    self.home = false;
                    self.message.clear();
                }
                Err(e) => self.message = e,
            }
            return;
        }
        let previous = self.editor.scene.original.clone();
        match self.editor.load_project(path, self.desktop.text("project_load_behaviour") == "load_geometry_only") {
            Ok(()) => {
                self.home = false;
                self.desktop.log("Model opened");
                self.preview.leave_file();
                self.fit = true;
                self.message.clear();
                if self
                    .editor
                    .scene
                    .original
                    .as_ref()
                    .is_some_and(|p| previous.as_ref().is_none_or(|old| !Arc::ptr_eq(p, old)))
                {
                    self.plugins.event("ProjectOpened", &path.to_string_lossy());
                    self.editor.clear_history();
                    if !self.desktop.is_backup(path) {
                        self.remember_project(path);
                    } else {
                        self.files.project = None;
                    }
                    if let Err(error) = self.settings.project(&self.root, &mut self.editor.scene) {
                        self.message = error.to_string();
                    }
                } else {
                    self.plugins.event("ObjectAdded", &path.to_string_lossy());
                    self.desktop.remember(path);
                }
            }
            Err(e) => {
                self.desktop.record("error", &e);
                self.message = format!("{} — {e}", path.display());
            }
        }
    }
    fn enabled(&self, id: &str) -> bool {
        if self.editor.scene.calibration.is_some()
            && matches!(
                id,
                "slice_all" | "add_plate" | "save_project" | "save_project_as" | "import_model" | "export_archive"
            )
        {
            return false;
        }
        if id == "print_plate" {
            return self.can_send();
        }
        if id == "print_host_queue" {
            return true;
        }
        if self.preview.external()
            && matches!(
                id,
                "slice_plate"
                    | "slice_all"
                    | "export_sliced_file"
                    | "export_archive"
                    | "export_stl"
                    | "export_config"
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
            return self.job.is_none() && !self.editor.scene.model.objects.is_empty();
        }
        if matches!(id, "export_sliced_file" | "export_archive") {
            return self
                .output
                .as_ref()
                .is_some_and(|o| o.0.0 == self.editor.revision && o.1.contains(self.editor.scene.current));
        }
        if matches!(id, "save_project" | "save_project_as" | "export_stl" | "export_config") {
            return !self.editor.scene.model.objects.is_empty();
        }
        matches!(
            id,
            "preferences"
                | "search"
                | "open_project"
                | "import_model"
                | "keyboard_shortcuts"
                | "quit"
                | "zoom_in"
                | "zoom_out"
        ) || id.starts_with("view_")
            || self.editor.enabled(id)
    }
    fn action(&mut self, id: &'static str, ctx: &Context) {
        match id {
            "print_host_queue" => self.queue(),
            "print_plate" => self.print(),
            "quit" => self.request(files::Next::Close, ctx),
            "new_project" => self.request(files::Next::New, ctx),
            "search" => {
                self.home = false;
                self.settings.focus_search = true;
            }
            "preferences" => self.desktop.preferences = true,
            "keyboard_shortcuts" => self.keys = true,
            "slice_plate" | "slice_all" => match std::env::current_exe() {
                Ok(exe) => {
                    self.output = None;
                    let mut snapshot = self.editor.scene.clone();
                    if let Err(err) = self.plugins.prepare_slice(&mut snapshot.config) {
                        self.message = err;
                        return;
                    }
                    self.job = Some(job::Job::start(snapshot, self.editor.revision, exe, id == "slice_all"));
                    self.message.clear();
                }
                Err(e) => self.message = e.to_string(),
            },
            "open_project" | "import_model" => match dialog::open() {
                Ok(paths) => self.import_paths(paths, ctx),
                Err(e) => self.message = e,
            },
            "save_project" | "save_project_as" | "export_sliced_file" => {
                if let Err(e) = self.save_file(id) {
                    self.message = e;
                }
            }
            "gizmo_move" => self.tool = Tool::Move,
            "gizmo_rotate" => self.tool = Tool::Rotate,
            "gizmo_scale" => self.tool = Tool::Scale,
            "zoom_in" | "zoom_out" => self.camera.wheel(if id == "zoom_in" { 1. } else { -1. }, 0.01),
            key if key.starts_with("view_") => {
                self.camera.view(key);
                self.fit = true;
            }
            _ => {
                let current = self.editor.scene.current;
                match self.editor.command(id) {
                    Ok(()) => {
                        self.fit |= current != self.editor.scene.current || matches!(id, "new_project" | "arrange");
                        self.home = false;
                        self.preview.leave_file();
                        self.message.clear();
                        if matches!(id, "undo" | "redo" | "new_project")
                            && let Err(e) = self.settings.project(&self.root, &mut self.editor.scene)
                        {
                            self.message = e.to_string();
                        }
                    }
                    Err(e) => self.message = e,
                }
            }
        }
    }
    fn menu(&mut self, ui: &mut Ui, title: &str, ids: &[&str]) {
        ui.menu_button(
            if title == "Edit" { self.cat.context("Menu", title).to_owned() } else { self.tr(title) },
            |ui| {
                for &id in ids {
                    if let Some((id, label, key)) = shortcuts().find(|row| row.0 == id)
                        && ui.add_enabled(self.enabled(id), Button::new(self.tr(label)).shortcut_text(key)).clicked()
                    {
                        self.action(id, ui.ctx());
                        ui.close();
                    }
                }
                if title == "Help" {
                    if ui.button(self.tr("Plugins")).clicked() {
                        self.open_plugins();
                        ui.close();
                    }
                    #[cfg(target_os = "linux")]
                    if ui.button(self.tr("Desktop Integration")).clicked() {
                        self.desktop.integration = true;
                        ui.close();
                    }
                    if ui.button(self.tr("Check for Updates")).clicked() {
                        self.update_check();
                        ui.close();
                    }
                    if ui.button(self.tr("About OrcaSlicer")).clicked() {
                        self.desktop.about = true;
                        ui.close();
                    }
                    if ui.button(self.tr("System Info")).clicked() {
                        self.desktop.info = true;
                        ui.close();
                    }
                }
                if title == "File" {
                    self.file_menu(ui);
                }
                if title == "View" {
                    if ui.checkbox(&mut self.camera.perspective, self.cat.tr("Perspective")).changed() {
                        self.desktop.config.settings["app"]["use_perspective_camera"] = self.camera.perspective.into();
                        self.desktop.dirty = true;
                    }
                    if !cfg!(windows) && ui.checkbox(&mut self.dark, self.cat.tr("Enable dark Mode")).changed() {
                        self.desktop.config.settings["app"]["dark_color_mode"] = u8::from(self.dark).to_string().into();
                        self.desktop.dirty = true;
                    }
                }
            },
        );
    }
    fn top(&mut self, ctx: &Context) {
        TopBottomPanel::top("menu").show(ctx, |ui| {
            MenuBar::new().ui(ui, |ui| {
                self.menu(
                    ui,
                    "File",
                    &[
                        "new_project",
                        "open_project",
                        "import_model",
                        "save_project",
                        "save_project_as",
                        "export_sliced_file",
                        "print_plate",
                        "print_host_queue",
                        "quit",
                    ],
                );
                self.menu(
                    ui,
                    "Edit",
                    &["undo", "redo", "cut", "copy", "paste", "delete_selected", "delete_all", "select_all"],
                );
                self.menu(
                    ui,
                    "View",
                    &[
                        "view_default",
                        "view_top",
                        "view_bottom",
                        "view_front",
                        "view_rear",
                        "view_left",
                        "view_right",
                        "view_plate",
                        "zoom_in",
                        "zoom_out",
                    ],
                );
                if ui.button(self.tr("Preferences")).clicked() {
                    self.desktop.preferences = true;
                }
                self.calibration_menu(ui);
                self.menu(ui, "Help", &["keyboard_shortcuts"]);
            });
        });
        let bg = if self.dark { Color32::from_rgb(45, 45, 48) } else { Color32::from_rgb(59, 68, 70) };
        TopBottomPanel::top("tabs").frame(Frame::NONE.fill(bg).inner_margin(5)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, icon) in std::iter::once(("Home", "tab_home_active")).chain(
                    include_str!("tabs.tsv")
                        .lines()
                        .filter_map(|l| l.split_once('\t'))
                        .filter(|(n, _)| !matches!(*n, "Design" | "Multi-device" | "Device (Web)")),
                ) {
                    let active = if self.home {
                        "Home"
                    } else if self.preview.active {
                        "Preview"
                    } else {
                        "Prepare"
                    };
                    let mut b = Button::opt_image_and_text(
                        self.icon(icon),
                        Some(RichText::new(self.tr(name)).color(Color32::WHITE).size(15.).into()),
                    )
                    .min_size(vec2(108., 34.))
                    .frame(name == active);
                    if name == active {
                        b = b.fill(ui.visuals().selection.bg_fill);
                    }
                    if ui.add_enabled(matches!(name, "Home" | "Prepare" | "Preview" | "Device"), b).clicked() {
                        if name == "Device" {
                            self.device(ctx);
                            continue;
                        }
                        self.home = name == "Home";
                        self.preview.active = name == "Preview";
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (id, label) in [
                        if self.enabled("export_sliced_file") {
                            ("export_sliced_file", "Export G-code")
                        } else {
                            ("print_plate", "Print plate")
                        },
                        ("slice_plate", "Slice plate"),
                        ("slice_all", "Slice all"),
                    ] {
                        if ui
                            .add_enabled(self.enabled(id), Button::new(self.tr(label)).min_size(vec2(105., 32.)))
                            .clicked()
                        {
                            self.action(id, ctx);
                        }
                    }
                    self.printer_buttons(ui);
                });
            });
        });
    }
    fn side(&mut self, ctx: &Context) {
        SidePanel::left("sidebar").default_width(345.).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for i in 0..self.editor.scene.plates.plates.len() {
                    if ui
                        .selectable_label(self.editor.scene.current == i, format!("{} {}", self.tr("Plate"), i + 1))
                        .clicked()
                    {
                        self.editor.scene.current = i;
                        self.fit = true;
                    }
                }
                if ui
                    .add_enabled(self.enabled("add_plate"), Button::new("+"))
                    .on_hover_text(self.tr("Add plate"))
                    .clicked()
                {
                    self.action("add_plate", ctx);
                }
            });
            ui.separator();
            ui.strong(self.tr("Objects"));
            ScrollArea::vertical().max_height(200.).show(ui, |ui| {
                let s = &mut self.editor.scene;
                for (i, o) in s.model.objects.iter().enumerate() {
                    if ui.selectable_label(s.selected.contains(&i), &o.name).clicked() {
                        if !ui.input(|i| i.modifiers.command) {
                            s.selected.clear();
                        }
                        if !s.selected.insert(i) {
                            s.selected.remove(&i);
                        }
                        self.view = None;
                    }
                }
            });
            ui.separator();
            if !self.editor.scene.selected.is_empty() {
                let tool = self.tool;
                ui.strong(self.tr(match tool {
                    Tool::Move => "Move",
                    Tool::Rotate => "Rotate",
                    Tool::Scale => "Scale",
                }));
                for (axis, label) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let i = *self.editor.scene.selected.first().unwrap();
                    let Some(inst) = self.editor.scene.model.objects[i].instances.first() else { continue };
                    let t = inst.transform;
                    let Some(d) = t.decompose() else { continue };
                    let (v, unit) = match tool {
                        Tool::Move if self.desktop.flag("use_inches") => (t.offset()[axis] / 25.4, " in"),
                        Tool::Move => (t.offset()[axis], " mm"),
                        Tool::Rotate => (d.angles()[axis].to_degrees(), "°"),
                        Tool::Scale => (d.scaling_factor()[axis] * 100., "%"),
                    };
                    let mut next = v;
                    let response =
                        ui.add(DragValue::new(&mut next).speed(0.2).prefix(format!("{label}   ")).suffix(unit));
                    if response.changed()
                        && let Err(e) = self.editor.transform(
                            tool,
                            axis,
                            (next - v) * if unit == " in" { 25.4 } else { 1. },
                            response.dragged(),
                        )
                    {
                        self.message = e;
                    }
                }
            }
            ui.separator();
            self.settings_panel(ui);
        });
    }

    fn canvas(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        ui.horizontal_wrapped(|ui| {
            for (id, name, icon) in [
                ("import_model", "Add", "open"),
                ("add_plate", "Add plate", "add_plate"),
                ("orient", "Auto orientation", "orient"),
                ("arrange", "Arrange", "arrange"),
                ("gizmo_move", "Move", "move"),
                ("gizmo_rotate", "Rotate", "rotate"),
                ("gizmo_scale", "Scale", "scale"),
            ] {
                let image = self.icon(&format!("toolbar_{icon}{}", if self.dark { "_dark" } else { "" }));
                if ui
                    .add_enabled(
                        self.enabled(id),
                        Button::opt_image_and_text(image, Some(self.tr(name).into())).min_size(vec2(0., 32.)),
                    )
                    .clicked()
                {
                    self.action(id, ui.ctx());
                }
            }
        });
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if rect.width() < 1. || rect.height() < 1. {
            return;
        }
        let scene = &mut self.editor.scene;
        let cam = &mut self.camera;
        cam.navigate(ui, &r, scene, &mut self.fit, &mut self.previous_fit, &self.desktop);
        let m = cam.matrix(V2::new(rect.width(), rect.height()));
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            if !ui.input(|i| i.modifiers.command) {
                scene.selected.clear();
            }
            if let Some(i) = render::pick(scene, m, V2::new(2. * p.x, -2. * p.y))
                && !scene.selected.insert(i)
            {
                scene.selected.remove(&i);
            }
            self.view = None;
        }
        ui.painter().rect_filled(
            rect,
            0.,
            if self.dark { Color32::from_gray(55) } else { Color32::from_rgb(230, 234, 236) },
        );
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                self.view = Some(Arc::new(render::View::new(rs, scene, self.editor.revision)));
            }
            if let Some(view) = &self.view {
                view.paint(rs, ui.painter(), rect, m);
            }
        }
        if let Some(&i) = scene.selected.first() {
            let center = Vec3::from_array(scene.model.objects[i].bounding_box_exact().center().map(|x| x as f32));
            let project = |p| {
                let q = m.project_point3(p);
                rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
            };
            let start = project(center);
            let mut edit = None;
            for (axis, color) in [Color32::RED, Color32::from_rgb(29, 165, 65), Color32::BLUE].into_iter().enumerate() {
                let direction = project(center + Vec3::AXES[axis]) - start;
                if direction.length() < 0.05 {
                    continue;
                }
                let unit = direction.normalized();
                let end = start + unit * 72.;
                let handle =
                    ui.interact(Rect::from_center_size(end, Vec2::splat(20.)), Id::new(("axis", axis)), Sense::drag());
                let painter = ui.painter_at(rect);
                painter.line_segment([start, end], Stroke::new(2., color));
                match self.tool {
                    Tool::Move => painter.arrow(end - unit * 18., unit * 18., Stroke::new(3., color)),
                    Tool::Rotate => {
                        painter.circle_stroke(end, 7., Stroke::new(3., color));
                    }
                    Tool::Scale => {
                        painter.rect_filled(Rect::from_center_size(end, Vec2::splat(13.)), 1., color);
                    }
                }
                if handle.dragged() {
                    let scale = if self.tool == Tool::Move { direction.length() } else { 1. };
                    edit = Some((axis, (handle.drag_delta().dot(unit) / scale) as f64));
                }
            }
            if let Some((axis, delta)) = edit
                && let Err(e) = self.editor.transform(self.tool, axis, delta, true)
            {
                self.message = e;
            }
        }
    }
    fn poll_job(&mut self) {
        let Some(job) = &mut self.job else { return };
        match job.events.try_recv() {
            Ok(job::Event::Lifecycle(name)) => self.plugins.event(&name, ""),
            Ok(job::Event::Slicing) => {
                self.plugins.event("SliceStarted", "");
                job.progress = Some((1, 0, "Slicing".into()));
            }
            Ok(job::Event::Progress(n, p, msg)) => job.progress = Some((n, p, msg)),
            Ok(job::Event::Done(result)) => {
                if job.revision.0 != self.editor.revision {
                    self.message = "Plate changed. Slice again.".into();
                } else {
                    match result {
                        Ok(output) => {
                            self.message = format!("Slicing complete\n{}", output.warnings);
                            if !self.preview.external() && output.contains(self.editor.scene.current) {
                                self.home = false;
                                if let Err(e) = self.preview.sliced(&output, &self.editor) {
                                    self.message = e;
                                }
                            }
                            self.plugins.event("SlicingJobComplete", "");
                            self.output = Some((job.revision, output));
                        }
                        Err(e) => self.message = e,
                    }
                }
                self.job = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(_) => {
                self.message = "Slicing worker stopped".into();
                self.job = None;
            }
        }
    }
    fn draw(&mut self, ctx: &Context, rs: Option<&RenderState>) {
        if ctx.input(|i| i.pointer.any_pressed() || !i.pointer.any_down()) {
            self.editor.end_drag();
        }
        let mut visuals = if self.dark { Visuals::dark() } else { Visuals::light() };
        visuals.selection.bg_fill =
            if self.dark { Color32::from_rgb(0, 103, 91) } else { Color32::from_rgb(0, 150, 136) };
        // StateColor.cpp light/dark pairs.
        let pair = |light, dark| if self.dark { dark } else { light };
        visuals.widgets.inactive.bg_fill = pair(Color32::from_rgb(223, 223, 223), Color32::from_rgb(62, 62, 69));
        visuals.widgets.hovered.bg_fill = pair(Color32::from_rgb(212, 212, 212), Color32::from_rgb(77, 77, 84));
        visuals.widgets.inactive.weak_bg_fill = visuals.widgets.inactive.bg_fill;
        visuals.widgets.hovered.weak_bg_fill = visuals.widgets.hovered.bg_fill;
        visuals.widgets.inactive.fg_stroke.color =
            pair(Color32::from_rgb(38, 46, 48), Color32::from_rgb(239, 239, 240));
        visuals.hyperlink_color = pair(Color32::from_rgb(31, 142, 234), Color32::from_rgb(39, 120, 210));
        visuals.error_fg_color = pair(Color32::from_rgb(208, 27, 27), Color32::from_rgb(187, 42, 58));
        visuals.warn_fg_color = pair(Color32::from_rgb(255, 111, 0), Color32::from_rgb(209, 91, 0));
        visuals.selection.stroke.color = Color32::WHITE;
        visuals.panel_fill = if self.dark { Color32::from_rgb(45, 45, 49) } else { Color32::WHITE };
        ctx.set_visuals(visuals);
        self.file_input(ctx);
        if self.settings.profiles.modal.is_none()
            && self.settings.profiles.wizard.is_none()
            && !self.settings.profiles.flush
            && self.settings.pending.is_none()
            && self.settings.code.is_none()
            && !ctx.wants_keyboard_input()
            && !self.files.modal()
            && !self.keys
        {
            if self.desktop.flag("enable_speed_dial")
                && ctx.input(|i| i.key_pressed(Key::Space) && i.modifiers.is_none())
            {
                self.desktop.speed_dial = true;
                self.desktop.filter.clear();
            }
            if !self.home && ctx.input(|i| i.key_pressed(Key::Tab)) {
                self.preview.active = !self.preview.active;
            }
            for (id, _, chord) in shortcuts().filter(|r| !r.2.is_empty()) {
                if !self.enabled(id) {
                    continue;
                }
                let key = chord.rsplit('+').next().unwrap_or_default();
                let Some(key) = Key::from_name(if key == "DELETE" { "Delete" } else { key }) else { continue };
                if ctx.input(|i| {
                    i.events.iter().any(|event| {
                        matches!(event,Event::Key{key:pressed,pressed:true,modifiers,..}
                        if *pressed==key && modifiers.command==chord.contains("Ctrl")
                        && (key==Key::Questionmark||modifiers.shift==chord.contains("Shift"))&&!modifiers.alt)
                    })
                }) {
                    self.action(id, ctx);
                    break;
                }
            }
        }
        self.poll_job();
        self.printer_ui(ctx);
        self.calibration_dialog(ctx);
        self.top(ctx);
        self.preferences(ctx);
        self.speed_dial(ctx);
        self.desktop_frame(ctx);
        self.plugin_dialog(ctx);
        self.poll_requests(ctx);
        if let Some(job) = &self.job {
            TopBottomPanel::bottom("progress").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.editor.scene.calibration.is_none() && ui.button(self.tr("Cancel")).clicked() {
                        job.cancel();
                    }
                    if let Some((n, p, msg)) = &job.progress {
                        ui.add(ProgressBar::new(*p as f32 / 100.).desired_width(200.).show_percentage());
                        ui.label(format!("{} {n} · {}", self.tr("Plate"), self.tr(msg)));
                    } else {
                        ui.spinner();
                        ui.label(self.tr("Preparing project…"));
                    }
                });
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
        if !self.message.is_empty() {
            TopBottomPanel::bottom("message").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("×").clicked() {
                        self.message.clear();
                    }
                    ui.label(self.message.split('\n').map(|line| self.cat.tr(line)).collect::<Vec<_>>().join("\n"));
                });
            });
        }
        if !self.home && !self.preview.external() {
            self.side(ctx);
        }
        CentralPanel::default().show(ctx, |ui| {
            if self.home {
                ui.vertical_centered(|ui| {
                    ui.add_space(60.);
                    ui.heading("OrcaSlicer");
                    for (id, label) in [("new_project", "New Project"), ("open_project", "Open Project")] {
                        if ui.button(self.tr(label)).clicked() {
                            self.action(id, ctx);
                        }
                    }
                });
            } else if self.preview.active {
                self.show_preview(ui, rs);
            } else {
                self.canvas(ui, rs);
            }
        });
        self.settings_dialogs(ctx);
        self.profile_dialog(ctx);
        self.flush_dialog(ctx);
        let mut open = self.keys;
        Window::new(self.tr("Keyboard Shortcuts")).open(&mut open).vscroll(true).show(ctx, |ui| {
            Grid::new("keys").striped(true).show(ui, |ui| {
                for (id, name, key) in shortcuts() {
                    ui.add_enabled(self.enabled(id), Label::new(self.tr(name)));
                    ui.monospace(key);
                    ui.end_row();
                }
            });
        });
        self.keys = open;
        self.file_dialogs(ctx);
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let start = std::time::Instant::now();
        self.draw(ctx, frame.wgpu_render_state());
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
    fn pointer_drags_on_value_and_axis_undo_once() {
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
        for pos in [pos2(40., 171.), pos2(871., 402.)] {
            frame(&mut app, vec![]);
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
