//! PrintHostDialogs.cpp: what is asked before a file goes to the printer.
use super::*;
use crate::{
    controls::{self, Modal},
    look::{self, Look},
    release_dialogs::message_box,
};
use orca_config::enums::{BedType, ConfigEnum};
use std::collections::BTreeMap;

/// The settings that a printer remembers from one file to the next, in the section "recent".
const PATH: &str = "printhost_path";
const GROUP: &str = "printhost_group";
const STORAGE: &str = "printhost_storage";
const HINT: &str = "Use forward slashes ( / ) as a directory separator if needed.";

#[derive(Default)]
pub(crate) struct SendFile {
    pub bundle: bool,
    pub revision: (u64, usize),
    pub name: String,
    pub groups: Vec<String>,
    pub storage: Vec<Storage>,
    pub group: usize,
    pub store: usize,
    /// The printer can start on its own.
    pub print: bool,
    /// Whether the Device tab opens when the file has arrived.
    pub switch: bool,
    pub extra: Extra,
    /// The part of the name that is selected when the window opens.
    pub select: Option<(usize, usize)>,
    pub asked: Option<(Action, Asked)>,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Asked {
    Suffix,
    /// "Is printer clean", for a printer at Prusa Connect.
    Clean,
}
#[derive(Default)]
pub(crate) enum Extra {
    #[default]
    None,
    Elegoo(Elegoo),
    Creality(Creality),
    Flashforge(Flashforge),
}
#[derive(Default)]
pub(crate) struct Elegoo {
    print: bool,
    timelapse: bool,
    leveling: bool,
    smooth: bool,
    /// The build plate of the project.
    bed: i32,
}
#[derive(Default)]
pub(crate) struct Creality {
    reading: Option<mpsc::Receiver<hosts::CrealityPrinter>>,
    status: &'static str,
    /// The printer takes several filaments.
    printer: Option<String>,
    self_test: bool,
    notice: &'static str,
    slots: Vec<Slot>,
    /// Colour and type of the filaments of the project, and the slot of each.
    filaments: Vec<(String, String)>,
    chosen: Vec<usize>,
    /// Only this one may be changed, as it comes from the external spool.
    locked: Option<usize>,
}
pub(crate) struct Slot {
    tool: String,
    kind: String,
    color: String,
    box_id: i64,
    id: i64,
}
#[derive(Default)]
pub(crate) struct Flashforge {
    leveling: bool,
    timelapse: bool,
    station: bool,
    has_station: bool,
    flow: bool,
    /// Whether the printer can calibrate the flow.
    has_flow: bool,
    /// The user changes filaments by hand.
    manual: bool,
    slots: Vec<hosts::FlashforgeMaterialSlot>,
    filaments: Vec<Used>,
    picking: Option<usize>,
}
pub(crate) struct Used {
    id: usize,
    kind: String,
    color: String,
    slot: i32,
}

impl SendFile {
    pub fn suffix(&self) -> &'static str {
        if self.bundle { ".3mf" } else { ".gcode" }
    }
    pub fn upload(&self, source: &Path, action: Action) -> Upload {
        let mut upload = Upload {
            source: source.to_owned(),
            destination: self.name.clone(),
            action,
            storage: self.storage.get(self.store).map(|s| s.path.clone()).unwrap_or_default(),
            group: self.groups.get(self.group).cloned().unwrap_or_default(),
            use_3mf: self.bundle,
            extended: self.extended(),
        };
        if self.bundle {
            upload.extended.insert("plateindex".into(), (self.revision.1 + 1).to_string());
        }
        upload
    }
    fn extended(&self) -> BTreeMap<String, String> {
        let flag = |on: bool| i32::from(on).to_string();
        match &self.extra {
            Extra::None => BTreeMap::new(),
            Extra::Elegoo(e) => BTreeMap::from([
                ("bedType".into(), e.plate().to_string()),
                ("timeLapse".into(), flag(e.timelapse)),
                ("heatedBedLeveling".into(), flag(e.leveling)),
            ]),
            Extra::Creality(c) => {
                let mut out = BTreeMap::from([("enableSelfTest".into(), flag(c.self_test))]);
                for (i, slot) in c.chosen.iter().enumerate() {
                    let Some(slot) = c.slots.get(*slot) else { continue };
                    let tool = char::from(b'A'.saturating_add(i as u8));
                    let row = format!("T1{tool}\t{}\t{}\t{}\t{}", slot.kind, slot.color, slot.box_id, slot.id);
                    out.insert(format!("colorMatch_{i}"), row);
                }
                out
            }
            Extra::Flashforge(f) => {
                let used = f.filaments.iter().filter(|_| f.station);
                let rows: Vec<_> = used
                    .filter_map(|used| {
                        let slot = f.slots.iter().find(|s| used.slot > 0 && s.slot_id == used.slot)?;
                        Some(serde_json::json!({
                            "toolId": used.id,
                            "slotId": slot.slot_id,
                            "materialName": slot.material_name,
                            "toolMaterialColor": used.color,
                            "slotMaterialColor": slot.material_color,
                        }))
                    })
                    .collect();
                BTreeMap::from([
                    ("levelingBeforePrint".into(), flag(f.leveling)),
                    ("timeLapseVideo".into(), flag(f.timelapse)),
                    ("useMatlStation".into(), flag(f.station)),
                    ("flowCalibration".into(), flag(f.flow)),
                    ("gcodeToolCnt".into(), rows.len().to_string()),
                    ("materialMappings".into(), serde_json::Value::Array(rows).to_string()),
                ])
            }
        }
    }
}

