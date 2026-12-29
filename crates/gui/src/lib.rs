//! Native MainFrame.cpp and Plater.cpp desktop entry.
mod bed;
mod calibration;
mod camera;
mod dialog;
mod fields;
mod filaments;
mod files;
mod job;
mod operations;
mod painting;
mod prepare;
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
    let options = eframe::NativeOptions {
        depth_buffer: 24,
        viewport: ViewportBuilder::default().with_inner_size([1280., 820.]),
        ..Default::default()
    };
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
            let startup_error = app.start_profiles(data).err().map(|e| e.to_string());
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
    prepare: prepare::Prepare,
    message: String,
}
impl App {
    fn new(root: &Path) -> Self {
        let languages = orca_i18n::available(root);
        let cat = Language::load(root, &orca_i18n::system()).unwrap_or_else(|_| Language::load(root, "en").unwrap());
        Self {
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
            prepare: Default::default(),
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
        match self.editor.load(path) {
            Ok(()) => {
                self.home = false;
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
                    self.editor.clear_history();
                    self.remember_project(path);
                    if let Err(error) = self.settings.project(&self.root, &mut self.editor.scene) {
                        self.message = error.to_string();
                    }
                }
            }
            Err(e) => self.message = format!("{} — {e}", path.display()),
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
        if id.starts_with("paint_tool_") {
            return self.prepare.brush.is_some() && !self.home && !self.preview.active;
        }
        if id == "gizmo_measure" {
            return !self.home && !self.preview.active && !self.editor.scene.model.objects.is_empty();
        }
        if matches!(
            id,
            "gizmo_fdm_supports"
                | "gizmo_seam"
                | "gizmo_mmu_segmentation"
                | "gizmo_fuzzy_skin"
                | "gizmo_cut"
                | "gizmo_flatten"
                | "gizmo_brim_ears"
        ) {
            let s = &self.editor.scene;
            return !self.home
                && !self.preview.active
                && s.calibration.is_none()
                && s.selected.len() == 1
                && s.model.objects[*s.selected.first().unwrap()].instances.len() == 1;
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
            "search" | "open_project" | "import_model" | "keyboard_shortcuts" | "quit" | "zoom_in" | "zoom_out"
        ) || id.starts_with("view_")
            || self.editor.enabled(id)
    }
    fn action(&mut self, id: &'static str, ctx: &Context) {
        if id.starts_with("gizmo_") {
            self.prepare.brush = None;
            self.prepare.measure = None;
            self.view = None;
        }
        match id {
            "gizmo_measure" => self.prepare.measure = Some(Vec::new()),
            "gizmo_fdm_supports" | "gizmo_seam" | "gizmo_mmu_segmentation" | "gizmo_fuzzy_skin" => {
                self.prepare.brush = Some(painting::Brush::new(id))
            }
            key if key.starts_with("paint_tool_") => {
                if let Some(brush) = &mut self.prepare.brush {
                    brush.kind = key;
                }
            }
            "gizmo_cut" | "gizmo_flatten" | "gizmo_brim_ears" => self.begin_operation(id),
            "speed_dial" => self.prepare.search = Some(String::new()),
            "preferences" => self.prepare.preferences = true,
            "show_wireframe" => {
                self.prepare.wireframe = !self.prepare.wireframe;
                self.view = None;
            }
            "switch_view" => self.preview.active = !self.preview.active,
            "go_to_home" | "go_to_prepare" | "go_to_preview" | "tab_next" | "tab_previous" => {
                let tab = if self.home {
                    0
                } else if self.preview.active {
                    2
                } else {
                    1
                };
                let next = match id {
                    "go_to_home" => 0,
                    "go_to_prepare" => 1,
                    "go_to_preview" => 2,
                    "tab_next" => (tab + 1) % 3,
                    _ => (tab + 2) % 3,
                };
                self.home = next == 0;
                self.preview.active = next == 2;
            }
            "show_labels" => self.prepare.labels = !self.prepare.labels,
            "collapse_sidebar" => self.prepare.collapsed = !self.prepare.collapsed,
            "print_host_queue" => self.queue(),
            "print_plate" => self.print(),
            "quit" => self.request(files::Next::Close, ctx),
            "new_project" => self.request(files::Next::New, ctx),
            "search" => {
                self.home = false;
                self.settings.focus_search = true;
            }
            "keyboard_shortcuts" => self.keys = true,
            "slice_plate" | "slice_all" => match std::env::current_exe() {
                Ok(exe) => {
                    self.output = None;
                    self.job =
                        Some(job::Job::start(self.editor.scene.clone(), self.editor.revision, exe, id == "slice_all"));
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
                    for &i in &scene.selected {
                        scene.model.objects[i].translate_instances(d);
                    }
                    Ok(())
                }) {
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
                        self.view = None;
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
                if title == "File" {
                    self.file_menu(ui);
                }
                if title == "View" {
                    ui.checkbox(&mut self.camera.perspective, self.cat.tr("Perspective"));
                    ui.checkbox(&mut self.prepare.zoom_to_mouse, self.cat.tr("Zoom to mouse position"));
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
                    &[
                        "undo",
                        "redo",
                        "cut",
                        "copy",
                        "paste",
                        "delete_selected",
                        "delete_all",
                        "select_all",
                        "gizmo_cut",
                        "gizmo_flatten",
                        "gizmo_brim_ears",
                        "gizmo_measure",
                        "gizmo_fdm_supports",
                        "gizmo_seam",
                        "gizmo_mmu_segmentation",
                        "gizmo_fuzzy_skin",
                        "speed_dial",
                    ],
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
                ui.menu_button(self.tr("Preferences"), |ui| {
                    let dark = self.tr("Enable dark Mode");
                    ui.checkbox(&mut self.dark, dark);
                    for &(lang, name) in &self.languages {
                        if ui.selectable_label(self.cat.code == lang, name).clicked() {
                            match Language::load(&self.root, lang) {
                                Ok(cat) => self.cat = cat,
                                Err(e) => self.message = e,
                            }
                            ui.close();
                        }
                    }
                });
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
                        self.editor.scene.selected.clear();
                        self.view = None;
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
                for (id, label) in
                    [("arrange_plate", "Arrange"), ("orient_plate", "Auto orient"), ("delete_plate", "Delete plate")]
                {
                    if ui.add_enabled(self.enabled(id), Button::new(self.tr(label))).clicked() {
                        self.action(id, ctx);
                    }
                }
            });
            ui.separator();
            ui.strong(self.tr("Objects"));
            self.objects(ui);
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
                        Tool::Move => (t.offset()[axis], " mm"),
                        Tool::Rotate => (d.angles()[axis].to_degrees(), "°"),
                        Tool::Scale => (d.scaling_factor()[axis] * 100., "%"),
                    };
                    let mut next = v;
                    let response =
                        ui.add(DragValue::new(&mut next).speed(0.2).prefix(format!("{label}   ")).suffix(unit));
                    #[cfg(test)]
                    if axis == 0 {
                        self.prepare.x_field = Some(response.id);
                    }
                    if response.changed()
                        && let Err(e) = self.editor.transform(tool, axis, next - v, response.dragged())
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
        self.brush_bar(ui);
        if self.prepare.measure.is_some()
            && (ui.input(|i| i.key_pressed(Key::Escape)) || ui.button(self.tr("Done")).clicked())
        {
            self.prepare.measure = None;
        }
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if rect.width() < 1. || rect.height() < 1. {
            return;
        }
        let scene = &mut self.editor.scene;
        let [w, h, _] = scene.plates.size;
        let size = V2::new(rect.width(), rect.height());
        let fit = self.camera.fit_box(size, Vec3::new(w as f32, h as f32, 0.));
        let cam = &mut self.camera;
        if self.fit {
            cam.target = Vec3::from_array(scene.center().map(|x| x as f32));
            cam.zoom = fit;
            self.fit = false;
        } else if let Some(previous) = self.previous_fit {
            // Preserve the user's zoom relative to the available canvas when
            // translated labels wrap or the sidebar is resized.
            cam.zoom *= fit / previous;
        }
        self.previous_fit = Some(fit);
        let d = r.drag_delta();
        if self.prepare.brush.is_none() && r.drag_started_by(PointerButton::Primary) && ui.input(|i| i.modifiers.shift)
        {
            self.prepare.start = ui.input(|i| i.pointer.press_origin());
        }
        if self.prepare.brush.is_none() && self.prepare.start.is_none() && r.dragged_by(PointerButton::Primary) {
            cam.yaw += d.x * 0.5;
            cam.zenith = (cam.zenith + d.y * 0.5).clamp(0., 180.);
        } else if self.prepare.start.is_none()
            && (r.dragged_by(PointerButton::Middle) || self.prepare.brush.is_none() && r.dragged())
        {
            cam.pan(d.x, d.y);
        }
        if r.hovered() {
            let offset = if self.prepare.zoom_to_mouse {
                r.hover_pos().unwrap_or(rect.center()) - rect.center()
            } else {
                Vec2::ZERO
            };
            cam.wheel_at(ui.input(|i| i.raw_scroll_delta.y) as f64 / 40., 0.2 * fit, V2::new(offset.x, offset.y));
        }
        let m = cam.matrix(V2::new(rect.width(), rect.height()));
        if let Some(brush) = &self.prepare.brush {
            if (r.clicked()
                || r.secondary_clicked()
                || r.dragged_by(PointerButton::Primary)
                || r.dragged_by(PointerButton::Secondary))
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                if let Some(hit) = painting::hit(scene, m, V2::new(2. * p.x, -2. * p.y))
                    && scene.selected.contains(&hit.object)
                {
                    let erase = ui.input(|i| i.modifiers.shift);
                    let secondary = r.secondary_clicked() || r.dragged_by(PointerButton::Secondary);
                    if let Err(e) = self.editor.stroke(r.dragged(), |s| brush.apply(s, hit, erase, secondary)) {
                        self.message = e;
                    }
                }
            }
        } else if let Some(points) = self.prepare.measure.as_mut() {
            if r.clicked()
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                if let Some(hit) = painting::hit(scene, m, V2::new(2. * p.x, -2. * p.y)) {
                    if points.len() == 2 {
                        points.clear();
                    }
                    points.push(hit.world);
                }
            }
        } else if r.clicked()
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
        let scene = &mut self.editor.scene;
        ui.painter().rect_filled(
            rect,
            0.,
            if self.dark { Color32::from_gray(55) } else { Color32::from_rgb(230, 234, 236) },
        );
        if let Some(rs) = rs {
            if self.view.as_ref().is_none_or(|v| v.revision != self.editor.revision) {
                self.view = Some(Arc::new(render::View::new(
                    rs,
                    scene,
                    self.editor.revision,
                    self.prepare.wireframe,
                    self.prepare.brush.as_ref().map(|b| b.channel),
                )));
            }
            if let Some(view) = &self.view {
                view.paint(rs, ui.painter(), rect, m);
            }
        }
        let project = |p| {
            let q = m.project_point3(p);
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        if let Some(points) = &self.prepare.measure {
            let painter = ui.painter_at(rect);
            for p in points {
                painter.circle_filled(project(*p), 4., Color32::RED);
            }
            if let [a, b] = points[..] {
                painter.line_segment([project(a), project(b)], Stroke::new(2., Color32::RED));
                painter.text(
                    project(a.midpoint(b)),
                    Align2::CENTER_BOTTOM,
                    format!("{:.3} mm", a.distance(b)),
                    FontId::proportional(16.),
                    Color32::RED,
                );
            }
            return;
        }
        if self.prepare.brush.is_some() {
            return;
        }
        if self.prepare.labels {
            for o in &scene.model.objects {
                let center = Vec3::from_array(o.bounding_box_exact().center().map(|x| x as f32));
                let pos = project(center);
                let painter = ui.painter_at(rect);
                let galley = painter.layout_no_wrap(o.name.clone(), FontId::proportional(14.), Color32::WHITE);
                let label = Rect::from_center_size(pos, galley.size());
                painter.rect_filled(label.expand(4.), 3., Color32::from_black_alpha(196));
                painter.galley(label.min, galley, Color32::WHITE);
            }
        }
        if let Some(start) = self.prepare.start {
            if let Some(pos) = r.interact_pointer_pos() {
                let bounds = Rect::from_two_pos(start, pos).intersect(rect);
                ui.painter().rect_stroke(
                    bounds,
                    0.,
                    Stroke::new(1.5, Color32::from_rgb(0, 150, 136)),
                    StrokeKind::Inside,
                );
                if r.drag_stopped() {
                    let a = (bounds.min - rect.center()) / rect.size() * 2.;
                    let b = (bounds.max - rect.center()) / rect.size() * 2.;
                    prepare::select_rect(scene, m, V2::new(a.x, -b.y), V2::new(b.x, -a.y));
                    self.view = None;
                }
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                self.prepare.start = None;
            }
        }
        if let Some(&i) = scene.selected.first() {
            let bounds = scene.model.objects[i].bounding_box_exact();
            let center = Vec3::from_array(bounds.center().map(|x| x as f32));
            let start = project(center);
            let mut edit = None;
            for (axis, color) in [Color32::RED, Color32::from_rgb(29, 165, 65), Color32::BLUE].into_iter().enumerate() {
                let direction = project(center + Vec3::AXES[axis]) - start;
                if direction.length() < 0.05 {
                    continue;
                }
                let unit = direction.normalized();
                let end =
                    project(center + Vec3::AXES[axis] * (bounds.size()[axis] as f32 * 0.5 + 20. / cam.zoom as f32));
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
            Ok(job::Event::Slicing) => job.progress = Some((1, 0, "Slicing".into())),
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
            && self.prepare.search.is_none()
            && self.prepare.operation.is_none()
            && !self.files.modal()
            && !self.keys
        {
            for (id, _, chord) in shortcuts().filter(|r| !r.2.is_empty()) {
                if self.prepare.brush.is_some() && !id.starts_with("paint_tool_") && !chord.contains("Ctrl") {
                    continue;
                }
                if !self.enabled(id) {
                    continue;
                }
                let Some(key) = prepare::shortcut(chord) else { continue };
                if ctx.input(|i| {
                    i.events.iter().any(|event| {
                        matches!((id,event),("copy",Event::Copy)|("cut",Event::Cut)|("paste",Event::Paste(_))) ||
                        matches!(event,Event::Key{key:pressed,pressed:true,modifiers,..}
                        if *pressed==key && (id.starts_with("move_selection_")||modifiers.command==chord.contains("Ctrl"))
                        && (id.starts_with("move_selection_")||matches!(key,Key::Questionmark|Key::Plus)||modifiers.shift==chord.contains("Shift"))&&!modifiers.alt)
                    })
                }) {
                    if key==Key::Tab {ctx.memory_mut(|m|m.move_focus(FocusDirection::None));}
                    self.action(id, ctx);
                    break;
                }
            }
        }
        self.poll_job();
        self.printer_ui(ctx);
        self.calibration_dialog(ctx);
        self.top(ctx);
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
        if !self.home && !self.preview.active && !self.prepare.collapsed {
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
        Window::new(self.tr("Preferences")).open(&mut self.prepare.preferences).show(ctx, |ui| {
            ui.checkbox(&mut self.dark, self.cat.tr("Dark mode"));
            ui.checkbox(&mut self.camera.perspective, self.cat.tr("Perspective"));
            ui.checkbox(&mut self.prepare.zoom_to_mouse, self.cat.tr("Zoom to mouse position"));
        });
        self.file_dialogs(ctx);
        self.operation_dialog(ctx);
        self.speed_dial(ctx);
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.draw(ctx, frame.wgpu_render_state());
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
        frame(&mut app, vec![]);
        for id in [app.prepare.x_field.unwrap(), Id::new(("axis", 0usize))] {
            frame(&mut app, vec![]);
            frame(&mut app, vec![]);
            let pos = ctx.read_response(id).expect("visible field or handle").rect.center();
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
