//! NotificationManager.cpp. Keep links and their scene revision together.
use super::{
    drives::{self, Drive},
    *,
};
use crate::look::{Look, TEAL};
use orca_config::{DynamicConfig, enums::PrintSequence};
use std::time::{Duration, Instant};
pub(super) mod hints;
mod live;
mod object_info;
mod progress;
mod upload;
pub(super) use upload::{Sent, Upload};

/// `SlicingProgressNotification::get_duration`
const SLICED_SECONDS: u32 = 3;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    ProgressBar,
    /// Of the same level as the slicing progress, but with a time of its own.
    Upload,
    #[expect(dead_code, reason = "the original switches this notification off")]
    Hint,
    Regular,
    PrintInfo,
    PrintInfoShort,
    Important,
    Warning,
    SeriousWarning,
    Error,
}
impl Level {
    fn seconds(self) -> u32 {
        match self {
            Self::ProgressBar => 2,
            Self::Upload => 10,
            Self::Hint => 300,
            Self::Regular => 10,
            Self::PrintInfo => 10,
            Self::PrintInfoShort => 5,
            Self::Important => 20,
            Self::Warning => 0,
            Self::SeriousWarning => 0,
            Self::Error => 0,
        }
    }
}
#[derive(Clone, Default, PartialEq)]
pub(super) struct Jump {
    setting: String,
    object: Option<usize>,
    layer: Option<usize>,
}
#[derive(Clone, PartialEq, Default)]
enum Action {
    #[default]
    None,
    Export(PathBuf, Option<Drive>),
    Jump(Jump),
    /// About the selection: the errors of its mesh and whether it can be repaired.
    Object(String, bool),
    VendorUpdate,
    Upload(Upload),
    Flush,
    Regroup,
    RegroupSlice,
    PlaPetgWiki,
    BedFilamentWiki,
}
impl Action {
    fn link(&self, cat: &Language, objects: &[orca_model::ModelObject]) -> Option<String> {
        Some(match self {
            Self::Jump(jump) => jump.text(cat, objects),
            Self::Flush => cat.tr("Flushing Volume").into(),
            Self::Regroup | Self::RegroupSlice => cat.tr("Click here to regroup").into(),
            Self::PlaPetgWiki => cat.tr("Click Wiki for help.").into(),
            Self::BedFilamentWiki => cat.tr("Click for more.").into(),
            _ => return None,
        })
    }
}
impl Jump {
    fn text(&self, cat: &Language, objects: &[orca_model::ModelObject]) -> String {
        let object = self.object.and_then(|i| objects.get(i)).map(|o| format!(" [{}]", o.name)).unwrap_or_default();
        let setting = if self.setting.is_empty() { String::new() } else { format!(" ({})", self.setting) };
        format!("{}{object}{setting}", cat.tr("Jump to"))
    }
}
/// `m_ErrorColor` and `m_WarnColor`
const ERROR: Color32 = Color32::from_rgb(0xE1, 0x47, 0x47);
const WARNING: Color32 = Color32::from_rgb(0xF5, 0x9B, 0x16);
struct Notice {
    level: Level,
    text: String,
    action: Action,
    age: f32,
    revision: Option<u64>,
    /// Shows two lines and a link to the rest: `m_multiline` is off.
    short: Option<bool>,
    source: Source,
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Source {
    #[default]
    Other,
    /// A check before slicing.
    Check,
    Slice,
    /// A project with wrong values, whose text has a heading of its own.
    Project,
}
/// Between two pictures of something that moves.
const FRAME: Duration = Duration::from_millis(32);
impl Notice {
    /// How long it stays, or `None` until it is closed.
    fn lifetime(&self) -> Option<f32> {
        // The only progress cards are those of a slice that finished or was cancelled.
        let duration = if self.level == Level::ProgressBar { SLICED_SECONDS } else { self.level.seconds() };
        let stays = duration == 0
            || matches!(self.action, Action::Export(_, Some(_)) | Action::Object(..) | Action::VendorUpdate)
            || matches!(&self.action, Action::Upload(u) if u.stays());
        (!stays).then_some(duration as f32)
    }
    /// `PopNotification::init`: up to six lines are all shown at first.
    fn is_short(&mut self, lines: usize) -> bool {
        *self.short.get_or_insert(lines > 6)
    }
    fn opacity(&self) -> f32 {
        self.lifetime().map_or(1., |duration| (1. - (self.age - duration) / 2.).clamp(0., 1.))
    }
}
#[derive(Default)]
pub(super) struct Manager {
    items: Vec<Notice>,
    /// When the ages were counted last; the window may sleep in between.
    counted: Option<f64>,
    checked: Option<(Instant, Vec<Drive>)>,
    pub tips: hints::Tips,
    standing: Option<(u64, String)>,
    info: object_info::Info,
    live: live::Check,
    refusal: Option<live::Key>,
    slice_plate: Option<(u64, usize)>,
    /// The settings seen last, to notice a change of them.
    settings: Option<(u64, DynamicConfig)>,
}
impl Manager {
    fn push(&mut self, level: Level, text: String, action: Action, revision: Option<u64>) {
        self.push_notice(level, text, action, revision, Source::Other);
    }
    fn push_notice(&mut self, level: Level, text: String, action: Action, revision: Option<u64>, source: Source) {
        let ends_progress = level >= Level::SeriousWarning || matches!(action, Action::Export(..));
        self.items.retain(|n| {
            !(ends_progress && n.level == Level::ProgressBar
                || (n.text == text && n.action == action)
                || matches!((&n.action, &action), (Action::Export(..), Action::Export(..))))
        });
        self.items.push(Notice { level, text, action, revision, age: 0., short: None, source });
        self.items.sort_by_key(|n| n.level);
    }
    pub fn exported(&mut self, path: &Path) {
        let mount = drives::holding(path, &drives::mounted());
        self.push(
            Level::Important,
            format!("Exported successfully\n{}", path.display()),
            Action::Export(path.into(), mount),
            None,
        );
    }
    /// Counts the time shown and returns when the first notice starts to fade or changes again.
    fn count(&mut self, seconds: f32) -> Option<Duration> {
        for n in &mut self.items {
            // One that has just come was not there during the time before.
            n.age = if n.age == 0. { f32::MIN_POSITIVE } else { n.age + seconds };
        }
        self.items.retain(|n| n.opacity() > 0.);
        let left = self.items.iter().filter_map(|n| Some(n.lifetime()? - n.age)).reduce(f32::min)?;
        Some(Duration::from_secs_f32(left.max(0.)).max(FRAME))
    }
    /// An export on a drive that was unplugged or unmounted elsewhere can no longer be opened or ejected.
    fn watch_drives(&mut self, ctx: &Context) {
        const PAUSE: Duration = Duration::from_secs(2);
        let on_drive = |n: &Notice| matches!(n.action, Action::Export(_, Some(_)));
        if !self.items.iter().any(on_drive) {
            self.checked = None;
            return;
        }
        ctx.request_repaint_after(PAUSE);
        if self.checked.as_ref().is_none_or(|(at, _)| at.elapsed() >= PAUSE) {
            let drives = drives::mounted();
            if self.checked.take().is_some_and(|(_, before)| before != drives) {
                self.items.retain(|n| !on_drive(n));
            }
            self.checked = Some((Instant::now(), drives));
        }
    }
    #[cfg(test)]
    pub fn last_short_info(&self) -> &str {
        let notice = self.items.last().expect("expected a notification");
        assert!(notice.level == Level::PrintInfoShort, "{}", notice.text);
        &notice.text
    }
    pub fn short_info(&mut self, text: String) {
        self.push(Level::PrintInfoShort, text, Action::None, None);
    }
    pub fn vendor_update(&mut self) {
        self.push(Level::Important, "A new configuration is available. Update now?".into(), Action::VendorUpdate, None);
    }
    pub fn clear_vendor_update(&mut self) {
        self.items.retain(|notice| notice.action != Action::VendorUpdate);
    }
    pub fn regular(&mut self, text: String) {
        self.push(Level::Regular, text, Action::None, None);
    }
    pub fn error(&mut self, text: String) {
        self.push(Level::Error, text, Action::None, None);
    }
    pub fn warn(&mut self, text: String) {
        self.push(Level::Warning, text, Action::None, None);
    }
    /// The notices of a result that is still valid after an edit.
    pub fn keep(&mut self, old: u64, new: u64) {
        for notice in self.items.iter_mut().filter(|n| n.revision == Some(old)) {
            notice.revision = Some(new);
        }
        if let Some((rev, _)) = &mut self.slice_plate
            && *rev == old
        {
            *rev = new;
        }
    }
    /// A warning that stays while its cause does. A closed one comes back after the next change.
    pub fn standing(&mut self, revision: u64, text: Option<String>) {
        let next = text.map(|text| (revision, text));
        if next == self.standing {
            return;
        }
        if let Some((_, old)) = self.standing.take() {
            self.items.retain(|n| n.text != old);
        }
        if let Some((_, text)) = &next {
            self.warn(text.clone());
        }
        self.standing = next;
    }
    /// `Plater::config_change_notification`, which every change of a setting and of a plate calls.
    pub fn print_sequence(&mut self, sequence: Option<PrintSequence>, cat: &Language) {
        let Some(sequence) = sequence else { return };
        let text = cat.tr("Print By Object:\nWe suggest using auto-arrange to avoid collisions when printing.");
        self.items.retain(|n| n.text != text);
        if sequence == PrintSequence::ByObject {
            self.push(Level::PrintInfo, text.to_owned(), Action::None, None);
        }
    }
    fn watch_sequence(&mut self, editor: &Editor, cat: &Language) {
        let config = &editor.scene.config;
        if self.settings.as_ref().is_some_and(|(revision, _)| *revision == editor.revision) {
            return;
        }
        let same = |old: &DynamicConfig| old.diff(config).iter().all(|k| k == "wipe_tower_x" || k == "wipe_tower_y");
        if !self.settings.as_ref().is_some_and(|(_, old)| same(old)) {
            self.print_sequence(config.enumeration("print_sequence"), cat);
        }
        self.settings = Some((editor.revision, config.clone()));
    }
    /// `bbl_show_3mf_warn_notification`
    pub fn check_project(&mut self, config: &orca_config::DynamicConfig, cat: &Language) {
        let wrong = config.validate(false);
        if wrong.is_empty() {
            return;
        }
        let list: String = wrong.iter().map(|(key, error)| format!("-{key}: {error}\n")).collect();
        let [head, tail] = ["Invalid values found in the 3MF:", "Please correct them in the Param tabs"];
        self.error(format!("{}\n{list}\n{}", cat.tr(head), cat.tr(tail)));
        self.items.iter_mut().filter(|n| n.text.starts_with(cat.tr(head))).for_each(|n| n.source = Source::Project);
    }
    pub fn cancelled(&mut self, revision: u64) {
        self.push(Level::ProgressBar, "Slicing Canceled".into(), Action::None, Some(revision));
    }
    pub fn conflict(&mut self, scene: &scene::Scene, revision: u64, conflict: &job::Conflict, cat: &Language) {
        let [first, second] = &conflict.names;
        let template = cat.tr("Conflicts of G-code paths have been found at layer %d, Z = %.2lfmm. Please separate the conflicted objects farther (%s <-> %s).");
        let text =
            template.replace("%d", &conflict.layer.to_string()).replace("%.2lf", &format!("{:.2}", conflict.height));
        // Substitute names once so a filename containing %s is displayed literally.
        let mut parts = text.splitn(3, "%s");
        let text = format!(
            "{}{first}{}{second}{}",
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default()
        );
        let action = if scene.current + 1 == conflict.plate {
            let object = scene.model.objects.iter().position(|o| o.name == *second);
            Action::Jump(Jump { object, layer: None, ..Default::default() })
        } else {
            Action::None
        };
        self.push_notice(Level::SeriousWarning, text, action, Some(revision), Source::Slice);
    }
    pub fn clear_slice_checks(&mut self) {
        self.slice_plate = None;
        self.items.retain(|n| n.source != Source::Slice);
    }
    fn slice_checks(
        &mut self,
        scene: &scene::Scene,
        revision: u64,
        cat: &Language,
        bambu: bool,
        out: Option<&job::Output>,
    ) {
        let plate = scene.current;
        let key = out.map(|_| (revision, plate));
        if self.slice_plate == key {
            return;
        }
        self.clear_slice_checks();
        self.slice_plate = key;
        let Some(out) = out else { return };
        let check = out.check(plate);
        if check.is_none_or(|c| c.contained)
            && let Some(conflict) = out.conflicts.iter().find(|c| c.plate == plate + 1)
        {
            self.conflict(scene, revision, conflict, cat);
        }
        if let Some(check) = check {
            self.slice_errors(check, revision, cat, bambu);
        }
    }

