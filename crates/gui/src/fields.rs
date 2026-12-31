//! Option editing, scoped inheritance, and the pending settings transaction.
use crate::{
    edited, rules,
    scene::{Editor, Scene},
    update,
};
use orca_config::{
    ConfigOption, DynamicConfig, Value,
    static_config::{PrintObjectConfig, PrintRegionConfig, StaticConfig},
};
use orca_model::ObjectId;
use orca_presets::Kind;
use std::{borrow::Cow, collections::BTreeSet, sync::LazyLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    #[default]
    Global,
    Object(ObjectId),
    Part(ObjectId, ObjectId),
    Layer(ObjectId, usize),
}
impl Scope {
    pub fn allows(self, k: &str) -> bool {
        static REGION: LazyLock<BTreeSet<&str>> = LazyLock::new(|| PrintRegionConfig::keys().into_iter().collect());
        static OBJECT: LazyLock<BTreeSet<&str>> = LazyLock::new(|| PrintObjectConfig::keys().into_iter().collect());
        match self {
            Self::Global => true,
            Self::Object(_) => REGION.contains(k) || OBJECT.contains(k),
            Self::Layer(..) => k == "layer_height" || REGION.contains(k),
            Self::Part(..) => REGION.contains(k),
        }
    }
    pub fn resolve(self, s: &Scene) -> Option<(Cow<'_, DynamicConfig>, Cow<'_, DynamicConfig>)> {
        let id = match self {
            Self::Global => return Some((Cow::Borrowed(&s.config), Cow::Borrowed(&s.config))),
            Self::Object(id) | Self::Part(id, _) | Self::Layer(id, _) => id,
        };
        let object = s.model.objects.iter().find(|o| o.id == id)?;
        let mut next = s.config.clone();
        next.apply(&object.config, true).ok()?;
        if let Self::Layer(_, n) = self {
            let base = next.clone();
            next.apply(&object.layer_config_ranges.iter().nth(n)?.1, true).ok()?;
            return Some((Cow::Owned(next), Cow::Owned(base)));
        }
        if let Self::Part(_, part) = self {
            let base = next.clone();
            next.apply(&object.volumes.iter().find(|v| v.id == part)?.config, true).ok()?;
            return Some((Cow::Owned(next), Cow::Owned(base)));
        }
        Some((Cow::Owned(next), Cow::Borrowed(&s.config)))
    }
    fn target(self, s: &mut Scene) -> Option<&mut DynamicConfig> {
        let id = match self {
            Self::Global => return Some(&mut s.config),
            Self::Object(id) | Self::Part(id, _) | Self::Layer(id, _) => id,
        };
        let object = s.model.objects.iter_mut().find(|o| o.id == id)?;
        if let Self::Layer(_, n) = self {
            return object.layer_config_ranges.configs_mut().nth(n);
        }
        if let Self::Part(_, part) = self {
            return Some(&mut object.volumes.iter_mut().find(|v| v.id == part)?.config);
        }
        Some(&mut object.config)
    }
}
pub fn text(opt: &ConfigOption, index: usize) -> Option<String> {
    match &opt.value {
        Value::String(v) => Some(v.clone()),
        Value::Points(_) | Value::PointsGroups(_) | Value::IntsGroups(_) => opt.serialize().ok(),
        _ if opt.is_vector() => {
            let items = opt.serialize_items().ok()?;
            Some(items.get(index).or(items.first()).cloned().unwrap_or_default())
        }
        _ => opt.serialize().ok(),
    }
}
pub fn parse(opt: &ConfigOption, index: usize, text: &str) -> Result<ConfigOption, String> {
    let mut result = opt.clone();
    let mut parsed = opt.clone();
    let indexed =
        opt.is_vector() && !matches!(opt.value, Value::Points(_) | Value::PointsGroups(_) | Value::IntsGroups(_));
    match &mut parsed.value {
        Value::String(v) => *v = text.into(),
        Value::Strings(v) => *v = vec![text.into()],
        _ => {
            if !parsed.deserialize(text, false).map_err(|e| e.to_string())? || indexed && parsed.len() != Some(1) {
                return Err(format!("Invalid value: {text}"));
            }
        }
    }
    if !indexed {
        return Ok(parsed);
    }
    result.set_at(&parsed, index, 0).map_err(|e| e.to_string())?;
    Ok(result)
}

