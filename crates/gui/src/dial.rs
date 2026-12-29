//! The Speed Dial: `ActionRegistry.cpp`, `NativeCommands.cpp`, `SpeedDialDialog.cpp` and their page.
use super::*;
use orca_config::defs::{Mode, PRINT_CONFIG};
use search::{Field, Index, Names, Row, Step, Zone};
use serde_json::{Value as Json, json};
use std::time::{SystemTime, UNIX_EPOCH};
mod commands;
mod popup;
mod search;
#[cfg(test)]
mod tests;

pub const SECTION: &str = "speed_dial";
const FAVOURITES: usize = 10;
const ORCA: &str = "OrcaSlicer";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Input {
    #[default]
    None,
    Percent,
    Tab,
}
#[derive(Clone, Debug, Default)]
enum Run {
    #[default]
    Nothing,
    Command(&'static str),
    Setting(&'static str, &'static str, &'static str),
    Plate(usize),
    Project(String),
}
#[derive(Clone, Debug)]
pub struct Action {
    id: String,
    title: String,
    group: String,
    source: String,
    /// The descriptive name of a setting where its row shows a shorter one.
    full_label: String,
    /// English title, group, source and full label where the shown text differs.
    english: [String; 4],
    plugin: bool,
    input: Input,
    icon: String,
    mode: Mode,
    tooltip: String,
    wiki: String,
    run: Run,
    count: u64,
    last: i64,
}
impl Default for Action {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            group: String::new(),
            source: String::new(),
            full_label: String::new(),
            english: Default::default(),
            plugin: false,
            input: Input::None,
            icon: String::new(),
            mode: Mode::Simple,
            tooltip: String::new(),
            wiki: String::new(),
            run: Run::Nothing,
            count: 0,
            last: 0,
        }
    }
}
impl Action {
    fn english(&self, field: Field) -> &str {
        match field {
            Field::TitleEn => &self.english[0],
            Field::GroupEn => &self.english[1],
            Field::SourceEn => &self.english[2],
            Field::FullLabelEn => &self.english[3],
            _ => "",
        }
    }
    fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Advanced => "advanced",
            Mode::Expert => "expert",
            Mode::Develop => "develop",
            _ => "simple",
        }
    }
    /// Keeps only the English texts that differ from the shown ones.
    fn with_english(mut self, english: [&str; 4]) -> Self {
        let shown = [&self.title, &self.group, &self.source, &self.full_label];
        self.english = std::array::from_fn(|i| if english[i] == shown[i] { String::new() } else { english[i].into() });
        self
    }
}
fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Advanced => "Advanced",
        Mode::Expert => "Expert",
        Mode::Develop => "Developer",
        _ => "Simple",
    }
}
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
/// How often and how recently: the score halves in 30 days.
fn frecency(count: u64, last: i64, now: i64) -> f64 {
    count as f64 * (-((now - last) as f64 / 86400.).max(0.) / 30.).exp2()
}
fn unique(ids: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for id in ids {
        if out.len() < FAVOURITES && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// What the program remembers of the actions, in the original's section of its configuration.
impl desktop::Desktop {
    fn dial(&self, key: &str) -> Json {
        let text = self.config.settings[SECTION][key].as_str().unwrap_or_default();
        serde_json::from_str(text).unwrap_or_default()
    }
    fn set_dial(&mut self, key: &str, value: &Json) {
        self.config.settings[SECTION][key] = value.to_string().into();
        self.dirty = true;
    }
    fn favourites(&self) -> Vec<String> {
        let list = self.dial("favourite_actions");
        unique(list.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)))
    }
    /// Returns false when all places are taken.
    fn set_favourite(&mut self, id: &str, on: bool) -> bool {
        let mut list = self.favourites();
        match list.iter().position(|f| f == id) {
            None if on && list.len() >= FAVOURITES => return false,
            None if on => list.push(id.into()),
            Some(i) if !on => drop(list.remove(i)),
            _ => {}
        }
        self.set_dial("favourite_actions", &json!(list));
        true
    }
    fn swap_favourites(&mut self, a: &str, b: &str) {
        let mut list = self.favourites();
        let place = |id| list.iter().position(|f| f == id);
        if let (Some(a), Some(b)) = (place(a), place(b)) {
            list.swap(a, b);
            self.set_dial("favourite_actions", &json!(list));
        }
    }
    fn count_action(&mut self, id: &str, now: i64) {
        let mut stats = self.dial("stats");
        if !stats.is_object() {
            stats = json!({});
        }
        let count = stats[id]["count"].as_u64().unwrap_or(0);
        stats[id] = json!({"count": count + 1, "last": now});
        self.set_dial("stats", &stats);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Actions,
    Percent,
    Tabs,
}
/// The open window.
pub struct Dial {
    actions: Vec<Action>,
    index: Index,
    favourites: Vec<String>,
    recent: Vec<usize>,
    mode: Mode,
    expanded: bool,
    phase: Phase,
    /// When the tabs came up: the second half of a double click does not choose one.
    entered: f64,
    query: String,
    /// The rows of the query that is stored with them.
    rows: Option<(String, Vec<Row>)>,
    selected: (Zone, usize),
    reveal: bool,
    cursor_end: bool,
    /// The action under the resting pointer, and the one that waits: since when, and last move.
    hover: Option<usize>,
    resting: Option<(usize, f64, f64, Pos2)>,
    hint: Option<(String, f64)>,
    question: Option<(usize, String)>,
}
impl Dial {
    fn new(mut actions: Vec<Action>, d: &mut desktop::Desktop, plugins: &str) -> Self {
        let (stats, now) = (d.dial("stats"), now());
        for a in &mut actions {
            let stats = &stats[&a.id];
            a.count = stats["count"].as_u64().unwrap_or(0);
            a.last = stats["last"].as_i64().unwrap_or(0);
        }
        actions.sort_by(|a, b| {
            let score = |a: &Action| frecency(a.count, a.last, now);
            score(b).total_cmp(&score(a)).then_with(|| (&a.title, &a.source, &a.id).cmp(&(&b.title, &b.source, &b.id)))
        });
        let stored = d.favourites();
        let live = |id: &String| actions.iter().any(|a| a.id == *id);
        let favourites: Vec<_> = stored.iter().filter(|id| live(id)).cloned().collect();
        if favourites.len() != stored.len() {
            d.set_dial("favourite_actions", &json!(favourites));
        }
        let mut recent: Vec<_> = (0..actions.len()).filter(|&i| actions[i].last > 0).collect();
        recent.sort_by(|&a, &b| actions[b].last.cmp(&actions[a].last).then_with(|| actions[a].id.cmp(&actions[b].id)));
        recent.truncate(d.number("speed_dial_recent_count", 5) as usize);
        Self {
            index: Index::new(&actions, plugins),
            actions,
            favourites,
            recent,
            mode: d.effective_mode(),
            expanded: d.dial("tooltip_expanded").as_bool().unwrap_or(true),
            phase: Phase::Actions,
            entered: 0.,
            query: String::new(),
            rows: None,
            selected: (Zone::List, 0),
            reveal: false,
            cursor_end: false,
            hover: None,
            resting: None,
            hint: None,
            question: None,
        }
    }
    fn find(&self, id: &str) -> Option<usize> {
        self.actions.iter().position(|a| a.id == id)
    }
}

impl App {
    fn setting_actions(&self) -> Vec<Action> {
        let mut details = HashMap::new();
        for line in include_str!("dial/settings.tsv").lines() {
            let f: Vec<_> = line.split('\t').collect();
            details.insert((f[0], f[1]), (f[2], f[3]));
        }
        let c = &self.editor.scene.config;
        let (bambu, wrapping) = self.printer_kind(c);
        let mut out = vec![];
        let mut seen = std::collections::HashSet::new();
        for (tab, kind) in [("Process", 1), ("Filament", 3), ("Printer", 5)] {
            let rules = match tab {
                "Printer" => rules::printer(c, 0, bambu, true, wrapping),
                "Filament" => rules::filament(c, 0, bambu),
                _ => rules::process(c, 0, true, bambu, wrapping),
            };
            for (page, group, key) in settings::fields(tab) {
                let Some(def) = PRINT_CONFIG.get(key).filter(|_| rules.visible(key)) else { continue };
                if c.get(key).is_none() || !seen.insert((tab, key)) {
                    continue;
                }
                let title = if def.label.is_empty() { def.full_label } else { def.label };
                let full = if def.full_label == title { "" } else { def.full_label };
                let path = |tr: &dyn Fn(&str) -> String| [tab, page, group].map(tr).join(" : ");
                let (icon, wiki) = details.get(&(tab, key)).copied().unwrap_or_default();
                let source = path(&|s| self.tr(s));
                let translate = |s: &str| if s.is_empty() { String::new() } else { self.tr(s) };
                let action = Action {
                    id: format!("orca_setting:{key}:{kind}"),
                    title: self.tr(title),
                    source,
                    full_label: translate(full),
                    icon: icon.into(),
                    mode: def.mode,
                    tooltip: translate(def.tooltip),
                    wiki: wiki.into(),
                    run: Run::Setting(tab, page, key),
                    ..Action::default()
                };
                out.push(action.with_english([title, "", &path(&|s| s.into()), full]));
            }
        }
        out
    }
    fn dial_actions(&self) -> Vec<Action> {
        let mut out = self.setting_actions();
        for c in commands::catalogue().filter(|c| !commands::MISSING.contains(&c.key)) {
            let action = Action {
                id: format!("orca_command:{}:orca", c.key),
                title: self.tr(c.title),
                group: self.tr(c.group),
                source: ORCA.into(),
                input: c.input,
                icon: c.icon.into(),
                run: Run::Command(c.key),
                ..Action::default()
            };
            out.push(action.with_english([c.title, c.group, ORCA, ""]));
        }
        if !self.preview.external() {
            for (i, plate) in self.editor.scene.plates.plates.iter().enumerate() {
                let name = if plate.name.is_empty() { String::new() } else { format!(" ({})", plate.name) };
                let title = |text: &str| format!("{text} {}{name}", i + 1);
                let action = Action {
                    id: format!("orca_plate_goto:{i}:orca"),
                    title: title(&self.tr("Go to Plate")),
                    group: self.tr("Plate"),
                    source: ORCA.into(),
                    run: Run::Plate(i),
                    ..Action::default()
                };
                out.push(action.with_english([&title("Go to Plate"), "Plate", ORCA, ""]));
            }
        }
        for path in self.desktop.recent().into_iter().filter(|p| Path::new(p).exists()) {
            let name = Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
            let action = Action {
                id: format!("orca_recent_project:{path}:orca"),
                title: name.clone(),
                group: self.tr("Recent Projects"),
                source: path.clone(),
                run: Run::Project(path.clone()),
                ..Action::default()
            };
            out.push(action.with_english([&name, "Recent Projects", &path, ""]));
        }
        out
    }
    pub fn open_dial(&mut self) {
        let actions = self.dial_actions();
        let plugins = self.tr("Plugins");
        self.prepare.dial = Some(Box::new(Dial::new(actions, &mut self.desktop, &plugins)));
    }
    /// Runs an action after the window is closed.
    fn run_action(&mut self, a: &Action, param: &str, ctx: &Context) {
        let message = match &a.run {
            Run::Nothing => None,
            Run::Command(key) => self.command(key, param, ctx),
            Run::Setting(tab, page, key) => {
                self.show_setting(tab, page, key);
                None
            }
            Run::Plate(i) => self.command("plate_goto", &i.to_string(), ctx),
            Run::Project(path) => {
                self.request(files::Next::Open(path.into()), ctx);
                None
            }
        };
        self.desktop.count_action(&a.id, now());
        if let Some(message) = message {
            self.message = self.tr(message);
        }
    }
    /// `Sidebar::jump_to_option`
    fn show_setting(&mut self, tab: &'static str, page: &'static str, key: &'static str) {
        self.home = false;
        self.preview.active = false;
        self.prepare.collapsed = false;
        let s = &mut self.settings;
        s.query.clear();
        (s.tab, s.page) = (tab, page);
        s.scope = fields::Scope::Global;
        s.show = Some((key, None));
    }
}
