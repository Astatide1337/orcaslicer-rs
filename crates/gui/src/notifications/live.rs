//! Plater.cpp: validate the selected plate after the background-process timer.
use super::*;
use orca_config::{DynamicConfig, defs::PRINT_CONFIG};
use orca_plates::{PartPlate, PrintVolumeState};
use orca_slicer::print::{
    Print,
    validate::{Kind, Target},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const SETTLE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub revision: u64,
    pub plate: usize,
    allow_mixed_temperatures: bool,
    real_tower: bool,
    editing: bool,
}

/// The strings are the plate, the bed and the filament of a bed that has no temperature for it.
type Issue = (Level, String, Action, Vec<String>, Source);

/// `Plater::post_process_string_object_exception`
fn bed_text(level: Level, params: &[String], name: impl Fn(usize) -> Option<String>, cat: &Language) -> Option<String> {
    let [plate, bed, slot] = params else { return None };
    let name = name(slot.parse::<usize>().ok()?.checked_sub(1)?)?;
    let text = if level == Level::Warning {
        let def = PRINT_CONFIG.get("curr_bed_type")?;
        let label = def.enum_values.iter().position(|v| v == bed).and_then(|i| def.enum_labels.get(i));
        let label = label.map_or(bed.as_str(), |label| cat.tr(label));
        let text = cat.tr("Plate %1%: filament %2% (%3%) has a bed temperature of 0 on the %4%. Filament presets use 0 for plates that do not suit the filament; if you did not set it on purpose, choose another plate.");
        // The name comes last because it can hold a placeholder of its own.
        text.replace("%1%", plate).replace("%2%", slot).replace("%4%", label).replace("%3%", &name)
    } else {
        let text = cat.tr("Plate %d: %s is not suggested for use printing filament %s (%s). If you still want to do this print job, please set this filament's bed temperature to a number that is not zero.");
        let mut parts = text.splitn(4, "%s");
        let mut next = || parts.next().unwrap_or_default();
        format!("{}{bed}{}{slot}{}{name}{}", next().replace("%d", plate), next(), next(), next())
    };
    Some(text + "\n")
}

#[derive(Default)]
struct Report {
    refused: bool,
    broken_mix: bool,
    clearance: Option<clearance::Settled>,
    issues: Vec<Issue>,
}

impl Report {
    fn issue(&mut self, level: Level, text: impl Into<String>, action: Action) {
        self.issues.push((level, text.into(), action, vec![], Source::Check));
    }
    fn error(&mut self, text: impl Into<String>, action: Action) {
        self.refused = true;
        self.issue(Level::Error, text, action);
    }
}

#[derive(Default)]
pub(super) struct Check {
    key: Option<Key>,
    deadline: Option<Instant>,
    running: Option<Pending>,
    broken_mix: bool,
    pub(super) clearance: Option<clearance::Settled>,
}

struct Pending {
    receiver: Receiver<Report>,
    obsolete: bool,
}

impl Check {
    pub(super) fn for_plate(&self, revision: u64, plate: usize) -> Option<&Self> {
        self.key.is_some_and(|key| (key.revision, key.plate) == (revision, plate)).then_some(self)
    }
    pub(super) fn mixed_broken(&self, revision: u64, plate: usize) -> bool {
        self.for_plate(revision, plate).is_some_and(|check| check.broken_mix)
    }
    fn observe(&mut self, key: Key, now: Instant, active: bool) -> bool {
        if self.key == Some(key) {
            return false;
        }
        self.key = Some(key);
        self.deadline = active.then_some(now + SETTLE);
        self.broken_mix = false;
        self.clearance = None;
        if let Some(pending) = &mut self.running {
            pending.obsolete = true;
        }
        true
    }
    fn receive(&mut self) -> Option<Report> {
        let pending = self.running.as_ref()?;
        match pending.receiver.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.running = None;
                None
            }
            Ok(report) => {
                let accept = !pending.obsolete;
                self.running = None;
                accept.then_some(report)
            }
        }
    }
}