impl Elegoo {
    fn plate(&self) -> i32 {
        if self.smooth { BedType::Pc } else { BedType::Pte }.to_i32()
    }
}
impl Creality {
    fn found(&mut self, printer: hosts::CrealityPrinter) {
        self.reading = None;
        self.status = "";
        if !printer.reachable {
            self.status = "Could not connect to the printer. Check that it is on, then reopen this dialog.";
            return;
        }
        if !printer.multi_color {
            return;
        }
        self.printer = Some(printer.model_name);
        self.slots = slots(&printer.boxes);
        if self.slots.is_empty() {
            self.notice = if printer.no_cfs {
                "The printer reports no CFS connected, so the print will use the external spool."
            } else {
                "The printer did not report any filament slots, so the print will use the external spool."
            };
            return;
        }
        let slots = &self.slots;
        let best = |(i, (color, kind)): (usize, &(String, String))| {
            let same = |s: &Slot| s.kind == *kind && rgba(&s.color) == rgba(color);
            let find = |spool: bool, fits: &dyn Fn(&Slot) -> bool| {
                slots.iter().position(|s| (s.box_id == 0) == spool && fits(s))
            };
            let kind = |s: &Slot| s.kind == *kind;
            let found = find(false, &same).or_else(|| find(false, &kind));
            let found = found.or_else(|| find(true, &same)).or_else(|| find(true, &kind));
            found.unwrap_or(if i < slots.len() { i } else { 0 })
        };
        self.chosen = self.filaments.iter().enumerate().map(best).collect();
        self.locked = self.chosen.iter().position(|&slot| self.slots[slot].box_id == 0);
    }
}
/// The slots in the answer to `boxsInfo`.
fn slots(boxes: &str) -> Vec<Slot> {
    let info: serde_json::Value = serde_json::from_str(boxes).unwrap_or_default();
    let mut out = Vec::new();
    for unit in info["boxsInfo"]["materialBoxs"].as_array().into_iter().flatten() {
        let (Some(box_id), Some(materials)) = (unit["id"].as_i64(), unit["materials"].as_array()) else { break };
        // A unit that is off. The spool holder has another type and is always there.
        if unit["type"].as_i64().unwrap_or(0) == 0 && unit["state"].as_i64().unwrap_or(0) != 1 {
            continue;
        }
        for material in materials {
            let Some(id) = material["id"].as_i64() else { return out };
            let mut color = material["color"].as_str().unwrap_or("#FFFFFF").to_owned();
            // Creality writes "#0RRGGBB".
            if color.len() == 8 && color.starts_with('#') && color.is_char_boundary(2) {
                color.remove(1);
            }
            let letter = char::from(b'A'.saturating_add(id as u8));
            let kind = material["type"].as_str().unwrap_or_default().into();
            out.push(Slot { tool: format!("{box_id}{letter}"), kind, color, box_id, id });
        }
    }
    out
}

impl Flashforge {
    fn new(has_station: bool, slots: Vec<hosts::FlashforgeMaterialSlot>) -> Self {
        Self { has_station, slots, ..Default::default() }
    }
    /// The slot with the same material and the closest colour for each filament.
    fn assign(&mut self) {
        for used in &mut self.filaments {
            let color = rgba(&used.color);
            let distance = |s: &&hosts::FlashforgeMaterialSlot| {
                let other = rgba(&s.material_color);
                (0..3).map(|i| (i64::from(color[i]) - i64::from(other[i])).pow(2)).sum::<i64>()
            };
            let slot = self.slots.iter().filter(|s| fits(s, &used.kind)).min_by_key(distance);
            used.slot = slot.map_or(0, |s| s.slot_id);
        }
    }
    /// `validate_before_close`
    fn problem(&self) -> Option<&'static str> {
        if !self.station {
            return (self.filaments.len() > 1 && !self.manual)
                .then_some("This plate uses multiple materials. Enable IFS and assign each tool to a printer slot.");
        }
        self.filaments.iter().find_map(|used| {
            if used.slot <= 0 {
                return Some("Each project material must be assigned to an IFS slot before printing.");
            }
            match self.slots.iter().find(|s| s.slot_id == used.slot) {
                Some(slot) if slot.has_filament => (!fits(slot, &used.kind))
                    .then_some("Each project material must match the material loaded in the selected IFS slot."),
                _ => Some("Each project material must be assigned to a loaded IFS slot before printing."),
            }
        })
    }
}
fn fits(slot: &hosts::FlashforgeMaterialSlot, kind: &str) -> bool {
    let (needed, loaded) = (material(kind), material(&slot.material_name));
    slot.has_filament && !needed.is_empty() && needed == loaded
}
/// `normalize_material`: printers name materials in their own way.
fn material(name: &str) -> String {
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    let has = |part| name.contains(part);
    let known = if has("SILK") {
        "SILK"
    } else if has("PLA") {
        if has("CF") { "PLACF" } else { "PLA" }
    } else if has("PETG") && has("CF") {
        "PETGCF"
    } else if has("ABS") || has("ASA") {
        "ABS"
    } else if has("PETG") {
        "PETG"
    } else if has("TPU") || has("TPE") || has("FLEX") {
        "TPU"
    } else {
        return name;
    };
    known.into()
}
/// `to_wx_colour`
fn rgba(text: &str) -> [u8; 4] {
    let text = text.trim();
    let text = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    let digits = text.strip_prefix('#').unwrap_or(text);
    if matches!(digits.len(), 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        orca_config::flush::parse_color4(&format!("#{digits}"))
    } else {
        [0x99, 0x99, 0x99, 255]
    }
}
fn color(text: &str) -> Color32 {
    let [r, g, b, _] = rgba(text);
    Color32::from_rgb(r, g, b)
}
fn luminance(c: Color32) -> f32 {
    (0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())) / 255.
}
/// `contrasting_text_color`
fn ink(back: Color32) -> Color32 {
    if luminance(back) < 0.6 { Color32::WHITE } else { Color32::from_rgb(0x30, 0x30, 0x30) }
}

