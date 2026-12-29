//! Print modes of machines with several carriages (IMEXHelpers.cpp). A mode lists its tool
//! heads as "0:P,1:M": the head's number and the letter of its role.
use crate::{DynamicConfig, Value, defs::PRINT_CONFIG, enums::ConfigEnum};
mod zones;
use std::collections::BTreeMap;
pub use zones::*;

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
    pub fn read(suffix: &str) -> Self {
        Self::ALL.into_iter().find(|r| suffix.chars().eq([r.letter()])).unwrap_or(Self::Copy)
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub name: String,
    pub tools: String,
    pub gcode: String,
    pub index: usize,
    pub ragged: bool,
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
    let table = ModeRows::new(c);
    (0..table.names.len()).map(|i| table.row(i)).collect()
}

pub fn find_mode(c: &DynamicConfig, name: &str) -> Option<Mode> {
    let table = ModeRows::new(c);
    table.names.iter().position(|v| v == name).map(|i| table.row(i))
}

struct ModeRows<'a> {
    names: &'a [String],
    tools: &'a [String],
    gcodes: &'a [String],
}
impl<'a> ModeRows<'a> {
    fn new(c: &'a DynamicConfig) -> Self {
        let [names, tools, gcodes] = KEYS.map(|key| c.strings(key).unwrap_or_default());
        Self { names, tools, gcodes }
    }
    fn row(&self, index: usize) -> Mode {
        Mode {
            name: self.names[index].clone(),
            tools: self.tools.get(index).cloned().unwrap_or_default(),
            gcode: self.gcodes.get(index).cloned().unwrap_or_default(),
            index,
            ragged: index >= self.tools.len() || index >= self.gcodes.len(),
        }
    }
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

fn registered<T>(c: &DynamicConfig, key: &str, read: impl Fn(&Value) -> Option<T>) -> T {
    c.get(key).and_then(|v| read(&v.value)).unwrap_or_else(|| {
        let default = PRINT_CONFIG.get(key).expect("registered IMEX key").default_option();
        read(&default.value).expect("registered IMEX option type")
    })
}

pub fn cfg_int(c: &DynamicConfig, key: &str) -> i32 {
    registered(c, key, |v| if let Value::Int(v) = *v { Some(v) } else { None })
}

pub fn cfg_float(c: &DynamicConfig, key: &str) -> f64 {
    registered(c, key, |v| if let Value::Float(v) = *v { Some(v) } else { None })
}

pub fn cfg_enum<E: ConfigEnum>(c: &DynamicConfig, key: &str) -> E {
    registered(c, key, |v| if let Value::Enum(v) = *v { E::from_i32(v) } else { None })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GantryGroup {
    pub gantry_index: i32,
    pub tools: Vec<(i32, Role)>,
    pub representative_phys: i32,
    pub representative_role: Role,
    pub aggregate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GantryGrouping {
    pub primary_phys: i32,
    pub primary_gantry: i32,
    pub span_on_primary: bool,
    pub groups: Vec<GantryGroup>,
}

pub fn group_by_gantry(tools: &str, tools_per_gantry: i32) -> GantryGrouping {
    let mut out = GantryGrouping { primary_phys: -1, primary_gantry: -1, span_on_primary: false, groups: vec![] };
    let Some(primary) = primary(tools) else { return out };
    let cols = tools_per_gantry.max(1);
    out.primary_phys = primary;
    out.primary_gantry = primary / cols;
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (head, role) in parse(tools) {
        let row = head / cols;
        out.span_on_primary |= row == out.primary_gantry && role == Role::Span;
        groups.entry(row).or_default().push((head, role));
    }
    for (gantry_index, tools) in groups {
        let &(representative_phys, representative_role) =
            tools.iter().min_by_key(|&&(head, _)| (head % cols != primary % cols, head)).unwrap();
        let aggregate = out.span_on_primary
            && gantry_index != out.primary_gantry
            && tools.len() >= 2
            && tools.iter().all(|&(_, role)| role == representative_role);
        out.groups.push(GantryGroup { gantry_index, tools, representative_phys, representative_role, aggregate });
    }
    out
}

pub fn first_filament_for_physical_head(map: &[i32], head: i32) -> Option<usize> {
    map.iter().position(|&h| h == head).or_else(|| (map.is_empty() && head == 0).then_some(0))
}

pub fn resolve_filament_for_head(overrides: &BTreeMap<i32, i32>, map: &[i32], head: i32) -> Option<usize> {
    overrides
        .get(&head)
        .and_then(|&slot| usize::try_from(slot).ok()?.checked_sub(1))
        .filter(|&slot| slot < map.len())
        .or_else(|| first_filament_for_physical_head(map, head))
}

pub fn imex_pem_tool_for(filament: usize, mode: &str, map: &[i32]) -> i32 {
    if mode.is_empty() || mode == PRIMARY { -1 } else { map.get(filament).copied().unwrap_or(-1) }
}
