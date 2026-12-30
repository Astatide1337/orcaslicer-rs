//! The table of print modes of a machine with several carriages (IMEXModesCtrl.cpp).
mod warnings;
use super::*;
use orca_config::{
    DynamicConfig, Value,
    imex::{self, Role},
};
use orca_presets::Kind;
use std::collections::BTreeMap;
pub use warnings::Question;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub roles: BTreeMap<i32, Role>,
    pub gcode: String,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Name(usize, String),
    /// The next role of a tool head.
    Turn(usize, i32),
    Code(usize),
    Template(usize, String),
    Remove(usize),
    Reset(usize),
}
#[derive(Clone, Copy)]
struct Grid {
    columns: i32,
    rows: i32,
    layout: i32,
}
impl Grid {
    fn new(c: &DynamicConfig) -> Self {
        let count = |key: &str| c.int(key).unwrap_or(1).max(1);
        Self {
            columns: count("imex_tools_per_gantry"),
            rows: count("imex_gantry_count"),
            layout: c.enumeration::<orca_config::enums::ImexToolLayout>("imex_tool_layout").map_or(0, |v| v as i32),
        }
    }
    /// The heads as seen from above, the rear row first.
    fn heads(self) -> impl Iterator<Item = Vec<i32>> {
        let (flip_x, flip_y) = (matches!(self.layout, 1 | 3), matches!(self.layout, 2 | 3));
        (0..self.rows).rev().map(move |row| {
            let row = if flip_y { self.rows - 1 - row } else { row };
            let column = |x| if flip_x { self.columns - 1 - x } else { x };
            (0..self.columns).map(|x| row * self.columns + column(x)).collect()
        })
    }
    fn offers(self, role: Role) -> bool {
        role != Role::Span || self.rows >= 2
    }
    /// `next_tile_role` with `role_allowed_on_tile`
    fn next(self, roles: &BTreeMap<i32, Role>, head: i32) -> Option<Role> {
        let shown = self.columns * self.rows;
        let mut primaries = roles.iter().filter(|(h, r)| **h < shown && **r == Role::Primary).map(|(h, _)| *h);
        let primary = primaries.clone().next_back();
        let other = primaries.any(|h| h != head);
        let start = roles.get(&head).map_or(0, |r| *r as usize + 1);
        Role::ALL[start..].iter().copied().find(|role| match role {
            Role::Primary => !other,
            Role::Span => self.offers(Role::Span) && primary.is_some_and(|p| p / self.columns == head / self.columns),
            _ => true,
        })
    }
}
fn is_primary(i: usize) -> bool {
    i == 0
}
/// The primary mode comes first, also when the configuration does not list it.
pub fn rows(c: &DynamicConfig) -> Vec<Row> {
    let mut table = imex::table(c);
    let primary = table.iter().position(|m| m.name == imex::PRIMARY).map(|i| table.remove(i)).unwrap_or_default();
    let mut rows = vec![row(imex::PRIMARY, &primary)];
    for mode in &table {
        let name = if mode.name.is_empty() { unique(&rows, "Mode", None) } else { mode.name.clone() };
        rows.push(row(&name, mode));
    }
    rows
}
fn row(name: &str, mode: &imex::Mode) -> Row {
    let mut roles = imex::roles(&mode.tools);
    if roles.is_empty() {
        roles.insert(0, Role::Primary);
    }
    Row { name: name.into(), roles, gcode: mode.gcode.clone() }
}
fn unique(rows: &[Row], base: &str, except: Option<usize>) -> String {
    let taken = |name: &str| rows.iter().enumerate().skip(1).any(|(i, r)| Some(i) != except && r.name == name);
    (2..).map(|n| format!("{base} {n}")).find(|name| !taken(name)).unwrap_or_default()
}
/// `fix_row_name`: a mode needs a name of its own.
fn named(rows: &[Row], i: usize, name: &str) -> String {
    let taken = rows.iter().enumerate().skip(1).any(|(j, r)| j != i && r.name == name);
    if name.is_empty() || name.eq_ignore_ascii_case(imex::PRIMARY) {
        return unique(rows, "Mode", None);
    }
    if !taken {
        return name.into();
    }
    // "copy 2" becomes "copy 3" and not "copy 2 2".
    let counted = |(base, n): &(&str, &str)| !base.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    unique(rows, name.rsplit_once(' ').filter(counted).map_or(name, |(base, _)| base), None)
}
fn suggestions(rows: &[Row], i: usize, grid: Grid) -> Vec<&'static str> {
    let mut pool = vec!["copy", "mirror"];
    if grid.columns * grid.rows >= 4 {
        pool.extend(["iq-copy", "iq-mirror"]);
    }
    if grid.columns >= 2 && grid.rows >= 2 {
        pool.extend(["mc-copy", "mc-mirror"]);
    }
    pool.retain(|name| !rows.iter().enumerate().skip(1).any(|(j, r)| j != i && r.name == *name));
    pool
}
/// Changes the rows. Returns the mode names that no longer exist after a removal.
fn change(rows: &mut Vec<Row>, saved: &DynamicConfig, grid: Grid, action: Action) -> Vec<String> {
    match action {
        Action::Add => {
            let name = unique(rows, "Mode", None);
            rows.push(row(&name, &imex::Mode::default()));
        }
        Action::Name(i, name) => rows[i].name = named(rows, i, &name),
        Action::Turn(i, head) => match grid.next(&rows[i].roles, head) {
            Some(role) => drop(rows[i].roles.insert(head, role)),
            None => drop(rows[i].roles.remove(&head)),
        },
        Action::Code(_) => {}
        Action::Template(i, text) => rows[i].gcode = text,
        Action::Remove(i) => {
            let name = rows.remove(i).name;
            if !rows.iter().any(|r| r.name == name) {
                return vec![name];
            }
        }
        Action::Reset(i) => {
            let list = |key| saved.strings(key).unwrap_or_default().get(i);
            let Some(name) = list("imex_mode_names") else { return vec![] };
            if !is_primary(i) {
                rows[i].name = named(rows, i, name);
            }
            if let Some(tools) = list("imex_mode_active_tools") {
                rows[i].roles = imex::roles(tools);
            }
            if let Some(gcode) = list("imex_mode_gcodes") {
                rows[i].gcode.clone_from(gcode);
            }
        }
    }
    vec![]
}
/// `row_differs_from_parent`, or none where the saved preset has no such mode.
fn differs(rows: &[Row], saved: &DynamicConfig, i: usize) -> Option<bool> {
    let list = |key| saved.strings(key).unwrap_or_default().get(i);
    let name = list("imex_mode_names")?;
    let row = &rows[i];
    Some(
        !is_primary(i) && row.name != *name
            || list("imex_mode_active_tools").is_some_and(|tools| imex::format(&row.roles) != *tools)
            || list("imex_mode_gcodes").is_some_and(|gcode| row.gcode != *gcode),
    )
}
fn write(c: &mut DynamicConfig, rows: &[Row]) {
    let list = |text: fn(&Row) -> String| Value::Strings(rows.iter().map(text).collect());
    c.insert("imex_mode_names", list(|r| r.name.clone()));
    c.insert("imex_mode_active_tools", list(|r| imex::format(&r.roles)));
    c.insert("imex_mode_gcodes", list(|r| r.gcode.clone()));
}

