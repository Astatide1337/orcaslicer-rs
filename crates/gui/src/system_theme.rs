//! `wxSystemAppearance::IsDark`: whether the desktop asks for dark windows. Windows has a preference instead.
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    let mut child =
        command.args(arguments).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // Connecting to a bus that never answers has no time limit in these programs. Their answers fit into the pipe.
    let end = Instant::now() + Duration::from_secs(1);
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    done.then(|| text.trim().to_owned())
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
fn gtk_settings() -> String {
    let home = || std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"));
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(home).unwrap_or_default();
    std::fs::read_to_string(config.join("gtk-3.0/settings.ini")).unwrap_or_default()
}
/// The family with its style, and the size of a font as Pango writes it: "Adwaita Sans 11".
fn font_parts(text: &str) -> Option<(String, f32)> {
    // Settings of variable fonts come last: "Google Sans Flex Medium 11 @opsz=11,wght=500".
    let text = text.split('@').next()?.trim().trim_matches('\'').trim_end_matches('\'').trim();
    let (name, size) = text.rsplit_once(' ')?;
    Some((name.trim_end_matches(',').into(), size.parse().ok().filter(|v| *v > 2.)?))
}
/// `wxNORMAL_FONT`: the font of the desktop and its size in points.
pub(crate) fn font() -> (String, f32) {
    if cfg!(windows) {
        return ("Segoe UI".into(), 9.);
    } else if cfg!(target_os = "macos") {
        return ("Helvetica".into(), 12.);
    }
    let ini = |text: &str| {
        let line = text.lines().filter_map(|l| l.split_once('=')).find(|(name, _)| name.trim() == "gtk-font-name");
        font_parts(line?.1)
    };
    // What the desktop's own settings say comes before the files, as GTK takes it from the session.
    let session = || font_parts(&output("gsettings", &["get", "org.gnome.desktop.interface", "font-name"])?);
    let shared = ["/etc", "/usr/share"].map(|dir| format!("{dir}/gtk-3.0/settings.ini"));
    session()
        .or_else(|| ini(&gtk_settings()))
        .or_else(|| shared.iter().find_map(|file| ini(&std::fs::read_to_string(file).ok()?)))
        .unwrap_or_else(|| ("Sans".into(), 10.))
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
    let file = gtk_settings();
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
    #[cfg(unix)]
    #[test]
    fn a_program_that_never_answers_does_not_hold_the_start() {
        assert_eq!(output("echo", &["yes"]).as_deref(), Some("yes"));
        let start = Instant::now();
        assert_eq!(output("sleep", &["30"]), None);
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    #[test]
    fn the_answers_of_the_desktop_are_understood() {
        assert_eq!(scheme("(<<uint32 1>>,)"), Some('1'));
        assert_eq!(scheme("v v u 2"), Some('2'));
        assert_eq!(scheme(""), None);
        assert!(dark_name("Adwaita:dark") && dark_name("adw-gtk3-dark") && !dark_name("Breeze"));
        let flex = "'Google Sans Flex Medium 11 @opsz=11,wght=500'";
        assert_eq!(font_parts(flex), Some(("Google Sans Flex Medium".into(), 11.)));
        assert_eq!(font_parts("Sans, 10.5"), Some(("Sans".into(), 10.5)));
        assert_eq!(font_parts(""), None);
        let file = "[Settings]\ngtk-theme-name = Breeze\ngtk-application-prefer-dark-theme=1\n";
        assert_eq!(gtk_file(file), (true, Some("Breeze")));
        assert_eq!(gtk_file("[Settings]\ngtk-application-prefer-dark-theme=false\n"), (false, None));
    }
}
