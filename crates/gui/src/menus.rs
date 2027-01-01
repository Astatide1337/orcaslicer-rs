//! The context menus of `GUI_Factories.cpp`: objects, parts, the plate and the empty space.
use crate::look::Look;
use crate::object_ops::{Dialog, Order};
use crate::{App, frame, tree::Action, tree::Choices};
use eframe::egui::*;
use orca_edit::{Alignment, align_instances};
use orca_model::{ConversionType, ModelVolumeType as Kind};
use orca_plates::BED_EPSILON;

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
    Order(Order, bool),
    /// The number of instances the object has now.
    Copies(usize),
    Convert(ConversionType),
    ReplaceAll,
    ReplaceOnPlate,
    /// A text or an SVG to add: as a part of a kind, or on its own.
    Emboss(Option<orca_model::ModelVolumeType>, bool),
    Edit(&'static str),
    /// Turns this setting of the object to the value.
    Flush(&'static str, bool),
}

const FLUSH: [(&str, &str); 3] = [
    ("Flush into objects' infill", "flush_into_infill"),
    ("Flush into this object", "flush_into_objects"),
    ("Flush into objects' support", "flush_into_support"),
];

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
const ORDERS: [(&str, Order); 4] =
    [("Name", Order::Name), ("Filament", Order::Filament), ("Height", Order::Height), ("Size", Order::Size)];
const CONVERSIONS: [(&str, ConversionType); 4] = [
    ("Convert from Inches", ConversionType::FromInch),
    ("Restore to Inch", ConversionType::ToInch),
    ("Convert from Meters", ConversionType::FromMeter),
    ("Restore to Meter", ConversionType::ToMeter),
];
/// `append_menu_item_change_type`
const TYPES: [(&str, Kind); 6] = [
    ("Part", Kind::ModelPart),
    ("Negative Part", Kind::NegativeVolume),
    ("Modifier", Kind::ParameterModifier),
    ("Support Blocker", Kind::SupportBlocker),
    ("Support Enforcer", Kind::SupportEnforcer),
    ("Precise Seam", Kind::PreciseSeamCenter),
];
const SEAMS: [(&str, Kind); 6] = [
    ("Seam Center", Kind::PreciseSeamCenter),
    ("Seam Left", Kind::PreciseSeamLeft),
    ("Seam Right", Kind::PreciseSeamRight),
    ("Seam Enforced", Kind::PreciseSeamEnforced),
    ("Seam Blocked", Kind::PreciseSeamBlocked),
    ("Seam Neutral", Kind::PreciseSeamNeutral),
];
const VOLUMES: [(&str, &str, Kind); 6] = {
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
    /// The first part consists of several shells.
    splittable: bool,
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
    /// The kinds of the chosen parts.
    kinds: Vec<Kind>,
    /// The first chosen part.
    part: Option<orca_model::ObjectId>,
    /// The object's parts, its chosen part or its instances are selected.
    level: Level,
    instances: usize,
    convert: [bool; 4],
    /// Text and vector shapes cannot block or enforce anything.
    shaped: bool,
    /// The one chosen part is a text (`true`) or an SVG.
    editable: Option<bool>,
    /// The object is a piece of a cut.
    cut: bool,
    /// What each of `FLUSH` is now, on a plate with several filaments.
    flush: Option<[bool; 3]>,
}
#[derive(Default, PartialEq)]
enum Level {
    #[default]
    Object,
    Part,
    Instance,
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
    fn check(&mut self, ui: &mut Ui, label: &str, key: &str, on: bool, enabled: bool, pick: Pick) {
        let label = self.app.tr(label);
        let response = self.app.menu_row(ui, &label, key, "", enabled);
        check_mark(ui, response.rect.left_center() + vec2(12., 0.), on);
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
        // Support blockers and seam shapes cannot be made of text or SVG.
        use orca_model::ModelVolumeType as K;
        if matches!(kind, None | Some(K::ModelPart | K::NegativeVolume | K::ParameterModifier)) {
            frame::menu_separator(ui);
            self.entry(ui, "Text", "", "menu_obj_text", true, Pick::Emboss(kind, true));
            frame::menu_separator(ui);
            self.entry(ui, "SVG", "", "menu_obj_svg", true, Pick::Emboss(kind, false));
        }
    }
    /// `append_menu_item_edit_text` and `append_menu_item_edit_svg`, at the top of the menu of such a part.
    fn edit_shape(&mut self, ui: &mut Ui) {
        let Some(text) = self.state.editable else { return };
        let (label, id) = if text { ("Edit text", "gizmo_emboss") } else { ("Edit SVG", "svg") };
        self.entry(ui, label, "", "", true, Pick::Edit(id));
        frame::menu_separator(ui);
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
        if self.state.convert.contains(&true) {
            frame::menu_separator(ui);
        }
        for ((label, conversion), on) in CONVERSIONS.into_iter().zip(self.state.convert) {
            if on {
                self.entry(ui, label, "", "", true, Pick::Convert(conversion));
            }
        }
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
        self.check(ui, "Printable", "V", printable, true, Pick::Run("toggle_printable"));
        self.check(ui, "Auto Drop", "", auto_drop, true, Pick::Run("toggle_auto_drop"));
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
    /// `append_menu_item_change_filament`: the presets with their colours. Only a modifier can be
    /// left to the filament of its object.
    fn change_filament(&mut self, ui: &mut Ui) {
        let count = self.state.filaments;
        let kinds = &self.state.kinds;
        if count < 2 || kinds.len() == 1 && !matches!(kinds[0], Kind::ModelPart | Kind::ParameterModifier) {
            return;
        }
        let many = self.state.count > 1 || self.state.kinds.len() > 1;
        let title = if many { "Set Filament for selected items" } else { "Change Filament" };
        self.sub(ui, title, "", true, |m, ui| {
            if m.state.kinds.contains(&Kind::ParameterModifier) {
                m.entry(ui, "Default", "", "", true, Pick::Tree(Action::Filament(0)));
            }
            let config = &m.app.editor.scene.config;
            let names = config.strings("filament_settings_id").unwrap_or_default().to_vec();
            let colours = config.strings("filament_colour").unwrap_or_default().to_vec();
            for n in 1..=count {
                let label = match names.get(n - 1) {
                    // A system preset is known by its name without the printer.
                    Some(name) => name.split(" @").next().unwrap_or(name).to_owned(),
                    None => m.app.tr("Filament %d").replace("%d", &n.to_string()),
                };
                let response = m.app.menu_row(ui, &label, "", "", true);
                if let Some(colour) = colours.get(n - 1) {
                    number_mark(ui, response.rect.left_center() + vec2(12., 0.), colour, n);
                }
                if response.clicked() {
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
                let one = m.state.parts == 1 || m.state.level == Level::Part;
                m.entry(ui, "Replace 3D file...", "", "", one, Pick::Tree(Action::Replace));
            }
            m.entry(ui, "Replace all with 3D files...", "", "", true, Pick::ReplaceAll);
            if m.state.level == Level::Part {
                return;
            }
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
        self.edit_shape(ui);
        if self.state.cut {
            self.entry(ui, "Invalidate cut info", "", "cut_", true, Pick::Tree(Action::ForgetCut));
            frame::menu_separator(ui);
        }
        let key = frame::menu_shortcut("clone_selected");
        self.entry(ui, "Clone", &key, "", true, Pick::Run("clone_selected"));
        self.sub(ui, "Instances", "", true, |m, ui| {
            m.entry(ui, "Add instance", "+", "", true, Pick::Run("add_instance"));
            let instances = m.state.instances;
            m.entry(ui, "Remove instance", "-", "", instances > 1, Pick::Run("remove_instance"));
            m.entry(ui, "Set number of instances...", "", "", true, Pick::Copies(instances));
            m.entry(ui, "Fill bed with instances...", "", "", true, Pick::Run("fill_instances"));
            frame::menu_separator(ui);
            let several = instances > 1;
            m.entry(ui, "Set as Individual Objects", "", "", several, Pick::Tree(Action::Separate));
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
            // `can_mesh_boolean`
            let several = m.state.parts > 1 || m.state.splittable;
            m.entry(ui, "Mesh boolean", "", "", several, Pick::Run("mesh_boolean"));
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
        frame::menu_separator(ui);
        self.change_filament(ui);
        if let Some(now) = self.state.flush {
            self.sub(ui, "Flush Options", "", true, |m, ui| {
                let tower = m.app.editor.scene.config.bool("enable_prime_tower").unwrap_or(false);
                for ((label, key), now) in FLUSH.into_iter().zip(now) {
                    m.check(ui, label, "", now, tower, Pick::Flush(key, !now));
                }
            });
        }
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
        self.process(ui, false);
        frame::menu_separator(ui);
        self.more(ui);
    }
    /// `MenuFactory::create_bbl_part_menu`
    fn part(&mut self, ui: &mut Ui) {
        self.edit_shape(ui);
        self.place(ui);
        self.sub(ui, "Transform", "", true, |m, ui| m.mirror_and_fit(ui, true));
        self.sub(ui, "Align/Distribute", "", false, |_, _| {});
        self.sub(ui, "Modify", "", true, |m, ui| {
            let [objects, parts] = m.state.splits;
            m.title(ui, "Split");
            m.entry(ui, "To Objects", "", "menu_split_objects", objects, Pick::Tree(Action::Split(true)));
            m.entry(ui, "To Parts", "", "menu_split_parts", parts, Pick::Tree(Action::Split(false)));
            frame::menu_separator(ui);
            let triangles = m.state.triangles;
            let simplify = Pick::Tree(Action::Simplify((triangles / 2).max(4)));
            m.entry(ui, "Simplify Model", "", "", triangles > 4, simplify);
            let subdivide = Pick::Tree(Action::Subdivide(m.state.part));
            m.entry(ui, "Subdivision mesh (Lost color)", "", "", m.state.closed, subdivide);
            frame::menu_separator(ui);
            m.entry(ui, "Fix Model", "", "", true, Pick::Tree(Action::Repair));
        });
        frame::menu_separator(ui);
        self.entry(ui, "Delete", "Backspace", "", true, Pick::Tree(Action::DeletePart));
        frame::menu_separator(ui);
        self.change_type(ui);
        self.change_filament(ui);
        frame::menu_separator(ui);
        self.process(ui, true);
        frame::menu_separator(ui);
        self.more(ui);
    }
    /// Several parts of one object.
    fn parts(&mut self, ui: &mut Ui) {
        self.place(ui);
        self.sub(ui, "Transform", "", true, |m, ui| m.mirror_and_fit(ui, false));
        self.sub(ui, "Align/Distribute", "", false, |_, _| {});
        self.sub(ui, "Modify", "", true, |m, ui| {
            m.title(ui, "Split");
            m.entry(ui, "To Objects", "", "menu_split_objects", false, Pick::Tree(Action::Split(true)));
            m.entry(ui, "To Parts", "", "menu_split_parts", false, Pick::Tree(Action::Split(false)));
            frame::menu_separator(ui);
            m.entry(ui, "Fix Model", "", "", true, Pick::Tree(Action::Repair));
        });
        frame::menu_separator(ui);
        self.entry(ui, "Delete", "Backspace", "", true, Pick::Tree(Action::DeletePart));
        frame::menu_separator(ui);
        self.change_filament(ui);
        self.change_type(ui);
        let auto_drop = self.state.auto_drop;
        self.check(ui, "Auto Drop", "", auto_drop, true, Pick::Run("toggle_auto_drop"));
        frame::menu_separator(ui);
        self.process(ui, false);
        frame::menu_separator(ui);
        self.more(ui);
    }
    fn change_type(&mut self, ui: &mut Ui) {
        self.sub(ui, "Change Type", "", true, |m, ui| {
            for (label, kind) in TYPES {
                let seam = kind == Kind::PreciseSeamCenter;
                let now =
                    m.state.kinds.iter().any(|&k| {
                        if seam { k.is_precise_seam_strong() || k.is_precise_seam_weak() } else { k == kind }
                    });
                let shape = matches!(kind, Kind::SupportBlocker | Kind::SupportEnforcer) || seam;
                if m.state.shaped && shape {
                    let label = m.app.tr(label);
                    frame::menu_label(ui, &label, "", false);
                } else {
                    m.check(ui, label, "", now, true, Pick::Tree(Action::Type(kind)));
                }
            }
        });
        if self.state.kinds.iter().all(|k| k.is_precise_seam_strong() || k.is_precise_seam_weak()) {
            self.sub(ui, "Precise Seam Type", "menu_precise_seam_type", true, |m, ui| {
                for (label, kind) in SEAMS {
                    let now = m.state.kinds.contains(&kind);
                    m.check(ui, label, "", now, true, Pick::Tree(Action::Type(kind)));
                }
            });
        }
    }
    /// `m_instance_menu`
    fn instance(&mut self, ui: &mut Ui) {
        let label = "Set as An Individual Object";
        self.entry(ui, label, "", "", self.state.instances > 1, Pick::Tree(Action::Separate));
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
        self.sub(ui, "Order By", "", objects, |m, ui| {
            let full = m.state.on_plate;
            for (label, order) in ORDERS {
                m.entry(ui, label, "", "", full, Pick::Order(order, false));
            }
            frame::menu_separator(ui);
            let several = m.state.plates > 1;
            m.sub(ui, "All Plates", "", several, |m, ui| {
                for (label, order) in ORDERS {
                    m.entry(ui, label, "", "", true, Pick::Order(order, true));
                }
            });
        });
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
        self.entry(ui, "Replace all with 3D files...", "", "", full, Pick::ReplaceOnPlate);
    }
    /// `MenuFactory::create_default_menu`
    fn empty(&mut self, ui: &mut Ui) {
        self.add_models(ui);
        frame::menu_separator(ui);
        let labels = self.state.labels;
        self.check(ui, "Show Labels", "", labels, true, Pick::Run("show_labels"));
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
        state.cut = o.cut_id.is_some();
        state.flush = (state.filaments > 1).then(|| self.flush_options(o)).flatten();
        let splittable = o.volumes.first().is_some_and(|v| v.mesh.is_splittable());
        state.splittable = splittable;
        state.splits =
            [true, false].map(|objects| crate::object_rules::split(false, o.volumes.len(), splittable, objects));
        state.closed = o.volumes.iter().all(|v| crate::tree::closed(ui, v));
        state.instances = o.instances.len();
        state.convert = CONVERSIONS.map(|(_, c)| s.can_convert(c));
        let chosen = s.chosen();
        let parts: Vec<_> = o.volumes.iter().filter(|v| chosen.contains(&v.id)).collect();
        if o.volumes.len() > 1 && !parts.is_empty() {
            state.level = Level::Part;
            state.kinds = parts.iter().map(|v| v.kind).collect();
            state.part = Some(parts[0].id);
            state.shaped = parts.iter().any(|v| v.emboss_shape.is_some());
        } else if o.instances.len() > 1 && o.instances.iter().any(|v| chosen.contains(&v.id)) {
            state.level = Level::Instance;
        }
        let one = match parts.as_slice() {
            [part] => Some(*part),
            [] => o.volumes.first().filter(|_| o.volumes.len() == 1),
            _ => None,
        };
        state.editable = one.and_then(|v| {
            let svg = v.emboss_shape.as_ref().is_some_and(|e| e.svg_file.is_some());
            (v.text_configuration.is_some() || svg).then_some(!svg)
        });
        let own = parts.first().copied().filter(|_| state.level == Level::Part);
        if let Some(v) = own {
            state.closed = crate::tree::closed(ui, v);
            state.splits = [true, false]
                .map(|objects| crate::object_rules::split(true, o.volumes.len(), v.mesh.is_splittable(), objects));
        }
        state.triangles = own.or(o.volumes.first()).map_or(0, |v| v.mesh.indices().len());
        let lo = o.layer_config_ranges.iter().last().map_or(0., |r| r.0[1]);
        state.range = [lo, lo + 2.];
        state
    }
    /// `MenuFactory::append_menu_items_flush_options`
    fn flush_options(&self, o: &orca_model::ModelObject) -> Option<[bool; 3]> {
        let s = &self.editor.scene;
        let around = s.frame(crate::manipulation::Space::World)?;
        let [low, high] = s.plate_box(s.current);
        let inside = (0..2).all(|k| {
            around.center[k] - around.half[k] >= low[k] - BED_EPSILON
                && around.center[k] + around.half[k] <= high[k] + BED_EPSILON
        });
        let used = s.plates.plates[s.current].get_extruders(&s.model, &s.config, false).ok()?;
        let now = |(_, key): (&str, &str)| o.config.bool(key).or(s.config.bool(key)).unwrap_or(false);
        (inside && used.len() > 1).then(|| FLUSH.map(now))
    }
    /// Draws the menu for `target` and returns what was picked from it.
    fn context_entries(&mut self, ui: &mut Ui, target: Target) -> Option<Pick> {
        frame::menu_style(ui, 225.);
        let state = self.menu_state(ui, target);
        let mut menu = Menu { app: self, state, picked: None };
        match target {
            Target::Objects if menu.state.level == Level::Part && menu.state.kinds.len() > 1 => menu.parts(ui),
            Target::Objects if menu.state.level == Level::Part => menu.part(ui),
            Target::Objects if menu.state.level == Level::Instance => menu.instance(ui),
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
            Pick::Emboss(kind, text) => {
                self.add_emboss(kind, text);
                return;
            }
            Pick::Edit(id) => {
                self.begin_operation(id);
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
                let chosen = s.chosen();
                self.prepare.copied_settings = s.selected.first().and_then(|&i| s.model.objects.get(i)).map(|o| {
                    let part = o.volumes.iter().find(|v| o.volumes.len() > 1 && chosen.contains(&v.id));
                    part.map_or(&o.config, |v| &v.config).clone()
                });
                Ok(())
            }
            Pick::Flush(key, on) => self.editor.edit(|s| {
                for &i in &s.selected {
                    let config = &mut s.model.objects[i].config;
                    config.set(key, orca_config::Value::Bool(on)).map_err(|e| e.to_string())?;
                }
                Ok(())
            }),
            Pick::PasteSettings => match self.prepare.copied_settings.clone() {
                Some(config) => self.editor.edit(|s| {
                    let chosen = s.chosen();
                    for &i in &s.selected {
                        let o = &mut s.model.objects[i];
                        let parts = o.volumes.len() > 1 && o.volumes.iter().any(|v| chosen.contains(&v.id));
                        if parts {
                            let chosen = o.volumes.iter_mut().filter(|v| chosen.contains(&v.id));
                            chosen.for_each(|v| v.config = config.clone());
                        } else {
                            o.config = config.clone();
                        }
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
                self.open_rename(plate);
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
            Pick::Order(order, all) => {
                if self.editor.scene.clone().order_objects(order, all) {
                    self.editor.edit(|s| {
                        s.order_objects(order, all);
                        Ok(())
                    })
                } else {
                    Ok(())
                }
            }
            Pick::Copies(now) => {
                self.prepare.list_dialog = Some(Dialog::Copies(now as i32));
                return;
            }
            Pick::Convert(conversion) => self.editor.edit(|s| {
                s.convert_units(conversion);
                Ok(())
            }),
            Pick::ReplaceAll => {
                self.replace_all();
                return;
            }
            Pick::ReplaceOnPlate => {
                self.action("select_all", ctx);
                self.replace_all();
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

/// The box of a menu.
pub(crate) fn menu_frame(ui: &Ui) -> Frame {
    let look = Look::of(ui);
    Frame::new()
        .fill(look.menu_fill())
        .stroke(Stroke::new(1., look.menu_border()))
        .inner_margin(Margin::symmetric(0, 3))
}

/// The mark of a checked entry: a box with a black outline, like the system's.
fn check_mark(ui: &Ui, at: Pos2, on: bool) {
    let ink = Look::of(ui).text;
    let square = Rect::from_center_size(at, Vec2::splat(14.));
    ui.painter().rect_stroke(square, 3., Stroke::new(1.5, ink), StrokeKind::Inside);
    if on {
        let points = [vec2(-4., 0.), vec2(-1.5, 3.), vec2(4., -3.)].map(|v| at + v);
        ui.painter().add(Shape::line(points.to_vec(), Stroke::new(2., ink)));
    }
}

/// A filament's number on its colour.
pub(crate) fn number_mark(ui: &Ui, at: Pos2, colour: &str, n: usize) {
    let [r, g, b, _] = orca_config::flush::parse_color4(colour);
    let light = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) > 128_000;
    let square = Rect::from_center_size(at, Vec2::splat(16.));
    ui.painter().rect_filled(square, 0., Color32::from_rgb(r, g, b));
    let ink = if light { Color32::BLACK } else { Color32::WHITE };
    ui.painter().text(at, Align2::CENTER_CENTER, n, FontId::proportional(11.), ink);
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

    /// Two cubes of different filaments, one of them a piece of a cut.
    #[test]
    fn a_piece_forgets_its_cut_and_an_object_takes_the_flushed_filament() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new(root.path());
        let ctx = Context::default();
        let cube = std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        app.editor.load(cube).unwrap();
        app.editor.load(cube).unwrap();
        let s = &mut app.editor.scene;
        s.config.set("filament_colour", orca_config::Value::Strings(vec!["#FF0000".into(), "#00FF00".into()])).unwrap();
        s.selected = [1].into();
        assert_eq!(app.flush_options(&app.editor.scene.model.objects[1]), None);
        let cut = Some(orca_model::CutId { id: 1, check_sum: 2, connectors_cnt: 0 });
        let s = &mut app.editor.scene;
        s.model.objects[1].config.set("extruder", orca_config::Value::Int(2)).unwrap();
        s.model.objects.iter_mut().for_each(|o| o.cut_id = cut.clone());
        for o in &mut s.model.objects {
            o.ensure_on_bed(false);
        }
        let now = |app: &App| app.flush_options(&app.editor.scene.model.objects[1]);
        assert_eq!(now(&app), Some([false, false, true]));
        app.run_pick(Pick::Flush("flush_into_objects", true), &ctx);
        assert_eq!(now(&app), Some([false, true, true]));
        app.run_pick(Pick::Tree(Action::ForgetCut), &ctx);
        assert!(app.editor.scene.model.objects.iter().all(|o| o.cut_id.is_none()));
    }
}
