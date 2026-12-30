//! External scene resources (Format/ResourcePathUtils.hpp).
use super::*;
use std::path::{Component, PathBuf};

pub(super) fn read_file(root: &Path, file: &Path, budget: &mut usize) -> Result<Vec<u8>> {
    if !file.starts_with(root) || !file.is_file() {
        return Err(bad());
    }
    let mut out = vec![];
    // FBX can continue after an unreadable optional image. Charge partial
    // reads and exhaust the allowance on overflow before returning the error.
    let read = std::fs::File::open(file)?.take(*budget as u64 + 1).read_to_end(&mut out);
    let oversized = out.len() > *budget;
    *budget = budget.saturating_sub(out.len());
    read?;
    if oversized {
        return Err(bad());
    }
    Ok(out)
}

fn child(dir: &Path, name: &std::ffi::OsStr) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    let mut found = None;
    for entry in dir.read_dir().ok()? {
        let entry = entry.ok()?;
        if entry.file_name().eq_ignore_ascii_case(name) {
            if found.is_some() {
                return None;
            }
            found = Some(entry.path());
        }
    }
    found
}

// Only consider absolute prefixes spelling the scene directory. If a
// component differs in case, it must resolve uniquely to that same directory.
fn local_path<'a>(root: &Path, requested: &'a Path) -> Option<&'a Path> {
    if !requested.is_absolute() {
        return Some(requested);
    }
    let mut parts = requested.components();
    let mut parent = PathBuf::new();
    for expected in root.iter() {
        let name = parts.next()?.as_os_str();
        if name != expected
            && (!name.eq_ignore_ascii_case(expected)
                || child(&parent, name)?.canonicalize().ok()? != parent.join(expected))
        {
            return None;
        }
        parent.push(expected);
    }
    Some(parts.as_path())
}

// Resolve each component inside the scene directory. An exact match wins
// even when there are multiple differently cased spellings.
fn resolve(root: &Path, requested: &Path) -> Option<PathBuf> {
    let mut current = root.to_owned();
    for component in requested.components() {
        let name = match component {
            Component::CurDir => continue,
            Component::Normal(name) => name,
            Component::ParentDir if current != root => {
                current.pop();
                continue;
            }
            _ => return None,
        };
        current = child(&current, name)?.canonicalize().ok()?;
        if !current.starts_with(root) {
            return None;
        }
    }
    Some(current)
}

// OBJ.cpp resolves map_Kd components directly. Only Assimp imports
// decode percent escapes and retry an unresolved basename.
pub(super) fn obj_texture(root: &Path, name: &str) -> Option<PathBuf> {
    let requested = name.replace('\\', "/");
    let local = local_path(root, Path::new(&requested))?;
    resolve(root, local).filter(|p| p.is_file())
}

pub(super) fn texture(path: &Path, uri: &str, budget: &mut usize) -> Result<Vec<u8>> {
    let raw = if uri.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("file://")) {
        let rest = &uri[7..];
        if rest.get(..10).is_some_and(|p| p.eq_ignore_ascii_case("localhost/")) {
            &rest[9..]
        } else if rest.starts_with('/') {
            rest
        } else {
            return Err(bad());
        }
    } else {
        uri
    };
    let decoded = percent_encoding::percent_decode_str(raw).decode_utf8().map_err(|_| bad())?.replace('\\', "/");
    let root = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).canonicalize()?;
    let requested = Path::new(&decoded);
    let file = local_path(&root, requested)
        .and_then(|local| resolve(&root, local))
        .or_else(|| resolve(&root, Path::new(requested.file_name()?)))
        .ok_or_else(bad)?;
    read_file(&root, &file, budget)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_fallback_is_local_and_charges_the_read_budget() {
        let scene = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/external.gltf");
        let mut budget = 80;
        for uri in ["../../Cargo.toml", "%2e%2e/%2e%2e/Cargo.toml", "file://remote/indices.bin"] {
            assert!(texture(&scene, uri, &mut budget).is_err());
            assert_eq!(budget, 80);
        }
        assert_eq!(texture(&scene, "old/Mesh%20Data.bin", &mut budget).unwrap().len(), 80);
        assert_eq!(budget, 0);
        assert!(texture(&scene, "indices.bin", &mut budget).is_err());
        budget = 79;
        assert!(texture(&scene, "old/Mesh%20Data.bin", &mut budget).is_err());
        assert_eq!(budget, 0);
    }

    #[cfg(unix)]
    #[test]
    fn texture_symlinks_cannot_leave_the_scene() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("orca-scene-paths-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let scene = dir.join("scene.gltf");
        let link = dir.join("outside");
        std::os::unix::fs::symlink(env!("CARGO_MANIFEST_DIR"), &link)?;
        let mut budget = 1 << 20;
        let result = texture(&scene, "OUTSIDE/Cargo.toml", &mut budget);
        std::fs::remove_file(link)?;
        std::fs::remove_dir(dir)?;
        assert!(result.is_err());
        assert_eq!(budget, 1 << 20);
        Ok(())
    }
}