fn style(role: Option<Role>) -> (Color32, &'static str, &'static str) {
    match role {
        None => (Color32::from_rgb(90, 90, 90), "Inactive", ""),
        Some(Role::Primary) => (
            Color32::from_rgb(50, 160, 50),
            "Primary",
            "Drives every sliced path. Always tool 1 — use Tool 1 Position above to choose which corner of the bed it occupies. It cannot be moved from the grid.",
        ),
        Some(Role::Copy) => (
            Color32::from_rgb(60, 120, 210),
            "Copy",
            "Follows the Primary at the firmware level, printing the same paths offset into its own zone.",
        ),
        Some(Role::Mirror) => (
            Color32::from_rgb(210, 130, 20),
            "Mirror",
            "Follows the Primary at the firmware level, printing the same paths reflected across the boundary between the two zones.",
        ),
        Some(Role::Span) => (
            Color32::from_rgb(180, 180, 40),
            "Span",
            "Marks a tool on the Primary's gantry as its multicolor partner. Required to allow multi-color printing in paired-gantry modes.",
        ),
    }
}
/// Draws the table. `draft` holds the name that is being typed.
pub fn draw(
    ui: &mut Ui,
    c: &DynamicConfig,
    saved: Option<&DynamicConfig>,
    draft: &mut Option<(Id, String)>,
    cat: &Language,
    edit_icon: Option<Image<'static>>,
) -> Option<Action> {
    let (rows, grid) = (rows(c), Grid::new(c));
    let mut action = None;
    ui.horizontal(|ui| {
        if ui.button(cat.tr("Add Mode")).clicked() {
            action = Some(Action::Add);
        }
        ui.label("?").on_hover_text(cat.tr("Each mode names the tool heads that take part and the role each one plays. Click a tool button to cycle its role — hover a color below for what each role does."));
    });
    ui.horizontal_wrapped(|ui| {
        for role in Role::ALL.into_iter().filter(|r| grid.offers(*r)) {
            let (color, name, hint) = style(Some(role));
            let (rect, swatch) = ui.allocate_exact_size(Vec2::splat(12.), Sense::hover());
            ui.painter().rect_filled(rect, 0., color);
            swatch.union(ui.label(cat.context("IDEX/IQEX role", name))).on_hover_text(cat.tr(hint));
        }
    });
    for (i, row) in rows.iter().enumerate() {
        ui.separator();
        ui.push_id(("mode", i), |ui| {
            ui.horizontal(|ui| {
                if is_primary(i) {
                    ui.strong(cat.tr("Primary"));
                } else {
                    let id = ui.id().with("name");
                    let mut text = draft.as_ref().filter(|d| d.0 == id).map_or(&row.name, |d| &d.1).clone();
                    let edit = TextEdit::singleline(&mut text).id(id).desired_width(120.);
                    let edit = ui.add(edit.hint_text(cat.tr("Mode name (required)"))).on_hover_text(cat.tr("Name of this parallel mode, as it appears in the plate's IDEX/IQEX mode selector. Stored in the project by name, so renaming a mode that plates already use makes them fall back to Primary. Cannot be empty — a blank name is replaced with a generated one."));
                    if edit.changed() {
                        *draft = Some((id, text));
                    }
                    if edit.lost_focus()
                        && let Some((_, text)) = draft.take_if(|d| d.0 == id)
                    {
                        action = Some(Action::Name(i, text));
                    }
                    let names = suggestions(&rows, i, grid);
                    ui.add_enabled_ui(!names.is_empty(), |ui| {
                        ui.menu_button("⏷", |ui| {
                            for name in names {
                                if ui.button(name).clicked() {
                                    *draft = None;
                                    action = Some(Action::Name(i, name.into()));
                                    ui.close();
                                }
                            }
                        });
                    });
                    if ui.button("🗑").on_hover_text(cat.tr("Remove mode")).clicked() {
                        action = Some(Action::Remove(i));
                    }
                }
                if let Some(changed) = saved.and_then(|saved| differs(&rows, saved, i)) {
                    let tip = cat.tr("Discard in-session edits to this mode (snap back to saved value)");
                    if ui.add_enabled(changed, Button::new("↺")).on_hover_text(tip).clicked() {
                        *draft = None;
                        action = Some(Action::Reset(i));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(2.);
                    for heads in grid.heads() {
                        ui.horizontal(|ui| {
                            for head in heads {
                                let role = row.roles.get(&head).copied();
                                let (color, name, _) = style(role);
                                let text = RichText::new(format!("T{}", head + 1)).color(Color32::WHITE);
                                let button = Button::new(text).fill(color).min_size(Vec2::splat(24.));
                                let fixed = is_primary(i) || role == Some(Role::Primary);
                                // A fixed head keeps its color: a disabled button would fade.
                                let button = button.sense(if fixed { Sense::hover() } else { Sense::click() });
                                let button = ui.add(button).on_hover_text(cat.context("IDEX/IQEX role", name));
                                if button.clicked() {
                                    action = Some(Action::Turn(i, head));
                                }
                            }
                        });
                    }
                });
                let mut text = row.gcode.clone();
                let width = (ui.available_width() - 32.).clamp(70., 220.);
                let field = ui.add_sized([width, 54.], TextEdit::multiline(&mut text).font(TextStyle::Monospace).desired_rows(3));
                let hint = "G-code emitted once at the start of a print that uses this mode, before the machine start G-code. This is where the printer is put into the matching firmware mode — for example a Klipper SET_PRINT_MODE call or a RepRapFirmware M567 — since the slicer only emits the Primary tool's paths and the firmware drives the Copy / Mirror tools.\n\nPlaceholders are supported; use the edit button to browse them. Leave empty if the mode needs no firmware setup.";
                if field.on_hover_text(cat.tr(hint)).changed() {
                    action = Some(Action::Template(i, text));
                }
                let edit = edit_icon.clone().map_or_else(|| Button::new(cat.tr("Edit")), |icon| {
                    Button::image(icon.fit_to_exact_size(Vec2::splat(20.))).frame(false)
                });
                if ui.add(edit).on_hover_text(cat.tr("Edit G-code / browse placeholders")).clicked() {
                    action = Some(Action::Code(i));
                }
            });
        });
    }
    action
}