/// `wxTextCtrl` as GTK draws it.
fn name_field(ui: &mut Ui, text: &mut String, select: Option<(usize, usize)>) {
    use egui::text::{CCursor, CCursorRange};
    let look = Look::of(ui);
    ui.visuals_mut().selection.bg_fill = look.table_selection();
    ui.visuals_mut().selection.stroke.color = Color32::WHITE;
    let edit = TextEdit::singleline(text).id_salt("file name").frame(false).margin(vec2(9., 5.));
    let edit = edit.font(FontId::proportional(look::TEXT)).vertical_align(Align::Center);
    let r = ui.add_sized(vec2(ui.available_width(), 34.), edit);
    let line = if r.has_focus() { Stroke::new(2., look.table_selection()) } else { Stroke::new(1., look.line) };
    ui.painter().rect_stroke(r.rect, 5., line, StrokeKind::Inside);
    if let Some((from, to)) = select {
        r.request_focus();
        let mut state = TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        state.store(ui.ctx(), r.id);
    }
}
/// A box to tick with words in the font `Label::Body_13`, whether it was changed.
fn option(ui: &mut Ui, left: f32, enabled: bool, on: &mut bool, words: &str) -> bool {
    let look = Look::of(ui);
    let words = ui.painter().layout_no_wrap(words.into(), FontId::proportional(13.), look.pick(0x323A3D, 0xE5E5E4));
    let (row, _) = ui.allocate_exact_size(vec2(left + 26. + words.size().x, 22.), Sense::hover());
    let place = Rect::from_min_size(row.min + vec2(left + 2., 2.), Vec2::splat(18.));
    let mut child = ui.new_child(UiBuilder::new().max_rect(place).id_salt(words.text()));
    let changed = child.add_enabled_ui(enabled, |ui| look::check(ui, on)).inner.changed();
    ui.painter().galley(pos2(row.left() + left + 24., row.center().y - words.size().y / 2.), words, look.text);
    changed
}
fn small(ui: &mut Ui, left: f32, text: &str, ink: Color32, wrap: f32) {
    let galley = ui.painter().layout(text.into(), FontId::proportional(13.), ink, wrap);
    let (row, _) = ui.allocate_exact_size(vec2(left + galley.size().x, galley.size().y), Sense::hover());
    ui.painter().galley(row.min + vec2(left, 0.), galley, ink);
}