    fn slice_errors(&mut self, check: &orca_export::check::PreviewCheck, revision: u64, cat: &Language, bambu: bool) {
        let mut error =
            |text: String, action| self.push_notice(Level::Error, text, action, Some(revision), Source::Slice);
        if check.tool_height {
            error(cat.tr("A G-code path goes beyond the max print height.").into(), Action::None);
        }
        if check.toolpath_outside {
            error(cat.tr("A G-code path goes beyond plate boundaries.").into(), Action::None);
        }
        if check.error_code & 1 != 0 {
            let text = nozzle_errors(&check.area, cat, bambu, false);
            error(text, if bambu { Action::RegroupSlice } else { Action::None });
        }
        if check.error_code & 2 != 0 {
            let text = nozzle_errors(&check.height, cat, true, true);
            error(format!("{text}\n{}", cat.tr("Open wiki for more information.")), Action::None);
        }
        let ids = &check.first_layer_incompatible;
        if !ids.is_empty() {
            let filaments: String = ids.iter().map(|id| format!("{} ", id + 1)).collect();
            let text = cat
                .plural(
                    "Filament %s cannot be printed directly on the surface of this plate.",
                    "Filaments %s cannot be printed directly on the surface of this plate.",
                    ids.len() as u32,
                )
                .replacen("%s", &filaments, 1);
            // GLCanvas3D adds the specialized notification, then falls through to the generic error.
            error(text.clone(), Action::BedFilamentWiki);
            error(text, Action::None);
        }
    }
    pub fn result(&mut self, s: &scene::Scene, revision: u64, warnings: &str) {
        self.push(Level::ProgressBar, "Slice complete".into(), Action::None, Some(revision));
        for line in warnings.lines().map(str::trim).filter(|s| !s.is_empty()) {
            if self
                .items
                .iter()
                .any(|n| n.source == Source::Check && n.revision == Some(revision) && n.text.trim() == line)
            {
                continue;
            }
            let object = s.model.objects.iter().position(|o| !o.name.is_empty() && line.contains(&o.name));
            let lower = line.to_ascii_lowercase();
            let layer = lower.split_once("layer ").and_then(|(_, v)| {
                v.trim_start_matches('#')
                    .split(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)
            });
            let jump = Jump { object, layer, ..Default::default() };
            if let Some(msg) = line.strip_prefix("Serious warning:") {
                self.push(
                    Level::SeriousWarning,
                    msg.trim().into(),
                    if jump == Jump::default() { Action::None } else { Action::Jump(jump) },
                    Some(revision),
                );
            } else {
                let action = if jump == Jump::default() { Action::None } else { Action::Jump(jump) };
                self.push(Level::Warning, line.into(), action, Some(revision));
            }
        }
    }
    /// What the checks before slicing say about a plate.
    fn issue(&mut self, revision: u64, text: String, action: Action, level: Level) {
        self.push(level, text.clone(), action.clone(), Some(revision));
        if let Some(n) = self.items.iter_mut().find(|n| n.text == text && n.action == action) {
            n.source = Source::Check;
        }
    }
    /// Closing a notice does not make its plate printable.
    pub fn refused(&self, revision: u64, plate: usize) -> bool {
        self.refusal.is_some_and(|key| (key.revision, key.plate) == (revision, plate))
    }
    pub fn clearance(&self, revision: u64, plate: usize) -> Option<&clearance::Settled> {
        self.live.for_plate(revision, plate)?.clearance.as_ref()
    }
    pub fn mixed_broken(&self, revision: u64, plate: usize) -> bool {
        self.live.mixed_broken(revision, plate)
    }
    pub fn postprocess(&mut self, text: String, revision: u64) {
        self.push(Level::Warning, text, Action::None, Some(revision));
    }
    pub fn failed(&mut self, text: String, revision: u64) {
        self.push(Level::Error, text, Action::None, Some(revision));
    }
}

fn nozzle_errors(
    errors: &std::collections::BTreeMap<usize, Vec<(usize, i32)>>,
    cat: &Language,
    named_nozzles: bool,
    height: bool,
) -> String {
    let [one, many] = if height {
        [
            "Filament %1% is placed in the %2%, but the generated G-code path exceeds the printable height of the %2%.",
            "Filaments %1% are placed in the %2%, but the generated G-code path exceeds the printable height of the %2%.",
        ]
    } else {
        [
            "Filament %1% is placed in the %2%, but the generated G-code path exceeds the printable range of the %2%.",
            "Filaments %1% are placed in the %2%, but the generated G-code path exceeds the printable range of the %2%.",
        ]
    };
    errors
        .iter()
        .map(|(&tool, paths)| {
            let mut ids: Vec<_> = paths.iter().map(|&(id, _)| id + 1).collect();
            if height {
                ids.sort_unstable();
                ids.dedup();
            }
            let nozzle = match (named_nozzles, tool) {
                (true, 0) => cat.tr("left nozzle").into(),
                (true, 1) => cat.tr("right nozzle").into(),
                _ => cat.tr("Tool %d").replacen("%d", &(tool + 1).to_string(), 1),
            };
            let filaments = ids.iter().map(usize::to_string).collect::<Vec<_>>().join(", ");
            cat.plural(one, many, ids.len() as u32).replace("%1%", &filaments).replace("%2%", &nozzle)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl App {
    fn jump(&mut self, j: Jump) {
        self.home = false;
        self.preview.active = false;
        if let Some(i) = j.object.filter(|&i| i < self.editor.scene.model.objects.len()) {
            self.editor.scene.selected = [i].into();
        }
        if !j.setting.is_empty() {
            for tab in ["Process", "Filament", "Printer"] {
                if let Some((page, _, _)) = settings::fields(tab).find(|f| f.2 == j.setting) {
                    self.settings.tab = tab;
                    self.settings.page = page;
                    break;
                }
            }
            if self.settings.mode < orca_config::defs::Mode::Expert {
                self.settings.mode = orca_config::defs::Mode::Expert;
                self.desktop.select_mode(self.settings.mode);
            }
            self.settings.query = j.setting;
            self.settings.focus_search = true;
        }
        if let Some(layer) = j.layer {
            self.preview.jump(layer);
        }
    }
    pub fn notifications(&mut self, ctx: &Context) {
        let scene = &self.editor.scene;
        let bambu = self.printer_kind(&scene.config).0;
        let output = self.output.as_ref().filter(|((rev, _), out)| {
            *rev == self.editor.revision && out.contains(scene.current) && !self.preview.external()
        });
        let manager = &mut self.notices;
        manager.slice_checks(scene, self.editor.revision, &self.cat, bambu, output.map(|(_, out)| out));
        if !self.message.is_empty() {
            let text = std::mem::take(&mut self.message);
            let level = if text.starts_with("Saved ") {
                Level::PrintInfoShort
            } else if text == "Plate changed. Slice again." {
                Level::Regular
            } else {
                Level::Error
            };
            manager.push(level, text, Action::None, None);
        }
        // A retry replaces the previous terminal status in the same notification.
        manager.items.retain(|n| {
            n.revision.is_none_or(|r| r == self.editor.revision)
                && (n.level != Level::ProgressBar || self.job.is_none())
        });
        manager.watch_drives(ctx);
        manager.watch_sequence(&self.editor, &self.cat);
        let inches = self.desktop.flag("use_inches");
        if let Some(text) = manager.info.update(&self.editor, inches, &self.cat) {
            manager.items.retain(|n| !matches!(n.action, Action::Object(..)));
            if let Some(object_info::Text { lines, errors, repair }) = text {
                manager.push(Level::PrintInfo, lines, Action::Object(errors, repair), None);
            }
        }
        let (preview, home) = (self.preview.active, self.home);
        let shown = |n: &Notice| !(preview || home) || !matches!(n.action, Action::Object(..));
        let (now, focused) = ctx.input(|i| (i.time, i.focused));
        let dt = manager.counted.take().map_or(0., |since| (now - since) as f32);
        if !manager.items.iter().any(shown) && self.job.is_none() {
            return;
        }
        let mut action = Action::None;
        let mut close = None;
        let (mut fold, unfolded) = (None, self.desktop.flag("show_hints"));
        let mut eject = None;
        let mut hovered = vec![];
        let signs = ["error", "close", "close_hover"].map(|n| self.icon(&format!("block_notification_{n}")));
        let pictures = progress::Pictures::load(self);
        let sliders = preview && self.preview.has_toolpaths();
        let cat = &self.cat;
        let objects = &self.editor.scene.model.objects;
        let job = &self.job;
        let manager = &mut self.notices;
        // The G-code window opens later than the card of the slicing progress and lies above it.
        let progress = manager.items.iter().filter(|n| shown(n)).all(|n| n.level == Level::ProgressBar);
        Area::new("notifications".into())
            .order(if preview && progress { Order::Middle } else { Order::Foreground })
            .movable(false)
            // `SLIDER_RIGHT_MARGIN` and `SLIDER_BOTTOM_MARGIN` in the preview
            .anchor(Align2::RIGHT_BOTTOM, if sliders { [-98.4, -38.4] } else { [-10., -10.] })
            .show(ctx, |ui| {
                if self.calibration.is_some() {
                    ui.disable();
                }
                ui.set_width(450.);
                ui.set_max_height(ctx.content_rect().height() * 0.56);
                ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.56).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.;
                    for (i, n) in manager.items.iter_mut().enumerate().rev().filter(|(_, n)| shown(n)) {
                        ui.push_id(i, |ui| {
                            ui.multiply_opacity(n.opacity());
                            if let Level::Error | Level::SeriousWarning = n.level {
                                let event = block(ui, cat, n, &signs, objects);
                                close = close.or(event.close.then_some(i));
                                if event.jump {
                                    action = n.action.clone();
                                }
                                hovered.extend(event.hovered.then_some(i));
                                return;
                            }
                            if let Action::Upload(upload) = &n.action {
                                let event = upload::card(ui, cat, &n.text, upload, &pictures);
                                if event.cancel {
                                    action = n.action.clone();
                                }
                                close = close.or(event.close.then_some(i));
                                hovered.extend(event.hovered.then_some(i));
                                return;
                            }
                            if n.level == Level::ProgressBar {
                                let state = progress::State::Done(&n.text);
                                let event = progress::card(ui, cat, state, &pictures, &mut manager.tips, unfolded);
                                close = close.or(event.close.then_some(i));
                                fold = fold.or(event.fold);
                                hovered.extend(event.hovered.then_some(i));
                                return;
                            }
                            let (heading, color) = match n.level {
                                Level::Warning if n.source == Source::Check => ("WARNING:", WARNING),
                                Level::Warning => ("Warning:", WARNING),
                                _ if matches!(n.action, Action::Object(_, true)) => ("", WARNING),
                                _ => ("", TEAL),
                            };
                            let look = Look::of(ui);
                            let margin = Margin { left: 18, right: 32, top: 9, bottom: 7 };
                            let frame = Frame::NONE.fill(look.panel).stroke(Stroke::new(1., color)).corner_radius(4);
                            let card = frame.inner_margin(margin).show(ui, |ui| {
                                ui.set_width(450. - 52.);
                                ui.spacing_mut().item_spacing.y = 0.;
                                ui.spacing_mut().interact_size.y = 18.;
                                for style in [TextStyle::Body, TextStyle::Button] {
                                    let font = FontId::proportional(crate::look::CANVAS);
                                    ui.style_mut().text_styles.insert(style, font);
                                }
                                ui.horizontal_top(|ui| {
                                    ui.vertical(|ui| {
                                        if !heading.is_empty() {
                                            ui.colored_label(color, cat.tr(heading));
                                        }
                                        if let Action::Export(path, _) = &n.action {
                                            ui.horizontal(|ui| {
                                                ui.label(cat.tr("Exported successfully"));
                                                if ui.link(cat.tr("Open Folder.")).clicked() {
                                                    action = n.action.clone();
                                                }
                                            });
                                            ui.label(path.display().to_string());
                                        } else {
                                            let few = if n.is_short(n.text.lines().count()) { 2 } else { usize::MAX };
                                            for line in n.text.lines().take(few) {
                                                ui.label(RichText::new(cat.tr(line)).line_height(Some(18.)));
                                            }
                                            if n.short == Some(true) && ui.link(cat.tr("More")).clicked() {
                                                n.short = Some(false);
                                            }
                                        }
                                        match &n.action {
                                            Action::None | Action::Upload(_) => {}
                                            Action::Object(errors, repair) => {
                                                for line in errors.lines() {
                                                    ui.colored_label(ERROR, line);
                                                }
                                                if *repair && ui.link(cat.tr(" (Repair)")).clicked() {
                                                    action = n.action.clone();
                                                }
                                            }
                                            Action::VendorUpdate => {
                                                if ui.link(cat.tr("More")).clicked() {
                                                    action = n.action.clone();
                                                }
                                            }
                                            Action::Jump(_)
                                            | Action::Flush
                                            | Action::Regroup
                                            | Action::RegroupSlice
                                            | Action::PlaPetgWiki
                                            | Action::BedFilamentWiki => {
                                                if n.action
                                                    .link(cat, objects)
                                                    .is_some_and(|label| ui.link(label).clicked())
                                                {
                                                    action = n.action.clone();
                                                }
                                            }
                                            Action::Export(_, mount) => {
                                                if let Some(drive) = mount
                                                    && ui.button(cat.tr("Eject")).clicked()
                                                {
                                                    eject = Some(drive.clone());
                                                }
                                            }
                                        }
                                    });
                                });
                            });
                            let rect = card.response.rect;
                            hovered.extend(ui.rect_contains_pointer(rect).then_some(i));
                            let strip = Rect::from_min_max(rect.min, pos2(rect.left() + 8., rect.bottom()));
                            let round = CornerRadius { nw: 4, sw: 4, ..Default::default() };
                            ui.painter().rect_filled(strip, round, color);
                            let place = Rect::from_min_size(rect.right_top() + vec2(-33., 9.), Vec2::splat(22.));
                            if corner_button(ui, place, "×") {
                                close = Some(i);
                            }
                            if n.text.lines().count() > 3 && n.short != Some(true) {
                                let place = Rect::from_min_size(rect.right_bottom() - vec2(26., 25.), Vec2::splat(16.));
                                n.short = corner_button(ui, place, "–").then_some(true).or(n.short);
                            }
                        });
                    }
                    if let Some(job) = job.as_ref().filter(|job| !job.cancelled())
                        && let Some(running) = &job.progress
                    {
                        let state = progress::State::Running(running);
                        let event = progress::card(ui, cat, state, &pictures, &mut manager.tips, unfolded);
                        if event.close {
                            job.cancel();
                        }
                        fold = fold.or(event.fold);
                    }
                });
            });
        if preview && progress {
            ctx.move_to_top(LayerId::new(Order::Middle, "G-code".into()));
        }
        if let Some(open) = fold {
            self.desktop.config.settings["app"]["show_hints"] = open.into();
        }
        // The time starts anew below the pointer.
        for i in hovered {
            manager.items[i].age = 0.;
        }
        if let Some(i) = close {
            manager.items.remove(i);
        }
        if focused {
            manager.counted = Some(now);
            let before = manager.items.len();
            let wait = manager.count(dt);
            // Without another frame the last trace of a faded notice would stay.
            if manager.items.len() < before {
                ctx.request_repaint();
            }
            if let Some(wait) = wait {
                ctx.request_repaint_after(wait);
            }
        }
        if job.is_some() {
            ctx.request_repaint_after(FRAME);
        }
        if let Some(drive) = eject {
            let texts = if drives::eject(&drive) {
                manager.items.retain(|n| !matches!(n.action, Action::Export(..)));
                (
                    Level::Regular,
                    "Successfully unmounted. The device %s (%s) can now be safely removed from the computer.",
                )
            } else {
                (Level::Error, "Ejecting of device %s (%s) has failed.")
            };
            let text = cat.tr(texts.1).replacen("%s", &drive.name, 1).replacen("%s", &drive.path.to_string_lossy(), 1);
            manager.push(texts.0, text, Action::None, None);
        }
        match action {
            Action::Jump(j) => self.jump(j),
            Action::VendorUpdate => self.vendor_updates.dialog = true,
            Action::Upload(upload) => self.printers.cancel(upload.id),
            Action::Flush => self.settings.profiles.flush = true,
            Action::Regroup => self.open_plate_grouping(),
            Action::RegroupSlice => self.regroup_sliced_plate(),
            Action::BedFilamentWiki => {
                ctx.open_url(OpenUrl::new_tab("https://wiki.bambulab.com/en/general/filament-guide-material-table"))
            }
            Action::PlaPetgWiki => {
                let region = if self.desktop.config.settings["app"]["language"]
                    .as_str()
                    .is_some_and(|lang| lang.starts_with("zh"))
                {
                    "zh"
                } else {
                    "en"
                };
                ctx.open_url(OpenUrl::new_tab(format!(
                    "https://wiki.bambulab.com/{region}/filament-acc/filament/h2d-pla-and-petg-mutual-support"
                )));
            }
            Action::Export(path, _) => {
                if let Some(dir) = path.parent()
                    && let Err(e) = pages::open_path(dir)
                {
                    self.message = e;
                }
            }
            Action::Object(..) => {
                match crate::edit_worker::Pending::repair(&self.editor, ctx, self.desktop.flag("keep_painting")) {
                    Ok(task) if self.prepare.pending.is_none() => self.prepare.pending = Some(task),
                    Ok(_) => {}
                    Err(e) => self.message = e,
                }
            }
            Action::None => {}
        }
    }
}
#[derive(Default)]
struct Clicked {
    close: bool,
    hovered: bool,
    jump: bool,
}
/// `PopNotification::bbl_render_block_notification`: white words on a filled card.
fn block(
    ui: &mut Ui,
    cat: &Language,
    n: &mut Notice,
    [sign, cross, crossed]: &[Option<Image<'static>>; 3],
    objects: &[orca_model::ModelObject],
) -> Clicked {
    const LINE: f32 = 18.;
    let serious = n.level == Level::SeriousWarning;
    let fill = if serious { WARNING } else { ERROR };
    let mut words = n.text.lines().map(|l| cat.tr(l)).collect::<Vec<_>>().join("\n");
    if n.source != Source::Project {
        words = format!("{}\n{words}", cat.tr(if serious { "Serious warning:" } else { "Error:" }));
    }
    let font = FontId::proportional(crate::look::CANVAS);
    let mut job = text::LayoutJob::simple(words, font.clone(), Color32::WHITE, 450. - 90.);
    job.sections.iter_mut().for_each(|s| s.format.line_height = Some(LINE));
    let words = ui.fonts_mut(|f| f.layout_job(job.clone()));
    let compact = n.is_short(words.rows.len());
    let more = cat.tr("More");
    let words = if compact {
        let width = ui.painter().layout_no_wrap(more.into(), font.clone(), Color32::WHITE).size().x;
        job.wrap.max_rows = 2;
        job.wrap.max_width -= width + 8.;
        ui.fonts_mut(|f| f.layout_job(job))
    } else {
        words
    };
    let link = if compact { Some(more.into()) } else { n.action.link(cat, objects) };
    let link = link.map(|label| ui.painter().layout_no_wrap(label, font, Color32::PLACEHOLDER));
    let last_right = words.rows.last().map_or(0., |row| row.rect().right()) + 4.;
    let inline = compact
        || n.action == Action::BedFilamentWiki
            && link.as_ref().is_some_and(|line| last_right + line.size().x <= 450. - 90.);
    let rows = words.rows.len() + usize::from(!inline && link.is_some());
    let height = rows as f32 * LINE;
    let (rect, _) = ui.allocate_exact_size(vec2(450., height.max(2. * LINE) + LINE), Sense::hover());
    ui.painter().rect_filled(rect, 4., fill);
    if let Some(sign) = sign {
        let place = Rect::from_min_size(pos2(rect.left() + 6., rect.center().y - 16.), Vec2::splat(32.));
        sign.paint_at(ui, place);
    }
    let top = pos2(rect.left() + 50., rect.center().y - height / 2.);
    ui.painter().galley(top, words.clone(), Color32::WHITE);
    let mut clicked = Clicked::default();
    if let Some(line) = link {
        let place = if inline {
            top + vec2(last_right, (words.rows.len() - 1) as f32 * LINE)
        } else {
            top + vec2(0., words.rows.len() as f32 * LINE)
        };
        let r = ui.interact(Rect::from_min_size(place, line.size()).expand(3.), ui.id().with("jump"), Sense::click());
        let green = if r.hovered() { 68 } else { 43 };
        let color = if serious { Color32::from_black_alpha(102) } else { Color32::from_rgb(135, green, 43) };
        ui.painter().hline(place.x..=place.x + line.size().x, place.y + line.size().y - 2., Stroke::new(1., color));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, line.text()));
        ui.painter().galley(place, line, color);
        if r.clicked() {
            if compact {
                n.short = Some(false);
            } else {
                clicked.jump = true;
            }
        }
    }
    let place = Rect::from_center_size(pos2(rect.right() - 18., rect.center().y), Vec2::splat(32.));
    let r = ui.interact(place, ui.id().with("close"), Sense::click());
    if let Some(cross) = if r.hovered() { crossed } else { cross } {
        cross.paint_at(ui, Rect::from_center_size(place.center(), Vec2::splat(16.)));
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "×"));
    clicked.close = r.clicked();
    clicked.hovered = ui.rect_contains_pointer(rect);
    clicked
}
/// A small grey button with a cross or a line on it.
fn corner_button(ui: &mut Ui, place: Rect, sign: &str) -> bool {
    let r = ui.interact(place, ui.id().with(sign), Sense::click());
    let look = Look::of(ui);
    ui.painter().rect_filled(place, 3., if r.hovered() { look.line } else { look.hover });
    let (c, line) = (place.center(), Stroke::new(1.2, look.text));
    if sign == "×" {
        for turn in [1., -1.] {
            ui.painter().line_segment([c + vec2(-6., -6. * turn), c + vec2(6., 6. * turn)], line);
        }
    } else {
        ui.painter().line_segment([c - vec2(4., 0.), c + vec2(4., 0.)], line);
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, sign));
    r.clicked()
}
#[test]
fn warning_and_export_lifetime() {
    let mut m = Manager::default();
    m.exported(Path::new("/tmp/export.gcode"));
    m.failed("Print failed".into(), 4);
    m.failed("Print failed".into(), 4);
    assert_eq!(m.items.len(), 2);
    for item in &mut m.items {
        item.age = 21.;
    }
    assert_eq!(m.items[0].opacity(), 0.5);
    assert_eq!(m.items[1].opacity(), 1.);
}

