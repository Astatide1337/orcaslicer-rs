//! Plater.cpp: validate the selected plate after the background-process timer.
use super::*;
use orca_config::DynamicConfig;
use orca_plates::{PartPlate, PrintVolumeState};
use orca_slicer::print::{Print, validate::Target};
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

type Issue = (Level, String, Action);

#[derive(Default)]
struct Report {
    refused: bool,
    broken_mix: bool,
    clearance: Option<clearance::Settled>,
    issues: Vec<Issue>,
}

impl Report {
    fn issue(&mut self, level: Level, text: impl Into<String>, action: Action) {
        self.issues.push((level, text.into(), action));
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
    fn check_plate(&mut self, ctx: &Context, editor: &Editor, key: Key, active: bool, now: Instant) {
        if self.live.observe(key, now, active) {
            self.items.retain(|n| !n.check);
            self.refusal = None;
        }
        if let Some(report) = self.live.receive() {
            self.refusal = report.refused.then_some(key);
            self.live.broken_mix = report.broken_mix;
            self.live.clearance = report.clearance;
            for (level, text, action) in report.issues {
                self.issue(key.revision, text, action, level);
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
        self.notices.check_plate(ctx, &self.editor, key, active, Instant::now());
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
        report.issue(Level::Warning, "The prime tower extends beyond the plate boundary.", Action::None);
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
    if let Some((setting, message)) = config.validate(false).into_iter().next() {
        report.error(message, jump(setting, None));
        return;
    }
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
        (issue.message, jump(issue.opt_key, object))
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
        let (message, action) = target(issue);
        report.issue(Level::Warning, message, action);
    }
    if let Some(issue) = validation.error {
        let (message, action) = target(issue);
        report.error(message, action);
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

    fn layer_height(editor: &mut Editor, value: f64) {
        editor
            .configure_fields(|scene| scene.config.set("layer_height", Value::Float(value)).map_err(|e| e.to_string()))
            .unwrap();
    }

    fn settle(app: &mut App, ctx: &Context) {
        let now = Instant::now();
        let key = key(&app.editor);
        app.notices.check_plate(ctx, &app.editor, key, true, now);
        app.notices.check_plate(ctx, &app.editor, key, true, now + SETTLE - Duration::from_millis(1));
        assert!(app.notices.live.running.is_none(), "the project is still settling");
        app.notices.check_plate(ctx, &app.editor, key, true, now + SETTLE);
        let timeout = Instant::now() + Duration::from_secs(5);
        while app.notices.live.running.is_some() {
            assert!(Instant::now() < timeout, "validation worker failed to answer");
            app.notices.check_plate(ctx, &app.editor, key, true, now + SETTLE);
            std::thread::yield_now();
        }
    }

    #[test]
    fn blocking_validation_opens_the_offending_setting_and_clears_after_edit() {
        let mut app = loaded();
        let ctx = Context::default();
        layer_height(&mut app.editor, 0.);
        let expected = app.editor.scene.config.validate(false);
        assert!(app.notices.items.is_empty());
        settle(&mut app, &ctx);
        assert!(app.job.is_none());
        assert!(!app.enabled("slice_plate"));
        assert!(app.enabled("slice_all"));

        let notice = app.notices.items.pop().unwrap();
        assert!(notice.check && notice.level == Level::Error);
        assert_eq!(notice.text, expected["layer_height"]);
        let Action::Jump(jump) = notice.action else { panic!("missing validation link") };
        app.jump(jump);
        assert_eq!(app.settings.query, "layer_height");
        assert_eq!(app.settings.page, "Quality");
        assert!(app.settings.focus_search);
        app.check_plate(&ctx);
        assert!(app.notices.items.is_empty(), "closing the notice keeps it closed on this revision");
        assert!(!app.enabled("slice_plate"), "closing the notice cannot clear refusal");

        layer_height(&mut app.editor, 0.2);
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
        assert!(app.notices.items.iter().any(|n| n.check && n.level == Level::Error));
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
            manager.check_plate(&ctx, &app.editor, start, true, now);
            let (tx, receiver) = mpsc::channel();
            manager.live.running = Some(Pending { receiver, obsolete: false });
            manager.check_plate(&ctx, &app.editor, next, true, now + SETTLE);
            let mut stale = Report::default();
            stale.error("stale", Action::None);
            assert!(tx.send(stale).is_ok());
            manager.check_plate(&ctx, &app.editor, next, true, now + SETTLE);
            assert!(manager.items.is_empty());
            assert!(!manager.refused(next.revision, next.plate));
            assert!(manager.live.running.is_none());
        }
    }
}