impl App {
    fn recent_choice(&self, key: &str) -> String {
        self.desktop.config.settings["recent"][key].as_str().unwrap_or_default().to_owned()
    }
    fn remember_choice(&mut self, key: &str, value: impl Into<String>) {
        self.desktop.config.settings["recent"][key] = value.into().into();
        self.desktop.dirty = true;
    }
    /// The window opens with what was chosen for the last file.
    pub(super) fn open_send(&mut self, ctx: &Context, mut send: SendFile) {
        let mut path = self.recent_choice(PATH);
        if !path.is_empty() && !path.ends_with('/') {
            path.push('/');
        }
        let start = path.chars().count();
        let stem = Path::new(&send.name).file_stem().unwrap_or_default().to_string_lossy().chars().count();
        send.select = Some((start, start + stem));
        send.name.insert_str(0, &path);
        let (group, storage) = (self.recent_choice(GROUP), self.recent_choice(STORAGE));
        send.group = send.groups.iter().position(|g| *g == group).unwrap_or(0);
        send.store = send.storage.iter().position(|s| s.name == storage).unwrap_or(0);
        send.switch = self.desktop.flag("open_device_tab_post_upload");
        let chosen = |key: &str| self.recent_choice(key);
        let config = &self.editor.scene.config;
        let model = config.string("printer_model").unwrap_or_default();
        let list = |key: &str| config.strings(key).unwrap_or_default().to_vec();
        match &mut send.extra {
            Extra::None => {}
            Extra::Elegoo(e) => {
                e.print = chosen("elegoolink_upload_and_print") == (Action::StartPrint as i32).to_string();
                e.timelapse = chosen("elegoolink_timelapse") == "1";
                e.leveling = chosen("elegoolink_heated_bed_leveling") == "1";
                e.smooth = chosen("elegoolink_bed_type") == BedType::Pc.to_i32().to_string();
                e.bed = config.get("curr_bed_type").and_then(|v| v.get_int().ok()).unwrap_or(0);
            }
            Extra::Creality(c) => {
                c.self_test = chosen("crealityprint_enable_self_test").parse::<i32>().is_ok_and(|v| v != 0);
                c.filaments = list("filament_colour").into_iter().zip(list("filament_type")).collect();
                c.status = "Reading the printer's filament slots...";
                let host = hosts::CrealityPrint(hosts::connection(&self.printers.config));
                let (tx, rx) = mpsc::channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(host.read_printer());
                    ctx.request_repaint();
                });
                c.reading = Some(rx);
            }
            Extra::Flashforge(f) => {
                f.leveling = matches!(chosen("flashforge_leveling_before_print").as_str(), "" | "1");
                f.timelapse = chosen("flashforge_timelapse_video") == "1";
                f.manual = config.bool("manual_filament_change") == Some(true);
                f.station = f.has_station && !f.manual;
                f.has_flow = matches!(model, "Flashforge Creator 5" | "Flashforge Creator 5 Pro");
                let plate = send.revision.1;
                let sliced = self.output.as_ref().map(|(_, out)| out.path(plate).with_file_name("sliced.gcode.3mf"));
                let needs = sliced.and_then(|file| orca_project::read_plate_needs(&file, plate + 1).ok());
                let colors = list("filament_colour");
                f.filaments = needs
                    .into_iter()
                    .flat_map(|needs| needs.filaments)
                    .map(|(id, _)| Used {
                        id,
                        kind: Some(config.get_filament_type(id).0)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Unknown")
                            .into(),
                        color: colors.get(id).filter(|c| !c.is_empty()).cloned().unwrap_or("#FFFFFF".into()),
                        slot: 0,
                    })
                    .collect();
                f.assign();
            }
        }
        self.printers.send = Some(send);
    }

    pub(super) fn send_window(&mut self, ctx: &Context) {
        let Some(mut send) = self.printers.send.take() else { return };
        if let Extra::Creality(c) = &mut send.extra
            && let Some(reading) = &c.reading
        {
            match reading.try_recv() {
                Ok(printer) => c.found(printer),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    c.reading = None;
                    c.status = "Could not read the printer. Close this dialog and try again.";
                }
            }
        }
        let mut chosen = None;
        if !matches!(send.asked, Some((_, Asked::Clean))) {
            let logo = self.icon("OrcaSlicer");
            let response = Modal::new(Id::new("send")).margin(10).show(ctx, |ui| {
                controls::title(ui, self.tr("Send G-code to printer host"));
                self.send_form(ui, &mut send, logo)
            });
            if response.should_close() && send.asked.is_none() && !picks(&send) {
                return;
            }
            match response.inner {
                Some(None) => return,
                Some(Some(action)) if send.name.to_lowercase().ends_with(send.suffix()) => chosen = Some(action),
                Some(Some(action)) => send.asked = Some((action, Asked::Suffix)),
                None => {}
            }
            self.slot_window(ctx, &mut send);
        }
        if let Some((action, asked)) = send.asked {
            let logo = self.icon("OrcaSlicer");
            let (title, text, answers) = match asked {
                Asked::Suffix => {
                    let text = self.tr("Upload filename doesn't end with \"%s\". Do you wish to continue?");
                    ("OrcaSlicer".into(), text.replace("%s", send.suffix()), ["Yes", "No"])
                }
                Asked::Clean => {
                    let text = "Is the printer ready? Is the print sheet in place, empty and clean?";
                    (self.tr("Upload and Print"), self.tr(text), ["OK", "Cancel"])
                }
            };
            let [yes, no] = answers.map(|a| self.tr(a));
            match (message_box(ctx, "send question", (&title, &text), logo, &[&yes, &no]), asked) {
                (Some(0), Asked::Suffix) => {
                    send.asked = None;
                    chosen = Some(action);
                }
                (Some(0), Asked::Clean) => return self.finish_send(send, action),
                (Some(_), Asked::Suffix) => send.asked = None,
                (Some(_), Asked::Clean) => return,
                (None, _) => {}
            }
        }
        if let Some(action) = chosen {
            if let Extra::Flashforge(f) = &send.extra
                && let Some(problem) = f.problem()
            {
                self.connection_error(self.tr(problem));
            } else {
                self.keep_choices(&send, action);
                let connect = self.printers.config.get("host_type").and_then(|v| v.get_int().ok())
                    == Some(orca_config::enums::PrintHostType::PrusaConnect.to_i32());
                if !(connect && action == Action::StartPrint) {
                    return self.finish_send(send, action);
                }
                send.asked = Some((action, Asked::Clean));
            }
        }
        self.printers.send = Some(send);
    }

    /// `EndModal`
    fn keep_choices(&mut self, send: &SendFile, action: Action) {
        let flag = |on: bool| if on { "1" } else { "0" };
        self.remember_choice(PATH, send.name.rfind('/').map_or("", |end| &send.name[..=end]));
        if let Some(group) = send.groups.get(send.group) {
            self.remember_choice(GROUP, group);
        }
        if send.storage.len() > 1 {
            self.remember_choice(STORAGE, &send.storage[send.store].name);
        }
        match &send.extra {
            Extra::Elegoo(e) => {
                self.remember_choice("elegoolink_upload_and_print", (action as i32).to_string());
                self.remember_choice("elegoolink_timelapse", flag(e.timelapse));
                self.remember_choice("elegoolink_heated_bed_leveling", flag(e.leveling));
                self.remember_choice("elegoolink_bed_type", e.plate().to_string());
            }
            Extra::Flashforge(f) => {
                self.remember_choice("flashforge_leveling_before_print", flag(f.leveling));
                self.remember_choice("flashforge_timelapse_video", flag(f.timelapse));
                self.remember_choice("flashforge_use_material_station", flag(f.station));
            }
            Extra::None | Extra::Creality(_) => {}
        }
        self.desktop.config.settings["app"]["open_device_tab_post_upload"] = send.switch.into();
    }

    /// The answer is an upload with its action, or nothing for "Cancel".
    fn send_form(&mut self, ui: &mut Ui, send: &mut SendFile, logo: Option<Image<'_>>) -> Option<Option<Action>> {
        const LEFT: f32 = 25. + 64. + 20. - 10.;
        let look = Look::of(ui);
        let font = FontId::proportional(look::TEXT);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let hint = ui.painter().layout_no_wrap(self.tr(HINT), font.clone(), look.text);
        let wide = hint.size().x;
        ui.set_width(LEFT + wide);
        ui.add_space(10.);
        let top = ui.cursor().min;
        if let Some(logo) = logo {
            logo.paint_at(ui, Rect::from_min_size(top + vec2(15., 0.), Vec2::splat(64.)));
        }
        let place = Rect::from_min_size(top + vec2(LEFT, 0.), vec2(wide, 0.));
        let mut column = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::top_down(Align::Min)));
        {
            let ui = &mut column;
            ui.set_width(wide);
            if let Extra::Elegoo(_) = send.extra {
                ui.scope(|ui| {
                    ui.set_max_width(wide - 16.);
                    name_field(ui, &mut send.name, send.select.take());
                });
                ui.add_space(4.);
            } else {
                name_field(ui, &mut send.name, send.select.take());
            }
            let (row, _) = ui.allocate_exact_size(vec2(wide, 19.), Sense::hover());
            ui.painter().galley(row.left_center() - vec2(0., hint.size().y / 2.), hint, look.text);
            ui.add_space(15.);
            self.send_places(ui, send, &font);
            option(ui, 0., true, &mut send.switch, &self.tr("Switch to Device tab after upload."));
            ui.add_space(15.);
            match &mut send.extra {
                Extra::None => {}
                Extra::Elegoo(e) => self.elegoo_form(ui, e),
                Extra::Creality(c) => self.creality_form(ui, c, wide),
                Extra::Flashforge(f) => self.flashforge_form(ui, f),
            }
        }
        let used = column.min_rect().height().max(64.);
        ui.allocate_rect(Rect::from_min_size(top, vec2(LEFT + wide, used)), Sense::hover());
        let elegoo = if let Extra::Elegoo(e) = &send.extra { Some(e.print) } else { None };
        let ready = !matches!(&send.extra, Extra::Creality(c) if c.reading.is_some());
        let mut answer = None;
        controls::answers(ui, |ui| {
            if controls::main(ui, true, self.tr("Upload")).clicked() {
                let start = elegoo == Some(true);
                answer = Some(Some(if start { Action::StartPrint } else { Action::None }));
            }
            if send.print && elegoo.is_none() && controls::main(ui, ready, self.tr("Upload and Print")).clicked() {
                answer = Some(Some(Action::StartPrint));
            }
            if controls::other(ui, true, self.tr("Cancel")).clicked() {
                answer = Some(None);
            }
        });
        answer
    }
    /// The file groups of Repetier and the storages of PrusaLink.
    fn send_places(&self, ui: &mut Ui, send: &mut SendFile, font: &FontId) {
        let look = Look::of(ui);
        let label = |ui: &mut Ui, text: String| {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 19.), Sense::hover());
            ui.painter().text(row.left_center(), Align2::LEFT_CENTER, text, font.clone(), look.text);
        };
        let choose = |ui: &mut Ui, now: &mut usize, names: &[&str]| {
            let r = look::choice(ui, vec2(200., 34.), 5, names.get(*now).copied().unwrap_or_default(), None);
            controls::list(&r, |ui| {
                for (i, name) in names.iter().enumerate() {
                    controls::row_value(ui, now, i, *name);
                }
            });
            ui.add_space(30.);
        };
        if !send.groups.is_empty() {
            label(ui, self.tr("Group"));
            let names: Vec<&str> = send.groups.iter().map(String::as_str).collect();
            choose(ui, &mut send.group, &names);
        }
        let storage = self.tr("Upload to storage");
        match send.storage.as_slice() {
            [] => {}
            [only] => label(ui, format!("{storage}: {}", only.name)),
            all => {
                label(ui, storage + ":");
                let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
                choose(ui, &mut send.store, &names);
            }
        }
    }
    fn elegoo_form(&self, ui: &mut Ui, e: &mut Elegoo) {
        option(ui, 0., true, &mut e.print, &self.tr("Upload and Print"));
        ui.add_space(15.);
        if !e.print {
            return;
        }
        for (on, text) in [(&mut e.timelapse, "Time-lapse"), (&mut e.leveling, "Heated Bed Leveling")] {
            option(ui, 16., true, on, &self.tr(text));
            ui.add_space(15.);
        }
        for (side, text) in [(false, "Textured Build Plate (Side A)"), (true, "Smooth Build Plate (Side B)")] {
            ui.horizontal(|ui| {
                ui.set_min_height(22.);
                ui.add_space(18.);
                let words = RichText::new(self.tr(text)).size(13.);
                controls::radio_value(ui, &mut e.smooth, side, words);
            });
            ui.add_space(15.);
        }
        if e.bed != e.plate() {
            let text = "The selected bed type does not match the file. Please confirm before starting the print.";
            small(ui, 16., &self.tr(text), Color32::from_rgb(0xFF, 0x10, 0x01), 350.);
        }
        ui.add_space(15.);
    }
    fn creality_form(&mut self, ui: &mut Ui, c: &mut Creality, wide: f32) {
        let look = Look::of(ui);
        let ink = look.pick(0x323A3D, 0xE5E5E4);
        if !c.status.is_empty() {
            small(ui, 0., &self.tr(c.status), ink, wide);
        }
        let Some(printer) = &c.printer else { return };
        // `wxStaticBox`: the title is above a frame.
        let title = self.tr("Printer: %s").replace("%s", printer);
        let (row, _) = ui.allocate_exact_size(vec2(wide, 20.), Sense::hover());
        let font = FontId::proportional(look::TEXT);
        ui.painter().text(row.left_center(), Align2::LEFT_CENTER, title, font, look.text);
        let frame = Frame::NONE
            .stroke(Stroke::new(1., look.line))
            .inner_margin(Margin { bottom: 5, right: 5, ..Default::default() })
            .show(ui, |ui| {
                ui.set_width(wide - 12.);
                let changed = option(ui, 0., true, &mut c.self_test, &self.tr("Calibrate before printing"));
                ui.add_space(15.);
                if !c.notice.is_empty() {
                    small(ui, 0., &self.tr(c.notice), ink, wide - 12.);
                } else if !c.chosen.is_empty() {
                    small(ui, 0., &self.tr("Filament Mapping:"), ink, wide - 12.);
                    ui.add_space(4.);
                    for i in 0..c.chosen.len() {
                        self.creality_row(ui, c, i);
                        ui.add_space(4.);
                    }
                }
                changed
            });
        if frame.inner {
            self.remember_choice("crealityprint_enable_self_test", if c.self_test { "1" } else { "0" });
        }
    }
    fn creality_row(&self, ui: &mut Ui, c: &mut Creality, i: usize) {
        let look = Look::of(ui);
        let ink = look.pick(0x323A3D, 0xE5E5E4);
        let font = FontId::proportional(13.);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
        let (shade, kind) = &c.filaments[i];
        let swatch = |at: f32| Rect::from_min_size(pos2(at, row.center().y - 8.), Vec2::splat(16.));
        ui.painter().rect_filled(swatch(row.left()), 0., color(shade));
        let name = format!("{} ({kind})", i + 1);
        let words = ui.painter().layout_no_wrap(name, font.clone(), ink);
        let next = row.left() + 20. + words.size().x.max(80.) + 8.;
        ui.painter().galley(pos2(row.left() + 20., row.center().y - words.size().y / 2.), words, ink);
        ui.painter().text(pos2(next, row.center().y), Align2::LEFT_CENTER, "→", font, ink);
        let label = |slot: &Slot| {
            if slot.box_id == 0 {
                self.tr("Ext - %s").replace("%s", &slot.kind)
            } else {
                format!("{} - {}", slot.tool, slot.kind)
            }
        };
        let place = Rect::from_min_size(pos2(next + 24., row.top()), vec2(112., 30.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(place).id_salt(("slot", i)));
        if c.locked.is_some_and(|only| only != i) {
            child.disable();
        }
        let now = c.chosen[i];
        let text = format!("      {}", label(&c.slots[now]));
        let r = look::choice(&mut child, place.size(), 0, &text, None);
        child.painter().rect_filled(swatch(place.left() + 24.), 0., color(&c.slots[now].color));
        let picked = controls::list(&r, |ui| {
            let mut picked = None;
            for (at, slot) in c.slots.iter().enumerate() {
                let r = controls::row(ui, at == now, format!("      {}", label(slot)));
                let place = Rect::from_center_size(r.rect.left_center() + vec2(32., 0.), Vec2::splat(16.));
                ui.painter().rect_filled(place, 0., color(&slot.color));
                if r.clicked() {
                    picked = Some(at);
                }
            }
            picked
        });
        if let Some(at) = picked.flatten() {
            c.chosen[i] = at;
            c.locked = (c.slots[at].box_id == 0).then_some(i);
        }
    }
    fn flashforge_form(&self, ui: &mut Ui, f: &mut Flashforge) {
        let look = Look::of(ui);
        option(ui, 0., true, &mut f.leveling, &self.tr("Leveling before print"));
        ui.add_space(6.);
        option(ui, 0., true, &mut f.timelapse, &self.tr("Time-lapse"));
        ui.add_space(6.);
        if option(ui, 0., f.has_station, &mut f.station, &self.tr("Enable IFS")) {
            if f.station {
                f.assign();
            } else {
                f.filaments.iter_mut().for_each(|used| used.slot = 0);
            }
        }
        ui.add_space(6.);
        if f.has_flow {
            option(ui, 0., true, &mut f.flow, &self.tr("Flow calibration"));
            ui.add_space(6.);
        }
        let n = f.slots.len();
        let status = if f.has_station {
            let [one, many] = ["Detected %d IFS slot on printer.", "Detected %d IFS slots on printer."];
            self.cat.plural(one, many, n as u32).replace("%d", &n.to_string())
        } else {
            self.tr("This printer does not report a material station.")
        };
        ui.add_space(4.);
        small(ui, 0., &status, look.text, f32::INFINITY);
        ui.add_space(4.);
        if !f.station {
            return;
        }
        ui.add_space(10.);
        if f.filaments.is_empty() {
            let text = self.tr("Slice the plate first to get project material information.");
            small(ui, 2., &text, look.text, f32::INFINITY);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(10.);
            for (i, used) in f.filaments.iter().enumerate() {
                let slot = f.slots.iter().find(|s| used.slot > 0 && s.slot_id == used.slot);
                if material_card(ui, used, slot, f.picking == Some(i)) {
                    f.picking = Some(i);
                }
            }
        });
        ui.add_space(10.);
    }
    /// `FlashforgeSlotDialog`
    fn slot_window(&self, ctx: &Context, send: &mut SendFile) {
        let Extra::Flashforge(f) = &mut send.extra else { return };
        let Some(i) = f.picking else { return };
        let mut picked = None;
        let response = Modal::new(Id::new("slot")).margin(0).show(ctx, |ui| {
            controls::title(ui, self.tr("Choose a slot for the selected color"));
            ui.set_width(460.);
            ui.set_min_height(210.);
            let look = Look::of(ui);
            ui.vertical_centered(|ui| {
                ui.add_space(12.);
                ui.label(RichText::new(self.tr("Material in the material station")).font(look::bold(ui, 13.)));
                ui.add_space(12.);
                let (row, _) = ui.allocate_exact_size(vec2(4. * 68. + 3. * 12., 92.), Sense::hover());
                for n in 0..4 {
                    let place = Rect::from_min_size(row.min + vec2(n as f32 * 80., 0.), vec2(68., 92.));
                    let slot = f.slots.iter().find(|s| s.slot_id == n + 1);
                    let usable = slot.is_some_and(|s| fits(s, &f.filaments[i].kind));
                    if self.slot_card(ui, place, n + 1, slot, usable) {
                        picked = Some(n + 1);
                    }
                }
                ui.add_space(12.);
                ui.colored_label(look.soft, self.tr("Only materials of the same type can be selected."));
                ui.add_space(12.);
            });
        });
        if let Some(slot) = picked {
            f.filaments[i].slot = slot;
        }
        if picked.is_some() || response.should_close() {
            f.picking = None;
        }
    }
    /// `FlashforgeSlotCard`
    fn slot_card(
        &self,
        ui: &Ui,
        place: Rect,
        n: i32,
        slot: Option<&hosts::FlashforgeMaterialSlot>,
        usable: bool,
    ) -> bool {
        let look = Look::of(ui);
        let r = ui.interact(place, ui.id().with(("slot", n)), Sense::click());
        let hovered = r.hovered() && usable;
        let r = r.on_hover_cursor(if usable { CursorIcon::PointingHand } else { CursorIcon::NotAllowed });
        let badge = if usable { look::TEAL } else { look.soft };
        let center = pos2(place.center().x, place.top() + 12.);
        ui.painter().circle_filled(center, 12., if hovered { badge.gamma_multiply(0.8) } else { badge });
        let font = FontId::proportional(13.);
        ui.painter().text(center, Align2::CENTER_CENTER, n.to_string(), font, Color32::WHITE);
        let body = Rect::from_min_size(place.min + vec2(7., 26.), place.size() - vec2(14., 32.));
        let filled = slot.filter(|s| s.has_filament);
        let back = filled.map_or(Color32::from_rgb(0xF6, 0xF6, 0xF6), |s| color(&s.material_color));
        let line = Stroke::new(if hovered { 2. } else { 1. }, look.soft);
        ui.painter().rect(body, 8., back, line, StrokeKind::Middle);
        let name = match filled {
            None => self.tr("Empty"),
            Some(s) if s.material_name.is_empty() => self.tr("Unknown"),
            Some(s) => s.material_name.clone(),
        };
        let mut job = text::LayoutJob::simple_singleline(name, FontId::proportional(12.), ink(back));
        job.wrap = text::TextWrapping::truncate_at_width(body.width() - 8.);
        let words = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(body.center() - words.size() / 2., words, ink(back));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, usable, format!("Slot {n}")));
        usable && r.clicked()
    }
}
fn picks(send: &SendFile) -> bool {
    matches!(&send.extra, Extra::Flashforge(f) if f.picking.is_some())
}
/// `FlashforgeMaterialMapWidget`: a filament of the project above its slot.
fn material_card(ui: &mut Ui, used: &Used, slot: Option<&hosts::FlashforgeMaterialSlot>, selected: bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(72., 58.), Sense::click());
    let above = color(&used.color);
    let below = slot.map_or(Color32::from_rgb(0xDD, 0xDD, 0xDD), |s| color(&s.material_color));
    let [upper, lower] = rect.split_top_bottom_at_fraction(0.5).into();
    let painter = ui.painter();
    painter.rect_filled(upper, CornerRadius { nw: 3, ne: 3, sw: 0, se: 0 }, above);
    painter.rect_filled(lower, CornerRadius { nw: 0, ne: 0, sw: 3, se: 3 }, below);
    if selected {
        painter.rect_stroke(rect, 3., Stroke::new(2., Color32::from_rgb(0, 0xAE, 0x42)), StrokeKind::Inside);
    } else if luminance(above) > 0.95 || luminance(below) > 0.95 {
        painter.rect_stroke(rect, 3., Stroke::new(1., Color32::from_rgb(0xAC, 0xAC, 0xAC)), StrokeKind::Inside);
    }
    let font = |size| FontId::proportional(size);
    let mut words = painter.layout_no_wrap(used.kind.clone(), font(13.), ink(above));
    if words.size().x > 62. {
        words = painter.layout_no_wrap(used.kind.clone(), font(10.), ink(above));
    }
    painter.galley(upper.center() - words.size() / 2., words, ink(above));
    let number = slot.map_or("-".into(), |s| s.slot_id.to_string());
    painter.text(lower.center() - vec2(5., 0.), Align2::CENTER_CENTER, number, font(13.), ink(below));
    let tip = pos2(rect.right() - 14., lower.center().y);
    let corners = vec![tip + vec2(-4., -2.), tip + vec2(4., -2.), tip + vec2(0., 3.)];
    painter.add(Shape::convex_polygon(corners, ink(below), Stroke::NONE));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{} {}", used.id + 1, used.kind)));
    r.clicked()
}

