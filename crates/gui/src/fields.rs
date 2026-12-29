//! Option editing, scoped inheritance, and the pending settings transaction.
use crate::{
    rules,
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
}
impl Scope {
    pub fn allows(self, k: &str) -> bool {
        static REGION: LazyLock<BTreeSet<&str>> = LazyLock::new(|| PrintRegionConfig::keys().into_iter().collect());
        static OBJECT: LazyLock<BTreeSet<&str>> = LazyLock::new(|| PrintObjectConfig::keys().into_iter().collect());
        match self {
            Self::Global => true,
            Self::Object(_) => REGION.contains(k) || OBJECT.contains(k),
            Self::Part(..) => REGION.contains(k),
        }
    }
    pub fn resolve(self, s: &Scene) -> Option<(Cow<'_, DynamicConfig>, Cow<'_, DynamicConfig>)> {
        let id = match self {
            Self::Global => return Some((Cow::Borrowed(&s.config), Cow::Borrowed(&s.config))),
            Self::Object(id) | Self::Part(id, _) => id,
        };
        let object = s.model.objects.iter().find(|o| o.id == id)?;
        let mut next = s.config.clone();
        next.apply(&object.config, true).ok()?;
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
            Self::Object(id) | Self::Part(id, _) => id,
        };
        let object = s.model.objects.iter_mut().find(|o| o.id == id)?;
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

pub struct Change {
    pub revision: u64,
    pub scope: Scope,
    pub kind: Kind,
    pub index: usize,
    pub key: &'static str,
    pub value: ConfigOption,
    pub bambu: bool,
    pub wrapping: bool,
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
        };
        let result = match self.kind {
            Kind::Process => update::process(&mut c, &ctx, &mut self.answers),
            Kind::Machine => update::firmware(&mut c, self.index, &mut self.answers),
            Kind::Filament => Ok(()),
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
        editor.edit(|s| {
            let target = self.scope.target(s).ok_or("Missing object")?;
            for (k, v) in edits {
                if let Some(v) = v {
                    target.insert(&k, v);
                } else {
                    target.remove(&k);
                }
            }
            if matches!(self.key, "printable_area" | "printable_height" | "bed_exclude_area") {
                s.refresh_bed()?;
            }
            Ok(())
        })?;
        Ok(None)
    }
}
