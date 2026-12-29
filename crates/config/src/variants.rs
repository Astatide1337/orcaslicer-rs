//! Values that exist once per nozzle variant (`PrintConfig.cpp`).

use crate::dynamic::DynamicConfig;
use crate::error::ConfigError;
use crate::{
    ConfigOption, FloatOrPercent,
    enums::{ConfigEnum, ExtruderType as Drive, NozzleVolumeType as Volume},
    keys::*,
    option::{NIL_BOOL, NIL_INT, Value},
    rules::{at, split_variants},
    static_config::{PrintConfig, StaticConfig},
};
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, ConfigError>;

/// `find_variant_index`: the entry with this variant and id, else the first
/// entry of the id. `id` is 1-based; `None` matches every id.
pub fn find_variant_index(variant: &str, id: Option<i32>, variants: &[String], ids: &[i32]) -> Option<usize> {
    let count = if variants.is_empty() { ids.len() } else { variants.len() };
    if count == 0 {
        return Some(0);
    }
    let same_id = |i: usize| id.is_none_or(|id| ids.is_empty() || ids.get(i) == Some(&id));
    variants
        .iter()
        .enumerate()
        .position(|(i, v)| v == variant && same_id(i))
        .or_else(|| (0..count).find(|i| same_id(*i)))
}

/// `map_variant_indices`: [`find_variant_index`] for every variant of a list.
pub fn map_variant_indices(
    variants: &[String],
    ids: &[i32],
    from_variants: &[String],
    from_ids: &[i32],
) -> Vec<Option<usize>> {
    let count = if variants.is_empty() { ids.len() } else { variants.len() };
    (0..count)
        .map(|i| {
            if !ids.is_empty() && i >= ids.len() {
                return None;
            }
            let id = ids.get(i).copied().filter(|id| *id >= 0);
            find_variant_index(variants.get(i).map_or("", String::as_str), id, from_variants, from_ids)
        })
        .collect()
}

/// `has_multi_nozzle_extruder`: some extruder carries more than one nozzle.
pub fn has_multi_nozzle_extruder(max_nozzle_counts: &[i32]) -> bool {
    max_nozzle_counts.iter().any(|c| *c > 1 && *c != NIL_INT)
}

/// `normalize_filament_values_to_variants`: spreads values stored once per
/// filament, or once for all, over the variants of each filament.
pub fn normalize_filament_values(config: &mut DynamicConfig) -> Result<()> {
    let Some(Value::Ints(self_index)) = config.get("filament_self_index").map(|o| o.value.clone()) else {
        return Ok(());
    };
    let Some(filament_count) = self_index.iter().max().and_then(|m| usize::try_from(*m).ok()).filter(|m| *m > 0) else {
        return Ok(());
    };
    if filament_count >= self_index.len() {
        return Ok(());
    }
    let variants = match config.get("filament_extruder_variant").map(|o| &o.value) {
        Some(Value::Strings(v)) if v.len() == self_index.len() => v.clone(),
        _ => vec![],
    };
    let ids: Vec<i32> = (1..=filament_count as i32).collect();
    let per_filament = map_variant_indices(&variants, &self_index, &[], &ids);
    let single = map_variant_indices(&variants, &self_index, &[], &[]);
    for key in FILAMENT_OPTIONS_WITH_VARIANT {
        let Some(option) = config.get_mut(key) else { continue };
        let index = match option.len() {
            Some(n) if n == filament_count => &per_filament,
            Some(1) => &single,
            _ => continue,
        };
        let source = option.clone();
        for (variant, from) in index.iter().enumerate() {
            // Without a match upstream passes -1, which reads the first value.
            option.set_at(&source, variant, from.unwrap_or(usize::MAX))?;
        }
    }
    Ok(())
}

