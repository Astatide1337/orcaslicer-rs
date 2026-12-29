//! RemovableDriveManager.cpp: which mounted drives can be taken out, and unmounting them.
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Drive {
    pub name: String,
    pub path: PathBuf,
}

/// The file system behind a path.
#[cfg(unix)]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(path.metadata().ok()?.dev())
}
/// Mounted below `parent`, writable space left, and owned by this user.
#[cfg(unix)]
fn search(parent: &Path, out: &mut Vec<Drive>) {
    use std::os::unix::fs::MetadataExt;
    let Ok(entries) = parent.read_dir() else { return };
    let own = device(parent);
    for path in entries.flatten().map(|e| e.path()) {
        if path.file_name().is_none_or(|name| name.as_encoded_bytes().starts_with(b"."))
            || device(&path) == own
            || path.metadata().map(|m| m.uid()).ok() != Some(rustix::process::getuid().as_raw())
            || rustix::fs::statvfs(&path).map_or(0, |space| space.f_bavail) == 0
        {
            continue;
        }
        out.push(Drive { name: path.file_stem().unwrap_or_default().to_string_lossy().into(), path });
    }
}
/// The mounts that can be unplugged now.
#[cfg(unix)]
pub(crate) fn mounted() -> Vec<Drive> {
    let mut found = vec![];
    if cfg!(target_os = "macos") {
        search(Path::new("/Volumes"), &mut found);
    } else {
        search(Path::new("/media"), &mut found);
        if let Some(user) = std::env::var_os("USER").filter(|user| !user.is_empty()) {
            search(&Path::new("/media").join(&user), &mut found);
            search(&Path::new("/run/media").join(&user), &mut found);
        }
    }
    found.sort();
    found
}
/// The drive a file or folder lies on.
#[cfg(unix)]
pub(crate) fn holding(path: &Path, drives: &[Drive]) -> Option<Drive> {
    let folder = if path.is_dir() { path } else { path.parent()? };
    let id = device(folder)?;
    drives.iter().find(|drive| device(&drive.path) == Some(id)).cloned()
}
#[cfg(not(unix))]
pub(crate) fn mounted() -> Vec<Drive> {
    vec![]
}
#[cfg(not(unix))]
pub(crate) fn holding(_: &Path, _: &[Drive]) -> Option<Drive> {
    None
}

/// Waits for the system to unmount the drive.
pub(crate) fn eject(drive: &Drive) -> bool {
    let (program, arguments): (&str, &[&str]) =
        if cfg!(target_os = "macos") { ("diskutil", &["eject"]) } else { ("umount", &[]) };
    std::process::Command::new(program).args(arguments).arg(&drive.path).output().is_ok_and(|o| o.status.success())
}

#[cfg(unix)]
#[test]
fn only_own_mounts_are_removable() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    let mut found = vec![];
    search(dir.path(), &mut found);
    assert_eq!(found, []);
    let file = dir.path().join("a.gcode");
    std::fs::write(&file, []).unwrap();
    let drive = Drive { name: "stick".into(), path: dir.path().into() };
    assert_eq!(holding(&file, std::slice::from_ref(&drive)), Some(drive.clone()));
    assert_eq!(holding(Path::new("/proc/self/x"), std::slice::from_ref(&drive)), None);
    // Not a mount point, so the system refuses.
    assert!(!eject(&drive));
}
