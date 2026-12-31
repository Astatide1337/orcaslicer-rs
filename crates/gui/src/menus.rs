//! The context menus of `GUI_Factories.cpp`: objects, parts, the plate and the empty space.
use crate::look::Look;
use crate::{App, frame, tree::Action, tree::Choices};
use eframe::egui::*;
use orca_edit::{Alignment, align_instances};

/// What the right button was pressed on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The selected objects.
    Objects,
    Plate(usize),
    /// Beside the plates.
    Empty,
}
#[derive(Clone, Copy)]
enum Pick {
    /// `App::action`
    Run(&'static str),
    /// `App::command`, the commands of the speed dial.
    Command(&'static str),
    Tree(Action),
    Align(usize, Alignment),
    CopySettings,
    PasteSettings,
    ProcessSettings,
    Table,
    PlateName(usize),
    Lock(usize),
    /// Everything on the plate, and then a command.
    OnPlate(&'static str),
    FixOnPlate(bool),
}

const SHAPES: [(&str, &str, &str); 6] = [
    ("Cube", "menu_obj_cube", "add_primitive_cube"),
    ("Cylinder", "menu_obj_cylinder", "add_primitive_cylinder"),
    ("Sphere", "menu_obj_sphere", "add_primitive_sphere"),
    ("Cone", "menu_obj_cone", "add_primitive_cone"),
    ("Disc", "menu_obj_disc", "add_primitive_disc"),
    ("Torus", "menu_obj_torus", "add_primitive_torus"),
];
const HANDY: [(&str, &str); 10] = [
    ("Orca Cube", "add_handy_orca_cube"),
    ("OrcaSliced Combo", "add_handy_orcasliced_combo"),
    ("Orca Badge", "add_handy_orca_badge"),
    ("Orca Tolerance Test", "add_handy_orca_tolerance_test"),
    ("3DBenchy", "add_handy_3dbenchy"),
    ("Cali Cat", "add_handy_cali_cat"),
    ("Autodesk FDM Test", "add_handy_autodesk_fdm_test"),
    ("Voron Cube", "add_handy_voron_cube"),
    ("Stanford Bunny", "add_handy_stanford_bunny"),
    ("Orca String Hell", "add_handy_orca_string_hell"),
];
const VOLUMES: [(&str, &str, orca_model::ModelVolumeType); 6] = {
    use orca_model::ModelVolumeType as Kind;
    [
        ("Add Part", "menu_add_part", Kind::ModelPart),
        ("Add Negative Part", "menu_add_negative", Kind::NegativeVolume),
        ("Add Modifier", "menu_add_modifier", Kind::ParameterModifier),
        ("Add Support Blocker", "menu_support_blocker", Kind::SupportBlocker),
        ("Add Support Enforcer", "menu_support_enforcer", Kind::SupportEnforcer),
        ("Add Precise Seam", "menu_precise_seam_add", Kind::PreciseSeamCenter),
    ]
};

/// What the menus ask about the scene.
#[derive(Default)]
struct State {
    count: usize,
    single: bool,
    centered: bool,
    dropped: bool,
    splits: [bool; 2],
    parts: usize,
    closed: bool,
    triangles: usize,
    printable: bool,
    auto_drop: bool,
    on_plate: bool,
    plates: usize,
    objects: bool,
    locked: bool,
    filaments: usize,
    reload: bool,
    copied: bool,
    labels: bool,
    range: [f64; 2],
}

struct Menu<'a> {
    app: &'a mut App,
    state: State,
    picked: Option<Pick>,
}
impl Menu<'_> {
    /// An entry. `key` is the shortcut as the menu shows it.
    fn entry(&mut self, ui: &mut Ui, label: &str, key: &str, icon: &str, on: bool, pick: Pick) {
        let label = self.words(label);
        if self.app.menu_row(ui, &label, key, icon, on).clicked() {
            self.picked = Some(pick);
            ui.close();
        }
    }
    fn words(&self, label: &str) -> String {
        label.strip_suffix("...").map_or_else(|| self.app.tr(label), |label| format!("{}...", self.app.tr(label)))
    }
    fn run(&mut self, ui: &mut Ui, label: &str, id: &'static str, on: bool) {
        let key = frame::menu_shortcut(id);
        self.entry(ui, label, &key, "", on, Pick::Run(id));
    }
    fn check(&mut self, ui: &mut Ui, label: &str, key: &str, on: bool, pick: Pick) {
        let icon = if on { "check_on" } else { "check_off" };
        let label = self.app.tr(label);
        let response = self.app.menu_row(ui, &label, key, "", true);
        if let Some(image) = self.app.icon(icon) {
            let at = response.rect.left_center() + vec2(12., 0.);
            image.paint_at(ui, Rect::from_center_size(at, Vec2::splat(15.)));
        }
        if response.clicked() {
            self.picked = Some(pick);
            ui.close();
        }
    }
    fn sub(&mut self, ui: &mut Ui, label: &str, icon: &str, on: bool, add: impl FnOnce(&mut Self, &mut Ui)) {
        let label = self.words(label);
        let row = frame::submenu(ui, &label, on, |ui| add(self, ui));
        if let Some(row) = row.filter(|_| !icon.is_empty()) {
            self.app.menu_icon(ui, row, icon, on);
        }
    }
    fn title(&mut self, ui: &mut Ui, label: &str) {
        let label = format!("{}:", self.app.tr(label));
        frame::menu_label(ui, &label, "", false);
    }
    /// `append_submenu_add_generic`
    fn shapes(&mut self, ui: &mut Ui, kind: Option<orca_model::ModelVolumeType>) {
        if let Some(kind) = kind {
            self.entry(ui, "Load...", "", "menu_load", true, Pick::Tree(Action::Import(kind)));
            frame::menu_separator(ui);
        }
        for (name, icon, key) in SHAPES {
            let pick = match kind {
                Some(_) => {
                    let side = self.app.editor.scene.primitive_side();
                    Pick::Tree(Action::Shape(kind, name, crate::tree::shape_size(name, side)))
                }
                None => Pick::Command(key),
            };
            self.entry(ui, name, "", icon, true, pick);
        }
        // Text and SVG go in as parts only.
        if kind.is_none_or(|k| k == orca_model::ModelVolumeType::ModelPart) {
            self.entry(ui, "Text", "", "menu_obj_text", true, Pick::Command("add_primitive_text"));
            self.entry(ui, "SVG", "", "menu_obj_svg", true, Pick::Command("add_primitive_svg"));
        }
    }
    fn add_models(&mut self, ui: &mut Ui) {
        self.sub(ui, "Add Primitive", "menu_add_part", true, |m, ui| m.shapes(ui, None));
        self.sub(ui, "Add Handy models", "menu_add_part", true, |m, ui| {
            for (name, key) in HANDY {
                m.entry(ui, name, "", "", true, Pick::Command(key));
            }
        });
        self.entry(ui, "Add Models", "", "menu_add_part", true, Pick::Run("import_model"));
    }
    fn mirror_and_fit(&mut self, ui: &mut Ui, mirror: bool) {
        if mirror {
            self.title(ui, "Mirror");
            for (label, icon, key) in [
                ("Along X Axis", "menu_mirror_x", "obj_mirror_x"),
                ("Along Y Axis", "menu_mirror_y", "obj_mirror_y"),
                ("Along Z Axis", "menu_mirror_z", "obj_mirror_z"),
            ] {
                self.entry(ui, label, "", icon, true, Pick::Command(key));
            }
            frame::menu_separator(ui);
        }
        let fit = self.app.enabled("fit_print_volume");
        self.run(ui, "Scale to build volume", "fit_print_volume", fit);
    }
    fn align(&mut self, ui: &mut Ui) {
        let many = self.state.count;
        self.sub(ui, "Align/Distribute", "", many > 1, |m, ui| {
            let entries = [
                (0, Alignment::Distribute, "Distribute left-right", "X", "distribute_x"),
                (1, Alignment::Distribute, "Distribute front-back", "Y", "distribute_y"),
                (2, Alignment::Distribute, "Distribute top-bottom", "Z", "distribute_z"),
                (0, Alignment::Min, "Align left", "-X", "align_x_min"),
                (0, Alignment::Center, "Align left-right center", "X", "align_x_center"),
                (0, Alignment::Max, "Align right", "+X", "align_x_max"),
                (1, Alignment::Min, "Align front", "-Y", "align_y_min"),
                (1, Alignment::Center, "Align front-back center", "Y", "align_y_center"),
                (1, Alignment::Max, "Align back", "+Y", "align_y_max"),
                (2, Alignment::Min, "Align bottom", "-Z", "align_z_min"),
                (2, Alignment::Center, "Align top-bottom center", "Z", "align_z_center"),
                (2, Alignment::Max, "Align top", "+Z", "align_z_max"),
            ];
            for (n, (axis, mode, label, sign, icon)) in entries.into_iter().enumerate() {
                if n > 0 && n % 3 == 0 {
                    frame::menu_separator(ui);
                }
                let label = format!("{} ({sign})", m.app.tr(label));
                let on = mode != Alignment::Distribute || many > 2;
                if m.app.menu_row(ui, &label, "", icon, on).clicked() {
                    m.picked = Some(Pick::Align(axis, mode));
                    ui.close();
                }
            }
        });
    }
    fn printable(&mut self, ui: &mut Ui) {
        let (printable, auto_drop) = (self.state.printable, self.state.auto_drop);
        self.check(ui, "Printable", "V", printable, Pick::Run("toggle_printable"));
        self.check(ui, "Auto Drop", "", auto_drop, Pick::Run("toggle_auto_drop"));
    }
    fn process(&mut self, ui: &mut Ui, table: bool) {
        self.entry(ui, "Edit Process Settings", "", "", true, Pick::ProcessSettings);
        let (one, copied) = (self.state.single, self.state.copied);
        self.entry(ui, "Copy Process Settings", "", "", one, Pick::CopySettings);
        self.entry(ui, "Paste Process Settings", "", "", copied, Pick::PasteSettings);
        if table {
            self.entry(ui, "Edit in Parameter Table", "", "", true, Pick::Table);
        }
    }
    fn change_filament(&mut self, ui: &mut Ui) {
        let count = self.state.filaments;
        if count < 2 {
            return;
        }
        self.sub(ui, "Change Filament", "", true, |m, ui| {
            m.entry(ui, "Default", "", "", true, Pick::Tree(Action::Filament(0)));
            for n in 1..=count {
                let label = format!("{} {n}", m.app.tr("Filament"));
                if m.app.menu_row(ui, &label, "", "", true).clicked() {
                    m.picked = Some(Pick::Tree(Action::Filament(n as i32)));
                    ui.close();
                }
            }
        });
    }
    fn more(&mut self, ui: &mut Ui) {
        let many = self.state.count > 1;
        self.sub(ui, "More", "", true, |m, ui| {
            let reload = m.state.reload;
            m.run(ui, "Reload from disk", "reload_from_disk", reload);
            frame::menu_separator(ui);
            if !many {
                let one = m.state.parts == 1;
                m.entry(ui, "Replace 3D file...", "", "", one, Pick::Tree(Action::Replace));
            }
            let label = m.words("Replace all with 3D files...");
            frame::menu_label(ui, &label, "", false);
            frame::menu_separator(ui);
            m.entry(ui, "Export as one STL...", "", "", true, Pick::Command("export_stl"));
            if many {
                m.entry(ui, "Export as STLs...", "", "", true, Pick::Command("export_stl_multi"));
            }
            m.entry(ui, "Export as one DRC...", "", "", true, Pick::Command("export_drc_single"));
            if many {
                m.entry(ui, "Export as DRCs...", "", "", true, Pick::Command("export_drc_multi"));
            }
        });
    }
    /// `MenuFactory::create_extra_object_menu`
    fn object(&mut self, ui: &mut Ui) {
        let key = frame::menu_shortcut("clone_selected");
        self.entry(ui, "Clone", &key, "", true, Pick::Run("clone_selected"));
        self.sub(ui, "Instances", "", true, |m, ui| {
            m.entry(ui, "Add instance", "+", "", true, Pick::Run("add_instance"));
            m.entry(ui, "Remove instance", "-", "", true, Pick::Run("remove_instance"));
            m.entry(ui, "Fill bed with instances...", "", "", true, Pick::Run("fill_instances"));
            frame::menu_separator(ui);
            m.entry(ui, "Set as Individual Objects", "", "", true, Pick::Tree(Action::Separate));
        });
        frame::menu_separator(ui);
        self.place(ui);
        self.sub(ui, "Transform", "", true, |m, ui| m.mirror_and_fit(ui, true));
        self.align(ui);
        self.sub(ui, "Modify", "", true, |m, ui| {
            let [objects, parts] = m.state.splits;
            m.title(ui, "Split");
            m.entry(ui, "To Objects", "", "menu_split_objects", objects, Pick::Tree(Action::Split(true)));
            m.entry(ui, "To Parts", "", "menu_split_parts", parts, Pick::Tree(Action::Split(false)));
            frame::menu_separator(ui);
            let several = m.state.parts > 1;
            m.entry(ui, "Mesh boolean", "", "", several, Pick::Run("gizmo_mesh_boolean"));
            frame::menu_separator(ui);
            let simple = m.state.parts == 1 && m.state.triangles > 4;
            m.entry(ui, "Simplify Model", "", "", simple, Pick::Run("simplify"));
            let closed = m.state.closed;
            m.entry(ui, "Subdivision mesh (Lost color)", "", "", closed, Pick::Tree(Action::Subdivide(None)));
            frame::menu_separator(ui);
            m.entry(ui, "Fix Model", "", "", true, Pick::Tree(Action::Repair));
        });
        frame::menu_separator(ui);
        self.entry(ui, "Delete", "Backspace", "", true, Pick::Run("delete_selected"));
        frame::menu_separator(ui);
        for (label, icon, kind) in VOLUMES {
            self.sub(ui, label, icon, true, |m, ui| m.shapes(ui, Some(kind)));
        }
        let range = Pick::Tree(Action::Range(self.state.range));
        self.entry(ui, "Height Range Modifier", "", "height_range_modifier", true, range);
        self.change_filament(ui);
        self.printable(ui);
        frame::menu_separator(ui);
        self.process(ui, true);
        frame::menu_separator(ui);
        self.more(ui);
    }
    fn place(&mut self, ui: &mut Ui) {
        let (centered, dropped) = (self.state.centered, self.state.dropped);
        self.entry(ui, "Center", "", "", !centered, Pick::Command("obj_center"));
        self.entry(ui, "Drop", "", "", !dropped, Pick::Command("obj_drop"));
    }
    /// `MenuFactory::multi_selection_menu`
    fn several(&mut self, ui: &mut Ui) {
        self.entry(ui, "Assemble", "", "", true, Pick::Tree(Action::Assemble(false)));
        frame::menu_separator(ui);
        self.place(ui);
        self.sub(ui, "Transform", "", true, |m, ui| m.mirror_and_fit(ui, false));
        self.align(ui);
        self.entry(ui, "Fix Model", "", "", true, Pick::Tree(Action::Repair));
        frame::menu_separator(ui);
        self.entry(ui, "Delete", "Backspace", "", true, Pick::Run("delete_selected"));
        frame::menu_separator(ui);
        self.change_filament(ui);
        self.printable(ui);
        frame::menu_separator(ui);
        self.entry(ui, "Edit Process Settings", "", "", true, Pick::ProcessSettings);
        frame::menu_separator(ui);
        self.more(ui);
    }
    /// `MenuFactory::create_plate_menu`
    fn plate(&mut self, ui: &mut Ui, plate: usize) {
        let (full, objects, many, locked) =
            (self.state.on_plate, self.state.objects, self.state.plates > 1, self.state.locked);
        self.entry(ui, "Select All", "", "", full, Pick::Run("select_all"));
        self.entry(ui, "Select All Plates", "", "", objects && many, Pick::Run("select_all_plates"));
        frame::menu_separator(ui);
        self.entry(ui, "Delete All", "", "", full, Pick::OnPlate("delete_selected"));
        frame::menu_separator(ui);
        self.entry(ui, "Arrange", "", "", full, Pick::Run("arrange_plate"));
        self.entry(ui, "Auto Rotate", "", "", full, Pick::Run("orient_plate"));
        self.sub(ui, "Modify", "", objects, |m, ui| {
            let full = m.state.on_plate;
            m.entry(ui, "Fix All", "", "", full, Pick::FixOnPlate(false));
            m.entry(ui, "Fix All Plates", "", "", true, Pick::FixOnPlate(true));
        });
        frame::menu_separator(ui);
        self.entry(ui, "Edit Plate Name", "", "", true, Pick::PlateName(plate));
        self.entry(ui, if locked { "Unlock" } else { "Lock" }, "", "", true, Pick::Lock(plate));
        frame::menu_separator(ui);
        self.entry(ui, "Delete Plate", "", "", many, Pick::Run("delete_plate"));
        frame::menu_separator(ui);
        self.add_models(ui);
        frame::menu_separator(ui);
        self.entry(ui, "Reload All", "", "", full, Pick::OnPlate("reload_from_disk"));
        frame::menu_separator(ui);
        let label = self.words("Replace all with 3D files...");
        frame::menu_label(ui, &label, "", false);
    }
    /// `MenuFactory::create_default_menu`
    fn empty(&mut self, ui: &mut Ui) {
        self.add_models(ui);
        frame::menu_separator(ui);
        let labels = self.state.labels;
        self.check(ui, "Show Labels", "", labels, Pick::Run("show_labels"));
    }
}

impl App {
    fn menu_state(&self, ui: &Ui, target: Target) -> State {
        let s = &self.editor.scene;
        let selected: Vec<_> = s.selected.iter().filter_map(|&i| s.model.objects.get(i)).collect();
        let mut state = State {
            count: selected.len(),
            single: selected.len() == 1,
            plates: s.plates.plates.len(),
            objects: !s.model.objects.is_empty(),
            filaments: s.config.strings("filament_colour").map_or(1, <[String]>::len),
            reload: self.editor.enabled("reload_from_disk"),
            copied: self.prepare.copied_settings.is_some() && !selected.is_empty(),
            labels: self.prepare.labels,
            printable: selected.first().is_some_and(|o| crate::tree::rows::printed(o)),
            auto_drop: selected.first().is_some_and(|o| o.auto_drop),
            ..State::default()
        };
        if let Target::Plate(plate) = target {
            state.locked = s.plates.plates.get(plate).is_some_and(|p| p.locked);
            state.on_plate = (0..s.model.objects.len()).any(|i| s.plates.find_instance((i, 0)) == Some(plate));
        }
        if target != Target::Objects || selected.is_empty() {
            return state;
        }
        let boxes: Vec<_> = selected.iter().map(|o| o.bounding_box_exact()).collect();
        let to = s.center();
        state.centered = (0..2).all(|a| {
            let min = boxes.iter().map(|b| b.min[a]).fold(f64::INFINITY, f64::min);
            let max = boxes.iter().map(|b| b.max[a]).fold(f64::NEG_INFINITY, f64::max);
            (to[a] - (min + max) / 2.).abs() < 1e-4
        });
        state.dropped = boxes.iter().all(|b| b.min[2].abs() < 1e-4);
        let o = selected[0];
        state.parts = o.volumes.len();
        let splittable = o.volumes.first().is_some_and(|v| v.mesh.is_splittable());
        state.splits =
            [true, false].map(|objects| crate::object_rules::split(false, o.volumes.len(), splittable, objects));
        state.closed = o.volumes.iter().all(|v| crate::tree::closed(ui, v));
        state.triangles = o.volumes.first().map_or(0, |v| v.mesh.indices().len());
        let lo = o.layer_config_ranges.iter().last().map_or(0., |r| r.0[1]);
        state.range = [lo, lo + 2.];
        state
    }
    /// Draws the menu for `target` and returns what was picked from it.
    fn context_entries(&mut self, ui: &mut Ui, target: Target) -> Option<Pick> {
        frame::menu_style(ui, 225.);
        let state = self.menu_state(ui, target);
        let mut menu = Menu { app: self, state, picked: None };
        match target {
            Target::Objects if menu.state.count > 1 => menu.several(ui),
            Target::Objects if menu.state.count == 1 => menu.object(ui),
            Target::Objects | Target::Empty => menu.empty(ui),
            Target::Plate(plate) => menu.plate(ui, plate),
        }
        menu.picked
    }
    /// The menu of the right button on `response`. What it opens on is set when the button is pressed.
    pub(super) fn context_menu(&mut self, response: &Response, target: Target) {
        let look = Look::new(self.dark);
        let frame = Frame::new()
            .fill(look.menu_fill())
            .stroke(Stroke::new(1., look.menu_border()))
            .inner_margin(Margin::symmetric(0, 3));
        let mut picked = None;
        Popup::context_menu(response).frame(frame).show(|ui| picked = self.context_entries(ui, target));
        if let Some(pick) = picked {
            self.run_pick(pick, &response.ctx);
        }
    }
    fn run_pick(&mut self, pick: Pick, ctx: &Context) {
        let result = match pick {
            Pick::Run(id) => {
                self.action(id, ctx);
                return;
            }
            Pick::Command(key) => {
                if let Some(message) = self.command(key, "", ctx) {
                    self.message = self.tr(message);
                }
                return;
            }
            Pick::Tree(action) => {
                self.tree_dialog(ctx, Choices::of(action));
                return;
            }
            Pick::Align(axis, mode) => self.editor.edit(|s| {
                let items: Vec<_> = s
                    .selected
                    .iter()
                    .flat_map(|&o| (0..s.model.objects[o].instances.len()).map(move |i| (o, i)))
                    .collect();
                align_instances(&mut s.model, &items, axis, mode, None).map_err(str::to_owned)
            }),
            Pick::CopySettings => {
                let s = &self.editor.scene;
                self.prepare.copied_settings =
                    s.selected.first().and_then(|&i| s.model.objects.get(i)).map(|o| o.config.clone());
                Ok(())
            }
            Pick::PasteSettings => match self.prepare.copied_settings.clone() {
                Some(config) => self.editor.edit(|s| {
                    for &i in &s.selected {
                        s.model.objects[i].config = config.clone();
                    }
                    Ok(())
                }),
                None => Ok(()),
            },
            Pick::ProcessSettings => {
                self.show_objects(true);
                Ok(())
            }
            Pick::Table => {
                self.prepare.parameters.open_table();
                Ok(())
            }
            Pick::PlateName(plate) => {
                self.prepare.panels.request = Some(plate);
                Ok(())
            }
            Pick::Lock(plate) => self.editor.edit(|s| {
                let p = s.plates.plates.get_mut(plate).ok_or("Missing plate")?;
                p.locked = !p.locked;
                Ok(())
            }),
            Pick::OnPlate(id) => {
                self.action("select_all", ctx);
                self.action(id, ctx);
                return;
            }
            Pick::FixOnPlate(all) => {
                self.action(if all { "select_all_plates" } else { "select_all" }, ctx);
                self.tree_dialog(ctx, Choices::of(Action::Repair));
                return;
            }
        };
        if let Err(e) = result {
            self.message = e;
        }
        self.view = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_settings_are_pasted_on_the_selection_and_a_plate_locks() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        let cube = std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.editor.load(cube).unwrap();
        app.editor.load(cube).unwrap();
        let config = &mut app.editor.scene.model.objects[0].config;
        config.set("wall_loops", orca_config::Value::Int(5)).unwrap();
        app.editor.scene.selected = [0].into();
        app.run_pick(Pick::CopySettings, &ctx);
        app.editor.scene.selected = [1].into();
        app.run_pick(Pick::PasteSettings, &ctx);
        let objects = &app.editor.scene.model.objects;
        assert_eq!(
            format!("{:?}", objects[1].config.get("wall_loops")),
            format!("{:?}", objects[0].config.get("wall_loops"))
        );
        assert!(objects[1].config.get("wall_loops").is_some());
        app.run_pick(Pick::Lock(0), &ctx);
        assert!(app.editor.scene.plates.plates[0].locked);
    }
}
