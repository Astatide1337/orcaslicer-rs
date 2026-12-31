//! GUI_App.cpp load_language and GUI/I18N.hpp. Keep dictionaries independent
//! of the process locale so a GUI language change never alters G-code.
mod ascii_fold;
mod ascii_table;

pub use ascii_fold::{ascii_replacement, fold_utf8_to_ascii};

use std::{fs, path::Path};

#[derive(Clone)]
pub struct Language {
    pub code: String,
    messages: Vec<(String, String)>,
}

// Preferences.cpp create_item_language_combobox, sorted by wx description.
const LANGUAGES: &[(&str, &str)] = &[
    ("eu", "Euskara"),
    ("ca", "Catalan"),
    ("zh_CN", "中文(简体)"),
    ("zh_TW", "中文(繁體)"),
    ("cs", "Czech"),
    ("nl", "Nederlands"),
    ("en", "English"),
    ("fr", "French"),
    ("de", "Deutsch"),
    ("hu", "Magyar"),
    ("it", "italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("lt", "Lietuvių"),
    ("pl", "Polski"),
    ("pt_BR", "Português (Brasil)"),
    ("ro", "Romanian"),
    ("ru", "Русский"),
    ("es", "Español"),
    ("sv", "Svenska"),
    ("th", "ไทย"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Tiếng Việt"),
];
pub fn available(root: &Path) -> Vec<(&'static str, &'static str)> {
    LANGUAGES
        .iter()
        .copied()
        .filter(|&(code, _)| code == "en" || root.join("i18n").join(code).join("OrcaSlicer.mo").is_file())
        .collect()
}

pub fn system() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

impl Language {
    pub fn load(root: &Path, locale: &str) -> Result<Self, String> {
        let name = locale.split(['.', '@']).next().unwrap_or_default().replace('-', "_");
        let base = name.split('_').next().unwrap_or_default();
        let code = match name.as_str() {
            "zh_TW" | "zh_HK" | "zh_Hant" => "zh_TW",
            "zh" | "zh_CN" | "zh_SG" | "zh_Hans" => "zh_CN",
            "pt_BR" => "pt_BR",
            _ if base == "sk" => "cs",
            _ if base.len() == 2 && base.bytes().all(|c| c.is_ascii_lowercase()) => base,
            _ => "en",
        };
        let file = root.join("i18n").join(code).join("OrcaSlicer.mo");
        if code == "en" || !LANGUAGES.iter().any(|v| v.0 == code) || !file.is_file() {
            return Ok(Self { code: "en".into(), messages: vec![] });
        }
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        let messages = decode(&bytes).ok_or_else(|| format!("Invalid catalogue: {}", file.display()))?;
        Ok(Self { code: code.into(), messages })
    }
    fn lookup(&self, id: &str) -> Option<&str> {
        let i = self.messages.binary_search_by(|(key, _)| key.as_str().cmp(id)).ok()?;
        Some(&self.messages[i].1)
    }
    pub fn tr<'a>(&'a self, id: &'a str) -> &'a str {
        self.lookup(id).and_then(|m| m.split('\0').next()).unwrap_or(id)
    }
    pub fn context<'a>(&'a self, ctx: &str, id: &'a str) -> &'a str {
        self.lookup(&format!("{ctx}\x04{id}")).unwrap_or(id)
    }
    pub fn plural<'a>(&'a self, id: &'a str, plural: &'a str, n: u32) -> &'a str {
        // Integer Plural-Forms expressions shipped with 2.5.5.
        let digit = n % 10;
        let pair = n % 100;
        let form = match self.code.as_str() {
            "ja" | "ko" | "th" | "vi" | "zh_CN" | "zh_TW" => 0,
            "fr" => usize::from(n > 1),
            "cs" => match n {
                1 => 0,
                2..=4 => 1,
                _ => 2,
            },
            "lt" if (11..=19).contains(&pair) => 2,
            "lt" => match digit {
                1 => 0,
                2..=9 => 1,
                _ => 2,
            },
            "pl" if n == 1 => 0,
            "ru" | "uk" if digit == 1 && pair != 11 => 0,
            "pl" | "ru" | "uk" if (2..=4).contains(&digit) && !(12..=14).contains(&pair) => 1,
            "pl" | "ru" | "uk" => 2,
            _ => usize::from(n != 1),
        };
        self.lookup(id).and_then(|m| m.split('\0').nth(form)).unwrap_or(if n == 1 { id } else { plural })
    }
    // Field.cpp accepts either separator for a scalar. Never apply to lists.
    pub fn number(&self, value: &str) -> String {
        match self.code.as_str() {
            "ca" | "cs" | "de" | "es" | "eu" | "fr" | "hu" | "it" | "lt" | "nl" | "pl" | "pt_BR" | "ru" | "sv"
            | "tr" | "uk" | "vi" => value.replace('.', ","),
            _ => value.into(),
        }
    }
}

// GNU MO revision 0, sorted original strings and parallel translations.
fn decode(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    let word = |i: usize| Some(u32::from_le_bytes(bytes.get(i..i + 4)?.try_into().ok()?) as usize);
    if word(0)? != 0x950412de || word(4)? != 0 {
        return None;
    }
    let count = word(8)?;
    let ids = word(12)?;
    let values = word(16)?;
    if count > bytes.len() / 16 || count == 0 {
        return None;
    }
    let entry = |table: usize, i: usize| {
        let p = table + 8 * i;
        let start = word(p + 4)?;
        std::str::from_utf8(bytes.get(start..start + word(p)?)?).ok()
    };
    let mut items = Vec::with_capacity(count);
    for i in 1..count {
        let id = entry(ids, i)?.split('\0').next()?;
        if items.last().is_some_and(|(prev, _): &(String, String)| prev.as_str() >= id) {
            return None;
        }
        items.push((id.to_owned(), entry(values, i)?.to_owned()));
    }
    Some(items)
}

#[test]
fn czech_zero_and_context() {
    // Release cs/OrcaSlicer.mo and oracle/i18n/catalog.cpp, n=0.
    let id = "%1$d model object needed no repair.";
    let lang=Language{code:"cs".into(),messages:vec![
        (id.into(),"%1$d modelový objekt nevyžadoval opravu.\0%1$d modelové objekty nevyžadovaly opravu.\0%1$d modelových objektů nevyžadovalo opravu.".into()),
        ("Settings Mode\x04Simple".into(),"Jednoduchý".into())
    ]};
    assert_eq!(lang.plural(id, "plural", 0), "%1$d modelových objektů nevyžadovalo opravu.");
    assert_eq!(lang.context("Settings Mode", "Simple"), "Jednoduchý");
    assert_eq!(lang.tr("Simple"), "Simple");
}
