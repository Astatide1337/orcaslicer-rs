//! The search of the Speed Dial page (`resources/web/dialog/SpeedDial/speeddial.js` and
//! `resources/web/js/fuzzy-search.js`). Offsets count UTF-16 units, as in JavaScript.
use super::Action;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

pub type Ranges = Vec<[usize; 2]>;
type Units = Vec<u16>;
/// Matched text ranges of one action.
pub type Matched = HashMap<Field, Ranges>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Title,
    Group,
    Source,
    Plugin,
    TitleEn,
    GroupEn,
    SourceEn,
    FullLabelEn,
}

const PHRASE: f64 = 10_000_000.;
const CONTIGUOUS: f64 = 100_000.;
const TITLE: f64 = 2000.;
const GROUP: f64 = 1000.;

static FOLD: LazyLock<HashMap<u16, u16>> = LazyLock::new(|| {
    let mut unit = [0; 2];
    include_str!("fold.tsv")
        .trim_end_matches('\n')
        .split('\t')
        .map(|pair| {
            let mut chars = pair.chars().map(|c| c.encode_utf16(&mut unit)[0]);
            (chars.next().unwrap(), chars.next().unwrap())
        })
        .collect()
});

/// `NormText`: lower case without accents, one unit for each input unit.
fn norm(text: &str) -> Units {
    text.encode_utf16()
        .map(|u| {
            if let Some(&folded) = FOLD.get(&u) {
                return folded;
            }
            let Some(c) = char::from_u32(u.into()) else { return u };
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) => u16::try_from(u32::from(l)).unwrap_or(u),
                _ => u,
            }
        })
        .collect()
}
fn space(u: u16) -> bool {
    u == 0xfeff || char::from_u32(u.into()).is_some_and(|c| c.is_whitespace() && c != '\u{85}')
}
fn word(u: Option<&u16>) -> bool {
    u.is_some_and(|&u| u < 0x80 && ((u as u8).is_ascii_alphanumeric() || u as u8 == b'_'))
}
/// The first match of `\bneedle\b`.
fn whole_word(text: &[u16], needle: &[u16]) -> Option<usize> {
    let boundary = |i: usize| word(i.checked_sub(1).and_then(|i| text.get(i))) != word(text.get(i));
    let mut starts = (0..=text.len().checked_sub(needle.len())?).filter(|&i| text[i..].starts_with(needle));
    starts.find(|&i| boundary(i) && boundary(i + needle.len()))
}
fn push(ranges: &mut Ranges, i: usize) {
    match ranges.last_mut() {
        Some(last) if last[1] == i => last[1] = i + 1,
        _ => ranges.push([i, i + 1]),
    }
}
/// `FuzzyRangesNorm`: the shortest stretch that holds the needle's letters in order.
fn shortest(text: &[u16], needle: &[u16]) -> Option<Ranges> {
    let mut best: Option<(usize, Ranges)> = None;
    for start in (0..text.len()).filter(|&i| Some(&text[i]) == needle.first()) {
        let (mut ranges, mut found) = (vec![], 0);
        for (i, unit) in text.iter().enumerate().skip(start) {
            if *unit == needle[found] {
                push(&mut ranges, i);
                found += 1;
                if found == needle.len() {
                    break;
                }
            }
        }
        // A later start cannot succeed either.
        if found < needle.len() {
            break;
        }
        let span = ranges.last()?[1] - start;
        if best.as_ref().is_none_or(|(least, _)| span < *least) {
            if span == needle.len() {
                return Some(ranges);
            }
            best = Some((span, ranges));
        }
    }
    best.map(|(_, ranges)| ranges)
}
/// `FuzzyRanges`: the first letters that fit.
fn first(text: &str, query: &str) -> Option<Ranges> {
    let (text, needle) = (norm(text), norm(query));
    let (mut ranges, mut found) = (vec![], 0);
    for (i, unit) in text.iter().enumerate() {
        if needle.get(found) == Some(unit) {
            push(&mut ranges, i);
            found += 1;
        }
    }
    (found == needle.len() && found > 0).then_some(ranges)
}

