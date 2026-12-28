//! FilamentGroupUtils.cpp
use std::collections::{BTreeMap, BTreeSet};
pub type Set = BTreeSet<usize>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Color(pub [u8; 4]);
impl Color {
    pub fn parse(s: &str) -> Self {
        let mut rgba = [0, 0, 0, 255];
        if matches!(s.len(), 7 | 9) && s.starts_with('#') {
            for (x, pair) in rgba.iter_mut().zip(s.as_bytes()[1..].chunks_exact(2)) {
                *x = std::str::from_utf8(pair).ok().and_then(|s| u8::from_str_radix(s, 16).ok()).unwrap_or(0);
            }
        }
        Self(rgba)
    }
    pub fn hex(self, alpha: bool) -> String {
        let value = u32::from_be_bytes(self.0);
        if alpha { format!("#{value:08x}") } else { format!("#{:06x}", value >> 8) }
    }
}

/// The reference uses ECMAScript std::regex on bytes with the C locale.
/// The separator in ^Sup.(\w+)$ matches one byte except CR and LF.
pub fn filament_type(s: &str) -> &str {
    fn word(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_')
    }
    if s.starts_with("Sup")
        && !matches!(s.as_bytes().get(3), Some(b'\r' | b'\n'))
        && let Some(t) = s.get(4..)
        && word(t)
    {
        return t;
    }
    s.strip_suffix("-S").filter(|x| word(x)).unwrap_or(s)
}

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Filament {
    pub color: Color,
    pub material: String,
    pub support: bool,
}
pub struct Slot<'a> {
    pub color: &'a str,
    pub material: &'a str,
    pub tray: &'a str,
    pub id: &'a str,
    pub support: bool,
}
pub struct MachineFilament {
    pub filament: Filament,
    pub extruder: usize,
    pub extended: bool,
    pub id: String,
}
pub fn machine_filaments(slots: &[Vec<Slot<'_>>], ignore_external: bool) -> [Vec<MachineFilament>; 2] {
    std::array::from_fn(|extruder| {
        let mut out = Vec::new();
        for slot in slots.get(extruder).into_iter().flatten() {
            if slot.color.is_empty() || slot.material.is_empty() || slot.tray.is_empty() {
                continue;
            }
            let extended = slot.tray == "Ext";
            if extended && ignore_external {
                continue;
            }
            out.push(MachineFilament {
                filament: Filament {
                    color: Color::parse(slot.color),
                    material: filament_type(slot.material).into(),
                    support: slot.support,
                },
                extruder,
                extended,
                id: slot.id.into(),
            })
        }
        if out.iter().any(|x| !x.extended) {
            out.retain(|x| !x.extended)
        }
        out
    })
}
pub fn max_group_size(counts: &[BTreeMap<i32, i32>], ignore_external: bool) -> [i32; 2] {
    std::array::from_fn(|i| {
        let size = counts.get(i).into_iter().flatten().map(|(k, v)| k * v).sum();
        if size == 0 && !ignore_external { 1 } else { size }
    })
}
pub fn remove_intersection(a: &mut Set, b: &mut Set) -> bool {
    let len = a.len();
    a.retain(|x| !b.remove(x));
    len != a.len()
}
pub fn unprintable_limits(physical: &[Set], geometric: &[Set]) -> (bool, [Set; 2]) {
    let mut ok = true;
    let mut result = [Set::new(), Set::new()];
    for sets in [physical, geometric] {
        let mut a = sets.first().cloned().unwrap_or_default();
        let mut b = sets.get(1).cloned().unwrap_or_default();
        ok &= !remove_intersection(&mut a, &mut b);
        for (e, set) in [a, b].into_iter().enumerate() {
            for x in set {
                if result[1 - e].contains(&x) {
                    ok = false
                } else {
                    result[e].insert(x);
                }
            }
        }
    }
    (ok, result)
}
pub fn indices(sets: &[Set], used: &[usize]) -> Vec<Set> {
    sets.iter().map(|s| s.iter().filter_map(|x| used.iter().position(|f| f == x)).collect()).collect()
}
pub fn limit_indices(sets: &[Set], used: &[usize]) -> BTreeMap<usize, Vec<usize>> {
    let mut by_group = indices(sets, used);
    if let [a, b, ..] = &mut by_group[..] {
        remove_intersection(a, b);
    }
    let mut map = BTreeMap::<_, Vec<_>>::new();
    for (i, row) in by_group.into_iter().enumerate() {
        for x in row {
            map.entry(x).or_default().push(i)
        }
    }
    map
}
pub fn printable(groups: &[Set], limits: &BTreeMap<usize, usize>) -> bool {
    groups.iter().enumerate().all(|(g, row)| row.iter().all(|x| limits.get(x) != Some(&g)))
}
pub fn update_used(old: &[i32], new: &[i32], used: &[usize]) -> Vec<i32> {
    let mut values = old.to_vec();
    for &i in used {
        if let (Some(x), Some(y)) = (values.get_mut(i), new.get(i)) {
            *x = *y
        }
    }
    values
}
/// (extruder, nozzle group) pairs.
pub fn nozzle_list(nozzles: &[(usize, usize)]) -> BTreeMap<usize, Vec<usize>> {
    let mut result = BTreeMap::<_, Vec<_>>::new();
    for &(ext, g) in nozzles {
        result.entry(ext).or_default().push(g)
    }
    for row in result.values_mut() {
        row.sort_unstable()
    }
    result
}

#[derive(Default)]
pub struct Estimates {
    pub extruder: i32,
    pub nozzle: i32,
    pub extruder_filament: (i32, i32),
}
impl Estimates {
    /// Supply the resolved nozzle for each filament on this layer.
    pub fn add_layer(&mut self, used: impl IntoIterator<Item = (usize, usize)>) {
        let mut groups = BTreeMap::<usize, Set>::new();
        for (e, n) in used {
            groups.entry(e).or_default().insert(n);
        }
        let changes = groups.len() as i32 - 1;
        self.extruder += changes;
        // The combined estimate overwrites its first component each layer.
        self.extruder_filament.0 = changes;
        for ns in groups.values() {
            self.nozzle += ns.len() as i32 - 1;
            self.extruder_filament.1 += ns.len() as i32;
        }
        self.extruder_filament.1 = (self.extruder_filament.1 - changes).max(0);
    }
}