#[test]
fn notices_wake_the_window_only_to_fade() {
    let mut m = Manager::default();
    m.regular("Short".into());
    m.warn("Stays".into());
    // The first count follows a long idle time that the notice was not part of.
    assert_eq!(m.count(500.), Some(Duration::from_secs(10)));
    assert_eq!(m.count(10.5), Some(FRAME));
    assert_eq!(m.items[0].opacity(), 0.75);
    assert_eq!(m.count(2.), None);
    assert_eq!(m.items.len(), 1);
}

#[test]
fn preview_path_conflict_keeps_names_and_serious_warning() {
    let mut manager = Manager::default();
    let cat = Language::load(Path::new("."), "en").unwrap();
    let mut scene = scene::Scene::default();
    scene.model.add_object().name = "part.obj".into();
    let conflict = job::Conflict { plate: 1, height: 0.4, names: ["first%s.obj".into(), "part.obj".into()], layer: 2 };
    manager.conflict(&scene, 9, &conflict, &cat);
    let notice = manager.items.last().unwrap();
    assert!(notice.level == Level::SeriousWarning);
    assert_eq!(notice.revision, Some(9));
    assert_eq!(
        notice.text,
        "Conflicts of G-code paths have been found at layer 2, Z = 0.40mm. Please separate the conflicted objects farther (first%s.obj <-> part.obj)."
    );
    assert!(matches!(&notice.action, Action::Jump(Jump { object: Some(0), .. })));
}