impl Manager {
    fn check_plate(
        &mut self,
        ctx: &Context,
        editor: &Editor,
        key: Key,
        (active, now): (bool, Instant),
        bed: impl Fn(Level, &[String]) -> Option<String>,
    ) {
        if self.live.observe(key, now, active) {
            self.items.retain(|n| !n.source.check());
            self.refusal = None;
        }
        if let Some(report) = self.live.receive() {
            self.refusal = report.refused.then_some(key);
            self.live.broken_mix = report.broken_mix;
            self.live.clearance = report.clearance;
            for (level, text, action, params, source) in report.issues {
                self.issue(key.revision, bed(level, &params).unwrap_or(text), action, level, source);
            }
        }
        if self.live.running.is_some() {
            // Completion wakes the window even if an edit arrived during the check.
            return;
        }
        if let Some(deadline) = self.live.deadline {
            if now < deadline {
                ctx.request_repaint_after(deadline - now);
                return;
            }
            self.live.deadline = None;
            let scene = editor.scene.clone();
            let ctx = ctx.clone();
            let (tx, rx) = mpsc::channel();
            self.live.running = Some(Pending { receiver: rx, obsolete: false });
            std::thread::spawn(move || {
                let _ = tx.send(validate(&scene, key.allow_mixed_temperatures));
                ctx.request_repaint();
            });
        }
    }
}

impl App {
    pub(crate) fn check_plate(&mut self, ctx: &Context) {
        let scene = &self.editor.scene;
        let key = Key {
            revision: self.editor.revision,
            plate: scene.current,
            allow_mixed_temperatures: self.desktop.flag("enable_high_low_temp_mixed_printing"),
            real_tower: scene.real_towers.contains_key(&scene.current),
            editing: self.editor.dragging() || self.prepare.drag.is_some(),
        };
        let active = !key.editing && !scene.model.objects.is_empty();
        let (bundle, cat) = (self.settings.bundle.as_ref(), &self.cat);
        let name = |slot: usize| {
            let b = bundle?;
            let name = b.filament_names.get(slot)?;
            let alias = b.filaments.find(name).map(|p| p.alias.as_str()).filter(|a| !a.is_empty());
            Some(alias.unwrap_or_else(|| name.split('@').next().unwrap_or_default().trim_end()).to_owned())
        };
        let bed = |level, params: &[String]| bed_text(level, params, name, cat);
        self.notices.check_plate(ctx, &self.editor, key, (active, Instant::now()), bed);
    }
}

fn jump(setting: impl Into<String>, object: Option<usize>) -> Action {
    let jump = Jump { setting: setting.into(), object, layer: None };
    if jump == Jump::default() { Action::None } else { Action::Jump(jump) }
}

