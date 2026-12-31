//! Format/ZipperArchiveImport.cpp. Never extract member paths to disk.
use super::*;
/// The original has no limit. This one is the most that the XML reader takes, and stops archives that expand forever.
pub(crate) const LIMIT: u64 = u32::MAX as u64;
/// More vertices, faces or entries than any real file holds. The original counts none of them. A small file that names
/// its parts again and again stops here, after some gigabytes of memory.
pub(crate) const MANY: usize = 100_000_000;
/// The most XML nodes that a document may hold, about 2 GB of memory. Files with larger meshes are read by rows. The
/// original never holds the document, so it has no limit.
pub(crate) const NODES: u32 = 30_000_000;
pub(crate) fn safe(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains(['\\', ':', '\0'])
        && !name.split('/').any(|p| matches!(p, "." | ".."))
}
pub(crate) fn read_parts(path: &Path, mut include: impl FnMut(&str) -> bool) -> Result<BTreeMap<String, Vec<u8>>> {
    let f = std::fs::File::open(path)?;
    if f.metadata()?.len() > LIMIT {
        return Err(bad());
    }
    let mut z = zip::ZipArchive::new(io::BufReader::new(f))?;
    if z.len() > 16384 {
        return Err(bad());
    }
    let mut left = LIMIT;
    let mut parts = BTreeMap::new();
    for i in 0..z.len() {
        let entry = z.by_index(i)?;
        let name = entry.name()?.into_owned();
        if !safe(&name) {
            return Err(bad());
        }
        if entry.is_dir() || !include(&name) {
            continue;
        }
        let size = entry.size();
        left = left.checked_sub(size).ok_or_else(bad)?;
        let mut data = Vec::new();
        entry.take(size + 1).read_to_end(&mut data)?;
        if data.len() as u64 != size {
            return Err(bad());
        }
        let usual = NAMES.into_iter().find(|n| n.eq_ignore_ascii_case(&name));
        parts.insert(usual.map_or(name, String::from), data);
    }
    Ok(parts)
}
/// The original finds these however their letters are written.
const NAMES: [&str; 13] = [
    "_rels/.rels",
    prusa::MODEL,
    prusa::RELATIONSHIPS,
    prusa::SETTINGS,
    SETTINGS,
    CONFIG,
    RANGES,
    HEIGHTS,
    BRIM,
    extras::CUT,
    extras::CUSTOM,
    "Metadata/slice_info.config",
    "Metadata/filament_sequence.json",
];
/// The part that a relationship names, however its letters are written.
pub(crate) fn find<'a>(parts: &'a BTreeMap<String, Vec<u8>>, target: &str) -> Option<(&'a str, &'a [u8])> {
    let name = target.trim_start_matches('/');
    let found = parts.get_key_value(name).or_else(|| parts.iter().find(|p| p.0.eq_ignore_ascii_case(name)));
    found.map(|(name, data)| (name.as_str(), data.as_slice()))
}
#[derive(Default)]
pub struct ZipperArchive {
    pub config: String,
    pub profile: String,
    pub entries: BTreeMap<String, Vec<u8>>,
}
pub fn read_zipper_archive(path: &Path, includes: &[&str], excludes: &[&str]) -> Result<ZipperArchive> {
    let mut a = ZipperArchive::default();
    for (name, data) in read_parts(path, |name| {
        let n = name.to_ascii_lowercase();
        includes.iter().any(|s| n.contains(s)) && !excludes.iter().any(|s| n.contains(s))
    })? {
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "config.ini" => a.config = String::from_utf8(data).map_err(|_| bad())?,
            "prusaslicer.ini" => a.profile = String::from_utf8(data).map_err(|_| bad())?,
            _ => {
                a.entries.insert(name, data);
            }
        }
    }
    Ok(a)
}
pub fn extract_profile(
    a: &ZipperArchive,
    fallback: &mut DynamicConfig,
) -> Result<(DynamicConfig, SubstitutionContext)> {
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut profile = DynamicConfig::default();
    profile.load_ini(&a.profile, &mut ctx).map_err(|_| bad())?;
    if profile.is_empty() {
        for line in a.config.lines() {
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "layerHeight"
                && value.trim().parse::<f64>().is_ok()
            {
                for k in ["layer_height", "initial_layer_height"] {
                    // DynamicPrintConfig::set only updates an existing option.
                    if !fallback.has(k) {
                        return Err(bad());
                    }
                    option(fallback, k, value.trim(), &mut ctx)?
                }
            }
        }
        return Ok((std::mem::take(fallback), ctx));
    }
    *fallback = profile.clone();
    Ok((profile, ctx))
}

/// Backup packages reference separate, individually zipped objects under the
/// package's sibling directory. Never follow origin.txt to an arbitrary file.
pub(super) fn restore(path: &Path, parts: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    let Some(rels) = parts.get("3D/_rels/3dmodel.model.rels") else { return Ok(()) };
    let doc = xml(rels)?;
    let missing = children(doc.root_element(), "Relationship")
        .map(|r| attr(r, "Target").trim_start_matches('/'))
        .filter(|name| !parts.contains_key(*name))
        .map(str::to_owned)
        .collect::<std::collections::BTreeSet<_>>();
    let mut left = LIMIT - parts.values().map(|d| d.len() as u64).sum::<u64>();
    for name in missing {
        if !safe(&name) || !name.starts_with("3D/Objects/") || !name.ends_with(".model") {
            return Err(bad());
        }
        let dir = path.with_extension("");
        if dir.is_symlink() {
            return Err(bad());
        }
        let base = dir.canonicalize()?;
        let file = base.join(&name).canonicalize()?;
        if !file.starts_with(&base) || !file.is_file() {
            return Err(bad());
        }
        let data = read_parts(&file, |n| n == name)?.remove(&name).ok_or_else(bad)?;
        left = left.checked_sub(data.len() as u64).ok_or_else(bad)?;
        parts.insert(name, data);
    }
    Ok(())
}

/// Preserve member case so relative OBJ and glTF resources resolve on Linux.
/// As for project archives, validate every name and bound the expanded bytes.
pub fn model_archive_entries(path: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    read_parts(path, |_| true)
}
