//! Print modes of machines with several carriages (IMEXHelpers.cpp). A mode lists its tool
//! heads as "0:P,1:M": the head's number and the letter of its role.
use crate::DynamicConfig;
use std::collections::BTreeMap;

pub const PRIMARY: &str = "primary";
pub const KEYS: [&str; 3] = ["imex_mode_names", "imex_mode_active_tools", "imex_mode_gcodes"];
const HEADS: i32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Primary,
    Copy,
    Mirror,
    Span,
}
impl Role {
    /// In the order in which a head changes its role.
    pub const ALL: [Self; 4] = [Self::Primary, Self::Copy, Self::Mirror, Self::Span];
    pub fn letter(self) -> char {
        ['P', 'C', 'M', 'S'][self as usize]
    }
    fn read(suffix: &str) -> Self {
        Self::ALL.into_iter().find(|r| suffix.chars().eq([r.letter()])).unwrap_or(Self::Copy)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub name: String,
    pub tools: String,
    pub gcode: String,
}
/// `std::stoi` accepts a numeric prefix.
pub fn number(token: &str) -> Option<i32> {
    let signs = usize::from(token.starts_with(['+', '-']));
    let end = signs + token[signs..].bytes().take_while(u8::is_ascii_digit).count();
    token[..end].parse().ok()
}
/// Each head with its role, or none where only the number is given.
fn tokens(tools: &str) -> impl Iterator<Item = (i32, Option<Role>)> {
    tools.split(',').filter_map(|token| {
        let token: String = token.chars().filter(|c| !matches!(c, ' ' | '\t'..='\r')).collect();
        let (head, role) = token.split_once(':').map_or((&*token, None), |(h, r)| (h, Some(Role::read(r))));
        Some((number(head)?, role))
    })
}
/// `parse_imex_active_tools`
pub fn parse(tools: &str) -> Vec<(i32, Role)> {
    tokens(tools).filter(|(h, _)| (0..HEADS).contains(h)).map(|(h, r)| (h, r.unwrap_or(Role::Copy))).collect()
}
/// `imex_primary_tool_for_mode`: older files give the primary head without a role.
pub fn primary(tools: &str) -> Option<i32> {
    let heads = || tokens(tools).filter(|(h, _)| *h >= 0);
    heads().find(|(_, r)| *r == Some(Role::Primary)).or_else(|| heads().find(|(_, r)| r.is_none())).map(|(h, _)| h)
}
/// `IMEXModesCtrl::roles_for_mode`
pub fn roles(tools: &str) -> BTreeMap<i32, Role> {
    let mut roles: BTreeMap<_, _> = parse(tools).into_iter().collect();
    if let Some(role) = primary(tools).and_then(|head| roles.get_mut(&head)) {
        *role = Role::Primary;
    }
    roles
}
pub fn format(roles: &BTreeMap<i32, Role>) -> String {
    roles.iter().map(|(h, r)| format!("{h}:{}", r.letter())).collect::<Vec<_>>().join(",")
}
/// `parse_imex_head_filament_map`: "1:3" feeds head 1 from the third filament.
pub fn filaments(text: &str) -> BTreeMap<i32, i32> {
    let text: String = text.chars().filter(|c| !matches!(c, ' ' | '\t'..='\r')).collect();
    let pairs = text.split(',').filter_map(|pair| {
        let (head, slot) = pair.split_once(':')?;
        Some((number(head)?, number(slot)?))
    });
    pairs.filter(|(head, slot)| (0..HEADS).contains(head) && (1..=HEADS).contains(slot)).collect()
}
/// `imex_mode_table`: one mode per name, with empty text where the other lists are shorter.
pub fn table(c: &DynamicConfig) -> Vec<Mode> {
    let [names, tools, gcodes] = KEYS.map(|key| c.strings(key).unwrap_or_default());
    let text = |list: &[String], i: usize| list.get(i).cloned().unwrap_or_default();
    (0..names.len()).map(|i| Mode { name: text(names, i), tools: text(tools, i), gcode: text(gcodes, i) }).collect()
}
/// `imex_plate_mode_choices`
pub fn choices(c: &DynamicConfig) -> Vec<String> {
    let mut out = vec![PRIMARY.to_owned()];
    for mode in table(c) {
        if !mode.name.is_empty() && !out.contains(&mode.name) {
            out.push(mode.name);
        }
    }
    out
}