struct Haystack {
    text: Units,
    weight: f64,
    range: Option<Field>,
}
fn haystacks(a: &Action, plugins: &str) -> Vec<Haystack> {
    let (visible, hidden) = if a.plugin { (plugins, "plugin plugins") } else { ("", "") };
    [
        (a.title.as_str(), TITLE, Some(Field::Title)),
        (&a.group, GROUP, Some(Field::Group)),
        (&a.source, 0., Some(Field::Source)),
        (&a.full_label, 0., None),
        (visible, GROUP, Some(Field::Plugin)),
        (hidden, GROUP, None),
        (a.english(Field::TitleEn), TITLE, Some(Field::TitleEn)),
        (a.english(Field::GroupEn), GROUP, Some(Field::GroupEn)),
        (a.english(Field::SourceEn), 0., Some(Field::SourceEn)),
        (a.english(Field::FullLabelEn), 0., Some(Field::FullLabelEn)),
    ]
    .into_iter()
    .filter(|(text, ..)| !text.is_empty())
    .map(|(text, weight, range)| Haystack { text: norm(text), weight, range })
    .collect()
}
/// `matchFields`: the best score of one needle, and where it was found.
fn score(fields: &[Haystack], needle: &[u16]) -> Option<(f64, Vec<(Field, Ranges)>)> {
    let (mut best, mut found) = (None::<f64>, vec![]);
    for field in fields {
        let (ranges, contiguous) = if let Some(i) = whole_word(&field.text, needle) {
            (vec![[i, i + needle.len()]], true)
        } else {
            let Some(ranges) = shortest(&field.text, needle) else { continue };
            let whole = ranges.len() == 1;
            (ranges, whole)
        };
        let gaps: usize = ranges.windows(2).map(|w| w[1][0] - w[0][1]).sum();
        let value = if contiguous { CONTIGUOUS } else { 0. } + field.weight + 1000.
            - ranges[0][0] as f64 * 10.
            - gaps as f64 * 10.;
        best = Some(best.map_or(value, |b| b.max(value)));
        if let Some(range) = field.range {
            found.push((range, ranges));
        }
    }
    best.map(|best| (best, found))
}
fn merge(ranges: &mut Ranges) {
    ranges.sort_unstable();
    let mut out: Ranges = vec![];
    for r in ranges.drain(..) {
        match out.last_mut() {
            Some(last) if r[0] <= last[1] => last[1] = last[1].max(r[1]),
            _ => out.push(r),
        }
    }
    *ranges = out;
}
/// JavaScript's `<` on strings.
fn compare(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}
fn by_name(a: &Action, b: &Action) -> Ordering {
    compare(&a.title, &b.title).then_with(|| compare(&a.id, &b.id))
}

/// The settings modes that the query names.
fn named_modes(needle: &[u16]) -> Vec<&'static str> {
    let text = String::from_utf16_lossy(needle);
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter_map(|word| match word {
            "advanced" => Some("advanced"),
            "expert" => Some("expert"),
            "developer" | "develop" => Some("develop"),
            _ => None,
        })
        .collect()
}

/// One row of the list: the action's index and where the query, if there is one, matched it.
#[derive(Clone, Debug, Default)]
pub struct Row {
    pub action: usize,
    pub matched: Option<Matched>,
    pub recent: bool,
}