/// What the kind of printer needs in the window, asked before it opens.
pub(super) fn extra(c: &DynamicConfig, elegoo: bool) -> Result<Extra, String> {
    use orca_config::enums::PrintHostType as Host;
    let text = |key| c.string(key).unwrap_or_default().to_owned();
    let kind = c.get("host_type").and_then(|v| v.get_int().ok()).and_then(Host::from_i32);
    Ok(match kind {
        Some(Host::ElegooLink) if elegoo => Extra::Elegoo(Elegoo::default()),
        Some(Host::CrealityPrint) => Extra::Creality(Creality::default()),
        Some(Host::Flashforge)
            if !text("flashforge_serial_number").is_empty() && !text("printhost_apikey").is_empty() =>
        {
            let printer = hosts::Flashforge {
                connection: hosts::connection(c),
                serial_number: text("flashforge_serial_number"),
                klipper: false,
            };
            let (has_station, slots) = printer.material_slots().map_err(|e| e.to_string())?;
            Extra::Flashforge(Flashforge::new(has_station, slots))
        }
        _ => Extra::None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(id: usize, kind: &str, color: &str) -> Used {
        Used { id, kind: kind.into(), color: color.into(), slot: 0 }
    }
    #[test]
    fn creality_filaments_go_to_slots_of_the_same_kind() {
        let boxes = r##"{"boxsInfo":{"materialBoxs":[
            {"id":0,"type":1,"state":0,"materials":[{"id":0,"type":"PETG","color":"#0112233"}]},
            {"id":2,"type":0,"state":0,"materials":[{"id":0,"type":"ABS","color":"#0112233"}]},
            {"id":1,"type":0,"state":1,"materials":[
                {"id":0,"type":"PLA","color":"#0ffffff"},{"id":1,"type":"PLA","color":"#0ff0000"}]}]}}"##;
        let filaments = [("#FF0000", "PLA"), ("#00FF00", "PLA"), ("#00FF00", "TPU")].map(|(a, b)| (a.into(), b.into()));
        let mut c = Creality { filaments: filaments.into(), ..Default::default() };
        let printer = |boxes: &str, no_cfs| hosts::CrealityPrinter {
            reachable: true,
            multi_color: true,
            no_cfs,
            model_name: "K1C".into(),
            boxes: boxes.into(),
        };
        c.found(printer(boxes, false));
        assert_eq!(c.chosen, [2, 1, 2], "the colour, the kind, and otherwise the place");
        assert_eq!(c.locked, None);
        let send = SendFile { extra: Extra::Creality(c), ..Default::default() };
        let extended = send.extended();
        assert_eq!(extended["colorMatch_0"], "T1A\tPLA\t#ff0000\t1\t1");
        assert_eq!(extended["colorMatch_2"], "T1C\tPLA\t#ff0000\t1\t1");
        assert_eq!(extended["enableSelfTest"], "0");
        let mut spool = Creality { filaments: vec![("#00FF00".into(), "PETG".into())], ..Default::default() };
        spool.found(printer(boxes, false));
        assert_eq!((spool.chosen[0], spool.locked), (0, Some(0)));
        let mut none = Creality::default();
        none.found(printer("", true));
        assert!(none.notice.contains("no CFS"));
        none.found(Default::default());
        assert!(none.status.starts_with("Could not connect"));
    }
    #[test]
    fn flashforge_needs_a_fitting_slot_for_each_filament() {
        let slot = |slot_id, name: &str, color: &str| hosts::FlashforgeMaterialSlot {
            slot_id,
            has_filament: !name.is_empty(),
            material_name: name.into(),
            material_color: color.into(),
        };
        let slots = vec![slot(1, "PLA+", "#000000"), slot(2, "Silk PLA", "#FF0000"), slot(3, "PLA Basic", "#EE0000")];
        let mut f = Flashforge::new(true, slots);
        f.filaments = vec![used(0, "PLA", "#FF0000"), used(3, "ASA", "#FF0000")];
        assert!(f.problem().unwrap().contains("multiple materials"));
        f.station = true;
        f.assign();
        assert_eq!(f.filaments.iter().map(|u| u.slot).collect::<Vec<_>>(), [3, 0]);
        assert!(f.problem().unwrap().contains("assigned to an IFS slot"));
        f.filaments[1].slot = 1;
        assert!(f.problem().unwrap().contains("must match"));
        f.filaments[1].slot = 4;
        assert!(f.problem().unwrap().contains("loaded IFS slot"));
        f.filaments.pop();
        assert_eq!(f.problem(), None);
        let send = SendFile { extra: Extra::Flashforge(f), ..Default::default() };
        let extended = send.extended();
        assert_eq!(extended["gcodeToolCnt"], "1");
        let rows: serde_json::Value = serde_json::from_str(&extended["materialMappings"]).unwrap();
        assert_eq!(rows[0]["slotMaterialColor"], "#EE0000");
        for (name, known) in [("PETG-CF", "PETGCF"), ("PLA-CF", "PLACF"), ("Flex 95A", "TPU"), ("PA6", "PA6")] {
            assert_eq!(material(name), known);
        }
    }
    #[test]
    fn elegoo_prints_on_the_chosen_side() {
        let e = Elegoo { smooth: true, timelapse: true, ..Default::default() };
        let send = SendFile { extra: Extra::Elegoo(e), ..Default::default() };
        let extended = send.extended();
        assert_eq!([&extended["bedType"], &extended["timeLapse"], &extended["heatedBedLeveling"]], ["1", "1", "0"]);
    }
}