/// Keys that share a variant table. The paired keys store normal/silent values
/// consecutively for each variant. IDs in the table are one-based.
#[derive(Clone, Copy)]
pub struct Columns<'a> {
    pub id: &'a str,
    pub variant: &'a str,
    pub keys: &'a [&'a str],
    pub pairs: &'a [&'a str],
}
pub const PROCESS: Columns = Columns {
    id: "print_extruder_id",
    variant: "print_extruder_variant",
    keys: PRINT_OPTIONS_WITH_VARIANT,
    pairs: &[],
};
pub const MACHINE: Columns = Columns {
    id: "printer_extruder_id",
    variant: "printer_extruder_variant",
    keys: PRINTER_OPTIONS_WITH_VARIANT_1,
    pairs: PRINTER_OPTIONS_WITH_VARIANT_2,
};
pub const FILAMENT: Columns = Columns {
    id: "filament_self_index",
    variant: "filament_extruder_variant",
    keys: FILAMENT_OPTIONS_WITH_VARIANT,
    pairs: &[],
};
#[derive(Clone, Copy)]
pub struct FilamentVariantUse {
    pub extruder_id: usize,
    pub drive: Drive,
    pub volume: Volume,
}
pub fn get_extruder_variant_string(d: Drive, v: Volume) -> String {
    if v == Volume::Hybrid {
        return String::new();
    }
    format!("{} {}", Drive::MAP.name(d as i32).unwrap_or_default(), Volume::MAP.name(v as i32).unwrap_or_default())
}
pub fn get_config_index_base(v: Volume, d: Drive, id: i32, names: &[String], ids: &[i32]) -> usize {
    find_variant_index(&get_extruder_variant_string(d, v), (id >= 0).then_some(id), names, ids).unwrap_or(0)
}
pub fn get_extruder_nozzle_stats(stats: &[String]) -> Vec<BTreeMap<Volume, i32>> {
    stats
        .iter()
        .map(|s| {
            s.split('|')
                .filter_map(|token| {
                    let mut a = token.split('#');
                    Some((Volume::from_i32(Volume::MAP.value(a.next()?)?)?, crate::cxx::atoi(a.next()?)))
                })
                .collect()
        })
        .collect()
}
fn missing(k: &str) -> ConfigError {
    ConfigError::BadValue(k.into())
}
impl DynamicConfig {
    pub fn get_filament_vendor(&self) -> &str {
        self.strings("filament_vendor").and_then(|v| v.first()).map_or("", String::as_str)
    }
    pub fn first_filament_type(&self) -> &str {
        self.strings("filament_type").and_then(|v| v.first()).map_or("", String::as_str)
    }
    pub fn get_extruder_nozzle_volume_count(&self, n: usize) -> (usize, Vec<Vec<Volume>>) {
        let Some(stats) = self.strings("extruder_nozzle_stats").filter(|s| s.len() == n) else {
            return (n, vec![vec![]; n]);
        };
        let m = get_extruder_nozzle_stats(stats);
        (m.iter().map(BTreeMap::len).sum(), m.into_iter().map(|m| m.into_keys().collect()).collect())
    }
    fn generated_columns(&self) -> impl Iterator<Item = (i32, &str)> {
        self.strings("extruder_variant_list").unwrap_or_default().iter().enumerate().flat_map(|(i, s)| {
            split_variants(s).into_iter().map(str::trim_ascii).filter(|s| !s.is_empty()).map(move |s| (i as i32 + 1, s))
        })
    }
    pub fn get_index_for_extruder(&self, id: i32, c: Columns, d: Drive, v: Volume, stride: usize) -> Option<usize> {
        let names = self.strings(c.variant)?;
        let ids = self.ints(c.id);
        let name = get_extruder_variant_string(d, if v == Volume::Hybrid { Volume::Standard } else { v });
        names
            .iter()
            .enumerate()
            .position(|(i, s)| {
                *s == name
                    && ids.is_none_or(|ids| {
                        if ids.len() >= names.len() {
                            ids[i] == id
                        } else {
                            self.generated_columns().nth(i).map_or(0, |x| x.0) == id
                        }
                    })
            })
            .map(|i| i * stride)
    }
    pub fn ensure_filament_variant_columns(&mut self, n: usize) {
        if self.ints(FILAMENT.id).is_some_and(|v| v.len() == n && v.iter().copied().eq(1..=n as i32))
            && let Some(Value::Strings(v)) = self.get_or_create(FILAMENT.variant).map(|o| &mut o.value)
        {
            v.resize(n.max(v.len()), "Direct Drive Standard".into())
        }
    }
    pub fn set_filament_dev_options(&mut self, configs: &[&Self], preserve: &[&str]) -> Result<()> {
        let key = "filament_dev_value_count";
        let mut counts = self.strings(key).unwrap_or_default().to_vec();
        for &k in FILAMENT_DEV_OPTIONS {
            if preserve.contains(&k) || !configs.iter().any(|f| f.has(k)) {
                continue;
            }
            let default = self.def().get(k).ok_or_else(|| missing(k))?.default_option();
            let dst = self.get_or_create(k).ok_or_else(|| missing(k))?;
            dst.clear();
            let prefix = format!("{k}:");
            counts.retain(|s| !s.starts_with(&prefix));
            let mut sizes = vec![];
            for f in configs {
                let src = f.get(k).filter(|o| !o.is_empty()).unwrap_or(&default);
                dst.append(src)?;
                sizes.push(src.len().unwrap_or_default().to_string())
            }
            if configs.len() > 1 && dst.len().unwrap_or_default() > configs.len() {
                counts.push(prefix + &sizes.join(","))
            }
        }
        if counts.is_empty() {
            self.remove(key);
        } else {
            self.insert(key, Value::Strings(counts))
        }
        Ok(())
    }
    pub fn resize_mixed_filament_metadata(&mut self, old: usize, new: usize) {
        for k in [
            "filament_is_mixed",
            "filament_mixed_components",
            "filament_mixed_sublayer_ratios",
            "filament_mixed_gradient",
            "filament_mixed_gradient_range",
            "filament_mixed_gradient_curve",
            "filament_mixed_gradient_per_part",
        ] {
            match self.get_or_create(k).map(|o| &mut o.value) {
                Some(Value::Bools(v)) => {
                    v.truncate(old);
                    v.resize(new, 0)
                }
                Some(Value::Strings(v)) => {
                    v.truncate(old);
                    v.resize(new, String::new())
                }
                _ => (),
            }
        }
    }
    pub fn update_values_from_single_to_multi(&mut self, new: &Self, c: Columns) -> Result<()> {
        let n = new.strings(c.variant).ok_or_else(|| missing(c.variant))?.len();
        for &k in c.keys {
            let Some(src) = new.get(k) else { continue };
            let Some(dst) = self.get_or_create(k) else { continue };
            match src.value {
                Value::Ints(_) | Value::Strings(_) => dst.set(src)?,
                Value::Floats(_) | Value::FloatsOrPercents(_) | Value::Bools(_) => {
                    dst.resize(n, None)?;
                    for i in 0..n.min(src.len().unwrap_or_default()) {
                        if numeric(src, i) < numeric(dst, i) {
                            dst.set_at(src, i, i)?
                        }
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
    pub fn update_values_from_multi_to_multi(&mut self, new: &Self, c: Columns, selected: &[String]) -> Result<()> {
        let old = self.strings(c.variant).ok_or_else(|| missing(c.variant))?.to_vec();
        let names = new.strings(c.variant).ok_or_else(|| missing(c.variant))?;
        let ids = new.ints(c.id).ok_or_else(|| missing(c.id))?;
        for &k in c.keys {
            let Some(src) = new.get(k) else { continue };
            if !matches!(
                src.value,
                Value::Ints(_) | Value::Strings(_) | Value::Floats(_) | Value::FloatsOrPercents(_) | Value::Bools(_)
            ) {
                continue;
            }
            let Some(dst) = self.get_or_create(k) else { continue };
            let orig = dst.clone();
            dst.set(src)?;
            for (i, name) in selected.iter().enumerate() {
                let Some(j) = names.iter().zip(ids).position(|(v, &id)| v == name && id == i as i32 + 1) else {
                    continue;
                };
                if j >= dst.len().unwrap_or_default() {
                    continue;
                }
                let all = !old.contains(name);
                for (p, v) in old.iter().take(orig.len().unwrap_or_default()).enumerate() {
                    if !all && v != name {
                        continue;
                    }
                    let replace = match (&orig.value, &dst.value) {
                        (Value::Bools(b), _) => b[p] != 0,
                        (Value::FloatsOrPercents(a), Value::FloatsOrPercents(b)) => {
                            a[p].value < b[j].value
                                || crate::option::is_approx(a[p].value, b[j].value) && !a[p].percent && b[j].percent
                        }
                        _ => numeric(&orig, p) < numeric(dst, j),
                    };
                    if replace {
                        dst.set_at(&orig, j, p)?
                    }
                }
            }
        }
        Ok(())
    }
    pub fn update_values_from_multi_to_multi_2(
        &mut self,
        old: &[String],
        names: &[String],
        new: &Self,
        keys: &[&str],
    ) -> Result<()> {
        if names.is_empty() {
            return Err(missing("destination variants"));
        }
        for &k in keys {
            let (Some(dst), Some(src)) = (self.get_mut(k), new.get(k)) else { continue };
            let orig = dst.clone();
            match &src.value {
                Value::Floats(_) | Value::FloatsOrPercents(_) | Value::Bools(_) => (),
                _ => continue,
            }
            dst.set(src)?;
            let n = names.len();
            match &mut dst.value {
                Value::Floats(v) => v.resize(n, f64::NAN),
                Value::FloatsOrPercents(v) => v.resize(n, FloatOrPercent::new(f64::NAN, false)),
                Value::Bools(v) => v.resize(n, crate::option::NIL_BOOL),
                _ => continue,
            }
            for (i, name) in names.iter().enumerate() {
                let mut found = false;
                for (j, v) in old.iter().take(orig.len().unwrap_or_default()).enumerate() {
                    if name != v || orig.is_nil_at(j) {
                        continue;
                    }
                    if !found {
                        match &mut dst.value {
                            Value::Floats(a) => a[i] = f64::MAX,
                            Value::FloatsOrPercents(a) => a[i] = FloatOrPercent::new(9999., true),
                            Value::Bools(_) => {
                                dst.set_at(&orig, i, j)?;
                                break;
                            }
                            _ => (),
                        }
                        found = true
                    }
                    if numeric(&orig, j) < numeric(dst, i) {
                        dst.set_at(&orig, i, j)?
                    }
                }
            }
        }
        Ok(())
    }
    fn nozzle(&self, i: usize) -> Option<(Drive, Volume)> {
        Some((
            Drive::from_i32(*at(self.enums("extruder_type")?, i)?)?,
            Volume::from_i32(*at(self.enums("nozzle_volume_type")?, i)?)?,
        ))
    }
    fn gather(&mut self, keys: &[&str], indices: &[i32], stride: usize) -> Result<()> {
        for &k in keys {
            let Some(o) = self.get_mut(k) else { continue };
            if o.is_empty()
                || !o.is_vector()
                || matches!(o.value, Value::Points(_) | Value::PointsGroups(_) | Value::IntsGroups(_))
            {
                continue;
            }
            let src = o.clone();
            o.clear();
            for &index in indices {
                for j in 0..stride {
                    o.set_at(&src, o.len().unwrap_or_default(), (index as usize).wrapping_mul(stride).wrapping_add(j))?
                }
            }
        }
        Ok(())
    }
    pub fn update_values_to_printer_extruders(
        &mut self,
        printer: &Self,
        c: Columns,
        volumes: &[Vec<Volume>],
        total: usize,
        single: Option<(usize, Volume)>,
    ) -> Result<Vec<i32>> {
        if printer.nozzle(0).is_none() {
            return Ok(vec![]);
        }
        let mut indices = vec![];
        if let Some((id, filament)) = single.filter(|(id, _)| *id > 0 && *id <= volumes.len()) {
            let (d, v) = printer.nozzle(id - 1).ok_or_else(|| missing("extruder_type"))?;
            indices.push(
                self.get_index_for_extruder(id as i32, c, d, if v == Volume::Hybrid { filament } else { v }, 1)
                    .map_or(-1, |j| j as i32),
            )
        } else {
            if c.id == PROCESS.id
                && self.ints(PROCESS.id).is_some_and(|v| v.len() == 1)
                && self.strings(PROCESS.variant).is_some_and(|v| v.len() == 1)
            {
                let (ids, names): (Vec<_>, Vec<_>) =
                    printer.generated_columns().map(|(id, s)| (id, s.to_string())).unzip();
                if ids.len() > 1 {
                    self.insert(PROCESS.id, Value::Ints(ids));
                    self.insert(PROCESS.variant, Value::Strings(names))
                }
            }
            for (i, types) in volumes.iter().enumerate() {
                let (d, v) = printer.nozzle(i).ok_or_else(|| missing("extruder_type"))?;
                let slots = if total > volumes.len() || v == Volume::Hybrid {
                    types.as_slice()
                } else {
                    std::slice::from_ref(&v)
                };
                for &t in slots {
                    indices.push(self.get_index_for_extruder(i as i32 + 1, c, d, t, 1).unwrap_or_default() as i32)
                }
            }
        }
        self.gather(c.keys, &indices, 1)?;
        self.gather(c.pairs, &indices, 2)?;
        Ok(indices)
    }
    pub fn update_values_to_printer_extruders_for_multiple_filaments(
        &mut self,
        p: &Self,
        c: Columns,
        count: usize,
        total: usize,
    ) -> Result<()> {
        self.filament_slots(p, c, count, total, None).map(|_| ())
    }
    pub fn update_filament_config_values_for_multiple_extruders(
        &mut self,
        p: &Self,
        c: Columns,
        count: usize,
        total: usize,
        uses: &BTreeMap<usize, Vec<FilamentVariantUse>>,
    ) -> Result<Vec<i32>> {
        self.filament_slots(p, c, count, total, Some(uses))
    }
    fn filament_slots(
        &mut self,
        p: &Self,
        c: Columns,
        count: usize,
        total: usize,
        uses: Option<&BTreeMap<usize, Vec<FilamentVariantUse>>>,
    ) -> Result<Vec<i32>> {
        let Some(map) = p.ints("filament_map") else { return Ok(vec![]) };
        if p.nozzle(0).is_none() {
            return Ok(vec![]);
        }
        let ids = self.ints(c.id).unwrap_or_default();
        let n = if uses.is_none() {
            let max_id = ids.iter().copied().filter(|&id| id != NIL_INT).max().unwrap_or_default();
            map.len().max(max_id.max(0) as usize)
        } else {
            map.len()
        };
        let volumes = p.ints("filament_volume_map").filter(|v| v.len() == n);
        let mut indices = vec![];
        let mut machine = vec![];
        for i in 0..n {
            let id = map.get(i).copied().unwrap_or(1);
            let (drive, mut volume) = p.nozzle(id.wrapping_sub(1) as usize).ok_or_else(|| missing("extruder_type"))?;
            if (total > count || volume == Volume::Hybrid)
                && let Some(v) = volumes.and_then(|v| Volume::from_i32(v[i]))
            {
                volume = v
            }
            let default = [FilamentVariantUse { extruder_id: id.wrapping_sub(1) as usize, drive, volume }];
            for u in uses.and_then(|m| m.get(&i)).filter(|v| !v.is_empty()).map_or(default.as_slice(), Vec::as_slice) {
                let fid = i as i32 + 1;
                indices.push(
                    self.get_index_for_extruder(fid, c, u.drive, u.volume, 1)
                        .or_else(|| ids.iter().position(|v| *v == fid))
                        .unwrap_or_default() as i32,
                );
                machine.push(
                    p.get_index_for_extruder((u.extruder_id as i32).wrapping_add(1), PROCESS, u.drive, u.volume, 1)
                        .unwrap_or_default() as i32,
                )
            }
        }
        if uses.is_none() {
            for &k in c.keys {
                if k != c.id && self.get(k).is_some_and(|o| o.is_empty()) {
                    self.resize_option(k, n)?
                }
            }
        }
        self.gather(c.keys, &indices, 1)?;
        Ok(machine)
    }
}
fn numeric(o: &ConfigOption, i: usize) -> f64 {
    match &o.value {
        Value::Floats(v) => v[i],
        Value::FloatsOrPercents(v) => v[i].value,
        _ => f64::NAN,
    }
}
fn mapping(to: &DynamicConfig, from: &DynamicConfig, c: Columns) -> Vec<i32> {
    let names = to.strings(c.variant).unwrap_or_default();
    let ids = to.ints(c.id).unwrap_or_default();
    let old = from.strings(c.variant).unwrap_or_default();
    let prev = from.ints(c.id).unwrap_or_default();
    if names.is_empty() {
        return vec![];
    }
    if !old.is_empty()
        && ((!ids.is_empty() && ids.len() != names.len()) || (!prev.is_empty() && prev.len() != old.len()))
    {
        return vec![-1; names.len()];
    }
    let prev = if old.is_empty() { &ids[..ids.len().min(1)] } else { prev };
    map_variant_indices(names, ids, old, prev).into_iter().map(|i| i.map_or(-1, |i| i as i32)).collect()
}
fn normalize_pairs(o: &mut ConfigOption, n: usize) -> Result<()> {
    let Value::Floats(v) = &mut o.value else { return Err(missing("expected paired floats")) };
    let first = v.first().copied().unwrap_or_default();
    let pair = [first, v.get(1).copied().unwrap_or(first)];
    v.truncate(n);
    while v.len() < n {
        v.push(pair[v.len() % 2])
    }
    Ok(())
}
pub fn is_filament_extruder_override_key(k: &str) -> bool {
    FILAMENT_EXTRUDER_OVERRIDE_KEYS.contains(&k)
        || matches!(
            k,
            "filament_retract_length_nc"
                | "filament_ironing_flow"
                | "filament_ironing_spacing"
                | "filament_ironing_inset"
                | "filament_ironing_speed"
        )
}
impl DynamicConfig {
    pub fn update_non_diff_values_to_base_config(
        &mut self,
        new: &Self,
        keys: &[&str],
        different: &[&str],
        c: Columns,
    ) -> Result<()> {
        let indices = mapping(new, self, c);
        let longer = self.strings(c.variant).unwrap_or_default().len() > indices.len();
        for &k in keys {
            let (Some(a), Some(b)) = (self.get_mut(k), new.get(k)) else { continue };
            if a.equals(b)? {
                continue;
            }
            if !different.contains(&k) {
                a.set(b)?;
                continue;
            }
            if longer || !b.is_vector() || (!c.keys.contains(&k) && !c.pairs.contains(&k)) {
                continue;
            }
            if k == c.id || k == c.variant {
                a.set(b)?;
                continue;
            }
            let mut rhs = b.clone();
            let n = indices.len();
            if c.pairs.contains(&k) {
                normalize_pairs(a, n * 2)?;
                normalize_pairs(&mut rhs, n * 2)?;
                a.set_with_restore(&rhs, &indices, 2)?
            } else {
                a.resize(n, Some(b))?;
                rhs.resize(n, Some(b))?;
                a.set_with_restore(&rhs, &indices, 1)?
            }
        }
        Ok(())
    }
    pub fn update_diff_values_to_child_config(&mut self, new: &Self, c: Columns) -> Result<()> {
        let mut indices = mapping(self, new, c);
        if indices.is_empty() {
            indices.push(0)
        }
        for (k, b) in new.iter() {
            if k == c.id || k == c.variant {
                continue;
            }
            let Some(a) = self.get_mut(k) else { continue };
            if a.equals(b)? {
                continue;
            }
            let stride = if c.pairs.contains(&k) { 2 } else { 1 };
            if (stride == 2 || c.keys.contains(&k)) && a.len() == Some(indices.len() * stride) {
                a.set_only_diff(b, &indices, stride, is_filament_extruder_override_key(k))?
            } else {
                a.set(b)?
            }
        }
        Ok(())
    }
}
pub fn set_variant_override(a: &mut ConfigOption, b: &ConfigOption, indices: &[i32], stride: usize) -> Result<()> {
    if b.len() == Some(1) && !b.is_nil_at(0) {
        a.set_to_index(b, &vec![0; indices.len()], stride)
    } else {
        a.set_to_index(b, indices, stride)
    }
}
pub fn update_static_print_config_from_dynamic(
    config: &mut impl StaticConfig,
    new: &DynamicConfig,
    indices: &[i32],
    keys: &[&str],
    stride: usize,
) -> Result<()> {
    if indices.is_empty() {
        return config.apply(new);
    }
    for (k, b) in new.iter() {
        let Some(mut a) = config.option(k) else { continue };
        if a.equals(b)? {
            continue;
        }
        if b.is_vector() && keys.contains(&k) {
            set_variant_override(&mut a, b, indices, stride)?;
            config.set(k, &a)?;
        } else {
            config.set(k, b)?;
        }
    }
    Ok(())
}
pub fn compute_filament_override_value(
    k: &str,
    old: &ConfigOption,
    new: &ConfigOption,
    filament: &ConfigOption,
    full: &DynamicConfig,
    indices: &[i32],
) -> Result<Option<ConfigOption>> {
    let mut value = new.clone();
    let mut overlay = filament.clone();
    if full.int("enable_long_retraction_when_cut") != Some(2) {
        match k {
            "long_retractions_when_cut" => {
                for i in 0..overlay.len().unwrap_or_default() {
                    overlay.set_at_to_nil(i)
                }
            }
            // Upstream fills the bool temporary, leaving the distance temporary empty.
            "retraction_distances_when_cut" => overlay.clear(),
            _ => (),
        }
    }
    value.apply_override(&overlay, indices)?;
    Ok((!old.equals(&value)?).then_some(value))
}

pub fn effective_physical_extruder_map(explicit: Option<&[i32]>, nozzles: i32) -> Vec<i32> {
    if let Some(map) = explicit.filter(|m| nozzles > 0 && m.len() == nozzles as usize) {
        return map.to_vec();
    }
    (0..nozzles.max(1)).collect()
}

impl PrintConfig {
    pub fn get_extruder_index(&self, filament: usize) -> usize {
        self.filament_map.get(filament).map_or(0, |v| v.wrapping_sub(1) as usize)
    }
    pub fn nozzle_diameter_for_filament(&self, filament: i32, bambu: bool) -> Option<f64> {
        let mut id = filament;
        if bambu
            && self.nozzle_diameter.len() > 1
            && filament >= 1
            && let Some(&mapped) = self.filament_map.get(filament as usize - 1)
        {
            id = mapped
        }
        at(&self.nozzle_diameter, id.wrapping_sub(1) as usize).copied()
    }
}
pub fn get_nozzle_volume_type_string(v: Volume) -> &'static str {
    Volume::MAP.name(v as i32).unwrap_or_default()
}
pub fn convert_to_nvt_type(name: &str) -> Volume {
    for drive in ["Direct Drive", "Bowden"] {
        if name.contains(drive) {
            let v = name.replacen(drive, "", 1);
            if let Some(t) = Volume::MAP.value(v.trim_matches([' ', '\t', '\n', '\r'])).and_then(Volume::from_i32) {
                return t;
            }
        }
    }
    Volume::Hybrid
}
impl DynamicConfig {
    pub fn get_extruder_supported_nozzle_volume_types(&self, i: usize) -> std::collections::BTreeSet<Volume> {
        let Some(list) = self.strings("extruder_variant_list").and_then(|v| v.get(i)) else {
            return Default::default();
        };
        let Some(d) = self.enums("extruder_type").and_then(|v| v.get(i)).and_then(|v| Drive::from_i32(*v)) else {
            return Default::default();
        };
        Volume::MAP
            .entries
            .iter()
            .filter_map(|&(_, v)| Volume::from_i32(v))
            .filter(|&v| v != Volume::Hybrid && list.contains(&get_extruder_variant_string(d, v)))
            .collect()
    }
}
fn save_counts<K>(counts: &[BTreeMap<K, i32>], name: impl Fn(&K) -> String) -> Vec<String> {
    counts.iter().map(|m| m.iter().map(|(k, v)| format!("{}#{v}", name(k))).collect::<Vec<_>>().join("|")).collect()
}
pub fn save_extruder_nozzle_stats_to_string(stats: &[BTreeMap<Volume, i32>]) -> Vec<String> {
    save_counts(stats, |&v| get_nozzle_volume_type_string(v).to_owned())
}
pub fn save_extruder_ams_count_to_string(counts: &[BTreeMap<i32, i32>]) -> Vec<String> {
    save_counts(counts, ToString::to_string)
}
pub fn get_extruder_ams_count(data: &[String]) -> Result<Vec<BTreeMap<i32, i32>>> {
    data.iter()
        .map(|s| {
            let mut counts = BTreeMap::new();
            for token in s.split('|').filter(|_| !s.is_empty()) {
                let mut fields = token.split('#');
                let mut next = || {
                    fields
                        .next()
                        .and_then(crate::cxx::integer)
                        .and_then(|n| i32::try_from(n).ok())
                        .ok_or_else(|| missing(token))
                };
                counts.entry(next()?).or_insert(next()?);
            }
            Ok(counts)
        })
        .collect()
}

/// Lowers the values of another configuration, or switches them on, where these say so.
fn restrict(new: &mut Value, old: &Value, to: usize, from: &[usize]) {
    fn each<T: Copy>(new: &mut [T], old: &[T], to: usize, from: &[usize], wins: impl Fn(T, T) -> bool) {
        let Some(new) = new.get_mut(to) else { return };
        for &value in from.iter().filter_map(|i| old.get(*i)) {
            if wins(value, *new) {
                *new = value;
            }
        }
    }
    let below = |a: FloatOrPercent, b: FloatOrPercent| {
        a.value < b.value || (a.value - b.value).abs() < 1e-4 && !a.percent && b.percent
    };
    match (new, old) {
        (Value::Floats(new), Value::Floats(old)) => each(new, old, to, from, |a, b| a < b),
        (Value::FloatsOrPercents(new), Value::FloatsOrPercents(old)) => each(new, old, to, from, below),
        (Value::Bools(new), Value::Bools(old)) => each(new, old, to, from, |a, _| a != 0),
        _ => {}
    }
}

impl DynamicConfig {
    /// `update_values_from_single_to_multi`: gives process settings for one nozzle the columns of `new`.
    pub fn widen_process(&mut self, new: &DynamicConfig) -> Result<bool> {
        let Some(count) = new.strings("print_extruder_variant").map(<[_]>::len) else { return Ok(false) };
        for key in PRINT_OPTIONS_WITH_VARIANT {
            let (Some(source), Some(own)) = (new.get(key), self.get_or_create(key)) else { continue };
            if matches!(source.value, Value::Strings(_) | Value::Ints(_)) {
                own.value.clone_from(&source.value);
                continue;
            }
            own.resize(count, None)?;
            match (&mut own.value, &source.value) {
                (Value::Floats(own), Value::Floats(new)) => {
                    own.iter_mut().zip(new).filter(|(a, b)| **a > **b).for_each(|(a, b)| *a = *b);
                }
                (Value::FloatsOrPercents(own), Value::FloatsOrPercents(new)) => {
                    own.iter_mut().zip(new).filter(|(a, b)| a.value > b.value).for_each(|(a, b)| *a = *b);
                }
                _ => {}
            }
        }
        Ok(true)
    }

    /// `update_values_from_multi_to_multi`: takes the process settings of `new`, but nothing faster than before.
    /// `nozzles` holds the variant of each nozzle.
    pub fn exchange_process(&mut self, new: &DynamicConfig, nozzles: &[String]) -> bool {
        let variants = |c: &DynamicConfig| c.strings("print_extruder_variant").map(<[_]>::to_vec);
        let (Some(old), Some(columns), Some(ids)) = (variants(self), variants(new), new.ints("print_extruder_id"))
        else {
            return false;
        };
        let pairs = nozzles.iter().enumerate().filter_map(|(i, variant)| {
            let to = (0..columns.len()).find(|&j| ids.get(j) == Some(&(i as i32 + 1)) && columns[j] == *variant)?;
            let mut from: Vec<_> = (0..old.len()).filter(|&j| old[j] == *variant).collect();
            if from.is_empty() {
                from = (0..old.len()).collect();
            }
            Some((to, from))
        });
        let pairs: Vec<_> = pairs.collect();
        for key in PRINT_OPTIONS_WITH_VARIANT {
            let (Some(source), Some(own)) = (new.get(key), self.get_or_create(key)) else { continue };
            let before = std::mem::replace(&mut own.value, source.value.clone());
            for (to, from) in &pairs {
                restrict(&mut own.value, &before, *to, from);
            }
        }
        true
    }

    /// `update_values_from_multi_to_multi_2`: moves the settings of an object to the columns of another printer.
    /// What the object does not say for a variant comes from `print`.
    pub fn exchange_object_columns(&mut self, from: &[String], to: &[String], print: &DynamicConfig) {
        if to.is_empty() {
            return;
        }
        let same: Vec<Vec<usize>> =
            to.iter().map(|variant| (0..from.len()).filter(|&i| from[i] == *variant).collect()).collect();
        fn columns<T: Copy>(
            own: &mut Vec<T>,
            print: &[T],
            nil: T,
            same: &[Vec<usize>],
            is_nil: impl Fn(T) -> bool,
            pick: impl Fn(T, T) -> T,
        ) {
            let mut out = print.to_vec();
            out.resize(same.len(), nil);
            for (value, from) in out.iter_mut().zip(same) {
                let given = from.iter().filter_map(|i| own.get(*i)).copied().filter(|v| !is_nil(*v));
                if let Some(given) = given.reduce(&pick) {
                    *value = given;
                }
            }
            *own = out;
        }
        for key in PRINT_OPTIONS_WITH_VARIANT {
            let (Some(own), Some(print)) = (self.get_mut(key), print.get(key)) else { continue };
            match (&mut own.value, &print.value) {
                (Value::Floats(own), Value::Floats(print)) => {
                    columns(own, print, f64::NAN, &same, f64::is_nan, |a, b| if b < a { b } else { a });
                }
                (Value::FloatsOrPercents(own), Value::FloatsOrPercents(print)) => {
                    let nil = FloatOrPercent { value: f64::NAN, percent: false };
                    let lower = |a: FloatOrPercent, b: FloatOrPercent| if b.value < a.value { b } else { a };
                    // The original starts its search for the lowest value with this one.
                    let most = FloatOrPercent { value: 9999., percent: true };
                    let own_values = own.iter_mut().filter(|v| v.value >= most.value);
                    own_values.for_each(|v| *v = most);
                    columns(own, print, nil, &same, |v| v.value.is_nan(), lower);
                }
                (Value::Bools(own), Value::Bools(print)) => {
                    columns(own, print, NIL_BOOL, &same, |v| v == NIL_BOOL, |a, _| a);
                }
                _ => {}
            }
        }
    }
}