fn validate(scene: &scene::Scene, allow_mixed_temperatures: bool) -> Report {
    let plate = &scene.plates.plates[scene.current];
    let mut report = Report::default();
    let mut model = scene.model.clone();
    let mut clashes = Vec::new();
    let mut inside = false;
    // Check every printable instance against the selected bed. An instance can cross
    // its edge even when it belongs to another plate or the unprintable area.
    let mut volume = std::borrow::Cow::Borrowed(&plate.volume);
    if scene.config.bool("belt_printer") == Some(true) && scene.config.bool("belt_printer_infinite_y") != Some(false) {
        use orca_config::enums::BeltRotationAxis::{X, Y};
        use orca_plates::BedOpenEdge::*;
        let axis = scene.config.enumeration("belt_slice_rotation").unwrap_or(X);
        let angle = scene.config.float("belt_slice_rotation_angle").unwrap_or(45.);
        let edge = match axis {
            Y if angle > orca_geometry::EPSILON => MinX,
            Y => MaxX,
            X if angle < -orca_geometry::EPSILON => MinY,
            _ => MaxY,
        };
        volume.to_mut().set_open_edge(Some(edge));
    }
    for (oi, object) in scene.model.objects.iter().enumerate().filter(|(_, object)| object.printable) {
        let mut partly_outside = false;
        for (ii, instance) in object.instances.iter().enumerate().filter(|(_, i)| i.printable) {
            let state = match volume.calc_print_volume_state(object, instance) {
                Ok(state) => state,
                Err(text) => {
                    report.error(text, Action::None);
                    return report;
                }
            };
            partly_outside |= state == PrintVolumeState::PartlyOutside;
            let on_plate = state == PrintVolumeState::Inside
                && (scene.config.bool("belt_printer") == Some(true) || plate.contain_instance_totally((oi, ii)));
            inside |= on_plate;
            // Keep object and instance indices for validation jump targets.
            let instance = &mut model.objects[oi].instances[ii];
            instance.printable = on_plate;
            instance.print_volume_state = state;
        }
        if partly_outside {
            clashes.push(object.name.as_str());
        }
    }
    report.refused = !inside;
    if !clashes.is_empty() {
        report.error(
            format!(
                "Following objects are laid over the boundary of plate or exceeds the height limit:\n{}\nPlease solve the problem by moving it totally on or off the plate, and confirming that the height is within the build volume.\n",
                clashes.join("\n")
            ),
            Action::None,
        );
    }
    let c = &scene.config;
    let bambu = c.string("printer_model").is_some_and(|m| m.starts_with("Bambu Lab"));
    filaments::check(scene, plate, bambu, &mut report);
    if let Some(tower) = scene.towers.get(scene.current).and_then(Option::as_ref)
        && tower.real_outside(scene.tower_place(scene.current), plate)
    {
        let text = "The prime tower extends beyond the plate boundary.".into();
        report.issues.push((Level::Warning, text, Action::None, vec![], Source::Plater));
    }
    if inside && scene.calibration.is_none() {
        // Print uses world positions with this origin for its plate-relative settings and clearance checks.
        let mut config = c.clone();
        if let Err(e) = config.apply(&plate.config, false) {
            report.error(e.to_string(), Action::None);
        } else {
            validate_print(model, config, plate, bambu, allow_mixed_temperatures, &mut report);
        }
    }
    report
}

fn validate_print(
    model: orca_model::Model,
    config: DynamicConfig,
    plate: &PartPlate,
    bambu: bool,
    allow_mixed_temperatures: bool,
    report: &mut Report,
) {
    let mut print = Print::default();
    print.settings.plate_index = plate.index;
    print.settings.plate_name.clone_from(&plate.name);
    print.settings.origin = plate.origin;
    if let Err(e) = print.apply(model, config) {
        report.error(e.to_string(), Action::None);
        return;
    }
    print.settings.is_bbl_printer = bambu;
    let validation = print.validate_with_mixed_temperatures(allow_mixed_temperatures);
    let target = |issue: orca_slicer::print::validate::Issue| {
        let object = match issue.object {
            Some(Target::Model(i) | Target::Instance(i, _)) => Some(i),
            Some(Target::Print(i)) => print.model.objects.iter().position(|o| o.id == print.objects[i].model.id),
            None => None,
        };
        let params = if issue.kind == Kind::Bed { issue.params } else { vec![] };
        (issue.message, jump(issue.opt_key, object), params)
    };
    if validation.error.is_some() && print.settings.config.print_sequence == orca_config::enums::PrintSequence::ByObject
    {
        report.clearance = Some(clearance::Settled {
            scale: print.settings.scale,
            outlines: validation.collisions,
            heights: validation.heights,
        });
    }
    for issue in validation.warnings {
        let (message, action, params) = target(issue);
        report.issues.push((Level::Warning, message, action, params, Source::Validation));
    }
    if let Some(issue) = validation.error {
        let (message, action, params) = target(issue);
        report.refused = true;
        report.issues.push((Level::Error, message, action, params, Source::Check));
    }
}

mod filaments;

#[cfg(test)]
mod tests {
    use super::*;
    use orca_config::{Value, enums::PrintSequence};

    fn key(editor: &Editor) -> Key {
        Key {
            revision: editor.revision,
            plate: editor.scene.current,
            allow_mixed_temperatures: false,
            real_tower: false,
            editing: false,
        }
    }

    fn loaded() -> App {
        let mut app = App::new(Path::new("."));
        app.editor.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        app.editor
            .edit(|scene| {
                let [x, y, _] = scene.center();
                let instance = &mut scene.model.objects[0].instances[0];
                instance.transform.set_offset([x, y, instance.transform.offset()[2]]);
                for (key, value) in [
                    ("before_layer_change_gcode", Value::String("G92 E0".into())),
                    ("machine_max_acceleration_extruding", Value::Floats(vec![10_000.])),
                ] {
                    scene.config.set(key, value).map_err(|e| e.to_string())?;
                }
                Ok(())
            })
            .unwrap();
        app
    }

