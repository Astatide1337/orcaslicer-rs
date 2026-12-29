//! Platform labels and environment probes used in system information.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flavor {
    Unknown,
    Generic,
    GenericLinux,
    LinuxOnChromium,
    Wsl,
    Wsl2,
    OpenBsd,
    GenericOsx,
    OsxOnX86,
    OsxOnArm,
}

impl Flavor {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Generic => "Generic",
            Self::GenericLinux => "GenericLinux",
            Self::LinuxOnChromium => "LinuxOnChromium",
            Self::Wsl => "WSL",
            Self::Wsl2 => "WSL2",
            Self::OpenBsd => "OpenBSD",
            Self::GenericOsx => "GenericOSX",
            Self::OsxOnX86 => "OSXOnX86",
            Self::OsxOnArm => "OSXOnArm",
        }
    }
}

pub fn os_type() -> &'static str {
    match std::env::consts::OS {
        "windows" => "win",
        "macos" => "macos",
        "linux" => "linux",
        _ => "unknown",
    }
}

pub fn architecture() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        "x86" => "i386",
        _ => "unknown",
    }
}

pub fn flavor() -> Flavor {
    static FLAVOR: OnceLock<Flavor> = OnceLock::new();
    *FLAVOR.get_or_init(detect_flavor)
}

#[cfg(target_os = "linux")]
fn detect_flavor() -> Flavor {
    use std::{fs::File, io::Read, path::Path};

    let mut version = Vec::new();
    if let Ok(file) = File::open("/proc/version") {
        let _ = file.take(4095).read_to_end(&mut version);
    }
    linux_flavor(&version, Path::new("/run/WSL").exists(), std::env::var_os("WSL_INTEROP").is_some())
}

/// Look at the same prefix that fits in the upstream version buffer.
pub fn linux_flavor(version: &[u8], wsl_directory: bool, wsl_interop: bool) -> Flavor {
    let version = &version[..version.len().min(4095)];
    let first = version.split(|&byte| byte == b'\n' || byte == 0).next().unwrap_or_default();
    let contains = |phrase: &[u8]| first.windows(phrase.len()).any(|window| window == phrase);
    if contains(b"Chromium OS") {
        Flavor::LinuxOnChromium
    } else if contains(b"microsoft") || contains(b"Microsoft") {
        if wsl_directory && wsl_interop { Flavor::Wsl2 } else { Flavor::Wsl }
    } else {
        Flavor::GenericLinux
    }
}

#[cfg(target_os = "macos")]
fn detect_flavor() -> Flavor {
    match std::env::consts::ARCH {
        "aarch64" => Flavor::OsxOnArm,
        "x86_64" | "x86" => {
            let translated =
                std::process::Command::new("/usr/sbin/sysctl").args(["-n", "sysctl.proc_translated"]).output();
            match translated {
                Ok(output) if output.status.success() && output.stdout.trim_ascii() == b"1" => Flavor::OsxOnArm,
                Ok(output)
                    if output.status.success()
                        || output.stderr.ends_with(b"unknown oid 'sysctl.proc_translated'\n")
                        || output.stderr.ends_with(b"No such file or directory\n") =>
                {
                    Flavor::OsxOnX86
                }
                _ => Flavor::GenericOsx,
            }
        }
        _ => Flavor::GenericOsx,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn detect_flavor() -> Flavor {
    match std::env::consts::OS {
        "windows" => Flavor::Generic,
        "openbsd" => Flavor::OpenBsd,
        _ => Flavor::Unknown,
    }
}
