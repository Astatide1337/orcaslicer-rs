//! `wxSystemAppearance::IsDark`: whether the desktop asks for dark windows. Windows has a preference instead.
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let out = Command::new(program).args(arguments).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// 1 asks for dark windows, 2 for light ones and 0 for neither.
fn portal() -> Option<char> {
    let bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("bus").exists());
    // The tools would start a bus of their own.
    if !bus {
        return None;
    }
    let [name, path] = ["org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop"];
    let [interface, group, key] = ["org.freedesktop.portal.Settings", "org.freedesktop.appearance", "color-scheme"];
    let method = format!("{interface}.Read");
    let gdbus = ["call", "--session", "--timeout", "1", "--dest", name, "--object-path", path, "--method"];
    let gdbus = [&gdbus[..], &[method.as_str(), group, key]].concat();
    let busctl = ["--user", "--timeout=1", "call", name, path, interface, "Read", "ss", group, key];
    scheme(&output("gdbus", &gdbus).or_else(|| output("busctl", &busctl))?)
}
/// The number in "(<<uint32 1>>,)" or "v v u 1".
fn scheme(answer: &str) -> Option<char> {
    answer.trim_end_matches(['>', ')', ',']).chars().next_back().filter(char::is_ascii_digit)
}
fn dark_name(theme: &str) -> bool {
    theme.to_lowercase().contains("dark")
}
/// `gtk-3.0/settings.ini`: whether it asks for dark windows, and the theme.
fn gtk_file(text: &str) -> (bool, Option<&str>) {
    let value = |key: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        lines.find(|(name, _)| name.trim() == key).map(|(_, value)| value.trim())
    };
    let prefer = value("gtk-application-prefer-dark-theme");
    (prefer.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")), value("gtk-theme-name"))
}
fn gtk() -> bool {
    if let Some(theme) = std::env::var("GTK_THEME").ok().filter(|theme| !theme.is_empty()) {
        return dark_name(&theme);
    }
    match portal() {
        Some('1') => return true,
        Some('2') => return false,
        _ => {}
    }
    let home = || std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"));
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(home).unwrap_or_default();
    let file = std::fs::read_to_string(config.join("gtk-3.0/settings.ini")).unwrap_or_default();
    let (prefer, theme) = gtk_file(&file);
    prefer || theme.is_some_and(dark_name)
}

/// Nothing on Windows, where Preferences decide.
pub(crate) fn dark() -> Option<bool> {
    if cfg!(windows) {
        None
    } else if cfg!(target_os = "macos") {
        Some(output("defaults", &["read", "-g", "AppleInterfaceStyle"]).is_some_and(|style| style == "Dark"))
    } else {
        Some(gtk())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_answers_of_the_desktop_are_understood() {
        assert_eq!(scheme("(<<uint32 1>>,)"), Some('1'));
        assert_eq!(scheme("v v u 2"), Some('2'));
        assert_eq!(scheme(""), None);
        assert!(dark_name("Adwaita:dark") && dark_name("adw-gtk3-dark") && !dark_name("Breeze"));
        let file = "[Settings]\ngtk-theme-name = Breeze\ngtk-application-prefer-dark-theme=1\n";
        assert_eq!(gtk_file(file), (true, Some("Breeze")));
        assert_eq!(gtk_file("[Settings]\ngtk-application-prefer-dark-theme=false\n"), (false, None));
    }
}