    fn line_width(editor: &mut Editor, value: f64) {
        let value = Value::FloatOrPercent(orca_config::FloatOrPercent { value, percent: false });
        editor.configure_fields(|scene| scene.config.set("line_width", value).map_err(|e| e.to_string())).unwrap();
    }

    fn settle(app: &mut App, ctx: &Context) {
        let now = Instant::now();
        let key = key(&app.editor);
        app.notices.check_plate(ctx, &app.editor, key, (true, now), |_, _| None);
        app.notices.check_plate(ctx, &app.editor, key, (true, now + SETTLE - Duration::from_millis(1)), |_, _| None);
        assert!(app.notices.live.running.is_none(), "the project is still settling");
        app.notices.check_plate(ctx, &app.editor, key, (true, now + SETTLE), |_, _| None);
        let timeout = Instant::now() + Duration::from_secs(5);
        while app.notices.live.running.is_some() {
            assert!(Instant::now() < timeout, "validation worker failed to answer");
            app.notices.check_plate(ctx, &app.editor, key, (true, now + SETTLE), |_, _| None);
            std::thread::yield_now();
        }
    }

    #[test]
    fn blocking_validation_opens_the_offending_setting_and_clears_after_edit() {
        let mut app = loaded();
        let ctx = Context::default();
        line_width(&mut app.editor, 0.05);
        assert!(app.notices.items.is_empty());
        settle(&mut app, &ctx);
        assert!(app.job.is_none());
        assert!(!app.enabled("slice_plate"));
        assert!(app.enabled("slice_all"));

        let notice = app.notices.items.pop().unwrap();
        assert!(notice.source == Source::Check && notice.level == Level::Error);
        assert_eq!(notice.text, "Line width too small");
        let Action::Jump(jump) = notice.action else { panic!("missing validation link") };
        app.jump(jump);
        assert_eq!(app.settings.query, "line_width");
        assert_eq!(app.settings.page, "Quality");
        assert!(app.settings.focus_search);
        app.check_plate(&ctx);
        assert!(app.notices.items.is_empty(), "closing the notice keeps it closed on this revision");
        assert!(!app.enabled("slice_plate"), "closing the notice cannot clear refusal");

        line_width(&mut app.editor, 0.4);
        settle(&mut app, &ctx);
        assert!(app.notices.items.is_empty(), "{:?}", app.notices.items.iter().map(|n| &n.text).collect::<Vec<_>>());
        assert!(app.enabled("slice_plate"));
    }

    #[test]
    fn partly_outside_blocks_slice_even_with_another_object_inside() {
        let mut app = loaded();
        let ctx = Context::default();
        app.editor
            .edit(|scene| {
                let mut copy = scene.model.objects[0].duplicate();
                copy.name = "edge".into();
                let mut at = scene.center();
                at[0] = scene.plates.plates[0].volume.bbox.max[0];
                copy.instances[0].transform.set_offset(at);
                scene.model.objects.push(copy);
                Ok(())
            })
            .unwrap();
        settle(&mut app, &ctx);
        assert!(app.editor.scene.plates.plates[0].has_printable_instances(&app.editor.scene.model));
        assert!(!app.enabled("slice_plate"));
        assert!(app.enabled("slice_all"));
        assert!(app.notices.items.iter().any(|n| n.text.contains("\nedge\n")));
        assert!(app.job.is_none());
    }