/// All actions with their normalized text, so that each key press only compares.
pub struct Index {
    fields: Vec<Vec<Haystack>>,
}
impl Index {
    pub fn new(actions: &[Action], plugins: &str) -> Self {
        Self { fields: actions.iter().map(|a| haystacks(a, plugins)).collect() }
    }
    /// `searchActions`: every word must be found, but each may be in another field. A match of the
    /// whole query in one field comes first.
    pub fn search(&self, actions: &[Action], query: &str) -> Vec<Row> {
        let needle = norm(query.trim());
        let tokens: Vec<_> = needle.split(|&u| space(u)).filter(|t| !t.is_empty()).collect();
        let mut rows = vec![];
        for (i, fields) in self.fields.iter().enumerate() {
            let (value, found) = if let Some((value, found)) = score(fields, &needle) {
                (value + PHRASE, found)
            } else if tokens.len() < 2 {
                continue;
            } else {
                let parts: Option<Vec<_>> = tokens.iter().map(|t| score(fields, t)).collect();
                let Some(parts) = parts else { continue };
                (parts.iter().map(|p| p.0).sum(), parts.into_iter().flat_map(|p| p.1).collect())
            };
            let mut matched = Matched::new();
            for (field, ranges) in found {
                matched.entry(field).or_default().extend(ranges);
            }
            matched.values_mut().for_each(merge);
            rows.push((value, Row { action: i, matched: Some(matched), recent: false }));
        }
        rows.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| by_name(&actions[a.1.action], &actions[b.1.action])));
        let mut rows: Vec<_> = rows.into_iter().map(|r| r.1).collect();
        // Settings of a named mode follow the text matches.
        let modes = named_modes(&needle);
        if !modes.is_empty() {
            let seen: HashSet<_> = rows.iter().map(|r| r.action).collect();
            let mut extra: Vec<_> =
                (0..actions.len()).filter(|i| !seen.contains(i) && modes.contains(&actions[*i].mode_name())).collect();
            extra.sort_by(|&a, &b| by_name(&actions[a], &actions[b]));
            rows.extend(extra.into_iter().map(|action| Row { action, matched: Some(Matched::new()), recent: false }));
        }
        rows
    }
}

