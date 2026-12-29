//! HintNotification.cpp. The release file has plain text and documentation links.
use super::*;
#[derive(Default)]
pub(super) struct Deck {
    entries: Vec<String>,
    used: std::collections::HashSet<usize>,
}
fn value<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.lines().filter_map(|line| line.split_once('=')).find_map(|(k, v)| (k.trim() == key).then(|| v.trim()))
}
impl Deck {
    fn choose(&mut self, tags: &[&str], seed: u64) -> Option<(String, String)> {
        let mut eligible: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let matches = |key| value(s, key).unwrap_or_default().split(';').any(|tag| tags.contains(&tag.trim()));
                value(s, "enabled_tags")
                    .unwrap_or_default()
                    .split(';')
                    .map(str::trim)
                    .all(|t| t.is_empty() || tags.contains(&t))
                    && !matches("disabled_tags")
                    && value(s, "text").is_some()
            })
            .collect();
        if eligible.iter().all(|(i, _)| self.used.contains(i)) {
            self.used.clear();
        }
        eligible.retain(|(i, _)| !self.used.contains(i));
        let weight = |s: &str| value(s, "weight").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1).max(1) as u64;
        eligible.sort_by_key(|(_, s)| weight(s));
        let mut roll = seed.checked_rem(eligible.iter().map(|(_, s)| weight(s)).sum())?;
        for (i, s) in eligible {
            if roll < weight(s) {
                self.used.insert(i);
                let text = value(s, "text")?.replace("\\n", "\n").replace("<b>", "").replace("</b>", "");
                let link = value(s, "documentation_link").filter(|u| u.starts_with("https://")).unwrap_or_default();
                return Some((text, link.into()));
            }
            roll -= weight(s);
        }
        None
    }
}
impl App {
    pub(crate) fn hint(&mut self) {
        use orca_config::defs::Mode;
        let deck = &mut self.notices.hints;
        if deck.entries.is_empty()
            && let Ok(file) = std::fs::read_to_string(self.root.join("data/hints.ini"))
        {
            deck.entries = file.split("[hint:").skip(1).map(str::to_owned).collect();
        }
        let mode = match self.settings.mode {
            Mode::Simple => "simple",
            Mode::Advanced => "advanced",
            _ => "expert",
        };
        let mut tags = vec!["FFF", mode, "Linux"];
        if let Some(material) = self.editor.scene.config.strings("filament_type").and_then(|v| v.first()) {
            tags.push(material);
        }
        if self.settings.bundle.as_ref().is_some_and(|b| b.filament_names.len() > 1) {
            tags.push("MMU");
        }
        let seed =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
        if let Some((text, url)) = deck.choose(&tags, seed) {
            self.notices.push(Level::Hint, text, Action::Hint(url), None);
        }
    }
}
#[test]
fn eligibility_and_no_repeat() {
    let mut deck = Deck {
        entries: vec![
            "text = A\nenabled_tags = FFF".into(),
            "text = B\ndisabled_tags = expert".into(),
            "text = C\nweight = 2".into(),
        ],
        ..Default::default()
    };
    let tags = ["FFF", "expert"];
    assert_eq!(deck.choose(&tags, 2).unwrap().0, "C");
    assert_eq!(deck.choose(&tags, 0).unwrap().0, "A");
    assert_eq!(deck.choose(&tags, 0).unwrap().0, "A");
}