impl App {
    pub fn change_modes(&mut self, action: Action) {
        let old = self.editor.scene.config.clone();
        let saved = self.settings.bundle.as_ref().and_then(|b| {
            let machines = b.collection(Kind::Machine);
            Some(&machines.find(&machines.edited.as_ref()?.name)?.config)
        });
        let mut rows = rows(&old);
        let renamed = if let Action::Name(i, _) = action { Some((i, rows[i].name.clone())) } else { None };
        if let Action::Code(index) = action {
            let change = fields::Change {
                key: "imex_mode_gcodes",
                value: Value::Strings(rows.iter().map(|r| r.gcode.clone()).collect()).into(),
                scope: fields::Scope::Global,
                index,
                kind: Kind::Machine,
                bambu: false,
                wrapping: false,
                answers: Default::default(),
                revision: self.editor.revision,
            };
            let code =
                crate::gcode_dialog::CodeEditor::new(rows[index].gcode.clone(), change.key, &self.editor.scene.config);
            self.settings.code = Some((change, code));
            return;
        }
        if let Action::Template(i, ref text) = action
            && rows[i].gcode == *text
        {
            return;
        }
        let template = matches!(action, Action::Template(_, _));
        let mut gone = change(&mut rows, saved.unwrap_or(&old), Grid::new(&old), action);
        if let Some((i, before)) = renamed
            && rows[i].name != before
        {
            self.settings.renamed_modes.push([before, rows[i].name.clone()]);
        }
        // A plate may still hold the name that a removed mode had before.
        for [before, after] in self.settings.renamed_modes.iter().rev() {
            if gone.contains(after) && !rows.iter().any(|r| r.name == *before) {
                gone.push(before.clone());
            }
        }
        let mut new = old.clone();
        write(&mut new, &rows);
        if template || !old.diff(&new).is_empty() {
            let result = if template {
                // A keystroke edits a printer setting, not the scene's undo history.
                self.editor.configure_fields(|s| {
                    s.config = new;
                    Ok(())
                })
            } else {
                self.editor.edit(|s| {
                    s.config = new;
                    for plate in &mut s.plates.plates {
                        if plate
                            .config
                            .string("imex_parallel_mode")
                            .is_some_and(|mode| gone.iter().any(|name| name == mode))
                        {
                            plate.config.remove("imex_parallel_mode");
                        }
                    }
                    Ok(())
                })
            };
            let synced = result.and_then(|()| {
                self.settings.sync_edits(&old, &self.editor.scene.config, Kind::Machine).map_err(|e| e.to_string())
            });
            if let Err(e) = synced {
                self.message = e;
            }
        }
    }
}
#[cfg(test)]
mod tests;
