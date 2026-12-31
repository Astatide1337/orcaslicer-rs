//! Presets made before the first sign-in, from `maybe_migrate_user_presets_on_login` of GUI_App.cpp.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Folder of the presets made without an account.
pub const DEFAULT: &str = "default";

fn has_presets(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            entry.file_type().is_ok_and(|kind| kind.is_dir()) && has_presets(&path)
                || path.is_file() && path.extension().is_some_and(|ext| ext == "json")
        })
    })
}

/// The profile folder whose presets the new account can take over.
pub fn source(users: &Path, account: &str) -> Option<PathBuf> {
    let default = users.join(DEFAULT);
    if has_presets(&default) {
        return Some(default);
    }
    let mut others: Vec<_> = fs::read_dir(users)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_name() != account && entry.file_name() != DEFAULT)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && has_presets(path))
        .collect();
    others.sort_unstable();
    others.into_iter().next()
}

/// Copies all but the `.info` files, whose ids belong to the old profile.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let path = entry?.path();
        let Some(name) = path.file_name() else { continue };
        if path.is_dir() {
            copy(&path, &to.join(name))?;
        } else if path.extension().is_none_or(|ext| ext != "info") {
            fs::copy(&path, to.join(name))?;
        }
    }
    Ok(())
}

#[test]
fn presets_move_without_their_old_ids() -> io::Result<()> {
    let users = tempfile::tempdir()?;
    let write = |path: &str| {
        let path = users.path().join(path);
        fs::create_dir_all(path.parent().expect("folder"))?;
        fs::write(path, "{}")
    };
    assert_eq!(source(users.path(), "new"), None);
    write("new/process/Own.json")?;
    write("default/process/Old.info")?;
    assert_eq!(source(users.path(), "new"), None);
    write("other/filament/base/Theirs.json")?;
    assert_eq!(source(users.path(), "new"), Some(users.path().join("other")));
    write("default/process/Old.json")?;
    let from = source(users.path(), "new").expect("default profile");
    assert_eq!(from, users.path().join(DEFAULT));
    copy(&from, &users.path().join("new"))?;
    assert!(users.path().join("new/process/Old.json").is_file());
    assert!(users.path().join("new/process/Own.json").is_file());
    assert!(!users.path().join("new/process/Old.info").exists());
    assert!(users.path().join("default/process/Old.json").is_file());
    Ok(())
}
