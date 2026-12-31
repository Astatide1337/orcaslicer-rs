//! The settings that each plate had before its last change. `Print::apply` of the original gives custom G-code only
//! those retraction values of the filaments that differ from the previous settings, so the slicer has to know both.
use crate::scene::{Editor, Scene};
use orca_config::DynamicConfig;
use std::collections::BTreeMap;

/// What `Print::normalize_fdm_2` changes, by the objects on the plate.
const TOWER: [&str; 2] = ["enable_prime_tower", "independent_support_layer_height"];

#[derive(Clone)]
struct Applied {
    config: DynamicConfig,
    /// The values of `TOWER` in the print.
    tower: [Option<bool>; 2],
    empty: bool,
}
impl Applied {
    fn new(scene: &Scene, index: usize) -> Option<Self> {
        let plate = scene.plates.plates.get(index)?;
        let mut config = super::input::config_of(scene, index);
        config.apply(&plate.config, false).ok()?;
        let copies = plate.instances().count();
        let used = if copies == 0 { 0 } else { plate.get_extruders(&scene.model, &config, true).ok()?.len() };
        let mut normal = config.clone();
        normal.normalize_fdm_2(copies as i32, used as i32);
        Some(Self { tower: TOWER.map(|key| normal.bool(key)), config, empty: copies == 0 })
    }
    /// The plate as `Print` sees it before anything is on it.
    fn before_objects(&self) -> Self {
        Self { config: self.config.clone(), tower: TOWER.map(|key| self.config.bool(key)), empty: true }
    }
    fn same(&self, other: &Self) -> bool {
        self.tower == other.tower && self.config.keys().eq(other.config.keys()) && {
            let different = self.config.diff(&other.config);
            different.iter().all(|key| TOWER.contains(&key.as_str()))
        }
    }
}

/// The settings before the last change of a plate, as text where they differ from those of today.
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Before {
    empty: bool,
    settings: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct History {
    seen: Option<(u64, usize)>,
    /// The last two different settings of each plate that was the current one, by its print.
    plates: BTreeMap<usize, (Applied, Option<Applied>)>,
}
impl History {
    /// `Plater::priv::update_background_process`: the settings of the current plate after an edit.
    pub fn note(&mut self, editor: &Editor) {
        let scene = &editor.scene;
        let at = (editor.revision, scene.current);
        if self.seen == Some(at) || scene.calibration.is_some() {
            return;
        }
        self.seen = Some(at);
        let plates = &scene.plates.plates;
        self.plates.retain(|print, _| plates.iter().any(|p| p.print() == *print));
        let Some(now) = Applied::new(scene, scene.current) else { return };
        let (last, older) =
            self.plates.entry(plates[scene.current].print()).or_insert_with(|| (now.before_objects(), None));
        if last.same(&now) {
            last.empty = now.empty;
        } else {
            *older = Some(std::mem::replace(last, now));
        }
    }
    /// What the slicer needs to know about the past, by the index of the plate.
    pub fn before(&self, scene: &Scene) -> BTreeMap<usize, Before> {
        let text = |(index, plate): (usize, &orca_plates::PartPlate)| {
            let (last, older) = self.plates.get(&plate.print())?;
            let older = older.as_ref()?;
            let mut keys = older.config.diff(&last.config);
            keys.extend(TOWER.map(String::from));
            let settings = keys.into_iter().filter_map(|key| {
                let value = older.config.get(&key)?.serialize().ok()?;
                Some((key, value))
            });
            Some((index, Before { empty: older.empty, settings: settings.collect() }))
        };
        scene.plates.plates.iter().enumerate().filter_map(text).collect()
    }
}

#[test]
fn only_a_change_of_the_settings_makes_older_ones() -> Result<(), String> {
    use orca_config::Value;
    let mut app = crate::App::new(std::path::Path::new("."));
    let mut history = History::default();
    let config = &mut app.editor.scene.config;
    config.insert("enable_prime_tower", Value::Bool(false));
    config.insert("wipe_tower_x", Value::Floats(vec![15., 15.]));
    history.note(&app.editor);
    assert!(history.before(&app.editor.scene).is_empty());

    app.editor.load(std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
    history.note(&app.editor);
    assert!(history.before(&app.editor.scene).is_empty(), "objects alone change nothing");

    let mut set = |key: &str, value: Value| {
        app.editor.scene.config.insert(key, value);
        app.editor.revision += 1;
        history.note(&app.editor);
        history.before(&app.editor.scene).remove(&0)
    };
    assert_eq!(set("wipe_tower_x", Value::Floats(vec![15., 99.])), None, "the tower of another plate");
    let before = set("layer_height", Value::Float(0.12)).ok_or("the first edit")?;
    let tower = |key| [TOWER[0], TOWER[1], key];
    assert_eq!(before.settings.keys().collect::<Vec<_>>(), tower("layer_height"));
    assert!(!before.empty);
    let again = set("layer_height", Value::Float(0.12)).ok_or("the same value again")?;
    assert_eq!(again, before);
    let before = set("wall_loops", Value::Int(5)).ok_or("the second edit")?;
    assert_eq!(before.settings.keys().collect::<Vec<_>>(), tower("wall_loops"));

    // A plate takes its settings along when another one goes, and a new project starts without any.
    app.editor.command("add_plate")?;
    app.editor.scene.current = 1;
    history.note(&app.editor);
    assert_eq!(history.before(&app.editor.scene).into_keys().collect::<Vec<_>>(), [0]);
    app.editor.scene.config.insert("layer_height", Value::Float(0.16));
    app.editor.revision += 1;
    history.note(&app.editor);
    let second = history.before(&app.editor.scene).remove(&1).ok_or("the second plate")?;
    app.editor.scene.current = 0;
    app.editor.command("delete_plate")?;
    history.note(&app.editor);
    assert_eq!(history.before(&app.editor.scene), BTreeMap::from([(0, second)]));
    app.editor.command("new_project")?;
    history.note(&app.editor);
    assert!(history.before(&app.editor.scene).is_empty());

    // One filament needs no tower, which the print finds out when an object comes to an empty plate.
    let mut app = crate::App::new(std::path::Path::new("."));
    let mut history = History::default();
    app.editor.scene.config.insert("enable_prime_tower", Value::Bool(true));
    app.editor.load(std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
    history.note(&app.editor);
    let before = history.before(&app.editor.scene).remove(&0).ok_or("the empty plate")?;
    assert!(before.empty);
    assert_eq!(before.settings["enable_prime_tower"], "1");
    Ok(())
}