    #[test]
    fn second_plate_resolves_its_local_objects_and_settings() {
        let mut app = loaded();
        let ctx = Context::default();
        app.editor
            .edit(|scene| {
                scene.duplicate_plate()?;
                assert_ne!(scene.plates.plates[1].origin, [0.; 3]);
                let mut copy = scene.model.objects[1].duplicate();
                copy.name = "second plate copy".into();
                copy.instances[0].translate([5., 0., 0.]);
                scene.model.objects.push(copy);
                scene.plates.plates[1]
                    .config
                    .set("print_sequence", Value::Enum(PrintSequence::ByObject as i32))
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
            .unwrap();
        settle(&mut app, &ctx);
        assert!(app.enabled("slice_plate"), "{:?}", app.notices.items.iter().map(|n| &n.text).collect::<Vec<_>>());
        app.editor.scene.current = 1;
        settle(&mut app, &ctx);
        assert!(!app.enabled("slice_plate"));
        assert!(app.notices.items.iter().any(|n| n.source == Source::Check && n.level == Level::Error));
        assert!(app.notices.clearance(app.editor.revision, 1).is_some());
        app.editor.scene.current = 0;
        settle(&mut app, &ctx);
        assert!(app.notices.items.is_empty(), "{:?}", app.notices.items.iter().map(|n| &n.text).collect::<Vec<_>>());
        assert!(app.enabled("slice_plate"));
    }

    #[test]
    fn discards_in_flight_result_after_edit_or_plate_switch() {
        let mut app = loaded();
        let ctx = Context::default();
        let now = Instant::now();
        let start = key(&app.editor);
        for next in [Key { revision: start.revision + 1, ..start }, Key { plate: 1, ..start }] {
            let manager = &mut app.notices;
            manager.check_plate(&ctx, &app.editor, start, (true, now), |_, _| None);
            let (tx, receiver) = mpsc::channel();
            manager.live.running = Some(Pending { receiver, obsolete: false });
            manager.check_plate(&ctx, &app.editor, next, (true, now + SETTLE), |_, _| None);
            let mut stale = Report::default();
            stale.error("stale", Action::None);
            assert!(tx.send(stale).is_ok());
            manager.check_plate(&ctx, &app.editor, next, (true, now + SETTLE), |_, _| None);
            assert!(manager.items.is_empty());
            assert!(!manager.refused(next.revision, next.plate));
            assert!(manager.live.running.is_none());
        }
    }

    fn english() -> Language {
        Language::load(Path::new("."), "en").unwrap()
    }
    #[test]
    fn a_bed_without_a_temperature_names_the_filament() {
        let params = ["2", "Textured PEI Plate", "3"].map(String::from);
        let cat = english();
        let name = |slot| (slot == 2).then(|| "PLA 100%s".to_owned());
        let said = |level| bed_text(level, &params, name, &cat).unwrap();
        assert_eq!(
            said(Level::Warning),
            "Plate 2: filament 3 (PLA 100%s) has a bed temperature of 0 on the Textured PEI Plate. Filament presets use 0 for plates that do not suit the filament; if you did not set it on purpose, choose another plate.\n"
        );
        assert_eq!(
            said(Level::Error),
            "Plate 2: Textured PEI Plate is not suggested for use printing filament 3 (PLA 100%s). If you still want to do this print job, please set this filament's bed temperature to a number that is not zero.\n"
        );
        assert_eq!(bed_text(Level::Error, &params[..2], name, &cat), None);
        assert_eq!(bed_text(Level::Error, &params, |_| None, &cat), None);
    }
    #[test]
    fn printing_by_object_is_mentioned_after_each_change_of_the_settings() {
        let mut app = loaded();
        let cat = english();
        let shown = |app: &App| app.notices.items.iter().filter(|n| n.text.starts_with("Print By Object")).count();
        let set = |app: &mut App, key: &str, value: Value| {
            app.editor.configure_fields(|s| s.config.set(key, value).map_err(|e| e.to_string())).unwrap();
            app.notices.watch_sequence(&app.editor, &cat);
        };
        set(&mut app, "print_sequence", Value::Enum(PrintSequence::ByObject as i32));
        assert_eq!(shown(&app), 1);
        app.notices.items.clear();
        app.editor
            .edit(|s| {
                s.model.objects[0].name.push('x');
                Ok(())
            })
            .unwrap();
        app.notices.watch_sequence(&app.editor, &english());
        assert_eq!(shown(&app), 0, "a moved object is no change of the settings");
        set(&mut app, "wall_loops", Value::Int(4));
        assert_eq!(shown(&app), 1);
        set(&mut app, "print_sequence", Value::Enum(PrintSequence::ByLayer as i32));
        assert_eq!(shown(&app), 0);
    }
}
