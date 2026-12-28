//! Values that exist once per nozzle variant (`PrintConfig.cpp`).

use crate::dynamic::DynamicConfig;
use crate::error::ConfigError;
use crate::keys::FILAMENT_OPTIONS_WITH_VARIANT;
use crate::option::{NIL_INT, Value};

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
pub fn normalize_filament_values(config: &mut DynamicConfig) -> Result<(), ConfigError> {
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