/// `has_filaments`: the types of the filaments of the volumes.
fn used_types(s: &Scene) -> Vec<String> {
    let types = s.config.strings("filament_type").unwrap_or_default();
    let objects = s.model.objects.iter();
    let slots = objects.flat_map(|o| o.volumes.iter().flat_map(|v| v.get_extruders(&o.config)));
    slots.map(|id| types.get(id as usize - 1).map_or("PLA", String::as_str).to_owned()).collect()
}
pub struct Change {
    pub revision: u64,
    pub scope: Scope,
    pub kind: Kind,
    pub index: usize,
    pub key: &'static str,
    pub value: ConfigOption,
    pub bambu: bool,
    pub wrapping: bool,
    /// Simple mode picks the style of the supports itself.
    pub simple: bool,
    pub answers: update::Answers,
}
impl Change {
    pub fn commit(&mut self, editor: &mut Editor) -> Result<Option<update::Prompt>, String> {
        if self.revision != editor.revision {
            return Err("Project changed while editing settings".into());
        }
        let s = &editor.scene;
        let (before, parent) = self.scope.resolve(s).ok_or("Missing object")?;
        let mut c = before.as_ref().clone();
        c.insert(self.key, self.value.clone());
        let global = self.scope == Scope::Global;
        let ctx = update::Context {
            global,
            bambu: self.bambu,
            previous: &before,
            filaments: c.strings("filament_settings_id").map_or(1, |v| v.len().max(1)),
            variable: s.model.objects.iter().any(|o| o.layer_height_profile.get().len() > 4),
            wrapping: self.wrapping,
            simple: self.simple,
            types: if self.key.starts_with("support_") { used_types(s) } else { vec![] },
        };
        self.answers.rewind();
        let result = match self.kind {
            Kind::Process => edited::process(&mut c, self.key, &ctx, &mut self.answers)
                .and_then(|()| update::process(&mut c, &ctx, &mut self.answers)),
            Kind::Machine => edited::printer(&mut c, self.key, self.index, self.bambu, &mut self.answers)
                .and_then(|()| update::firmware(&mut c, self.index, &mut self.answers)),
            Kind::Filament => edited::filament(&mut c, self.key, self.index, &mut self.answers)
                .and_then(|()| update::filament(&mut c, self.index, &mut self.answers)),
        };
        if let Err(prompt) = result {
            return Ok(Some(prompt));
        }
        let rules = match self.kind {
            Kind::Machine => rules::printer(&c, self.index, self.bambu, true, self.wrapping),
            Kind::Filament => rules::filament(&c, self.index, self.bambu),
            Kind::Process => rules::process(&c, self.index, global, self.bambu, self.wrapping),
        };
        for (k, v) in rules.corrections {
            if c.get(k).is_some() {
                c.set(k, v).map_err(|e| e.to_string())?;
            }
        }
        if let Some(err) = c.validate(false).get(self.key) {
            return Err(format!("{}: {err}", self.key));
        }
        let mut edits = Vec::new();
        for k in before.diff(&c) {
            if !self.scope.allows(&k) {
                continue;
            }
            let opt = c.get(&k).unwrap();
            let inherit = !global && parent.get(&k).is_some_and(|p| p.equals(opt).unwrap_or(false));
            edits.push((k, (!inherit).then(|| opt.clone())));
        }
        if edits.is_empty() {
            return Ok(None);
        }
        let resize = matches!(self.key, "printable_area" | "printable_height" | "bed_exclude_area");
        let apply = |s: &mut Scene| {
            let target = self.scope.target(s).ok_or("Missing object")?;
            for (k, v) in edits {
                if let Some(v) = v {
                    target.insert(&k, v);
                } else {
                    target.remove(&k);
                }
            }
            if resize {
                s.refresh_bed()?;
            }
            Ok(())
        };
        if !global {
            editor.edit(apply)?;
        } else {
            editor.configure_fields(apply)?;
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn change(e: &Editor, scope: Scope, k: &'static str, text: &str) -> Change {
        let (before, _) = scope.resolve(&e.scene).unwrap();
        Change {
            revision: e.revision,
            scope,
            kind: Kind::Process,
            index: 0,
            key: k,
            value: parse(before.get(k).unwrap(), 0, text).unwrap(),
            bambu: false,
            wrapping: false,
            simple: false,
            answers: Default::default(),
        }
    }
    #[test]
    fn reverting_global_fields_restores_the_saved_project() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = crate::App::new(temp.path());
        assert!(app.desktop.start(temp.path(), &[]).unwrap());
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        app.write_file("save_project_as", &temp.path().join("original.3mf")).unwrap();
        let original = app.editor.scene.config.int("wall_loops").unwrap().to_string();
        let set = |app: &mut crate::App, text: &str| {
            let mut pending = change(&app.editor, Scope::Global, "wall_loops", text);
            assert!(pending.commit(&mut app.editor).unwrap().is_none());
        };
        set(&mut app, "7");
        assert!(app.dirty());
        set(&mut app, &original);
        assert!(!app.dirty(), "manual reversal should return to the saved state");
        set(&mut app, "7");
        app.save_file("save_project").unwrap();
        set(&mut app, &original);
        assert!(app.dirty());
        app.editor.command("add_instance").unwrap();
        set(&mut app, "7");
        assert!(app.dirty(), "a field reversal must not discard geometry changes");
        app.editor.command("undo").unwrap();
        assert!(!app.dirty());
    }

    #[test]
    fn spiral_answers_are_atomic() {
        let mut e = Editor::default();
        let old = e.scene.config.clone();
        let mut pending = change(&e, Scope::Global, "spiral_mode", "1");
        let question = pending.commit(&mut e).unwrap().unwrap();
        assert!(question.text.starts_with("Spiral mode"));
        assert_eq!(e.revision, 0);
        pending.answers.history.push(false);
        assert!(pending.commit(&mut e).unwrap().is_none());
        assert!(old.diff(&e.scene.config).is_empty());
        let mut pending = change(&e, Scope::Global, "spiral_mode", "1");
        pending.answers.history.push(true);
        assert!(pending.commit(&mut e).unwrap().is_none());
        assert_eq!(e.scene.config.int("wall_loops"), Some(1));
        assert_eq!(e.scene.config.int("top_shell_layers"), Some(0));
        assert!(!e.enabled("undo"));
    }
    #[test]
    fn undo_leaves_the_settings_alone() {
        let mut e = Editor::default();
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.load(path).unwrap();
        e.load(path).unwrap();
        assert!(change(&e, Scope::Global, "wall_loops", "7").commit(&mut e).unwrap().is_none());
        assert!(change(&e, Scope::Global, "printable_height", "123").commit(&mut e).unwrap().is_none());
        e.command("undo").unwrap();
        assert_eq!(e.scene.model.objects.len(), 1);
        assert_eq!(e.scene.config.int("wall_loops"), Some(7));
        assert_eq!(e.scene.plates.size[2], 123.);
        // The step back can still be taken again, and a new project ends the history.
        assert!(change(&e, Scope::Global, "wall_loops", "5").commit(&mut e).unwrap().is_none());
        e.command("redo").unwrap();
        assert_eq!((e.scene.model.objects.len(), e.scene.config.int("wall_loops")), (2, Some(5)));
        e.command("new_project").unwrap();
        assert!(!e.enabled("undo"));
    }
    #[test]
    fn part_reset_restores_object_inheritance() {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        let obj = &e.scene.model.objects[0];
        let scope = Scope::Object(obj.id);
        let part = Scope::Part(obj.id, obj.volumes[0].id);
        let original = e.scene.config.int("wall_loops");
        for (s, v) in [(scope, "7"), (part, "9"), (part, "7")] {
            assert!(change(&e, s, "wall_loops", v).commit(&mut e).unwrap().is_none());
            assert_eq!(s.resolve(&e.scene).unwrap().0.int("wall_loops"), v.parse().ok());
        }
        assert_eq!(e.scene.config.int("wall_loops"), original);
        assert!(!e.scene.model.objects[0].volumes[0].config.has("wall_loops"));
        e.command("undo").unwrap();
        assert_eq!(part.resolve(&e.scene).unwrap().0.int("wall_loops"), Some(9));
    }
    #[test]
    fn vector_fields_do_not_replace_neighbors() {
        let color: ConfigOption = Value::Strings(vec!["#FF0000".into(), "#00FF00".into()]).into();
        let next = parse(&color, 1, "#0000FF").unwrap();
        assert_eq!(text(&next, 0).unwrap(), "#FF0000");
        assert_eq!(text(&next, 1).unwrap(), "#0000FF");
        let code = "G1 X0 ; start\nM117 \"ok\"";
        assert_eq!(text(&parse(&color, 1, code).unwrap(), 1).unwrap(), code);
        let lengths: ConfigOption = Value::Floats(vec![1., 2.]).into();
        assert!(parse(&lengths, 1, "4,5").is_err());
        assert_eq!(text(&parse(&lengths, 1, "3.5").unwrap(), 1).unwrap(), "3.5");
    }
}
