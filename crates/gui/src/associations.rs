//! Shell integration runs only in response to an explicit user action.

use std::io;
#[cfg(any(target_os = "linux", test))]
use std::path::Path;

#[cfg(any(target_os = "linux", test))]
fn desktop_file(exe: &Path, icon: &Path) -> io::Result<String> {
    let path = exe.to_str().ok_or_else(|| io::Error::other("Invalid executable path"))?;
    if path.contains(['\r', '\n']) || icon.to_string_lossy().contains(['\r', '\n']) {
        return Err(io::Error::other("Invalid desktop entry path"));
    }
    let quoted = path
        .replace('\\', "\\\\\\\\")
        .replace('"', "\\\\\"")
        .replace('$', "\\\\$")
        .replace('`', "\\\\`")
        .replace('%', "%%");
    Ok(include_str!("../../../scripts/com.orcaslicer.OrcaSlicer.desktop")
        .replace("Exec=orca-slicer %U", &format!("Exec=\"{quoted}\" %U"))
        .replace("Icon=OrcaSlicer", &format!("Icon={}", icon.display())))
}

#[cfg(target_os = "linux")]
pub fn install(root: &Path) -> io::Result<()> {
    use std::{env, path::PathBuf};
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
        .ok_or_else(|| io::Error::other("Missing application data directory"))?;
    // xdg-mime's generic backend can exit successfully after failing to create
    // mimeapps.list in a nonexistent config directory.
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        .ok_or_else(|| io::Error::other("Missing config directory"))?;
    std::fs::create_dir_all(&config)?;
    let executable = env::var_os("APPIMAGE").map(PathBuf::from).map_or_else(env::current_exe, Ok)?;
    let icon = data.join("icons/hicolor/192x192/apps/OrcaSlicer.png");
    let applications = data.join("applications");
    std::fs::create_dir_all(icon.parent().unwrap())?;
    std::fs::create_dir_all(&applications)?;
    let entry = desktop_file(&executable, &icon)?;
    let id = "com.orcaslicer.OrcaSlicer.desktop";
    crate::files::replace(&icon, &std::fs::read(root.join("images/OrcaSlicer_192px.png"))?)
        .map_err(io::Error::other)?;
    crate::files::replace(&applications.join(id), entry.as_bytes()).map_err(io::Error::other)?;
    let types = entry
        .lines()
        .find_map(|s| s.strip_prefix("MimeType="))
        .ok_or_else(|| io::Error::other("Missing MIME types"))?;
    let result = std::process::Command::new("xdg-mime")
        .args(["default", id])
        .args(types.split_terminator(';'))
        .output()
        .map_err(|e| io::Error::other(format!("xdg-mime: {e}")))?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "xdg-mime {} {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        )));
    }
    Ok(())
}

#[cfg(windows)]
pub fn set_extension(key: &str, enabled: bool) -> io::Result<()> {
    use std::process::Command;
    const ID: &str = " Orca.Slicer.1";
    let extensions: &[&str] = match key {
        "associate_stl" => &["stl"],
        "associate_step" => &["step", "stp"],
        "associate_3mf" => &["3mf"],
        "associate_drc" => &["drc"],
        _ => return Err(io::Error::other("Unknown file extension")),
    };
    let reg =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("Missing SystemRoot"))?)
            .join("System32/reg.exe");
    let write = |name: &str, value: Option<&str>| -> io::Result<()> {
        let mut cmd = Command::new(&reg);
        if let Some(value) = value {
            cmd.args(["add", name, "/ve", "/t", "REG_SZ", "/d", value, "/f"]);
        } else {
            let existing = Command::new(&reg).args(["query", name, "/ve"]).output()?;
            if !existing.status.success()
                || !String::from_utf8_lossy(&existing.stdout).lines().any(|line| line.trim_end().ends_with(ID))
            {
                return Ok(());
            }
            cmd.args(["delete", name, "/ve", "/f"]);
        }
        let output = cmd.output()?;
        if !output.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&output.stderr).into_owned()));
        }
        Ok(())
    };
    let base = r"HKCU\Software\Classes";
    if enabled {
        write(&format!(r"{base}\{ID}"), Some("OrcaSlicer"))?;
        write(
            &format!(r"{base}\{ID}\Shell\Open\Command"),
            Some(&format!("\"{}\" \"%1\"", std::env::current_exe()?.display())),
        )?;
    }
    for ext in extensions {
        write(&format!(r"{base}\.{ext}"), enabled.then_some(ID))?;
    }
    Ok(())
}

#[test]
fn desktop_entry_escapes_arguments() {
    let entry = desktop_file(Path::new("/opt/A %U/bin/orca-slicer"), Path::new("/opt/icon.png")).unwrap();
    assert!(entry.contains("Exec=\"/opt/A %%U/bin/orca-slicer\" %U\n"));
    assert!(entry.contains("x-scheme-handler/orcaslicer;"));
    assert!(desktop_file(Path::new("/x\nExec=bad"), Path::new("icon")).is_err());
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn isolated_registration() -> io::Result<()> {
    use std::{env, fs, process::Command};
    if let Some(root) = env::var_os("ORCA_ASSOCIATION_TEST_ROOT") {
        let root = Path::new(&root);
        assert_eq!(env::var_os("HOME").as_deref(), Some(root.as_os_str()));
        assert!(root.join("test-marker").is_file());
        return install(root);
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("images"))?;
    fs::write(root.join("images/OrcaSlicer_192px.png"), b"icon")?;
    fs::write(root.join("test-marker"), b"")?;
    let result = Command::new(env::current_exe()?)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("ORCA_ASSOCIATION_TEST_ROOT", root)
        .args(["--exact", "associations::isolated_registration"])
        .status()?;
    assert!(result.success());
    let defaults = fs::read_to_string(root.join("config/mimeapps.list"))?;
    for ty in ["model/stl", "model/3mf", "x-scheme-handler/orcaslicer"] {
        assert!(defaults.contains(&format!("{ty}=com.orcaslicer.OrcaSlicer.desktop")));
    }
    Ok(())
}