pub struct Names<'a> {
    pub plugins: &'a str,
    pub other: &'a str,
}
/// `actionCategory`
pub fn category<'a>(a: &'a Action, names: &Names<'a>) -> &'a str {
    if a.plugin {
        return names.plugins;
    }
    if !a.group.is_empty() {
        return &a.group;
    }
    let first = a.source.split(" : ").next().unwrap_or_default();
    if first.is_empty() { names.other } else { first }
}
/// The list for an empty query: recent actions, then the rest by category.
pub fn grouped(actions: &[Action], recent: &[usize], names: &Names) -> Vec<Row> {
    let mut groups: Vec<(&str, Vec<usize>)> = vec![];
    for i in (0..actions.len()).filter(|i| !recent.contains(i)) {
        let name = category(&actions[i], names);
        match groups.iter_mut().find(|g| g.0 == name) {
            Some(group) => group.1.push(i),
            None => groups.push((name, vec![i])),
        }
    }
    groups.sort_by(|a, b| compare(&a.0.to_lowercase(), &b.0.to_lowercase()));
    let recent = recent.iter().map(|&action| Row { action, matched: None, recent: true });
    let rest = groups.into_iter().flat_map(|g| g.1).map(|action| Row { action, ..Row::default() });
    recent.chain(rest).collect()
}
/// `commandSections`: the heading above a row, if one starts there.
pub fn heading<'a>(
    actions: &'a [Action],
    rows: &[Row],
    i: usize,
    names: &Names<'a>,
    recent: &'a str,
) -> Option<&'a str> {
    let row = &rows[i];
    if row.recent {
        return (i == 0).then_some(recent);
    }
    let name = category(&actions[row.action], names);
    let before = i.checked_sub(1).map(|i| &rows[i]).filter(|r| !r.recent);
    (before.map(|r| category(&actions[r.action], names)) != Some(name)).then_some(name)
}
/// `actionEyebrow`: the small text above the name, and the field that it shows.
pub fn eyebrow<'a>(a: &'a Action, row: &Row, plugins: &'a str) -> (&'a str, Field) {
    match () {
        () if a.plugin && (row.matched.is_some() || row.recent) => (plugins, Field::Plugin),
        () if !a.group.is_empty() => (&a.group, Field::Group),
        () => (&a.source, Field::Source),
    }
}
/// `completionFor`: the rest of the word being typed, taken from the best results.
pub fn completion(actions: &[Action], rows: &[Row], query: &str) -> Option<String> {
    let typed = norm(query);
    let typed = typed.split(|&u| space(u)).rfind(|t| !t.is_empty())?;
    for row in rows.iter().take(10) {
        let a = &actions[row.action];
        let english = [Field::TitleEn, Field::GroupEn, Field::SourceEn, Field::FullLabelEn].map(|f| a.english(f));
        for text in [&a.title, &a.group, &a.source, &a.full_label].map(String::as_str).into_iter().chain(english) {
            for word in text.split(|c: char| c.is_whitespace() || c == ':').filter(|w| !w.is_empty()) {
                let folded = norm(word);
                if folded.len() > typed.len() && folded.starts_with(typed) {
                    let units: Units = word.encode_utf16().skip(typed.len()).collect();
                    return Some(String::from_utf16_lossy(&units));
                }
            }
        }
    }
    None
}
/// `tabTitle`
pub fn tab_title(id: &str, title: &str) -> String {
    if !title.trim().is_empty() {
        return title.trim().into();
    }
    let mut inside = false;
    id.to_lowercase()
        .chars()
        .map(|c| {
            let letter = c.is_ascii_alphanumeric() || c == '_';
            let start = letter && !inside;
            inside = letter;
            if start { c.to_ascii_uppercase() } else { c }
        })
        .collect()
}
/// `filterTabs` and `tabAliasHint`: whether a tab matches, and its English title if only that did.
pub fn tab(id: &str, title: &str, english: &str, query: &str) -> Option<Option<Ranges>> {
    let query = query.trim();
    if query.is_empty() || first(&tab_title(id, title), query).is_some() || first(id, query).is_some() {
        return Some(None);
    }
    first(english, query).map(Some)
}

/// The two texts of a row that an English query matched: beside the breadcrumb, and beside the name.
pub fn english_hints<'a>(a: &'a Action, m: &Matched, visible: bool) -> [Option<(&'a str, Ranges)>; 2] {
    let at = |f| m.get(&f).cloned();
    let crumb = [Field::GroupEn, Field::SourceEn].into_iter().find_map(|f| Some((a.english(f), at(f)?)));
    let hit = [Field::TitleEn, Field::GroupEn, Field::SourceEn, Field::FullLabelEn]
        .into_iter()
        .find_map(|f| Some((f, at(f)?)));
    let name = hit.filter(|_| !visible).map(|(field, ranges)| {
        if a.english(Field::TitleEn).is_empty() {
            (a.english(field), ranges)
        } else {
            (a.english(Field::TitleEn), at(Field::TitleEn).unwrap_or_default())
        }
    });
    [crumb, name]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    List,
    Favourites,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
}
/// `nextSel`
pub fn step((zone, i): (Zone, usize), key: Step, rows: usize, favourites: usize) -> (Zone, usize) {
    let last = rows.saturating_sub(1);
    match (key, zone) {
        (Step::Down, Zone::Favourites) => (Zone::List, 0),
        (Step::Down, Zone::List) => (zone, if i >= last { 0 } else { i + 1 }),
        (Step::Up, Zone::List) if i > 0 => (zone, i - 1),
        (Step::Up, Zone::List) if favourites > 0 => (Zone::Favourites, 0),
        (Step::Up, Zone::List) => (zone, last),
        (Step::Left, Zone::Favourites) => (zone, i.saturating_sub(1)),
        (Step::Right, Zone::Favourites) => (zone, (i + 1).min(favourites.saturating_sub(1))),
        _ => (zone, i),
    }
}
